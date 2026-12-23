//! Answers a question about one place in a file: which type is wanted there, which names fit, and what it may do.

use crate::check::{Checker, Node, Source, checker_for, read_all};
use crate::error::Span;
use crate::tree::FnKind;
use crate::typed::{Id, Type};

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
pub fn at(sources: &[Source], file: usize, at: usize) -> Option<Place> {
    let text = sources[file].text;
    let mut asked = sources.to_vec();
    let before = crate::read(text).errors.len();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let in_word = text[..at].ends_with(is_word) || text[at..].starts_with(is_word);
    let filled = format!("{} {HOLE} {}", &text[..at], &text[at..]);
    // The hole only helps where something is missing.
    let missing = !in_word && crate::read(&filled).errors.len() <= before;
    let at = if missing {
        asked[file].text = &filled;
        at + 1
    } else {
        at
    };
    let (trees, _) = read_all(&asked);
    let mut checker = checker_for(&asked, &trees);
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
    } = checker.probe.take()?.found?;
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
        let wants = want
            .filter(|want| *want != Type::Nil)
            .map(|want| self.show(&want));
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
        self.remember(span, Some(wants), names);
    }

    fn is_asked(&self, span: Span) -> bool {
        self.probe.as_ref().is_some_and(|probe| {
            probe.file == self.ctx.file
                && (span.start..=span.end).contains(&probe.at)
                && span.end - span.start <= probe.size
        })
    }

    fn remember(
        &mut self,
        span: Span,
        wants: Option<String>,
        names: Vec<(String, Type, &'static str)>,
    ) {
        let names = names
            .into_iter()
            .map(|(name, ty, kind)| Fit {
                name,
                ty: self.show(&ty),
                kind,
            })
            .collect();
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
            probe.found = Some(Found { place, function });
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
