//! Looks and themes: every name in them has to exist.

use super::marks::Means;
use super::values::{Role, expr, wrong};
use super::{Checker, Node, all_of, closest};
use crate::at::Fit;
use crate::error::Span;
use crate::tree::{self, EntryValue, ThemePart};
use crate::typed::*;
use std::collections::HashMap;

/// The name of a look, such as `button.main`, found before the bodies are checked.
pub(crate) struct NamedLook {
    pub file: usize,
    public: bool,
    pub part: Id,
    pub name: String,
    span: Span,
    /// Only the name.
    pub own: Span,
}

/// The groups of a theme and the type of what they hold.
const GROUPS: [&str; 5] = ["colors", "dark", "space", "corners", "fonts"];

/// What a `look` targets.
enum LookTarget {
    View(Id, Option<String>),
    AllScreens,
    Screen(Id),
}

const SCREEN_FIELDS: [&str; 2] = ["enter", "transition"];
const SCREEN_WHENS: [&str; 3] = ["dark", "wide", "less_motion"];

impl<'a> Checker<'a> {
    pub(super) fn find_looks(&mut self) {
        for id in 0..self.nodes.len() {
            let looks: Vec<&'a tree::Look> = match self.nodes[id] {
                Node::Look(it) => vec![it],
                Node::Theme(it) => it
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        ThemePart::Look(look) => Some(look),
                        _ => None,
                    })
                    .collect(),
                _ => continue,
            };
            let (file, public) = (self.decls[id].file, self.decls[id].public);
            for look in looks {
                let Some(path) = &look.of else { continue };
                if let Some(LookTarget::View(part, Some(name))) =
                    self.within(id, |c| c.look_part(path, false))
                {
                    self.looks.push(NamedLook {
                        file,
                        public,
                        part,
                        name,
                        span: path.span,
                        own: path.names[path.names.len() - 1].span,
                    });
                }
            }
        }
    }

    /// The view or screen a look is for, and any name after a view.
    fn look_part(&mut self, path: &'a tree::Path, report: bool) -> Option<LookTarget> {
        use super::names::Found;
        let mut names = path.names.iter();
        let first = names.next()?;
        if first.text == "screen" && path.names.len() == 1 {
            return Some(LookTarget::AllScreens);
        }
        let mut span = first.span;
        let mut found = self.find(&first.text, first.span);
        if let Some(Found::File(file)) = found {
            let name = names.next()?;
            span = name.span;
            found = Some(Found::Decl(self.find_in(file, &name.text, name.span)?));
        } else if first.text == "screen" {
            if let Some(extra) = names.next()
                && report
            {
                self.error(
                    "E070",
                    extra.span,
                    "A screen has no named looks",
                    "write `look screen { .. }` for all screens, or `look Name { .. }` for one",
                );
            }
            return None;
        }
        let Some(Found::Decl(id)) = found else {
            if report {
                self.unknown(&first.text, first.span, "view");
            }
            return None;
        };
        if let Node::Screen(screen) = self.nodes[id] {
            if let Some(over) = &screen.over {
                if report {
                    let shown = self.path_of(id);
                    let panel = self.source(over.span);
                    let fix = if matches!(panel, "dialog" | "sheet" | "menu") {
                        format!("change `look {panel}.panel {{ .. }}` instead")
                    } else {
                        format!("change `look {panel} {{ .. }}` instead")
                    };
                    self.error(
                        "E070",
                        span,
                        format!(
                            "`{shown}` opens over `{panel}`, so it has no page look of its own"
                        ),
                        fix,
                    );
                }
                return None;
            }
            if let Some(extra) = names.next() {
                if report {
                    let shown = self.path_of(id);
                    self.error(
                        "E070",
                        extra.span,
                        format!("The screen `{shown}` has no named looks"),
                        format!("write `look {shown} {{ .. }}`"),
                    );
                }
                return None;
            }
            return Some(LookTarget::Screen(id));
        }
        if !matches!(self.nodes[id], Node::View(_)) {
            if report {
                let (shown, what) = (self.path_of(id), self.what(id));
                self.error(
                    "E070",
                    span,
                    format!("`{shown}` is {what}, and only a view or screen has a look"),
                    "",
                );
            }
            return None;
        }
        let name = names.next();
        if let Some(name) = name {
            self.mark(name.span, || Means::Look(id, name.text.clone()));
        }
        Some(LookTarget::View(id, name.map(|name| name.text.clone())))
    }

    /// The names of the looks of a part that this file sees.
    pub fn looks_of(&self, part: Id) -> Vec<String> {
        let here = self.home();
        let sees = |look: &&NamedLook| {
            look.file == here
                || look.file == self.language
                || look.public && self.uses[here].contains(&look.file)
        };
        let looks = self.looks.iter().filter(|look| look.part == part);
        let mut names: Vec<String> = looks.filter(sees).map(|look| look.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// The view around, when it has a look of this name for one of its smaller parts, such as `toggle.knob`.
    fn part_of(&self, name: &str) -> Option<Id> {
        let own = self.ctx.owner?;
        // One that a theme builds has the parts of the usual one.
        let built = self.built.iter().find(|it| it.2 == own);
        let own = built.map_or(own, |it| it.1);
        let file = self.decls[own].file;
        let mut looks = self.looks.iter();
        let has = looks.any(|look| look.file == file && look.part == own && look.name == name);
        has.then_some(own)
    }

    /// `.title` after the inputs of a `text`.
    pub fn look_name(&mut self, part: Id, name: &str, span: Span, own: Span) -> Expr {
        let wanted = part;
        let part = self.part_of(name).unwrap_or(part);
        let of_part = |look: &&NamedLook| look.part == part;
        if self.looks_of(part).iter().any(|look| look == name) {
            if wanted != part && self.looks_of(wanted).iter().any(|look| look == name) {
                self.shadowed_looks
                    .entry((wanted, name.to_string()))
                    .or_insert(part);
            }
            self.used_looks.insert((part, name.to_string()));
            self.mark(own, || Means::Look(part, name.to_string()));
            let kind = ExprKind::Look(part, name.to_string());
            return expr(kind, Type::Look(wanted), span);
        }
        let shown = self.path_of(part);
        let hidden = self
            .looks
            .iter()
            .filter(of_part)
            .find(|look| look.name == name);
        if let Some(look) = hidden {
            let (file, place, public) = (look.file, look.span, look.public);
            let from = self.files[file].name.clone();
            // It isn't a look that nothing uses.
            self.used_looks.insert((part, name.to_string()));
            if public {
                self.error(
                    "E070",
                    span,
                    format!(
                        "The look `{shown}.{name}` comes from `{from}`, which this file doesn't use"
                    ),
                    format!("add `use {from}` at the top of the file"),
                )
                .edit(Span::default(), format!("use {from}\n"));
            } else {
                self.error(
                    "E004",
                    span,
                    format!("The look `{shown}.{name}` is private to its file"),
                    format!("write `pub` before it in `{from}.drip`"),
                )
                .note(file, place, "it's declared here");
            }
            return wrong(span);
        }
        let names = self.looks_of(part);
        let close = closest(name, names.iter().map(String::as_str)).map(str::to_string);
        if let Some(close) = &close {
            // It's meant, so it isn't also reported as a look that nothing uses.
            self.used_looks.insert((part, close.clone()));
        }
        let fix = match &close {
            Some(close) => format!("write `.{close}`"),
            None if names.is_empty() => {
                format!("write `look {shown}.{name} {{ }}` and what it changes")
            }
            None => format!(
                "it has {}. A new one starts with `look {shown}.{name} {{ }}`",
                all_of(&names)
            ),
        };
        let error = self.error(
            "E070",
            span,
            format!("`{shown}` has no look called `{name}`"),
            fix,
        );
        if let Some(close) = close {
            error.edit(span, format!(".{close}"));
        }
        wrong(span)
    }

    // Values of a theme.

    /// Where the names for this type come from, when they come from a theme.
    pub fn theme_group(&self, ty: &Type) -> Option<&'static str> {
        let Type::Named(id, _) = ty.open().0 else {
            return None;
        };
        let known = &self.known;
        [
            (known.color, "colors"),
            (known.space, "space"),
            (known.corner, "corners"),
            (known.font, "fonts"),
        ]
        .into_iter()
        .find(|(known, _)| known == id)
        .map(|(_, group)| group)
    }

    fn group_type(&self, group: &str) -> Type {
        let id = match group {
            "colors" | "dark" => self.known.rgb,
            "space" => self.known.space,
            "corners" => self.known.corner,
            _ => self.known.font,
        };
        Type::named(id, &[])
    }

    /// The names in a group of the themes that start from nothing. The language's own theme is one of them.
    pub fn theme_names(&self, group: &str) -> Vec<&'a str> {
        let mut names: Vec<&str> = vec![];
        for node in &self.nodes {
            let Node::Theme(theme) = node else { continue };
            if theme.from.is_none() {
                names.extend(entries_of(theme, group).map(|entry| &*entry.name.text));
            }
        }
        names.sort_unstable();
        names.dedup();
        names
    }

    /// `.accent` where a colour goes.
    pub fn theme_value(
        &mut self,
        group: &'static str,
        name: &tree::Name,
        ty: &Type,
        span: Span,
    ) -> Expr {
        let names = self.theme_names(group);
        if names.contains(&&*name.text) {
            self.mark(name.span, || Means::Theme(group, name.text.clone()));
            return expr(
                ExprKind::ThemeValue(group, name.text.clone()),
                ty.clone(),
                span,
            );
        }
        self.no_theme_value(group, &name.text, &names, name.span);
        wrong(span)
    }

    fn no_theme_value(&mut self, group: &str, name: &str, names: &[&str], span: Span) {
        let close = closest(name, names.iter().copied());
        let fix = match close {
            Some(close) => format!("write `{close}`"),
            None => {
                let names: Vec<String> =
                    names.iter().take(12).map(|name| name.to_string()).collect();
                format!(
                    "there is {}. A new name goes in the theme without `from`",
                    all_of(&names)
                )
            }
        };
        let error = self.error(
            "E070",
            span,
            format!("No theme has `{name}` in its `{group}`"),
            fix,
        );
        if let Some(close) = close {
            error.edit(span, close);
        }
    }

    /// The names in `Base.with(colors: ["accent": mine])` that are written there. Those that come from outside and don't fit do nothing.
    pub(super) fn known_colors(&mut self, id: Id, inputs: &[Option<Expr>]) {
        if self.decls[id].file != self.language || self.decls[id].name != "with" {
            return;
        }
        for colors in inputs.iter().flatten() {
            let ExprKind::Map(all) = &colors.kind else {
                continue;
            };
            let names = self.theme_names("colors");
            for (name, _) in all {
                let Some(text) = written(name) else { continue };
                // Without the quotes, so that the right name can stand there instead.
                let (start, end) = (name.span.start + 1, name.span.end - 1);
                if names.contains(&text) {
                    self.mark(Span { start, end }, || Means::Theme("colors", text.into()));
                } else {
                    self.no_theme_value("colors", text, &names, Span { start, end });
                }
            }
        }
    }

    pub(super) fn theme(&mut self, id: Id, it: &'a tree::Theme) {
        let from = it.from.as_ref().and_then(|path| {
            self.within(id, |c| {
                let from = c.path(path, "theme")?;
                if matches!(c.nodes[from], Node::Theme(_)) && from != id {
                    return Some(from);
                }
                let what = c.what(from);
                let shown = c.source(path.span);
                let message = if from == id {
                    "A theme can't start from itself".to_string()
                } else {
                    format!("`{shown}` is {what}, not a theme")
                };
                c.error("E070", path.span, message, "");
                None
            })
        });
        let (mut values, mut looks) = (vec![], vec![]);
        for part in &it.parts {
            match part {
                ThemePart::Values(entry) => self.theme_part(id, it, entry, &mut values),
                ThemePart::Look(look) => looks.push(self.within(id, |c| c.look(look))),
                ThemePart::View(_) => {}
            }
        }
        let built = self.built.iter().filter(|it| it.0 == id);
        let views = built.map(|it| (it.1, it.2)).collect();
        self.decls[id].kind = DeclKind::Theme {
            from,
            values,
            looks,
            views,
        };
    }

    fn theme_part(
        &mut self,
        id: Id,
        theme: &'a tree::Theme,
        entry: &'a tree::Entry,
        values: &mut Vec<ThemeValue>,
    ) {
        let group = &entry.name.text;
        let file = self.decls[id].file;
        self.within(id, |c| {
            c.probe_name(entry.name.span, "a group of a theme", |c| {
                let fit = |group| Fit {
                    name: String::from(group),
                    ty: format!("{{ name: {} }}", c.show(&c.group_type(group))),
                    kind: "group",
                };
                GROUPS.map(fit).into()
            });
        });
        let EntryValue::Group(entries) = &entry.value else {
            self.error_in(
                file,
                "E070",
                entry.span,
                format!("A theme holds groups of values, but `{group}` is one value"),
                format!("write `{group} {{ name: .. }}`"),
            );
            return;
        };
        if !GROUPS.contains(&&**group) {
            let close = closest(group, GROUPS);
            let fix = match close {
                Some(close) => format!("write `{close}`"),
                None => format!(
                    "it can hold {}, looks and views",
                    all_of(&GROUPS.map(String::from))
                ),
            };
            let error = self.error_in(
                file,
                "E070",
                entry.name.span,
                format!("A theme has no group `{group}`"),
                fix,
            );
            if let Some(close) = close {
                error.edit(entry.name.span, close);
            }
            return;
        }
        let ty = self.group_type(group);
        let names = self.theme_names(if group == "dark" { "colors" } else { group });
        let mut seen: HashMap<&str, Span> = HashMap::new();
        for value in entries {
            let name = &value.name;
            self.within(id, |c| {
                let wants = format!("a name in `{group}`");
                c.probe_name(name.span, &wants, |c| {
                    let fit = |name: &&str| Fit {
                        name: name.to_string(),
                        ty: c.show(&ty),
                        kind: "theme",
                    };
                    names.iter().map(fit).collect()
                });
            });
            if let Some(&first) = seen.get(&*name.text) {
                self.error_in(
                    file,
                    "E005",
                    name.span,
                    format!("There are two things called `{}`", name.text),
                    "leave out one of them",
                )
                .note(file, first, "the first one is here");
            }
            seen.insert(&name.text, name.span);
            // Only a theme without `from` can add names, and `dark` only replaces colours.
            let adds = theme.from.is_none() && group != "dark";
            if !adds && !names.contains(&&*name.text) {
                let group = if group == "dark" { "colors" } else { group };
                self.within(id, |c| {
                    c.no_theme_value(group, &name.text, &names, name.span)
                });
                continue;
            }
            let of = GROUPS.into_iter().find(|it| it == group);
            let of = of.map(|it| if it == "dark" { "colors" } else { it });
            if let Some(of) = of {
                self.mark_in(file, name.span, || Means::Theme(of, name.text.clone()));
            }
            let EntryValue::Value(tree) = &value.value else {
                self.error_in(
                    file,
                    "E070",
                    value.span,
                    format!("`{}` is one value, not a group", name.text),
                    format!("write `{}: ..`", name.text),
                );
                continue;
            };
            let body = self.within(id, |c| {
                let value = c.look_value(tree, &ty, &name.text);
                let block = Block {
                    statements: vec![],
                    span: tree.span,
                    value: Some(Box::new(value)),
                };
                Body::new(std::mem::take(&mut c.ctx.locals), block)
            });
            values.push(ThemeValue {
                group: group.clone(),
                name: name.text.clone(),
                value: body,
            });
        }
    }

    /// The signature of a view that a theme builds in another way. Its inputs are the same.
    pub(super) fn built_view(&mut self, id: Id, it: &'a tree::View, theme: Id) {
        let view = self.within(id, |c| {
            let name = &it.name;
            let view = if let Some(path) = &it.of {
                c.path(path, "view")?
            } else {
                let Some(super::names::Found::Decl(view)) = c.find(&name.text, name.span) else {
                    c.unknown(&name.text, name.span, "view");
                    return None;
                };
                view
            };
            let Node::View(tree) = c.nodes[view] else {
                let (shown, what) = (c.path_of(view), c.what(view));
                c.error(
                    "E070",
                    name.span,
                    format!("`{shown}` is {what}, so a theme can't build it"),
                    "",
                );
                return None;
            };
            if c.decls[view].file == c.language && tree.body.statements.is_empty() {
                c.error(
                    "E070",
                    name.span,
                    format!(
                        "The engine draws `{}`, so a theme can't build it",
                        name.text
                    ),
                    format!("change how it looks: `look {} {{ .. }}`", name.text),
                );
                return None;
            }
            Some(view)
        });
        let Some(view) = view else { return };
        let file = self.decls[id].file;
        if let Some(first) = self.built.iter().find(|it| it.0 == theme && it.1 == view) {
            let first = self.decls[first.2].span;
            self.error_in(
                file,
                "E005",
                it.name.span,
                format!("This theme builds `{}` twice", it.name.text),
                "leave out one of them",
            )
            .note(file, first, "the first one is here");
            return;
        }
        // Its `T` is that of the view, and so is the scope around it.
        let generics = self.generics(view);
        if !generics.is_empty() {
            self.generics.insert(id, generics.clone());
        }
        self.decls[id].scope = self.decls[view].scope;
        let DeclKind::View(function) = &self.decls[view].kind else {
            return;
        };
        let wanted = function.inputs.clone();
        let own: Vec<Type> = (0..generics.len())
            .map(|at| Type::Generic(id, at))
            .collect();
        self.within(id, |c| {
            let inputs = c.inputs(&it.inputs);
            let same = inputs.len() == wanted.len()
                && inputs
                    .iter()
                    .zip(wanted.iter())
                    .all(|(a, b)| a.name == b.name && a.ty == b.ty.fill(view, &own));
            if !same {
                let called = it.of.as_ref().map_or(it.name.span, |it| it.span);
                let called = c.source(called);
                let shown: Vec<String> = wanted
                    .iter()
                    .map(|input| format!("{}: {}", input.name, c.show(&input.ty)))
                    .collect();
                let (file, place) = (c.decls[view].file, c.decls[view].span);
                let error = c.error(
                    "E076",
                    it.name.span,
                    format!("`{called}` in a theme needs the same inputs as the view"),
                    format!("write `view {called}({}) {{ }}`", shown.join(", ")),
                );
                error.note(file, place, "the view is here");
                return;
            }
            c.decls[id].kind = DeclKind::View(Function {
                maker: None,
                kind: tree::FnKind::Plain,
                generics,
                inputs,
                result: Type::View,
                body: None,
                over: None,
                needs: None,
                does: Does::default(),
            });
            c.built.push((theme, view, id));
        });
    }

    // Looks.

    /// The place of a value in `Look`.
    pub fn look_field(&self, name: &str) -> Option<usize> {
        self.fields(self.known.look)
            .iter()
            .position(|field| field.name == name)
    }

    /// `pad: 12`, written in a view.
    pub fn look_input(
        &mut self,
        name: &tree::Name,
        value: &'a tree::Expr,
    ) -> Option<(usize, Expr)> {
        let at = self.look_field(&name.text)?;
        let look = self.known.look;
        self.mark(name.span, || Means::Field(look, at));
        let ty = self.fields(self.known.look)[at].ty.clone();
        Some((at, self.look_value(value, &ty, &name.text)))
    }

    /// A value of a look or a theme. A number stands for the type or the case that is made from one.
    pub(super) fn look_value(&mut self, tree: &'a tree::Expr, ty: &Type, name: &str) -> Expr {
        let value = self.infer_in(tree, super::signs::Choice::Look(ty, name));
        let value = self.handled(value);
        let value = self.look_number(value, ty);
        let role = format!("`{name}` takes");
        self.fit(value, ty, Role::Other(&role))
    }

    /// A number where a look takes a type or enum case made from one (such as `Space`, `Size` or `Moving`).
    pub(super) fn look_number(&self, value: Expr, ty: &Type) -> Expr {
        let ty_here = self.known(&value.ty);
        if let (Type::Int | Type::Num, Type::Named(id, _)) = (&ty_here, ty) {
            let span = value.span;
            let number =
                |c: &Self, value| c.convert(value, &Type::Num).unwrap_or_else(|value| value);
            if self.inside.get(id) == Some(&Type::Num) {
                let value = number(self, value);
                return expr(ExprKind::New(Box::new(value)), ty.clone(), span);
            }
            let case = self
                .cases(*id)
                .iter()
                .position(|case| matches!(case.values.as_slice(), [(_, Type::Num)]));
            if let Some(case) = case {
                let values = vec![number(self, value)];
                return expr(ExprKind::Case { case, values }, ty.clone(), span);
            }
        }
        value
    }

    /// Rejects canvas gradients on `Look.fill`, and `fill: shader(...)` on text-only built-in views.
    pub fn check_shader_fill(&mut self, part: Option<Id>, name: &tree::Name, value: &Expr) {
        if name.text != "fill" {
            return;
        }
        if self.has_canvas_gradient(value) {
            self.error(
                "E070",
                value.span,
                "`fill` in a look takes a colour or a shader, not a canvas gradient",
                "set `fill` and `gradient` (with `gradient_angle`) for a box gradient",
            );
            return;
        }
        if !self.has_shader(value) {
            return;
        }
        let Some(part) = part else { return };
        if self.decls[part].file == self.language
            && matches!(
                self.decls[part].name.as_str(),
                "text" | "link" | "paragraph" | "counting"
            )
        {
            self.error(
                "E070",
                value.span,
                format!("`{}` can't use a shader as `fill`", self.decls[part].name),
                "put the shader on a `box` behind the text, or use a colour",
            );
        }
    }

    /// Rejects `.Content` and `.Least` on `sized`, whose size must be known before its body runs.
    pub fn check_sized_size(&mut self, part: Option<Id>, name: &tree::Name, value: &Expr) {
        if !matches!(name.text.as_str(), "width" | "height") {
            return;
        }
        let Some(part) = part else { return };
        if self.decls[part].file != self.language || self.decls[part].name != "sized" {
            return;
        }
        if let Some(case) = self.content_size_case(value) {
            self.error(
                "E070",
                value.span,
                format!(
                    "`sized` can't use `{case}` for `{}` — its size has to be known before what is inside is built",
                    name.text
                ),
                "give it `.Fill`, `.Part` or a number, or leave it out to fill",
            );
        }
    }

    fn content_size_case(&self, expr: &Expr) -> Option<&'static str> {
        let is_size = |ty: &Type| {
            matches!(
                self.known(ty),
                Type::Named(id, _)
                    if self.decls[id].file == self.language && self.decls[id].name == "Size"
            )
        };
        match &expr.kind {
            ExprKind::Case { case: 2, .. } if is_size(&expr.ty) => Some(".Content"),
            ExprKind::Case { case: 4, .. } if is_size(&expr.ty) => Some(".Least"),
            ExprKind::If {
                branches,
                otherwise,
            } => branches
                .iter()
                .find_map(|branch| {
                    branch
                        .body
                        .value
                        .as_ref()
                        .and_then(|it| self.content_size_case(it))
                })
                .or_else(|| {
                    otherwise
                        .as_ref()
                        .and_then(|block| block.value.as_ref())
                        .and_then(|it| self.content_size_case(it))
                }),
            ExprKind::Match { arms, .. } => arms.iter().find_map(|arm| {
                arm.body
                    .value
                    .as_ref()
                    .and_then(|it| self.content_size_case(it))
            }),
            _ => None,
        }
    }

    fn has_shader(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Shader(_) => true,
            ExprKind::Case { case: 4, .. } if matches!(self.known(&expr.ty), Type::Named(id, _) if id == self.known.brush) => {
                true
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                branches
                    .iter()
                    .any(|b| b.body.value.as_ref().is_some_and(|e| self.has_shader(e)))
                    || otherwise
                        .as_ref()
                        .and_then(|b| b.value.as_ref())
                        .is_some_and(|e| self.has_shader(e))
            }
            ExprKind::Match { arms, .. } => arms
                .iter()
                .any(|a| a.body.value.as_ref().is_some_and(|e| self.has_shader(e))),
            _ => false,
        }
    }

    fn has_canvas_gradient(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Case { case: 1..=3, .. } if matches!(self.known(&expr.ty), Type::Named(id, _) if id == self.known.brush) => {
                true
            }
            ExprKind::Call(call) => {
                if let Target::Decl(id) = call.to {
                    self.decls[id].file == self.language
                        && matches!(
                            self.decls[id].name.as_str(),
                            "gradient" | "gradient_around" | "gradient_arc"
                        )
                } else {
                    false
                }
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|b| {
                    b.body
                        .value
                        .as_ref()
                        .is_some_and(|e| self.has_canvas_gradient(e))
                }) || otherwise
                    .as_ref()
                    .and_then(|b| b.value.as_ref())
                    .is_some_and(|e| self.has_canvas_gradient(e))
            }
            ExprKind::Match { arms, .. } => arms.iter().any(|a| {
                a.body
                    .value
                    .as_ref()
                    .is_some_and(|e| self.has_canvas_gradient(e))
            }),
            _ => false,
        }
    }

    pub(super) fn look(&mut self, it: &'a tree::Look) -> Look {
        let found = it.of.as_ref().and_then(|path| self.look_part(path, true));
        let (part, name, screen, is_screen) = match found {
            Some(LookTarget::View(part, name)) => (Some(part), name, false, false),
            Some(LookTarget::AllScreens) => (None, None, true, true),
            Some(LookTarget::Screen(part)) => (Some(part), None, false, true),
            None => (None, None, false, false),
        };
        let entries = self.look_entries(&it.entries, is_screen, part);
        Look {
            part,
            name,
            screen,
            entries,
            core: Default::default(),
        }
    }

    fn look_entries(
        &mut self,
        trees: &'a [tree::Entry],
        screen: bool,
        part: Option<Id>,
    ) -> Vec<Entry> {
        let mut entries = vec![];
        let mut seen: HashMap<&str, Span> = HashMap::new();
        for tree in trees {
            let name = &tree.name;
            self.probe_name(name.span, "something that a look sets", |c| {
                let fit = |field: &Input, ty, kind| Fit {
                    name: field.name.clone(),
                    ty,
                    kind,
                };
                let (fields, whens) = (c.fields(c.known.look), c.fields(c.known.whens));
                let fields = fields
                    .iter()
                    .filter(|it| !screen || SCREEN_FIELDS.contains(&&*it.name))
                    .map(|it| fit(it, c.show(&it.ty), "value"));
                let whens = whens
                    .iter()
                    .filter(|it| !screen || SCREEN_WHENS.contains(&&*it.name))
                    .map(|it| fit(it, "{ .. }".into(), "when"));
                fields.chain(whens).collect()
            });
            if let Some(&first) = seen.get(&*name.text) {
                let file = self.ctx.file;
                self.error(
                    "E005",
                    name.span,
                    format!("`{}` is set twice", name.text),
                    "leave out one of them",
                )
                .note(file, first, "the first one is here");
            }
            seen.insert(&name.text, name.span);
            match &tree.value {
                EntryValue::Value(value) if self.look_field(&name.text).is_some() => {
                    if screen && !SCREEN_FIELDS.contains(&&*name.text) {
                        let fix = if name.text == "exit" {
                            "`back` plays `enter` in reverse; set `enter` instead"
                        } else {
                            "a screen look only sets `enter` and `transition`"
                        };
                        self.error(
                            "E070",
                            name.span,
                            format!("A screen look can't set `{}`", name.text),
                            fix,
                        );
                        continue;
                    }
                    if let Some((at, value)) = self.look_input(name, value) {
                        self.check_shader_fill(part, name, &value);
                        self.check_sized_size(part, name, &value);
                        entries.push(Entry::Value(at, value));
                    }
                }
                EntryValue::Group(inner)
                    if self
                        .fields(self.known.whens)
                        .iter()
                        .any(|when| when.name == name.text) =>
                {
                    if screen && !SCREEN_WHENS.contains(&&*name.text) {
                        self.error(
                            "E070",
                            name.span,
                            format!("A screen has no `{}` state", name.text),
                            "use `dark`, `wide` or `less_motion`",
                        );
                        continue;
                    }
                    let whens = self.known.whens;
                    let fields = self.fields(whens);
                    if let Some(at) = fields.iter().position(|it| it.name == name.text) {
                        self.mark(name.span, || Means::Field(whens, at));
                    }
                    let inner = self.look_entries(inner, screen, part);
                    entries.push(Entry::When(name.text.clone(), inner));
                }
                value => {
                    let group = matches!(value, EntryValue::Group(_));
                    if !group
                        && !screen
                        && let Some(new) = super::renamed::look_field(&name.text)
                    {
                        self.error(
                            "E070",
                            name.span,
                            format!(
                                "A look has nothing to set called `{}` (it is now `{new}`)",
                                name.text
                            ),
                            format!("write `{new}`"),
                        )
                        .edit(name.span, new);
                        continue;
                    }
                    let names: Vec<String> = if screen {
                        if group {
                            SCREEN_WHENS.iter().map(|it| (*it).to_string()).collect()
                        } else {
                            SCREEN_FIELDS.iter().map(|it| (*it).to_string()).collect()
                        }
                    } else {
                        let from = if group {
                            self.known.whens
                        } else {
                            self.known.look
                        };
                        self.fields(from)
                            .iter()
                            .map(|field| field.name.clone())
                            .collect()
                    };
                    let close =
                        closest(&name.text, names.iter().map(String::as_str)).map(str::to_string);
                    let fix = match &close {
                        Some(close) => format!("write `{close}`"),
                        None => format!("it can have {}", all_of(&names)),
                    };
                    let what = if group {
                        "no state or condition"
                    } else {
                        "nothing to set"
                    };
                    let error = self.error(
                        "E070",
                        name.span,
                        format!("A look has {what} called `{}`", name.text),
                        fix,
                    );
                    if let Some(close) = close {
                        error.edit(name.span, close);
                    }
                }
            }
        }
        entries
    }

    /// Warns about the names of looks that no view asks for.
    pub(super) fn unused_looks(&mut self) {
        let looks = std::mem::take(&mut self.looks);
        for look in &looks {
            let key = (look.part, look.name.clone());
            let used = self.used_looks.contains(&key);
            if used || self.files[look.file].from != From::App {
                continue;
            }
            let shown = format!("{}.{}", self.decls[look.part].name, look.name);
            let fix = if let Some(&outer) = self.shadowed_looks.get(&key) {
                let view = &self.decls[outer].name;
                let name = &look.name;
                format!(
                    "in `{view}`, `.{name}` picks `{view}.{name}`. To use the inner look, rename `{shown}` and use the new name there"
                )
            } else {
                format!("ask for it with `.{}`, or leave it out", look.name)
            };
            self.error_in(
                look.file,
                "W03",
                look.span,
                format!("Nothing uses the look `{shown}`"),
                fix,
            );
        }
        self.looks = looks;
    }

    /// Warns about text that is hard to read on the fill of its own look, in every theme, by day and by night.
    pub(super) fn hard_to_read(&mut self) {
        let mut looks: Vec<(String, String, String)> = vec![];
        for decl in &self.decls {
            let DeclKind::Look(look) = &decl.kind else {
                continue;
            };
            let Some(part) = look.part else { continue };
            let name = |wanted: &str| {
                look.entries.iter().find_map(|entry| match entry {
                    Entry::Value(at, value) if self.look_field(wanted) == Some(*at) => {
                        let inner = match &value.kind {
                            ExprKind::Case { case: 0, values } if values.len() == 1 => &values[0],
                            ExprKind::Shader(s) => &s.fallback,
                            _ => value,
                        };
                        match &inner.kind {
                            ExprKind::ThemeValue(_, name) => Some(name.clone()),
                            _ => None,
                        }
                    }
                    _ => None,
                })
            };
            for field in ["fill", "gradient"] {
                let (Some(fill), Some(ink)) = (name(field), name("ink")) else {
                    continue;
                };
                let shown = match &look.name {
                    Some(name) => format!("{}.{name}", self.decls[part].name),
                    None => self.decls[part].name.clone(),
                };
                looks.push((shown, fill, ink));
            }
        }
        for id in 0..self.nodes.len() {
            let file = self.decls[id].file;
            if self.files[file].from != From::App || !matches!(self.nodes[id], Node::Theme(_)) {
                continue;
            }
            for dark in [false, true] {
                for (shown, fill, ink) in &looks {
                    let (Some(fill_at), Some(ink_at)) =
                        (self.color_in(id, fill, dark), self.color_in(id, ink, dark))
                    else {
                        continue;
                    };
                    // Only where this theme chose one of the two, and by night only what differs.
                    let own = |at: &(u32, Id, bool, Span)| at.1 == id && at.2 == dark;
                    let Some(place) = [ink_at, fill_at].into_iter().find(own) else {
                        continue;
                    };
                    if contrast(fill_at.0, ink_at.0) < 3.0 {
                        let when = if dark { " in the dark" } else { "" };
                        self.error_in(
                            file,
                            "W04",
                            place.3,
                            format!("The text of `{shown}` is hard to read{when}: `{ink}` is too close to `{fill}`"),
                            "make one of them darker or lighter",
                        );
                    }
                }
            }
        }
    }

    /// A colour of a theme: its value, the theme that says it, whether that was in `dark`, and where.
    fn color_in(&self, id: Id, name: &str, dark: bool) -> Option<(u32, Id, bool, Span)> {
        let mut next = Some(id);
        let mut steps = 0;
        while let Some(id) = next {
            let DeclKind::Theme { from, values, .. } = &self.decls[id].kind else {
                return None;
            };
            for group in if dark {
                &["dark", "colors"][..]
            } else {
                &["colors"]
            } {
                let found = values
                    .iter()
                    .find(|value| value.group == *group && value.name == name);
                if let Some(value) = found {
                    let value = value.value.block.value.as_ref()?;
                    let ExprKind::Color(color) = value.kind else {
                        return None;
                    };
                    return Some((color, id, *group == "dark", value.span));
                }
            }
            steps += 1;
            let plain = self.own[self.language]
                .get("Plain")
                .copied()
                .filter(|&plain| plain != id);
            next = from.or(plain).filter(|_| steps < 100);
        }
        None
    }
}

pub(super) fn entries_of<'a>(
    theme: &'a tree::Theme,
    group: &str,
) -> impl Iterator<Item = &'a tree::Entry> {
    let group = group.to_string();
    theme
        .parts
        .iter()
        .filter_map(move |part| match part {
            ThemePart::Values(entry) if entry.name.text == group => match &entry.value {
                EntryValue::Group(entries) => Some(entries),
                EntryValue::Value(_) => None,
            },
            _ => None,
        })
        .flatten()
}

/// How far apart two colours are, from 1 to 21, as WCAG counts it.
fn contrast(a: u32, b: u32) -> f64 {
    let light = |color: u32| {
        let part = |shift: u32| {
            let part = f64::from(color >> shift & 0xFF) / 255.0;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
