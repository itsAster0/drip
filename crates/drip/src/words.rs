//! What a person reads about an app: `drip channel` and the other commands use the same
//! words as the server's changes describe. Names are between backticks.

use drip_engine::release::Rule;
use drip_release::when;
use drip_server_core::{Command, Shares, State, shown_span};

use drip_server::LocalZone;

/// `release 4, version 1.3`
pub fn named(state: &State, number: u64) -> String {
    let slip = state.slips.get(&number);
    slip.map_or_else(
        || "nothing".into(),
        |it| format!("release {number}, version {}", it.1.version),
    )
}

/// ``10% of the phones of `main` with Android 12 or later, 50% after 6h, 100% after 1d (steps mon-fri 9-17 +05:30)``
pub fn shown_shares(
    shares: &Shares,
    rule: &Rule,
    hours: Option<drip_server_core::Hours>,
    channels: &[String],
) -> String {
    let channels: Vec<String> = channels.iter().map(|it| format!("`{it}`")).collect();
    let channels = channels.join(" and ");
    let with = if rule.is_empty() {
        String::new()
    } else {
        format!(" with {}", rule.words())
    };
    let now = match shares.now {
        100 => format!("all phones of {channels}{with}"),
        share => format!("{share}% of the phones of {channels}{with}"),
    };
    let then = shares.then.iter();
    let then = then.map(|it| format!(", {}% after {}", it.share, shown_span(it.wait)));
    let hours = hours.map(|h| format!(" (steps {h})")).unwrap_or_default();
    now + &then.collect::<String>() + &hours
}

fn to_one(
    shares: &Shares,
    rule: &Rule,
    hours: Option<drip_server_core::Hours>,
    channel: &str,
) -> String {
    shown_shares(shares, rule, hours, &[channel.to_string()])
}

/// Where new releases go.
pub fn new_ones(state: &State) -> String {
    format!(
        "New releases go to {}",
        to_one(
            &state.new_shares,
            &state.new_rule,
            state.new_hours,
            &state.new_to
        )
    )
}

/// Formats a moment in UTC (for the dashboard) or in both local and UTC (for `drip`).
pub fn moment(at: u64, zone: Option<&LocalZone>) -> String {
    match zone {
        Some(zone) => zone.show_both(at),
        None => when(at),
    }
}

/// Describes who gets a release: `all phones`, `10% of them`, `all phones with Android 12 or later`,
/// or (with `channel` and `about_of_100`) ``about 10 of 100 phones of `main` with Android 12 or later``.
pub(crate) fn audience(
    share: u8,
    rule: &Rule,
    channel: Option<&str>,
    about_of_100: bool,
) -> String {
    let of = channel
        .map(|name| format!(" of `{name}`"))
        .unwrap_or_default();
    let with = if rule.is_empty() {
        String::new()
    } else {
        format!(" with {}", rule.words())
    };
    match (share, rule.is_empty(), about_of_100) {
        (100, true, true) => format!("all 100 phones{of}"),
        (100, _, _) => format!("all phones{of}{with}"),
        (s, _, true) => format!("about {s} of 100 phones{of}{with}"),
        (s, true, false) => format!("{s}% of them"),
        (s, false, false) => format!("{s}% of phones{with}"),
    }
}

/// As [`has_in`], showing waiting moments in `zone` as well as UTC when given.
pub fn has_in(
    state: &State,
    channel: &drip_server_core::Channel,
    zone: Option<&LocalZone>,
) -> String {
    let mut out = match channel.at() {
        0 => "has nothing for all phones".to_string(),
        at => format!("has {} for all phones", named(state, at)),
    };
    if let Some(going) = &channel.going {
        let who = audience(going.share, &going.rule, None, false);
        out += &format!(", and {} for {who}", named(state, going.release));
        if let Some(hours) = going.hours {
            out += &format!(" (steps {hours})");
        }
        let mut since = going.since;
        for step in &going.then {
            since = since.saturating_add(step.wait);
            if let Some(hours) = going.hours {
                since = hours.next_at_or_after(since);
            }
            out += &format!(
                "\n    {}% {} later, on {}",
                step.share,
                shown_span(step.wait),
                moment(since, zone)
            );
        }
    }
    if let Some(w) = &channel.waiting {
        let who = audience(w.shares.now, &w.rule, None, false);
        let then: String = w
            .shares
            .then
            .iter()
            .map(|it| format!(", {}% after {}", it.share, shown_span(it.wait)))
            .collect();
        let hours = w.hours.map(|h| format!(" (steps {h})")).unwrap_or_default();
        out += &format!(
            "\n    waiting: {} begins on {} for {who}{then}{hours}",
            named(state, w.release),
            moment(w.at, zone)
        );
    }
    if let Some(from) = channel.back_from.filter(|it| *it > channel.at()) {
        out += &format!("\n    phones that have release {from} go back to the code before it");
    }
    out
}

