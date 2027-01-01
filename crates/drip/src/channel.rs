//! `drip channel`: what the server gives to phones, and changes of that. The server works out the same with the same code, so what is said
//! before is what happens.

use crate::cli::{self, Rollout};
use crate::json::{good, object, text};
use crate::paint;
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::rollback::ask;
use crate::server::{Book, ChangeItem, Server, StopBad};
use drip_engine::release::Rule;
use drip_release::{History, Keys, SignerConfig, when};
use drip_server::words::{
    behind_warning, guarded, has_in, moment, new_ones, room, stopped, will_in,
};
use drip_server::{
    Book as OldBook, Change, DEFAULT_PREVIEW_TTL, Hours, LocalZone, Shares, State, parse_moment,
    preview_slug, read_guard, read_preview_ttl, read_remind, shown_span,
};
use std::collections::BTreeMap;
use std::path::Path;

const SHOWN: usize = 5;

struct Answer {
    text: String,
    json: String,
}

pub fn command(asked: &cli::Channel) -> bool {
    paint::json_mode(asked.json);
    let result = channel(asked);
    if asked.json {
        return match result {
            Ok(answer) => {
                say(Ok(answer.text));
                println!("{}", answer.json);
                true
            }
            Err(errors) => {
                let messages = errors.clone();
                say(Err(errors));
                println!("{}", crate::json::failed(&messages));
                false
            }
        };
    }
    say(result.map(|it| it.text))
}

fn connected(file: &str, sign_cmd: Option<String>) -> Result<(Server, Book, Kept)> {
    let project = &folder_of(file);
    let kept = Kept::read(&project.join("release"))?;
    online_with(project, &kept, sign_cmd)?.map(|(server, book)| (server,book,kept)).ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })
}

fn channel(asked: &cli::Channel) -> Result<Answer> {
    if asked.remind.is_some() {
        return old_flags(asked);
    }
    let (server, book, kept) = connected(&asked.app.file, asked.sign.sign_cmd.clone())?;
    let state = &book.state;
    if asked.stop_bad.is_some() || asked.revert_bad.is_some() {
        return stop_bad_flags(asked, &server, state);
    }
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
        let changes = server.changes(None, SHOWN)?;
        let rules = stop_bad_rules(&server, state)?;
        let text = shown(&book, &kept, now_s, &zone, &changes, &rules);
        let json = shown_json(&book, &kept, &changes);
        return Ok(Answer { text, json });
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
        let rule = server.stop_bad(name)?;
        let mut out = format!("`{name}` {}\n", has_in(state, channel, Some(&zone)));
        if let Some(rule) = &rule {
            let with = channel_with_rule(channel, rule);
            out += &format!("  {}\n", guarded(name, &with));
        }
        if let Some(warn) = behind_warning(state, name, channel, now_s) {
            out += &format!("  {warn}\n");
        }
        let json = channel_json(state, name, channel);
        return Ok(Answer { text: out, json });
    };
    let mut then = state.clone();
    then.apply(&change, now_s).map_err(one)?;
    paint::out(will_in(state, &then, name, &change, Some(&zone)).trim_end());
    if !asked.yes {
        ask("Do it?")?;
    }
    let late = server.change(book.count(), &change)?;
    let command = change_command(&change);
    let json = good(&[
        ("changed", "true".into()),
        ("channel", text(name)),
        ("command", text(command)),
        ("notice", text(&late)),
    ]);
    Ok(Answer {
        text: format!("{late}Done\n"),
        json,
    })
}

/// The server of a project, with what it knows. The app is that of the releases here.
pub(crate) fn online(project: &Path, kept: &Kept) -> Result<Option<(Server, Book)>> {
    online_with(project, kept, None)
}

fn channel_with_rule(channel: &drip_server::Channel, rule: &StopBad) -> drip_server::Channel {
    let mut with = channel.clone();
    with.guard = rule.rule;
    with.revert_bad = rule.take_back && rule.rule.is_some();
    with
}

fn stop_bad_rules(
    server: &Server,
    state: &drip_server::State,
) -> Result<BTreeMap<String, StopBad>> {
    let mut all = BTreeMap::new();
    let mut missing = false;
    for name in state
        .channels
        .keys()
        .filter(|name| preview_slug(name).is_none())
    {
        if missing {
            break;
        }
        match server.stop_bad(name)? {
            Some(rule) => {
                all.insert(name.clone(), rule);
            }
            None => missing = true,
        }
    }
    Ok(all)
}

