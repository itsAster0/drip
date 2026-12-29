//! Declarations of all files: what they are called, who sees them and which types they have.

use super::marks::{Means, about_ability};
use super::{Ask, Checker, Ctx, Known, NOT_MADE, Names, Node, Of, all_of, closest, needed_first};
use crate::error::Span;
use crate::tree::{self, Item, ItemKind, ThemePart, TyKind};
use crate::typed::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What a name means at some place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Found {
    Local(LocalId),
    Decl(Id),
    /// An input of a scope, by its place.
    ScopeInput(Id, usize),
    File(usize),
}

/// Words that people bring from other languages, and what they are called here. What follows a name, as in `get(0)`, is
/// for a member.
pub(crate) const HABITS: [(&str, &str); 46] = [
    ("string", "text"),
    ("String", "text"),
    ("str", "text"),
    ("float", "num"),
    ("double", "num"),
    ("number", "num"),
    ("integer", "int"),
    ("boolean", "bool"),
    ("Bool", "bool"),
    ("Int", "int"),
    ("Integer", "int"),
    ("Long", "int"),
    ("Float", "num"),
    ("Double", "num"),
    ("Boolean", "bool"),
    ("length", "len"),
    ("size", "len"),
    ("append", "push"),
    ("add", "push"),
    ("push_back", "push"),
    ("removeAt", "remove"),
    ("delete", "remove"),
    ("contains", "has"),
    ("includes", "has"),
    ("print", "log"),
    ("println", "log"),
    ("Text", "text"),
    ("Column", "column"),
    ("Row", "row"),
    ("Button", "button"),
    ("reversed", "reverse"),
    ("sorted", "sort"),
    ("sortedBy", "sort"),
    ("sortBy", "sort"),
    ("sumOf", "sum"),
    ("minBy", "min"),
    ("maxBy", "max"),
    ("joined", "join"),
    ("joinToString", "join"),
    ("firstOrNull", "get(0)"),
    ("first", "get(0)"),
    ("first", "find"),
    ("isEmpty", "len == 0"),
    ("is_empty", "len == 0"),
    ("isNotEmpty", "len > 0"),
    ("forEach", "for"),
];

impl Checker<'_> {
    /// `type Token = new private text`: wherever `Token` stands, it means a `private Token`, so that nobody has to say it each time.
    fn made_from_private(&mut self) {
        loop {
            let before = self.private_new.len();
            for (&id, of) in &mut self.inside {
                *of = of.with(&mut |ty| match ty {
                    Type::Named(id, _) if self.private_new.contains(id) => {
                        Some(Type::private(ty.clone()))
                    }
                    _ => None,
                });
                if of.open().1 {
                    self.private_new.insert(id);
                }
            }
            if self.private_new.len() == before {
                return;
            }
        }
    }

    /// `type A = new B` and `type B = new A`: nobody could ever make one.
    fn made_from_itself(&mut self) {
        let needs = |id: Id| {
            let mut all = vec![];
            if let Some(of) = self.inside.get(&id) {
                of.any(&mut |ty| {
                    all.extend(match ty {
                        Type::Named(id, _) => Some(*id),
                        _ => None,
                    });
                    false
                });
            }
            all.retain(|id| self.inside.contains_key(id));
            all
        };
        let mut before = HashSet::new();
        let mut circles = vec![];
        for id in needed_first(self.nodes.len(), needs) {
            if needs(id).iter().any(|of| !before.contains(of)) {
                circles.push(id);
            }
            before.insert(id);
        }
        for id in circles {
            self.inside.insert(id, Type::Wrong);
            let (file, span, name) = (self.decls[id].file, self.decls[id].span, self.path_of(id));
            let message = format!("`{name}` is made from `{name}` itself");
            let fix = "make it from a type of the language, such as `text`";
            self.error_in(file, "E011", span, message, fix);
        }
    }
}

impl<'a> Checker<'a> {
    // Declarations.

    pub(super) fn declare(&mut self) {
        let trees = self.trees;
        for (file, tree) in trees.iter().enumerate() {
            let mut saw_targets = false;
            for item in &tree.file.items {
                if matches!(item.kind, ItemKind::Targets(_)) {
                    if saw_targets && !matches!(self.files[file].from, From::Plugin) {
                        self.error_in(
                            file,
                            "E096",
                            item.span,
                            "There are two `targets` lines",
                            "list all targets in one line",
                        );
                    }
                    saw_targets = true;
                }
                self.declare_item(file, item, None);
            }
        }
        for (file, tree) in trees.iter().enumerate() {
            for item in &tree.file.items {
                match &item.kind {
                    ItemKind::Use(name) => self.use_file(file, name),
                    ItemKind::UseMade(it) => self.use_made(file, it),
                    _ => {}
                }
            }
        }
        self.circles();
        self.known = self.find_known();
        for theme in 0..self.nodes.len() {
            let Node::Theme(it) = self.nodes[theme] else {
                continue;
            };
            for part in &it.parts {
                if let ThemePart::View(view) = part {
                    // Nobody finds it by its name.
                    let own = [&view.name.text];
                    let names = view.of.as_ref().map_or(own.to_vec(), |of| {
                        of.names.iter().map(|it| &it.text).collect()
                    });
                    let names = names.iter().map(|it| it.as_str()).collect::<Vec<_>>();
                    let name = format!("{}.{}", it.name.text, names.join("."));
                    let file = self.decls[theme].file;
                    self.add_decl(file, &name, view.name.span, None, Node::Built(view, theme));
                }
            }
        }
    }

    fn add_decl(
        &mut self,
        file: usize,
        name: &str,
        span: Span,
        scope: Option<Id>,
        node: Node<'a>,
    ) -> Id {
        self.decls.push(Decl {
            file,
            name: name.to_string(),
            span,
            public: false,
            doc: None,
            scope,
            member: scope.is_some(),
            was: Vec::new(),
            // Until its types are known.
            kind: DeclKind::Test(Body::default()),
        });
        self.nodes.push(node);
        self.decls.len() - 1
    }