/// Warning when phones outside a rule have had nothing new for at least 30 days.
pub fn behind_warning(
    state: &State,
    name: &str,
    channel: &drip_server_core::Channel,
    now: u64,
) -> Option<String> {
    let days = channel.behind_days(now, None)?;
    let end = if days == 1 { "" } else { "s" };
    let on = match channel.at() {
        0 => "no release".into(),
        at => named(state, at),
    };
    Some(format!(
        "Warning: phones of `{name}` outside of the rule have had nothing new for {days} day{end} (still on {on})"
    ))
}

/// Warning when replacing an active `.next` takes it away from phones that haven't looked yet.
pub fn replaced_warning(
    state: &State,
    name: &str,
    new_release: u64,
    new_is_all: bool,
) -> Option<String> {
    if new_is_all {
        return None;
    }
    let channel = state.channels.get(name)?;
    let Some(was) = &channel.going else {
        let from = channel.back_from.filter(|it| *it > channel.at())?;
        return Some(format!(
            "Phones that still have release {from} only go back to the code before it until this one is on its way, and then they wait for this one"
        ));
    };
    if was.release == new_release {
        return None;
    }
    let stay = match state.channels[name].at() {
        0 => "no release".into(),
        at => named(state, at),
    };
    let who = if was.rule.is_empty() {
        "Phones that haven't looked yet".to_string()
    } else {
        format!("Phones with {} that haven't looked yet", was.rule.words())
    };
    Some(format!(
        "{who} won't get {} any more and stay on {stay}",
        named(state, was.release)
    ))
}

