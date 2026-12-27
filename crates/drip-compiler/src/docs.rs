//! What a file offers to others: the names that are `pub`, their types, their `///` comments and what a call may do.

use crate::check::{Checker, Source, checker_for, read_all};
use crate::error::{Error, Span};
use crate::tree::{self, FnKind, ItemKind, ThemePart, TyKind, TypeKind};
use crate::typed::{DeclKind, Id, Type};
use drip_code::Place;

pub struct Docs {
    pub name: String,
    pub plugin: bool,
    /// It isn't a file, but a name that every file has.
    pub built_in: bool,
    /// The `//` lines at the top of the file.
    pub about: Option<String>,
    /// What it uses of the phone, such as `Http("example.com")`.
    pub needs: Vec<String>,
    pub offers: Vec<Offer>,
}

pub struct Offer {
    pub kind: &'static str,
    pub name: String,
    /// How others write it: `bus.fetch_stops`, or only `Http` for what a plugin gives everyone who uses it.
    pub path: String,
    /// As it is declared, without the body.
    pub text: String,
    pub doc: Option<String>,
    pub may_pause: bool,
    pub may_change: bool,
    pub may_fail: bool,
    /// Functions that it gets. It also does what they do.
    pub calls: Vec<String>,
}

/// A longer value of a `let` says nothing that its name and type don't.
const LONGEST_VALUE: usize = 60;

/// Gives errors only when the file can't be read. Other mistakes don't matter here, and `check` shows them.
pub fn docs(sources: &[Source], file: usize) -> Result<Docs, Vec<Error>> {
    let source = sources[file];
    // Everything is shown the way the formatter writes it.
    let text = crate::format(source.text)?;
    let mut sources = sources.to_vec();
    sources[file].text = &text;
    let (trees, _) = read_all(&sources);
    let mut checker = checker_for(&sources, &trees);
    checker.run();
    checker.ctx.file = file;
    let mut docs = Docs {
        name: source.name.to_string(),
        plugin: source.plugin,
        built_in: false,
        about: about(&text),
        needs: vec![],
        offers: vec![],
    };
    for item in &trees[file].file.items {
        if let ItemKind::Needs(what) = &item.kind {
            docs.needs.push(checker.source(what.span).to_string());
        }
        if !item.public {
            continue;
        }
        let name = name_of(&item.kind);
        let id = name.and_then(|name| checker.own[file].get(&*name.text).copied());
        docs.offers.extend(checker.offer(item, id));
        // What others can use of a scope, once it's open.
        if let (ItemKind::Scope(scope), Some(id)) = (&item.kind, id) {
            for item in scope.items.iter().filter(|item| item.public) {
                let name = name_of(&item.kind);
                let members = checker.members.get(&id).into_iter().flatten().copied();
                let id = members
                    .into_iter()
                    .find(|&id| name.is_some_and(|it| it.text == checker.decls[id].name));
                docs.offers.extend(checker.offer(item, id));
            }
        }
    }
    Ok(docs)
}

/// Types without `pub` that say which members a type of the language has, or what a look can set.
const MEMBERS: [&str; 6] = ["Text", "Num", "List", "Map", "Look", "Whens"];

/// What the language itself has under this name, and the functions that are called on such a value. Nothing when it's no name of its own.
pub fn built_in(name: &str) -> Option<Docs> {
    let (trees, _) = read_all(&[]);
    let mut checker = checker_for(&[], &trees);
    checker.run();
    let file = trees.len() - 1;
    checker.ctx.file = file;
    let mut docs = Docs {
        name: name.into(),
        plugin: false,
        built_in: true,
        about: None,
        needs: vec![],
        offers: vec![],
    };
    let member_type = match name {
        "text" => "Text",
        "num" | "int" => "Num",
        "list" => "List",
        "map" => "Map",
        _ => name,
    };
    let own = |item: &&tree::Item| {
        name_of(&item.kind).is_some_and(|it| {
            (it.text == name && (item.public || MEMBERS.contains(&name)))
                || (member_type != name && it.text == member_type && MEMBERS.contains(&member_type))
        })
    };
    let with = |item: &&tree::Item| {
        let ItemKind::Fn(function) = &item.kind else {
            return false;
        };
        let first = function.inputs.first();
        item.public
            && first
                .is_some_and(|it| it.name.text == "self" && called_on(&it.ty) == Some(member_type))
    };
    let items = &trees[file].file.items;
    let has_own = items.iter().any(|item| own(&item));
    let all = items.iter().filter(own).chain(items.iter().filter(with));
    for item in all {
        // Several functions can share a name here, so this one is found by its place.
        let at = name_of(&item.kind).map(|it| it.span);
        let id = (0..checker.decls.len())
            .find(|&id| checker.decls[id].file == file && Some(checker.decls[id].span) == at);
        docs.offers.extend(checker.offer(item, id));
    }
    for offer in &mut docs.offers {
        offer.path.clone_from(&offer.name);
    }
    if has_own {
        let prefix = format!("{}_", name.to_lowercase());
        for item in items {
            let Some(item_name) = name_of(&item.kind) else {
                continue;
            };
            let Some(member) = item_name.text.strip_prefix(&prefix) else {
                continue;
            };
            // Only documented helpers belong to the public interface, such as `Clock.zone` and `App.wide`.
            if item.doc.is_none() {
                continue;
            }
            let id = (0..checker.decls.len()).find(|&id| {
                checker.decls[id].file == file && checker.decls[id].span == item_name.span
            });
            if let Some(mut offer) = checker.offer(item, id) {
                let dotted = format!("{name}.{member}");
                offer.text = offer.text.replacen(&item_name.text, &dotted, 1);
                offer.name = dotted.clone();
                offer.path = dotted;
                docs.offers.push(offer);
            }
        }
    }
    (!docs.offers.is_empty()).then_some(docs)
}

