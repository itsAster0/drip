//! What an app's channels give to phones, worked out from its changes. A change is one file in the log, and that file is the one step that
//! counts. The file `state` is all of them joined, so that nobody has to read a thousand files. `docs/server.md` has the bytes.

use std::collections::BTreeMap;
use std::fmt::{self, Write};

use drip_engine::release::{Key, Name, list_path, sha256};
use drip_release::{Air, Known, Sent, Slip};

/// The most steps of a plan.
const MAX_STEPS: usize = 10;
/// The longest that one step may wait.
const MAX_WAIT: u64 = 90 * 86_400;
/// The channel that every app has.
pub const MAIN: &str = "main";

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

/// Whether a phone can have this as its channel: it's a folder on the server.
pub fn is_channel(name: &str) -> bool {
    let good = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    (1..=30).contains(&name.len()) && !name.starts_with('-') && name.bytes().all(good)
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
    },
    /// The release that a channel is getting goes to more phones, or to fewer that don't have it yet.
    Share {
        channel: String,
        shares: Shares,
    },
    /// The channel has what it had before its newest release.
    Stop(String),
    /// The next step of a plan. The program does this itself.
    Step(String),
    /// Where new releases go, and how.
    New {
        channel: String,
        shares: Shares,
    },
}

/// A release that was taken.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Landed {
    /// The slip with its signature, as it came.
    pub signed: Vec<u8>,
    pub key: Key,
    pub air: Vec<Air>,
    /// The bytes that only this release brought.
    pub room: u64,
}

