//! Reading and changing switches through the edit endpoint.
use std::collections::{BTreeMap, BTreeSet};

use drip_code::exports::Constant;
use drip_server_core::{
    Action as CoreAction, Context, Hours, Query, Response, Rollout, Rule, Shares, Trouble, View,
    is_app,
};

use super::json::{self, Json};
use super::{Action, Declarations, Part, Problem, Switches, change, data, kind, read, shown};

pub(super) fn get(part: &Part, caller: Option<&Context<'_>>, app: &str) -> Response {
    let Some(caller) = caller else {
        return error(401, "This needs a login");
    };
    if !is_app(app) {
        return error(404, &format!("There is no app {app} here"));
    }
    if !caller.may(app, "*", CoreAction::State) {
        return error(403, "This needs State for all channels of this app");
    }
    let declarations = match Declarations::load(&part.core, app) {
        Ok(found) => found,
        Err(Trouble::Missing(why)) => return error(404, &why),
        Err(other) => return error(503, &other.to_string()),
    };
    let log = match part.log(app) {
        Ok(log) => log,
        Err(why) => return error(503, &why),
    };
    let (seen, switches) = match read(&log) {
        Ok(found) => found,
        Err(problem) => return problem_response(problem),
    };
    ok(listing(&declarations, &switches, seen))
}

fn listing(declarations: &Declarations, switches: &Switches, seen: u64) -> Json {
    let names: BTreeSet<String> = declarations
        .names()
        .into_iter()
        .map(String::from)
        .chain(switches.values.keys().cloned())
        .collect();
    let entries: Vec<Json> = names
        .into_iter()
        .map(|name| entry(declarations, switches, &name))
        .collect();
    object([
        ("seen".into(), json::number(seen)),
        ("switches".into(), Json::Array(entries)),
    ])
}

fn entry(declarations: &Declarations, switches: &Switches, name: &str) -> Json {
    let releases: Vec<Json> = declarations
        .releases
        .iter()
        .flat_map(|(number, fields)| {
            fields.get(name).into_iter().flatten().map(move |export| {
                let cases = match &export.value {
                    Constant::Choice { cases, .. } => cases.iter().map(json::text).collect(),
                    _ => vec![],
                };
                object([
                    ("release".into(), json::number(*number)),
                    ("type".into(), json::text(kind(&export.value))),
                    ("default".into(), json::constant(&export.value)),
                    ("timing".into(), json::text(&export.maker)),
                    ("cases".into(), Json::Array(cases)),
                ])
            })
        })
        .collect();
    let latest = declarations.latest(name);
    let (kind_text, default, cases, timing, warning) = match latest {
        Ok(export) => {
            let cases = match &export.value {
                Constant::Choice { cases, .. } => cases.iter().map(json::text).collect(),
                _ => vec![],
            };
            (
                json::text(kind(&export.value)),
                json::constant(&export.value),
                Json::Array(cases),
                json::text(&export.maker),
                Json::Null,
            )
        }
        Err(why) => (
            Json::Null,
            Json::Null,
            Json::Array(vec![]),
            Json::Null,
            json::text(why),
        ),
    };
    let setting = switches.values.get(name);
    let value = setting
        .and_then(|s| s.live.as_ref())
        .map_or(Json::Null, plan_json);
    let waiting = setting
        .and_then(|s| s.waiting.as_ref())
        .map_or(Json::Null, plan_json);
    object([
        ("name".into(), json::text(name)),
        ("type".into(), kind_text),
        ("default".into(), default),
        ("cases".into(), cases),
        ("timing".into(), timing),
        ("releases".into(), Json::Array(releases)),
        ("value".into(), value),
        ("waiting".into(), waiting),
        ("warning".into(), warning),
    ])
}

fn plan_json(value: &data::Value) -> Json {
    let plan = &value.plan;
    object([
        ("type".into(), json::text(kind(&value.value))),
        ("value".into(), json::constant(&value.value)),
        ("share".into(), json::number(plan.shares.now.into())),
        ("plan".into(), json::text(plan.shares.to_string())),
        ("rule".into(), json::text(plan.rule.to_string())),
        (
            "hours".into(),
            plan.hours
                .map_or(Json::Null, |hours| json::text(hours.to_string())),
        ),
        ("at".into(), plan.at.map_or(Json::Null, json::number)),
        ("since".into(), json::number(value.since)),
    ])
}