/// The name of the type that a function with `self` is for.
fn called_on(ty: &tree::Ty) -> Option<&str> {
    Some(match &ty.kind {
        TyKind::List(_) => "List",
        TyKind::Map(..) => "Map",
        TyKind::Named { path, .. } => match path.names[0].text.as_str() {
            "text" => "Text",
            "num" | "int" => "Num",
            name => name,
        },
        _ => return None,
    })
}

pub(crate) fn about(text: &str) -> Option<String> {
    let lines = text.lines().map_while(|line| {
        let line = line.strip_prefix("//")?;
        (!line.starts_with('/')).then(|| line.trim())
    });
    let lines: Vec<&str> = lines.collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn name_of(kind: &ItemKind) -> Option<&tree::Name> {
    Some(match kind {
        ItemKind::Env { binding, .. } => &binding.names[0],
        ItemKind::Let(it) => &it.names[0],
        ItemKind::State(it) => &it.name,
        ItemKind::Source(it) => &it.name,
        ItemKind::Scope(it) => &it.name,
        ItemKind::Fn(it) => &it.name,
        ItemKind::Type(it) => &it.name,
        ItemKind::Enum(it) => &it.name,
        ItemKind::Effect(it) => &it.name,
        ItemKind::Screen(it) => &it.name,
        ItemKind::View(it) => &it.name,
        ItemKind::Behavior(it) => &it.name,
        ItemKind::Theme(it) => &it.name,
        _ => return None,
    })
}

impl Checker<'_> {
    pub(crate) fn offer(&self, item: &tree::Item, id: Option<Id>) -> Option<Offer> {
        let until = |end: usize| {
            let start = item.span.start;
            let text = self.source(Span { start, end }).trim();
            text.strip_prefix("pub ").unwrap_or(text).to_string()
        };
        let (kind, text) = match &item.kind {
            ItemKind::Env { .. } => ("env", format!("env {}", self.typed(id?))),
            ItemKind::Let(it) => {
                let value = self.source(it.value.span);
                let short = value.len() <= LONGEST_VALUE && !value.contains('\n');
                let value = if short {
                    format!(" = {value}")
                } else {
                    String::new()
                };
                ("let", format!("let {}{value}", self.typed(id?)))
            }
            ItemKind::State(it) => {
                let (kind, place) = match it.saved {
                    None => ("state", ""),
                    Some(Place::Files) => ("saved", ""),
                    Some(Place::Device) => ("saved", "(in: .device)"),
                    Some(Place::Cache) => ("saved", "(in: .cache)"),
                };
                (kind, format!("{kind}{place} {}", self.typed(id?)))
            }
            ItemKind::Source(it) => {
                let id = id?;
                let saved = match &self.decls[id].kind {
                    DeclKind::Source {
                        saved: Some(Place::Device),
                        ..
                    } => "saved(in: .device) ",
                    DeclKind::Source {
                        saved: Some(Place::Cache),
                        ..
                    } if it.place == Some(Place::Cache) => "saved(in: .cache) ",
                    DeclKind::Source { saved: Some(_), .. } => "saved ",
                    _ => "",
                };
                let inputs = match (it.inputs.first(), it.inputs.last()) {
                    (Some(first), Some(last)) => {
                        let (start, end) = (first.span.start, last.span.end);
                        format!("({})", self.source(Span { start, end }))
                    }
                    _ => String::new(),
                };
                let ty = self.type_of(id);
                (
                    "source",
                    format!("{saved}source {}{inputs}: {ty}", it.name.text),
                )
            }
            ItemKind::Scope(it) => {
                let text = match (&it.within, it.inputs.last()) {
                    (Some(within), _) => until(within.span.end),
                    (None, Some(last)) => until(last.span.end) + ")",
                    (None, None) => until(it.name.span.end),
                };
                ("scope", text)
            }
            ItemKind::Fn(it) => {
                let kind = if it.kind == FnKind::Word {
                    "word"
                } else {
                    "function"
                };
                (kind, until(it.body.span.start))
            }
            ItemKind::Screen(it) => ("screen", until(it.body.span.start)),
            ItemKind::View(it) => ("view", until(it.body.span.start)),
            ItemKind::Behavior(it) => ("behavior", until(it.body.span.start)),
            ItemKind::Type(it) => {
                let handle = matches!(&it.kind, TypeKind::Record(fields) if fields.is_empty());
                (if handle { "handle" } else { "type" }, until(item.span.end))
            }
            ItemKind::Enum(_) => ("enum", until(item.span.end)),
            ItemKind::Effect(_) => ("effect", until(item.span.end)),
            ItemKind::Look(_) => ("look", until(item.span.end)),
            ItemKind::Theme(it) => {
                let mut text = until(it.name.span.end);
                if let Some(from) = &it.from {
                    text += &format!(" from {}", self.source(from.span));
                }
                // The names of its values are what others use. How it draws is its own matter.
                let values = it.parts.iter().filter_map(|part| match part {
                    ThemePart::Values(entry) => Some(self.source(entry.span)),
                    _ => None,
                });
                let values: String = values.map(|it| format!("  {it}\n")).collect();
                if !values.is_empty() {
                    text += &format!(" {{\n{values}}}");
                }
                ("theme", text)
            }
            _ => return None,
        };
        let name = match (&item.kind, id) {
            (ItemKind::Look(it), _) => self.source(it.of.as_ref()?.span).to_string(),
            (_, id) => self.decls[id?].name.clone(),
        };
        let direct = id.is_none_or(|id| self.sees_directly(id));
        let file = &self.files[self.ctx.file].name;
        let mut offer = Offer {
            kind,
            path: if direct {
                name.clone()
            } else {
                format!("{file}.{name}")
            },
            name,
            text,
            doc: item.doc.clone(),
            may_pause: kind == "effect",
            may_change: false,
            may_fail: false,
            calls: vec![],
        };
        if let Some(id) = id
            && let DeclKind::Fn(function) = &self.decls[id].kind
        {
            offer.may_pause = function.does.pauses;
            offer.may_change = function.does.changes;
            offer.may_fail = matches!(function.result, Type::OrError(..));
            let inputs = function.inputs.iter();
            let functions = inputs.filter(|it| matches!(it.ty.open().0, Type::Fn(..)));
            // The block of a word runs later, as work of its own.
            if function.kind != FnKind::Word {
                offer.calls = functions.map(|it| it.name.clone()).collect();
            }
        }
        Some(offer)
    }

    fn type_of(&self, id: Id) -> String {
        self.show(self.value_types.get(&id).unwrap_or(&Type::Wrong))
    }

    fn typed(&self, id: Id) -> String {
        format!("{}: {}", self.decls[id].name, self.type_of(id))
    }
}

