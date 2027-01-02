//! List switches and confirm a change against the server's try response.
mod edit_json;
use crate::cli;
use crate::json::{list, or_null, text};
use crate::paint;
use crate::release::{Kept, Result, folder_of, now, one, say};
use crate::words::{audience, moment};
use crate::{channel, rollback};
use drip_code::exports::Constant;
use drip_engine::release::Rule;
use drip_server::{LocalZone, parse_moment};
use drip_server_core::{Hours, Shares};
use std::collections::{BTreeMap, BTreeSet};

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

#[derive(Clone, Debug, PartialEq)]
struct Decl {
    value: Constant,
    maker: String,
}

#[derive(Clone, Debug)]
struct Plan {
    value: Constant,
    shares: Shares,
    rule: Rule,
    hours: Option<Hours>,
    at: Option<u64>,
    since: u64,
}

#[derive(Clone, Debug, Default)]
struct Setting {
    live: Option<Plan>,
    waiting: Option<Plan>,
}

#[derive(Clone, Debug, Default)]
struct Model {
    declarations: BTreeMap<u64, BTreeMap<String, Vec<Decl>>>,
    values: BTreeMap<String, Setting>,
}

struct Listing {
    seen: u64,
    model: Model,
}

fn kind(value: &Constant) -> &str {
    match value {
        Constant::Bool(_) => "bool",
        Constant::Int(_) => "int",
        Constant::Num(_) => "num",
        Constant::Text(_) => "text",
        Constant::Choice { ty, .. } => ty,
    }
}

fn shown(v: &Constant) -> String {
    match v {
        Constant::Bool(b) => if *b { "on" } else { "off" }.into(),
        Constant::Int(n) => n.to_string(),
        Constant::Num(bits) => format!("{:?}", f64::from_bits(*bits)),
        Constant::Text(s) => format!("{s:?}"),
        Constant::Choice { case, .. } => format!(".{case}"),
    }
}

fn fits(default: &Constant, value: &Constant) -> bool {
    match (default, value) {
        (Constant::Bool(_), Constant::Bool(_)) | (Constant::Int(_), Constant::Int(_)) => true,
        (Constant::Num(_), Constant::Num(bits)) => f64::from_bits(*bits).is_finite(),
        (Constant::Text(_), Constant::Text(s)) => s.len() <= 1024,
        (
            Constant::Choice { ty, cases, .. },
            Constant::Choice {
                ty: other, case, ..
            },
        ) => ty == other && cases.contains(case),
        _ => false,
    }
}

fn closest<'a>(raw: &str, options: impl Iterator<Item = &'a str>) -> String {
    let distance = |s: &&str| {
        let mut row: Vec<usize> = (0..=s.len()).collect();
        for (i, a) in raw.bytes().take(64).enumerate() {
            let mut before = i;
            row[0] = i + 1;
            for (j, b) in s.bytes().enumerate() {
                let cost = usize::from(!a.eq_ignore_ascii_case(&b));
                let next = (before + cost).min(1 + row[j].min(row[j + 1]));
                before = row[j + 1];
                row[j + 1] = next;
            }
        }
        row[s.len()]
    };
    options
        .min_by_key(distance)
        .map(|it| format!(". Did you mean `{it}`?"))
        .unwrap_or_default()
}

impl Model {
    fn latest(&self, field: &str) -> std::result::Result<&Decl, String> {
        let Some((_, names)) = self.declarations.last_key_value() else {
            return Err("No release yet".into());
        };
        match names.get(field).map(Vec::as_slice) {
            Some([one]) if matches!(one.maker.as_str(), "of" | "live") => Ok(one),
            Some(_) => Err(format!(
                "The newest builds disagree about `{field}` or use an unknown timing"
            )),
            None => Err(format!("The newest release has no switch `{field}`")),
        }
    }

    fn names(&self) -> BTreeSet<&str> {
        self.declarations
            .values()
            .flat_map(|fields| fields.keys().map(String::as_str))
            .collect()
    }

    fn check_name(&self, name: &str) -> std::result::Result<(), String> {
        let all = self.names();
        if all.contains(name) {
            return Ok(());
        }
        Err(format!(
            "No release declares switch {name:?}{}",
            closest(name, all.into_iter())
        ))
    }

    fn live(&self, name: &str) -> Option<&Plan> {
        self.values.get(name)?.live.as_ref()
    }

