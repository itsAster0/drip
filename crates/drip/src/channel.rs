//! `drip channel`: what the server gives to phones, and changes of that. The server works out the same with the same code, so what is said
//! before is what happens.

use crate::cli::{self, Rollout};
use crate::paint;
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::rollback::ask;
use crate::server::{Book, Server};
use drip_engine::release::Rule;
use drip_release::{History, Keys, SignerConfig};
use drip_server::words::{
    behind_warning, guarded, has_in, moment, new_ones, room, stopped, will_in,
};
use drip_server::{
    Book as OldBook, Change, DEFAULT_PREVIEW_TTL, Hours, LocalZone, Shares, State, parse_moment,
    preview_slug, read_guard, read_preview_ttl, read_remind, shown_span,
};
use std::path::Path;

pub fn command(asked: &cli::Channel) -> bool {
    say(channel(asked))
}

pub fn counts(asked: cli::Counts) -> Result<String> {
    let project = &folder_of(&asked.app.file);
    let kept = Kept::read(&project.join("release"))?;
    let (server, _) = online_old_with(project, &kept, asked.sign.sign_cmd)?.ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })?;
    server.counts()
}

fn connected(file: &str, sign_cmd: Option<String>) -> Result<(Server, Book, Kept)> {
    let project = &folder_of(file);
    let kept = Kept::read(&project.join("release"))?;
    online_with(project, &kept, sign_cmd)?.map(|(server, book)| (server,book,kept)).ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })
}

