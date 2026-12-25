//! What an app asked the outside for, and what came back.

use super::{Look, time};
use crate::json;
use crate::live::{KEPT, in_file};
use drip_compiler::ANSWERED;
use drip_compiler::typed::DeclKind;
use drip_engine::window::{Asked, Came};
use std::time::Duration;

/// A line of the script: its file, its number, and the name of what it's in.
type From = (String, usize, String);

struct Row {
    at: Duration,
    /// Such as `Http.get("/stops")`.
    call: String,
    from: Option<From>,
    /// When a plugin asked: the line of the app that led there.
    by: Option<From>,
    /// The source, and why it's fetched now.
    fetch: Option<(String, String)>,
    end: End,
}

enum End {
    /// The phone had kept it, and this is the value.
    Kept(Option<String>),
    /// Nobody waits for it.
    Told,
    Waits,
    /// After so long. The value or the error, when it's known.
    Came(Duration, Option<Result<String, String>>),
    /// After so long, and why.
    Dropped(Duration, String),
}

fn rows(look: &mut Look) -> Vec<Row> {
    let asked = std::mem::take(&mut look.seen.asked);
    asked.iter().map(|it| row(look, it)).collect()
}

fn row(look: &mut Look, it: &Asked) -> Row {
    let after = |then: Duration| then.saturating_sub(it.at);
    let effect = effect(look, &it.name);
    let (call, gave) = if let Some(name) = it.name.strip_prefix(KEPT) {
        return Row {
            at: it.at,
            call: in_file(name).into(),
            from: None,
            by: None,
            fetch: None,
            end: End::Kept(look.built.kept(name, &it.gave)),
        };
    } else if let Some((id, part)) = effect {
        let gave = look.built.gave(id, part, &it.gave);
        (look.built.called(id, part, &it.inputs), gave)
    } else {
        let gave = look.built.came(&it.name, &it.gave);
        (look.built.asked(&it.name, &it.inputs), gave)
    };
    let all = look.built.lines(&look.app.shown());
    let all = all.lines(&it.places);
    let own = |(spot, name): &(drip_compiler::Spot, &str)| {
        let (file, line) = look.line(*spot)?;
        Some((
            (file.to_string(), line, name.to_string()),
            look.app.files[spot.file].plugin,
        ))
    };
    let mut lines = all.iter().filter_map(own);
    let first = lines.next();
    let by = match &first {
        Some((_, true)) => lines.find(|it| !it.1).map(|it| it.0),
        _ => None,
    };
    let end = match &it.came {
        Came::Not => End::Waits,
        Came::Told => End::Told,
        Came::Answered(then, _) => End::Came(after(*then), gave),
        Came::Dropped(then, why) => {
            let nobody = "nothing on the screen or in its event waits for it any more";
            End::Dropped(after(*then), why.clone().unwrap_or(nobody.into()))
        }
    };
    let bare = it.name.strip_prefix(ANSWERED).unwrap_or(&it.name);
    Row {
        at: it.at,
        call: call.unwrap_or_else(|| in_file(bare).into()),
        from: first.map(|it| it.0),
        by,
        fetch: (it.fetch.as_ref()).map(|(name, why)| (in_file(name).into(), why.clone())),
        end,
    }
}

/// The part of an effect with this name, for a call that no test answered.
fn effect(look: &Look, name: &str) -> Option<(usize, usize)> {
    let mut decls = look.typed.decls.iter().enumerate();
    decls.find_map(|(id, decl)| {
        let DeclKind::Effect { calls, .. } = &decl.kind else {
            return None;
        };
        let part = (0..calls.len()).find(|&at| look.typed.effect_name(id, at) == name)?;
        Some((id, part))
    })
}

/// An `on` has no name.
fn shown((file, line, name): &From) -> String {
    match name.is_empty() {
        true => format!("{file}:{line}"),
        false => format!("{file}:{line} in `{name}`"),
    }
}