    fn declare_item(&mut self, file: usize, item: &'a Item, scope: Option<Id>) {
        let nowhere = Span::default();
        let (name, span, node) = match &item.kind {
            ItemKind::Env { binding: it, .. } | ItemKind::Let(it) => {
                (&*it.names[0].text, it.names[0].span, Node::Let(it))
            }
            ItemKind::State(it) => (&*it.name.text, it.name.span, Node::State(it)),
            ItemKind::Source(it) => (&*it.name.text, it.name.span, Node::Source(it)),
            ItemKind::Scope(it) => (&*it.name.text, it.name.span, Node::Scope(it)),
            ItemKind::Fn(it) => (&*it.name.text, it.name.span, Node::Fn(it)),
            ItemKind::Type(it) => {
                let node = match &it.kind {
                    tree::TypeKind::Record(_) => Node::Record(it),
                    tree::TypeKind::New(_) => Node::New(it),
                };
                (&*it.name.text, it.name.span, node)
            }
            ItemKind::Enum(it) => (&*it.name.text, it.name.span, Node::Enum(it)),
            ItemKind::Effect(it) => (&*it.name.text, it.name.span, Node::Effect(it)),
            ItemKind::Screen(it) => (&*it.name.text, it.name.span, Node::Screen(it)),
            ItemKind::View(it) => (&*it.name.text, it.name.span, Node::View(it)),
            ItemKind::Theme(it) => (&*it.name.text, it.name.span, Node::Theme(it)),
            ItemKind::Behavior(it) => (&*it.name.text, it.name.span, Node::Behavior(it)),
            ItemKind::Word(it) => (&*it.name.text, it.name.span, Node::Word(it)),
            ItemKind::Look(it) => ("", item.span, Node::Look(it)),
            ItemKind::On(it) => ("", it.event.span, Node::On(it)),
            ItemKind::Test(it) => ("", item.span, Node::Test(it)),
            ItemKind::Always(it) => ("", item.span, Node::Always(it)),
            ItemKind::Needs(it) => ("", it.span, Node::Needs(it)),
            ItemKind::Answer {
                effect,
                with,
                parts,
                test,
            } => {
                let node = if *test {
                    if let Some(with) = with {
                        let message = "A stand-in for tests is written here, and no plugin has it";
                        let fix = "write the functions of the effect in `{ }` instead";
                        self.error_in(file, "E087", with.span, message, fix);
                    }
                    Node::StandIn(effect, parts)
                } else {
                    Node::Answer(effect, with.as_ref(), parts)
                };
                self.add_decl(file, "", effect.span, scope, node);
                // Nobody can call them by these names.
                for part in parts {
                    let name = format!(
                        "{}.{}",
                        effect.names[effect.names.len() - 1].text,
                        part.name.text
                    );
                    self.add_decl(file, &name, part.name.span, scope, Node::Fn(part));
                }
                return;
            }
            ItemKind::Limit(..) | ItemKind::Settings(..) | ItemKind::TestEnv(..) => {
                if scope.is_some() {
                    self.error_in(
                        file,
                        "E097",
                        item.span,
                        "A limit belongs to the whole app",
                        "write it outside the scope in app.drip",
                    );
                }
                return;
            }
            ItemKind::SourcePlace(place) => {
                if let Some(scope) = scope {
                    if let Some(&(_, first)) = self.scope_source_places.get(&scope) {
                        let scope_name = self.decls[scope].name.clone();
                        self.error_in(
                            file,
                            "E097",
                            item.span,
                            format!("`saved source in` is set twice in `{scope_name}`"),
                            "keep only one line",
                        )
                        .note(file, first, "first set here");
                    } else {
                        self.scope_source_places.insert(scope, (*place, item.span));
                    }
                } else if self.files[file].name != "app"
                    || matches!(self.files[file].from, From::Plugin)
                {
                    self.error_in(
                        file,
                        "E097",
                        item.span,
                        "Only `app.drip` sets the place for all `saved source` answers",
                        "move this line into `app.drip`, put it inside a `scope`, or write `saved(in: .device) source` on one source",
                    );
                } else if let Some((_, first_file, first_span)) = self.source_place {
                    self.error_in(
                        file,
                        "E097",
                        item.span,
                        "`saved source in` is set twice",
                        "keep only one line",
                    )
                    .note(first_file, first_span, "first set here");
                } else {
                    self.source_place = Some((*place, file, item.span));
                }
                return;
            }
            ItemKind::Ignore(it) => {
                if matches!(self.files[file].from, From::Plugin) {
                    let message = "Only the app turns warnings off, and not a plugin";
                    let fix = "leave it out, and write it in the `app.drip` of an app";
                    self.error_in(file, "E059", it.plugin.span, message, fix);
                }
                return;
            }
            ItemKind::Targets(names) => {
                if matches!(self.files[file].from, From::Plugin) {
                    let message = "Only the app lists its targets, and not a plugin";
                    let fix = "leave it out, and write it in the `app.drip` of an app";
                    self.error_in(file, "E096", item.span, message, fix);
                    return;
                }
                let mut seen = Vec::new();
                for name in names {
                    if !crate::KNOWN_TARGETS.contains(&name.text.as_str()) {
                        let message = format!("Unknown target `{}`", name.text);
                        let fix = format!("use one of: {}", crate::KNOWN_TARGETS.join(", "));
                        self.error_in(file, "E096", name.span, message, fix);
                    } else if seen.contains(&name.text.as_str()) {
                        let message = format!("`{}` is listed twice", name.text);
                        self.error_in(file, "E096", name.span, message, "leave out the second one");
                    } else {
                        seen.push(name.text.as_str());
                    }
                }
                return;
            }
            ItemKind::Use(_) | ItemKind::UseMade(_) | ItemKind::Statement(_) => return,
        };
        let was: &'a [tree::Was] = match node {
            Node::State(it) => &it.was,
            Node::Source(it) => &it.was,
            Node::Scope(it) => &it.was,
            Node::Record(it) | Node::New(it) => &it.was,
            Node::Enum(it) => &it.was,
            _ => &[],
        };
        let own = &self.files[file].name;
        let was_name = |path: &tree::Path| match path.names.as_slice() {
            [name] => format!("{own}.{}", name.text),
            names => {
                let names = names.iter().map(|name| &*name.text);
                names.collect::<Vec<_>>().join(".")
            }
        };
        let olds: Vec<String> = was.iter().map(|was| was_name(&was.path)).collect();
        let id = self.add_decl(file, name, span, scope, node);
        let turns = was.iter().zip(olds).map(|(was, old)| {
            let turn = was.turn.as_ref().map(|turn| {
                // Nobody can call it by this name.
                let called = format!("{name} was {}", turn.inputs[0].name.text);
                self.add_decl(file, &called, was.path.span, None, Node::Turn(turn, id))
            });
            Old { name: old, turn }
        });
        let was = turns.collect();
        if let ItemKind::Type(it) = &item.kind {
            self.declare_hidden(file, id, it);
        }
        self.decls[id].public = item.public;
        self.decls[id].doc.clone_from(&item.doc);
        self.checked.extend(item.checker.iter().map(|it| (id, it)));
        self.decls[id].was = was;
        if let Node::Scope(it) = node {
            self.scopes[file].push(id);
            for inner in &it.items {
                self.declare_item(file, inner, Some(id));
            }
        }
        if name.is_empty() || span == nowhere {
            return;
        }
        if let Some(scope) = scope {
            let before = self
                .members
                .get(&scope)
                .and_then(|ids| ids.iter().copied().find(|&id| self.decls[id].name == name));
            match before {
                Some(before) => self.twice(before, file, span),
                None => self.members.entry(scope).or_default().push(id),
            }
            return;
        }
        if file == self.language
            && let Node::Fn(it) = node
            && it
                .inputs
                .first()
                .is_some_and(|input| input.name.text == "self")
        {
            self.methods.entry(name).or_default().push(id);
            return;
        }
        match self.own[file].get(name) {
            Some(&before) => self.twice(before, file, span),
            None => {
                self.own[file].insert(name, id);
            }
        }
    }

    /// What the reader wrote for a type.
    fn declare_hidden(&mut self, file: usize, of: Id, it: &'a tree::Type) {
        let mut declare = |it: &'a tree::Fn| {
            let name = &*it.name.text;
            let id = self.add_decl(file, name, it.name.span, None, Node::Fn(it));
            self.hidden.insert((file, name.to_string()), id);
            self.hidden.insert((file, made_name(name)), id);
            id
        };
        let defaults = it.defaults.iter().map(|(at, it)| (*at, declare(it)));
        let defaults: Vec<_> = defaults.collect();
        let rules = it.rules.as_ref().map(|it| {
            let each = it.each.iter().map(|rule| RuleOf {
                fields: rule.fields.clone(),
                test: declare(&rule.test),
                broken: declare(&rule.broken),
            });
            Rules {
                each: each.collect(),
                keeps: declare(&it.keeps),
                sure: declare(&it.sure),
            }
        });
        if !defaults.is_empty() {
            self.given.insert(of, defaults.into());
        }
        self.rules.extend(rules.map(|rules| (of, Rc::new(rules))));
    }

    fn twice(&mut self, before: Id, file: usize, span: Span) {
        let (name, first) = (self.decls[before].name.clone(), self.decls[before].span);
        self.error_in(
            file,
            "E005",
            span,
            format!("There are two things called `{name}`"),
            "give one of them another name",
        )
        .note(file, first, "the first one is here");
    }

    /// As [`App::path`] gives it once all is checked.
    fn whole_name(&self, id: Id) -> String {
        format!(
            "{}.{}",
            self.files[self.decls[id].file].name, self.decls[id].name
        )
    }

    /// A name from before belongs to one value, and nothing else has it now: the phone finds a value only by its name.
    pub(super) fn old_names(&mut self) {
        for id in 0..self.nodes.len() {
            let (was, is_type) = match self.nodes[id] {
                Node::State(it) => (&it.was, false),
                Node::Source(it) => (&it.was, false),
                Node::Scope(it) => (&it.was, false),
                Node::Record(it) | Node::New(it) => (&it.was, true),
                Node::Enum(it) => (&it.was, true),
                _ => continue,
            };
            for (at, tree) in was.iter().enumerate() {
                let span = tree.path.span;
                let name = self.decls[id].was[at].name.clone();
                let file = self.decls[id].file;
                let kept = |c: &Self, other: Id| {
                    let kept = if is_type {
                        matches!(
                            c.nodes[other],
                            Node::Record(_) | Node::New(_) | Node::Enum(_)
                        )
                    } else {
                        matches!(
                            c.nodes[other],
                            Node::State(_) | Node::Source(_) | Node::Scope(_)
                        )
                    };
                    kept && c.decls[other].scope == c.decls[id].scope
                };
                let there = (0..self.nodes.len())
                    .find(|&other| kept(self, other) && self.whole_name(other) == name);
                if let Some(there) = there {
                    let (of, place) = (self.decls[there].file, self.decls[there].span);
                    if there == id && tree.turn.is_some() {
                        let message = format!(
                            "`{}` needs a new name to get another type",
                            self.decls[id].name
                        );
                        let fix = "give it one, and write the old one after `was`. An older release that comes back looks for its value under the old name, and would find it with a type that it doesn't know";
                        self.error_in(file, "E078", span, message, fix);
                        continue;
                    }
                    self.error_in(
                        file,
                        "E078",
                        span,
                        format!("`{name}` is still there, so nothing can take its place"),
                        "take the old line out, or leave it there and start the new value with it, without `was`",
                    )
                    .note(of, place, "here it is");
                    continue;
                }
                let has = |all: &[Old]| all.iter().any(|old| old.name == name);
                let twice = has(&self.decls[id].was[..at])
                    || (0..id).any(|other| kept(self, other) && has(&self.decls[other].was));
                if twice {
                    self.error_in(
                        file,
                        "E078",
                        span,
                        format!("`{name}` is the old name of something else already"),
                        "leave out one of the two",
                    );
                }
            }
        }
    }

    fn use_file(&mut self, file: usize, name: &'a tree::Name) {
        match self.file_called(file, name) {
            Some(at) if self.uses[file].contains(&at) => {
                self.error_in(
                    file,
                    "E005",
                    name.span,
                    format!("`{}` is used twice", name.text),
                    "leave out one of the two lines",
                );
            }
            Some(at) => {
                self.mark_in(file, name.span, || Means::File(at));
                self.uses[file].push(at);
            }
            None => {}
        }
    }

    /// The file or plugin with this name. The error is noted when there is none.
    fn file_called(&mut self, file: usize, name: &tree::Name) -> Option<usize> {
        let found = (0..self.language).find(|&at| self.files[at].name == name.text);
        match found {
            Some(at) => Some(at),
            None => {
                let names: Vec<_> = self.files[..self.language]
                    .iter()
                    .map(|file| file.name.clone())
                    .collect();
                let close = closest(&name.text, names.iter().map(String::as_str));
                let fix = match close {
                    Some(close) => format!("write `use {close}`"),
                    None => format!(
                        "make the file `{0}.drip`, or add the plugin `{0}`",
                        name.text
                    ),
                };
                let message = format!("There is no file or plugin called `{}`", name.text);
                self.missing.insert((file, name.text.clone()));
                self.error_in(file, "E002", name.span, message, fix);
                None
            }
        }
    }

    /// `use form.of(Outing) as outing`
    fn use_made(&mut self, file: usize, tree: &'a tree::UseMade) {
        let from = self.file_called(file, &tree.file);
        let name = &*tree.name.text;
        let own = self.own[file].get(name).map(|&id| self.decls[id].span);
        let made = self.names[file].iter().find(|it| it.tree.name.text == name);
        let used = || {
            let is_it =
                |item: &&tree::Item| matches!(&item.kind, ItemKind::Use(it) if it.text == name);
            self.trees[file]
                .file
                .items
                .iter()
                .find(is_it)
                .map(|it| it.span)
        };
        let before = own.or_else(|| Some(made?.tree.name.span)).or_else(used);
        if let Some(before) = before {
            let message = format!("There are two things called `{name}`");
            let fix = "give one of them another name";
            self.error_in(file, "E005", tree.name.span, message, fix)
                .note(file, before, "the first one is here");
        }
        let is_it = |it: &super::Written| {
            let mut all = it.used_as.iter();
            all.any(|(of, called)| *of == file && called == name)
        };
        let made = self.written.iter().position(is_it);
        let made = made.map_or(NOT_MADE, |at| self.given() + at);
        if let Some(from) = from {
            self.mark_in(file, tree.file.span, || Means::File(from));
        }
        self.mark_in(file, tree.name.span, || Means::File(made));
        self.names[file].push(Names { tree, from, made });
    }

    /// So many files were given. After them come those that the compiler wrote.
    pub fn given(&self) -> usize {
        self.language - self.written.len()
    }

    /// The files that this one can't do without.
    pub fn needs_files(&self, file: usize) -> impl Iterator<Item = usize> {
        let makers = self.names[file].iter().filter_map(|it| it.from);
        self.uses[file].iter().copied().chain(makers)
    }

    /// Looks at what is in each `use form.of(Outing) as outing`.
    pub(super) fn what_to_make(&mut self) {
        for file in 0..self.given() {
            for at in 0..self.names[file].len() {
                let (tree, from) = (self.names[file][at].tree, self.names[file][at].from);
                let ctx = Ctx {
                    file,
                    ..Ctx::default()
                };
                let before = std::mem::replace(&mut self.ctx, ctx);
                let of = tree.of.iter().map(|ty| match self.screen_at(ty) {
                    Some(id) => Of::Screen(id),
                    None => Of::Type(self.ty(ty)),
                });
                let of = of.collect();
                let maker = from.and_then(|from| self.maker_in(from, tree));
                self.ctx = before;
                self.asks.push(Ask {
                    file,
                    span: Span {
                        start: tree.file.span.start,
                        end: tree.name.span.end,
                    },
                    name: tree.name.text.clone(),
                    maker,
                    of,
                });
            }
        }
    }

    /// The screen with this name. A mistake in it is found when it's read as a type.
    fn screen_at(&mut self, ty: &tree::Ty) -> Option<Id> {
        let TyKind::Named { path, of } = &ty.kind else {
            return None;
        };
        let file = self.ctx.file;
        let (id, within) = match &path.names[..] {
            [name] => (*self.own[file].get(&*name.text)?, None),
            [of, name] => {
                let mut files = self.uses[file].iter();
                let at = *files.find(|&&at| self.files[at].name == of.text)?;
                let id = *self.own[at].get(&*name.text)?;
                (self.decls[id].public.then_some(id)?, Some(at))
            }
            _ => return None,
        };
        if !of.is_empty() || !matches!(self.nodes[id], Node::Screen(_)) {
            return None;
        }
        if let Some(at) = within {
            self.mark(path.names[0].span, || Means::File(at));
        }
        self.mark(path.names[path.names.len() - 1].span, || Means::Decl(id));
        Some(id)
    }

    /// The function that writes the names.
    fn maker_in(&mut self, from: usize, tree: &tree::UseMade) -> Option<Id> {
        let (name, span) = (&tree.maker.text, tree.maker.span);
        let id = self.find_in(from, name, span)?;
        if self.writes(id, tree.of.len()) {
            return Some(id);
        }
        let plugin = &tree.file.text;
        let shapes = super::count(tree.of.len(), "`Shape`").replace("`Shape`s", "`Shape`");
        let message = format!(
            "`{plugin}.{name}` can't make names from this. It would have to take {shapes} and give a `text`"
        );
        let fix = format!("see with `drip docs {plugin}` which of its functions can");
        let (file, place) = (self.decls[id].file, self.decls[id].span);
        self.error("E057", span, message, fix)
            .note(file, place, "it's declared here");
        None
    }

    /// Whether a function can write code from so many shapes.
    pub fn writes(&self, id: Id, count: usize) -> bool {
        let shape = |ty: &Type| matches!(ty, Type::Named(of, _) if *of == self.known.shape);
        let DeclKind::Fn(it) = &self.decls[id].kind else {
            return false;
        };
        let result = match &it.result {
            Type::OrError(of, _) => &**of,
            ty => ty,
        };
        let takes = it.inputs.len() == count && it.inputs.iter().all(|it| shape(&it.ty));
        let plain = it.kind == tree::FnKind::Plain && it.generics.is_empty();
        takes && plain && *result == Type::Text && self.maker_of(id).is_none()
    }

    /// The function after each `checked by`, which gets a `Use` and gives what to warn about.
    pub(super) fn who_checks(&mut self) {
        const FIX: &str = "write one such as `fn pattern(of: Use) -> [UseWarning] { }`";
        for (id, name) in std::mem::take(&mut self.checked) {
            let file = self.decls[id].file;
            let Some(by) = self.own[file].get(&*name.text).copied() else {
                let message = format!("There is no function called `{}` in this file", name.text);
                self.error_in(file, "E059", name.span, message, FIX);
                continue;
            };
            self.mark_in(file, name.span, || Means::Decl(by));
            if self.looks_at_uses(by) {
                self.checked_by.insert(id, by);
                continue;
            }
            let place = self.decls[by].span;
            let message = format!(
                "`{}` can't check a use. It takes a `Use` and gives a `[UseWarning]`",
                name.text
            );
            self.error_in(file, "E059", name.span, message, FIX).note(
                file,
                place,
                "it's declared here",
            );
        }
    }

    fn looks_at_uses(&self, id: Id) -> bool {
        let is = |ty: &Type, known: Id| matches!(ty, Type::Named(of, _) if *of == known);
        let DeclKind::Fn(it) = &self.decls[id].kind else {
            return false;
        };
        let takes = it.inputs.len() == 1 && is(&it.inputs[0].ty, self.known.use_);
        let gives = matches!(&it.result, Type::List(of) if is(of, self.known.use_warning));
        let plain = it.kind == tree::FnKind::Plain && it.generics.is_empty();
        takes && gives && plain && self.maker_of(id).is_none()
    }

    /// Reports each circle of files once, at the `use` that closes it.
    fn circles(&mut self) {
        let mut state = vec![0; self.files.len()];
        for file in 0..self.files.len() {
            self.follow_uses(file, &mut state, &mut vec![]);
        }
    }

    fn follow_uses(&mut self, file: usize, state: &mut [u8], path: &mut Vec<usize>) {
        if state[file] == 2 {
            return;
        }
        state[file] = 1;
        path.push(file);
        for next in self.needs_files(file).collect::<Vec<_>>() {
            if state[next] != 1 {
                self.follow_uses(next, state, path);
                continue;
            }
            let start = path.iter().position(|&at| at == next).unwrap_or(0);
            let mut names: Vec<_> = path[start..]
                .iter()
                .map(|&at| format!("`{}`", self.files[at].name))
                .collect();
            names.push(format!("`{}`", self.files[next].name));
            let span = self.trees[file]
                .file
                .items
                .iter()
                .find_map(|item| match &item.kind {
                    ItemKind::Use(name) | ItemKind::UseMade(tree::UseMade { file: name, .. })
                        if name.text == self.files[next].name =>
                    {
                        Some(name.span)
                    }
                    _ => None,
                })
                .unwrap_or_default();
            let message = if next == file {
                "A file can't use itself".to_string()
            } else {
                format!(
                    "Files can't use each other in a circle: {}",
                    names.join(" uses ")
                )
            };
            let fix = if next == file {
                "leave out this line"
            } else {
                "move what both need to a file of its own"
            };
            self.error_in(file, "E003", span, message, fix);
        }
        path.pop();
        state[file] = 2;
    }

    fn find_known(&self) -> Known {
        let id = |name: &str| self.own[self.language].get(name).copied().unwrap_or(0);
        Known {
            error: id("Error"),
            source: id("Source"),
            event: id("Event"),
            screen: id("Screen"),
            color: id("Color"),
            rgb: id("Rgb"),
            with_alpha: id("with_alpha"),
            brush: id("Brush"),
            moving: id("Moving"),
            space: id("Space"),
            corner: id("Corner"),
            font: id("Font"),
            theme: id("Theme"),
            look: id("Look"),
            whens: id("Whens"),
            transition: id("Transition"),
            spring: id("spring"),
            change: id("change"),
            own_event: id("event"),
            earlier: id("earlier"),
            wait: id("wait"),
            wait_until: id("wait_until"),
            always: id("always"),
            older: id("older"),
            connected: id("connected"),
            connection: id("Connected"),
            list_view: id("list"),
            phone: id("phone"),
            drag: id("drag"),
            text: id("Text"),
            num: id("Num"),
            list: id("List"),
            map: id("Map"),
            tr: id("tr"),
            use_language: id("language_use"),
            shape: id("Shape"),
            use_: id("Use"),
            use_warning: id("UseWarning"),
            sim: id("Sim"),
            fill_language: id("language_fill"),
            still: id("still"),
        }
    }

    // Finding names.

    /// The file whose names count here. What was made for a type sees what the file of its function sees.
    pub fn home(&self) -> usize {
        let written = self.written_at(self.ctx.file);
        written.and_then(|it| it.home).unwrap_or(self.ctx.file)
    }

    pub fn written_at(&self, file: usize) -> Option<&'a super::Written> {
        self.written.get(file.checked_sub(self.given())?)
    }

    /// Whether what is in this file belongs to the code that is being checked. A file with names that were made has its own ones
    /// besides those of its home.
    pub fn is_here(&self, file: usize) -> bool {
        file == self.home() || file == self.ctx.file
    }

    /// The files whose names count here, the nearest one first.
    pub fn own_files(&self) -> impl Iterator<Item = usize> + use<> {
        let (file, home) = (self.ctx.file, self.home());
        // In a function that is made, its name means the one for all types.
        let names = self
            .written_at(file)
            .is_some_and(|it| !it.used_as.is_empty());
        names.then_some(file).into_iter().chain([home])
    }

    /// What a file is called here.
    pub fn called(&self, file: usize) -> &str {
        let mut made = self.names[self.home()].iter();
        match made.find(|it| it.made == file) {
            Some(it) => &it.tree.name.text,
            None => &self.files[file].name,
        }
    }

    /// `trial.Mark` in what was made for that type. It works for these alone, without `use` and `pub`, and also when a local one
    /// is called `trial`.
    pub fn seen_type(&self, file: &str, name: &str) -> Option<Id> {
        let sees = &self.written_at(self.ctx.file)?.sees;
        let seen = sees
            .iter()
            .find(|it| it.module == file && it.name == name)?;
        let hidden = self.hidden.get(&(seen.file, name.to_string()));
        hidden.or_else(|| self.own[seen.file].get(name)).copied()
    }

    /// The name of a language's or plugin's declaration, when this file sees it without the plugin's name before it.
    pub fn sees_directly(&self, id: Id) -> bool {
        let decl = &self.decls[id];
        if !decl.public || self.files[decl.file].from != From::Plugin {
            return false;
        }
        match self.nodes[id] {
            Node::Effect(_) | Node::View(_) | Node::Behavior(_) | Node::Theme(_) => true,
            // `job Name() { }` is found on its own. As a function it's `background.job`.
            Node::Fn(it) => {
                it.kind != tree::FnKind::Word
                    && matches!(
                        it.inputs.last().map(|input| &input.ty.kind),
                        Some(TyKind::Fn { .. })
                    )
            }
            _ => false,
        }
    }

    /// The scope and those around it, from the inside out.
    pub fn scopes_around(&self, scope: Option<Id>) -> Vec<Id> {
        let mut all: Vec<Id> = vec![];
        let mut next = scope;
        while let Some(id) = next {
            // A scope in itself is reported where it's declared.
            if all.contains(&id) {
                break;
            }
            all.push(id);
            next = match &self.decls[id].kind {
                DeclKind::Scope { within, .. } => *within,
                _ => None,
            };
        }
        all
    }

    fn in_scope(&self, scope: Id, name: &str) -> Option<Found> {
        if let DeclKind::Scope { inputs, .. } = &self.decls[scope].kind
            && let Some(at) = inputs.iter().position(|input| input.name == name)
        {
            return Some(Found::ScopeInput(scope, at));
        }
        let other = self.decls[scope].file != self.home();
        self.members
            .get(&scope)?
            .iter()
            .copied()
            .find(|&id| self.decls[id].name == name && (!other || self.decls[id].public))
            .map(Found::Decl)
    }

    /// What a name means here. The nearest one counts: a local one, one of the scope, of the file, of a plugin, and then of the
    /// language. That way a new word of the language takes nothing away.
    pub fn find(&mut self, name: &str, span: Span) -> Option<Found> {
        let found = self.look_up(name, span)?;
        self.mark_found(span, found);
        Some(found)
    }

    fn look_up(&mut self, name: &str, span: Span) -> Option<Found> {
        let local = self
            .ctx
            .visible
            .iter()
            .rev()
            .copied()
            .find(|&id| self.ctx.locals[id].name == name);
        if let Some(id) = local {
            return Some(Found::Local(id));
        }
        if name == tree::TRANSLATED {
            return Some(Found::Decl(self.known.tr));
        }
        if name.contains(' ') {
            let id = self.hidden.get(&(self.ctx.file, name.to_string())).copied();
            return id.map(Found::Decl);
        }
        for scope in self.scopes_around(self.ctx.scope) {
            if let Some(found) = self.in_scope(scope, name) {
                return Some(found);
            }
        }
        let own = self.own_files().find_map(|it| self.own[it].get(name));
        if let Some(&id) = own {
            return Some(Found::Decl(id));
        }
        let file = self.home();
        if let Some(it) = self.names[file].iter().find(|it| it.tree.name.text == name) {
            return Some(Found::File(it.made));
        }
        if let Some(&at) = self.uses[file]
            .iter()
            .find(|&&at| self.files[at].name == name)
        {
            return Some(Found::File(at));
        }
        // Whether the function may use this is decided when it's known who calls it.
        let mut scopes = self.scopes[file].iter();
        let inside = scopes.find_map(|&scope| self.in_scope(scope, name));
        if inside.is_some() {
            return inside;
        }
        let found: Vec<Id> = self.uses[file]
            .iter()
            .filter_map(|&at| self.own[at].get(name).copied())
            .filter(|&id| self.sees_directly(id))
            .collect();
        if let [first, second, ..] = found.as_slice() {
            let fix = self.one_of_two(*first, *second);
            self.error("E009", span, format!("Two plugins have a `{name}`"), fix);
        }
        if let Some(&id) = found.first() {
            return Some(Found::Decl(id));
        }
        if self.files[self.home()].from == From::App
            && let Some(&file) = self.env_names.get(name)
            && let Some(id) = self.own[file].get(name)
        {
            return Some(Found::Decl(*id));
        }
        self.own[self.language]
            .get(name)
            .copied()
            .filter(|&id| self.decls[id].public || file == self.language)
            .map(Found::Decl)
    }

    /// A `pub` declaration of another file. The error is noted when there is none.
    pub fn find_in(&mut self, file: usize, name: &str, span: Span) -> Option<Id> {
        if file == NOT_MADE {
            return None;
        }
        let from = self.called(file).to_string();
        if let Some(&id) = self.own[file].get(name) {
            self.mark(span, || Means::Decl(id));
            if self.decls[id].public {
                return Some(id);
            }
            let place = self.decls[id].span;
            let edits = self.files[file].from == From::App;
            let item = self.item_start(id);
            let error = self.error(
                "E004",
                span,
                format!("`{from}.{name}` is private to its file"),
                if edits {
                    format!("write `pub` before it in `{from}.drip`, if others may use it")
                } else {
                    String::new()
                },
            );
            error.note(file, place, "it's declared here");
            if edits && let Some(at) = item {
                error.edits.push(crate::error::Edit {
                    file,
                    span: Span { start: at, end: at },
                    text: "pub ".into(),
                });
            }
            return None;
        }
        if !self
            .missing
            .insert((self.ctx.file, format!("{from}.{name}")))
        {
            return None;
        }
        // A scope's own names need the scope: `vtop.courses` means nothing when `courses` is in `Account`.
        let within = self.members.iter().find_map(|(&scope, ids)| {
            let there = ids.iter().any(|&id| self.decls[id].name == name);
            (there && self.decls[scope].file == file).then_some(scope)
        });
        if let Some(scope) = within {
            let scope = self.decls[scope].name.clone();
            self.error(
                "E060",
                span,
                format!("`{name}` belongs to the scope `{from}.{scope}`"),
                format!("write `in {from}.{scope}` before the `{{` and use `{name}`"),
            );
            return None;
        }
        let names: Vec<String> = self.public_names(file);
        let close = closest(name, names.iter().map(String::as_str)).map(str::to_string);
        let fix = match &close {
            Some(close) => format!("write `{from}.{close}`"),
            None if names.is_empty() => format!("`{from}` has nothing that is `pub`"),
            None => format!("`{from}` has {}", all_of(&names[..names.len().min(8)])),
        };
        let error = self.error(
            "E006",
            span,
            format!("There is no `{name}` in `{from}`"),
            fix,
        );
        if let Some(close) = close {
            error.edit(span, close);
        }
        None
    }

    /// Where the line of a declaration starts, for `pub`.
    fn item_start(&self, id: Id) -> Option<usize> {
        let decl = &self.decls[id];
        self.trees[decl.file]
            .file
            .items
            .iter()
            .find(|item| item.span.start <= decl.span.start && decl.span.end <= item.span.end)
            .map(|item| item.span.start)
    }

    fn public_names(&self, file: usize) -> Vec<String> {
        let mut names: Vec<_> = self.own[file]
            .iter()
            .filter(|(_, id)| self.decls[**id].public)
            .map(|(name, _)| name.to_string())
            .collect();
        names.sort();
        names
    }

    /// Every name that can be written here.
    pub fn visible_names(&self) -> Vec<(String, Found)> {
        let mut names: Vec<(String, Found)> = vec![];
        for &id in self.ctx.visible.iter().rev() {
            names.push((self.ctx.locals[id].name.clone(), Found::Local(id)));
        }
        for scope in self.scopes_around(self.ctx.scope) {
            if let DeclKind::Scope { inputs, .. } = &self.decls[scope].kind {
                for (at, input) in inputs.iter().enumerate() {
                    names.push((input.name.clone(), Found::ScopeInput(scope, at)));
                }
            }
            for &id in self.members.get(&scope).into_iter().flatten() {
                if self.decls[id].file == self.home() || self.decls[id].public {
                    names.push((self.decls[id].name.clone(), Found::Decl(id)));
                }
            }
        }
        let own = self
            .own_files()
            .flat_map(|it| self.own[it].values().copied());
        let mut ids: Vec<Id> = own.collect();
        if self.files[self.home()].from == From::App {
            for (name, &file) in &self.env_names {
                if file != self.ctx.file
                    && let Some(&id) = self.own[file].get(name.as_str())
                {
                    ids.push(id);
                }
            }
        }
        ids.sort_unstable();
        names.extend(
            ids.iter()
                .map(|&id| (self.decls[id].name.clone(), Found::Decl(id))),
        );
        for &file in &self.uses[self.home()] {
            names.push((self.files[file].name.clone(), Found::File(file)));
            let mut ids: Vec<Id> = self.own[file].values().copied().collect();
            ids.sort_unstable();
            for id in ids.into_iter().filter(|&id| self.decls[id].public) {
                if self.sees_directly(id) {
                    names.push((self.decls[id].name.clone(), Found::Decl(id)));
                } else {
                    names.push((self.path_of(id), Found::Decl(id)));
                }
            }
        }
        for it in self.names[self.home()]
            .iter()
            .filter(|it| it.made != NOT_MADE)
        {
            names.push((it.tree.name.text.clone(), Found::File(it.made)));
            let mut ids: Vec<Id> = self.own[it.made].values().copied().collect();
            ids.sort_unstable();
            let ids = ids.into_iter().filter(|&id| self.decls[id].public);
            names.extend(ids.map(|id| (self.path_of(id), Found::Decl(id))));
        }
        let mut ids: Vec<Id> = self.own[self.language].values().copied().collect();
        ids.sort_unstable();
        names.extend(
            ids.iter()
                .filter(|&&id| self.decls[id].public)
                .map(|&id| (self.decls[id].name.clone(), Found::Decl(id))),
        );
        names
    }

    /// Reports a name that nothing has. Each name is reported once in a file.
    pub fn unknown(&mut self, name: &str, span: Span, what: &str) {
        if !self.missing.insert((self.ctx.file, name.to_string())) {
            return;
        }
        let names = self.visible_names();
        let known = HABITS.iter().find(|(habit, _)| *habit == name);
        let known = known.map(|(_, ours)| *ours).filter(|ours| {
            names.iter().any(|(name, _)| name == ours)
                || matches!(*ours, "text" | "num" | "int" | "bool")
        });
        let close = known
            .or_else(|| {
                // `items` isn't a slip for the type `Item`, and `Itme` isn't one for the value `items`.
                let small = name.starts_with(|c: char| c.is_lowercase());
                let fits = |found: &Found| match found {
                    Found::Decl(id) => {
                        let is_type = matches!(
                            self.nodes[*id],
                            Node::Record(_) | Node::New(_) | Node::Enum(_)
                        );
                        if what == "type" {
                            is_type
                        } else {
                            !(is_type && small)
                        }
                    }
                    Found::File(_) => true,
                    Found::Local(_) | Found::ScopeInput(..) => what != "type",
                };
                let names = names.iter().filter(|(_, found)| fits(found));
                closest(name, names.map(|(name, _)| name.as_str()))
            })
            .map(str::to_string);
        // A file that is there and isn't used, or a name in one that is.
        let file = (0..self.language)
            .find(|&at| self.files[at].name == name && at != self.home())
            .map(|at| self.files[at].name.clone());
        let made = self.names[self.home()].iter().map(|it| it.made);
        let made = made.filter(|&at| at != NOT_MADE);
        let mut others = self.uses[self.home()].iter().copied().chain(made);
        let elsewhere = others.find_map(|at| {
            let id = *self.own[at].get(name)?;
            self.decls[id].public.then(|| self.path_of(id))
        });
        // Something of a plugin that isn't used.
        let unused = (0..self.given()).find(|&at| {
            self.files[at].from == From::Plugin
                && !self.uses[self.home()].contains(&at)
                && self.own[at]
                    .get(name)
                    .is_some_and(|&id| self.sees_directly(id))
        });
        let plugin = unused.map(|at| self.files[at].name.clone());
        let start = Span { start: 0, end: 0 };
        let message = format!("There is no {what} called `{name}`");
        if let Some(path) = elsewhere {
            self.error("E006", span, message, format!("write `{path}`"))
                .edit(span, path);
        } else if let Some(file) = file.or(plugin) {
            self.error(
                "E006",
                span,
                message,
                format!("add `use {file}` at the top of the file"),
            )
            .edit(start, format!("use {file}\n"));
        } else if let Some(close) = close {
            self.error("E006", span, message, format!("write `{close}`"))
                .edit(span, close);
        } else {
            self.error("E006", span, message, "");
        }
    }

    // Types.

    pub fn ty(&mut self, ty: &'a tree::Ty) -> Type {
        self.ty_at(ty, false)
    }

    /// `result` allows a `T!`.
    pub fn ty_at(&mut self, ty: &'a tree::Ty, result: bool) -> Type {
        self.probe_type(ty.span);
        match &ty.kind {
            TyKind::Nil => Type::Nil,
            TyKind::Paren(of) => self.ty_at(of, result),
            TyKind::Private(of) => Type::private(self.ty(of)),
            TyKind::Maybe(of) => {
                let of_ty = self.ty(of);
                if matches!(of_ty.open().0, Type::Maybe(_)) {
                    self.error(
                        "E018",
                        ty.span,
                        "A `T?` can't hold another `T?`",
                        "write one `?`",
                    );
                }
                Type::maybe(of_ty)
            }
            TyKind::List(of) => {
                let of_ty = self.ty(of);
                self.no_maybe_inside(&of_ty, of.span, "A list");
                Type::list(of_ty)
            }
            TyKind::Map(key, value) => {
                let (key_ty, value_ty) = (self.ty(key), self.ty(value));
                self.no_maybe_inside(&value_ty, value.span, "A map");
                if !self.has_ability(&key_ty, Ability::Key) {
                    let shown = self.show(&key_ty);
                    self.error(
                        "E019",
                        key.span,
                        format!("A `{shown}` can't be the key of a map"),
                        "a key is an `int`, a `text`, an `enum` without values, or a `new` type of these",
                    );
                }
                Type::Map(Rc::new(key_ty), Rc::new(value_ty))
            }
            TyKind::OrError(of, kind) => {
                let of_ty = self.ty(of);
                if !result {
                    let shown = self.source(ty.span);
                    self.error(
                        "E017",
                        ty.span,
                        format!("`{shown}` can only be the result of a function"),
                        "handle the error where the function is called, and keep only the value",
                    );
                    return of_ty;
                }
                let kind = match kind {
                    None => self.known.error,
                    Some(path) => match self.path(path, "kind of error") {
                        Some(id) if matches!(self.nodes[id], Node::Enum(_)) => {
                            self.check_error_kind(id, path.span);
                            id
                        }
                        Some(_) => {
                            let shown = self.source(path.span);
                            self.error(
                                "E012",
                                path.span,
                                format!(
                                    "`{shown}` isn't an `enum`, so it can't say what went wrong"
                                ),
                                format!("write `enum {shown} {{ }}` with a case for each reason"),
                            );
                            self.known.error
                        }
                        None => self.known.error,
                    },
                };
                Type::OrError(Rc::new(of_ty), kind)
            }
            TyKind::Fn { inputs, result } => {
                let inputs = inputs.iter().map(|ty| self.ty(ty)).collect();
                Type::Fn(inputs, Rc::new(self.ty_at(result, true)))
            }
            TyKind::Named { path, of } => {
                let of_types: Vec<Type> = of.iter().map(|ty| self.ty(ty)).collect();
                if let [name] = path.names.as_slice()
                    && let Some(plain) = self.plain_type(&name.text)
                {
                    self.mark_plain(name, &plain);
                    if !of.is_empty() {
                        let name = &name.text;
                        self.error(
                            "E012",
                            ty.span,
                            format!("`{name}` holds no other type"),
                            format!("write only `{name}`"),
                        );
                    }
                    return plain;
                }
                // What people write for a list or a map.
                if let ([name], [first, ..]) = (path.names.as_slice(), of.as_slice())
                    && matches!(&*name.text, "List" | "Array" | "Map" | "Dict")
                    && !self.own[self.home()].contains_key(&*name.text)
                {
                    let first = self.source(first.span);
                    let right = match of.get(1) {
                        Some(second) => format!("[{first}: {}]", self.source(second.span)),
                        None => format!("[{first}]"),
                    };
                    self.error(
                        "E012",
                        ty.span,
                        format!("There is no type called `{}`", name.text),
                        format!("write `{right}`"),
                    )
                    .edit(ty.span, right);
                    return Type::Wrong;
                }
                let Some(id) = self.path(path, "type") else {
                    return Type::Wrong;
                };
                let wanted = match self.nodes[id] {
                    Node::Record(it) => it.generics.len(),
                    Node::Enum(it) => it.generics.len(),
                    Node::New(_) | Node::Scope(_) => 0,
                    _ => {
                        let shown = self.source(path.span);
                        let what = self.what(id);
                        self.error(
                            "E012",
                            path.span,
                            format!("`{shown}` is {what}, not a type"),
                            "",
                        );
                        return Type::Wrong;
                    }
                };
                if wanted != of.len() {
                    let shown = self.source(path.span);
                    let fix = if wanted == 0 {
                        format!("write only `{shown}`")
                    } else {
                        format!("write what it holds, as in `{shown}<int>`")
                    };
                    self.error(
                        "E012",
                        ty.span,
                        format!(
                            "`{shown}` takes {}, but there {} {}",
                            super::count(wanted, "type"),
                            if of.len() == 1 { "is" } else { "are" },
                            of.len()
                        ),
                        fix,
                    );
                    return Type::Wrong;
                }
                let named = Type::Named(id, of_types.into());
                match self.private_new.contains(&id) {
                    true => Type::private(named),
                    false => named,
                }
            }
        }
    }

    fn plain_type(&self, name: &str) -> Option<Type> {
        if let Some(owner) = self.ctx.owner
            && let Some(at) = self
                .generics(owner)
                .iter()
                .position(|generic| generic.name == name)
        {
            return Some(Type::Generic(owner, at));
        }
        Some(match name {
            "int" => Type::Int,
            "num" => Type::Num,
            "bool" => Type::Bool,
            "text" => Type::Text,
            "duration" => Type::Duration,
            "time" => Type::Time,
            "date" => Type::Date,
            "view" => Type::View,
            _ => return None,
        })
    }

    fn no_maybe_inside(&mut self, ty: &Type, span: Span, what: &str) {
        if matches!(ty.open().0, Type::Maybe(_)) {
            let shown = self.show(ty);
            self.error(
                "E018",
                span,
                format!("{what} can't hold a `{shown}`"),
                "use an `enum` or a record that says what is missing",
            );
        }
    }

    /// `Course` or `vtop.Course`. The error is noted.
    pub fn path(&mut self, path: &'a tree::Path, what: &str) -> Option<Id> {
        let first = &path.names[0];
        if let [file, name] = &path.names[..]
            && let Some(id) = self.seen_type(&file.text, &name.text)
        {
            return Some(id);
        }
        // In a type, only declarations count, so a local name in the way is no mistake.
        let locals = std::mem::take(&mut self.ctx.visible);
        let found = self.find(&first.text, first.span);
        self.ctx.visible = locals;
        match (found, path.names.as_slice()) {
            (Some(Found::Decl(id)), [_]) => Some(id),
            (Some(Found::File(file)), [_, name]) => self.find_in(file, &name.text, name.span),
            (Some(Found::File(_)), [_]) => {
                self.error(
                    "E012",
                    path.span,
                    format!("`{}` is a file, not a {what}", first.text),
                    format!("write `{}.` and a name from it", first.text),
                );
                None
            }
            (Some(_), _) => {
                let shown = self.source(path.span);
                self.error("E012", path.span, format!("`{shown}` isn't a {what}"), "");
                None
            }
            (None, _) => {
                self.unknown(&first.text, first.span, what);
                None
            }
        }
    }

    /// `a function`, `a screen` and so on.
    pub fn what(&self, id: Id) -> &'static str {
        match self.nodes[id] {
            Node::Let(_)
                if self.env_names.get(&self.decls[id].name) == Some(&self.decls[id].file) =>
            {
                "an environment name"
            }
            Node::Let(_) => "a `let`",
            Node::State(_) => "a state",
            Node::Source(_) => "a source",
            Node::Scope(_) => "a scope",
            Node::Fn(_) => "a function",
            Node::Record(_) | Node::New(_) => "a type",
            Node::Enum(_) => "an `enum`",
            Node::Effect(_) => "an effect",
            Node::Screen(_) => "a screen",
            Node::View(_) | Node::Built(..) => "a view",
            Node::Behavior(_) => "a behaviour",
            Node::Theme(_) => "a theme",
            Node::Word(_) => "made by a word",
            _ => "something else",
        }
    }

    // Signatures.

    /// Works in the file and scope of a declaration, and then goes back to where it was.
    pub fn within<T>(&mut self, id: Id, work: impl FnOnce(&mut Self) -> T) -> T {
        let ctx = Ctx {
            file: self.decls[id].file,
            owner: Some(id),
            scope: self.decls[id].scope,
            ..Ctx::default()
        };
        let before = std::mem::replace(&mut self.ctx, ctx);
        let result = work(self);
        self.ctx = before;
        result
    }

    pub(super) fn signatures(&mut self) {
        for id in 0..self.nodes.len() {
            let tree = match self.nodes[id] {
                Node::Fn(it) => &it.generics,
                Node::Record(it) => &it.generics,
                Node::Enum(it) => &it.generics,
                Node::View(it) => &it.generics,
                // Each call works out its own, so all functions of an effect can share the first one.
                Node::Effect(it) => {
                    let mut all = it.parts.iter().map(|part| &part.generics);
                    match all.find(|it| !it.is_empty()) {
                        Some(first) => first,
                        None => continue,
                    }
                }
                _ => continue,
            };
            if tree.is_empty() {
                continue;
            }
            if let Node::Enum(it) = self.nodes[id]
                && self.decls[id].file != self.language
            {
                self.error_in(
                    self.decls[id].file,
                    "E012",
                    it.generics[0].name.span,
                    "An `enum` can't be for any type",
                    "name the type of its values",
                );
            }
            let generics = tree
                .iter()
                .map(|generic| Generic {
                    name: generic.name.text.clone(),
                    ability: generic
                        .ability
                        .as_ref()
                        .and_then(|ability| self.ability(id, ability)),
                })
                .collect();
            self.generics.insert(id, generics);
        }
        for id in 0..self.nodes.len() {
            if let Node::New(it) = self.nodes[id]
                && let tree::TypeKind::New(of) = &it.kind
            {
                let of = self.within(id, |c| c.ty(of));
                self.inside.insert(id, of);
            }
        }
        self.made_from_itself();
        self.made_from_private();
        // Scopes first, because what is `in` one asks which others are around it.
        for id in 0..self.nodes.len() {
            if let Node::Scope(it) = self.nodes[id] {
                let kind = self.within(id, |c| {
                    c.ctx.scope = None;
                    let within = it.within.as_ref().and_then(|path| c.scope_path(path));
                    if let [first, second, ..] = it
                        .inputs
                        .iter()
                        .filter(|input| input.key)
                        .collect::<Vec<_>>()
                        .as_slice()
                    {
                        c.two_keys(&it.name.text, first, second);
                    }
                    DeclKind::Scope {
                        inputs: c.inputs(&it.inputs),
                        within,
                    }
                });
                self.decls[id].kind = kind;
            }
        }
        for id in 0..self.nodes.len() {
            if let Some(kind) = self.within(id, |c| c.signature(id)) {
                self.decls[id].kind = kind;
            }
        }
        for id in 0..self.nodes.len() {
            if let Node::Built(it, theme) = self.nodes[id] {
                self.built_view(id, it, theme);
            }
        }
    }

    fn ability(&mut self, id: Id, name: &'a tree::Name) -> Option<Ability> {
        let file = self.decls[id].file;
        self.mark_in(file, name.span, || Means::Word(about_ability(&name.text)));
        Some(match &*name.text {
            "Equal" => Ability::Equal,
            "Order" => Ability::Order,
            "Key" => Ability::Key,
            "Save" => Ability::Save,
            "Number" if file == self.language => Ability::Number,
            _ => {
                self.error_in(
                    file,
                    "E012",
                    name.span,
                    format!("There is no ability called `{}`", name.text),
                    "use `Equal`, `Order`, `Key` or `Save`, or take a function that does the work",
                );
                return None;
            }
        })
    }

    fn scope_path(&mut self, path: &'a tree::Path) -> Option<Id> {
        let id = self.path(path, "scope")?;
        if matches!(self.nodes[id], Node::Scope(_)) {
            return Some(id);
        }
        let (shown, what) = (self.source(path.span), self.what(id));
        self.error(
            "E060",
            path.span,
            format!("`{shown}` is {what}, not a scope"),
            "",
        );
        None
    }

    pub(super) fn over_path(&mut self, path: &'a tree::Path) -> Option<(Id, Span)> {
        self.probe_name(path.span, "a panel view", |c| c.panels_here());
        if path
            .names
            .last()
            .is_some_and(|name| crate::at::is_hole(&name.text))
        {
            return None;
        }
        let id = self.path(path, "view")?;
        let DeclKind::View(view) = &self.decls[id].kind else {
            let (shown, what) = (self.source(path.span), self.what(id));
            self.error(
                "E071",
                path.span,
                format!("`{shown}` is {what}, not a view"),
                "write `dialog`, `sheet`, `menu`, or a view with `(open: bool, close: () -> nil, body: view)`",
            );
            return None;
        };
        if !view.generics.is_empty() {
            let shown = self.source(path.span);
            self.error(
                "E071",
                path.span,
                format!("`{shown}` takes a type, so it can't stand after `over`"),
                "write a view without `<T>`",
            );
            return None;
        }
        let close = Type::Fn([].into(), Type::Nil.into());
        let any_wrong = view.inputs.iter().any(|it| it.ty == Type::Wrong);
        let fits = view.inputs.len() == 3
            && view.inputs[0].ty == Type::Bool
            && view.inputs[1].ty == close
            && view.inputs[2].ty == Type::View;
        if !any_wrong && !fits {
            let shown = self.source(path.span);
            self.error(
                "E071",
                path.span,
                format!("`{shown}` doesn't have the inputs of a panel"),
                "a view after `over` has to take `(open: bool, close: () -> nil, body: view)`",
            );
            return None;
        }
        Some((id, path.span))
    }

    fn two_keys(&mut self, name: &str, first: &tree::Field, second: &tree::Field) {
        let file = self.ctx.file;
        let before = first.name.span;
        self.error(
            "E035",
            second.name.span,
            format!("`{name}` has two keys"),
            "leave out one `key`. To tell them apart by both, make one field from the two",
        )
        .note(file, before, "the first one is here");
    }

    /// The names outside, for each with its own name. No two are the same.
    fn outside(
        &mut self,
        all: &mut dyn Iterator<Item = (&'a tree::Name, Option<&'a tree::Expr>)>,
    ) -> Vec<Option<String>> {
        let mut seen: HashMap<String, (Span, bool)> = HashMap::new();
        let mut names = vec![];
        for (own, given) in all {
            let text = given.and_then(|it| match &it.kind {
                tree::ExprKind::Text(pieces) => match pieces.as_slice() {
                    [tree::Piece::Text(text)] => Some(text.clone()),
                    _ => None,
                },
                _ => None,
            });
            let span = given.map_or(own.span, |it| it.span);
            let name = text.clone().unwrap_or_else(|| own.text.clone());
            let before = seen.insert(name.clone(), (span, given.is_some()));
            // Two that have the same name also here are a mistake already.
            if let Some((first, other)) = before
                && (other || given.is_some())
            {
                let file = self.ctx.file;
                let message = format!("There are two things called `{name}` outside");
                self.error("E005", span, message, "give one of them another name")
                    .note(file, first, "the first one is here");
            }
            names.push(text);
        }
        names
    }

    pub fn inputs(&mut self, fields: &'a [tree::Field]) -> Rc<[Input]> {
        let mut outside = fields.iter().map(|it| (&it.name, it.outside.as_ref()));
        let mut outside = self.outside(&mut outside).into_iter();
        let mut seen: HashMap<&str, Span> = HashMap::new();
        let mut inputs = vec![];
        for field in fields {
            let name = &field.name;
            if let Some(&first) = seen.get(&*name.text) {
                let file = self.ctx.file;
                self.error(
                    "E005",
                    name.span,
                    format!("There are two things called `{}`", name.text),
                    "give one of them another name",
                )
                .note(file, first, "the first one is here");
            }
            seen.insert(&name.text, name.span);
            inputs.push(Input {
                name: name.text.clone(),
                span: name.span,
                ty: self.ty(&field.ty),
                key: field.key,
                outside: outside.next().flatten(),
                has_default: field.default.is_some(),
                default: std::cell::OnceCell::new(),
            });
        }
        inputs.into()
    }

    fn signature(&mut self, id: Id) -> Option<DeclKind> {
        Some(match self.nodes[id] {
            Node::Fn(it) => {
                let result = it.result.as_ref();
                let result = result.map_or(Type::Nil, |ty| self.ty_at(ty, true));
                let scope = it.within.as_ref().and_then(|path| self.scope_path(path));
                self.decls[id].scope = scope;
                let function = self.function(id, it.kind, &it.inputs, result);
                let ends =
                    [function.inputs.first(), function.inputs.last()].map(|it| it.map(|it| &it.ty));
                let fits = matches!(
                    ends,
                    [
                        Some(Type::Text | Type::Wrong),
                        Some(Type::Fn(..) | Type::Wrong)
                    ]
                );
                if it.kind == tree::FnKind::Word && !fits {
                    self.error(
                        "E054",
                        it.name.span,
                        "A `word fn` takes a `text` first, and a function last",
                        "begin its inputs with `name: text`, and end them with one such as `run: () -> nil`",
                    );
                }
                if it.kind == tree::FnKind::Worker {
                    if self.decls[id].scope.is_some() {
                        let span = it.within.as_ref().map_or(it.name.span, |w| w.span);
                        self.decls[id].scope = None;
                        self.error(
                            "E060",
                            span,
                            "A `worker fn` runs on its own thread and can't belong to a scope",
                            "move it outside the scope and pass the values it needs as inputs",
                        );
                    }
                    let uncopyable = |c: &Self, ty: &Type| match ty {
                        Type::OrError(ok, err) => c
                            .unsaved_part(ok)
                            .or_else(|| c.unsaved_part(&Type::Named(*err, [].into()))),
                        other => c.unsaved_part(other),
                    };
                    for (tree_input, input) in it.inputs.iter().zip(function.inputs.iter()) {
                        if let Some(part) = uncopyable(self, &input.ty) {
                            self.error(
                                "E074",
                                tree_input.ty.span,
                                format!("A `worker fn` gets copies, so `{}` can't hold {part}", input.name),
                                "pass only numbers, text, records, enums, lists and maps (with `T: Save` for a generic type)",
                            );
                        }
                    }
                    if let Some(part) = uncopyable(self, &function.result) {
                        let span = it.result.as_ref().map_or(it.name.span, |ty| ty.span);
                        self.error(
                            "E074",
                            span,
                            format!("A `worker fn` gives copies back, so its result can't hold {part}"),
                            "return only numbers, text, records, enums, lists and maps (with `T: Save` for a generic type)",
                        );
                    }
                }
                DeclKind::Fn(function)
            }
            // What it gives is the type of the `saved`, which `body` finds out.
            Node::Turn(it, _) => {
                DeclKind::Fn(self.function(id, tree::FnKind::Plain, &it.inputs, Type::Wrong))
            }
            Node::Screen(it) => {
                let result = it.result.as_ref().map_or(Type::Nil, |ty| self.ty(ty));
                let scope = it.within.as_ref().and_then(|path| self.scope_path(path));
                self.decls[id].scope = scope;
                DeclKind::Screen(self.function(id, tree::FnKind::Plain, &it.inputs, result))
            }
            Node::View(it) => {
                let scope = it.within.as_ref().and_then(|path| self.scope_path(path));
                self.decls[id].scope = scope;
                DeclKind::View(self.function(id, tree::FnKind::Plain, &it.inputs, Type::View))
            }
            Node::Behavior(it) => {
                DeclKind::Behavior(self.function(id, tree::FnKind::Plain, &it.inputs, Type::View))
            }
            Node::Record(it) => {
                let tree::TypeKind::Record(fields) = &it.kind else {
                    return None;
                };
                if fields.is_empty() {
                    return Some(DeclKind::Handle(self.generics(id)));
                }
                let keys: Vec<_> = fields.iter().filter(|field| field.key).collect();
                if let [first, second, ..] = keys.as_slice() {
                    self.two_keys(&it.name.text, first, second);
                }
                let inputs = self.inputs(fields);
                let key = fields.iter().position(|field| field.key);
                if let Some(key) = key
                    && !self.has_ability(&inputs[key].ty, Ability::Key)
                {
                    let shown = self.show(&inputs[key].ty);
                    self.error(
                        "E019",
                        fields[key].ty.span,
                        format!("A `{shown}` can't be a key"),
                        "a key is an `int`, a `text`, an `enum` without values, or a `new` type of these",
                    );
                }
                DeclKind::Record {
                    generics: self.generics(id),
                    fields: inputs,
                    key,
                    is_value: it.is_value,
                    rules: self.rules.get(&id).cloned(),
                    defaults: self.given.get(&id).cloned().unwrap_or_default(),
                }
            }
            Node::New(_) => DeclKind::New(self.inside.get(&id).cloned().unwrap_or(Type::Wrong)),
            Node::Enum(it) => self.enum_signature(id, it),
            Node::Effect(it) => {
                let mut names: Vec<&str> = vec![];
                for part in &it.parts {
                    if names.contains(&&*part.name.text) {
                        self.error(
                            "E005",
                            part.name.span,
                            format!("There are two things called `{}`", part.name.text),
                            "give one of them another name",
                        );
                    }
                    names.push(&part.name.text);
                }
                DeclKind::Effect {
                    inputs: self.inputs(&it.inputs),
                    calls: it
                        .parts
                        .iter()
                        .map(|part| EffectCall {
                            name: part.name.text.clone(),
                            span: part.name.span,
                            doc: part.doc.clone(),
                            kind: match &part.kind {
                                tree::EffectKind::Call { inputs, result } => EffectKind::Call {
                                    inputs: self.inputs(inputs),
                                    result: result
                                        .as_ref()
                                        .map_or(Type::Nil, |ty| self.ty_at(ty, true)),
                                    told: result.is_none(),
                                },
                                tree::EffectKind::Event(ty) => EffectKind::Event(self.ty(ty)),
                            },
                        })
                        .collect(),
                }
            }
            Node::Source(it) => DeclKind::Source {
                saved: it.saved.then(|| self.source_place_of(id, it.place)),
                inputs: self.inputs(&it.inputs),
                ty: Type::Wrong,
                fetch: Body::default(),
                fresh_for: None,
                keep_for: None,
            },
            _ => return None,
        })
    }

    /// Resolves where a `saved source` keeps its answers: explicit place on the source, then
    /// innermost enclosing scope, then `app.drip` (for app files only), then `.cache`.
    pub(super) fn source_place_of(
        &self,
        id: Id,
        explicit: Option<drip_code::Place>,
    ) -> drip_code::Place {
        if let Some(place) = explicit {
            return place;
        }
        let mut scope = self.decls[id].scope;
        let mut steps = 0;
        while let Some(s) = scope {
            if steps >= self.decls.len() {
                break;
            }
            steps += 1;
            if let Some(&(place, _)) = self.scope_source_places.get(&s) {
                return place;
            }
            scope = match &self.decls[s].kind {
                DeclKind::Scope { within, .. } => *within,
                _ => None,
            };
        }
        if matches!(self.files[self.decls[id].file].from, From::App)
            && let Some((place, ..)) = self.source_place
        {
            return place;
        }
        drip_code::Place::Cache
    }

    fn function(
        &mut self,
        id: Id,
        kind: tree::FnKind,
        inputs: &'a [tree::Field],
        result: Type,
    ) -> Function {
        Function {
            kind,
            generics: self.generics(id),
            maker: None,
            inputs: self.inputs(inputs),
            result,
            body: None,
            over: None,
            needs: None,
            does: Does::default(),
        }
    }

    fn enum_signature(&mut self, id: Id, it: &'a tree::Enum) -> DeclKind {
        if let Some(case) = it.cases.get(256) {
            self.error(
                "E026",
                case.name.span,
                format!(
                    "An `enum` has at most 256 cases, and `{}` has {}",
                    it.name.text,
                    it.cases.len()
                ),
                "put some of them in an `enum` of their own, or use a `text`",
            );
        }
        let mut outside = it.cases.iter().map(|it| (&it.name, it.outside.as_ref()));
        let mut outside = self.outside(&mut outside).into_iter();
        let mut seen: HashMap<&str, Span> = HashMap::new();
        let mut cases = vec![];
        for case in &it.cases {
            if let Some(&first) = seen.get(&*case.name.text) {
                let file = self.ctx.file;
                self.error(
                    "E005",
                    case.name.span,
                    format!("There are two things called `{}`", case.name.text),
                    "give one of them another name",
                )
                .note(file, first, "the first one is here");
            }
            seen.insert(&case.name.text, case.name.span);
            let message = case.message.as_ref().and_then(|text| match &text.kind {
                tree::ExprKind::Text(pieces) => match pieces.as_slice() {
                    [] => Some(String::new()),
                    [tree::Piece::Text(text)] => Some(text.clone()),
                    _ => {
                        self.error(
                            "E042",
                            text.span,
                            "The text of an error has no values in it",
                            "write `\\{` for a brace",
                        );
                        None
                    }
                },
                _ => None,
            });
            cases.push(Case {
                name: case.name.text.clone(),
                values: case
                    .values
                    .iter()
                    .map(|value| {
                        let name = value.name.as_ref().map(|name| name.text.clone());
                        (name.unwrap_or_default(), self.ty(&value.ty))
                    })
                    .collect(),
                message,
                outside: outside.next().flatten(),
            });
        }
        DeclKind::Enum {
            generics: self.generics(id),
            cases: cases.into(),
        }
    }

    // What a declaration has.

    pub fn cases(&self, id: Id) -> Rc<[Case]> {
        match &self.decls[id].kind {
            DeclKind::Enum { cases, .. } => cases.clone(),
            _ => Rc::new([]),
        }
    }

    pub fn fields(&self, id: Id) -> Rc<[Input]> {
        match &self.decls[id].kind {
            DeclKind::Record { fields, .. } => fields.clone(),
            _ => Rc::new([]),
        }
    }

    /// Fields of a record and values of cases, with their names.
    pub fn parts_of(&self, id: Id) -> Vec<(String, Type)> {
        let fields = self.fields(id);
        let fields = fields.iter().map(|f| (f.name.clone(), f.ty.clone()));
        let cases = self.cases(id);
        let values = cases.iter().flat_map(|case| {
            case.values
                .iter()
                .map(|(_, ty)| (case.name.clone(), ty.clone()))
        });
        fields.chain(values).collect()
    }

    /// The key of a record, as its place and its type.
    pub fn key_of(&self, ty: &Type) -> Option<(usize, Type)> {
        let Type::Named(id, of) = ty.open().0 else {
            return None;
        };
        let DeclKind::Record { fields, key, .. } = &self.decls[*id].kind else {
            return None;
        };
        let key = (*key)?;
        Some((key, fields[key].ty.fill(*id, of)))
    }

    /// The case that holds an `Error`, when an `enum` has one.
    pub fn case_with_error(&self, id: Id) -> Option<usize> {
        self.cases(id).iter().position(|case| {
            matches!(case.values.as_slice(), [(_, Type::Named(of, _))] if *of == self.known.error)
        })
    }

    /// The first case that doesn't say what went wrong.
    pub fn case_without_message(&self, id: Id) -> Option<String> {
        let error = self.known.error;
        let has = |(name, ty): &(String, Type)| {
            matches!(ty, Type::Named(of, _) if *of == error)
                || name == "message" && *ty == Type::Text
        };
        self.cases(id)
            .iter()
            .find(|case| case.message.is_none() && !case.values.iter().any(has))
            .map(|case| case.name.clone())
    }

    /// Every case of a kind of error needs a text. The cases are read from the source, because they may not have types yet.
    fn check_error_kind(&mut self, id: Id, span: Span) {
        let Node::Enum(it) = self.nodes[id] else {
            return;
        };
        let without = it.cases.iter().find(|case| {
            case.message.is_none()
                && !case.values.iter().any(|value| {
                    let named = |ty: &tree::Ty, wanted: &str| {
                        matches!(&ty.kind, TyKind::Named { path, .. } if path.names.len() == 1 && path.names[0].text == wanted)
                    };
                    named(&value.ty, "Error")
                        || value.name.as_ref().is_some_and(|name| name.text == "message")
                            && named(&value.ty, "text")
                })
        });
        let Some(case) = without else { return };
        // Once for each `enum`, however many functions give it.
        if !self
            .missing
            .insert((self.decls[id].file, format!("{id} message")))
        {
            return;
        }
        let (file, kind) = (self.ctx.file, self.path_of(id));
        let name = &case.name.text;
        self.error_in(
            self.decls[id].file,
            "E042",
            case.name.span,
            format!("`{kind}` is a kind of error, but `{name}` doesn't say what went wrong"),
            format!("write a text after it, such as `{name} \"Couldn't do it\"`"),
        )
        .note(file, span, "it's used as a kind of error here");
    }
}
