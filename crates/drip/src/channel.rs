//! `drip channel`: what the server gives to phones, and changes of that. The server works out the same with the same code, so what is said
//! before is what happens.

use crate::release::{Kept, Result, folder_of, one, say};
use crate::rollback::ask;
use crate::send::described;
use crate::server::{Server, shown_shares};
use drip_release::{History, when};
use drip_server::{Book, Change, Channel, Shares, State, shown_span};
use std::path::Path;

/// The last changes that are shown.
const SHOWN: usize = 5;

#[derive(Default)]
struct Asked {
    words: Vec<String>,
    share: Option<String>,
    stop: bool,
    new: bool,
    add: bool,
    yes: bool,
}

/// What follows `drip channel`. `None` when it isn't as the help says.
pub fn command(args: &[String]) -> Option<bool> {
    let mut asked = Asked::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--share" if asked.share.is_none() => asked.share = Some(args.next()?.clone()),
            "--stop" => asked.stop = true,
            "--new" => asked.new = true,
            "--add" => asked.add = true,
            "--yes" => asked.yes = true,
            flag if flag.starts_with('-') => return None,
            _ => asked.words.push(arg.clone()),
        }
    }
    let one_way = [asked.stop, asked.new, asked.add, asked.words.len() == 3];
    let ways = one_way.iter().filter(|it| **it).count();
    let shares = asked.share.is_some() && (asked.stop || asked.add);
    let bare = asked.words.len() == 1 && (ways > 0 || asked.share.is_some());
    if !(1..=3).contains(&asked.words.len()) || ways > 1 || shares || bare {
        return None;
    }
    Some(say(channel(&asked)))
}

fn channel(asked: &Asked) -> Result<String> {
    let project = folder_of(&asked.words[0]);
    let kept = Kept::read(&project.join("release"))?;
    let (server, book) = online(project, &kept)?.ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })?;
    let state = &book.state;
    let Some(name) = asked.words.get(1) else {
        return Ok(shown(&book));
    };
    let shares = |text: &Option<String>| match text {
        Some(text) => Shares::read(text).map_err(one),
        None => Ok(Shares::all()),
    };
    let change = if asked.add {
        Change::Channel(name.clone())
    } else if asked.stop {
        Change::Stop(name.clone())
    } else if asked.new {
        Change::New {
            channel: name.clone(),
            shares: shares(&asked.share)?,
        }
    } else if let Some(release) = asked.words.get(2) {
        let history = History::new(state.sent(state.slips.keys()));
        Change::Give {
            channel: name.clone(),
            release: find(release, &history, Some(state))?,
            shares: shares(&asked.share)?,
        }
    } else if asked.share.is_some() {
        Change::Share {
            channel: name.clone(),
            shares: shares(&asked.share)?,
        }
    } else {
        let channel = state.see(name).map_err(one)?;
        return Ok(format!("`{name}` {}\n", has(state, channel)));
    };
    let mut then = state.clone();
    then.apply(&change, crate::release::now()).map_err(one)?;
    println!("{}", will(state, &then, name, &change).trim_end());
    if !asked.yes {
        ask("Do it?")?;
    }
    let late = server.change(book.count(), &change)?;
    Ok(format!("{late}Done\n"))
}

/// The server of a project, with what it knows. The app is that of the releases here.
fn online(project: &Path, kept: &Kept) -> Result<Option<(Server, Book)>> {
    let builds = kept.builds.iter().map(|it| &it.app.list);
    let mut all = builds.chain(&kept.sent);
    let app = all.next().map(|it| it.app.clone());
    let app = app.ok_or_else(|| {
        one(
            "Nothing was released here yet\n  Fix: `drip sync` gets what others have released"
                .into(),
        )
    })?;
    let Some(server) = Server::of(project, &app)? else {
        return Ok(None);
    };
    let book = server.book(kept.last_key())?;
    let book = book.ok_or_else(|| {
        one(format!(
            "{} doesn't know {app} yet\n  Fix: `drip release .. --send` brings it there",
            server.address
        ))
    })?;
    Ok(Some((server, book)))
}

