//! List switches and confirm a change against the same log as the dashboard.
use crate::json::{list, or_null, text};
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::{channel, rollback};
use drip_code::exports::Constant;
use drip_server::switches::{Action, Edit, Switches, Value, kind};
use drip_server::words::{phones, will_in};
use drip_server::{Change, LocalZone};

#[derive(Default)]
struct Asked<'a> {
    file: &'a str,
    name: Option<&'a str>,
    edit: Edit<'a>,
    action: Option<Action>,
    yes: bool,
    json: bool,
}

pub fn command(args: &[String]) -> Option<bool> {
    let mut a = Asked::default();
    let mut args = args.iter().map(String::as_str);
    a.file = args.next()?;
    let mut options = true;
    while let Some(arg) = args.next() {
        let e = &mut a.edit;
        match arg {
            "--" if options => options = false,
            "--share" if options && e.share.is_none() => e.share = Some(args.next()?),
            "--for" if options && e.rule.is_none() => e.rule = Some(args.next()?),
            "--steps" if options && e.steps.is_none() => e.steps = Some(args.next()?),
            "--at" if options && e.at.is_none() => e.at = Some(args.next()?),
            "--stop" if options && a.action.is_none() => a.action = Some(Action::Stop),
            "--cancel" if options && a.action.is_none() => a.action = Some(Action::Cancel),
            "--yes" if options => a.yes = true,
            "--json" if options => a.json = true,
            _ if options && arg.starts_with("--") => return None,
            _ if a.name.is_none() => a.name = Some(arg),
            _ if e.value.is_none() => e.value = Some(arg),
            _ => return None,
        }
    }
    let e = &a.edit;
    let setting = e
        .value
        .or(e.share)
        .or(e.rule)
        .or(e.steps)
        .or(e.at)
        .is_some();
    if setting && a.action.is_some() || (setting || a.action.is_some()) && a.name.is_none() {
        return None;
    }
    let json = a.json;
    let result = run(a, setting);
    if json && let Err(errors) = result {
        println!(
            "{{\"good\":false,\"messages\":{}}}",
            list(errors.iter().map(|s| text(s)))
        );
        return Some(false);
    }
    Some(say(result))
}

fn run(a: Asked<'_>, setting: bool) -> Result<String> {
    let project = &folder_of(a.file);
    let kept = Kept::read(&project.join("release"))?;
    let (server, book) = channel::online(project, &kept)?
        .ok_or_else(|| one("No server is named. Set `server` in release/settings".into()))?;
    let state = &book.state;
    let switches = &state.switches;
    let (zone, note) = LocalZone::system_or_utc();
    if let Some(note) = note
        && (a.edit.steps.is_some() || a.edit.at.is_some())
    {
        eprintln!("{note}");
    }
    if !setting && let Some(name) = a.name {
        switches.check_name(name).map_err(one)?;
    }
    if !setting && a.action.is_none() {
        let mut names = switches.names();
        if let Some(name) = a.name {
            names.retain(|it| *it == name);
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
    let name = a.name.ok_or_else(|| one("Name a switch".into()))?;
    let at = now();
    let change = match a.action {
        Some(action) => Change::Switch(name.into(), action),
        None => switches.edit(name, a.edit, &zone, at).map_err(one)?,
    };
    let mut then = state.clone();
    then.apply(&change, at).map_err(one)?;
    let preview =
        will_in(state, &then, name, &change, Some(&zone)) + &phones(state, &then, name, &change);
    if a.json {
        if !a.yes {
            eprintln!("{preview}");
            rollback::ask_on("Do it?", std::io::stderr())?;
        }
    } else {
        println!("{preview}");
        if !a.yes {
            rollback::ask("Do it?")?;
        }
    }
    let late = server.change(book.count(), &change)?;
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
