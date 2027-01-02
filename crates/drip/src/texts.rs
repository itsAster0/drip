//! `drip texts`: writes what isn't translated yet into the files of the translators, and moves translations to and from the formats
//! of translation tools (JSON and PO).

use crate::app::File;
use crate::count;
use crate::load;
use crate::older::shown;
use crate::paint;
use drip_compiler::{Texts, form_names, missing};
use std::collections::HashSet;
use std::path::Path;

/// One entry of a `texts/<lang>.txt` file, as a translator sees it.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    original: String,
    about: String,
    forms: Vec<Form>,
}

/// One form of an entry. The name is empty for a text without a number.
#[derive(Clone, Debug, PartialEq)]
struct Form {
    name: String,
    value: String,
}

fn key(entry: &Entry) -> (String, String) {
    (
        entry.original.trim().to_string(),
        entry.about.trim().to_string(),
    )
}

fn tidy(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if c.is_control() => out += &format!("\\u{{{:x}}}", u32::from(c)),
            c => out.push(c),
        }
    }
    out
}

/// Each file in `texts`, and one for each of these languages that has none yet.
pub fn texts(
    file: &String,
    languages: &[String],
    export: Option<&str>,
    import: Option<&str>,
) -> bool {
    let (apps, problems) = load(std::slice::from_ref(file));
    for problem in &problems {
        paint::err(problem);
    }
    let Some(app) = apps.into_iter().next().filter(|_| problems.is_empty()) else {
        return false;
    };
    // A mistake of a translator is no reason to add nothing. It's shown at the end.
    let (typed, errors) = app.typed();
    let Some(typed) = typed else {
        for error in errors.iter().filter(|error| !error.warning) {
            paint::err(shown(&app, error));
        }
        return false;
    };
    if let Some(format) = export {
        if import.is_some() {
            eprintln!("Use either `--export` or `--import`, not both");
            return false;
        }
        return export_texts(&app, file, languages, format);
    }
    if let Some(path) = import {
        return import_texts(&app, file, languages, path);
    }
    let folder = app.folder.join("texts");
    let new = languages
        .iter()
        .filter(|it| app.texts.iter().all(|file| file.name != **it));
    let new = new.map(|name| File {
        path: folder.join(format!("{name}.txt")).display().to_string(),
        name: name.to_string(),
        text: String::new(),
        plugin: false,
    });
    let mut files: Vec<File> = new.collect();
    files.extend(app.texts);
    files.sort_by(|a, b| a.name.cmp(&b.name));
    if files.is_empty() {
        eprintln!(
            "There is no file in `texts` yet. Begin one with its language, such as `drip texts {file} hi`"
        );
        return false;
    }
    let mut good = true;
    for file in &files {
        let of = Texts {
            language: &file.name,
            text: &file.text,
        };
        let missing = match missing(&typed, of) {
            Ok(missing) => missing,
            Err(why) => {
                eprintln!("{}: {why}", file.path);
                good = false;
                continue;
            }
        };
        if !missing.add.is_empty() {
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&file.path, format!("{}{}", file.text, missing.add)));
            if let Err(error) = written {
                eprintln!("{}: {error}", file.path);
                good = false;
                continue;
            }
        }
        for (line, text) in &missing.unused {
            println!("{}:{line}: nothing uses \"{text}\" any more", file.path);
        }
        let left = match missing.count + missing.empty {
            0 => "all translated".to_string(),
            left => format!("{} to translate", count(left, "text")),
        };
        println!("{}: {} added, {left}", file.path, missing.count);
    }
    good
}

fn export_texts(app: &crate::app::App, file: &String, languages: &[String], format: &str) -> bool {
    let format = match Format::read(format) {
        Some(format) => format,
        None => {
            eprintln!("There is no format `{format}`. Use `json` or `po`");
            return false;
        }
    };
    if languages.len() > 1 {
        eprintln!(
            "Give one language with `--export`, such as `drip texts {file} hi --export {format}`"
        );
        return false;
    }
    let chosen = if let Some(name) = languages.first() {
        match app.texts.iter().find(|it| it.name == *name) {
            Some(it) => it,
            None => {
                eprintln!(
                    "There is no `texts/{name}.txt` yet. Begin it with `drip texts {file} {name}`"
                );
                return false;
            }
        }
    } else if app.texts.len() == 1 {
        &app.texts[0]
    } else if app.texts.is_empty() {
        eprintln!(
            "There is no file in `texts` yet. Begin one with its language, such as `drip texts {file} hi`"
        );
        return false;
    } else {
        let names: Vec<&str> = app.texts.iter().map(|it| it.name.as_str()).collect();
        eprintln!("Choose one language for `--export`: {}", names.join(", "));
        return false;
    };
    let entries = match parse_txt(&chosen.text) {
        Ok(entries) => entries,
        Err(why) => {
            eprintln!("{}: {why}", chosen.path);
            return false;
        }
    };
    let out = match format {
        Format::Json => export_json(&entries),
        Format::Po => export_po(&chosen.name, &entries),
    };
    print!("{out}");
    true
}

