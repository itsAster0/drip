//! Texts in several languages: the files `texts/hi.txt`, and which form of a text goes with a number. `docs/languages.md` says
//! what they look like and why.

use crate::check::walk::{Part as Inside, each_expr, in_block, in_expr};
use crate::check::{all_of, closest};
use crate::error::{Error, Span};
use crate::tree::Binary;
use crate::typed::*;
use crate::words::escape;
use std::collections::{HashMap, HashSet};

/// One file of the folder `texts`.
#[derive(Clone, Copy)]
pub struct Texts<'a> {
    /// The name of the file without `.txt`.
    pub language: &'a str,
    pub text: &'a str,
}

/// What the texts in the source are written in.
pub const ORIGINAL: &str = "en";

/// A mistake in one of the files, which count on after the sources.
pub const IN_TEXTS: &str = "E092";
const NO_LANGUAGE: &str = "E093";

/// The languages with their forms, by the rules of Unicode (CLDR 46) for whole numbers. The function is in the file of the language, and
/// gives the place in the list. A form with `!` is only for a single number, so its text can do without it.
///
/// French, Spanish, Italian, Portuguese and Catalan have one more form for exactly a million, which gets the last one here.
const RULES: [(&str, &str, &[&str]); 21] = [
    (
        "bm bo dz hnj id ig ii in ja jbo jv jw kde kea km ko lkt lo ms my nqo osa sah ses sg su th to tpi vi wo yo yue zh",
        "",
        &["other"],
    ),
    (
        "af an asa ast az bal bem bez bg brx ca ce cgg chr ckb da de dv ee el en eo es et eu fi fo fur fy gl gsw ha haw hu ia ie \
         io it jgo jmc ka kaj kcg kk kkj kl ks ksb ku ky lb lg lij mas mgo ml mn mr nah nb nd ne nl nn nnh no nr ny nyn om or os \
         pap ps pt-PT rm rof rwk saq sc scn sd sdh seh sn so sq ss ssy st sv sw syr ta te teo tig tk tn tr ts ug ur uz ve vec vo \
         vun wae xh xog yi",
        "form_one",
        &["one!", "other"],
    ),
    (
        "ak am as bho bn csw doi fa ff fr gu guw hi hy kab kn ln mg nso pa pcm pt si ti wa zu",
        "form_up_to_one",
        &["one", "other"],
    ),
    ("tzm", "form_tamazight", &["one", "other"]),
    ("is mk", "form_icelandic", &["one", "other"]),
    ("ceb fil tl", "form_filipino", &["one", "other"]),
    ("lv prg", "form_latvian", &["zero", "one", "other"]),
    ("blo ksh lag", "form_zero", &["zero!", "one!", "other"]),
    (
        "he iu iw naq sat se sma smi smj smn sms",
        "form_two",
        &["one!", "two!", "other"],
    ),
    ("shi", "form_shilha", &["one", "few", "other"]),
    ("mo ro", "form_romanian", &["one!", "few", "other"]),
    ("bs hr sh sr", "form_russian", &["one", "few", "other"]),
    ("be ru uk", "form_russian", &["one", "few", "many"]),
    ("lt", "form_lithuanian", &["one", "few", "other"]),
    ("pl", "form_polish", &["one!", "few", "many"]),
    ("cs sk", "form_czech", &["one!", "few", "other"]),
    (
        "dsb hsb sl",
        "form_slovenian",
        &["one", "two", "few", "other"],
    ),
    ("gd", "form_scottish", &["one", "two", "few", "other"]),
    ("gv", "form_manx", &["one", "two", "few", "other"]),
    ("br", "form_breton", &["one", "two", "few", "many", "other"]),
    (
        "ga",
        "form_irish",
        &["one!", "two!", "few", "many", "other"],
    ),
];
/// Those with the most forms.
const MORE_RULES: [(&str, &str, &[&str]); 4] = [
    (
        "mt",
        "form_maltese",
        &["one!", "two!", "few", "many", "other"],
    ),
    (
        "ar ars",
        "form_arabic",
        &["zero!", "one!", "two!", "few", "many", "other"],
    ),
    (
        "cy",
        "form_welsh",
        &["zero!", "one!", "two!", "few!", "many!", "other"],
    ),
    (
        "kw",
        "form_cornish",
        &["zero!", "one!", "two", "few", "many", "other"],
    ),
];

