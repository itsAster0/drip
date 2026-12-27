//! Answers a question about one place in a file: which type is wanted there, which names fit, and what it may do. A place can
//! also be for a type, a look or something of a theme.

use crate::check::marks::PLAIN;
use crate::check::{Checker, Meaning, Node, Source, read_with};
use crate::error::Span;
use crate::memo::read_once;
use crate::tree::{Field, FnKind, Item, ItemKind, TypeKind};
use crate::typed::{Ability, DeclKind, Id, Type};
use crate::words::{Comment, Kind, Word, Words, split};
use std::collections::HashSet;

/// What is known about a place.
pub struct Place {
    /// Nothing where any type will do, such as at the start of a line.
    pub wants: Option<String>,
    pub names: Vec<Fit>,
    pub may_pause: bool,
    pub may_change: bool,
    /// Why not, when it may not.
    pub why: Option<String>,
}

/// A name that can be written there.
pub struct Fit {
    pub name: String,
    pub ty: String,
    /// `let`, `field`, `function` and so on.
    pub kind: &'static str,
}

/// What was found while checking, before it's known who calls the function around the place.
pub(crate) struct Found {
    place: Place,
    function: Option<Id>,
    /// A type is wanted in this declaration. Which there are is known at the end.
    types_in: Option<Id>,
}

pub(crate) struct Probe {
    /// An editor also wants the names that don't fit.
    all: bool,
    others: Vec<Choice>,
    file: usize,
    at: usize,
    /// The length of the smallest value around the place so far.
    size: usize,
    found: Option<Found>,
}

/// A name that an editor offers.
#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    /// `size`, `.Tue`, or `many(..)` for what is called.
    pub name: String,
    /// Its type, or nothing where that needs a longer look.
    pub ty: String,
    pub kind: &'static str,
    pub doc: Option<String>,
    /// It has the type that is wanted here.
    pub fits: bool,
}

/// Stands for what isn't written yet.
const HOLE: &str = "hole_in_the_code";

pub(crate) fn is_hole(name: &str) -> bool {
    name == HOLE
}

/// `at` is a byte in the source of `file`. Gives nothing when no value can stand there.
pub fn at(sources: &[Source], file: usize, at: usize, run: crate::Runs) -> Option<Place> {
    Some(look_at(sources, file, at, run, false)?.0)
}

/// The same, with all other names that can be seen there when `all` is asked for.
fn look_at(
    sources: &[Source],
    file: usize,
    at: usize,
    run: crate::Runs,
    all: bool,
) -> Option<(Place, Vec<Choice>)> {
    let text = sources[file].text;
    let mut asked = sources.to_vec();
    let before = read_once(text).errors.len();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let in_word = text[..at].ends_with(is_word) || text[at..].starts_with(is_word);
    // The hole only helps where something is missing. In a look or a theme that is a name with a value or a block.
    let filled = ["", ": 0", " { }"]
        .map(|value| format!("{} {HOLE}{value} {}", &text[..at], &text[at..]))
        .into_iter()
        .find(|filled| !in_word && read_once(filled).errors.len() <= before);
    let at = at + usize::from(filled.is_some());
    if let Some(filled) = &filled {
        asked[file].text = filled;
    }
    let (written, _) = crate::made::make_names(sources, run);
    let (trees, _) = read_with(&asked, &written);
    let mut checker = Checker::new(&asked, &written, &trees);
    checker.probe = Some(Probe {
        all,
        others: vec![],
        file,
        at,
        size: usize::MAX,
        found: None,
    });
    if all {
        checker.run_in(&[file]);
    } else {
        checker.run();
    }
    let probe = checker.probe.take()?;
    let others = probe.others;
    let Found {
        mut place,
        function,
        types_in,
    } = probe.found?;
    if let Some(id) = types_in {
        place.names = checker.within(id, |c| c.types_here());
        return Some((place, vec![]));
    }
    if all {
        // An editor shows only the names.
        return Some((place, others));
    }
    if let Some((id, reason)) = function.and_then(|id| Some((id, checker.why_not(id)?))) {
        place.may_pause = false;
        place.may_change = false;
        place.why = Some(format!("`{}` is called {reason}", checker.decls[id].name));
    }
    Some((place, others))
}

