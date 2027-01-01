//! List switches and confirm a change against the same log as the dashboard.
mod edit_json;
use crate::cli;
use crate::json::{list, or_null, text};
use crate::paint;
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::{channel, rollback};
use drip_code::exports::{Constant, Export};
use drip_server::switches::{Action, Edit, Setting, Switches, Value, kind};
use drip_server::words::{phones, will_in};
use drip_server::{Change, LocalZone, Rollout, Shares};
use std::collections::BTreeMap;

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
    let (server, book) = channel::online_with(project, &kept, a.sign.sign_cmd.clone())?
        .ok_or_else(|| one("No server is named. Set `server` in release/settings".into()))?;
    let body = server
        .switch_edit()?
        .ok_or_else(|| one(format!("{} has no switches", server.address)))?;
    let (seen, switches) = read_edit(&body, book.state.slips.keys().copied()).map_err(one)?;
    let mut state = book.state;
    state.switches = switches.clone();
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
            let entries = list(names.into_iter().map(|n| entry(&switches, n)));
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
        will_in(&state, &then, name, &change, Some(&zone)) + &phones(&state, &then, name, &change);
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
    let body = switch_body(seen, &change).map_err(one)?;
    server.switch_change(&body)?;
    if a.json {
        return Ok(format!(
            "{{\"good\":true,\"switch\":{},\"notice\":{}}}",
            entry(&then.switches, name),
            text("")
        ));
    }
    Ok(format!("{}{}", "", "Done"))
}

fn switch_body(seen: u64, change: &Change) -> Result<String, String> {
    let Change::Switch(name, action) = change else {
        return Err("Not a switch change".into());
    };
    let mut fields: Vec<(&str, String)> = vec![("seen", seen.to_string()), ("name", text(name))];
    match action {
        Action::Set(value, plan) => {
            fields.push(("action", text("set")));
            fields.push(("value", constant_json(value)));
            fields.push(("share", text(&plan.shares.to_string())));
            fields.push(("for", text(&plan.rule.to_string())));
            fields.push((
                "steps",
                text(&plan.hours.map_or(String::new(), |hours| hours.to_string())),
            ));
            if let Some(at) = plan.at {
                fields.push(("at", text(&drip_release::when(at))));
            }
        }
        Action::Stop => fields.push(("action", text("stop"))),
        Action::Cancel => fields.push(("action", text("cancel"))),
        _ => return Err("This kind of switch change isn't made here".into()),
    }
    Ok(crate::json::object(&fields))
}

fn constant_json(value: &Constant) -> String {
    match value {
        Constant::Bool(b) => b.to_string(),
        Constant::Int(n) => n.to_string(),
        Constant::Num(bits) => format!("{:?}", f64::from_bits(*bits)),
        Constant::Text(s) => text(s),
        Constant::Choice { case, .. } => text(case),
    }
}

fn read_edit(
    body: &str,
    releases: impl Iterator<Item = u64> + Clone,
) -> Result<(u64, Switches), String> {
    let bad = || "The server sent an unreadable switch list".to_string();
    let value = edit_json::Json::read(body.as_bytes()).ok_or_else(bad)?;
    let seen = value.unsigned("seen").ok_or_else(bad)?;
    let items = value.array("switches").ok_or_else(bad)?;
    let mut declarations: BTreeMap<u64, BTreeMap<String, Vec<Export>>> =
        BTreeMap::from_iter(releases.map(|r| (r, BTreeMap::new())));
    let mut values: BTreeMap<String, Setting> = BTreeMap::new();
    for item in items {
        let name = item.string("name").ok_or_else(bad)?.to_string();
        for decl in item.array("releases").ok_or_else(bad)? {
            let release = decl.unsigned("release").ok_or_else(bad)?;
            let export = read_export(decl, &name).ok_or_else(bad)?;
            let entries = declarations
                .entry(release)
                .or_default()
                .entry(name.clone())
                .or_default();
            if !entries.contains(&export) {
                entries.push(export);
            }
        }
        let live = read_plan(item.field("value").ok_or_else(bad)?).ok_or_else(bad)?;
        let waiting = read_plan(item.field("waiting").ok_or_else(bad)?).ok_or_else(bad)?;
        if live.is_some() || waiting.is_some() {
            values.insert(name, Setting { live, waiting });
        }
    }
    Ok((
        seen,
        Switches {
            declarations,
            values,
        },
    ))
}

fn read_export(decl: &edit_json::Json, name: &str) -> Option<Export> {
    let ty = decl.string("type")?;
    let timing = decl.string("timing")?.to_string();
    let cases: Vec<String> = decl
        .array("cases")?
        .iter()
        .map(|case| match case {
            edit_json::Json::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let value = read_constant(ty, decl.field("default")?, cases)?;
    Some(Export {
        plugin: "switches".into(),
        name: name.into(),
        maker: timing,
        value,
    })
}

fn read_plan(value: &edit_json::Json) -> Option<Option<Value>> {
    if matches!(value, edit_json::Json::Null) {
        return Some(None);
    }
    let ty = value.string("type")?;
    let constant = read_constant(ty, value.field("value")?, vec![])?;
    let shares = Shares::read(value.string("plan")?).ok()?;
    let rule = drip_engine::release::Rule::parse(value.string("rule")?).ok()?;
    let hours = match value.field("hours")? {
        edit_json::Json::Null => None,
        edit_json::Json::Text(text) => Some(drip_server::Hours::decode(text)?),
        _ => return None,
    };
    let at = match value.field("at")? {
        edit_json::Json::Null => None,
        edit_json::Json::Number(raw) => Some(raw.parse().ok()?),
        _ => return None,
    };
    let since = value.unsigned("since")?;
    Some(Some(Value {
        value: constant,
        plan: Rollout {
            shares,
            rule,
            hours,
            at,
        },
        since,
    }))
}

fn read_constant(ty: &str, value: &edit_json::Json, cases: Vec<String>) -> Option<Constant> {
    Some(match ty {
        "bool" => match value {
            edit_json::Json::Bool(value) => Constant::Bool(*value),
            _ => return None,
        },
        "int" => match value {
            edit_json::Json::Number(raw) => Constant::Int(raw.parse().ok()?),
            _ => return None,
        },
        "num" => match value {
            edit_json::Json::Number(raw) => {
                let number: f64 = raw.parse().ok()?;
                number
                    .is_finite()
                    .then(|| Constant::Num(number.to_bits()))?
            }
            _ => return None,
        },
        "text" => match value {
            edit_json::Json::Text(text) => Constant::Text(text.clone()),
            _ => return None,
        },
        ty => match value {
            edit_json::Json::Text(case) => Constant::Choice {
                ty: ty.into(),
                case: case.clone(),
                cases,
            },
            _ => return None,
        },
    })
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