fn object<const N: usize>(fields: [(String, Json); N]) -> Json {
    Json::Object(fields.into_iter().collect())
}

fn error(status: u16, why: &str) -> Response {
    let error = match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Content",
        503 => "Service Unavailable",
        _ => "Server Error",
    };
    let body = object([
        ("error".into(), json::text(error)),
        ("why".into(), json::text(why)),
    ]);
    Response::new(status, "application/json", body.encode())
}

pub(super) fn method_not_allowed() -> Response {
    error(405, "Use GET or POST for switch edits")
}

fn ok(body: Json) -> Response {
    Response::new(200, "application/json", body.encode())
}

fn problem_response(problem: Problem) -> Response {
    error(problem.status(), problem.message())
}

struct Asked {
    seen: u64,
    name: String,
    action: String,
    value: Option<Json>,
    share: Option<String>,
    rule: Option<String>,
    steps: Option<String>,
    at: Option<String>,
    reason: String,
    try_it: bool,
}

fn bad_request(why: &str) -> Response {
    error(400, why)
}

fn optional_text(fields: &mut BTreeMap<String, Json>, key: &str) -> Result<Option<String>, String> {
    match fields.remove(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Text(text)) => Ok(Some(text)),
        Some(_) => Err(format!("Expected text for {key}")),
    }
}

fn parse_asked(body: &[u8]) -> Result<Asked, String> {
    let Some(Json::Object(mut fields)) = Json::read(body) else {
        return Err("Expected a JSON object with distinct fields".into());
    };
    for key in fields.keys() {
        if ![
            "seen", "name", "action", "value", "share", "for", "steps", "at", "reason", "try",
        ]
        .contains(&key.as_str())
        {
            return Err(format!("Unexpected field {key:?}"));
        }
    }
    let seen = fields
        .remove("seen")
        .and_then(|value| value.unsigned())
        .ok_or("Expected an unsigned integer for seen")?;
    let try_it = match fields.remove("try") {
        None => false,
        Some(Json::Bool(value)) => value,
        Some(_) => return Err("Expected a boolean for try".into()),
    };
    let name = match fields.remove("name") {
        Some(Json::Text(text)) => text,
        _ => return Err("Expected text for name".into()),
    };
    let action = match fields.remove("action") {
        Some(Json::Text(text)) => text,
        _ => return Err("Expected text for action".into()),
    };
    if !matches!(action.as_str(), "set" | "stop" | "cancel") {
        return Err(format!(
            "Unknown action {action:?}. Use set, stop or cancel"
        ));
    }
    let reason = match optional_text(&mut fields, "reason")? {
        None => "switch change".into(),
        Some(text) if text.is_empty() => "switch change".into(),
        Some(text) => text,
    };
    if reason.len() > 240 || reason.trim() != reason || reason.chars().any(char::is_control) {
        return Err("reason is at most 240 bytes without control characters".into());
    }
    if action != "set" {
        for key in ["value", "share", "for", "steps", "at"] {
            if fields.contains_key(key) {
                return Err(format!("{key:?} only applies to set"));
            }
        }
        return Ok(Asked {
            seen,
            name,
            action,
            value: None,
            share: None,
            rule: None,
            steps: None,
            at: None,
            reason,
            try_it,
        });
    }
    let value = match fields.remove("value") {
        None | Some(Json::Null) => None,
        Some(value) => Some(value),
    };
    let share = optional_text(&mut fields, "share")?;
    let rule = optional_text(&mut fields, "for")?;
    let steps = optional_text(&mut fields, "steps")?;
    let at = optional_text(&mut fields, "at")?;
    Ok(Asked {
        seen,
        name,
        action,
        value,
        share,
        rule,
        steps,
        at,
        reason,
        try_it,
    })
}

fn current_time(part: &Part, app: &str) -> Result<u64, Problem> {
    let reader = part
        .core
        .context("switches", &["*"], &["*"], &[CoreAction::State])
        .map_err(|why| Problem::Unreadable(why.to_string()))?;
    match reader.state(Query::App(app)) {
        Ok(View::App { now, .. }) => Ok(now),
        Ok(_) => Err(Problem::Missing(format!("There is no app {app} here"))),
        Err(Trouble::Missing(why)) => Err(Problem::Missing(why)),
        Err(other) => Err(Problem::Unreadable(other.to_string())),
    }
}