/// Words that begin something at the top of a file.
const ITEMS: [&str; 20] = [
    "fn", "pub", "type", "enum", "let", "use", "screen", "view", "state", "saved", "source",
    "scope", "on", "test", "always", "effect", "behavior", "look", "theme", "needs",
];
/// The same in a function, and those that also begin a value.
const STATEMENTS: [&str; 6] = ["let", "var", "return", "for", "while", "fail"];
/// Before a field of a type, or in place of one.
const FIELDS: [&str; 2] = ["key", "rule"];
const VALUES: [&str; 5] = ["if", "match", "nil", "true", "false"];

/// What an editor offers at this byte, what fits first. Nothing in a comment, in a text and where something gets its name.
pub fn choices(sources: &[Source], file: usize, at: usize, run: crate::Runs) -> Vec<Choice> {
    let text = sources[file].text;
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..at].trim_end_matches(is_word).len();
    let Words {
        words, comments, ..
    } = split(text);
    let inside = |it: &Word| match it.kind {
        Kind::Piece => it.start <= at && at <= it.end,
        Kind::Int | Kind::Num | Kind::Duration | Kind::Color => it.start < at && at <= it.end,
        _ => false,
    };
    // The spaces at the end of a comment are no part of it.
    let noted = |it: &Comment| it.start < at && !text[it.start..at].contains('\n');
    if words.iter().any(inside) || comments.iter().any(noted) {
        return vec![];
    }
    let before: Vec<&Word> = words
        .iter()
        .filter(|it| it.end <= start && it.kind != Kind::End)
        .collect();
    let word = |it: &Word| &text[it.start..it.end];
    let begins = before
        .last()
        .is_none_or(|it| it.kind == Kind::BraceOpen || text[it.end..start].contains('\n'));
    if !begins && let Some(last) = before.last() {
        let first = before.iter().rev().nth(1);
        let first = first.is_none_or(|it| {
            matches!(it.kind, Kind::BraceOpen)
                || word(it) == "pub"
                || text[it.end..last.start].contains('\n')
        });
        let names =
            first && last.kind == Kind::Name && word(last) != "pub" && ITEMS.contains(&word(last));
        if names && !matches!(word(last), "use" | "look" | "on" | "needs")
            || matches!(last.kind, Kind::Let | Kind::Var | Kind::Fn | Kind::For)
        {
            return vec![];
        }
    }
    let dot = before
        .last()
        .filter(|it| it.kind == Kind::Dot && it.end == start);
    let place_before = if dot.is_some() {
        &before[..before.len() - 1]
    } else {
        &before[..]
    };
    let asks_saved_place = match place_before {
        [.., a, b, c, d]
            if word(a) == "saved"
                && b.kind == Kind::ParenOpen
                && c.kind == Kind::In
                && d.kind == Kind::Colon =>
        {
            true
        }
        [.., a, b, c] if word(a) == "saved" && word(b) == "source" && c.kind == Kind::In => true,
        _ => false,
    };
    if asks_saved_place {
        return vec![
            Choice {
                name: ".device".into(),
                ty: String::new(),
                kind: "place",
                doc: Some("Stays on this phone, out of backups, never cleared by Android.".into()),
                fits: true,
            },
            Choice {
                name: ".cache".into(),
                ty: String::new(),
                kind: "place",
                doc: Some("May be cleared when the phone is short of space.".into()),
                fits: true,
            },
        ];
    }
    // `stop.` and `f().`, but not the dot of `.Tue` (such as `f(.@)`).
    let owner = dot.and_then(|dot| {
        before.iter().rev().nth(1).filter(|it| {
            it.end == dot.start
                && matches!(
                    it.kind,
                    Kind::Name
                        | Kind::ParenClose
                        | Kind::BracketClose
                        | Kind::BraceClose
                        | Kind::QuoteEnd
                        | Kind::Question
                        | Kind::Int
                        | Kind::Num
                        | Kind::Duration
                        | Kind::Color
                        | Kind::True
                        | Kind::False
                        | Kind::Nil
                )
        })
    });
    let (place, others) = look_at(sources, file, at, run, true).unzip();
    let others = others.unwrap_or_default();
    let fits = place
        .map_or(vec![], |place| place.names)
        .into_iter()
        .map(|it| Choice {
            doc: others
                .iter()
                .find(|other| other.name == it.name)
                .and_then(|it| it.doc.clone()),
            name: it.name,
            ty: it.ty,
            kind: it.kind,
            fits: true,
        });
    let mut all: Vec<Choice> = fits.collect();
    if let Some(owner) = owner.filter(|it| it.kind == Kind::Name) {
        // `bus.` for a file, which has its own names and no members.
        let inside = format!("{}.", word(owner));
        let named = all.iter().chain(&others).filter_map(|it| {
            let name = it.name.strip_prefix(&inside)?.to_string();
            Some(Choice { name, ..it.clone() })
        });
        let named: Vec<Choice> = named.collect();
        let is_file = |it: &Choice| it.kind == "file" && it.name == word(owner);
        if others.iter().any(is_file) || !named.is_empty() && others.is_empty() {
            return named;
        }
    }
    if owner.is_some() {
        all.retain(|it| !it.name.starts_with('.'));
        return all;
    }
    if dot.is_some() {
        all.retain(|it| it.name.starts_with('.'));
        return all;
    }
    let known: HashSet<String> = all.iter().map(|it| it.name.clone()).collect();
    let value = !others.is_empty();
    all.extend(others.into_iter().filter(|it| !known.contains(&it.name)));
    // The braces around this place.
    let mut open: Vec<&Word> = vec![];
    for it in &before {
        match it.kind {
            Kind::BraceOpen => open.push(it),
            Kind::BraceClose => drop(open.pop()),
            _ => {}
        }
    }
    let of_type = open.iter().position(|it| {
        let line = text[..it.start].rsplit('\n').next().unwrap_or("").trim();
        let line = line.trim_start_matches("pub ");
        line.trim_start_matches("value ").starts_with("type ")
    });
    let in_type = of_type.is_some_and(|it| it + 1 == open.len());
    if let Some(brace) = of_type.map(|it| open[it]) {
        // A rule that isn't whole yet names some of the fields, and any of them can come next.
        let mut line = before
            .iter()
            .rev()
            .take_while(|it| it.start > brace.start && !text[it.start..start].contains('\n'));
        if line.any(|it| word(it) == "rule") {
            let fields = fields_at(text, brace.start);
            let fields = fields
                .into_iter()
                .filter(|it| all.iter().all(|other| other.name != it.name));
            let first = all.iter().position(|it| !it.fits).unwrap_or(all.len());
            let fields: Vec<Choice> = fields.collect();
            all.splice(first..first, fields);
        }
    }
    let words: Vec<&str> = match (begins, !open.is_empty()) {
        (true, false) => ITEMS.to_vec(),
        (true, true) if in_type => FIELDS.to_vec(),
        (true, true) if value => STATEMENTS.into_iter().chain(VALUES).collect(),
        (false, _) if value => VALUES.to_vec(),
        _ => vec![],
    };
    let word = |name: &str| Choice {
        name: name.into(),
        ty: String::new(),
        kind: "word",
        doc: None,
        fits: false,
    };
    all.extend(words.into_iter().map(word));
    all
}