fn stop_bad_flags(
    asked: &cli::Channel,
    server: &Server,
    state: &drip_server::State,
) -> Result<Answer> {
    let name = asked.channel.as_deref().unwrap_or("");
    state.see(name).map_err(one)?;
    let current = server.stop_bad(name)?.ok_or_else(|| {
        one(format!(
            "{} has no stopping rule for `{name}`",
            server.address
        ))
    })?;
    let now_s = now();
    let (zone, _) = LocalZone::system_or_utc();
    let mut before = state.clone();
    if let Some(channel) = before.channels.get_mut(name) {
        channel.guard = current.rule;
        channel.revert_bad = current.take_back && current.rule.is_some();
    }
    let (change, rule_text, take_back) = if let Some(text) = &asked.stop_bad {
        let rule = read_guard(text).map_err(one)?;
        let text = rule.map_or_else(|| "off".into(), |guard| guard.to_string());
        let take_back = rule.is_some() && current.take_back;
        (Change::Guard(name.into(), rule), text, take_back)
    } else {
        let on = asked.revert_bad.as_deref() == Some("on");
        let text = current
            .rule
            .map_or_else(|| "off".into(), |guard| guard.to_string());
        (Change::RevertBad(name.into(), on), text, on)
    };
    let mut then = before.clone();
    then.apply(&change, now_s).map_err(one)?;
    paint::out(will_in(&before, &then, name, &change, Some(&zone)).trim_end());
    if !asked.yes {
        ask("Do it?")?;
    }
    let _ = server.stop_bad_set(name, current.seen, &rule_text, take_back, None)?;
    let command = match &change {
        Change::Guard(..) => "stop-bad",
        Change::RevertBad(..) => "revert-bad",
        _ => "change",
    };
    let json = good(&[
        ("changed", "true".into()),
        ("channel", text(name)),
        ("command", text(command)),
        ("notice", text("")),
    ]);
    Ok(Answer {
        text: "Done\n".into(),
        json,
    })
}

/// The old server's part of `drip channel`: the flags that stay there until their parts are built.
fn old_flags(asked: &cli::Channel) -> Result<Answer> {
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
    let command = match &change {
        Change::Remind(_) => "remind",
        Change::Guard(..) => "stop-bad",
        Change::RevertBad(..) => "revert-bad",
        _ => "change",
    };
    let json = good(&[
        ("changed", "true".into()),
        ("channel", text(name)),
        ("command", text(command)),
        ("notice", text(&late)),
    ]);
    Ok(Answer {
        text: format!("{late}Done\n"),
        json,
    })
}

fn change_command(change: &Change) -> &'static str {
    match change {
        Change::Channel(_) => "create",
        Change::Give { .. } => "give",
        Change::Share { .. } => "share",
        Change::New { .. } => "defaults",
        Change::Stop(_) => "stop",
        Change::Revert { .. } => "revert",
        Change::Cancel(_) => "cancel",
        Change::Preview { .. } => "preview",
        Change::Expire(_) => "expire",
        _ => "change",
    }
}

fn version(state: &State, number: u64) -> String {
    state
        .slips
        .get(&number)
        .map(|it| text(&it.1.version))
        .unwrap_or_else(|| "null".into())
}

fn numbers(values: &[u64]) -> String {
    crate::json::list(values.iter().map(u64::to_string))
}

fn waiting_json(state: &State, channel: &drip_server::Channel) -> String {
    match &channel.waiting {
        None => "null".into(),
        Some(w) => object(&[
            ("release", w.release.to_string()),
            ("version", version(state, w.release)),
            ("at", w.at.to_string()),
            ("share", w.shares.now.to_string()),
            ("rule", text(&w.rule.to_string())),
            (
                "steps",
                w.hours.map_or("null".into(), |h| text(&h.to_string())),
            ),
        ]),
    }
}

