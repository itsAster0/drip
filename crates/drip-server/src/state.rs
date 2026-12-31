//! What an app's channels give to phones, worked out from its changes. A change is one file in the log, and that file is the one step that
//! counts. The file `state` is all of them joined, so that nobody has to read a thousand files. `docs/server.md` has the bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};

use drip_engine::release::{Key, Name, Rule, list_path, sha256};
pub use drip_engine::release::{is_channel, is_slug, preview_slug};
use drip_release::{Air, AirBack, BackTo, Known, Sent, Slip, when};

use crate::guard::{Guard, read_guard};
use crate::time::Hours;

/// The most steps of a plan.
const MAX_STEPS: usize = 10;
/// The longest that one step or `--at` may wait.
const MAX_WAIT: u64 = 90 * 86_400;
/// Shortest allowed lifetime of a preview channel (`1h`).
pub const MIN_PREVIEW_TTL: u64 = 3_600;
/// Longest allowed lifetime of a preview channel (`90d`).
pub const MAX_PREVIEW_TTL: u64 = 90 * 86_400;
/// Default lifetime of a preview channel (`14d`).
pub const DEFAULT_PREVIEW_TTL: u64 = 14 * 86_400;
/// Maximum number of active preview channels per app at a time.
pub const MAX_PREVIEWS: usize = 50;
/// When `drip channel` and the dashboard warn that phones outside a rule have had nothing new.
pub const DEFAULT_REMIND: u64 = 30 * 86_400;
pub const MAX_REMIND: u64 = 365 * 86_400;
/// How long the phones of a preview that ended can still go back to what they had before it.
pub const PREVIEW_WAY_BACK: u64 = 7 * 86_400;
/// The channel that every app has.
pub const MAIN: &str = "main";

/// A share (or plan) together with an optional rule, step hours, and start moment (`--at`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rollout {
    pub shares: Shares,
    pub rule: Rule,
    pub hours: Option<Hours>,
    pub at: Option<u64>,
}

pub(crate) fn check_start(at: u64, now: u64) -> Result<(), String> {
    if at <= now {
        return Err("That time has passed already. Leave out `--at` to begin now".into());
    }
    if at > now.saturating_add(MAX_WAIT) {
        return Err("`--at` can be at most 90 days ahead".into());
    }
    Ok(())
}

pub(crate) fn due(since: u64, then: &[Step], hours: Option<Hours>) -> Option<u64> {
    let base = since.saturating_add(then.first()?.wait);
    Some(hours.map_or(base, |h| h.next_at_or_after(base)))
}

impl Rollout {
    pub fn encode(&self) -> String {
        let mut out = self.shares.to_string();
        if !self.rule.is_empty() {
            let _ = write!(out, " | for {}", self.rule);
        }
        if let Some(hours) = self.hours {
            let _ = write!(out, " | steps {hours}");
        }
        if let Some(at) = self.at {
            let _ = write!(out, " | at {at}");
        }
        out
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split(" | ");
        let shares = Shares::read(parts.next()?).ok()?;
        let mut rule = Rule::all();
        let mut hours = None;
        let mut at = None;
        for part in parts {
            if let Some(raw) = part.strip_prefix("for ") {
                if !rule.is_empty() || hours.is_some() || at.is_some() {
                    return None;
                }
                rule = Rule::parse(raw).ok()?;
                if rule.is_empty() {
                    return None;
                }
            } else if let Some(raw) = part.strip_prefix("steps ") {
                if hours.is_some() || at.is_some() {
                    return None;
                }
                hours = Some(Hours::decode(raw)?);
            } else {
                let raw = part.strip_prefix("at ")?;
                if at.is_some() {
                    return None;
                }
                at = Some(raw.parse().ok()?);
            }
        }
        let out = Rollout {
            shares,
            rule,
            hours,
            at,
        };
        (out.encode() == text).then_some(out)
    }
}

/// Parses `--remind`: `off` or a duration from `1d` to `365d`.
pub fn read_remind(text: &str) -> Result<Option<u64>, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    let secs = span(text).filter(|it| (86_400..=MAX_REMIND).contains(it));
    secs.map(Some).ok_or_else(|| {
        format!("`{text}` isn't a reminder time. Write `off` or a time from `1d` to `365d`, such as `30d`")
    })
}

/// Parses `--ttl` for a preview channel: a duration from `1h` to `90d`.
pub fn read_preview_ttl(text: &str) -> Result<u64, String> {
    let text = text.trim();
    span(text)
        .filter(|it| (MIN_PREVIEW_TTL..=MAX_PREVIEW_TTL).contains(it))
        .ok_or_else(|| {
            format!(
                "`{text}` isn't a preview lifetime. Write a time from `1h` to `90d`, such as `14d`"
            )
        })
}

/// To which part of the phones something goes, and what follows by itself: `10, 50 after 6h, 100 after 1d`. Each wait begins when the step
/// before it was done, so a server that was away for a week doesn't do all of them at once.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shares {
    pub now: u8,
    pub then: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Step {
    /// In seconds.
    pub wait: u64,
    pub share: u8,
}

impl Shares {
    pub fn all() -> Self {
        Shares {
            now: 100,
            then: vec![],
        }
    }

    pub fn read(text: &str) -> Result<Self, String> {
        let wrong = || {
            format!(
                "`{text}` isn't a share. Write it as `10`, or with what follows as `10, 50 after 6h, 100 after 1d`"
            )
        };
        let share = |text: &str| {
            let digits = !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
            let share = text.parse().ok().filter(|it| digits && *it <= 100);
            share.ok_or_else(wrong)
        };
        let mut parts = text.split(',').map(str::trim);
        let now = share(parts.next().unwrap_or(""))?;
        let mut then = vec![];
        let mut last = now;
        for part in parts {
            let (to, wait) = part.split_once(" after ").ok_or_else(wrong)?;
            let wait = span(wait).ok_or_else(wrong)?;
            let to = share(to)?;
            if to <= last {
                return Err(format!(
                    "In `{text}` a share isn't higher than the one before. Phones that have a release keep it, so fewer is never a next step"
                ));
            }
            if !(60..=MAX_WAIT).contains(&wait) || then.len() == MAX_STEPS {
                return Err(format!(
                    "In `{text}` each wait has to be from 1m to 90d, with at most {MAX_STEPS} of them"
                ));
            }
            last = to;
            then.push(Step { wait, share: to });
        }
        Ok(Shares { now, then })
    }
}

impl fmt::Display for Shares {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.now)?;
        let mut then = self.then.iter();
        then.try_for_each(|it| write!(f, ", {} after {}", it.share, shown_span(it.wait)))
    }
}

/// `90s`, `10m`, `6h` or `2d` in seconds.
pub fn span(text: &str) -> Option<u64> {
    let (number, unit) = text.split_at_checked(text.len().checked_sub(1)?)?;
    let unit = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return None,
    };
    let digits = number.bytes().all(|it| it.is_ascii_digit());
    number
        .parse::<u64>()
        .ok()
        .filter(|_| digits)?
        .checked_mul(unit)
}