fn from_declarations(why: Trouble) -> Problem {
    match why {
        Trouble::Missing(why) => Problem::Missing(why),
        Trouble::Denied => Problem::Unreadable("The server can't read this app".into()),
        Trouble::Changed(why) => Problem::Stale(why),
        Trouble::Refused(why) => Problem::Refused(why),
        Trouble::Signature => Problem::Refused("The release lists can't be trusted".into()),
        Trouble::Damaged(why) => Problem::Unreadable(why),
        Trouble::Disk(error) => Problem::Unreadable(error.to_string()),
    }
}

/// One change typed into the dashboard's switch form.
#[derive(Default)]
pub(crate) struct Edit<'a> {
    pub value: Option<&'a str>,
    pub share: Option<&'a str>,
    pub rule: Option<&'a str>,
    pub steps: Option<&'a str>,
    pub at: Option<&'a str>,
}

fn latest<'a>(
    declarations: &'a Declarations,
    name: &str,
) -> Result<&'a drip_code::exports::Export, String> {
    declarations.latest(name).map_err(|mut why| {
        if let Some((_, fields)) = declarations.releases.last_key_value()
            && !fields.contains_key(name)
        {
            why += &closest(name, fields.keys().map(String::as_str));
        }
        why
    })
}

fn text_json(default: &Constant, raw: &str) -> Json {
    match default {
        Constant::Int(_) | Constant::Num(_) => Json::Number(raw.to_string()),
        _ => Json::Text(raw.to_string()),
    }
}

/// Checks a change from the dashboard's switch form against the newest declarations.
pub(crate) fn edit_action(
    declarations: &Declarations,
    switches: &Switches,
    name: &str,
    edit: Edit<'_>,
) -> Result<Action, String> {
    let export = latest(declarations, name)?;
    let value = edit.value.map(|raw| text_json(&export.value, raw));
    let asked = Asked {
        seen: 0,
        name: name.into(),
        action: "set".into(),
        value,
        share: edit.share.map(str::to_string),
        rule: edit.rule.map(str::to_string),
        steps: edit.steps.map(str::to_string),
        at: edit.at.map(str::to_string),
        reason: String::new(),
        try_it: false,
    };
    set_action(declarations, switches, &asked)
}

/// Reads the signed declarations, or says why they can't be used.
pub(crate) fn declarations(
    core: &drip_server_core::Core,
    app: &str,
) -> Result<Declarations, Problem> {
    Declarations::load(core, app).map_err(from_declarations)
}

pub(super) fn post(part: &Part, caller: Option<&Context<'_>>, app: &str, body: &[u8]) -> Response {
    let Some(caller) = caller else {
        return error(401, "This needs a login");
    };
    if !is_app(app) {
        return error(404, &format!("There is no app {app} here"));
    }
    if !caller.may(app, "*", CoreAction::Share) {
        return error(403, "This needs Share for all channels of this app");
    }
    let asked = match parse_asked(body) {
        Ok(asked) => asked,
        Err(why) => return bad_request(&why),
    };
    let now = match current_time(part, app) {
        Ok(now) => now,
        Err(problem) => return problem_response(problem),
    };
    let log = match part.log(app) {
        Ok(log) => log,
        Err(why) => return error(503, &why),
    };
    let (current_seen, switches) = match read(&log) {
        Ok(found) => found,
        Err(problem) => return problem_response(problem),
    };
    if current_seen != asked.seen {
        return problem_response(Problem::Stale(
            "The switches have changed. Look again".into(),
        ));
    }
    if !data::name(&asked.name) {
        return problem_response(Problem::Refused(
            "A switch name has 1 to 64 letters, digits and `_`, and starts with a letter".into(),
        ));
    }
    let (declarations, actions, reason) = match asked.action.as_str() {
        "set" => {
            let declarations = match Declarations::load(&part.core, app) {
                Ok(found) => found,
                Err(why) => return problem_response(from_declarations(why)),
            };
            let action = match set_action(&declarations, &switches, &asked) {
                Ok(action) => action,
                Err(why) => return problem_response(Problem::Refused(why)),
            };
            (declarations, action, asked.reason.clone())
        }
        "stop" => {
            let declarations = if asked.try_it {
                match Declarations::load(&part.core, app) {
                    Ok(found) => found,
                    Err(why) => return problem_response(from_declarations(why)),
                }
            } else {
                Declarations::default()
            };
            (declarations, Action::Stop, asked.reason.clone())
        }
        _ => {
            let declarations = if asked.try_it {
                match Declarations::load(&part.core, app) {
                    Ok(found) => found,
                    Err(why) => return problem_response(from_declarations(why)),
                }
            } else {
                Declarations::default()
            };
            (declarations, Action::Cancel, asked.reason.clone())
        }
    };
    if asked.try_it {
        return match super::next_state(&log, &declarations, &asked.name, asked.seen, &actions, now)
        {
            Ok((switches, _)) => ok(listing(&declarations, &switches, asked.seen)),
            Err(problem) => problem_response(problem),
        };
    }
    match change(
        &log,
        &declarations,
        &asked.name,
        asked.seen,
        actions,
        caller.actor(),
        &reason,
        now,
    ) {
        Ok(value) => {
            part.notify(app);
            ok(object([("seen".into(), json::number(value.seen))]))
        }
        Err(problem) => problem_response(problem),
    }
}