fn after(time: Duration) -> String {
    match time.is_zero() {
        true => "at once".into(),
        false => format!("after {}", super::time(time)),
    }
}

pub fn text(look: &mut Look) -> String {
    let rows = rows(look);
    if rows.is_empty() {
        return "The app asked for nothing\n".into();
    }
    let digits = rows.len().to_string().len();
    let times: Vec<String> = rows.iter().map(|it| time(it.at)).collect();
    let wide = times.iter().map(String::len).max().unwrap_or(0);
    let mut out = String::new();
    for (at, (row, time)) in rows.iter().zip(&times).enumerate() {
        let number = at + 1;
        let call = look.cut(&row.call);
        if let End::Kept(value) = &row.end {
            let value = value
                .as_ref()
                .map_or(String::new(), |it| format!(": {}", look.cut(it)));
            out += &format!("{number:digits$}  {time:wide$}  `{call}` was on the phone{value}\n");
            continue;
        }
        out += &format!("{number:digits$}  {time:wide$}  {call}\n");
        // Nothing waits for one that is told, so nothing says where it came from.
        let mut from = match (&row.from, &row.end) {
            (Some(from), _) => shown(from),
            (None, End::Told) => String::new(),
            (None, _) => "the language itself".into(),
        };
        if let Some(by) = &row.by {
            from += &format!(", called at {}", shown(by));
        }
        if let Some((name, why)) = &row.fetch {
            from += &format!(", for the source `{name}`: {why}");
        }
        let end = match &row.end {
            End::Kept(_) => unreachable!("it has a line of its own"),
            End::Told => "told, and nobody waits for an answer".into(),
            End::Waits => "no answer yet".into(),
            End::Came(time, None) => format!("{}: an answer", after(*time)),
            End::Came(time, Some(Ok(value))) => format!("{}: {}", after(*time), look.cut(value)),
            End::Came(time, Some(Err(error))) => {
                format!("{} it failed: {}", after(*time), look.cut(error))
            }
            End::Dropped(time, why) => format!("dropped {}: {why}", after(*time)),
        };
        let deep = digits + 2;
        for line in [from, end].iter().filter(|it| !it.is_empty()) {
            out += &format!("{:deep$}  {line}\n", "");
        }
    }
    out
}

pub fn json(look: &mut Look) -> String {
    let rows = rows(look);
    let place = |it: &Option<From>| match it {
        Some((file, line, name)) => {
            let (file, name) = (json::text(file), json::text(name));
            format!("{{\"file\":{file},\"line\":{line},\"in\":{name}}}")
        }
        None => "null".into(),
    };
    let rows = rows.iter().map(|row| {
        let cut = |text: &String| json::text(&look.cut(text));
        let or = |text: Option<&String>| text.map_or("null".into(), cut);
        let (how, time, value, error) = match &row.end {
            End::Kept(value) => ("kept", None, value.as_ref(), None),
            End::Told => ("told", None, None, None),
            End::Waits => ("waits", None, None, None),
            End::Came(time, None) => ("answered", Some(time), None, None),
            End::Came(time, Some(Ok(value))) => ("answered", Some(time), Some(value), None),
            End::Came(time, Some(Err(error))) => ("failed", Some(time), None, Some(error)),
            End::Dropped(time, why) => ("dropped", Some(time), None, Some(why)),
        };
        let (source, why) = row.fetch.as_ref().map(|it| (&*it.0, &*it.1)).unzip();
        format!(
            "{{\"at_ms\":{},\"call\":{},\"from\":{},\"by\":{},\"source\":{},\"why\":{},\"end\":\"{how}\",\"after_ms\":{},\"value\":{},\"error\":{}}}",
            row.at.as_millis(),
            cut(&row.call),
            place(&row.from),
            place(&row.by),
            json::or_null(source),
            json::or_null(why),
            time.map_or("null".into(), |it| it.as_millis().to_string()),
            or(value),
            or(error),
        )
    });
    format!("\"calls\":{}", json::list(rows))
}