/// What the server knows, when this name needs it: `beta@-1` does, and `@-1` doesn't.
pub fn state_for(name: &str, project: &Path, kept: &Kept) -> Result<Option<State>> {
    if !name.contains('@') || name.starts_with('@') {
        return Ok(None);
    }
    Ok(online(project, kept)?.map(|it| it.1.state))
}

/// The release with this name. `beta@` is what the channel `beta` got last, also when only a part of the phones has it, and `beta@-1` the good
/// one before it there.
pub fn find(name: &str, history: &History, state: Option<&State>) -> Result<u64> {
    if let (Some((channel, back)), Some(state)) = (name.split_once('@'), state)
        && !channel.is_empty()
    {
        let there = state.see(channel).map_err(one)?;
        let going = there.going.iter().map(|it| &it.release);
        let sent = state.sent(there.had.iter().chain(going));
        if sent.is_empty() {
            return Err(one(format!("`{channel}` has no release yet")));
        }
        return History::new(sent).find(&format!("@{back}")).map_err(one);
    }
    history.find(name).map_err(one)
}

fn named(state: &State, number: u64) -> String {
    let slip = state.slips.get(&number);
    slip.map_or_else(
        || "nothing".into(),
        |it| format!("release {number}, version {}", it.1.version),
    )
}

/// `has release 8, version 42.6, for all phones, and release 9, version 42.7, for 10% of them. 50% after 6h`
fn has(state: &State, channel: &Channel) -> String {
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
            since += step.wait;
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

/// What a change does, before it's done.
fn will(state: &State, then: &State, name: &str, change: &Change) -> String {
    let (was, is) = (state.channels.get(name), &then.channels[name]);
    let mut out = String::new();
    if let Some(was) = was {
        out += &format!("Now `{name}` {}\n", has(state, was));
    }
    match change {
        Change::New { shares, .. } => {
            let before = shown_shares(&state.new_shares, std::slice::from_ref(&state.new_to));
            let after = shown_shares(shares, &[name.to_string()]);
            return format!(
                "New releases go to {before} now\nAfter this they go to {after}. Going back always goes to all phones\n",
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

/// Everything about an app.
fn shown(book: &Book) -> String {
    let state = &book.state;
    let mut out = String::new();
    for (name, channel) in &state.channels {
        out += &format!("{name} {}\n", has(state, channel));
        let stopped = channel.stopped.iter().filter(|it| **it > channel.at());
        let stopped: Vec<String> = stopped.map(u64::to_string).collect();
        if !stopped.is_empty() {
            out += &format!("    stopped: release {}\n", stopped.join(", "));
        }
    }
    out += &format!(
        "New releases go to {}\n",
        shown_shares(&state.new_shares, std::slice::from_ref(&state.new_to))
    );
    let releases = state.slips.len();
    let end = if releases == 1 { "" } else { "s" };
    out += &format!(
        "{releases} release{end}, {} kB of modules\nThe last changes:\n",
        state.room.div_ceil(1000)
    );
    for entry in book.entries().rev().take(SHOWN) {
        let what = match &entry.change {
            Change::App { .. } => "the app is new here".to_string(),
            Change::Release(it) => {
                let mut slips = state.slips.values();
                let name = drip_engine::release::sha256(&it.signed);
                let slip = slips.find(|slip| slip.0 == name);
                slip.map_or(String::new(), |slip| described(&slip.1))
            }
            Change::Channel(name) => format!("`{name}` is new"),
            Change::Give {
                channel,
                release,
                shares,
            } => {
                format!(
                    "release {release} goes to {}",
                    shown_shares(shares, std::slice::from_ref(channel))
                )
            }
            Change::Share { channel, shares } => {
                format!(
                    "what is on its way goes to {}",
                    shown_shares(shares, std::slice::from_ref(channel))
                )
            }
            Change::Stop(name) => format!("`{name}` was stopped"),
            Change::Step(name) => format!("the next step of `{name}`"),
            Change::New { channel, shares } => {
                format!(
                    "new releases go to {}",
                    shown_shares(shares, std::slice::from_ref(channel))
                )
            }
        };
        out += &format!("  {}, {}: {what}\n", when(entry.at), entry.by);
    }
    out
}