pub fn shown_span(seconds: u64) -> String {
    let units = [(86_400, 'd'), (3_600, 'h'), (60, 'm')];
    let unit = units
        .iter()
        .find(|it| seconds >= it.0 && seconds.is_multiple_of(it.0));
    unit.map_or_else(
        || format!("{seconds}s"),
        |it| format!("{}{}", seconds / it.0, it.1),
    )
}

/// The id of an app. With the point it's never the same as another folder of the server.
pub fn is_app(name: &str) -> bool {
    let good = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut parts = name.split('.');
    name.len() <= 200
        && name.contains('.')
        && !name.starts_with('_')
        && parts.all(|it| !it.is_empty() && it.bytes().all(good))
}

/// What somebody changes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Change {
    Switch(String, crate::switches::Action),
    /// The app is new here.
    App {
        app: String,
        key: Key,
        second: Vec<u8>,
    },
    Release(Box<Landed>),
    /// A new channel. It begins with what `main` has.
    Channel(String),
    /// A channel gets a release that is here.
    Give {
        channel: String,
        release: u64,
        shares: Shares,
        rule: Rule,
        hours: Option<Hours>,
        at: Option<u64>,
    },
    /// The release that a channel is getting goes to more phones, fewer that don't have it yet, another rule or hours, or waits for `at`.
    Share {
        channel: String,
        shares: Shares,
        rule: Rule,
        hours: Option<Hours>,
        at: Option<u64>,
    },
    /// The channel has what it had before its newest live release.
    Stop(String),
    /// The newest release of a channel goes away, and phones that have it go back with the list that was signed for that.
    Revert {
        channel: String,
        release: u64,
    },
    /// When a release on its way stops by itself (`None` is `off`).
    Guard(String, Option<Guard>),
    /// Whether one that stops by itself is also taken back.
    RevertBad(String, bool),
    /// Too many starts of the release on its way were bad: so many of so many, and that was so with the one before. The program does this itself.
    Bad {
        channel: String,
        release: u64,
        now: (u64, u64),
        before: (u64, u64),
    },
    /// Takes back a release or plan that is waiting for `--at`, before it begins.
    Cancel(String),
    /// A waiting release or plan begins at its `--at` moment. The program does this itself.
    Begin(String),
    /// The next step of a plan. The program does this itself.
    Step(String),
    /// Where new releases go, and how.
    New {
        channel: String,
        shares: Shares,
        rule: Rule,
        hours: Option<Hours>,
    },
    /// After how long to warn that phones outside a rule have had nothing new (`None` is `off`).
    Remind(Option<u64>),
    /// Creates or extends a preview channel `preview/<slug>` for `ttl` seconds from the entry time.
    Preview {
        channel: String,
        ttl: u64,
    },
    /// Ends a preview channel (automatically on expiry or early by a logged-in user).
    Expire(String),
    /// The way back from a preview that ended goes too. The program does this itself.
    Forget(String),
}

/// A release that was taken.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Landed {
    pub switches: Vec<Vec<u8>>,
    /// The slip with its signature, as it came.
    pub signed: Vec<u8>,
    pub key: Key,
    pub air: Vec<Air>,
    /// What takes phones back from it.
    pub ways_back: Vec<AirBack>,
    /// The bytes that only this release brought.
    pub room: u64,
    /// When `drip release --send` overrides the app's defaults in the same step.
    pub rollout: Option<Rollout>,
    /// For a preview release: how long `preview/<slug>` stays live from the entry time, in seconds.
    pub preview_ttl: Option<u64>,
}

impl Change {
    /// Without what only the program writes. This is how a change comes from outside, too.
    pub fn encode(&self) -> String {
        match self {
            Change::Switch(name, action) => format!("switch {name} {}\n", action.encode()),
            Change::App { app, key, second } => {
                format!(
                    "app {app}\nkey {}\nsecond {}\n",
                    shown_key(key),
                    hex(second)
                )
            }
            Change::Release(it) => {
                let mut out = format!(
                    "release {}\nkey {}\nroom {}\n",
                    hex(&it.signed),
                    shown_key(&it.key),
                    it.room
                );
                if let Some(rollout) = &it.rollout {
                    let _ = writeln!(out, "rollout {}", rollout.encode());
                }
                if let Some(ttl) = it.preview_ttl {
                    let _ = writeln!(out, "preview_ttl {}", shown_span(ttl));
                }
                for defaults in &it.switches {
                    let _ = writeln!(out, "switches {}", hex(defaults));
                }
                for air in &it.air {
                    let _ = writeln!(
                        out,
                        "air {} {} {} {}",
                        air.short_name, air.from, air.to, air.signed
                    );
                }
                for AirBack { air, leads_to } in &it.ways_back {
                    let _ = writeln!(
                        out,
                        "way_back {leads_to} {} {} {} {}",
                        air.short_name, air.from, air.to, air.signed
                    );
                }
                out
            }
            Change::Channel(name) => format!("channel {name}\n"),
            Change::Give {
                channel,
                release,
                shares,
                rule,
                hours,
                at,
            } => {
                let rollout = Rollout {
                    shares: shares.clone(),
                    rule: rule.clone(),
                    hours: *hours,
                    at: *at,
                };
                format!("give {channel} {release} {}\n", rollout.encode())
            }
            Change::Share {
                channel,
                shares,
                rule,
                hours,
                at,
            } => {
                let rollout = Rollout {
                    shares: shares.clone(),
                    rule: rule.clone(),
                    hours: *hours,
                    at: *at,
                };
                format!("share {channel} {}\n", rollout.encode())
            }
            Change::Stop(channel) => format!("stop {channel}\n"),
            Change::Revert { channel, release } => format!("revert {channel} {release}\n"),
            Change::RevertBad(channel, on) => {
                format!("revert_bad {channel} {}\n", if *on { "on" } else { "off" })
            }
            Change::Guard(channel, guard) => {
                let guard = guard.map_or_else(|| "off".into(), |it| it.to_string());
                format!("guard {channel} {guard}\n")
            }
            Change::Bad {
                channel,
                release,
                now,
                before,
            } => {
                let (is, was) = (
                    format!("{} {}", now.0, now.1),
                    format!("{} {}", before.0, before.1),
                );
                format!("bad {channel} {release} {is} {was}\n")
            }
            Change::Cancel(channel) => format!("cancel {channel}\n"),
            Change::Begin(channel) => format!("begin {channel}\n"),
            Change::Step(channel) => format!("step {channel}\n"),
            Change::New {
                channel,
                shares,
                rule,
                hours,
            } => {
                let rollout = Rollout {
                    shares: shares.clone(),
                    rule: rule.clone(),
                    hours: *hours,
                    at: None,
                };
                format!("new {channel} {}\n", rollout.encode())
            }
            Change::Remind(None) => "remind off\n".into(),
            Change::Remind(Some(secs)) => format!("remind {}\n", shown_span(*secs)),
            Change::Preview { channel, ttl } => {
                format!("preview {channel} {}\n", shown_span(*ttl))
            }
            Change::Expire(channel) => format!("expire {channel}\n"),
            Change::Forget(channel) => format!("forget {channel}\n"),
        }
    }

