//! `drip channel`: what the server gives to phones, and changes of that. The server works out the same with the same code, so what is said
//! before is what happens.

use crate::cli::{self, Rollout};
use crate::guard::{guarded, read_guard};
use crate::json::{good, object, text};
use crate::paint;
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::rollback::ask;
use crate::server::{Book, ChangeItem, Server, StopBad};
use crate::time::{DEFAULT_PREVIEW_TTL, LocalZone, parse_moment};
use crate::words::{behind_warning, has_in, moment, new_ones, room, stopped, will_in};
use drip_engine::release::{Rule, preview_slug};
use drip_release::{History, Keys, SignerConfig, when};
use drip_server_core::{Command, Hours, Rollout as CoreRollout, Shares, State, read_preview_ttl};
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
        // A login may see an app without seeing who changed what.
        let changes = match server.changes(None, SHOWN) {
            Err(no) if no.status == Some(403) => None,
            other => Some(other?),
        };
        let rules = stop_bad_rules(&server, state)?;
        let text = shown(&book, &kept, now_s, &zone, changes.as_deref(), &rules);
        let json = shown_json(&book, &kept, changes.as_deref());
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
        Command::Expire
    } else if asked.add {
        if preview_slug(name).is_some() {
            let ttl = match &asked.ttl {
                Some(text) => read_preview_ttl(text).map_err(one)?,
                None => DEFAULT_PREVIEW_TTL,
            };
            Command::Preview(ttl)
        } else {
            if asked.ttl.is_some() {
                return Err(one(
                    "`--ttl` is only for preview channels (`preview/<slug>`)".into(),
                ));
            }
            Command::Create
        }
    } else if let Some(ttl_text) = &asked.ttl {
        if preview_slug(name).is_none() {
            return Err(one(
                "`--ttl` is only for preview channels (`preview/<slug>`)".into(),
            ));
        }
        Command::Preview(read_preview_ttl(ttl_text).map_err(one)?)
    } else if asked.stop {
        Command::Stop
    } else if asked.revert {
        Command::Revert(state.can_take_back(name).map_err(one)?)
    } else if asked.cancel {
        Command::Cancel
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
        Command::Defaults(CoreRollout {
            shares: shares(share)?,
            rule: kept_rule,
            hours: kept_hours,
            at: None,
        })
    } else if let Some(release) = &asked.release {
        let history = History::new(state.sent(state.slips.keys()));
        Command::Give {
            release: find(release, &history, Some(state))?,
            rollout: CoreRollout {
                shares: shares(share)?,
                rule: rule(fits)?,
                hours: hours(steps)?,
                at,
            },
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
        Command::Share(CoreRollout {
            shares: kept_shares,
            rule: kept_rule,
            hours: kept_hours,
            at,
        })
    } else {
        let channel = state.see(name).map_err(one)?;
        let rule = server.stop_bad(name)?;
        let mut out = format!("`{name}` {}\n", has_in(state, channel, Some(&zone)));
        if let Some(rule) = &rule {
            out += &format!(
                "  {}\n",
                guarded(
                    name,
                    rule.rule.as_ref(),
                    rule.take_back && rule.rule.is_some()
                )
            );
        }
        if let Some(warn) = behind_warning(state, name, channel, now_s) {
            out += &format!("  {warn}\n");
        }
        let json = channel_json(state, name, channel);
        return Ok(Answer { text: out, json });
    };
    let then = server.try_change(book.count(), name, &change)?;
    paint::out(will_in(state, &then, name, &change, Some(&zone)).trim_end());
    if !asked.yes {
        ask("Do it?")?;
    }
    let late = server.change(book.count(), name, &change)?;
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

fn stop_bad_rules(server: &Server, state: &State) -> Result<BTreeMap<String, StopBad>> {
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

fn stop_bad_flags(asked: &cli::Channel, server: &Server, state: &State) -> Result<Answer> {
    let name = asked.channel.as_deref().unwrap_or("");
    state.see(name).map_err(one)?;
    let current = server.stop_bad(name)?.ok_or_else(|| {
        one(format!(
            "{} has no stopping rule for `{name}`",
            server.address
        ))
    })?;
    let (rule, rule_text, take_back) = if let Some(text) = &asked.stop_bad {
        let rule = read_guard(text).map_err(one)?;
        let text = rule.map_or_else(|| "off".into(), |guard| guard.to_string());
        let take_back = rule.is_some() && current.take_back;
        (rule, text, take_back)
    } else {
        let on = asked.revert_bad.as_deref() == Some("on");
        if on && current.rule.is_none() {
            return Err(one(format!(
                "No release of `{name}` stops by itself, so none is taken back either\n  Fix: say first when one is bad (`--stop-bad on`)"
            )));
        }
        let text = current
            .rule
            .map_or_else(|| "off".into(), |guard| guard.to_string());
        (current.rule, text, on)
    };
    let was = guarded(
        name,
        current.rule.as_ref(),
        current.take_back && current.rule.is_some(),
    );
    let is = guarded(name, rule.as_ref(), take_back && rule.is_some());
    let has = if take_back && rule.is_some() {
        "Anybody can send wrong counts, so somebody could make a good release go back this way. Nothing worse than that can come of it"
    } else {
        "Whoever has the release keeps it until it's taken back here or with `drip rollback .. --send`"
    };
    let preview = format!(
        "Now {was}\nAfter this {is}\n  It only stops what goes to a part of the phones. {has}"
    );
    paint::out(&preview);
    if !asked.yes {
        ask("Do it?")?;
    }
    let _ = server.stop_bad_set(name, current.seen, &rule_text, take_back, None)?;
    let command = if asked.stop_bad.is_some() {
        "stop-bad"
    } else {
        "revert-bad"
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

fn change_command(command: &Command) -> &'static str {
    match command {
        Command::Create => "create",
        Command::Give { .. } => "give",
        Command::Share(_) => "share",
        Command::Defaults(_) => "defaults",
        Command::Stop => "stop",
        Command::Revert(_) => "revert",
        Command::Cancel => "cancel",
        Command::Preview(_) => "preview",
        Command::Expire => "expire",
        Command::Advance => "advance",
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

fn waiting_json(state: &State, channel: &drip_server_core::Channel) -> String {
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

fn channel_json(state: &State, name: &str, channel: &drip_server_core::Channel) -> String {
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

fn shown_json(book: &Book, kept: &Kept, changes: Option<&[ChangeItem]>) -> String {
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
    let changes = changes.map(|all| crate::json::list(all.iter().map(change_json)));
    good(&[
        ("channels", crate::json::list(channels.into_iter())),
        ("previews", crate::json::list(previews.into_iter())),
        ("default", default),
        ("releases", state.slips.len().to_string()),
        ("module_bytes", state.room.to_string()),
        ("changes", changes.unwrap_or_else(|| "null".into())),
    ])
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
    let server = server.with_keys(Keys::new(project).with_signer(signer));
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
    changes: Option<&[ChangeItem]>,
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
        if let Some(rule) = rules.get(name)
            && rule.rule.is_some()
        {
            out += &format!(
                "    {}\n",
                guarded(
                    name,
                    rule.rule.as_ref(),
                    rule.take_back && rule.rule.is_some()
                )
            );
        }
        let stopped: Vec<String> = stopped(channel).iter().map(u64::to_string).collect();
        if !stopped.is_empty() {
            out += &format!("    stopped: release {}\n", stopped.join(", "));
        }
    }
    let previews: Vec<(&String, &drip_server_core::Channel)> = state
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
    out += &format!(
        "{}\n{releases} release{end}, {} of modules\n",
        new_ones(state),
        room(state.room)
    );
    if changes.is_some() {
        out += "The last changes:\n";
    }
    for item in changes.unwrap_or_default() {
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

fn change_words(state: &State, item: &ChangeItem) -> String {
    let named = |release: Option<u64>| match release {
        Some(number) => crate::words::named(state, number),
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