type Rule = (&'static str, &'static [&'static str]);

/// The function and the forms of a language such as `hi` or `pt-BR`.
fn rule(language: &str) -> Option<Rule> {
    let own = |name: &str| {
        let mut rules = RULES.iter().chain(&MORE_RULES);
        let rule = rules.find(|it| it.0.split_whitespace().any(|it| it == name))?;
        Some((rule.1, rule.2))
    };
    let first = language.split('-').next()?;
    let good = language.split('-').all(|part| {
        (1..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric())
    });
    good.then(|| own(language).or_else(|| own(first)))?
}

/// The form names of a language, in the order that its rule picks them, such as `["one", "other"]`. Nothing when it is no other language.
pub fn form_names(language: &str) -> Option<Vec<&'static str>> {
    let (_, forms) = rule(language).filter(|_| language != ORIGINAL)?;
    Some(forms.iter().map(|it| it.trim_end_matches('!')).collect())
}

/// The function that picks between `one:` and the text itself.
pub(crate) const ORIGINAL_RULE: &str = "form_one";
pub(crate) const ORIGINAL_FORMS: &[&str] = &["one!", "other"];

/// A piece of a text as someone wrote it.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Raw {
    Text(String),
    /// What is between the braces.
    Value(String),
}

/// Where the value ends that begins here, right after its brace.
fn value_end(text: &str, mut at: usize) -> Option<usize> {
    let mut open = 0;
    while let Some(c) = text[at..].chars().next() {
        match c {
            '}' if open == 0 => return Some(at),
            '}' => open -= 1,
            '{' => open += 1,
            // A text in the value can have braces of its own.
            '"' => {
                at += 1;
                loop {
                    match text[at..].chars().next()? {
                        '"' => break,
                        '\\' => at += 1 + text[at + 1..].chars().next()?.len_utf8(),
                        '{' => at = value_end(text, at + 1)? + 1,
                        c => at += c.len_utf8(),
                    }
                }
            }
            _ => {}
        }
        at += c.len_utf8();
    }
    None
}

/// The pieces of a text as it stands between quotes in the source. A quote needs no `\` here.
pub(crate) fn pieces(text: &str) -> Result<Vec<Raw>, &'static str> {
    let (mut all, mut plain, mut at) = (vec![], String::new(), 0);
    while let Some(c) = text[at..].chars().next() {
        at += c.len_utf8();
        match c {
            '\\' => {
                let next = escape(&text[at..]).or_else(|| {
                    let c = text[at..].chars().next().filter(|&c| c != 'u')?;
                    Some((c, c.len_utf8()))
                });
                let (c, length) = next.ok_or(if text.len() == at {
                    "nothing comes after the `\\` at its end"
                } else {
                    "a `\\u` in it needs the number of a character, as in `\\u{915}`"
                })?;
                plain.push(c);
                at += length;
            }
            '{' => {
                let end = value_end(text, at).ok_or("a `{` in it is never closed")?;
                if !plain.is_empty() {
                    all.push(Raw::Text(std::mem::take(&mut plain)));
                }
                let words: Vec<&str> = text[at..end].split_whitespace().collect();
                if words.is_empty() {
                    return Err("there is nothing between two braces");
                }
                all.push(Raw::Value(words.join(" ")));
                at = end + 1;
            }
            c => plain.push(c),
        }
    }
    if !plain.is_empty() {
        all.push(Raw::Text(plain));
    }
    Ok(all)
}

/// The one way to write it, so that the source and the files mean the same text.
pub(crate) fn written(pieces: &[Raw]) -> String {
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Raw::Text(text) => out += &escaped(text),
            Raw::Value(value) => out += &format!("{{{value}}}"),
        }
    }
    out
}

pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' | '{' => out.extend(['\\', c]),
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if c.is_control() => out += &format!("\\u{{{:x}}}", u32::from(c)),
            c => out.push(c),
        }
    }
    out
}

/// The names of the values, each once.
pub(crate) fn values(pieces: &[Raw]) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for piece in pieces {
        if let Raw::Value(value) = piece
            && !all.contains(value)
        {
            all.push(value.clone());
        }
    }
    all
}