    pub fn decode(text: &str) -> Option<Change> {
        let (first, more) = text.split_once('\n')?;
        let (what, rest) = first.split_once(' ')?;
        let two = |text: &str| {
            let (a, b) = text.split_once(' ')?;
            Some((a.to_string(), b.to_string()))
        };
        let mut more = more.lines().peekable();
        let change = match what {
            "switch" => crate::switches::decode(rest)?,
            "app" => Change::App {
                app: rest.into(),
                key: read_key(more.next()?.strip_prefix("key ")?)?,
                second: unhex(more.next()?.strip_prefix("second ")?)?,
            },
            "release" => {
                let key = read_key(more.next()?.strip_prefix("key ")?)?;
                let room = more.next()?.strip_prefix("room ")?.parse().ok()?;
                let rollout = match more.next_if(|it| it.starts_with("rollout ")) {
                    Some(line) => Some(Rollout::decode(line.strip_prefix("rollout ")?)?),
                    None => None,
                };
                let preview_ttl = match more.next_if(|it| it.starts_with("preview_ttl ")) {
                    Some(line) => Some(read_preview_ttl(line.strip_prefix("preview_ttl ")?).ok()?),
                    None => None,
                };
                let mut switches = vec![];
                while let Some(line) = more.next_if(|it| it.starts_with("switches ")) {
                    if line.len() > 131081 {
                        return None;
                    }
                    switches.push(unhex(line.strip_prefix("switches ")?)?);
                }
                let one = |line: &str| {
                    let words: Vec<&str> = line.split(' ').collect();
                    let [short_name, from, to, signed] = words[..] else {
                        return None;
                    };
                    Some(Air {
                        short_name: short_name.into(),
                        from: from.parse().ok()?,
                        to: to.parse().ok()?,
                        signed: Name::read(signed)?,
                    })
                };
                let mut air = vec![];
                while let Some(line) = more.next_if(|it| it.starts_with("air ")) {
                    air.push(one(line.strip_prefix("air ")?)?);
                }
                let ways_back = more.map(|line| {
                    let (leads_to, line) = line.strip_prefix("way_back ")?.split_once(' ')?;
                    Some(AirBack {
                        air: one(line)?,
                        leads_to: leads_to.parse().ok()?,
                    })
                });
                Change::Release(Box::new(Landed {
                    signed: unhex(rest)?,
                    switches,
                    key,
                    air,
                    ways_back: ways_back.collect::<Option<_>>()?,
                    room,
                    rollout,
                    preview_ttl,
                }))
            }
            "channel" => Change::Channel(rest.into()),
            "give" => {
                let (channel, rest) = two(rest)?;
                let (release, rollout) = two(&rest)?;
                let rollout = Rollout::decode(&rollout)?;
                Change::Give {
                    channel,
                    release: release.parse().ok()?,
                    shares: rollout.shares,
                    rule: rollout.rule,
                    hours: rollout.hours,
                    at: rollout.at,
                }
            }
            "share" => {
                let (channel, rollout) = two(rest)?;
                let rollout = Rollout::decode(&rollout)?;
                Change::Share {
                    channel,
                    shares: rollout.shares,
                    rule: rollout.rule,
                    hours: rollout.hours,
                    at: rollout.at,
                }
            }
            "new" => {
                let (channel, rollout) = two(rest)?;
                let rollout = Rollout::decode(&rollout)?;
                if rollout.at.is_some() {
                    return None;
                }
                Change::New {
                    channel,
                    shares: rollout.shares,
                    rule: rollout.rule,
                    hours: rollout.hours,
                }
            }
            "stop" => Change::Stop(rest.into()),
            "revert" => {
                let (channel, release) = two(rest)?;
                Change::Revert {
                    channel,
                    release: release.parse().ok()?,
                }
            }
            "revert_bad" => {
                let (channel, on) = two(rest)?;
                Change::RevertBad(channel, on == "on")
            }
            "guard" => {
                let (channel, guard) = two(rest)?;
                Change::Guard(channel, read_guard(&guard).ok()?)
            }
            "bad" => {
                let (channel, numbers) = two(rest)?;
                let numbers = numbers.split(' ').map(str::parse);
                let numbers: Vec<u64> = numbers.collect::<Result<_, _>>().ok()?;
                let [release, bad, all, bad_before, all_before] = numbers[..] else {
                    return None;
                };
                Change::Bad {
                    channel,
                    release,
                    now: (bad, all),
                    before: (bad_before, all_before),
                }
            }
            "cancel" => Change::Cancel(rest.into()),
            "begin" => Change::Begin(rest.into()),
            "step" => Change::Step(rest.into()),
            "remind" => Change::Remind(read_remind(rest).ok()?),
            "preview" => {
                let (channel, ttl) = two(rest)?;
                preview_slug(&channel)?;
                Change::Preview {
                    channel,
                    ttl: read_preview_ttl(&ttl).ok()?,
                }
            }
            "expire" => {
                preview_slug(rest)?;
                Change::Expire(rest.into())
            }
            "forget" => {
                preview_slug(rest)?;
                Change::Forget(rest.into())
            }
            _ => return None,
        };
        // There is one way to write each, so nothing in a file can mean less than it says.
        (change.encode() == text).then_some(change)
    }
}

/// A change with what the program writes about it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub number: u64,
    /// The SHA-256 of the change before.
    pub after: Option<Name>,
    pub at: u64,
    pub by: String,
    pub change: Change,
}

impl Entry {
    pub fn encode(&self) -> String {
        let after = self.after.map(|it| format!("after {it}\n"));
        let text = format!(
            "change {}\n{}at {}\nby {}\n{}",
            self.number,
            after.unwrap_or_default(),
            self.at,
            self.by,
            self.change.encode()
        );
        // The change after this one proves it too, but the last one has none.
        let sum = sha256(text.as_bytes());
        format!("{text}sum {sum}\n")
    }

