//! List switches and confirm a change against the same log as the dashboard.
use crate::cli;
use crate::json::{list, or_null, text};
use crate::paint;
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::{channel, rollback};
use drip_code::exports::Constant;
use drip_server::switches::{Action, Edit, Switches, Value, kind};
use drip_server::words::{phones, will_in};
use drip_server::{Change, LocalZone};

pub fn command(asked: &cli::Switch) -> bool {
    let result = run(asked);
    if asked.json
        && let Err(errors) = result
    {
        println!(
            "{{\"good\":false,\"messages\":{}}}",
            list(errors.iter().map(|s| text(s)))
        );
        return false;
    }
    if asked.json
        && let Ok(said) = &result
    {
        println!("{said}");
        return true;
    }
    say(result)
}

fn run(a: &cli::Switch) -> Result<String> {
    let edit = Edit {
        value: a.value.as_deref(),
        share: a.rollout.share.as_deref(),
        rule: a.rollout.rule.as_deref(),
        steps: a.rollout.steps.as_deref(),
        at: a.rollout.at.as_deref(),
    };
    let setting = a.value.is_some() || a.rollout.is_given();
    let action = match (a.stop, a.cancel) {
        (true, _) => Some(Action::Stop),
        (_, true) => Some(Action::Cancel),
        _ => None,
    };
    let project = &folder_of(&a.app.file);
    let kept = Kept::read(&project.join("release"))?;
    let (server, book) = channel::online_old_with(project, &kept, a.sign.sign_cmd.clone())?
        .ok_or_else(|| one("No server is named. Set `server` in release/settings".into()))?;
    let state = &book.state;
    let switches = &state.switches;
    let (zone, note) = LocalZone::system_or_utc();
    if let Some(note) = note
        && (edit.steps.is_some() || edit.at.is_some())
    {
        eprintln!("{note}");
    }
    if !setting && let Some(name) = &a.name {
        switches.check_name(name).map_err(one)?;
    }
    if !setting && action.is_none() {
        let mut names = switches.names();
        if let Some(name) = &a.name {
            names.retain(|it| it == name);
        }
        if a.json {
            let entries = list(names.into_iter().map(|n| entry(switches, n)));
            return Ok(format!("{{\"good\":true,\"switches\":{entries}}}"));
        }
        if names.is_empty() {
            return Ok("No release declares a switch".into());
        }
        return Ok(names
            .into_iter()
            .map(|n| {
                format!(
                    "`{n}` uses {}\n{}",
                    switches.status(n, Some(&zone)),
                    switches.details(n)
                )
            })
            .collect());
    }
    let name = a
        .name
        .as_deref()
        .ok_or_else(|| one("Name a switch".into()))?;
    let at = now();
    let change = match action {
        Some(action) => Change::Switch(name.into(), action),
        None => switches.edit(name, edit, &zone, at).map_err(one)?,
    };
    let mut then = state.clone();
    then.apply(&change, at).map_err(one)?;
    let preview =
        will_in(state, &then, name, &change, Some(&zone)) + &phones(state, &then, name, &change);
    if a.json {
        if !a.yes {
            paint::err(preview);
            rollback::ask_on("Do it?", true)?;
        }
    } else {
        paint::out(preview);
        if !a.yes {
            rollback::ask("Do it?")?;
        }
    }
    let late = server.change_old(book.count(), &change)?;
    if a.json {
        return Ok(format!(
            "{{\"good\":true,\"switch\":{},\"notice\":{}}}",
            entry(&then.switches, name),
            text(&late)
        ));
    }
    Ok(format!("{late}Done"))
}

fn value(v: &Constant) -> String {
    match v {
        Constant::Bool(b) => b.to_string(),
        Constant::Int(i) => i.to_string(),
        Constant::Num(n) => f64::from_bits(*n).to_string(),
        Constant::Text(s) => text(s),
        Constant::Choice { case, .. } => text(case),
    }
}

fn plan(v: Option<&Value>) -> String {
    let Some(v) = v else { return "null".into() };
    let p = &v.plan;
    let at = p.at.map_or("null".into(), |at| at.to_string());
    let hours = p.hours.map(|h| h.to_string());
    format!(
        r#"{{"kind":{},"value":{},"share":{},"plan":{},"rule":{},"steps":{},"at":{at}}}"#,
        text(kind(&v.value)),
        value(&v.value),
        p.shares.now,
        text(&p.shares.to_string()),
        text(&p.rule.to_string()),
        or_null(hours.as_deref())
    )
}

fn entry(s: &Switches, n: &str) -> String {
    let releases = list(s.declarations.iter().flat_map(|(number, fields)| {
        fields.get(n).into_iter().flatten().map(move |it| {
            let cases = match &it.value {
                Constant::Choice { cases, .. } => list(cases.iter().map(|c| text(c))),
                _ => "[]".into(),
            };
            format!(
                r#"{{"release":{number},"kind":{},"default":{},"timing":{},"cases":{cases}}}"#,
                text(kind(&it.value)),
                value(&it.value),
                text(&it.maker)
            )
        })
    }));
    let live = plan(s.live(n));
    let waiting = plan(s.values.get(n).and_then(|v| v.waiting.as_ref()));
    format!(
        r#"{{"name":{},"releases":{releases},"live":{live},"waiting":{waiting},"warning":{}}}"#,
        text(n),
        or_null(s.latest(n).err().as_deref())
    )
}