/// The releases that were stopped in a channel, and that it could still get. One that was taken back can't go on.
pub fn stopped(channel: &drip_server_core::Channel) -> Vec<u64> {
    let all = channel.stopped.iter().copied();
    let can = |it: &u64| *it > channel.at() && channel.back_from != Some(*it);
    let mut all: Vec<u64> = all.filter(can).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What a change does to a channel, before it's done. `then` is the state after it.
#[allow(clippy::too_many_arguments)]
pub fn will_in(
    state: &State,
    then: &State,
    name: &str,
    command: &Command,
    zone: Option<&LocalZone>,
) -> String {
    match command {
        Command::Defaults(rollout) => {
            let mut out = format!(
                "{} now\nAfter this they go to {}. Going back always goes to all phones\n",
                new_ones(state),
                to_one(&rollout.shares, &rollout.rule, rollout.hours, name)
            );
            if !state.new_rule.is_empty() && rollout.rule.is_empty() {
                out += &format!(
                    "  This removes the rule (`{}`) from new releases\n",
                    state.new_rule
                );
            }
            if let Some(was) = state.new_hours
                && rollout.hours.is_none()
            {
                out += &format!("  This removes the step hours (`{was}`) from new releases\n");
            }
            return out;
        }
        Command::Create => {
            let is = &then.channels[name];
            return format!(
                "`{name}` is a new channel, and begins with what `main` has. It {}\nIt can't be taken away again, because an app build may ask for it\n",
                has_in(then, is, zone)
            );
        }
        Command::Preview(ttl) => {
            let is = &then.channels[name];
            let end = is.expires_at.unwrap_or(0);
            return match state.channels.get(name).and_then(|it| it.expires_at) {
                Some(old_end) => format!(
                    "Now `{name}` ends on {}\nAfter this `{name}` ends on {} (in {})\n",
                    moment(old_end, zone),
                    moment(end, zone),
                    shown_span(*ttl)
                ),
                None => format!(
                    "`{name}` is a new preview channel, ending on {} (in {})\n",
                    moment(end, zone),
                    shown_span(*ttl)
                ),
            };
        }
        Command::Expire => {
            let was = state.channels.get(name);
            let mut out = String::new();
            if let Some(was) = was {
                let end = was
                    .expires_at
                    .map(|t| format!(", ending on {}", moment(t, zone)))
                    .unwrap_or_default();
                out += &format!("Now `{name}` {}{end}\n", has_in(state, was, zone));
            }
            let then = match state.preview_ways_back(name).is_empty() {
                true => "keep what they have until their own channel has a higher number",
                false => {
                    "go back to what they had before it. Those that look only after 7 days keep it until their own channel has a higher number"
                }
            };
            out += &format!(
                "After this `{name}` is ended.\n  Phones that joined `{name}` leave it on their next look and {then}\n"
            );
            return out;
        }
        _ => {}
    }
    let (was, is) = (state.channels.get(name), &then.channels[name]);
    let mut out = String::new();
    if let Some(was) = was {
        out += &format!("Now `{name}` {}\n", has_in(state, was, zone));
    }
    out += &format!("After this `{name}` {}\n", has_in(then, is, zone));
    let stopped = is.stopped.last().copied().unwrap_or(0);
    if let Command::Revert(release) = command {
        out += &format!(
            "  Phones that have release {release} already go back to the code before it, the next time that they look and start. What people saved stays\n  Nobody gets release {release} any more. The next release ends this, so repair the app first\n"
        );
        let without = without_way(then, *release);
        if !without.is_empty() {
            out += &format!(
                "  Builds with the short name {} have no way back and keep it. `drip rollback .. --send` repairs those\n",
                without.join(", ")
            );
        }
        let others: Vec<String> = then
            .still_gives(*release)
            .iter()
            .map(|it| format!("`{it}`"))
            .collect();
        if !others.is_empty() {
            out += &format!(
                "  Release {release} stays in {}. Take it back there too\n",
                others.join(" and ")
            );
        }
    }
    if matches!(command, Command::Stop) {
        let repairs = match state.can_take_back(name) {
            Ok(it) if it == stopped => "Taking the release back (`--revert`) repairs those",
            _ => "`drip rollback .. --send` repairs those",
        };
        out += &format!(
            "  Phones that have release {stopped} already keep it, because they never take an older one. {repairs}\n"
        );
        if let Some(w) = was.and_then(|it| it.waiting.as_ref()) {
            if is.waiting.is_none() {
                out += &format!(
                    "  This also takes back the scheduled change for release {}\n",
                    w.release
                );
            } else {
                out += &format!(
                    "  Release {} still begins on {}. Use `--cancel` to take it back\n",
                    w.release,
                    moment(w.at, zone)
                );
            }
        }
    }
    if matches!(command, Command::Cancel)
        && let Some(w) = was.and_then(|it| it.waiting.as_ref())
    {
        let already_going = was
            .and_then(|it| it.going.as_ref())
            .is_some_and(|g| g.release == w.release);
        if already_going {
            out += &format!(
                "  This takes back the scheduled change for release {}; phones that already have it keep it, and the current rollout goes on\n",
                w.release
            );
        } else {
            out += &format!(
                "  Release {} hadn't begun yet, so no phone has it\n",
                w.release
            );
        }
    }
    let rollout = match command {
        Command::Share(rollout) | Command::Give { rollout, .. } => Some(rollout),
        _ => None,
    };
    if let Some(rollout) = rollout {
        let Command::Share(_) = command else {
            if let Command::Give {
                release,
                rollout: given,
            } = command
            {
                if was.is_some_and(|it| it.stopped.contains(release)) {
                    out += &format!("  Release {release} was stopped here before\n");
                }
                if given.at.is_none()
                    && let Some(warn) = replaced_warning(
                        state,
                        name,
                        *release,
                        given.shares.now == 100 && given.rule.is_empty(),
                    )
                {
                    out += &format!("  {warn}\n");
                }
                if let Some(w) = was.and_then(|it| it.waiting.as_ref()) {
                    if given.at.is_some() {
                        out += &format!(
                            "  This replaces waiting {}, which was going to begin on {}\n",
                            named(state, w.release),
                            moment(w.at, zone)
                        );
                    } else if is.waiting.is_none() {
                        out += &format!(
                            "  This also takes back {}, which was waiting to begin on {}\n",
                            named(state, w.release),
                            moment(w.at, zone)
                        );
                    }
                }
            }
            return out;
        };
        let _ = rollout;
        let Command::Share(given) = command else {
            unreachable!()
        };
        if given.at.is_none()
            && let Some(had) = was.and_then(|it| it.going.as_ref())
        {
            if !had.rule.is_empty() && given.rule.is_empty() {
                out += &format!("  This removes the rule (`{}`)\n", had.rule);
            }
            if let Some(was_hours) = had.hours
                && given.hours.is_none()
            {
                out += &format!("  This removes the step hours (`{was_hours}`)\n");
            }
        }
        if let Some(w) = was.and_then(|it| it.waiting.as_ref()) {
            if given.at.is_some() {
                out += &format!(
                    "  This replaces waiting {}, which was going to begin on {}\n",
                    named(state, w.release),
                    moment(w.at, zone)
                );
            } else if is.waiting.is_none() {
                out += &format!(
                    "  This also takes back the scheduled change for {}, which was waiting to begin on {}\n",
                    named(state, w.release),
                    moment(w.at, zone)
                );
            }
        }
    }
    out
}

/// The short names of the builds that got this release and can't go back from it by themselves.
fn without_way(state: &State, release: u64) -> Vec<&str> {
    let got = state.air.get(&release).into_iter().flatten();
    let got = got.map(|it| it.short_name.as_str());
    got.filter(|name| {
        let mut back = state.ways_back_from(release);
        !back.any(|it| it.short_name == *name)
    })
    .collect()
}

/// `13 kB`, never less than there is.
pub fn room(bytes: u64) -> String {
    format!("{} kB", bytes.div_ceil(1000))
}