    pub fn decode(text: &str) -> Option<Entry> {
        let line = |text: &mut &str, name: &str| {
            let (line, rest) = text.split_once('\n')?;
            let value = line.strip_prefix(name)?.strip_prefix(' ')?.to_string();
            *text = rest;
            Some(value)
        };
        let (mut rest, _) = text.rsplit_once("sum ")?;
        let number = line(&mut rest, "change")?.parse().ok()?;
        let after = match line(&mut rest, "after") {
            Some(after) => Some(Name::read(&after)?),
            None => None,
        };
        let entry = Entry {
            number,
            after,
            at: line(&mut rest, "at")?.parse().ok()?,
            by: line(&mut rest, "by")?,
            change: Change::decode(rest)?,
        };
        (entry.encode() == text).then_some(entry)
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Channel {
    /// The releases that went to all phones (with no rule) and weren't stopped, the newest last.
    pub had: Vec<u64>,
    /// One that goes to a share of them or behind a rule (even at 100%).
    pub going: Option<Going>,
    /// One that is scheduled for a future moment (`--at`) and hasn't begun yet.
    pub waiting: Option<Waiting>,
    pub stopped: Vec<u64>,
    /// When a ruled release first left phones outside the rule on `had`.
    pub behind_since: Option<u64>,
    /// When one on its way stops by itself.
    pub guard: Option<Guard>,
    /// Whether that also brings back the phones that have it.
    pub revert_bad: bool,
    /// The release that phones are brought back from. They have its number, so only a higher one ends this.
    pub back_from: Option<u64>,
    /// When this preview channel ends (UTC seconds since 1970). `None` for regular channels.
    pub expires_at: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Going {
    pub release: u64,
    pub share: u8,
    pub rule: Rule,
    pub hours: Option<Hours>,
    /// When it got this share.
    pub since: u64,
    pub then: Vec<Step>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Waiting {
    pub release: u64,
    /// UTC moment when it begins.
    pub at: u64,
    pub shares: Shares,
    pub rule: Rule,
    pub hours: Option<Hours>,
}

impl Channel {
    /// What all phones get.
    pub fn at(&self) -> u64 {
        self.had.last().copied().unwrap_or(0)
    }

    /// The newest live release (never an unstarted waiting release).
    pub fn newest(&self) -> u64 {
        self.going.as_ref().map_or(self.at(), |it| it.release)
    }

    /// The newest release that some phones of it may have, also when it was stopped.
    pub fn top(&self) -> u64 {
        self.stopped.iter().fold(self.newest(), |a, b| a.max(*b))
    }

    fn give(&mut self, release: u64, shares: &Shares, rule: &Rule, hours: Option<Hours>, now: u64) {
        self.going = None;
        if self.waiting.as_ref().is_some_and(|w| w.release <= release) {
            self.waiting = None;
        }
        if shares.now == 100 && rule.is_empty() {
            self.had.push(release);
            self.behind_since = None;
        } else {
            self.going = Some(Going {
                release,
                share: shares.now,
                rule: rule.clone(),
                hours,
                since: now,
                then: shares.then.clone(),
            });
            if !rule.is_empty() {
                self.behind_since.get_or_insert(now);
            }
        }
    }

    fn schedule(
        &mut self,
        release: u64,
        at: u64,
        shares: &Shares,
        rule: &Rule,
        hours: Option<Hours>,
        now: u64,
    ) -> Result<(), String> {
        check_start(at, now)?;
        self.waiting = Some(Waiting {
            release,
            at,
            shares: shares.clone(),
            rule: rule.clone(),
            hours,
        });
        Ok(())
    }

    /// When the next step of its plan is due (shifted into `hours` when set).
    pub fn due(&self) -> Option<u64> {
        let going = self.going.as_ref()?;
        due(going.since, &going.then, going.hours)
    }

    /// Whether a plan step may run at `now`: both its wait has passed and `now` is inside `hours`.
    pub fn step_ready(&self, now: u64) -> bool {
        let Some(due) = self.due() else {
            return false;
        };
        let Some(going) = &self.going else {
            return false;
        };
        due <= now && going.hours.is_none_or(|h| h.allows(now))
    }

    /// Whether a waiting release/plan is due to begin at `now`.
    pub fn begin_ready(&self, now: u64) -> bool {
        self.waiting.as_ref().is_some_and(|w| w.at <= now)
    }

    /// Whether a preview channel has reached its end at `now`.
    pub fn expired_at(&self, now: u64) -> bool {
        self.expires_at.is_some_and(|end| end <= now)
    }

    /// How many whole days phones outside a rule have been behind, once `limit` is reached.
    pub fn behind_days(&self, now: u64, limit: Option<u64>) -> Option<u64> {
        let limit = limit?;
        self.going.as_ref()?;
        let since = self.behind_since?;
        let elapsed = now.saturating_sub(since);
        (elapsed >= limit).then_some(elapsed / 86_400)
    }
}

/// All that follows from the changes of an app.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct State {
    pub switches: crate::switches::Switches,
    pub app: String,
    pub key: Key,
    pub second: Vec<u8>,
    /// By number, with the SHA-256 of the signed slip.
    pub slips: BTreeMap<u64, (Name, Slip)>,
    pub air: BTreeMap<u64, Vec<Air>>,
    /// The lists that take phones back from each release.
    pub ways_back: BTreeMap<u64, Vec<AirBack>>,
    /// The releases that some channel has taken back. Phones that went back never take their code again, so they go nowhere any more.
    pub taken_back: BTreeSet<u64>,
    pub channels: BTreeMap<String, Channel>,
    /// Preview channels (`preview/<slug>`) that ended, so `drip-server` answers `410 Gone` on `.list`.
    pub expired_previews: BTreeSet<String>,
    /// Those of them whose phones can still go back, and until when.
    pub ended: BTreeMap<String, u64>,
    /// Where new releases go, and how.
    pub new_to: String,
    pub new_shares: Shares,
    pub new_rule: Rule,
    pub new_hours: Option<Hours>,
    /// When to warn about phones outside a rule (`None` is off).
    pub remind: Option<u64>,
    /// The bytes of all modules.
    pub room: u64,
}

/// A file that phones ask for: which signed list is in it, and if `.next`, its share and rule.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shown {
    pub signed: Name,
    pub next: Option<(u8, Rule)>,
}

impl State {
    pub(crate) fn new(app: &str, key: &Key, second: &[u8]) -> Self {
        State {
            app: app.into(),
            key: key.clone(),
            second: second.into(),
            slips: BTreeMap::new(),
            switches: Default::default(),
            air: BTreeMap::new(),
            ways_back: BTreeMap::new(),
            taken_back: BTreeSet::new(),
            ended: BTreeMap::new(),
            channels: BTreeMap::from([(MAIN.into(), Channel::default())]),
            expired_previews: BTreeSet::new(),
            new_to: MAIN.into(),
            new_shares: Shares::all(),
            new_rule: Rule::all(),
            new_hours: None,
            remind: Some(DEFAULT_REMIND),
            room: 0,
        }
    }

    pub fn known(&self) -> Known<'_> {
        Known {
            app: &self.app,
            key: &self.key,
            second: &self.second,
            slips: &self.slips,
            taken_back: &self.taken_back,
        }
    }

    fn channel(&mut self, name: &str) -> Result<&mut Channel, String> {
        let all: Vec<&str> = self.channels.keys().map(String::as_str).collect();
        let why = format!("There is no channel `{name}`, only {}", all.join(", "));
        self.channels.get_mut(name).ok_or(why)
    }

    /// The channel that is meant, or why there is none.
    pub fn see(&self, name: &str) -> Result<&Channel, String> {
        self.clone().channel(name).map(|_| &self.channels[name])
    }

    /// The release that can be taken back in a channel, or why none can.
    pub fn can_take_back(&self, name: &str) -> Result<u64, String> {
        let channel = self.see(name)?;
        if preview_slug(name).is_some() {
            return Err(format!(
                "`{name}` is a preview, and its phones go back when it ends (`--end`)"
            ));
        }
        let top = channel.top();
        let Some((_, slip)) = self.slips.get(&top) else {
            return Err(format!("`{name}` has no release to take back"));
        };
        let fix = "Fix: `drip rollback .. --send` makes a new release with the old code";
        if channel.back_from == Some(top) {
            return Err(format!(
                "Release {top} was taken back in `{name}` already, and phones can't go back further by themselves\n  {fix}"
            ));
        }
        if self.ways_back_from(top).next().is_some() {
            return Ok(top);
        }
        let why = if self.ways_back.get(&top).is_some_and(|it| !it.is_empty()) {
            "its way back leads to a release that was taken back too"
        } else if slip.back_to.is_some() {
            "it went back itself"
        } else if self.air.get(&top).is_none_or(Vec::is_empty) {
            "phones have it from the store"
        } else {
            "no way back was signed with it"
        };
        Err(format!(
            "Release {top} can't be taken back, because {why}\n  {fix}"
        ))
    }

    /// The channels that still give this release to phones.
    pub fn still_gives(&self, release: u64) -> Vec<&String> {
        let gives = |it: &Channel| {
            it.at() == release || it.going.as_ref().is_some_and(|it| it.release == release)
        };
        let all = self.channels.iter().filter(|it| gives(it.1));
        all.map(|it| it.0).collect()
    }

    fn refuse_taken_back(&self, release: u64) -> Result<(), String> {
        if self.taken_back.contains(&release) {
            return Err(format!(
                "Release {release} was taken back, and phones that went back never take its code again\n  Fix: repair it in a new release (`drip release .. --send`)"
            ));
        }
        Ok(())
    }

    /// How many preview channels are currently active.
    pub fn preview_count(&self) -> usize {
        self.channels
            .keys()
            .filter(|name| preview_slug(name).is_some())
            .count()
    }

    /// Does one change, or says why it can't be. Whoever asks first and the program that does it both use this.
    pub fn apply(&mut self, change: &Change, now: u64) -> Result<(), String> {
        match change {
            Change::App { .. } => return Err(format!("{} is here already", self.app)),
            Change::Release(it) => self.land(it, now)?,
            Change::Switch(name, action) => self.switches.apply(name, action, now)?,
            Change::Channel(name) => {
                if name == "switches" {
                    return Err(
                        "The name `switches` is reserved for the public switches file".into(),
                    );
                }
                if name == "preview" {
                    return Err("The name `preview` is reserved for preview channels".into());
                }
                if preview_slug(name).is_some() {
                    return Err(format!(
                        "`{name}` is a preview channel. Add it with `--ttl` or `drip preview`"
                    ));
                }
                if !is_slug(name) {
                    return Err(format!(
                        "`{name}` can't be a channel. A name has 1 to 30 of a-z, 0-9 and `-`"
                    ));
                }
                if self.channels.contains_key(name) {
                    return Err(format!("There is a channel `{name}` already"));
                }
                let had = self.channels[MAIN].had.clone();
                let channel = Channel {
                    had,
                    ..Channel::default()
                };
                self.channels.insert(name.clone(), channel);
            }
            Change::Preview { channel: name, ttl } => {
                if preview_slug(name).is_none() {
                    return Err(format!(
                        "`{name}` isn't a preview channel. Use `preview/<slug>` with 1 to 30 of a-z, 0-9 and `-`"
                    ));
                }
                if !(MIN_PREVIEW_TTL..=MAX_PREVIEW_TTL).contains(ttl) {
                    return Err("A preview lifetime has to be from `1h` to `90d`".into());
                }
                let end = now.saturating_add(*ttl);
                if let Some(existing) = self.channels.get_mut(name) {
                    existing.expires_at = Some(end);
                } else {
                    if self.preview_count() >= MAX_PREVIEWS {
                        return Err(format!(
                            "This app already has {MAX_PREVIEWS} active previews. End one before making another"
                        ));
                    }
                    self.channels.insert(
                        name.clone(),
                        Channel {
                            expires_at: Some(end),
                            ..Channel::default()
                        },
                    );
                }
                self.expired_previews.remove(name);
                self.ended.remove(name);
            }
            Change::Expire(name) => {
                if preview_slug(name).is_none() {
                    return Err(format!("`{name}` isn't a preview channel"));
                }
                if self.channels.remove(name).is_none() {
                    return Err(format!("There is no active preview `{name}`"));
                }
                self.expired_previews.insert(name.clone());
                if !self.preview_ways_back(name).is_empty() {
                    let until = now.saturating_add(PREVIEW_WAY_BACK);
                    self.ended.insert(name.clone(), until);
                }
            }
            Change::Forget(name) => {
                if self.ended.remove(name).is_none() {
                    return Err(format!("`{name}` has no way back any more"));
                }
            }
            Change::Give {
                channel: name,
                release,
                shares,
                rule,
                hours,
                at,
            } => {
                let slip = self
                    .slips
                    .get(release)
                    .map(|(_, s)| s.clone())
                    .ok_or_else(|| format!("There is no release {release} here"))?;
                self.refuse_taken_back(*release)?;
                if let Some(slug) = &slip.preview {
                    if preview_slug(name) != Some(slug.as_str()) {
                        return Err(format!(
                            "Release {release} is a preview for `preview/{slug}` and can't go to `{name}`"
                        ));
                    }
                } else if preview_slug(name).is_some() {
                    return Err(format!(
                        "Release {release} isn't a preview for `{name}` and can't go into a preview channel"
                    ));
                }
                let channel = self.channel(name)?;
                if *release <= channel.at() {
                    return Err(format!(
                        "`{name}` has release {} for all phones, and they take no older one\n  Fix: `drip rollback .. --send` makes a new release with the old code",
                        channel.at()
                    ));
                }
                match at {
                    Some(at) => channel.schedule(*release, *at, shares, rule, *hours, now)?,
                    None => channel.give(*release, shares, rule, *hours, now),
                }
            }
            Change::Share {
                channel: name,
                shares,
                rule,
                hours,
                at,
            } => {
                let channel = self.channel(name)?;
                let Some(going) = &channel.going else {
                    return Err(format!(
                        "`{name}` has release {} for all phones already, so there is nothing to share out",
                        channel.at()
                    ));
                };
                let release = going.release;
                self.refuse_taken_back(release)?;
                let channel = self.channel(name)?;
                match at {
                    Some(at) => channel.schedule(release, *at, shares, rule, *hours, now)?,
                    None => channel.give(release, shares, rule, *hours, now),
                }
            }
            Change::Stop(name) => {
                let channel = self.channel(name)?;
                if channel.going.is_none()
                    && let Some(waiting) = &channel.waiting
                {
                    if channel.at() > 0 {
                        return Err(format!(
                            "Release {} is waiting to begin on {} and hasn't gone to any phone yet.\n  Fix: first take it back (`--cancel`), and if you want to stop release {} too, run `--stop` after that",
                            waiting.release,
                            when(waiting.at),
                            channel.at()
                        ));
                    }
                    return Err(format!(
                        "Release {} is waiting to begin on {} and hasn't gone to any phone yet. Use `--cancel` to take it back",
                        waiting.release,
                        when(waiting.at)
                    ));
                }
                let stopped = match channel.going.take() {
                    Some(going) => Some(going.release),
                    None => channel.had.pop(),
                };
                let stopped = stopped.ok_or_else(|| format!("`{name}` has no release to stop"))?;
                // A stop has to hold: clear any scheduled change/plan for the stopped (or older) release.
                if channel
                    .waiting
                    .as_ref()
                    .is_some_and(|w| w.release <= stopped)
                {
                    channel.waiting = None;
                }
                channel.behind_since = None;
                channel.stopped.push(stopped);
            }
            Change::Revert {
                channel: name,
                release,
            } => {
                let top = self.can_take_back(name)?;
                if top != *release {
                    return Err(format!(
                        "Only release {top} can be taken back in `{name}`, because it's the newest that phones may have\n  Fix: `drip rollback .. --send` makes a new release with older code"
                    ));
                }
                let gone = |it: &Waiting| it.release <= top;
                let channel = self.channel(name)?;
                channel.going.take_if(|it| it.release == top);
                channel.waiting.take_if(|it| gone(it));
                channel.had.retain(|it| *it != top);
                channel.stopped.retain(|it| *it != top);
                channel.stopped.push(top);
                channel.back_from = Some(top);
                channel.behind_since = None;
                self.taken_back.insert(top);
                // Another channel that has it goes on giving it to those who could get it, but to no more of them.
                for other in self.channels.values_mut() {
                    other.waiting.take_if(|it| it.release == top);
                    if let Some(going) = other.going.as_mut().filter(|it| it.release == top) {
                        going.then.clear();
                    }
                }
            }
            Change::Guard(name, guard) => {
                let channel = self.channel(name)?;
                channel.guard = *guard;
                channel.revert_bad &= guard.is_some();
            }
            Change::RevertBad(name, on) => {
                let channel = self.channel(name)?;
                if *on && channel.guard.is_none() {
                    return Err(format!(
                        "No release of `{name}` stops by itself, so none is taken back either\n  Fix: say first when one is bad (`--stop-bad on`)"
                    ));
                }
                channel.revert_bad = *on;
            }
            Change::Bad {
                channel, release, ..
            } => {
                let going = self.channel(channel)?.going.as_ref();
                if going.is_none_or(|it| it.release != *release) {
                    return Err(format!("Release {release} isn't on its way in `{channel}`"));
                }
                let then = match self.takes_back_bad(channel, *release) {
                    true => Change::Revert {
                        channel: channel.clone(),
                        release: *release,
                    },
                    false => Change::Stop(channel.clone()),
                };
                self.apply(&then, now)?;
            }
            Change::Cancel(name) => {
                let channel = self.channel(name)?;
                if channel.waiting.take().is_none() {
                    return Err(format!(
                        "`{name}` has no waiting release or plan to take back"
                    ));
                }
            }
            Change::Begin(name) => {
                let channel = self.channel(name)?;
                let Some(waiting) = channel.waiting.take() else {
                    return Err(format!("`{name}` has nothing waiting to begin"));
                };
                channel.give(
                    waiting.release,
                    &waiting.shares,
                    &waiting.rule,
                    waiting.hours,
                    now,
                );
            }
            Change::Step(name) => {
                let channel = self.channel(name)?;
                let Some(going) = channel.going.clone() else {
                    return Err(format!("`{name}` has no plan"));
                };
                let mut then = going.then;
                if then.is_empty() {
                    return Err(format!("`{name}` has no plan"));
                }
                let next = Shares {
                    now: then.remove(0).share,
                    then,
                };
                channel.give(going.release, &next, &going.rule, going.hours, now);
            }
            Change::New {
                channel,
                shares,
                rule,
                hours,
            } => {
                if preview_slug(channel).is_some() {
                    return Err("New releases can't go to a preview channel by default".into());
                }
                self.channel(channel)?;
                self.new_to.clone_from(channel);
                self.new_shares.clone_from(shares);
                self.new_rule.clone_from(rule);
                self.new_hours = *hours;
            }
            Change::Remind(limit) => {
                if let Some(secs) = limit
                    && !(86_400..=MAX_REMIND).contains(secs)
                {
                    return Err("The reminder time has to be from 1d to 365d, or off".into());
                }
                self.remind = *limit;
            }
        }
        Ok(())
    }

    fn land(&mut self, it: &Landed, now: u64) -> Result<(), String> {
        let (length, rest) = it.signed.split_first_chunk().ok_or("no slip")?;
        let text = rest.get(u32::from_le_bytes(*length) as usize..);
        let slip = text.and_then(Slip::decode).ok_or("no slip")?;
        let number = slip.number;
        let newest = self.slips.last_key_value().map(|it| it.1.0);
        if slip.after != newest || self.slips.contains_key(&number) {
            return Err(format!("Release {number} doesn't follow the one before"));
        }
        if slip.back_to.is_some() && it.rollout.is_some() {
            return Err("Going back is a repair and always goes to all phones at once".into());
        }
        if let Some(of) = slip.refresh_of {
            if it.rollout.is_some() {
                return Err("A refresh release always goes to all phones at once".into());
            }
            if let Some(why) = self.refresh_blocked() {
                return Err(why);
            }
            if self.lands_in(&slip).is_empty() {
                return Err(format!(
                    "No channel has release {of} for all phones, so there is nothing to refresh"
                ));
            }
        }
        if let Some(slug) = &slip.preview {
            if it.rollout.is_some() {
                return Err(
                    "A preview release can't use `--share`, `--for`, `--at` or `--steps`".into(),
                );
            }
            let target = format!("preview/{slug}");
            if let Some(ttl) = it.preview_ttl {
                self.apply(
                    &Change::Preview {
                        channel: target.clone(),
                        ttl,
                    },
                    now,
                )?;
            } else if !self.channels.contains_key(&target) {
                return Err(format!(
                    "Preview channel `{target}` isn't open. Use `drip preview` or add it with `--ttl` first"
                ));
            }
            let channel = self.channel(&target)?;
            channel.give(number, &Shares::all(), &Rule::all(), None, now);
        } else {
            if it.preview_ttl.is_some() {
                return Err("Only a preview release can set a preview lifetime".into());
            }
            for name in self.lands_in(&slip) {
                let rollout = self.rollout_of(&slip, it.rollout.as_ref());
                let channel = self.channel(&name)?;
                if slip.back_to.is_some() {
                    channel.waiting = None;
                }
                match rollout.at {
                    Some(at) => {
                        channel.schedule(
                            number,
                            at,
                            &rollout.shares,
                            &rollout.rule,
                            rollout.hours,
                            now,
                        )?;
                    }
                    None => {
                        channel.give(number, &rollout.shares, &rollout.rule, rollout.hours, now)
                    }
                }
            }
        }
        self.switches
            .record(number, &it.switches, slip.lists.len())?;
        self.slips.insert(number, (sha256(&it.signed), slip));
        self.air.insert(number, it.air.clone());
        self.ways_back.insert(number, it.ways_back.clone());
        self.key = it.key.clone();
        self.room += it.room;
        Ok(())
    }

    /// Why a `--refresh` release cannot land right now, if any regular channel has a rollout in
    /// progress (a share, a rule, a scheduled `--at`, or a release paused by `--stop`).
    pub fn refresh_blocked(&self) -> Option<String> {
        for (name, channel) in &self.channels {
            if preview_slug(name).is_some() {
                continue;
            }
            if let Some(going) = &channel.going {
                return Some(format!(
                    "Can't refresh while release {} is on its way in `{name}`",
                    going.release
                ));
            }
            if let Some(waiting) = &channel.waiting {
                return Some(format!(
                    "Can't refresh while release {} is waiting to begin in `{name}`",
                    waiting.release
                ));
            }
            if let Some(from) = channel.back_from.filter(|it| *it > channel.at()) {
                return Some(format!(
                    "Can't refresh after release {from} was taken back in `{name}`\n  Fix: send a new release, or `drip rollback .. --send`"
                ));
            }
            if let Some(&stopped) = crate::words::stopped(channel).first() {
                return Some(format!(
                    "Can't refresh while release {stopped} is paused in `{name}`"
                ));
            }
        }
        None
    }

    /// Whether a release that is bad there is taken back, and not only stopped.
    pub fn takes_back_bad(&self, name: &str, release: u64) -> bool {
        let channel = self.channels.get(name);
        channel.is_some_and(|it| it.revert_bad) && self.can_take_back(name) == Ok(release)
    }

    /// Underlying non-refresh release behind `number` (follows `refresh_of` and `BackTo::Release`).
    pub fn base_release(&self, number: u64) -> u64 {
        self.slips
            .get(&number)
            .map_or(number, |(_, slip)| slip.code())
    }

    /// Whether this release runs the module in the app.
    pub fn is_to_app(&self, number: u64) -> bool {
        self.slips
            .get(&self.base_release(number))
            .is_some_and(|(_, slip)| slip.back_to == Some(BackTo::App))
    }

    /// The channels that a new release goes to. One that goes back is for each regular channel where phones may have what it undoes, or a repair
    /// would only reach those who try things first. Preview channels never receive rollbacks or regular releases.
    pub fn lands_in(&self, slip: &Slip) -> Vec<String> {
        if let Some(slug) = &slip.preview {
            return vec![format!("preview/{slug}")];
        }
        if let Some(of) = slip.refresh_of {
            let target = self.base_release(of);
            return self
                .channels
                .iter()
                .filter(|(name, ch)| {
                    preview_slug(name).is_none()
                        && ch.at() > 0
                        && self.base_release(ch.at()) == target
                })
                .map(|(name, _)| name.clone())
                .collect();
        }
        let Some(back) = slip.back_to else {
            return vec![self.new_to.clone()];
        };
        let undone = |it: &Channel| {
            // Phones that took a stopped one keep it, and wait for this.
            let top = it.top();
            match back {
                BackTo::Release(back) => top > back && self.base_release(top) != back,
                BackTo::App => {
                    let last_app = self
                        .slips
                        .range(..=top)
                        .rev()
                        .find_map(|(&n, _)| self.is_to_app(n).then_some(n))
                        .unwrap_or(0);
                    top > last_app
                        && self.air.range(last_app + 1..=top).any(|(&n, lists)| {
                            !lists.is_empty()
                                && self.slips.get(&n).is_none_or(|(_, s)| s.preview.is_none())
                        })
                }
            }
        };
        let all = self
            .channels
            .iter()
            .filter(|(name, it)| preview_slug(name).is_none() && undone(it));
        all.map(|(name, _)| name.clone()).collect()
    }

    /// Going back and refreshing always go to all phones at once, without waiting for a plan, rule, hours or moment.
    pub fn rollout_of(&self, slip: &Slip, custom: Option<&Rollout>) -> Rollout {
        match (slip.back_to.is_some() || slip.refresh_of.is_some(), custom) {
            (true, _) => Rollout {
                shares: Shares::all(),
                rule: Rule::all(),
                hours: None,
                at: None,
            },
            (false, Some(it)) => it.clone(),
            (false, None) => Rollout {
                shares: self.new_shares.clone(),
                rule: self.new_rule.clone(),
                hours: self.new_hours,
                at: None,
            },
        }
    }

    /// Every file that phones ask for, by its path. A build that a release has nothing for goes on with the newest that there is for it.
    pub fn shown(&self) -> BTreeMap<String, Shown> {
        let mut all = BTreeMap::new();
        for (name, channel) in &self.channels {
            let lists = self.lists_up_to(name, channel.at());
            if let Some(going) = &channel.going {
                for (path, signed) in self.lists_up_to(name, going.release) {
                    if lists.get(&path) != Some(&signed) {
                        let path = path.strip_suffix(".list").expect("list_path ends so");
                        let next = Some((going.share, going.rule.clone()));
                        let path = format!("{}/{name}/{path}.next", self.app);
                        all.insert(path, Shown { signed, next });
                    }
                }
            }
            for (path, signed) in lists {
                let shown = Shown { signed, next: None };
                all.insert(format!("{}/{name}/{path}", self.app), shown);
            }
        }
        let back = |signed| Shown {
            signed,
            next: Some((100, Rule::all())),
        };
        let mut add = |name: &str, path: &str, signed: Name| {
            let path = path.strip_suffix(".list").expect("list_path ends so");
            // A newer one on its way takes this place, because it repairs those phones too.
            let path = format!("{}/{name}/{path}.next", self.app);
            all.entry(path).or_insert_with(|| back(signed));
        };
        for (name, channel) in &self.channels {
            let Some(from) = channel.back_from else {
                continue;
            };
            let lists = self.newest_lists(name, channel.at());
            for (path, signed) in self.paths_back(from) {
                // Whoever gets nothing from the newer release still has the one that was taken back.
                if lists.get(&path).is_none_or(|it| it.0 < from) {
                    add(name, &path, signed);
                }
            }
        }
        for name in self.ended.keys() {
            for (path, signed) in self.preview_ways_back(name) {
                add(name, &path, signed);
            }
        }
        all
    }

    /// What takes phones back from a release, without what would lead them to one that was taken back too, in this channel or another.
    pub fn ways_back_from(&self, release: u64) -> impl Iterator<Item = &Air> {
        let all = self.ways_back.get(&release).into_iter().flatten();
        let good = all.filter(|it| !self.taken_back.contains(&it.leads_to));
        good.map(|it| &it.air)
    }

    /// The way back from a release, by the path of the list that brought it.
    fn paths_back(&self, release: u64) -> BTreeMap<String, Name> {
        let all = self.ways_back_from(release);
        let paths = |it: &Air| {
            let (from, to, signed) = (it.from, it.to, it.signed);
            let short_name = it.short_name.clone();
            (from..=to).map(move |turn| (list_path(&short_name, turn), signed))
        };
        all.flat_map(paths).collect()
    }

    /// The ways back from what a preview gives each build.
    pub fn preview_ways_back(&self, name: &str) -> BTreeMap<String, Name> {
        let lists = self.newest_lists(name, u64::MAX).into_iter();
        let ways = lists.filter_map(|(path, (release, _))| {
            let signed = *self.paths_back(release).get(&path)?;
            Some((path, signed))
        });
        ways.collect()
    }

    pub(crate) fn lists_up_to(&self, channel_name: &str, number: u64) -> BTreeMap<String, Name> {
        let all = self.newest_lists(channel_name, number).into_iter();
        all.map(|(path, (_, signed))| (path, signed)).collect()
    }

    /// The newest list for each build, with its release, without those that this channel took back.
    fn newest_lists(&self, channel_name: &str, number: u64) -> BTreeMap<String, (u64, Name)> {
        let target_preview = preview_slug(channel_name);
        let stopped = self.channels.get(channel_name).map(|it| &it.stopped);
        let mut all = BTreeMap::new();
        for (&rel, air) in self.air.range(..=number) {
            let rel_preview = self.slips.get(&rel).and_then(|(_, s)| s.preview.as_deref());
            if rel_preview != target_preview {
                continue;
            }
            if self.taken_back.contains(&rel) && stopped.is_some_and(|it| it.contains(&rel)) {
                continue;
            }
            for it in air {
                for turn in it.from..=it.to {
                    all.insert(list_path(&it.short_name, turn), (rel, it.signed));
                }
            }
        }
        all
    }

    /// Every signed list paper currently served to phones or waiting to begin (`--at`), and what would take phones back from them.
    pub fn live_papers(&self) -> BTreeSet<Name> {
        let mut all: BTreeSet<Name> = self.shown().values().map(|it| it.signed).collect();
        for (name, channel) in &self.channels {
            if let Some(waiting) = &channel.waiting {
                all.extend(self.lists_up_to(name, waiting.release).into_values());
                all.extend(self.paths_back(waiting.release).into_values());
            }
            if preview_slug(name).is_some() {
                all.extend(self.preview_ways_back(name).into_values());
            } else {
                all.extend(self.paths_back(channel.top()).into_values());
            }
        }
        all
    }

    /// The releases with these numbers, for the names with `@`.
    pub fn sent<'a>(&self, numbers: impl IntoIterator<Item = &'a u64>) -> BTreeMap<u64, Sent> {
        let slips = numbers.into_iter().filter_map(|it| self.slips.get(it));
        let sent = slips.map(|(_, slip)| {
            let sent = Sent {
                version: slip.version.clone(),
                back_to: slip.back_to,
                preview: slip.preview.clone(),
                refresh_of: slip.refresh_of,
            };
            (slip.number, sent)
        });
        sent.collect()
    }
}