fn set_action(
    declarations: &Declarations,
    switches: &Switches,
    asked: &Asked,
) -> Result<Action, String> {
    let export = declarations.latest(&asked.name).map_err(|mut why| {
        if let Some((_, fields)) = declarations.releases.last_key_value()
            && !fields.contains_key(&asked.name)
        {
            why += &closest(&asked.name, fields.keys().map(String::as_str));
        }
        why
    })?;
    let current = switches
        .values
        .get(&asked.name)
        .and_then(|setting| setting.live.as_ref());
    let value = match &asked.value {
        Some(json) => parse_value(&export.value, json)?,
        None => current
            .ok_or_else(|| {
                format!(
                    "Give `{}` a value first, such as {}",
                    asked.name,
                    shown(&export.value)
                )
            })?
            .value
            .clone(),
    };
    let old = current
        .filter(|live| live.value == value)
        .map(|live| &live.plan);
    let shares = match &asked.share {
        Some(raw) => Shares::read(raw)?,
        None => old.map_or_else(Shares::all, |plan| plan.shares.clone()),
    };
    let rule = match &asked.rule {
        Some(raw) => Rule::read(raw)?,
        None => old.map_or_else(Rule::all, |plan| plan.rule.clone()),
    };
    let hours = match &asked.steps {
        Some(raw) if raw.is_empty() => None,
        Some(raw) => Hours::read(raw, 0)?,
        None => old.and_then(|plan| plan.hours),
    };
    let at = match &asked.at {
        Some(raw) if raw.is_empty() => None,
        Some(raw) => Some(parse_moment(raw)?),
        None => None,
    };
    Ok(Action::Set(
        value,
        Rollout {
            shares,
            rule,
            hours,
            at,
        },
    ))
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

fn parse_value(default: &Constant, value: &Json) -> Result<Constant, String> {
    let wrong = || {
        format!(
            "Expected {} such as {}, got {}",
            kind(default),
            shown(default),
            describe(value)
        )
    };
    Ok(match default {
        Constant::Bool(_) => match value {
            Json::Bool(b) => Constant::Bool(*b),
            Json::Text(text) if matches!(text.as_str(), "on" | "true") => Constant::Bool(true),
            Json::Text(text) if matches!(text.as_str(), "off" | "false") => Constant::Bool(false),
            Json::Text(text) => {
                return Err(format!(
                    "{}{}",
                    wrong(),
                    closest(text, ["on", "off"].into_iter())
                ));
            }
            _ => return Err(wrong()),
        },
        Constant::Int(_) => match value {
            Json::Number(raw) => Constant::Int(raw.parse().map_err(|_| wrong())?),
            _ => return Err(wrong()),
        },
        Constant::Num(_) => match value {
            Json::Number(raw) => Constant::Num(
                raw.parse::<f64>()
                    .ok()
                    .filter(|number| number.is_finite())
                    .ok_or_else(wrong)?
                    .to_bits(),
            ),
            _ => return Err(wrong()),
        },
        Constant::Text(_) => match value {
            Json::Text(text) if text.len() <= 1024 => Constant::Text(text.clone()),
            Json::Text(_) => return Err("Text can have at most 1024 bytes".into()),
            _ => return Err(wrong()),
        },
        Constant::Choice { ty, cases, .. } => match value {
            Json::Text(raw) => {
                let case = raw.strip_prefix('.').unwrap_or(raw);
                if !cases.iter().any(|known| known == case) {
                    return Err(format!(
                        "{}{}",
                        wrong(),
                        closest(case, cases.iter().map(String::as_str))
                    ));
                }
                Constant::Choice {
                    ty: ty.clone(),
                    case: case.into(),
                    cases: vec![],
                }
            }
            _ => return Err(wrong()),
        },
    })
}

fn describe(value: &Json) -> String {
    match value {
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Number(raw) => raw.clone(),
        Json::Text(text) => format!("{text:?}"),
        Json::Array(_) => "a list".into(),
        Json::Object(_) => "an object".into(),
    }
}

fn parse_moment(text: &str) -> Result<u64, String> {
    let trimmed = text.trim();
    let wrong = || {
        format!(
            "`{text}` isn't a date and time. Write it as `2026-12-28 09:00` or `2026-12-28 09:00 +05:30`"
        )
    };
    let (date_time, explicit) = if let Some(rest) = trimmed
        .strip_suffix('Z')
        .or_else(|| trimmed.strip_suffix('z'))
    {
        (rest.trim_end(), Some(0))
    } else if let Some((head, tail)) = trimmed.rsplit_once(' ')
        && looks_like_offset(tail)
    {
        (head.trim_end(), Some(parse_offset(tail).ok_or_else(wrong)?))
    } else {
        (trimmed, None)
    };
    let (date, time) = date_time
        .split_once(' ')
        .or_else(|| date_time.split_once('T'))
        .ok_or_else(wrong)?;
    let mut d = date.split('-');
    let (y, mo, da) = (
        d.next().ok_or_else(wrong)?,
        d.next().ok_or_else(wrong)?,
        d.next().ok_or_else(wrong)?,
    );
    if d.next().is_some() || y.len() != 4 || mo.len() != 2 || da.len() != 2 {
        return Err(wrong());
    }
    let mut t = time.trim().split(':');
    let (hh, mm) = (t.next().ok_or_else(wrong)?, t.next().ok_or_else(wrong)?);
    if t.next().is_some() || hh.len() != 2 || mm.len() != 2 {
        return Err(wrong());
    }
    let year: i32 = y.parse().map_err(|_| wrong())?;
    let month: u8 = mo.parse().map_err(|_| wrong())?;
    let day: u8 = da.parse().map_err(|_| wrong())?;
    let hour: u8 = hh.parse().map_err(|_| wrong())?;
    let minute: u8 = mm.parse().map_err(|_| wrong())?;
    let naive = crate::time::civil_to_unix(year, month, day, hour, minute).ok_or_else(wrong)?;
    let offset = explicit.unwrap_or(0);
    let utc = naive as i64 - i64::from(offset) * 60;
    u64::try_from(utc).map_err(|_| wrong())
}

fn looks_like_offset(token: &str) -> bool {
    token.eq_ignore_ascii_case("utc")
        || token.eq_ignore_ascii_case("z")
        || token.starts_with('+')
        || token.starts_with('-')
}

fn parse_offset(text: &str) -> Option<i16> {
    if text.eq_ignore_ascii_case("utc") || text.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let (sign, rest) = match text.as_bytes().first()? {
        b'+' => (1i16, &text[1..]),
        b'-' => (-1i16, &text[1..]),
        _ => return None,
    };
    let (hours, minutes) = match rest.split_once(':') {
        Some((h, m)) => (h, m),
        None => (rest, "00"),
    };
    if !(1..=2).contains(&hours.len())
        || minutes.len() != 2
        || !hours.bytes().all(|b| b.is_ascii_digit())
        || !minutes.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h: i16 = hours.parse().ok()?;
    let m: i16 = minutes.parse().ok()?;
    if m >= 60 {
        return None;
    }
    let total = sign * (h * 60 + m);
    (-720..=840).contains(&total).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_are_read_with_utc_or_an_explicit_offset() {
        assert_eq!(parse_moment("2026-12-28 09:00 UTC").unwrap(), 1_798_448_400);
        assert_eq!(parse_moment("2026-12-28 09:00").unwrap(), 1_798_448_400);
        assert_eq!(parse_moment("2026-12-28T09:00Z").unwrap(), 1_798_448_400);
        assert_eq!(
            parse_moment("2026-12-28 09:00 +05:30").unwrap(),
            1_798_448_400 - 5 * 3600 - 30 * 60
        );
        for bad in [
            "",
            "2026-12-28",
            "2026-12-28 9:00",
            "2026-02-30 09:00",
            "2026-12-28 09:00 x",
        ] {
            assert!(parse_moment(bad).is_err(), "{bad}");
        }
    }
}
