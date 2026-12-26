//! What a person reads about an app: `drip channel` and the dashboard say the same, because both ask this. Names are between backticks.

use drip_release::when;

use crate::state::{Book, Change, Channel, Shares, State, shown_span};

/// `release 4, version 1.3`
pub fn named(state: &State, number: u64) -> String {
    let slip = state.slips.get(&number);
    slip.map_or_else(
        || "nothing".into(),
        |it| format!("release {number}, version {}", it.1.version),
    )
}

/// ``10% of the phones of `main`, 50% after 6h, 100% after 1d``
pub fn shown_shares(shares: &Shares, channels: &[String]) -> String {
    let channels: Vec<String> = channels.iter().map(|it| format!("`{it}`")).collect();
    let channels = channels.join(" and ");
    let now = match shares.now {
        100 => format!("all phones of {channels}"),
        share => format!("{share}% of the phones of {channels}"),
    };
    let then = shares.then.iter();
    let then = then.map(|it| format!(", {}% after {}", it.share, shown_span(it.wait)));
    now + &then.collect::<String>()
}

fn to_one(shares: &Shares, channel: &str) -> String {
    shown_shares(shares, &[channel.to_string()])
}

/// Where new releases go.
pub fn new_ones(state: &State) -> String {
    format!(
        "New releases go to {}",
        to_one(&state.new_shares, &state.new_to)
    )
}

/// `has release 8, version 42.6 for all phones, and release 9, version 42.7 for 10% of them`, and a line for each step that follows.
pub fn has(state: &State, channel: &Channel) -> String {
    let mut out = match channel.at() {
        0 => "has nothing for all phones".to_string(),
        at => format!("has {} for all phones", named(state, at)),
    };
    if let Some(going) = &channel.going {
        out += &format!(
            ", and {} for {}% of them",
            named(state, going.release),
            going.share
        );
        let mut since = going.since;
        for step in &going.then {
            since = since.saturating_add(step.wait);
            out += &format!(
                "\n    {}% {} later, on {}",
                step.share,
                shown_span(step.wait),
                when(since)
            );
        }
    }
    out
}

/// The releases that were stopped in a channel, and that it could still get.
pub fn stopped(channel: &Channel) -> Vec<u64> {
    let all = channel.stopped.iter().copied();
    let mut all: Vec<u64> = all.filter(|it| *it > channel.at()).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What a change does to a channel, before it's done. `then` is the state after it.
pub fn will(state: &State, then: &State, name: &str, change: &Change) -> String {
    let (was, is) = (state.channels.get(name), &then.channels[name]);
    let mut out = String::new();
    if let Some(was) = was {
        out += &format!("Now `{name}` {}\n", has(state, was));
    }
    match change {
        Change::New { shares, .. } => {
            return format!(
                "{} now\nAfter this they go to {}. Going back always goes to all phones\n",
                new_ones(state),
                to_one(shares, name)
            );
        }
        Change::Channel(_) => {
            return format!(
                "`{name}` is a new channel, and begins with what `main` has. It {}\nIt can't be taken away again, because an app build may ask for it\n",
                has(then, is)
            );
        }
        _ => {}
    }
    out += &format!("After this `{name}` {}\n", has(then, is));
    let stopped = is.stopped.last().copied().unwrap_or(0);
    if matches!(change, Change::Stop(_)) {
        out += &format!(
            "  Phones that have release {stopped} already keep it, because they never take an older one. `drip rollback .. --send` repairs those\n"
        );
    }
    if let Change::Give { release, .. } = change
        && was.is_some_and(|it| it.stopped.contains(release))
    {
        out += &format!("  Release {release} was stopped here before\n");
    }
    out
}

/// To how many of 100 phones of the channel, before a change is done. `then` is the state after it.
pub fn phones(state: &State, then: &State, name: &str, change: &Change) -> String {
    let (was, is) = (state.channels.get(name), &then.channels[name]);
    match change {
        Change::New { shares, .. } => {
            return format!(
                "Nothing changes for what is there already. Of 100 phones of `{name}`, {} get each new release at first",
                shares.now
            );
        }
        Change::Channel(_) => return "No phone gets anything else because of this".into(),
        _ => {}
    }
    let mut out = match &is.going {
        Some(going) => format!(
            "Of 100 phones of `{name}`, about {} get {}, and the others get {}",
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
        && (is.newest() < had.release || is.going.as_ref().is_some_and(|it| it.share < had.share))
    {
        out += &format!(
            ". About {} of 100 may have release {} already, and keep it",
            had.share, had.release
        );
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
                let said = match change {
                    Change::Stop(name) => format!("stopped {} in `{name}`", before(name)),
                    Change::Share { channel, shares } => {
                        format!("let {} go to {}", before(channel), to_one(shares, channel))
                    }
                    Change::Channel(name) => format!("made the channel `{name}`"),
                    Change::Give {
                        channel,
                        release,
                        shares,
                    } => format!(
                        "gave {} to {}",
                        named(state, *release),
                        to_one(shares, channel)
                    ),
                    Change::New { channel, shares } => {
                        format!("let new releases go to {}", to_one(shares, channel))
                    }
                    Change::App { .. } | Change::Release(_) | Change::Step(_) => String::new(),
                };
                let done = state.apply(change, entry.at);
                debug_assert!(done.is_ok());
                match change {
                    Change::Release(_) => made(state),
                    Change::Step(name) => {
                        let going = state.channels.get(name).and_then(|it| it.going.as_ref());
                        let shares = Shares {
                            now: going.map_or(100, |it| it.share),
                            then: vec![],
                        };
                        let newest = state.channels.get(name).map_or(0, Channel::newest);
                        let to = to_one(&shares, name);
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
    let back = slip.back_to.map(|it| format!(", back to release {it}"));
    format!("made {}{}", named(state, *number), back.unwrap_or_default())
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