    fn groups<T: PartialEq>(
        &self,
        name: &str,
        what: impl Fn(&[Decl]) -> Option<T>,
    ) -> Vec<(String, T)> {
        let mut groups: Vec<(u64, u64, T)> = vec![];
        let mut open = false;
        for (&n, fields) in self.declarations.iter().rev() {
            let said = fields.get(name).and_then(|all| what(all));
            let before = open;
            open = said.is_some();
            match (said, groups.last_mut()) {
                (Some(said), Some((first, _, last))) if before && *last == said => *first = n,
                (Some(said), _) => groups.push((n, n, said)),
                (None, _) => {}
            }
        }
        let span = |first, last| match last - first {
            0 => format!("release {last}"),
            _ => format!("releases {first} to {last}"),
        };
        let groups = groups.into_iter();
        groups.map(|(a, b, it)| (span(a, b), it)).collect()
    }

    fn details(&self, name: &str) -> String {
        let mut out = String::new();
        for (releases, items) in self.groups(name, |all| Some(all.to_vec())) {
            for it in items {
                let cases = match &it.value {
                    Constant::Choice { cases, .. } => format!(" ({})", cases.join(", ")),
                    _ => String::new(),
                };
                let timing = if it.maker == "of" {
                    "next start"
                } else {
                    &it.maker
                };
                out += &format!(
                    "  {releases}: {}{cases}, default {}, {timing}\n",
                    kind(&it.value),
                    shown(&it.value)
                );
            }
        }
        if let Err(why) = self.latest(name) {
            out += &format!("  {why}\n");
        }
        out
    }

    fn status(&self, name: &str, zone: Option<&LocalZone>) -> String {
        let describe = |v: &Plan| {
            let at =
                v.at.map(|at| format!(" from {}", moment(at, zone)))
                    .unwrap_or_default();
            let next = if at.is_empty() {
                due(v)
                    .map(|t| format!(", next step {}", moment(t, zone)))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let differs = |all: &[Decl]| all.iter().any(|it| !fits(&it.value, &v.value));
            let fallback: Vec<String> = self
                .groups(name, |all| differs(all).then_some(()))
                .into_iter()
                .map(|(releases, ())| releases)
                .collect();
            let fallback = fallback.join(", ");
            let fallback = if fallback.is_empty() {
                String::new()
            } else {
                format!(" (falls back to the default in {fallback})")
            };
            let share = v.shares.now;
            let rest = drip_server_core::Rollout {
                shares: v.shares.clone(),
                rule: v.rule.clone(),
                hours: v.hours,
                at: v.at,
            }
            .encode();
            let rest = rest.strip_prefix(&share.to_string()).unwrap_or(&rest);
            format!("{} at {share}%{rest}{at}{next}{fallback}", shown(&v.value))
        };
        let mut out = self
            .live(name)
            .map_or_else(|| "each release's default".into(), describe);
        if let Some(waiting) = self.values.get(name).and_then(|s| s.waiting.as_ref()) {
            out += &format!(", waiting: {}", describe(waiting));
        }
        out
    }
}

fn due(v: &Plan) -> Option<u64> {
    let first = v.shares.then.first()?;
    let base = v.since.saturating_add(first.wait);
    Some(v.hours.map_or(base, |h| h.next_at_or_after(base)))
}

fn preview(before: &Model, after: &Model, name: &str, zone: Option<&LocalZone>) -> String {
    format!(
        "Now `{name}` uses {}\nAfter this `{name}` uses {}\n{}",
        before.status(name, zone),
        after.status(name, zone),
        after.details(name)
    )
}

fn run(a: &cli::Switch) -> Result<String> {
    let setting = a.value.is_some() || a.rollout.is_given();
    let action = match (a.stop, a.cancel) {
        (true, _) => Some("stop"),
        (_, true) => Some("cancel"),
        _ => None,
    };
    let project = &folder_of(&a.app.file);
    let kept = Kept::read(&project.join("release"))?;
    let (server, book) = channel::online_with(project, &kept, a.sign.sign_cmd.clone())?
        .ok_or_else(|| one("No server is named. Set `server` in release/settings".into()))?;
    let releases: Vec<u64> = book.state.slips.keys().copied().collect();
    let body = server
        .switch_edit()?
        .ok_or_else(|| one(format!("{} has no switches", server.address)))?;
    let before = read_listing(&body, &releases).map_err(one)?;
    let (zone, note) = LocalZone::system_or_utc();
    if let Some(note) = note
        && (a.rollout.steps.is_some() || a.rollout.at.is_some())
    {
        eprintln!("{note}");
    }
    if !setting && let Some(name) = &a.name {
        before.model.check_name(name).map_err(one)?;
    }
    if !setting && action.is_none() {
        let mut names = before.model.names();
        if let Some(name) = &a.name {
            names.retain(|it| it == name);
        }
        if a.json {
            let entries = list(names.into_iter().map(|n| entry(&before.model, n)));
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
                    before.model.status(n, Some(&zone)),
                    before.model.details(n)
                )
            })
            .collect());
    }
    let name = a
        .name
        .as_deref()
        .ok_or_else(|| one("Name a switch".into()))?;
    if !setting {
        before.model.check_name(name).map_err(one)?;
    }
    let at_time = now();
    let setup = switch_request(a, name, &before.model, &zone, at_time, before.seen)?;
    let try_body = switch_body(setup.seen, a, name, &setup, true);
    let after_body = server.switch_try(&try_body)?;
    let after = read_listing(&after_body, &releases).map_err(one)?;
    let preview = preview(&before.model, &after.model, name, Some(&zone))
        + &switch_phones(a, name, &after.model);
    if a.json {
        if !a.yes {
            paint::err(&preview);
            rollback::ask_on("Do it?", true)?;
        }
    } else {
        paint::out(&preview);
        if !a.yes {
            rollback::ask("Do it?")?;
        }
    }
    let body = switch_body(setup.seen, a, name, &setup, false);
    server.switch_change(&body)?;
    if a.json {
        return Ok(format!(
            "{{\"good\":true,\"switch\":{},\"notice\":{}}}",
            entry(&after.model, name),
            text("")
        ));
    }
    Ok("Done".into())
}