/// The pieces with the places of their values. An error is a value that isn't among them.
pub(crate) fn placed(pieces: Vec<Raw>, values: &[String]) -> Result<Vec<Part>, String> {
    let placed = pieces.into_iter().map(|piece| match piece {
        Raw::Text(text) => Ok(Part::Text(text)),
        Raw::Value(value) => match values.iter().position(|it| *it == value) {
            Some(at) => Ok(Part::Value(at)),
            None => Err(value),
        },
    });
    placed.collect()
}

/// The text under which `Language.fill` keeps what it got. `language_fill` makes the same from a text that comes later: what stands
/// before, between and after the values, with the values.
pub(crate) fn filled_key(words: &str, about: &str) -> String {
    let mut parts = vec![String::new()];
    for piece in pieces(words).expect("it was read before") {
        match piece {
            Raw::Text(text) => parts.last_mut().expect("it has one").push_str(&text),
            Raw::Value(value) => parts.extend([value, String::new()]),
        }
    }
    if !about.is_empty() {
        parts.push(about.into());
    }
    parts.join("\t")
}

/// A line of a file, without what is around it.
#[derive(Clone, Copy)]
struct Line<'a> {
    text: &'a str,
    start: usize,
}

impl<'a> Line<'a> {
    fn trimmed(text: &'a str, start: usize) -> Self {
        let before = text.len() - text.trim_start().len();
        Line {
            text: text.trim(),
            start: start + before,
        }
    }

    fn span(self) -> Span {
        Span {
            start: self.start,
            end: self.start + self.text.len(),
        }
    }
}

/// An original and what a file says about it.
struct Entry<'a> {
    original: Line<'a>,
    about: &'a str,
    /// The name of each form, which is empty for a text that has only one, and what it says.
    forms: Vec<(Line<'a>, Line<'a>)>,
}

impl Entry<'_> {
    /// What it's found by. Nothing when the original can't be read.
    fn key(&self) -> Option<Key> {
        let words = written(&pieces(self.original.text).ok()?);
        Some((words, self.about.to_string()))
    }
}

/// The text as it's written, and what it's `about`.
type Key = (String, String);

struct Reader {
    file: usize,
    errors: Vec<Error>,
}

impl Reader {
    fn error(&mut self, span: Span, message: impl Into<String>, fix: impl Into<String>) {
        let fix: String = fix.into();
        self.errors.push(Error {
            code: IN_TEXTS.into(),
            file: self.file,
            span,
            message: message.into(),
            fix: (!fix.is_empty()).then_some(fix),
            ..Error::default()
        });
    }