enum Parsed {
    Json(Vec<Entry>),
    Po(PoDoc),
}

fn import_texts(app: &crate::app::App, file: &String, languages: &[String], path: &str) -> bool {
    if languages.len() > 1 {
        eprintln!(
            "Give one language with `--import`, such as `drip texts {file} hi --import {path}`"
        );
        return false;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("{path}: {error}");
            return false;
        }
    };
    let format = match Format::of(path, &text) {
        Some(format) => format,
        None => {
            eprintln!("{path}: Can't tell the format. Use a `.json` or `.po` file");
            return false;
        }
    };
    let parsed = match format {
        Format::Json => match parse_json(&text) {
            Ok(entries) => Parsed::Json(entries),
            Err(why) => {
                eprintln!("{path}: {why}");
                return false;
            }
        },
        Format::Po => match parse_po(&text) {
            Ok(doc) => Parsed::Po(doc),
            Err(why) => {
                eprintln!("{path}: {why}");
                return false;
            }
        },
    };
    let parsed_language = match &parsed {
        Parsed::Json(_) => None,
        Parsed::Po(doc) => doc.language.clone(),
    };
    let language = match languages.first() {
        Some(name) => {
            if let Some(said) = &parsed_language
                && said != name
            {
                eprintln!("{path}: It is for `{said}`, but `{name}` was asked for");
                return false;
            }
            name.clone()
        }
        None => parsed_language
            .or_else(|| {
                Path::new(path)
                    .file_stem()
                    .and_then(|it| it.to_str())
                    .filter(|it| !it.is_empty())
                    .map(String::from)
            })
            .unwrap_or_default(),
    };
    if language.is_empty() {
        eprintln!(
            "Can't tell which language {path} is for. Name it `hi.po` or `hi.json`, or write `drip texts {file} hi --import {path}`"
        );
        return false;
    }
    if form_names(&language).is_none() {
        eprintln!("texts/{language}.txt: There is no other language `{language}`");
        return false;
    }
    let entries = match parsed {
        Parsed::Json(entries) => entries,
        Parsed::Po(doc) => match po_entries(doc, &language) {
            Ok(entries) => entries,
            Err(why) => {
                eprintln!("{path}: {why}");
                return false;
            }
        },
    };
    let folder = app.folder.join("texts");
    let existing = app.texts.iter().find(|it| it.name == language);
    let path_on_disk = existing.map_or_else(
        || folder.join(format!("{language}.txt")).display().to_string(),
        |it| it.path.clone(),
    );
    let before = existing.map_or("", |it| it.text.as_str());
    let (after, updated, added) = match merge_txt(before, &entries, &language) {
        Ok(all) => all,
        Err(why) => {
            eprintln!("{path_on_disk}: {why}");
            return false;
        }
    };
    if after != before {
        let written =
            std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path_on_disk, after));
        if let Err(error) = written {
            eprintln!("{path_on_disk}: {error}");
            return false;
        }
    }
    println!("{path_on_disk}: {updated} updated, {added} added");
    true
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Json,
    Po,
}

impl Format {
    fn read(name: &str) -> Option<Self> {
        match name.trim().trim_start_matches('.').to_lowercase().as_str() {
            "json" => Some(Self::Json),
            "po" | "pot" | "gettext" => Some(Self::Po),
            _ => None,
        }
    }

    fn of(path: &str, text: &str) -> Option<Self> {
        let extension = Path::new(path)
            .extension()
            .and_then(|it| it.to_str())
            .map(str::to_lowercase);
        match extension.as_deref() {
            Some("json") => Some(Self::Json),
            Some("po") | Some("pot") => Some(Self::Po),
            _ => {
                let trimmed = text.trim_start();
                if trimmed.starts_with('{') {
                    Some(Self::Json)
                } else if trimmed.contains("msgid") {
                    Some(Self::Po)
                } else {
                    None
                }
            }
        }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Json => "json",
            Self::Po => "po",
        })
    }
}

// The text file `texts/<lang>.txt`, line by line, with the places of each form so that another file can update it without moving
// anything else.

struct TxtEntry {
    entry: Entry,
    forms: Vec<TxtForm>,
}

struct TxtForm {
    name: String,
    value: String,
    line_start: usize,
    line_end: usize,
}