struct Setup {
    seen: u64,
    value: Option<String>,
    share: Option<String>,
    rule: Option<String>,
    steps: Option<String>,
    at: Option<String>,
}

fn switch_request(
    a: &cli::Switch,
    name: &str,
    model: &Model,
    zone: &LocalZone,
    at_time: u64,
    seen: u64,
) -> Result<Setup> {
    let mut setup = Setup {
        seen,
        value: None,
        share: None,
        rule: None,
        steps: None,
        at: None,
    };
    if a.stop || a.cancel {
        return Ok(setup);
    }
    if let Some(raw) = a.value.as_deref() {
        let latest = model.latest(name).ok();
        let encoded = match (latest.map(|it| kind(&it.value)), raw) {
            (Some("int"), raw) if raw.parse::<i64>().is_ok() => raw.to_string(),
            (Some("num"), raw) if raw.parse::<f64>().is_ok_and(f64::is_finite) => raw.to_string(),
            _ => text(raw),
        };
        setup.value = Some(encoded);
    }
    if let Some(raw) = a.rollout.share.as_deref() {
        let shares = Shares::read(raw).map_err(one)?;
        setup.share = Some(shares.to_string());
    }
    if let Some(raw) = a.rollout.rule.as_deref() {
        let rule = Rule::read(raw).map_err(one)?;
        setup.rule = Some(rule.to_string());
    }
    if let Some(raw) = a.rollout.steps.as_deref() {
        let hours = Hours::read(raw, zone.offset_at(at_time)).map_err(one)?;
        setup.steps = Some(hours.map_or_else(String::new, |h| h.to_string()));
    }
    if let Some(raw) = a.rollout.at.as_deref() {
        let at = parse_moment(raw, zone).map_err(one)?;
        setup.at = Some(drip_release::when(at));
    }
    Ok(setup)
}

fn switch_body(seen: u64, a: &cli::Switch, name: &str, setup: &Setup, try_it: bool) -> String {
    let action = if a.stop {
        "stop"
    } else if a.cancel {
        "cancel"
    } else {
        "set"
    };
    let mut fields: Vec<(&str, String)> = vec![
        ("seen", seen.to_string()),
        ("name", text(name)),
        ("action", text(action)),
    ];
    if action == "set" {
        if let Some(value) = &setup.value {
            fields.push(("value", value.clone()));
        }
        if let Some(share) = &setup.share {
            fields.push(("share", text(share)));
        }
        if let Some(rule) = &setup.rule {
            fields.push(("for", text(rule)));
        }
        if let Some(steps) = &setup.steps {
            fields.push(("steps", text(steps)));
        }
        if let Some(at) = &setup.at {
            fields.push(("at", text(at)));
        }
    }
    if try_it {
        fields.push(("try", "true".into()));
    }
    crate::json::object(&fields)
}