impl Offer {
    /// `may pause, may fail`
    pub fn may(&self) -> Option<String> {
        let mut all: Vec<String> = vec![];
        if self.kind == "effect" {
            all.push("each call may pause".into());
        } else if self.may_pause {
            all.push("may pause".into());
        }
        all.extend(self.may_change.then(|| "may change state".into()));
        all.extend(self.may_fail.then(|| "may fail".into()));
        all.extend(
            self.calls
                .iter()
                .map(|name| format!("does what `{name}` does")),
        );
        (!all.is_empty()).then(|| all.join(", "))
    }
}

impl Docs {
    /// Short enough to be read as a whole.
    pub fn show(&self) -> String {
        let name = &self.name;
        if self.built_in {
            let mut out =
                format!("`{name}` is part of the language. No file needs a `use` for it.\n");
            self.show_offers(&mut out);
            return out;
        }
        let what = if self.plugin {
            "a plugin"
        } else {
            "a file of the app"
        };
        let mut out = format!("`{name}` is {what}. Write `use {name}` at the top of a file.\n");
        if let Some(about) = &self.about {
            out += &format!("{about}\n");
        }
        if !self.needs.is_empty() {
            out += &format!("It needs {}\n", self.needs.join(", "));
        }
        if self.offers.is_empty() {
            return out + "Nothing in it is `pub`, so others can't use anything of it.\n";
        }
        let (long, direct): (Vec<&Offer>, Vec<&Offer>) =
            self.offers.iter().partition(|it| it.path != it.name);
        if let Some(first) = long.first() {
            out += &format!(
                "Its names have the file before them, such as `{}`",
                first.path
            );
            let direct: Vec<String> = direct
                .iter()
                .filter(|it| it.kind != "look")
                .map(|it| format!("`{}`", it.name))
                .collect();
            if !direct.is_empty() {
                out += &format!(", but not {}", direct.join(", "));
            }
            out += ".\n";
        }
        self.show_offers(&mut out);
        out
    }

    fn show_offers(&self, out: &mut String) {
        for offer in &self.offers {
            out.push('\n');
            for line in offer.doc.iter().flat_map(|doc| doc.lines()) {
                *out += &format!("/// {}\n", line.trim());
            }
            *out += &offer.text;
            if let Some(may) = offer.may() {
                *out += &format!("  // {may}");
            }
            out.push('\n');
        }
    }
}
