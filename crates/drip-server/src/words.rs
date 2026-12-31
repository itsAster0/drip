//! What a person reads about an app: `drip channel` and the dashboard say the same, because both ask this. Names are between backticks.

use drip_engine::release::Rule;
use drip_release::{BackTo, when};

use crate::state::{Book, Change, Channel, Shares, State, shown_span};
use crate::time::{Hours, LocalZone};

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
    hours: Option<Hours>,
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

fn to_one(shares: &Shares, rule: &Rule, hours: Option<Hours>, channel: &str) -> String {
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

/// `has release 8, version 42.6 for all phones, and release 9, version 42.7 for all phones with Android 12 or later`
pub fn has(state: &State, channel: &Channel) -> String {
    has_in(state, channel, None)
}

/// Describes who gets a release: `all phones`, `10% of them`, `all phones with Android 12 or later`,
/// or (with `channel` and `about_of_100`) ``about 10 of 100 phones of `main` with Android 12 or later``.
fn audience(share: u8, rule: &Rule, channel: Option<&str>, about_of_100: bool) -> String {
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

/// As [`has`], showing waiting moments in `zone` as well as UTC when given.
pub fn has_in(state: &State, channel: &Channel, zone: Option<&LocalZone>) -> String {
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

/// Warning when phones outside a rule have had nothing new for at least `state.remind`.
pub fn behind_warning(state: &State, name: &str, channel: &Channel, now: u64) -> Option<String> {
    let days = channel.behind_days(now, state.remind)?;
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

/// ``a release of `main` stops by itself when ..``
pub fn guarded(name: &str, channel: &Channel) -> String {
    match channel.guard {
        Some(guard) => {
            let back = match channel.revert_bad {
                true => ". Phones that have it go back by themselves",
                false => "",
            };
            format!(
                "a release of `{name}` stops by itself {}{back}",
                guard.words()
            )
        }
        None => format!("no release of `{name}` stops by itself"),
    }
}

/// The releases that were stopped in a channel, and that it could still get. One that was taken back can't go on.
pub fn stopped(channel: &Channel) -> Vec<u64> {
    let all = channel.stopped.iter().copied();
    let can = |it: &u64| *it > channel.at() && channel.back_from != Some(*it);
    let mut all: Vec<u64> = all.filter(can).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What a change does to a channel, before it's done. `then` is the state after it.
pub fn will(state: &State, then: &State, name: &str, change: &Change) -> String {
    will_in(state, then, name, change, None)
}

/// As [`will`], showing moments in `zone` as well as UTC when given.
pub fn will_in(
    state: &State,
    then: &State,
    name: &str,
    change: &Change,
    zone: Option<&LocalZone>,
) -> String {
    match change {
        Change::Switch(field, _) => {
            return crate::switches::preview(&state.switches, &then.switches, field, zone);
        }
        Change::New {
            shares,
            rule,
            hours,
            ..
        } => {
            let mut out = format!(
                "{} now\nAfter this they go to {}. Going back always goes to all phones\n",
                new_ones(state),
                to_one(shares, rule, *hours, name)
            );
            if !state.new_rule.is_empty() && rule.is_empty() {
                out += &format!(
                    "  This removes the rule (`{}`) from new releases\n",
                    state.new_rule
                );
            }
            if let Some(was) = state.new_hours
                && hours.is_none()
            {
                out += &format!("  This removes the step hours (`{was}`) from new releases\n");
            }
            return out;
        }
        Change::Remind(limit) => {
            let was = match state.remind {
                Some(secs) => format!("after {}", shown_span(secs)),
                None => "never".into(),
            };
            let is = match limit {
                Some(secs) => format!("after {}", shown_span(*secs)),
                None => "never".into(),
            };
            return format!("Now phones outside a rule warn {was}\nAfter this they warn {is}\n");
        }
        Change::Guard(..) | Change::RevertBad(..) => {
            let is = &then.channels[name];
            let was = guarded(name, &state.channels[name]);
            let has = match is.revert_bad {
                true => {
                    "Anybody can send wrong counts, so somebody could make a good release go back this way. Nothing worse than that can come of it"
                }
                false => {
                    "Whoever has the release keeps it until it's taken back here or with `drip rollback .. --send`"
                }
            };
            return format!(
                "Now {was}\nAfter this {}\n  It only stops what goes to a part of the phones. {has}\n",
                guarded(name, is)
            );
        }
        Change::Channel(_) => {
            let is = &then.channels[name];
            return format!(
                "`{name}` is a new channel, and begins with what `main` has. It {}\nIt can't be taken away again, because an app build may ask for it\n",
                has_in(then, is, zone)
            );
        }
        Change::Preview { ttl, .. } => {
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
        Change::Expire(_) => {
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
    if let Change::Revert { release, .. } = change {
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
    if matches!(change, Change::Stop(_)) {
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
    if matches!(change, Change::Cancel(_))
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
    if let Change::Share {
        rule, hours, at, ..
    } = change
    {
        if at.is_none()
            && let Some(had) = was.and_then(|it| it.going.as_ref())
        {
            if !had.rule.is_empty() && rule.is_empty() {
                out += &format!("  This removes the rule (`{}`)\n", had.rule);
            }
            if let Some(was_hours) = had.hours
                && hours.is_none()
            {
                out += &format!("  This removes the step hours (`{was_hours}`)\n");
            }
        }
        if let Some(w) = was.and_then(|it| it.waiting.as_ref()) {
            if at.is_some() {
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
    if let Change::Give {
        release,
        shares,
        rule,
        at,
        ..
    } = change
    {
        if was.is_some_and(|it| it.stopped.contains(release)) {
            out += &format!("  Release {release} was stopped here before\n");
        }
        if at.is_none()
            && let Some(warn) =
                replaced_warning(state, name, *release, shares.now == 100 && rule.is_empty())
        {
            out += &format!("  {warn}\n");
        }
        if let Some(w) = was.and_then(|it| it.waiting.as_ref()) {
            if at.is_some() {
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

/// To how many of 100 phones of the channel, before a change is done. `then` is the state after it.
pub fn phones(state: &State, then: &State, name: &str, change: &Change) -> String {
    match change {
        Change::Switch(_, action) => {
            use crate::switches::Action;
            return match action {
                Action::Set(_, p) => {
                    let who = audience(p.shares.now, &p.rule, None, true);
                    let start = if p.at.is_some() { "When it begins" } else { "At first" };
                    format!("{start}, {who} with a matching declaration use this value. Others use their own default.")
                }
                Action::Stop => "Every release returns to its own default after a good look. This also clears any plan and waiting change.".into(),
                Action::Cancel => "Only the waiting change is removed. The current value and plan stay.".into(),
                _ => String::new(),
            };
        }
        Change::New { shares, rule, .. } => {
            let who = if rule.is_empty() {
                format!("`{name}`")
            } else {
                format!("`{name}` with {}", rule.words())
            };
            return format!(
                "Nothing changes for what is there already. Of 100 phones of {who}, {} get each new release at first",
                shares.now
            );
        }
        Change::Remind(_)
        | Change::Channel(_)
        | Change::Guard(..)
        | Change::RevertBad(..)
        | Change::Preview { .. } => {
            return "No phone gets anything else because of this".into();
        }
        Change::Expire(_) => {
            let newest = state.channels.get(name).map_or(0, Channel::newest);
            return if !state.preview_ways_back(name).is_empty() {
                format!(
                    "Phones in `{name}` leave it on their next look and go back to what they had before it"
                )
            } else if newest > 0 {
                format!(
                    "Phones in `{name}` leave it on their next look and keep release {newest} until their own channel has a higher number"
                )
            } else {
                format!("Phones in `{name}` leave it on their next look")
            };
        }
        Change::Revert { release, .. } => {
            return format!(
                "Phones of `{name}` that have release {release} go back, and nobody else gets it"
            );
        }
        Change::Cancel(_) => {
            let ch = state.channels.get(name);
            let rel = ch
                .and_then(|it| it.waiting.as_ref())
                .map_or(0, |it| it.release);
            let already_going = ch
                .and_then(|it| it.going.as_ref())
                .is_some_and(|g| g.release == rel);
            return if already_going {
                format!(
                    "No phone gets anything else because of this, because the scheduled change for release {rel} hasn't begun yet"
                )
            } else {
                format!(
                    "No phone gets anything else because of this, because release {rel} hasn't begun yet"
                )
            };
        }
        Change::Give {
            shares,
            rule,
            at: Some(at),
            ..
        }
        | Change::Share {
            shares,
            rule,
            at: Some(at),
            ..
        } => {
            let release = then.channels[name]
                .waiting
                .as_ref()
                .map_or(0, |w| w.release);
            let who = audience(shares.now, rule, Some(name), true);
            return format!(
                "Nothing changes now. On {}, {who} get {}",
                when(*at),
                named(then, release)
            );
        }
        _ => {}
    }
    let (was, is) = (state.channels.get(name), &then.channels[name]);
    let mut out = match &is.going {
        Some(going) if going.rule.is_empty() => format!(
            "Of 100 phones of `{name}`, about {} get {}, and the others get {}",
            going.share,
            named(then, going.release),
            named(then, is.at())
        ),
        Some(going) if going.share == 100 => format!(
            "All phones of `{name}` with {} get {}, and the others get {}",
            going.rule.words(),
            named(then, going.release),
            named(then, is.at())
        ),
        Some(going) => format!(
            "Of 100 phones of `{name}` with {}, about {} get {}, and the others get {}",
            going.rule.words(),
            going.share,
            named(then, going.release),
            named(then, is.at())
        ),
        None => format!(
            "Of 100 phones of `{name}`, all 100 get {}",
            named(then, is.at())
        ),
    };
    // Whoever has the one on its way isn't among the others any more.
    let had = was.and_then(|it| it.going.as_ref());
    if let Some(had) = had
        && (is.newest() < had.release
            || is.going.as_ref().is_some_and(|it| {
                it.release != had.release || it.share < had.share || it.rule != had.rule
            }))
    {
        if had.rule.is_empty() {
            out += &format!(
                ". About {} of 100 may have release {} already, and keep it",
                had.share, had.release
            );
        } else {
            out += &format!(
                ". Phones with {} that took release {} already keep it",
                had.rule.words(),
                had.release
            );
        }
    }
    out
}

/// A change that was made.
pub struct Told {
    pub number: u64,
    pub at: u64,
    pub by: String,
    /// It goes on after the name: ``stopped release 4, version 1.3 in `main` ``.
    pub what: String,
}

/// All changes, the oldest first. Each is told with what was there at that time, so it says which release a stop was for.
pub fn told(book: &Book) -> Vec<Told> {
    let mut state: Option<State> = None;
    let one = |entry: crate::state::Entry| {
        let what = match (&entry.change, &mut state) {
            (Change::App { app, key, second }, none) => {
                *none = Some(State::new(app, key, second));
                "added the app".to_string()
            }
            (change, Some(state)) => {
                let before = |name: &str| {
                    let channel = state.channels.get(name);
                    named(state, channel.map_or(0, Channel::newest))
                };
                let waiting_rel = |name: &str| {
                    let w = state.channels.get(name).and_then(|it| it.waiting.as_ref());
                    w.map_or(0, |it| it.release)
                };
                let said = match change {
                    Change::Switch(name, action) => action.describe(name),
                    Change::Stop(name) => format!("stopped {} in `{name}`", before(name)),
                    Change::Revert { channel, release } => format!(
                        "took back {} in `{channel}`, so phones that have it go back",
                        named(state, *release)
                    ),
                    Change::RevertBad(name, true) => {
                        format!("let a bad release of `{name}` be taken back by itself")
                    }
                    Change::RevertBad(name, false) => {
                        format!("let a bad release of `{name}` only stop by itself")
                    }
                    Change::Guard(name, None) => {
                        format!("let no release stop by itself in `{name}`")
                    }
                    Change::Guard(name, Some(guard)) => {
                        format!(
                            "let a release stop by itself in `{name}`, {}",
                            guard.words()
                        )
                    }
                    Change::Bad {
                        channel,
                        release,
                        now,
                        before: was,
                    } => format!(
                        "{} {} in `{channel}`: {} of {} starts were bad, and {} of {} with the one before",
                        match state.takes_back_bad(channel, *release) {
                            true => "took back",
                            false => "stopped",
                        },
                        before(channel),
                        now.0,
                        now.1,
                        was.0,
                        was.1
                    ),
                    Change::Cancel(name) => {
                        format!("took back {} in `{name}`", named(state, waiting_rel(name)))
                    }
                    Change::Share {
                        channel,
                        shares,
                        rule,
                        hours,
                        at,
                    } => {
                        let when_at = at.map(|t| format!(" on {}", when(t))).unwrap_or_default();
                        format!(
                            "let {} go to {}{when_at}",
                            before(channel),
                            to_one(shares, rule, *hours, channel)
                        )
                    }
                    Change::Channel(name) => format!("made the channel `{name}`"),
                    Change::Give {
                        channel,
                        release,
                        shares,
                        rule,
                        hours,
                        at,
                    } => {
                        let when_at = at.map(|t| format!(" on {}", when(t))).unwrap_or_default();
                        format!(
                            "gave {} to {}{when_at}",
                            named(state, *release),
                            to_one(shares, rule, *hours, channel)
                        )
                    }
                    Change::New {
                        channel,
                        shares,
                        rule,
                        hours,
                    } => {
                        format!(
                            "let new releases go to {}",
                            to_one(shares, rule, *hours, channel)
                        )
                    }
                    Change::Remind(None) => "turned off reminders for phones outside a rule".into(),
                    Change::Remind(Some(secs)) => format!(
                        "set the reminder for phones outside a rule to {}",
                        shown_span(*secs)
                    ),
                    Change::Preview { channel, ttl } => {
                        if state.channels.contains_key(channel) {
                            format!("extended preview `{channel}` for {}", shown_span(*ttl))
                        } else {
                            format!("made preview `{channel}` for {}", shown_span(*ttl))
                        }
                    }
                    Change::Expire(channel) => format!("ended preview `{channel}`"),
                    Change::Forget(channel) => {
                        format!("let the way back from preview `{channel}` go")
                    }
                    Change::App { .. }
                    | Change::Release(_)
                    | Change::Step(_)
                    | Change::Begin(_) => String::new(),
                };
                let done = state.apply(change, entry.at);
                debug_assert!(done.is_ok());
                match change {
                    Change::Release(_) => made(state),
                    Change::Switch(
                        name,
                        crate::switches::Action::Begin | crate::switches::Action::Step,
                    ) => {
                        format!("{said}: {}", state.switches.status(name, None))
                    }
                    Change::Begin(name) => {
                        let ch = state.channels.get(name);
                        let going = ch.and_then(|it| it.going.as_ref());
                        let shares = match going {
                            Some(g) => Shares {
                                now: g.share,
                                then: g.then.clone(),
                            },
                            None => Shares::all(),
                        };
                        let rule = going.map_or_else(Rule::all, |it| it.rule.clone());
                        let hours = going.and_then(|it| it.hours);
                        let newest = ch.map_or(0, Channel::newest);
                        let to = to_one(&shares, &rule, hours, name);
                        format!("began {} for {to}", named(state, newest))
                    }
                    Change::Step(name) => {
                        let going = state.channels.get(name).and_then(|it| it.going.as_ref());
                        let shares = Shares {
                            now: going.map_or(100, |it| it.share),
                            then: vec![],
                        };
                        let rule = going.map_or_else(Rule::all, |it| it.rule.clone());
                        let hours = going.and_then(|it| it.hours);
                        let newest = state.channels.get(name).map_or(0, Channel::newest);
                        let to = to_one(&shares, &rule, hours, name);
                        format!("let {} go to {to}", named(state, newest))
                    }
                    _ => said,
                }
            }
            // A book begins with its app.
            (_, None) => String::new(),
        };
        Told {
            number: entry.number,
            at: entry.at,
            by: entry.by,
            what,
        }
    };
    book.entries().map(one).collect()
}

/// About the newest release.
fn made(state: &State) -> String {
    let Some((number, (_, slip))) = state.slips.last_key_value() else {
        return String::new();
    };
    let extra = match (&slip.back_to, &slip.preview, slip.refresh_of) {
        (Some(BackTo::Release(to)), _, _) => format!(", back to release {to}"),
        (Some(BackTo::App), _, _) => ", back to the app".into(),
        (_, Some(slug), _) => format!(", for preview `preview/{slug}`"),
        (_, _, Some(of)) => format!(", refresh of release {of}"),
        (None, None, None) => String::new(),
    };
    format!("made {}{extra}", named(state, *number))
}

/// `3 hours ago`, or `in 3 hours`. What is long ago has its day.
pub fn ago(at: u64, now: u64) -> String {
    let apart = at.abs_diff(now);
    let (one, unit) = match apart {
        0..60 => return "just now".into(),
        60..3_600 => (60, "minute"),
        3_600..86_400 => (3_600, "hour"),
        86_400..2_592_000 => (86_400, "day"),
        _ => return when(at),
    };
    // What comes in 5 hours and 59 minutes comes in 6 hours.
    let count = if at > now {
        apart.div_ceil(one)
    } else {
        apart / one
    };
    let end = if count == 1 { "" } else { "s" };
    if at > now {
        format!("in {count} {unit}{end}")
    } else {
        format!("{count} {unit}{end} ago")
    }
}

/// `13 kB`, never less than there is.
pub fn room(bytes: u64) -> String {
    format!("{} kB", bytes.div_ceil(1000))
}