/// The changes of an app in their order, and what follows from them. Each has the SHA-256 of the one before, so the last one stands for all.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Book {
    pub state: State,
    texts: Vec<String>,
    last: Name,
}

impl Book {
    /// From the first change, which says which app it is.
    pub fn new(first: &str) -> Option<Book> {
        let entry = Entry::decode(first)?;
        let Change::App { app, key, second } = &entry.change else {
            return None;
        };
        let good = entry.number == 1 && entry.after.is_none() && is_app(app);
        good.then(|| Book {
            state: State::new(app, key, second),
            texts: vec![first.into()],
            last: sha256(first.as_bytes()),
        })
    }

    /// Reads the file `state`. One that anybody changed by hand isn't one any more.
    pub fn read(bytes: &[u8]) -> Option<Book> {
        let text = str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
        let mut texts = text.split("\n\n");
        let line = |it: &str| format!("{it}\n");
        // The last one has its line break already.
        let mut book = Book::new(&line(texts.next()?.trim_end_matches('\n')))?;
        for it in texts {
            book.add(&line(it.trim_end_matches('\n')))?;
        }
        (book.bytes() == bytes).then_some(book)
    }

    pub fn bytes(&self) -> Vec<u8> {
        let all = self.texts.iter().map(|it| format!("{it}\n"));
        all.collect::<String>().into_bytes()
    }