fn parse_txt(text: &str) -> Result<Vec<TxtEntry>, String> {
    let mut entries: Vec<TxtEntry> = vec![];
    let mut offset = 0;
    for (number, raw) in text.split_inclusive('\n').enumerate() {
        let line_no = number + 1;
        let without_nl = raw.strip_suffix('\n').unwrap_or(raw);
        let content = without_nl.strip_suffix('\r').unwrap_or(without_nl);
        let line_start = offset;
        let line_end = offset + content.len();
        offset += raw.len();
        let trimmed = content.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !content.starts_with([' ', '\t']) {
            entries.push(TxtEntry {
                entry: Entry {
                    original: trimmed.to_string(),
                    about: String::new(),
                    forms: vec![],
                },
                forms: vec![],
            });
            continue;
        }
        let Some(last) = entries.last_mut() else {
            return Err(format!(
                "{line_no}: This belongs to no text; write the original above it"
            ));
        };
        if let Some(about) = trimmed.strip_prefix("about ") {
            last.entry.about = about.trim().to_string();
            continue;
        }
        let Some(at) = trimmed.find('=') else {
            return Err(format!(
                "{line_no}: This line says nothing; write `= ..` or `name = ..`"
            ));
        };
        let name = trimmed[..at].trim().to_string();
        let value = trimmed[at + 1..].trim().to_string();
        last.entry.forms.push(Form {
            name: name.clone(),
            value: value.clone(),
        });
        last.forms.push(TxtForm {
            name,
            value,
            line_start,
            line_end,
        });
    }
    Ok(entries)
}

fn export_json(entries: &[TxtEntry]) -> String {
    let mut out = String::from("{\n");
    for (at, entry) in entries.iter().enumerate() {
        let entry = &entry.entry;
        let key = if entry.about.is_empty() {
            entry.original.clone()
        } else {
            format!("{}\nabout {}", entry.original, entry.about)
        };
        out += &format!("  {}: ", json_text(&key));
        if entry.forms.len() == 1 && entry.forms[0].name.is_empty() {
            out += &json_text(&entry.forms[0].value);
        } else {
            out += "{\n";
            for (i, form) in entry.forms.iter().enumerate() {
                out += &format!("    {}: {}", json_text(&form.name), json_text(&form.value));
                if i + 1 < entry.forms.len() {
                    out += ",";
                }
                out += "\n";
            }
            out += "  }";
        }
        if at + 1 < entries.len() {
            out += ",";
        }
        out += "\n";
    }
    out += "}\n";
    out
}

fn json_text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\u{8}' => out += "\\b",
            '\u{c}' => out += "\\f",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if c.is_control() => out += &format!("\\u{:04x}", u32::from(c)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct JsonReader<'a> {
    text: &'a str,
    at: usize,
    line: usize,
    column: usize,
}

