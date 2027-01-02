//! What each name in the source means, noted while the app is checked. An editor asks this for a name under the cursor. Nobody else does,
//! so a check without that question notes nothing.

use super::looks::entries_of;
use super::names::Found;
use super::{Checker, NOT_MADE, Node};
use crate::error::Span;
use crate::tree::{self, EffectKind as TreeEffect, FnKind};
use crate::typed::*;
use std::collections::HashMap;

/// A name in the source.
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    pub file: usize,
    pub span: Span,
    pub means: Means,
}

pub(crate) struct Marks<'a> {
    all: Vec<Mark>,
    /// Which names are asked for. There are many, so nobody notes one for nothing.
    wanted: Box<dyn Fn(usize, Span) -> bool + 'a>,
}

impl<'a> Marks<'a> {
    pub fn new(wanted: impl Fn(usize, Span) -> bool + 'a) -> Self {
        Marks {
            all: vec![],
            wanted: Box::new(wanted),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Means {
    Decl(Id),
    File(usize),
    /// Something inside a function, by the place where it gets its name.
    Local(usize, Span, LocalKind, Type),
    /// A field of a record, or an input of anything else.
    Field(Id, usize),
    Case(Id, usize),
    /// A value of a case that has a name.
    Held(Id, usize, usize),
    /// A function or an event of an effect.
    Part(Id, usize),
    PartInput(Id, usize, usize),
    /// A part of the screen and the name of one of its looks.
    Look(Id, String),
    /// A group of a theme and a name in it.
    Theme(&'static str, String),
    Generic(Id, usize),
    /// A setting declared in a plugin's `pub settings { .. }`.
    Setting(usize),
    /// Something that the language knows and that is declared nowhere, with what it is.
    Word(&'static str),
}

/// A place in a file.
pub(crate) type At = (usize, Span);

pub(crate) const CURRENT: &str = "The scope that is open, or `nil`";
pub(crate) const OPEN: &str = "Opens the scope with these inputs, and closes one that is open";
pub(crate) const CLOSE: &str = "Closes the scope. What it has `saved` stays";
pub(crate) const FORGET: &str = "Removes what the scope with these inputs has `saved`";
pub(crate) const RAW: &str = "The value that this type is made from";
pub(crate) const MESSAGE: &str = "What went wrong, as a text";
pub(crate) const BACK: &str = "Closes this screen, with its answer when it gives one";
pub(crate) const ANSWER: &str =
    "Says what a function of an effect, or a source, gives in this test";
pub(crate) const AFTER: &str = "How long the answer takes, on the clock of the test";
pub(crate) const CALLS: &str = "How often this was called in this test";
pub(crate) const HAPPEN: &str =
    "Makes the event of an effect happen in this test, as when a plugin sends it";
pub(crate) const SHADER: &str =
    "Paints a box or a canvas figure on the graphics chip using a pure function";
pub(crate) const ON_OPEN: &str = "Happens once, when this is shown for the first time";
pub(crate) const ON_BACK: &str =
    "Happens when the user goes back with the phone while this is shown, and then the page stays";
pub(crate) const SHARED: &str = "Pairs this part with one of the same key that leaves in the same redraw, so it moves from there";
pub(crate) const MARK: &str = "Names this part so `scroll.show(key)` can scroll to it";
pub(crate) const ABOVE_FLIGHTS: &str =
    "Keeps this part above flying `shared` parts while they move";

pub(crate) fn about_ability(name: &str) -> &'static str {
    match name {
        "Equal" => "Any type whose values can be compared with `==`",
        "Order" => "Any type whose values have an order, for `<` and `sort`",
        "Key" => {
            "Any type that can be a key: an `int`, a `text`, an `enum` without values, or a `new` type of these"
        }
        "Save" => "Any type that can be `saved`",
        _ => "An ability",
    }
}

/// The types that every file has, with what they are.
pub(crate) const PLAIN: [(&str, &str); 8] = [
    ("int", "whole numbers"),
    ("num", "decimals"),
    ("bool", "`true` or `false`"),
    ("text", "text"),
    ("duration", "a length of time"),
    ("time", "a moment"),
    ("date", "a day"),
    ("view", "what a view draws"),
];

impl<'a> Checker<'a> {
    /// Notes what a name in the file that is being checked means.
    pub fn mark(&mut self, span: Span, means: impl FnOnce() -> Means) {
        self.mark_in(self.ctx.file, span, means);
    }

    pub fn mark_in(&mut self, file: usize, span: Span, means: impl FnOnce() -> Means) {
        // Nobody looks at what the compiler or the language wrote.
        let asked = file < self.given() && !self.is_written_at(span);
        if let Some(marks) = &mut self.marks
            && asked
            && (marks.wanted)(file, span)
        {
            let means = means();
            marks.all.push(Mark { file, span, means });
        }
    }

    pub fn mark_found(&mut self, span: Span, found: Found) {
        let file = self.ctx.file;
        let wanted = |it: &Marks| (it.wanted)(file, span);
        if !self.marks.as_ref().is_some_and(wanted) {
            return;
        }
        let means = match found {
            Found::Decl(id) => Means::Decl(id),
            Found::File(file) => Means::File(file),
            Found::ScopeInput(id, at) => Means::Field(id, at),
            Found::Local(id) => {
                let local = &self.ctx.locals[id];
                self.ruled(local.span).unwrap_or(Means::Local(
                    self.ctx.file,
                    local.span,
                    local.kind,
                    local.ty.clone(),
                ))
            }
        };
        self.mark(span, || means);
    }

    /// Whether a name at this place is one that the reader wrote for a type. In the functions for a rule the others are in the source. A
    /// default is looked at in its field too, so nothing in the function for it counts.
    fn is_written_at(&self, span: Span) -> bool {
        let owner = self.ctx.owner.filter(|&id| self.is_hidden(id));
        owner.is_some_and(|id| match self.nodes[id] {
            Node::Fn(it) if matches!(it.kind, FnKind::Rule | FnKind::RuleText) => {
                span == it.name.span
            }
            _ => true,
        })
    }

    /// The field that an input of the function for a rule stands for.
    fn ruled(&self, span: Span) -> Option<Means> {
        let owner = self.ctx.owner.filter(|&id| self.is_hidden(id))?;
        let is_its = |it: &RuleOf| it.test == owner || it.broken == owner;
        let (&of, _) = (self.rules.iter()).find(|it| it.1.each.iter().any(is_its))?;
        let mut fields = fields_of(self.nodes[of]).iter();
        let at = fields.position(|it| it.name.span == span)?;
        Some(Means::Field(of, at))
    }

    /// A function that the reader wrote for a type.
    fn is_hidden(&self, id: Id) -> bool {
        matches!(self.nodes[id], Node::Fn(it) if it.name.text.contains(' '))
    }

    pub fn mark_plain(&mut self, name: &tree::Name, ty: &Type) {
        let means = match ty {
            Type::Generic(id, at) => Means::Generic(*id, *at),
            _ => {
                let mut all = PLAIN.iter();
                let what = all.find(|it| it.0 == name.text);
                Means::Word(what.map_or("", |it| it.1))
            }
        };
        self.mark(name.span, || means);
    }

    /// All names, also those where something is declared, in the order of the source.
    pub fn all_marks(&mut self) -> Vec<Mark> {
        let Some(marks) = self.marks.take() else {
            return vec![];
        };
        let Marks {
            all: mut marks,
            wanted,
        } = marks;
        let noted = marks.len();
        self.own_names(&mut marks);
        let mut at = 0;
        marks.retain(|it| {
            at += 1;
            at <= noted || wanted(it.file, it.span)
        });
        // A name that is asked for twice while it's checked is noted twice.
        let mut all: Vec<(Mark, Option<At>)> = vec![];
        marks.retain(|it| !matches!(it.means, Means::File(NOT_MADE)));
        marks.sort_by_key(|it| (it.file, it.span.start, it.span.end));
        for mark in marks {
            let place = self.place_of(&mark.means);
            let same = |it: &&(Mark, Option<At>)| {
                (it.0.file, it.0.span) == (mark.file, mark.span)
                    && it.1 == place
                    && (place.is_some() || it.0.means == mark.means)
            };
            if all.iter().rev().take(4).find(same).is_none() {
                all.push((mark, place));
            }
        }
        all.into_iter().map(|it| it.0).collect()
    }

    fn own_names(&self, marks: &mut Vec<Mark>) {
        let answers = self.answered_parts();
        for id in 0..self.decls.len() {
            let file = self.decls[id].file;
            if file >= self.given() || self.is_hidden(id) {
                continue;
            }
            let mut add = |span: Span, means: Means| marks.push(Mark { file, span, means });
            let node = self.nodes[id];
            let declared = !self.decls[id].name.is_empty()
                // The place of a test is all of it.
                && !matches!(
                    node,
                    Node::Built(..) | Node::Turn(..) | Node::Test(..) | Node::Always(..)
                );
            if let Some(&(effect, at)) = answers.get(&id) {
                add(self.decls[id].span, Means::Part(effect, at));
            } else if declared {
                add(self.decls[id].span, Means::Decl(id));
            }
            for (at, field) in fields_of(node).iter().enumerate() {
                add(field.name.span, Means::Field(id, at));
            }
            let generics = match node {
                Node::Effect(it) => it.parts.iter().map(|part| &*part.generics).collect(),
                _ => vec![generics_of(node)],
            };
            for all in generics {
                for (at, generic) in all.iter().enumerate() {
                    add(generic.name.span, Means::Generic(id, at));
                }
            }
            match node {
                Node::Enum(it) => {
                    for (at, case) in it.cases.iter().enumerate() {
                        add(case.name.span, Means::Case(id, at));
                        for (n, value) in case.values.iter().enumerate() {
                            if let Some(name) = &value.name {
                                add(name.span, Means::Held(id, at, n));
                            }
                        }
                    }
                }
                Node::Effect(it) => {
                    for (at, part) in it.parts.iter().enumerate() {
                        add(part.name.span, Means::Part(id, at));
                        if let TreeEffect::Call { inputs, .. } = &part.kind {
                            for (n, input) in inputs.iter().enumerate() {
                                add(input.name.span, Means::PartInput(id, at, n));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for file in 0..self.given() {
            for item in &self.trees[file].file.items {
                let tree::ItemKind::Settings(owner, fields) = &item.kind else {
                    continue;
                };
                match owner {
                    None => {
                        for field in fields {
                            self.setting_names(marks, file, file, field);
                            if let Some(ty) = &field.ty {
                                if ty.text == "size" {
                                    marks.push(Mark {
                                        file,
                                        span: ty.span,
                                        means: Means::Word("a size in KB or MB"),
                                    });
                                } else if let Some(plain) = PLAIN.iter().find(|it| it.0 == ty.text)
                                {
                                    marks.push(Mark {
                                        file,
                                        span: ty.span,
                                        means: Means::Word(plain.1),
                                    });
                                } else if let Some(&id) = self.own[file].get(&*ty.text) {
                                    marks.push(Mark {
                                        file,
                                        span: ty.span,
                                        means: Means::Decl(id),
                                    });
                                }
                            }
                            match field.ceiling_names.as_slice() {
                                [single] => {
                                    if let Some(idx) = self
                                        .plugin_settings
                                        .iter()
                                        .position(|s| s.file == file && s.name == single.text)
                                    {
                                        marks.push(Mark {
                                            file,
                                            span: single.span,
                                            means: Means::Setting(idx),
                                        });
                                    }
                                }
                                [first, second] if first.text == "app" => {
                                    marks.push(Mark {
                                        file,
                                        span: first.span,
                                        means: Means::Word("the app's limits"),
                                    });
                                    let what = if second.text == "saved" {
                                        "the app's saved space limit"
                                    } else {
                                        "the app's memory limit"
                                    };
                                    marks.push(Mark {
                                        file,
                                        span: second.span,
                                        means: Means::Word(what),
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(owner) => {
                        let Some(pfile) = self.files.iter().position(|f| {
                            matches!(f.from, super::From::Plugin) && f.name == owner.text
                        }) else {
                            continue;
                        };
                        marks.push(Mark {
                            file,
                            span: owner.span,
                            means: Means::File(pfile),
                        });
                        for field in fields {
                            self.setting_names(marks, file, pfile, field);
                        }
                    }
                }
            }
        }
    }

    fn setting_names(
        &self,
        marks: &mut Vec<Mark>,
        file: usize,
        plugin: usize,
        field: &tree::Setting,
    ) {
        let Some((idx, setting)) = self
            .plugin_settings
            .iter()
            .enumerate()
            .find(|(_, s)| s.file == plugin && s.name == field.name.text)
        else {
            return;
        };
        marks.push(Mark {
            file,
            span: field.name.span,
            means: Means::Setting(idx),
        });
        // The app can choose a different case. Resolve the name written at each site.
        if let tree::ExprKind::Dot(name) = &field.value.kind
            && let Some(&id) = self.own[plugin].get(&*setting.ty)
            && let Node::Enum(en) = self.nodes[id]
            && let Some(at) = en.cases.iter().position(|case| case.name.text == name.text)
        {
            marks.push(Mark {
                file,
                span: name.span,
                means: Means::Case(id, at),
            });
        }
    }

    /// The functions in the block of an `answer Track { }`, and which part of the effect each one is.
    fn answered_parts(&self) -> HashMap<Id, (Id, usize)> {
        let mut all = HashMap::new();
        for decl in &self.decls {
            let DeclKind::Answer { effect, parts, .. } = &decl.kind else {
                continue;
            };
            let DeclKind::Effect { calls, .. } = &self.decls[*effect].kind else {
                continue;
            };
            for &part in parts.iter().flatten() {
                let name = self.decls[part].name.rsplit('.').next();
                if let Some(at) = calls.iter().position(|it| Some(&*it.name) == name) {
                    all.insert(part, (*effect, at));
                }
            }
        }
        all
    }

    /// Where what a name means gets that name. Nothing for what is declared nowhere.
    pub fn place_of(&self, means: &Means) -> Option<At> {
        let here =
            |id: Id, span: Span| (span != Span::default()).then(|| (self.decls[id].file, span));
        match means {
            Means::Decl(id) => match self.nodes[*id] {
                Node::Built(..) => {
                    let view = self.built.iter().find(|it| it.2 == *id)?.1;
                    here(view, self.decls[view].span)
                }
                _ => here(*id, self.decls[*id].span),
            },
            Means::File(file) => (*file < self.files.len()).then(|| (*file, Span::default())),
            Means::Local(file, span, ..) => Some((*file, *span)),
            Means::Field(id, at) => here(*id, fields_of(self.nodes[*id]).get(*at)?.name.span),
            Means::Case(id, at) => here(*id, self.case_tree(*id, *at)?.name.span),
            Means::Held(id, at, n) => {
                let value = self.case_tree(*id, *at)?.values.get(*n)?;
                here(*id, value.name.as_ref()?.span)
            }
            Means::Part(id, at) => here(*id, self.part_tree(*id, *at)?.name.span),
            Means::PartInput(id, at, n) => match &self.part_tree(*id, *at)?.kind {
                TreeEffect::Call { inputs, .. } => here(*id, inputs.get(*n)?.name.span),
                TreeEffect::Event(_) => None,
            },
            Means::Look(part, name) => {
                let mut looks = self
                    .looks
                    .iter()
                    .filter(|it| (it.part, &it.name) == (*part, name));
                let first = looks.clone().find(|it| it.file == self.language);
                let look = first.or_else(|| looks.next())?;
                Some((look.file, look.own))
            }
            Means::Theme(group, name) => {
                let place = |of_language: bool| {
                    (0..self.nodes.len()).find_map(|id| {
                        let Node::Theme(it) = self.nodes[id] else {
                            return None;
                        };
                        let file = self.decls[id].file;
                        if it.from.is_some() || of_language != (file == self.language) {
                            return None;
                        }
                        let entry = entries_of(it, group).find(|it| it.name.text == *name)?;
                        Some((file, entry.name.span))
                    })
                };
                place(true).or_else(|| place(false))
            }
            Means::Generic(id, at) => here(*id, generics_of(self.nodes[*id]).get(*at)?.name.span),
            Means::Setting(idx) => {
                let s = self.plugin_settings.get(*idx)?;
                (s.span != Span::default()).then_some((s.file, s.span))
            }
            Means::Word(_) => None,
        }
    }

    pub fn case_tree(&self, id: Id, at: usize) -> Option<&'a tree::Case> {
        match self.nodes[id] {
            Node::Enum(it) => it.cases.get(at),
            _ => None,
        }
    }

    pub fn part_tree(&self, id: Id, at: usize) -> Option<&'a tree::EffectPart> {
        match self.nodes[id] {
            Node::Effect(it) => it.parts.get(at),
            _ => None,
        }
    }

    /// Places that have the same name because they have to: the inputs of a view that a theme builds in another way, and those of a
    /// function that answers for an effect.
    pub fn same_places(&self) -> HashMap<At, At> {
        let mut same = HashMap::new();
        let mut add = |file: usize, own: &[tree::Field], of: usize, theirs: &[tree::Field]| {
            for (own, theirs) in own.iter().zip(theirs) {
                same.insert((file, own.name.span), (of, theirs.name.span));
            }
        };
        for &(_, view, built) in &self.built {
            let (own, theirs) = (fields_of(self.nodes[built]), fields_of(self.nodes[view]));
            add(self.decls[built].file, own, self.decls[view].file, theirs);
        }
        for (part, (effect, at)) in self.answered_parts() {
            if let Some(TreeEffect::Call { inputs, .. }) =
                self.part_tree(effect, at).map(|it| &it.kind)
            {
                let own = fields_of(self.nodes[part]);
                add(self.decls[part].file, own, self.decls[effect].file, inputs);
            }
        }
        same
    }
}

/// The fields of a record, or the inputs of anything else.
pub(crate) fn fields_of<'a>(node: Node<'a>) -> &'a [tree::Field] {
    match node {
        Node::Source(it) => &it.inputs,
        Node::Scope(it) => &it.inputs,
        Node::Fn(it) => &it.inputs,
        Node::Record(it) => match &it.kind {
            tree::TypeKind::Record(fields) => fields,
            tree::TypeKind::New(_) => &[],
        },
        Node::Effect(it) => &it.inputs,
        Node::Screen(it) => &it.inputs,
        Node::View(it) | Node::Built(it, _) => &it.inputs,
        Node::Behavior(it) => &it.inputs,
        Node::Turn(it, _) => &it.inputs,
        _ => &[],
    }
}

pub(crate) fn generics_of<'a>(node: Node<'a>) -> &'a [tree::Generic] {
    match node {
        Node::Fn(it) => &it.generics,
        Node::Record(it) => &it.generics,
        Node::Enum(it) => &it.generics,
        Node::View(it) => &it.generics,
        // Its functions share theirs.
        Node::Effect(it) => {
            let mut all = it.parts.iter().map(|part| &*part.generics);
            all.find(|all| !all.is_empty()).unwrap_or_default()
        }
        _ => &[],
    }
}