    fn entries<'a>(&mut self, text: &'a str) -> Vec<Entry<'a>> {
        let mut entries: Vec<Entry> = vec![];
        let mut start = 0;
        for line in text.split('\n') {
            let whole = Line::trimmed(line, start);
            start += line.len() + 1;
            if whole.text.is_empty() {
                continue;
            }
            if !line.starts_with([' ', '\t']) {
                entries.push(Entry {
                    original: whole,
                    about: "",
                    forms: vec![],
                });
                continue;
            }
            let Some(entry) = entries.last_mut() else {
                self.error(
                    whole.span(),
                    "This belongs to no text",
                    "write the original above it, at the start of a line",
                );
                continue;
            };
            if let Some(about) = whole.text.strip_prefix("about ") {
                entry.about = about.trim();
            } else if let Some(at) = whole.text.find('=') {
                let name = Line::trimmed(&whole.text[..at], whole.start);
                let says = Line::trimmed(&whole.text[at + 1..], whole.start + at + 1);
                entry.forms.push((name, says));
            } else {
                self.error(
                    whole.span(),
                    "This line says nothing",
                    "write `= ..` for a translation, `other = ..` for one of its forms, or put an original at the start of the line",
                );
            }
        }
        entries
    }

    /// What this entry says for a text of the app. Nothing when it isn't translated yet, or has a mistake.
    fn forms(
        &mut self,
        entry: &Entry,
        of: &Words,
        language: &str,
        rule: Rule,
    ) -> Option<Vec<Vec<Part>>> {
        if entry.forms.iter().all(|(_, says)| says.text.is_empty()) {
            return None;
        }
        let one = [""];
        let wanted = if of.count.is_some() { rule.1 } else { &one };
        let name = |form: &str| form.trim_end_matches('!').to_string();
        let names: Vec<String> = wanted.iter().map(|form| name(form)).collect();
        let before = self.errors.len();
        for (at, (form, says)) in entry.forms.iter().enumerate() {
            let twice = entry.forms[..at]
                .iter()
                .any(|(other, _)| other.text == form.text);
            if twice {
                let message = "This form is there twice".to_string();
                self.error(
                    form.span().or(says.span()),
                    message,
                    "leave out one of them",
                );
            } else if !names.iter().any(|name| name == form.text) {
                let (message, fix) = if of.count.is_none() {
                    let message = format!(
                        "This text has no forms, so nothing asks for `{}`",
                        form.text
                    );
                    (message, "write `= ..`".into())
                } else {
                    let message = match form.text {
                        "" => "This text has forms for its number".into(),
                        text => format!("`{language}` has no form `{text}` for whole numbers"),
                    };
                    (message, format!("it has {}", all_of(&names)))
                };
                self.error(form.span().or(says.span()), message, fix);
            }
        }
        let given = |name: &str| entry.forms.iter().find(|(form, _)| form.text == name);
        let missing: Vec<&String> = names
            .iter()
            .filter(|name| given(name).is_none_or(|(_, says)| says.text.is_empty()))
            .collect();
        if self.errors.len() == before && !missing.is_empty() {
            let lines = missing.iter().map(|name| format!("  {name} = .."));
            let all: Vec<String> = missing.iter().map(|it| it.to_string()).collect();
            self.error(
                entry.original.span(),
                format!("`{language}` also needs {} here", all_of(&all)),
                format!("add below it:\n{}", lines.collect::<Vec<_>>().join("\n")),
            );
        }
        if self.errors.len() > before {
            return None;
        }
        let mut all = vec![];
        for (form, name) in wanted.iter().zip(&names) {
            let (_, says) = given(name)?;
            let without = of.count.filter(|_| form.ends_with('!'));
            all.extend(self.parts(*says, of, without));
        }
        (self.errors.len() == before).then_some(all)
    }

    /// Reads one translation. It has all values of the original, but maybe not the one at `without`.
    fn parts(&mut self, says: Line, of: &Words, without: Option<usize>) -> Option<Vec<Part>> {
        let pieces = match pieces(says.text) {
            Ok(pieces) => pieces,
            Err(why) => {
                let fix =
                    "a brace in the text itself is written `\\{`, and a `\\` is written `\\\\`";
                self.error(says.span(), format!("This can't be read: {why}"), fix);
                return None;
            }
        };
        let parts = match placed(pieces, &of.values) {
            Ok(parts) => parts,
            Err(value) => {
                let close = closest(&value, of.values.iter().map(String::as_str));
                let fix = match (close, &*of.values) {
                    (Some(close), _) => format!("write `{{{close}}}`"),
                    (None, []) => "a brace in the text itself is written `\\{`".into(),
                    (None, all) => {
                        let all: Vec<String> = all.iter().map(|it| format!("{{{it}}}")).collect();
                        format!("it has {}", all_of(&all))
                    }
                };
                let message = format!("The original has no value `{{{value}}}`");
                self.error(says.span(), message, fix);
                return None;
            }
        };
        let missing = |at: &usize| Some(*at) != without && !parts.contains(&Part::Value(*at));
        let missing: Vec<String> = (0..of.values.len())
            .filter(missing)
            .map(|at| format!("{{{}}}", of.values[at]))
            .collect();
        if !missing.is_empty() {
            let message = format!("This leaves out {} of the original", all_of(&missing));
            self.error(
                says.span(),
                message,
                "put it where it belongs in the sentence",
            );
            return None;
        }
        Some(parts)
    }
}