impl<'a> JsonReader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            at: 0,
            line: 1,
            column: 1,
        }
    }

    fn error(&self, message: &str) -> String {
        format!("line {}, column {}: {message}", self.line, self.column)
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(' ' | '\n' | '\r' | '\t')) {
            self.bump();
        }
    }

    fn expect(&mut self, what: char) -> Result<(), String> {
        match self.bump() {
            Some(c) if c == what => Ok(()),
            Some(c) => Err(self.error(&format!("Expected `{what}`, found `{c}`"))),
            None => Err(self.error(&format!("Expected `{what}`, found the end"))),
        }
    }

    fn text(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            let Some(c) = self.bump() else {
                return Err(self.error("A text has no closing `\"`"));
            };
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(escaped) = self.bump() else {
                        return Err(self.error("Nothing comes after `\\`"));
                    };
                    match escaped {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let first = self.hex(4)?;
                            let code = if (0xD800..=0xDBFF).contains(&first) {
                                if self.bump() != Some('\\') || self.bump() != Some('u') {
                                    return Err(
                                        self.error("A high surrogate needs another `\\u` after it")
                                    );
                                }
                                let second = self.hex(4)?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(self.error("That isn't a low surrogate"));
                                }
                                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err(self.error("A low surrogate has no high one before it"));
                            } else {
                                first
                            };
                            let Some(c) = char::from_u32(code) else {
                                return Err(self.error("That isn't a character"));
                            };
                            out.push(c);
                        }
                        other => {
                            return Err(self.error(&format!("`\\{other}` isn't an escape in JSON")));
                        }
                    }
                }
                c if c.is_control() => {
                    return Err(self.error("A raw control character isn't allowed in a JSON text"));
                }
                c => out.push(c),
            }
        }
    }

    fn hex(&mut self, count: usize) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..count {
            let Some(c) = self.bump() else {
                return Err(self.error("A `\\u` escape needs four hex digits"));
            };
            let Some(digit) = c.to_digit(16) else {
                return Err(self.error("A `\\u` escape needs four hex digits"));
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn object_of_text(&mut self) -> Result<Vec<(String, String)>, String> {
        self.expect('{')?;
        let mut out = vec![];
        self.space();
        if self.peek() == Some('}') {
            self.bump();
            return Ok(out);
        }
        loop {
            self.space();
            let key = self.text()?;
            self.space();
            self.expect(':')?;
            self.space();
            let value = self.text()?;
            out.push((key, value));
            self.space();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(out),
                Some(c) => return Err(self.error(&format!("Expected `,` or `}}`, found `{c}`"))),
                None => return Err(self.error("An object has no closing `}`")),
            }
        }
    }

    fn document(&mut self) -> Result<Vec<Entry>, String> {
        self.space();
        self.expect('{')?;
        let mut out: Vec<Entry> = vec![];
        let mut seen = HashSet::new();
        self.space();
        if self.peek() == Some('}') {
            self.bump();
            self.space();
            if self.peek().is_some() {
                return Err(self.error("There is more after the object"));
            }
            return Ok(out);
        }
        loop {
            self.space();
            let key = self.text()?;
            let (original, about) = match key.split_once("\nabout ") {
                Some((original, about)) => (original.to_string(), about.trim().to_string()),
                None => (key, String::new()),
            };
            let original = tidy(&original);
            let about = tidy(&about);
            if original.trim().is_empty() {
                return Err(self.error("A text is empty"));
            }
            if !seen.insert((original.trim().to_string(), about.trim().to_string())) {
                return Err(self.error(&format!("`{original}` is there twice")));
            }
            self.space();
            self.expect(':')?;
            self.space();
            let forms = if self.peek() == Some('{') {
                let pairs = self.object_of_text()?;
                let mut forms = vec![];
                for (name, value) in pairs {
                    if name.trim().is_empty() {
                        return Err(self.error("A form has no name"));
                    }
                    forms.push(Form {
                        name: name.trim().to_string(),
                        value: tidy(&value),
                    });
                }
                if forms.is_empty() {
                    return Err(self.error("A text with forms has none"));
                }
                forms
            } else if self.peek() == Some('"') {
                vec![Form {
                    name: String::new(),
                    value: tidy(&self.text()?),
                }]
            } else {
                return Err(self.error("A text has to be a text or an object of its forms"));
            };
            out.push(Entry {
                original,
                about,
                forms,
            });
            self.space();
            match self.bump() {
                Some(',') => continue,
                Some('}') => break,
                Some(c) => return Err(self.error(&format!("Expected `,` or `}}`, found `{c}`"))),
                None => return Err(self.error("The object has no closing `}`")),
            }
        }
        self.space();
        if self.peek().is_some() {
            return Err(self.error("There is more after the object"));
        }
        Ok(out)
    }
}

fn parse_json(text: &str) -> Result<Vec<Entry>, String> {
    JsonReader::new(text).document()
}

fn po_text(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '\\' => out += "\\\\",
            '"' => out += "\\\"",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if c.is_control() => out += &format!("\\u{:04x}", u32::from(c)),
            c => out.push(c),
        }
    }
    out
}

fn export_po(language: &str, entries: &[TxtEntry]) -> String {
    let mut out = String::new();
    out += "msgid \"\"\nmsgstr \"\"\n";
    out += &format!("\"Language: {}\\n\"\n", po_text(language));
    out += "\"MIME-Version: 1.0\\n\"\n";
    out += "\"Content-Type: text/plain; charset=UTF-8\\n\"\n";
    out += "\"Content-Transfer-Encoding: 8bit\\n\"\n";
    for item in entries {
        let entry = &item.entry;
        out += "\n";
        let plural = !(entry.forms.len() == 1 && entry.forms[0].name.is_empty());
        if plural {
            let names: Vec<&str> = entry.forms.iter().map(|it| it.name.as_str()).collect();
            out += &format!("#. forms: {}\n", names.join(", "));
        }
        if !entry.about.is_empty() {
            out += &format!("msgctxt \"{}\"\n", po_text(&entry.about));
        }
        out += &format!("msgid \"{}\"\n", po_text(&entry.original));
        if !plural {
            out += &format!("msgstr \"{}\"\n", po_text(&entry.forms[0].value));
        } else {
            out += &format!("msgid_plural \"{}\"\n", po_text(&entry.original));
            for (at, form) in entry.forms.iter().enumerate() {
                out += &format!("msgstr[{at}] \"{}\"\n", po_text(&form.value));
            }
        }
    }
    out
}

struct PoEntry {
    line: usize,
    original: String,
    about: String,
    values: Vec<String>,
    plural: bool,
    names: Option<Vec<String>>,
}

struct PoDoc {
    language: Option<String>,
    entries: Vec<PoEntry>,
}

#[derive(Default)]
struct PoBuild {
    line: usize,
    about: Option<String>,
    original: Option<String>,
    plural: Option<String>,
    plain: Option<String>,
    indexed: Vec<Option<String>>,
    names: Option<Vec<String>>,
    last: Option<PoField>,
}

