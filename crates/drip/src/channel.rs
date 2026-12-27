//! `drip channel`: what the server gives to phones, and changes of that. The server works out the same with the same code, so what is said
//! before is what happens.

use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::rollback::ask;
use crate::server::Server;
use drip_engine::release::Rule;
use drip_release::{History, when};
use drip_server::words::{behind_warning, has_in, new_ones, room, stopped, told, will_in};
use drip_server::{
    Book, Change, Hours, LocalZone, Shares, State, parse_moment, read_remind, shown_span,
};
use std::path::Path;

/// The last changes that are shown.
const SHOWN: usize = 5;

#[derive(Default)]
struct Asked {
    words: Vec<String>,
    share: Option<String>,
    rule: Option<String>,
    steps: Option<String>,
    at: Option<String>,
    remind: Option<String>,
    stop: bool,
    cancel: bool,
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
            "--for" if asked.rule.is_none() => asked.rule = Some(args.next()?.clone()),
            "--steps" if asked.steps.is_none() => asked.steps = Some(args.next()?.clone()),
            "--at" if asked.at.is_none() => asked.at = Some(args.next()?.clone()),
            "--remind" if asked.remind.is_none() => asked.remind = Some(args.next()?.clone()),
            "--stop" => asked.stop = true,
            "--cancel" => asked.cancel = true,
            "--new" => asked.new = true,
            "--add" => asked.add = true,
            "--yes" => asked.yes = true,
            flag if flag.starts_with('-') => return None,
            _ => asked.words.push(arg.clone()),
        }
    }
    let has_rollout = asked.share.is_some()
        || asked.rule.is_some()
        || asked.steps.is_some()
        || asked.at.is_some();
    let one_way = [
        asked.stop,
        asked.cancel,
        asked.new,
        asked.add,
        asked.remind.is_some(),
        asked.words.len() == 3,
    ];
    let ways = one_way.iter().filter(|it| **it).count();
    let bad_rollout = has_rollout
        && (asked.stop || asked.cancel || asked.add || asked.remind.is_some())
        || (asked.new && asked.at.is_some());
    let bare = asked.words.len() == 1 && (ways > 0 || has_rollout) && asked.remind.is_none();
    let bad_remind = asked.remind.is_some() && asked.words.len() != 1;
    if !(1..=3).contains(&asked.words.len()) || ways > 1 || bad_rollout || bare || bad_remind {
        return None;
    }
    Some(say(channel(&asked)))
}

pub fn counts(file: &str) -> Result<String> {
    let (server, _) = connected(file)?;
    server.counts()
}

fn connected(file: &str) -> Result<(Server, Book)> {
    let project = &folder_of(file);
    let kept = Kept::read(&project.join("release"))?;
    online(project, &kept)?.ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })
}