    /// The next change. `None` when it doesn't follow from this one.
    pub fn add(&mut self, text: &str) -> Option<()> {
        let entry = Entry::decode(text)?;
        if entry.number != self.count() + 1 || entry.after != Some(self.last) {
            return None;
        }
        self.state.apply(&entry.change, entry.at).ok()?;
        self.last = sha256(text.as_bytes());
        self.texts.push(text.into());
        Some(())
    }

    /// How many changes there were. It's the number of the last one too.
    pub fn count(&self) -> u64 {
        self.texts.len() as u64
    }

    pub fn last(&self) -> Name {
        self.last
    }

    pub fn texts(&self) -> &[String] {
        &self.texts
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = Entry> {
        let all = self.texts.iter();
        all.map(|it| Entry::decode(it).expect("it was read before"))
    }

    /// The text of the change that would come next.
    pub fn next(&self, change: Change, by: &str, at: u64) -> String {
        let entry = Entry {
            number: self.count() + 1,
            after: Some(self.last),
            at,
            by: by.into(),
            change,
        };
        entry.encode()
    }
}

fn shown_key(key: &Key) -> String {
    format!("{} {}", key.turn, hex(&key.public))
}

fn read_key(text: &str) -> Option<Key> {
    let (turn, public) = text.split_once(' ')?;
    Some(Key {
        turn: turn.parse().ok()?,
        public: unhex(public)?,
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|it| format!("{it:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let digit = |it: u8| char::from(it).to_digit(16);
    let all = pairs
        .iter()
        .map(|[a, b]| Some((digit(*a)? * 16 + digit(*b)?) as u8));
    all.collect::<Option<_>>().filter(|_| rest.is_empty())
}