#[derive(Clone, Copy)]
enum PoField {
    About,
    Original,
    Plural,
    Plain,
    Index(usize),
}

impl PoBuild {
    fn append(&mut self, text: String, line: usize) -> Result<(), String> {
        let target = match self.last {
            Some(PoField::About) => &mut self.about,
            Some(PoField::Original) => &mut self.original,
            Some(PoField::Plural) => &mut self.plural,
            Some(PoField::Plain) => &mut self.plain,
            Some(PoField::Index(at)) => {
                if self.indexed.len() <= at {
                    self.indexed.resize(at + 1, None);
                }
                &mut self.indexed[at]
            }
            None => {
                return Err(format!(
                    "line {line}: A continuation has no field before it"
                ));
            }
        };
        match target {
            Some(value) => value.push_str(&text),
            None => *target = Some(text),
        }
        Ok(())
    }
}

fn parse_po_string(line: &str, at: usize) -> Result<(String, usize), String> {
    let bytes = line.as_bytes();
    if bytes.get(at) != Some(&b'"') {
        return Err("Expected a `\"` around a PO text".into());
    }
    let mut end = at + 1;
    let mut escaped = false;
    while end < bytes.len() {
        let c = bytes[end];
        if escaped {
            escaped = false;
        } else if c == b'\\' {
            escaped = true;
        } else if c == b'"' {
            return Ok((line[at + 1..end].to_string(), end + 1));
        }
        end += 1;
    }
    Err("A PO text has no closing `\"`".into())
}

fn po_unescape(text: &str, line: usize) -> Result<String, String> {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c != '\\' {
            out.push(c);
            at += 1;
            continue;
        }
        at += 1;
        let Some(&escaped) = chars.get(at) else {
            return Err(format!("line {line}: Nothing comes after `\\`"));
        };
        at += 1;
        match escaped {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            'x' => {
                let mut value = 0u32;
                let mut count = 0;
                while count < 2 {
                    let Some(&c) = chars.get(at) else {
                        return Err(format!("line {line}: `\\x` needs two hex digits"));
                    };
                    let Some(digit) = c.to_digit(16) else {
                        return Err(format!("line {line}: `\\x` needs two hex digits"));
                    };
                    value = value * 16 + digit;
                    at += 1;
                    count += 1;
                }
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
            }
            'u' | 'U' => {
                let count = if escaped == 'u' { 4 } else { 8 };
                let mut value = 0u32;
                for _ in 0..count {
                    let Some(&c) = chars.get(at) else {
                        return Err(format!(
                            "line {line}: `\\{escaped}` needs {count} hex digits"
                        ));
                    };
                    let Some(digit) = c.to_digit(16) else {
                        return Err(format!(
                            "line {line}: `\\{escaped}` needs {count} hex digits"
                        ));
                    };
                    value = value * 16 + digit;
                    at += 1;
                }
                let Some(c) = char::from_u32(value) else {
                    return Err(format!("line {line}: That isn't a character"));
                };
                out.push(c);
            }
            c if ('0'..='7').contains(&c) => {
                let mut value = c.to_digit(8).unwrap_or(0);
                let mut count = 1;
                while count < 3 {
                    let Some(&next) = chars.get(at) else {
                        break;
                    };
                    let Some(digit) = next.to_digit(8) else {
                        break;
                    };
                    value = value * 8 + digit;
                    at += 1;
                    count += 1;
                }
                let Some(c) = char::from_u32(value) else {
                    return Err(format!("line {line}: That isn't a character"));
                };
                out.push(c);
            }
            other => {
                return Err(format!("line {line}: `\\{other}` isn't an escape in PO"));
            }
        }
    }
    Ok(out)
}

fn po_literals(text: &str, line: usize) -> Result<String, String> {
    let mut out = String::new();
    let mut at = 0;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!("line {line}: A field has no text after it"));
    }
    while at < trimmed.len() {
        while at < trimmed.len() && trimmed.as_bytes()[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= trimmed.len() {
            break;
        }
        let (piece, next) = parse_po_string(trimmed, at)?;
        out += &po_unescape(&piece, line)?;
        at = next;
    }
    Ok(out)
}