/// What changes in a file of texts when the values in some originals have other names. The texts of the app before and after that are in
/// the same order.
pub(crate) fn renamed(before: &[Words], after: &[Words], text: &str) -> Vec<(Span, String)> {
    let mut reader = Reader {
        file: 0,
        errors: vec![],
    };
    let mut edits = vec![];
    for entry in reader.entries(text) {
        let key = entry.key();
        let uses = before.iter().zip(after);
        let mut new: Vec<(&Words, &Words)> = vec![];
        for (old, now) in uses.filter(|it| Some(it.0.key()) == key) {
            if !new.iter().any(|it| it.1.key() == now.key()) {
                new.push((old, now));
            }
        }
        let says = |(old, now): (&Words, &Words), says: Line| {
            let pieces = pieces(says.text).ok()?.into_iter().map(|it| match it {
                Raw::Value(value) => {
                    let at = old.values.iter().position(|it| *it == value);
                    Raw::Value(at.map_or(value, |at| now.values[at].clone()))
                }
                text => text,
            });
            Some(written(&pieces.collect::<Vec<_>>()))
        };
        let stays = new.iter().any(|(old, now)| old.key() == now.key());
        new.retain(|(old, now)| old.key() != now.key());
        let last = entry.forms.last().map_or(entry.original, |it| it.1).span();
        let end = text[last.end..]
            .find('\n')
            .map_or(text.len(), |at| last.end + at);
        for (at, &both) in new.iter().enumerate() {
            let forms = entry.forms.iter();
            let forms = forms.filter_map(|(form, line)| Some((form, line, says(both, *line)?)));
            if at == 0 && !stays {
                edits.push((entry.original.span(), both.1.words.clone()));
                edits.extend(forms.map(|(_, line, says)| (line.span(), says)));
                continue;
            }
            // Another place still has the text as it was, so this one gets an entry of its own.
            let mut copy = format!("\n\n{}", both.1.words);
            if !entry.about.is_empty() {
                copy += &format!("\n  about {}", entry.about);
            }
            for (form, _, says) in forms {
                let space = if form.text.is_empty() { "" } else { " " };
                copy += &format!("\n  {}{space}= {says}", form.text);
            }
            let end = Span { start: end, end };
            edits.push((end, copy));
        }
    }
    edits
}

impl Span {
    /// The other one when this one is empty.
    fn or(self, other: Span) -> Span {
        if self.start == self.end { other } else { self }
    }
}

/// Reads the translations of an app into it. A file of an error counts on after those of the check: the first of `files` comes right
/// after the last source.
pub fn translate(app: &mut App, files: &[Texts]) -> Vec<Error> {
    let first = app.files.len() - 1;
    let mut errors = vec![];
    let mut languages = vec![];
    for (at, file) in files.iter().enumerate() {
        let mut reader = Reader {
            file: first + at,
            errors: vec![],
        };
        let start = Span { start: 0, end: 0 };
        let rule = rule(file.language).filter(|_| file.language != ORIGINAL);
        let entries = reader.entries(file.text);
        let mut texts = HashMap::new();
        match rule {
            Some(rule) => {
                let mut known: HashMap<Key, &Words> = HashMap::new();
                for of in &app.words {
                    known.entry(of.key()).or_insert(of);
                }
                let mut seen = HashSet::new();
                for entry in &entries {
                    let Some(key) = entry.key() else {
                        let why = pieces(entry.original.text).err().unwrap_or_default();
                        let message = format!("This can't be read: {why}");
                        reader.error(entry.original.span(), message, "write it as in the source");
                        continue;
                    };
                    if !seen.insert(key.clone()) {
                        let fix = "leave out one of them. When they mean different things, each gets an `about ..`";
                        reader.error(entry.original.span(), "This text is there twice", fix);
                        continue;
                    }
                    // One that nothing uses any more does no harm. `drip texts` names it.
                    if let Some(of) = known.get(&key)
                        && let Some(forms) = reader.forms(entry, of, file.language, rule)
                    {
                        texts.insert(key, forms);
                    }
                }
                languages.push(Language {
                    name: file.language.into(),
                    rule: rule.0,
                    forms: rule.1,
                    texts,
                });
            }
            None if file.language == ORIGINAL => reader.error(
                start,
                "The texts in the source are the English ones already",
                "change them there. `en-GB.txt` is for another kind of English",
            ),
            None => reader.error(
                start,
                format!("Nobody knows a language `{}`", file.language),
                "name the file by the code of the language, such as `hi.txt` or `pt-BR.txt`",
            ),
        }
        reader.errors.sort_by_key(|error| error.span.start);
        errors.extend(reader.errors);
    }
    app.languages = languages;
    let names = [ORIGINAL]
        .into_iter()
        .chain(files.iter().map(|it| it.language));
    let names: Vec<String> = names.map(String::from).collect();
    for (file, span, name) in &app.picks {
        if names.contains(name) {
            continue;
        }
        errors.push(Error {
            code: NO_LANGUAGE.into(),
            file: *file,
            span: *span,
            message: format!(
                "The app has no texts in `{name}`, only in {}",
                all_of(&names)
            ),
            fix: Some(format!(
                "add the file `texts/{name}.txt`, or take one of `Language.all()`"
            )),
            ..Error::default()
        });
    }
    errors
}

