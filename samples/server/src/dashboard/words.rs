//! The words that the dashboard and the command line share.
use drip_engine::release::Rule;
use drip_release::when;
use drip_server_core::{Channel, Query, State, View};
use drip_server_core::{Hours, MAIN, Shares, shown_span};

pub(crate) const REMIND: u64 = 30 * 86_400;

/// `release 4, version 1.3`
pub(crate) fn named(state: &State, number: u64) -> String {
    state.slips.get(&number).map_or_else(
        || "nothing".into(),
        |(_, slip)| format!("release {number}, version {}", slip.version),
    )
}

/// ``10% of the phones of `main` with Android 12 or later, 50% after 6h, 100% after 1d (steps mon-fri 9-17 +05:30)``
pub(crate) fn shown_shares(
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
    let then = shares
        .then
        .iter()
        .map(|it| format!(", {}% after {}", it.share, shown_span(it.wait)));
    let hours = hours.map(|h| format!(" (steps {h})")).unwrap_or_default();
    now + &then.collect::<String>() + &hours
}

pub(crate) fn to_one(shares: &Shares, rule: &Rule, hours: Option<Hours>, channel: &str) -> String {
    shown_shares(shares, rule, hours, &[channel.to_string()])
}

pub(crate) fn new_ones(state: &State) -> String {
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

pub(crate) fn audience(share: u8, rule: &Rule, channel: Option<&str>, about_of_100: bool) -> String {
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

pub(crate) fn has(state: &State, channel: &Channel) -> String {
    has_in(state, channel, None)
}

pub(crate) fn has_in(
    state: &State,
    channel: &Channel,
    _zone: Option<&()>,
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
                when(since)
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
            when(w.at)
        );
    }
    if let Some(from) = channel.back_from.filter(|it| *it > channel.at()) {
        out += &format!("\n    phones that have release {from} go back to the code before it");
    }
    out
}

pub(crate) fn behind_warning(state: &State, name: &str, channel: &Channel, now: u64) -> Option<String> {
    let days = channel.behind_days(now, Some(REMIND))?;
    let end = if days == 1 { "" } else { "s" };
    let on = match channel.at() {
        0 => "no release".into(),
        at => named(state, at),
    };
    Some(format!(
        "Warning: phones of `{name}` outside of the rule have had nothing new for {days} day{end} (still on {on})"
    ))
}

/// The releases that were stopped in a channel, and that it could still get.
pub(crate) fn stopped(channel: &Channel) -> Vec<u64> {
    let mut all: Vec<u64> = channel
        .stopped
        .iter()
        .copied()
        .filter(|it| *it > channel.at() && channel.back_from != Some(*it))
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// `3 hours ago`, or `in 3 hours`. What is long ago has its day.
pub(crate) fn ago(at: u64, now: u64) -> String {
    let apart = at.abs_diff(now);
    let (one, unit) = match apart {
        0..60 => return "just now".into(),
        60..3_600 => (60, "minute"),
        3_600..86_400 => (3_600, "hour"),
        86_400..2_592_000 => (86_400, "day"),
        _ => return when(at),
    };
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

pub(crate) fn day(at: u64, now: u64) -> String {
    let ago = ago(at, now);
    if at > now + 60 || ago == when(at) {
        return format!("on {}", when(at));
    }
    format!("{ago}, on {}", when(at))
}

pub(crate) fn room(bytes: u64) -> String {
    format!("{} kB", bytes.div_ceil(1000))
}

pub(crate) fn places(state: &State, number: u64) -> String {
    let place = |(name, channel): (&String, &Channel)| {
        let going = channel.going.as_ref().filter(|it| it.release == number);
        match going {
            Some(it) if it.rule.is_empty() => {
                Some(format!("{}% of the phones of `{name}`", it.share))
            }
            Some(it) if it.share == 100 => {
                Some(format!("all phones of `{name}` with {}", it.rule.words()))
            }
            Some(it) => Some(format!(
                "{}% of the phones of `{name}` with {}",
                it.share,
                it.rule.words()
            )),
            None if channel.at() == number => Some(format!("all phones of `{name}`")),
            None => None,
        }
    };
    let live: Vec<String> = state.channels.iter().filter_map(place).collect();
    let waiting: Vec<String> = state
        .channels
        .iter()
        .filter_map(|(name, channel)| {
            let w = channel.waiting.as_ref().filter(|it| it.release == number)?;
            Some(format!("`{name}` on {}", when(w.at)))
        })
        .collect();
    let mut parts = vec![];
    if !live.is_empty() {
        parts.push(format!("Now for {}", live.join(", and ")));
    }
    if !waiting.is_empty() {
        parts.push(format!("Waiting for {}", waiting.join(", and ")));
    }
    parts.join(". ")
}

/// The time from an app view, or the same answer without needing a right to that app.
pub(crate) fn clock(caller: &drip_server_core::Context<'_>) -> u64 {
    if let Ok(View::Apps(apps)) = caller.state(Query::Apps)
        && let Some(app) = apps.first()
        && let Ok(View::App { now, .. }) = caller.state(Query::App(app))
    {
        return now;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn main_name() -> &'static str {
    MAIN
}