fn channel(asked: &Asked) -> Result<String> {
    let (server, book) = connected(&asked.words[0])?;
    let state = &book.state;
    let (zone, zone_note) = LocalZone::system_or_utc();
    let needs_zone = asked.at.is_some()
        || asked.steps.is_some()
        || std::env::var_os("TZ").is_some()
        || state
            .channels
            .values()
            .any(|ch| ch.waiting.is_some() || ch.due().is_some());
    if let (Some(msg), true) = (zone_note, needs_zone) {
        eprintln!("{msg}");
    }
    let now_s = now();
    if let Some(remind) = &asked.remind {
        let limit = read_remind(remind).map_err(one)?;
        let change = Change::Remind(limit);
        let mut then = state.clone();
        then.apply(&change, now_s).map_err(one)?;
        println!(
            "{}",
            will_in(state, &then, "", &change, Some(&zone)).trim_end()
        );
        if !asked.yes {
            ask("Do it?")?;
        }
        let late = server.change(book.count(), &change)?;
        return Ok(format!("{late}Done\n"));
    }
    let Some(name) = asked.words.get(1) else {
        return Ok(shown(&book, now_s, &zone));
    };
    let shares = |text: &Option<String>| match text {
        Some(text) => Shares::read(text).map_err(one),
        None => Ok(Shares::all()),
    };
    let rule = |text: &Option<String>| match text {
        Some(text) => Rule::read(text).map_err(one),
        None => Ok(Rule::all()),
    };
    let default_offset = zone.offset_at(now_s);
    let hours = |text: &Option<String>| match text {
        Some(text) => Hours::read(text, default_offset).map_err(one),
        None => Ok(None),
    };
    let at = match &asked.at {
        Some(text) => Some(parse_moment(text, &zone).map_err(one)?),
        None => None,
    };
    let change = if asked.add {
        Change::Channel(name.clone())
    } else if asked.stop {
        Change::Stop(name.clone())
    } else if asked.cancel {
        Change::Cancel(name.clone())
    } else if asked.new {
        // Omitting `--for` or `--steps` keeps the existing defaults; `--for all` / `--steps any` clears them.
        let kept_rule = match &asked.rule {
            Some(text) => Rule::read(text).map_err(one)?,
            None => state.new_rule.clone(),
        };
        let kept_hours = match &asked.steps {
            Some(text) => Hours::read(text, default_offset).map_err(one)?,
            None => state.new_hours,
        };
        Change::New {
            channel: name.clone(),
            shares: shares(&asked.share)?,
            rule: kept_rule,
            hours: kept_hours,
        }
    } else if let Some(release) = asked.words.get(2) {
        let history = History::new(state.sent(state.slips.keys()));
        Change::Give {
            channel: name.clone(),
            release: find(release, &history, Some(state))?,
            shares: shares(&asked.share)?,
            rule: rule(&asked.rule)?,
            hours: hours(&asked.steps)?,
            at,
        }
    } else if asked.share.is_some()
        || asked.rule.is_some()
        || asked.steps.is_some()
        || asked.at.is_some()
    {
        let current = state.see(name).map_err(one)?;
        let going = current.going.as_ref().ok_or_else(|| {
            one(format!(
                "`{name}` has release {} for all phones already, so there is nothing to share out",
                current.at()
            ))
        })?;
        // Omitting `--for` or `--steps` keeps the existing rule and hours so raising a share never drops them.
        let kept_shares = match &asked.share {
            Some(text) => Shares::read(text).map_err(one)?,
            None => Shares {
                now: going.share,
                then: going.then.clone(),
            },
        };
        let kept_rule = match &asked.rule {
            Some(text) => Rule::read(text).map_err(one)?,
            None => going.rule.clone(),
        };
        let kept_hours = match &asked.steps {
            Some(text) => Hours::read(text, default_offset).map_err(one)?,
            None => going.hours,
        };
        Change::Share {
            channel: name.clone(),
            shares: kept_shares,
            rule: kept_rule,
            hours: kept_hours,
            at,
        }
    } else {
        let channel = state.see(name).map_err(one)?;
        let mut out = format!("`{name}` {}\n", has_in(state, channel, Some(&zone)));
        if let Some(warn) = behind_warning(state, name, channel, now_s) {
            out += &format!("  {warn}\n");
        }
        return Ok(out);
    };
    let mut then = state.clone();
    then.apply(&change, now_s).map_err(one)?;
    println!(
        "{}",
        will_in(state, &then, name, &change, Some(&zone)).trim_end()
    );
    if !asked.yes {
        ask("Do it?")?;
    }
    let late = server.change(book.count(), &change)?;
    Ok(format!("{late}Done\n"))
}

/// The server of a project, with what it knows. The app is that of the releases here.
pub(crate) fn online(project: &Path, kept: &Kept) -> Result<Option<(Server, Book)>> {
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

/// Everything about an app.
fn shown(book: &Book, at: u64, zone: &LocalZone) -> String {
    let state = &book.state;
    let mut out = String::new();
    for (name, channel) in &state.channels {
        out += &format!("{name} {}\n", has_in(state, channel, Some(zone)));
        if let Some(warn) = behind_warning(state, name, channel, at) {
            out += &format!("    {warn}\n");
        }
        let stopped: Vec<String> = stopped(channel).iter().map(u64::to_string).collect();
        if !stopped.is_empty() {
            out += &format!("    stopped: release {}\n", stopped.join(", "));
        }
    }
    let releases = state.slips.len();
    let end = if releases == 1 { "" } else { "s" };
    let remind = match state.remind {
        Some(drip_server::DEFAULT_REMIND) => String::new(),
        Some(secs) => format!("\nPhones outside a rule warn after {}", shown_span(secs)),
        None => "\nPhones outside a rule never warn".into(),
    };
    out += &format!(
        "{}{remind}\n{releases} release{end}, {} of modules\nThe last changes:\n",
        new_ones(state),
        room(state.room)
    );
    for it in told(book).iter().rev().take(SHOWN) {
        out += &format!("  {}: {} {}\n", when(it.at), it.by, it.what);
    }
    out
}