/// What a file of a translator lacks.
pub struct Missing {
    /// What belongs at the end of the file.
    pub add: String,
    /// How many texts that adds, and how many were there without a translation.
    pub count: usize,
    pub empty: usize,
    /// The line of each one that nothing uses any more, and the text.
    pub unused: Vec<(usize, String)>,
}

/// Compares a file with the texts of the app. An error is a file with a name that is no language.
pub fn missing(app: &App, file: Texts) -> Result<Missing, String> {
    let rule = rule(file.language).filter(|_| file.language != ORIGINAL);
    let Some((_, forms)) = rule else {
        return Err(format!("There is no other language `{}`", file.language));
    };
    let mut reader = Reader {
        file: 0,
        errors: vec![],
    };
    let entries = reader.entries(file.text);
    let there: HashSet<Key> = entries.iter().filter_map(Entry::key).collect();
    let mut wanted = HashSet::new();
    let mut out = Missing {
        add: String::new(),
        count: 0,
        empty: 0,
        unused: vec![],
    };
    for of in &app.words {
        if !wanted.insert(of.key()) || there.contains(&of.key()) {
            continue;
        }
        if !(file.text.is_empty() && out.add.is_empty()) {
            // One empty line before it, however the file ends.
            let all = if out.add.is_empty() {
                file.text
            } else {
                &out.add
            };
            let ends = all.chars().rev().take_while(|c| *c == '\n').count();
            out.add += &"\n".repeat(2_usize.saturating_sub(ends));
        }
        out.count += 1;
        out.add += &of.words;
        if !of.about.is_empty() {
            out.add += &format!("\n  about {}", of.about);
        }
        let names = forms
            .iter()
            .map(|it| format!("\n  {} =", it.trim_end_matches('!')));
        match of.count {
            Some(_) => out.add.extend(names),
            None => out.add += "\n  =",
        }
        out.add += "\n";
    }
    for entry in &entries {
        if entry.key().is_some_and(|key| !wanted.contains(&key)) {
            let line = file.text[..entry.original.start].matches('\n').count() + 1;
            out.unused.push((line, entry.original.text.into()));
        } else if entry.forms.iter().all(|(_, says)| says.text.is_empty()) {
            out.empty += 1;
        }
    }
    Ok(out)
}

/// The plain texts that a view, a screen or a toast of the app gets, as warnings. Those in plugins and tests don't count.
pub fn untranslated(app: &App) -> Vec<Error> {
    let mut found: Vec<Error> = vec![];
    for decl in &app.decls {
        let from = &app.files[decl.file].from;
        if *from != From::App {
            continue;
        }
        let body = match &decl.kind {
            DeclKind::Fn(it) | DeclKind::Screen(it) | DeclKind::View(it) => it.body.as_ref(),
            DeclKind::On(on) => Some(&on.body),
            _ => None,
        };
        let Some(body) = body else { continue };
        let mut lets: HashMap<LocalId, &Expr> = HashMap::new();
        lets_in(Inside::Block(&body.block), &mut lets);
        each_expr(Inside::Block(&body.block), &mut |value| {
            let ExprKind::Call(call) = &value.kind else {
                return;
            };
            let Target::Decl(id) = call.to else { return };
            for (at, input) in call.inputs.iter().enumerate() {
                if let Some(input) = input
                    && shows(app, id, at)
                {
                    plain_texts(input, &lets, &mut |span| {
                        if !found
                            .iter()
                            .any(|it| (it.file, it.span) == (decl.file, span))
                        {
                            found.push(Error {
                                code: "W06".into(),
                                warning: true,
                                file: decl.file,
                                span,
                                message: "This text has no translations".into(),
                                fix: Some("write `tr(..)` around it when people read it".into()),
                                ..Error::default()
                            });
                        }
                    });
                }
            }
        });
    }
    found.sort_by_key(|error| (error.file, error.span.start));
    found
}