/// The fields of the type around this byte.
fn fields_at(text: &str, at: usize) -> Vec<Choice> {
    let read = read_once(text);
    let around = |it: &&Item| it.span.start <= at && at <= it.span.end;
    let item = read.file.items.iter().find(around);
    let Some(ItemKind::Type(it)) = item.map(|it| &it.kind) else {
        return vec![];
    };
    let TypeKind::Record(fields) = &it.kind else {
        return vec![];
    };
    let field = |it: &Field| Choice {
        name: it.name.text.clone(),
        ty: text[it.ty.span.start..it.ty.span.end].into(),
        kind: "input",
        doc: it.doc.clone(),
        fits: false,
    };
    fields.iter().map(field).collect()
}

impl Checker<'_> {
    /// Remembers a value when it's around the place that was asked for. The smallest one is the last.
    pub(crate) fn probe(&mut self, span: Span, hint: Option<&Type>) {
        if !self.is_asked(span) {
            return;
        }
        let want = hint
            .map(|ty| self.known(ty))
            .filter(|ty| !ty.has_open() && !ty.is_wrong());
        let names = match &want {
            Some(want) => self.fitting(want),
            None => self.values_here(),
        };
        let mut names = self.fits(names);
        let wants = match want {
            Some(Type::Look(part)) => {
                let of = self.path_of(part);
                names = named(self.looks_of(part), &format!("a look of `{of}`"), "look");
                Some(format!("a look of `{of}`"))
            }
            Some(Type::Nil) | None => None,
            Some(want) => {
                let ty = self.show(&want);
                // `.accent` where a colour or brush goes.
                if let Some(group) = self.theme_group(&want) {
                    let of_theme = self.theme_names(group).into_iter().map(String::from);
                    names.splice(0..0, named(of_theme.collect(), &ty, "theme"));
                } else if matches!(want.open().0, Type::Named(id, _) if *id == self.known.brush) {
                    let of_theme = self.theme_names("colors").into_iter().map(String::from);
                    names.splice(0..0, named(of_theme.collect(), "Color", "theme"));
                }
                Some(ty)
            }
        };
        if self.probe.as_ref().is_some_and(|it| it.all) {
            let others = self.choices_here();
            if let Some(probe) = &mut self.probe {
                probe.others = others;
            }
        }
        self.remember(span, wants, names);
    }

    /// Every name that can be seen here.
    fn choices_here(&self) -> Vec<Choice> {
        let choice = |(name, found): (String, Meaning)| {
            let (ty, kind, doc) = match found {
                Meaning::Local(id) => (self.show(&self.ctx.locals[id].ty), "name", None),
                Meaning::ScopeInput(..) => (String::new(), "input", None),
                Meaning::File(_) => (String::new(), "file", None),
                Meaning::Decl(id) => {
                    let kind = match self.nodes[id] {
                        Node::Let(_) => "let",
                        Node::State(_) => "state",
                        Node::Source(_) => "source",
                        Node::Fn(_) => "function",
                        Node::Behavior(_) => "function",
                        Node::View(_) => "view",
                        Node::Screen(_) => "screen",
                        Node::Record(_) => "record",
                        Node::Enum(_) => "enum",
                        Node::Effect(_) => "effect",
                        Node::Scope(_) => "scope",
                        _ => return None,
                    };
                    let ty = self
                        .value_types
                        .get(&id)
                        .map_or(String::new(), |ty| self.show(ty));
                    (ty, kind, self.decls[id].doc.clone())
                }
            };
            let called = matches!(kind, "function" | "view" | "screen");
            let name = if called { format!("{name}(..)") } else { name };
            Some(Choice {
                name,
                ty,
                kind,
                doc,
                fits: false,
            })
        };
        self.visible_names()
            .into_iter()
            .filter_map(choice)
            .collect()
    }

    /// The same for what comes after a dot.
    pub(crate) fn probe_member(&mut self, span: Span, ty: &Type) {
        if !self.is_asked(span) {
            return;
        }
        let ty = self.known(ty);
        let names = self.members_of(&ty);
        let wants = format!("a member of `{}`", self.show(&ty));
        let names = self.fits(names);
        self.remember(span, Some(wants), names);
    }

    /// Cases such as `Weekday.Monday` and documented functions such as `Language.week()`.
    pub(crate) fn probe_static(&mut self, span: Span, id: Id) {
        if !self.is_asked(span) {
            return;
        }
        let of = &self.decls[id];
        let wants = format!("a member of `{}`", of.name);
        if let DeclKind::Enum { cases, .. } = &of.kind {
            let names = cases
                .iter()
                .map(|case| Fit {
                    name: if case.values.is_empty() {
                        case.name.clone()
                    } else {
                        format!("{}(..)", case.name)
                    },
                    ty: self.path_of(id),
                    kind: "case",
                })
                .collect();
            self.probe_name(span, &wants, |_| names);
        } else if of.file == self.language && matches!(of.kind, DeclKind::Handle(_)) {
            let prefix = format!("{}_", of.name.to_lowercase());
            self.probe_name(span, &wants, |c| {
                c.decls
                    .iter()
                    .filter_map(|decl| {
                        let name = decl.name.strip_prefix(&prefix)?;
                        let DeclKind::Fn(f) = &decl.kind else {
                            return None;
                        };
                        (decl.file == c.language && decl.doc.is_some()).then(|| Fit {
                            name: format!("{name}(..)"),
                            ty: c.show(&f.result),
                            kind: "function",
                        })
                    })
                    .collect()
            });
        }
    }

    /// The same for a type.
    pub(crate) fn probe_type(&mut self, span: Span) {
        if self.is_asked(span) {
            self.remember(span, Some("a type".into()), vec![]);
            let owner = self.ctx.owner;
            if let Some(found) = self.probe.as_mut().and_then(|probe| probe.found.as_mut()) {
                found.types_in = owner;
                (found.place.may_pause, found.place.may_change) = (false, false);
                found.place.why = None;
            }
        }
    }

    /// The same for the name of something that a look or a theme sets, with what each one takes.
    pub(crate) fn probe_name(
        &mut self,
        span: Span,
        wants: &str,
        names: impl FnOnce(&Self) -> Vec<Fit>,
    ) {
        if self.is_asked(span) {
            let names = names(self);
            // No other name can be there, whatever stands around it.
            if let Some(probe) = &mut self.probe {
                probe.others.clear();
            }
            self.remember(span, Some(wants.into()), names);
        }
    }

    fn fits(&self, names: Vec<(String, Type, &'static str)>) -> Vec<Fit> {
        let fit = |(name, ty, kind)| Fit {
            name,
            ty: self.show(&ty),
            kind,
        };
        names.into_iter().map(fit).collect()
    }

    /// Every type that can be named here, with what it is.
    fn types_here(&self) -> Vec<Fit> {
        // A `view` as a type is only for the inputs of views, and nobody looks for it.
        let plain = PLAIN.iter().filter(|it| it.0 != "view");
        let mut names: Vec<Fit> = plain
            .map(|(name, what)| Fit {
                name: (*name).into(),
                ty: (*what).into(),
                kind: "type",
            })
            .collect();
        let generics = self.ctx.owner.map(|id| self.generics(id));
        for generic in generics.iter().flat_map(|all| all.iter()) {
            let can = match generic.ability {
                None => "any type",
                Some(Ability::Equal) => "Equal",
                Some(Ability::Order) => "Order",
                Some(Ability::Key) => "Key",
                Some(Ability::Save) => "Save",
                Some(Ability::Number) => "Number",
            };
            names.push(Fit {
                name: generic.name.clone(),
                ty: can.into(),
                kind: "generic",
            });
        }
        for (name, what) in self.visible_names() {
            let Meaning::Decl(id) = what else { continue };
            let (ty, kind) = match &self.decls[id].kind {
                DeclKind::Record { fields, .. } => {
                    let fields = fields.iter();
                    let fields: Vec<String> = fields
                        .map(|field| format!("{}: {}", field.name, self.show(&field.ty)))
                        .collect();
                    (format!("{{ {} }}", fields.join(", ")), "record")
                }
                DeclKind::Enum { cases, .. } => {
                    let cases: Vec<String> =
                        cases.iter().map(|case| format!(".{}", case.name)).collect();
                    (cases.join(" "), "enum")
                }
                DeclKind::New(of) => (format!("new {}", self.show(of)), "type"),
                DeclKind::Handle(_) => ("held by the engine".into(), "handle"),
                DeclKind::Scope { .. } => ("one that is open".into(), "scope"),
                _ => continue,
            };
            names.push(Fit { name, ty, kind });
        }
        names
    }

    /// Every panel view that can stand after `over` on a screen: `(open: bool, close: () -> nil, body: view)`.
    pub(crate) fn panels_here(&self) -> Vec<Fit> {
        let close = Type::Fn([].into(), Type::Nil.into());
        let mut names = Vec::new();
        for (name, what) in self.visible_names() {
            let Meaning::Decl(id) = what else { continue };
            let DeclKind::View(view) = &self.decls[id].kind else {
                continue;
            };
            let fits = view.generics.is_empty()
                && view.inputs.len() == 3
                && view.inputs[0].ty == Type::Bool
                && view.inputs[1].ty == close
                && view.inputs[2].ty == Type::View;
            if fits {
                names.push(Fit {
                    name,
                    ty: "view".into(),
                    kind: "view",
                });
            }
        }
        names
    }

    fn is_asked(&self, span: Span) -> bool {
        self.probe.as_ref().is_some_and(|probe| {
            probe.file == self.ctx.file
                && (span.start..=span.end).contains(&probe.at)
                && span.end - span.start <= probe.size
        })
    }

    fn remember(&mut self, span: Span, wants: Option<String>, names: Vec<Fit>) {
        let (may_pause, may_change, why) = self.may_here();
        let node = self.ctx.owner.map(|id| (id, self.nodes[id]));
        let function = node.and_then(|(id, node)| matches!(node, Node::Fn(_)).then_some(id));
        if let Some(probe) = &mut self.probe {
            probe.size = span.end - span.start;
            let place = Place {
                wants,
                names,
                may_pause,
                may_change,
                why,
            };
            probe.found = Some(Found {
                place,
                function,
                types_in: None,
            });
        }
    }

    /// Whether a call here may pause and change state, as far as the place itself says.
    fn may_here(&self) -> (bool, bool, Option<String>) {
        let no = |why: &str| (false, false, Some(why.to_string()));
        let Some(owner) = self.ctx.owner else {
            return (true, true, None);
        };
        match self.nodes[owner] {
            Node::Fn(it) if it.kind == FnKind::Word => no("a `word fn` runs in the build"),
            Node::Fn(it) if it.kind == FnKind::Worker => no("a `worker fn` runs on its own thread"),
            Node::Fn(_) | Node::Test(_) => (true, true, None),
            Node::Always(_) => no("an `always` block cannot pause or change state"),
            _ if self.ctx.on_change => (true, false, Some("`on change` can't change state".into())),
            _ if self.ctx.event => (true, true, None),
            Node::View(_) | Node::Screen(_) | Node::Behavior(_) => no("this is drawn"),
            _ => no("this is worked out before anything runs"),
        }
    }
}

/// Names that are written with a dot before them.
fn named(names: Vec<String>, ty: &str, kind: &'static str) -> Vec<Fit> {
    let fit = |name| Fit {
        name: format!(".{name}"),
        ty: ty.into(),
        kind,
    };
    names.into_iter().map(fit).collect()
}
