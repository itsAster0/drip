//! What the command knows, as JSON.

use drip_compiler::{Docs, Error, Place, Span, place};

pub fn text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            c if c.is_control() => out += &format!("\\u{:04x}", c as u32),
            c => out.push(c),
        }
    }
    out + "\""
}

pub fn or_null(value: Option<&str>) -> String {
    value.map_or("null".into(), text)
}

pub fn list(values: impl Iterator<Item = String>) -> String {
    format!("[{}]", values.collect::<Vec<_>>().join(","))
}

/// An object with the fields in their order, each value already as JSON.
pub fn object(fields: &[(&str, String)]) -> String {
    let body: Vec<String> = fields
        .iter()
        .map(|(key, value)| format!("{}:{value}", text(key)))
        .collect();
    format!("{{{}}}", body.join(","))
}

/// One successful answer of a server command.
pub fn good(fields: &[(&str, String)]) -> String {
    let mut all = vec![("good", "true".to_string())];
    all.extend(fields.iter().map(|(k, v)| (*k, v.clone())));
    object(&all)
}

/// The releases named by `Sent release N, version V` lines.
pub fn sent_releases(said: &str) -> String {
    let items = said.lines().filter_map(|line| {
        let rest = line.trim().strip_prefix("Sent release ")?;
        let (number, version) = rest.split_once(", version ")?;
        let number = number.trim().parse::<u64>().ok()?;
        Some(object(&[
            ("number", number.to_string()),
            ("version", text(version.trim())),
        ]))
    });
    list(items)
}

/// One failed answer of a server command, with the same words as on standard error.
pub fn failed(errors: &[String]) -> String {
    object(&[
        ("good", "false".to_string()),
        (
            "messages",
            list(errors.iter().map(|it| text(it))),
        ),
    ])
}

/// Lines and columns are counted from 1. The end is the place after the last character.
fn at(files: &[(&str, &str)], file: usize, span: Span) -> String {
    let Some((path, source)) = files.get(file) else {
        return "\"file\":null".into();
    };
    let ((line, column), (end_line, end_column)) =
        (place(source, span.start), place(source, span.end));
    let path = text(path);
    format!(
        "\"file\":{path},\"line\":{line},\"column\":{column},\"end_line\":{end_line},\"end_column\":{end_column}"
    )
}

pub fn message(error: &Error, files: &[(&str, &str)]) -> String {
    let edits = error.edits.iter().map(|edit| {
        let (at, text) = (at(files, edit.file, edit.span), text(&edit.text));
        format!("{{{at},\"text\":{text}}}")
    });
    let notes = error.notes.iter().map(|note| {
        let (at, message) = (at(files, note.file, note.span), text(&note.message));
        format!("{{{at},\"message\":{message}}}")
    });
    format!(
        "{{\"code\":\"{}\",\"warning\":{},{},\"message\":{},\"fix\":{},\"edits\":{},\"notes\":{}}}",
        error.code,
        error.warning,
        at(files, error.file, error.span),
        text(&error.message),
        or_null(error.fix.as_deref()),
        list(edits),
        list(notes)
    )
}

pub fn messages(good: bool, messages: &[String]) -> String {
    let messages = messages.join(",\n");
    format!("{{\"good\":{good},\"messages\":[\n{messages}\n]}}")
}

pub fn question(place: &Place) -> String {
    let names = place.names.iter().map(|it| {
        let (name, ty) = (text(&it.name), text(&it.ty));
        format!("{{\"name\":{name},\"type\":{ty},\"kind\":\"{}\"}}", it.kind)
    });
    format!(
        "{{\"wants\":{},\"may_pause\":{},\"may_change_state\":{},\"why\":{},\"names\":{}}}",
        or_null(place.wants.as_deref()),
        place.may_pause,
        place.may_change,
        or_null(place.why.as_deref()),
        list(names)
    )
}

pub fn docs(docs: &Docs) -> String {
    let offers = docs.offers.iter().map(|it| {
        format!(
            "{{\"name\":{},\"write\":{},\"kind\":\"{}\",\"text\":{},\"about\":{},\"may_pause\":{},\"may_change_state\":{},\"may_fail\":{},\"calls\":{}}}",
            text(&it.name),
            text(&it.path),
            it.kind,
            text(&it.text),
            or_null(it.doc.as_deref()),
            it.may_pause,
            it.may_change,
            it.may_fail,
            list(it.calls.iter().map(|name| text(name)))
        )
    });
    format!(
        "{{\"name\":{},\"plugin\":{},\"built_in\":{},\"about\":{},\"needs\":{},\"offers\":[\n{}\n]}}",
        text(&docs.name),
        docs.plugin,
        docs.built_in,
        or_null(docs.about.as_deref()),
        list(docs.needs.iter().map(|it| text(it))),
        offers.collect::<Vec<_>>().join(",\n")
    )
}