/// What each `let` stands for.
fn lets_in<'t>(part: Inside<'t>, lets: &mut HashMap<LocalId, &'t Expr>) {
    match part {
        Inside::Expr(value) => in_expr(value, &mut |part| lets_in(part, lets)),
        Inside::Block(block) => {
            for statement in &block.statements {
                if let StmtKind::Let { local, value, .. } = &statement.kind {
                    lets.insert(*local, value);
                }
            }
            in_block(block, &mut |part| lets_in(part, lets));
        }
    }
}

/// Whether people see this input. The names of an icon and of a person aren't texts to translate.
fn shows(app: &App, id: Id, input: usize) -> bool {
    let decl = &app.decls[id];
    let language = app.files[decl.file].from == From::Language;
    match &decl.kind {
        DeclKind::View(it) | DeclKind::Screen(it) => {
            !language
                || it
                    .inputs
                    .get(input)
                    .is_none_or(|it| it.name != "name" && it.name != "class")
        }
        DeclKind::Fn(_) => language && decl.name == "toast",
        _ => false,
    }
}

/// The places of the texts with letters that this value can be.
fn plain_texts(value: &Expr, lets: &HashMap<LocalId, &Expr>, found: &mut dyn FnMut(Span)) {
    let last = |block: &Block, found: &mut dyn FnMut(Span)| {
        if let Some(value) = &block.value {
            plain_texts(value, lets, found);
        }
    };
    match &value.kind {
        ExprKind::Text(pieces) => {
            let letters =
                |it: &Piece| matches!(it, Piece::Text(text) if text.contains(char::is_alphabetic));
            if pieces.iter().any(letters) {
                found(value.span);
            }
        }
        ExprKind::Local(id) => {
            if let Some(value) = lets.get(id) {
                plain_texts(value, lets, found);
            }
        }
        ExprKind::List(all) => all.iter().for_each(|it| plain_texts(it, lets, found)),
        ExprKind::If {
            branches,
            otherwise,
        } => {
            let bodies = branches.iter().map(|it| &it.body).chain(otherwise);
            bodies.for_each(|it| last(it, found));
        }
        ExprKind::Match { arms, .. } => arms.iter().for_each(|it| last(&it.body, found)),
        ExprKind::Some(value) => plain_texts(value, lets, found),
        ExprKind::Binary(Binary::OrElse | Binary::Else, a, b) => {
            plain_texts(a, lets, found);
            plain_texts(b, lets, found);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_has_one_way_to_be_written() {
        let read = |text| pieces(text).map(|it| written(&it));
        for (text, want) in [
            ("Hello {name}", "Hello {name}"),
            ("Say \\\"hi\\\"", "Say \"hi\""),
            ("a\\n\\{b} \\\\", "a\\n\\{b} \\\\"),
            ("\\r\\u{915}\\u{1F642}{a}\\u{0}", "\\rक🙂{a}\\u{0}"),
            ("{ a.b(1) }!", "{a.b(1)}!"),
            ("{xs.join(\", {y}\")} left", "{xs.join(\", {y}\")} left"),
            (
                "{if a { \"}\" } else { \"\\\"\" }}.",
                "{if a { \"}\" } else { \"\\\"\" }}.",
            ),
            ("नमस्ते {नाम}", "नमस्ते {नाम}"),
        ] {
            assert_eq!(read(text).as_deref(), Ok(want));
            assert_eq!(read(want).as_deref(), Ok(want));
        }
        for text in ["{a", "{}", "a\\", "{\"}", "{a(\"\\", "\\u0915", "\\u{d800}"] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn every_language_is_there_once() {
        let mut seen = HashSet::new();
        for (names, function, forms) in RULES.iter().chain(&MORE_RULES) {
            assert_eq!(function.is_empty(), forms.len() == 1);
            for name in names.split_whitespace() {
                assert!(seen.insert(name), "{name}");
            }
        }
        assert_eq!(rule("pt-PT").unwrap().0, "form_one");
        assert_eq!(rule("pt-BR").unwrap().0, "form_up_to_one");
        assert_eq!(rule("zh-Hant-TW").unwrap().1, ["other"]);
        assert!(rule("xx").is_none() && rule("hi_IN").is_none() && rule("").is_none());
    }
}