fn channel_json(state: &State, name: &str, channel: &drip_server::Channel) -> String {
    let release = channel.newest();
    let share = channel.going.as_ref().map_or(100, |it| it.share);
    let rule = channel
        .going
        .as_ref()
        .map(|it| it.rule.to_string())
        .unwrap_or_default();
    object(&[
        ("channel", text(name)),
        ("release", release.to_string()),
        ("version", version(state, release)),
        ("share", share.to_string()),
        ("rule", text(&rule)),
        ("stopped", numbers(&channel.stopped)),
        ("waiting", waiting_json(state, channel)),
        (
            "ends_at",
            channel
                .expires_at
                .map_or("null".into(), |it| it.to_string()),
        ),
    ])
}

fn shown_json(book: &Book, kept: &Kept, changes: &[ChangeItem]) -> String {
    let state = &book.state;
    let channels: Vec<String> = state
        .channels
        .iter()
        .filter(|(name, _)| preview_slug(name).is_none())
        .map(|(name, channel)| channel_json(state, name, channel))
        .collect();
    let previews: Vec<String> = state
        .channels
        .iter()
        .filter(|(name, _)| preview_slug(name).is_some())
        .map(|(name, channel)| channel_json(state, name, channel))
        .collect();
    let default = object(&[
        ("channel", text(&state.new_to)),
        ("share", state.new_shares.now.to_string()),
        ("rule", text(&state.new_rule.to_string())),
        (
            "steps",
            state
                .new_hours
                .map_or("null".into(), |h| text(&h.to_string())),
        ),
    ]);
    let _ = kept;
    let changes = changes.iter().map(change_json);
    good(&[
        ("channels", crate::json::list(channels.into_iter())),
        ("previews", crate::json::list(previews.into_iter())),
        ("default", default),
        ("releases", state.slips.len().to_string()),
        ("module_bytes", state.room.to_string()),
        ("changes", crate::json::list(changes)),
    ])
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
fn shown(
    book: &Book,
    kept: &Kept,
    at: u64,
    zone: &LocalZone,
    changes: &[ChangeItem],
    rules: &BTreeMap<String, StopBad>,
) -> String {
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
        if let Some(rule) = rules.get(name) {
            let with = channel_with_rule(channel, rule);
            if with.guard.is_some() {
                out += &format!("    {}\n", guarded(name, &with));
            }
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
        "{}{remind}\n{releases} release{end}, {} of modules\nThe last changes:\n",
        new_ones(state),
        room(state.room)
    );
    for item in changes {
        out += &format!(
            "  {}: {} {}\n",
            when(item.at),
            item.by,
            change_words(state, item)
        );
    }
    out
}

fn change_json(item: &ChangeItem) -> String {
    object(&[
        ("number", item.number.to_string()),
        ("at", item.at.to_string()),
        ("by", text(&item.by)),
        ("reason", text(&item.reason)),
        ("channel", crate::json::or_null(item.channel.as_deref())),
        (
            "release",
            item.release
                .map_or_else(|| "null".into(), |it| it.to_string()),
        ),
        ("kind", text(&item.kind)),
    ])
}

fn change_words(state: &drip_server::State, item: &ChangeItem) -> String {
    let named = |release: Option<u64>| match release {
        Some(number) => drip_server::words::named(state, number),
        None => "nothing".into(),
    };
    let channel = item.channel.as_deref().unwrap_or("");
    match item.kind.as_str() {
        "added" => "added the app".into(),
        "released" => format!("made {}", named(item.release)),
        "created" => format!("made the channel `{channel}`"),
        "gave" => format!("gave {} to `{channel}`", named(item.release)),
        "shared" => format!("let {} go to `{channel}`", named(item.release)),
        "defaults" => format!("let new releases go to `{channel}`"),
        "stopped" => format!("stopped {} in `{channel}`", named(item.release)),
        "reverted" => format!(
            "took back {} in `{channel}`, so phones that have it go back",
            named(item.release)
        ),
        "cancelled" => format!("took back {} in `{channel}`", named(item.release)),
        "began" => format!("began {} for `{channel}`", named(item.release)),
        "stepped" => format!("let {} go to `{channel}`", named(item.release)),
        "previewed" => format!("changed preview `{channel}`"),
        "expired" => format!("ended preview `{channel}`"),
        "forgot" => format!("let the way back from preview `{channel}` go"),
        _ => format!("changed `{channel}`"),
    }
}