fn switch_phones(a: &cli::Switch, name: &str, after: &Model) -> String {
    let setting = after.values.get(name);
    let plan = if a.rollout.at.is_some() {
        setting.and_then(|it| it.waiting.as_ref())
    } else {
        setting.and_then(|it| it.live.as_ref())
    };
    if a.stop {
        return "Every release returns to its own default after a good look. This also clears any plan and waiting change.".into();
    }
    if a.cancel {
        return "Only the waiting change is removed. The current value and plan stay.".into();
    }
    let Some(plan) = plan else {
        return String::new();
    };
    let who = audience(plan.shares.now, &plan.rule, None, true);
    let start = if plan.at.is_some() {
        "When it begins"
    } else {
        "At first"
    };
    format!(
        "{start}, {who} with a matching declaration use this value. Others use their own default."
    )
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

fn plan(v: Option<&Plan>) -> String {
    let Some(v) = v else { return "null".into() };
    let at = v.at.map_or("null".into(), |at| at.to_string());
    let hours = v.hours.map(|h| h.to_string());
    format!(
        r#"{{"kind":{},"value":{},"share":{},"plan":{},"rule":{},"steps":{},"at":{at}}}"#,
        text(kind(&v.value)),
        value(&v.value),
        v.shares.now,
        text(&v.shares.to_string()),
        text(&v.rule.to_string()),
        or_null(hours.as_deref())
    )
}

fn entry(model: &Model, n: &str) -> String {
    let releases = list(model.declarations.iter().flat_map(|(number, fields)| {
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
    let live = plan(model.live(n));
    let waiting = plan(model.values.get(n).and_then(|v| v.waiting.as_ref()));
    let warning = model.latest(n).err();
    format!(
        r#"{{"name":{},"releases":{releases},"live":{live},"waiting":{waiting},"warning":{}}}"#,
        text(n),
        or_null(warning.as_deref())
    )
}

fn read_listing(body: &str, releases: &[u64]) -> std::result::Result<Listing, String> {
    let bad = || "The server sent an unreadable switch list".to_string();
    let value = edit_json::Json::read(body.as_bytes()).ok_or_else(bad)?;
    let seen = value.unsigned("seen").ok_or_else(bad)?;
    let items = value.array("switches").ok_or_else(bad)?;
    let mut declarations: BTreeMap<u64, BTreeMap<String, Vec<Decl>>> =
        BTreeMap::from_iter(releases.iter().map(|r| (*r, BTreeMap::new())));
    let mut values: BTreeMap<String, Setting> = BTreeMap::new();
    for item in items {
        let name = item.string("name").ok_or_else(bad)?.to_string();
        for decl in item.array("releases").ok_or_else(bad)? {
            let release = decl.unsigned("release").ok_or_else(bad)?;
            let export = read_export(decl).ok_or_else(bad)?;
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
    Ok(Listing {
        seen,
        model: Model {
            declarations,
            values,
        },
    })
}

fn read_export(decl: &edit_json::Json) -> Option<Decl> {
    let ty = decl.string("type")?;
    let maker = decl.string("timing")?.to_string();
    let cases: Vec<String> = decl
        .array("cases")?
        .iter()
        .map(|case| match case {
            edit_json::Json::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let value = read_constant(ty, decl.field("default")?, cases)?;
    Some(Decl { value, maker })
}

fn read_plan(value: &edit_json::Json) -> Option<Option<Plan>> {
    if matches!(value, edit_json::Json::Null) {
        return Some(None);
    }
    let ty = value.string("type")?;
    let constant = read_constant(ty, value.field("value")?, vec![])?;
    let shares = Shares::read(value.string("plan")?).ok()?;
    let rule = Rule::parse(value.string("rule")?).ok()?;
    let hours = match value.field("hours")? {
        edit_json::Json::Null => None,
        edit_json::Json::Text(text) => Some(Hours::decode(text)?),
        _ => return None,
    };
    let at = match value.field("at")? {
        edit_json::Json::Null => None,
        edit_json::Json::Number(raw) => Some(raw.parse().ok()?),
        _ => return None,
    };
    let since = value.unsigned("since")?;
    Some(Some(Plan {
        value: constant,
        shares,
        rule,
        hours,
        at,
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