fn parse_po(text: &str) -> Result<PoDoc, String> {
    let mut doc = PoDoc {
        language: None,
        entries: vec![],
    };
    let mut current = PoBuild::default();
    let finish = |current: &mut PoBuild, doc: &mut PoDoc| -> Result<(), String> {
        let line = current.line;
        let take = std::mem::take(current);
        let Some(original) = take.original else {
            if take.about.is_some() || take.plain.is_some() || !take.indexed.is_empty() {
                return Err(format!("line {line}: An entry has no `msgid`"));
            }
            return Ok(());
        };
        let about = take.about.unwrap_or_default();
        let indexed = take.indexed;
        let has_indexed = indexed.iter().any(Option::is_some);
        if original.is_empty() && about.is_empty() && !has_indexed && take.plural.is_none() {
            let Some(header) = take.plain else {
                return Err(format!("line {line}: The header has no `msgstr`"));
            };
            for header_line in header.lines() {
                if let Some(value) = header_line.strip_prefix("Language:") {
                    let value = value.trim();
                    if !value.is_empty() {
                        doc.language = Some(value.to_string());
                    }
                }
            }
            return Ok(());
        }
        if original.trim().is_empty() {
            return Err(format!("line {line}: A text has an empty `msgid`"));
        }
        let values = if has_indexed {
            if take.plural.is_none() {
                return Err(format!(
                    "line {line}: `msgstr[n]` needs `msgid_plural` above it"
                ));
            }
            let mut values = vec![];
            for (at, value) in indexed.into_iter().enumerate() {
                let Some(value) = value else {
                    return Err(format!("line {line}: `msgstr[{at}]` is missing"));
                };
                values.push(value);
            }
            values
        } else if take.plural.is_some() {
            return Err(format!(
                "line {line}: `msgid_plural` needs `msgstr[0]` below it"
            ));
        } else {
            vec![
                take.plain
                    .ok_or_else(|| format!("line {line}: An entry has no `msgstr`"))?,
            ]
        };
        doc.entries.push(PoEntry {
            line,
            original,
            about,
            values,
            plural: has_indexed,
            names: take.names,
        });
        Ok(())
    };
    for (number, raw) in text.lines().enumerate() {
        let line_no = number + 1;
        let line = raw.trim();
        if line.is_empty() {
            finish(&mut current, &mut doc)?;
            continue;
        }
        if let Some(comment) = line.strip_prefix("#.") {
            if let Some(names) = comment.trim().strip_prefix("forms:") {
                let names: Vec<String> = names
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|it| !it.is_empty())
                    .map(String::from)
                    .collect();
                if !names.is_empty() {
                    current.names = Some(names);
                }
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('"') {
            let text = po_literals(line, line_no)?;
            current.append(text, line_no)?;
            continue;
        }
        let (directive, rest) = match line.find(|c: char| c.is_whitespace()) {
            Some(at) => (&line[..at], line[at..].trim()),
            None => (line, ""),
        };
        if matches!(directive, "msgctxt" | "msgid") && current.original.is_some() {
            finish(&mut current, &mut doc)?;
            current.line = line_no;
        } else if current.line == 0 {
            current.line = line_no;
        }
        match directive {
            "msgctxt" => {
                current.about = Some(po_literals(rest, line_no)?);
                current.last = Some(PoField::About);
            }
            "msgid" => {
                current.original = Some(po_literals(rest, line_no)?);
                current.last = Some(PoField::Original);
            }
            "msgid_plural" => {
                current.plural = Some(po_literals(rest, line_no)?);
                current.last = Some(PoField::Plural);
            }
            "msgstr" => {
                current.plain = Some(po_literals(rest, line_no)?);
                current.last = Some(PoField::Plain);
            }
            other if other.starts_with("msgstr[") && other.ends_with(']') => {
                let at: usize = other["msgstr[".len()..other.len() - 1]
                    .parse()
                    .map_err(|_| format!("line {line_no}: `{other}` isn't a place for a form"))?;
                let value = po_literals(rest, line_no)?;
                if current.indexed.len() <= at {
                    current.indexed.resize(at + 1, None);
                }
                current.indexed[at] = Some(value);
                current.last = Some(PoField::Index(at));
            }
            other => {
                return Err(format!(
                    "line {line_no}: Nobody knows `{other}` in a PO file"
                ));
            }
        }
    }
    finish(&mut current, &mut doc)?;
    Ok(doc)
}

fn po_entries(doc: PoDoc, language: &str) -> Result<Vec<Entry>, String> {
    let expected: Vec<String> = form_names(language)
        .unwrap_or_default()
        .into_iter()
        .map(String::from)
        .collect();
    doc.entries
        .into_iter()
        .map(|entry| {
            let forms = if !entry.plural {
                if entry.values.len() != 1 {
                    return Err(format!(
                        "line {}: A text without forms has too many `msgstr`s",
                        entry.line
                    ));
                }
                vec![Form {
                    name: String::new(),
                    value: tidy(&entry.values[0]),
                }]
            } else {
                let names = entry.names.unwrap_or_else(|| expected.clone());
                if names.len() != entry.values.len() {
                    return Err(format!(
                        "line {}: It has {} names of forms and {} `msgstr`s",
                        entry.line,
                        names.len(),
                        entry.values.len()
                    ));
                }
                names
                    .into_iter()
                    .zip(entry.values)
                    .map(|(name, value)| Form {
                        name,
                        value: tidy(&value),
                    })
                    .collect()
            };
            let original = tidy(&entry.original);
            let about = tidy(&entry.about);
            if original.trim().is_empty() {
                return Err(format!("line {}: A text is empty", entry.line));
            }
            Ok(Entry {
                original,
                about,
                forms,
            })
        })
        .collect()
}

/// Updates the translations of a `.txt` file from imported entries, keeping every other line as it was.
fn merge_txt(
    existing: &str,
    imported: &[Entry],
    language: &str,
) -> Result<(String, usize, usize), String> {
    let parsed = parse_txt(existing)?;
    let mut seen = HashSet::new();
    for entry in imported {
        if !seen.insert(key(entry)) {
            return Err(format!("`{}` is there twice in the file", entry.original));
        }
    }
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut updated = 0;
    let mut added = vec![];
    for entry in imported {
        let wanted = key(entry);
        let found = parsed.iter().find(|it| key(&it.entry) == wanted);
        let Some(found) = found else {
            added.push(entry);
            continue;
        };
        let simple = |forms: &[Form]| forms.len() == 1 && forms[0].name.is_empty();
        if simple(&found.entry.forms) {
            if !simple(&entry.forms) {
                return Err(format!(
                    "`{}` has forms in the file, but no form in the import",
                    entry.original
                ));
            }
            let form = &entry.forms[0];
            let line = &found.forms[0];
            if form.value != line.value {
                let original_line = &existing[line.line_start..line.line_end];
                let eq = original_line.find('=').unwrap_or(original_line.len());
                let left = &original_line[..eq];
                let new_line = if form.value.is_empty() {
                    format!("{left}=")
                } else {
                    format!("{left}= {}", form.value)
                };
                edits.push((line.line_start, line.line_end, new_line));
                updated += 1;
            }
            continue;
        }
        if simple(&entry.forms) {
            return Err(format!(
                "`{}` has no forms in the file, but has forms in the import",
                entry.original
            ));
        }
        let mut changed = false;
        for form in &entry.forms {
            if form.name.is_empty() {
                return Err(format!(
                    "`{}` has a form with no name in the import",
                    entry.original
                ));
            }
            let Some(line) = found.forms.iter().find(|it| it.name == form.name) else {
                return Err(format!(
                    "`{}` has no form `{}` in texts/{language}.txt",
                    entry.original, form.name
                ));
            };
            if form.value != line.value {
                let original_line = &existing[line.line_start..line.line_end];
                let eq = original_line.find('=').unwrap_or(original_line.len());
                let left = &original_line[..eq];
                let new_line = if form.value.is_empty() {
                    format!("{left}=")
                } else {
                    format!("{left}= {}", form.value)
                };
                edits.push((line.line_start, line.line_end, new_line));
                changed = true;
            }
        }
        if changed {
            updated += 1;
        }
    }
    edits.sort_by_key(|it| it.0);
    for pair in edits.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err("Two forms are on the same line".into());
        }
    }
    let mut out = String::with_capacity(existing.len());
    let mut at = 0;
    for (start, end, text) in &edits {
        out += &existing[at..*start];
        out += text;
        at = *end;
    }
    out += &existing[at..];
    let added_count = added.len();
    let newline = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    for entry in added {
        if !out.is_empty() {
            let ends = out.chars().rev().take_while(|c| *c == '\n').count();
            out += &newline.repeat(2_usize.saturating_sub(ends));
        }
        out += &entry.original;
        if !entry.about.is_empty() {
            out += &format!("{newline}  about {}", entry.about);
        }
        if entry.forms.len() == 1 && entry.forms[0].name.is_empty() {
            if entry.forms[0].value.is_empty() {
                out += &format!("{newline}  ={newline}");
            } else {
                out += &format!("{newline}  = {}{newline}", entry.forms[0].value);
            }
        } else {
            for form in &entry.forms {
                if form.value.is_empty() {
                    out += &format!("{newline}  {} ={newline}", form.name);
                } else {
                    out += &format!("{newline}  {} = {}{newline}", form.name, form.value);
                }
            }
        }
    }
    Ok((out, updated, added_count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(original: &str, about: &str, forms: &[(&str, &str)]) -> Entry {
        Entry {
            original: original.into(),
            about: about.into(),
            forms: forms
                .iter()
                .map(|(name, value)| Form {
                    name: (*name).into(),
                    value: (*value).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn json_round_trips_about_forms_and_escapes() {
        let entries = vec![
            entry("Hello {name}", "", &[("", "नमस्ते {name}")]),
            entry("Leave", "a day off", &[("", "छुट्टी")]),
            entry("Say \"hi\"\\{x}", "", &[("", "कहो \\\"नमस्ते\\\"")]),
            entry(
                "{n} files",
                "files in a folder",
                &[("one", "{n} फ़ाइल"), ("other", "{n} फ़ाइलें")],
            ),
            entry("{n} seats", "", &[("one", ""), ("other", "")]),
        ];
        let written = export_json(
            &entries
                .iter()
                .cloned()
                .map(|entry| TxtEntry {
                    entry,
                    forms: vec![],
                })
                .collect::<Vec<_>>(),
        );
        let read = parse_json(&written).unwrap();
        assert_eq!(read, entries);
    }

    #[test]
    fn po_round_trips_about_and_plural_forms() {
        let entries = vec![
            entry("Hello {name}", "", &[("", "नमस्ते {name}")]),
            entry("Leave", "a day off", &[("", "छुट्टी")]),
            entry("Say \"hi\"\\{x}", "", &[("", "कहो \\\"नमस्ते\\\"")]),
            entry(
                "{n} files",
                "files in a folder",
                &[("one", "{n} फ़ाइल"), ("other", "{n} फ़ाइलें")],
            ),
        ];
        let txt: Vec<TxtEntry> = entries
            .iter()
            .cloned()
            .map(|entry| TxtEntry {
                entry,
                forms: vec![],
            })
            .collect();
        let written = export_po("hi", &txt);
        let doc = parse_po(&written).unwrap();
        assert_eq!(doc.language.as_deref(), Some("hi"));
        assert_eq!(po_entries(doc, "hi").unwrap(), entries);
    }

    #[test]
    fn po_reads_bracketed_forms_and_standard_escapes() {
        let text = r#"
msgid ""
msgstr ""
"Language: ru\n"
"MIME-Version: 1.0\n"

msgctxt "files"
msgid "{n} files\nhere"
msgid_plural "{n} files\nhere"
msgstr[0] "{n} файл"
msgstr[1] "{n} файла"
msgstr[2] "{n} файлов"
"#;
        let doc = parse_po(text).unwrap();
        let entries = po_entries(doc, "ru").unwrap();
        assert_eq!(
            entries,
            vec![entry(
                "{n} files\\nhere",
                "files",
                &[
                    ("one", "{n} файл"),
                    ("few", "{n} файла"),
                    ("many", "{n} файлов")
                ]
            )]
        );
    }

    #[test]
    fn malformed_json_and_po_are_refused() {
        for bad in [
            "",
            "{",
            "{\"a\": }",
            "{\"a\": \"b\",}",
            "{\"a\": 2}",
            "{\"a\": \"b\"} extra",
            "{\"a\": {\"one\": 1}}",
            "{\"a\": \"b\", \"a\": \"c\"}",
        ] {
            assert!(parse_json(bad).is_err(), "{bad}");
        }
        for bad in [
            "msgid \"a\"\n",
            "msgid \"a\"\nmsgstr[0] \"b\"\n",
            "msgid \"a\"\nmsgid_plural \"a\"\nmsgstr \"b\"\n",
            "msgid \"a\nmsgstr \"b\"\n",
            "msgid \"a\"\nmsgstr \"b\\q\"\n",
            "msgstr \"b\"\n",
            "nonsense\n",
        ] {
            assert!(parse_po(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn merge_updates_lines_and_keeps_formatting() {
        let before =
            "Old\r\n  = Alt\r\n\r\n{2} files\r\n  one = Eine Datei\r\n  other = {2} Dateien\r\n";
        let imported = vec![
            entry(
                "{2} files",
                "",
                &[("one", "Eine Datei"), ("other", "{2} Dateien!")],
            ),
            entry("New", "a new text", &[("", "Neu")]),
        ];
        let (after, updated, added) = merge_txt(before, &imported, "de").unwrap();
        assert_eq!(updated, 1);
        assert_eq!(added, 1);
        assert_eq!(
            after,
            "Old\r\n  = Alt\r\n\r\n{2} files\r\n  one = Eine Datei\r\n  other = {2} Dateien!\r\n\r\nNew\r\n  about a new text\r\n  = Neu\r\n"
        );
        // A second merge with the same values changes nothing at all.
        let again = merge_txt(&after, &imported, "de").unwrap();
        assert_eq!((&*again.0, again.1, again.2), (&*after, 0, 0));
    }

    #[test]
    fn merge_refuses_forms_that_do_not_fit() {
        let before = "{n} files\n  one =\n  other =\n";
        let imported = vec![entry("{n} files", "", &[("few", "x")])];
        assert!(merge_txt(before, &imported, "de").is_err());
        let imported = vec![entry("{n} files", "", &[("", "x")])];
        assert!(merge_txt(before, &imported, "de").is_err());
        assert!(merge_txt("broken\n  line\n", &[], "de").is_err());
    }
}
