//! Answers a question about one place in a file: which type is wanted there, which names fit, and what it may do. A place can
//! also be for a type, a look or something of a theme.

use crate::check::{Checker, Meaning, Node, Source, read_with};
use crate::error::Span;
use crate::tree::{FnKind, ItemKind};
use crate::typed::{Ability, DeclKind, Id, Type};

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
    file: usize,
    at: usize,
    /// The length of the smallest value around the place so far.
    size: usize,
    found: Option<Found>,
}

/// Stands for what isn't written yet.
const HOLE: &str = "hole_in_the_code";

pub(crate) fn is_hole(name: &str) -> bool {
    name == HOLE
}

/// `at` is a byte in the source of `file`. Gives nothing when no value can stand there.
pub fn at(sources: &[Source], file: usize, at: usize, run: crate::Runs) -> Option<Place> {
    let text = sources[file].text;
    let mut asked = sources.to_vec();
    let before = crate::read(text).errors.len();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let in_word = text[..at].ends_with(is_word) || text[at..].starts_with(is_word);
    // The hole only helps where something is missing. In a look or a theme that is a name with a value or a block.
    let filled = ["", ": 0", " { }"]
        .map(|value| format!("{} {HOLE}{value} {}", &text[..at], &text[at..]))
        .into_iter()
        .find(|filled| !in_word && crate::read(filled).errors.len() <= before);
    let at = at + usize::from(filled.is_some());
    if let Some(filled) = &filled {
        asked[file].text = filled;
    }
    let (mut trees, _) = read_with(&asked, &[]);
    let mut items = trees.iter().flat_map(|it| &it.items);
    let mut written = vec![];
    if items.any(|it| matches!(it.kind, ItemKind::UseMade(_))) {
        written = crate::made::make_names(sources, run);
        trees = read_with(&asked, &written).0;
    }
    let mut checker = Checker::new(&asked, &written, &trees);
    checker.probe = Some(Probe {
        file,
        at,
        size: usize::MAX,
        found: None,
    });
    checker.run();
    let Found {
        mut place,
        function,
        types_in,
    } = checker.probe.take()?.found?;
    if let Some(id) = types_in {
        place.names = checker.within(id, |c| c.types_here());
        return Some(place);
    }
    if let Some((id, reason)) = function.and_then(|id| Some((id, checker.why_not(id)?))) {
        place.may_pause = false;
        place.may_change = false;
        place.why = Some(format!("`{}` is called {reason}", checker.decls[id].name));
    }
    Some(place)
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
                // `.accent` where a colour goes.
                if let Some(group) = self.theme_group(&want) {
                    let of_theme = self.theme_names(group).into_iter().map(String::from);
                    names.splice(0..0, named(of_theme.collect(), &ty, "theme"));
                }
                Some(ty)
            }
        };
        self.remember(span, wants, names);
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
        let mut names: Vec<Fit> = [
            ("int", "whole numbers"),
            ("num", "decimals"),
            ("bool", "`true` or `false`"),
            ("text", "text"),
            ("duration", "a length of time"),
            ("time", "a moment"),
            ("date", "a day"),
        ]
        .map(|(name, what)| Fit {
            name: name.into(),
            ty: what.into(),
            kind: "type",
        })
        .into();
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
            Node::Fn(_) | Node::Test(_) => (true, true, None),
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