fn channel(asked: &cli::Channel) -> Result<String> {
    if asked.remind.is_some() || asked.stop_bad.is_some() || asked.revert_bad.is_some() {
        return old_flags(asked);
    }
    let (server, book, kept) = connected(&asked.app.file, asked.sign.sign_cmd.clone())?;
    let state = &book.state;
    let (zone, zone_note) = LocalZone::system_or_utc();
    let Rollout {
        share,
        rule: fits,
        at,
        steps,
    } = &asked.rollout;
    let needs_zone = at.is_some()
        || steps.is_some()
        || std::env::var_os("TZ").is_some()
        || state
            .channels
            .values()
            .any(|ch| ch.waiting.is_some() || ch.due().is_some());
    if let (Some(msg), true) = (zone_note, needs_zone) {
        eprintln!("{msg}");
    }
    let now_s = now();
    let Some(name) = &asked.channel else {
        return Ok(shown(&book, &kept, now_s, &zone));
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
    let at = match at {
        Some(text) => Some(parse_moment(text, &zone).map_err(one)?),
        None => None,
    };
    let change = if asked.end {
        if preview_slug(name).is_none() {
            return Err(one(format!(
                "`--end` is only for preview channels (`preview/<slug>`), not `{name}`"
            )));
        }
        Change::Expire(name.clone())
    } else if asked.add {
        if preview_slug(name).is_some() {
            let ttl = match &asked.ttl {
                Some(text) => read_preview_ttl(text).map_err(one)?,
                None => DEFAULT_PREVIEW_TTL,
            };
            Change::Preview {
                channel: name.clone(),
                ttl,
            }
        } else {
            if asked.ttl.is_some() {
                return Err(one(
                    "`--ttl` is only for preview channels (`preview/<slug>`)".into(),
                ));
            }
            Change::Channel(name.clone())
        }
    } else if let Some(ttl_text) = &asked.ttl {
        if preview_slug(name).is_none() {
            return Err(one(
                "`--ttl` is only for preview channels (`preview/<slug>`)".into(),
            ));
        }
        Change::Preview {
            channel: name.clone(),
            ttl: read_preview_ttl(ttl_text).map_err(one)?,
        }
    } else if asked.stop {
        Change::Stop(name.clone())
    } else if asked.revert {
        Change::Revert {
            channel: name.clone(),
            release: state.can_take_back(name).map_err(one)?,
        }
    } else if asked.cancel {
        Change::Cancel(name.clone())
    } else if asked.new {
        // Omitting `--for` or `--steps` keeps the existing defaults; `--for all` / `--steps any` clears them.
        let kept_rule = match fits {
            Some(text) => Rule::read(text).map_err(one)?,
            None => state.new_rule.clone(),
        };
        let kept_hours = match steps {
            Some(text) => Hours::read(text, default_offset).map_err(one)?,
            None => state.new_hours,
        };
        Change::New {
            channel: name.clone(),
            shares: shares(share)?,
            rule: kept_rule,
            hours: kept_hours,
        }
    } else if let Some(release) = &asked.release {
        let history = History::new(state.sent(state.slips.keys()));
        Change::Give {
            channel: name.clone(),
            release: find(release, &history, Some(state))?,
            shares: shares(share)?,
            rule: rule(fits)?,
            hours: hours(steps)?,
            at,
        }
    } else if asked.rollout.is_given() {
        let current = state.see(name).map_err(one)?;
        let going = current.going.as_ref().ok_or_else(|| {
            one(format!(
                "`{name}` has release {} for all phones already, so there is nothing to share out",
                current.at()
            ))
        })?;
        // Omitting `--for` or `--steps` keeps the existing rule and hours so raising a share never drops them.
        let kept_shares = match share {
            Some(text) => Shares::read(text).map_err(one)?,
            None => Shares {
                now: going.share,
                then: going.then.clone(),
            },
        };
        let kept_rule = match fits {
            Some(text) => Rule::read(text).map_err(one)?,
            None => going.rule.clone(),
        };
        let kept_hours = match steps {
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
        out += &format!("  {}\n", guarded(name, channel));
        if let Some(warn) = behind_warning(state, name, channel, now_s) {
            out += &format!("  {warn}\n");
        }
        return Ok(out);
    };
    let mut then = state.clone();
    then.apply(&change, now_s).map_err(one)?;
    paint::out(will_in(state, &then, name, &change, Some(&zone)).trim_end());
    if !asked.yes {
        ask("Do it?")?;
    }
    let late = server.change(book.count(), &change)?;
    Ok(format!("{late}Done\n"))
}

/// The server of a project, with what it knows. The app is that of the releases here.
pub(crate) fn online(project: &Path, kept: &Kept) -> Result<Option<(Server, Book)>> {
    online_with(project, kept, None)
}

/// The old server's part of `drip channel`: the flags that stay there until their parts are built.
fn old_flags(asked: &cli::Channel) -> Result<String> {
    let project = &folder_of(&asked.app.file);
    let kept = Kept::read(&project.join("release"))?;
    let (server, book) = online_old_with(project, &kept, asked.sign.sign_cmd.clone())?
        .ok_or_else(|| {
            one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
        })?;
    let state = &book.state;
    let now_s = now();
    let (zone, _) = LocalZone::system_or_utc();
    let change = if let Some(remind) = &asked.remind {
        Change::Remind(read_remind(remind).map_err(one)?)
    } else if let Some(when) = &asked.stop_bad {
        let name = asked.channel.as_deref().unwrap_or("");
        Change::Guard(name.to_string(), read_guard(when).map_err(one)?)
    } else {
        let name = asked.channel.as_deref().unwrap_or("");
        Change::RevertBad(name.to_string(), asked.revert_bad.as_deref() == Some("on"))
    };
    let name = asked.channel.as_deref().unwrap_or("");
    let mut then = state.clone();
    then.apply(&change, now_s).map_err(one)?;
    paint::out(will_in(state, &then, name, &change, Some(&zone)).trim_end());
    if !asked.yes {
        ask("Do it?")?;
    }
    let late = server.change_old(book.count(), &change)?;
    Ok(format!("{late}Done\n"))
}

/// The old server of a project, for the commands and flags that stay there for now.
pub(crate) fn online_old_with(
    project: &Path,
    kept: &Kept,
    sign_cmd: Option<String>,
) -> Result<Option<(Server, OldBook)>> {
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
    let signer = SignerConfig::from_cli(sign_cmd, None).map_err(one)?;
    let server = server
        .with_keys(Keys::new(project).with_signer(signer))
        .with_known_first(kept.last_key().map(|it| it.public.clone()));
    let book = server.old_book(kept.last_key())?;
    let book = book.ok_or_else(|| {
        one(format!(
            "{} doesn't know {app} yet\n  Fix: `drip release .. --send` brings it there",
            server.address
        ))
    })?;
    Ok(Some((server, book)))
}

pub(crate) fn online_with(
    project: &Path,
    kept: &Kept,
    sign_cmd: Option<String>,
) -> Result<Option<(Server, Book)>> {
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
    let signer = SignerConfig::from_cli(sign_cmd, None).map_err(one)?;
    let server = server
        .with_keys(Keys::new(project).with_signer(signer))
        .with_known_first(kept.last_key().map(|it| it.public.clone()));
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
fn shown(book: &Book, kept: &Kept, at: u64, zone: &LocalZone) -> String {
    let state = &book.state;
    let mut out = String::new();
    for (name, channel) in &state.channels {
        if preview_slug(name).is_some() {
            continue;
        }
        out += &format!("{name} {}\n", has_in(state, channel, Some(zone)));
        for number in channel
            .had
            .last()
            .into_iter()
            .chain(channel.going.iter().map(|it| &it.release))
        {
            if let Some(list) = kept
                .sent
                .iter()
                .find(|list| list.number == *number && !list.data.is_empty())
            {
                out += &format!("    release {number}: {}\n", list.short_data());
            }
        }
        if let Some(warn) = behind_warning(state, name, channel, at) {
            out += &format!("    {warn}\n");
        }
        if channel.guard.is_some() {
            out += &format!("    {}\n", guarded(name, channel));
        }
        let stopped: Vec<String> = stopped(channel).iter().map(u64::to_string).collect();
        if !stopped.is_empty() {
            out += &format!("    stopped: release {}\n", stopped.join(", "));
        }
    }
    let previews: Vec<(&String, &drip_server::Channel)> = state
        .channels
        .iter()
        .filter(|(name, _)| preview_slug(name).is_some())
        .collect();
    if !previews.is_empty() {
        out += "Previews:\n";
        for (name, channel) in previews {
            let end = channel
                .expires_at
                .map(|t| format!(", ends on {}", moment(t, Some(zone))))
                .unwrap_or_default();
            out += &format!("  {name} {}{end}\n", has_in(state, channel, Some(zone)));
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
        "{}{remind}\n{releases} release{end}, {} of modules\n",
        new_ones(state),
        room(state.room)
    );
    out
}