impl Change {
    /// Without what only the program writes. This is how a change comes from outside, too.
    pub fn encode(&self) -> String {
        match self {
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
                for air in &it.air {
                    let _ = writeln!(
                        out,
                        "air {} {} {} {}",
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
            } => format!("give {channel} {release} {shares}\n"),
            Change::Share { channel, shares } => format!("share {channel} {shares}\n"),
            Change::Stop(channel) => format!("stop {channel}\n"),
            Change::Step(channel) => format!("step {channel}\n"),
            Change::New { channel, shares } => format!("new {channel} {shares}\n"),
        }
    }

    pub fn decode(text: &str) -> Option<Change> {
        let (first, more) = text.split_once('\n')?;
        let (what, rest) = first.split_once(' ')?;
        let two = |text: &str| {
            let (a, b) = text.split_once(' ')?;
            Some((a.to_string(), b.to_string()))
        };
        let mut more = more.lines();
        let mut line = |name: &str| more.next()?.strip_prefix(name)?.strip_prefix(' ');
        let change = match what {
            "app" => Change::App {
                app: rest.into(),
                key: read_key(line("key")?)?,
                second: unhex(line("second")?)?,
            },
            "release" => {
                let key = read_key(line("key")?)?;
                let room = line("room")?.parse().ok()?;
                let air = more.map(|line| {
                    let words: Vec<&str> = line.strip_prefix("air ")?.split(' ').collect();
                    let [short_name, from, to, signed] = words[..] else {
                        return None;
                    };
                    Some(Air {
                        short_name: short_name.into(),
                        from: from.parse().ok()?,
                        to: to.parse().ok()?,
                        signed: Name::read(signed)?,
                    })
                });
                Change::Release(Box::new(Landed {
                    signed: unhex(rest)?,
                    key,
                    air: air.collect::<Option<_>>()?,
                    room,
                }))
            }
            "channel" => Change::Channel(rest.into()),
            "give" => {
                let (channel, rest) = two(rest)?;
                let (release, shares) = two(&rest)?;
                Change::Give {
                    channel,
                    release: release.parse().ok()?,
                    shares: Shares::read(&shares).ok()?,
                }
            }
            "share" | "new" => {
                let (channel, shares) = two(rest)?;
                let shares = Shares::read(&shares).ok()?;
                match what {
                    "new" => Change::New { channel, shares },
                    _ => Change::Share { channel, shares },
                }
            }
            "stop" => Change::Stop(rest.into()),
            "step" => Change::Step(rest.into()),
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
    /// The releases that went to all phones and weren't stopped, the newest last.
    pub had: Vec<u64>,
    /// One that goes to a share of them.
    pub going: Option<Going>,
    pub stopped: Vec<u64>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Going {
    pub release: u64,
    pub share: u8,
    /// When it got this share.
    pub since: u64,
    pub then: Vec<Step>,
}

impl Channel {
    /// What all phones get.
    pub fn at(&self) -> u64 {
        self.had.last().copied().unwrap_or(0)
    }

    pub fn newest(&self) -> u64 {
        self.going.as_ref().map_or(self.at(), |it| it.release)
    }

    fn give(&mut self, release: u64, shares: &Shares, now: u64) {
        self.going = None;
        if shares.now == 100 {
            self.had.push(release);
        } else {
            self.going = Some(Going {
                release,
                share: shares.now,
                since: now,
                then: shares.then.clone(),
            });
        }
    }

    /// When the next step of its plan is due.
    pub fn due(&self) -> Option<u64> {
        let going = self.going.as_ref()?;
        Some(going.since.saturating_add(going.then.first()?.wait))
    }
}

/// All that follows from the changes of an app.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct State {
    pub app: String,
    pub key: Key,
    pub second: Vec<u8>,
    /// By number, with the SHA-256 of the signed slip.
    pub slips: BTreeMap<u64, (Name, Slip)>,
    pub air: BTreeMap<u64, Vec<Air>>,
    pub channels: BTreeMap<String, Channel>,
    /// Where new releases go, and how.
    pub new_to: String,
    pub new_shares: Shares,
    /// The bytes of all modules.
    pub room: u64,
}

/// A file that phones ask for: which signed list is in it, and for how many of them it is. Without a share it's for all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shown {
    pub signed: Name,
    pub share: Option<u8>,
}

impl State {
    pub(crate) fn new(app: &str, key: &Key, second: &[u8]) -> Self {
        State {
            app: app.into(),
            key: key.clone(),
            second: second.into(),
            slips: BTreeMap::new(),
            air: BTreeMap::new(),
            channels: BTreeMap::from([(MAIN.into(), Channel::default())]),
            new_to: MAIN.into(),
            new_shares: Shares::all(),
            room: 0,
        }
    }

    pub fn known(&self) -> Known<'_> {
        Known {
            app: &self.app,
            key: &self.key,
            second: &self.second,
            slips: &self.slips,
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

    /// Does one change, or says why it can't be. Whoever asks first and the program that does it both use this.
    pub fn apply(&mut self, change: &Change, now: u64) -> Result<(), String> {
        match change {
            Change::App { .. } => return Err(format!("{} is here already", self.app)),
            Change::Release(it) => self.land(it, now)?,
            Change::Channel(name) => {
                if !is_channel(name) {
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
            Change::Give {
                channel: name,
                release,
                shares,
            } => {
                let there = self.slips.contains_key(release);
                let channel = self.channel(name)?;
                if !there {
                    return Err(format!("There is no release {release} here"));
                }
                if *release <= channel.at() {
                    return Err(format!(
                        "`{name}` has release {} for all phones, and they take no older one\n  Fix: `drip rollback .. --send` makes a new release with the old code",
                        channel.at()
                    ));
                }
                channel.give(*release, shares, now);
            }
            Change::Share {
                channel: name,
                shares,
            } => {
                let channel = self.channel(name)?;
                let Some(going) = &channel.going else {
                    return Err(format!(
                        "`{name}` has release {} for all phones already, so there is nothing to share out",
                        channel.at()
                    ));
                };
                channel.give(going.release, shares, now);
            }
            Change::Stop(name) => {
                let channel = self.channel(name)?;
                let stopped = match channel.going.take() {
                    Some(going) => Some(going.release),
                    None => channel.had.pop(),
                };
                let stopped = stopped.ok_or_else(|| format!("`{name}` has no release to stop"))?;
                channel.stopped.push(stopped);
            }
            Change::Step(name) => {
                let channel = self.channel(name)?;
                let going = channel.going.clone();
                let (release, mut then) = going.map(|it| (it.release, it.then)).unwrap_or_default();
                if then.is_empty() {
                    return Err(format!("`{name}` has no plan"));
                }
                let next = Shares {
                    now: then.remove(0).share,
                    then,
                };
                channel.give(release, &next, now);
            }
            Change::New { channel, shares } => {
                self.channel(channel)?;
                self.new_to.clone_from(channel);
                self.new_shares.clone_from(shares);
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
        for name in self.lands_in(&slip) {
            let shares = self.shares_of(&slip);
            self.channel(&name)?.give(number, &shares, now);
        }
        self.slips.insert(number, (sha256(&it.signed), slip));
        self.air.insert(number, it.air.clone());
        self.key = it.key.clone();
        self.room += it.room;
        Ok(())
    }

    /// The channels that a new release goes to. One that goes back is for each channel where phones may have what it undoes, or a repair
    /// would only reach those who try things first.
    pub fn lands_in(&self, slip: &Slip) -> Vec<String> {
        let Some(back) = slip.back_to else {
            return vec![self.new_to.clone()];
        };
        let undone = |it: &Channel| {
            // Phones that took a stopped one keep it, and wait for this.
            let top = it.stopped.iter().fold(it.newest(), |a, b| a.max(*b));
            let slip = self.slips.get(&top);
            top > back && slip.and_then(|it| it.1.back_to) != Some(back)
        };
        let all = self.channels.iter().filter(|(_, it)| undone(it));
        all.map(|(name, _)| name.clone()).collect()
    }

    /// Going back is a repair, so it doesn't wait for a plan.
    pub fn shares_of(&self, slip: &Slip) -> Shares {
        match slip.back_to {
            Some(_) => Shares::all(),
            None => self.new_shares.clone(),
        }
    }

    /// Every file that phones ask for, by its path. A build that a release has nothing for goes on with the newest that there is for it.
    pub fn shown(&self) -> BTreeMap<String, Shown> {
        let mut all = BTreeMap::new();
        for (name, channel) in &self.channels {
            let lists = self.lists_up_to(channel.at());
            if let Some(going) = &channel.going {
                for (path, signed) in self.lists_up_to(going.release) {
                    if lists.get(&path) != Some(&signed) {
                        let path = path.strip_suffix(".list").expect("list_path ends so");
                        let share = Some(going.share);
                        let path = format!("{}/{name}/{path}.next", self.app);
                        all.insert(path, Shown { signed, share });
                    }
                }
            }
            for (path, signed) in lists {
                let shown = Shown {
                    signed,
                    share: None,
                };
                all.insert(format!("{}/{name}/{path}", self.app), shown);
            }
        }
        all
    }

    fn lists_up_to(&self, number: u64) -> BTreeMap<String, Name> {
        let mut all = BTreeMap::new();
        for it in self.air.range(..=number).flat_map(|it| it.1) {
            for turn in it.from..=it.to {
                all.insert(list_path(&it.short_name, turn), it.signed);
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
