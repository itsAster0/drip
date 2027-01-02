//! Bodies: statements, what they may change, and what leaves a block.

use super::marks::{Means, ON_BACK, ON_OPEN};
use super::values::{Role, a, expr, wrong};
use super::walk::{Part, each_expr};
use super::{Checker, Node, kept};
use crate::at::Fit;
use crate::error::Span;
use crate::tree::{self, ExprKind as Tree};
use crate::typed::*;
use std::rc::Rc;

/// Whether nothing after this block is reached.
pub(crate) fn leaves(block: &Block) -> bool {
    if let Some(value) = &block.value {
        return value.ty == Type::Never;
    }
    block
        .statements
        .iter()
        .any(|statement| match &statement.kind {
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
            StmtKind::Expr { value, .. } => value.ty == Type::Never,
            _ => false,
        })
}

/// `weekly` or `settings.weekly`.
fn is_saved_name(name: &str) -> bool {
    let word = |it: &str| {
        it.starts_with(|c: char| c.is_ascii_lowercase())
            && it.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    name.split('.').count() <= 2 && name.split('.').all(word)
}

/// Whether the phone may have kept `got` where the source says `want`. A type of the app may have had other fields before.
fn may_be_old(want: &Type, got: &Type) -> bool {
    match (want, got) {
        (Type::Private(want), got) => may_be_old(want, got),
        (want, Type::Private(got)) => may_be_old(want, got),
        (Type::List(want), Type::List(got)) | (Type::Maybe(want), Type::Maybe(got)) => {
            may_be_old(want, got)
        }
        (Type::Map(key, want), Type::Map(old, got)) => {
            may_be_old(key, old) && may_be_old(want, got)
        }
        (Type::Maybe(_), Type::Nil) | (Type::Named(..), Type::Named(..)) => true,
        _ => want == got || got.is_wrong(),
    }
}

/// So many values can be inside each other when the type of one more is needed. A long chain would use up the stack.
const DEEPEST: usize = 64;

/// What an effect that uses Android by names calls its input.
pub(crate) const PART: &str = "part";

/// `android.webkit`, or `android.webkit.WebView` with what is inside of it.
fn is_part(text: &str) -> bool {
    let word = |it: &str| {
        !it.is_empty()
            && !it.starts_with(|c: char| c.is_ascii_digit())
            && it
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
    };
    text.contains('.') && text.split('.').all(word)
}

impl<'a> Checker<'a> {
    // Bodies of declarations.

    /// The type of a `let`, a `state` or a source, which is worked out from its value when it isn't written down.
    pub fn value_type(&mut self, id: Id) -> Type {
        if let Some(ty) = self.value_types.get(&id) {
            return ty.clone();
        }
        let written = match self.nodes[id] {
            Node::Let(it) => it.ty.as_ref(),
            Node::State(it) => it.ty.as_ref(),
            Node::Source(it) => it.ty.as_ref(),
            _ => None,
        };
        if let Some(written) = written {
            let ty = self.within(id, |c| c.ty(written));
            self.value_types.insert(id, ty.clone());
            return ty;
        }
        if !self.busy.insert(id) {
            let (file, span) = (self.decls[id].file, self.decls[id].span);
            let name = self.decls[id].name.clone();
            self.value_types.insert(id, Type::Wrong);
            self.error_in(
                file,
                "E011",
                span,
                format!("The value of `{name}` needs `{name}` itself"),
                "start it with something else",
            );
            return Type::Wrong;
        }
        if self.deep > DEEPEST {
            let (file, span) = (self.decls[id].file, self.decls[id].span);
            self.value_types.insert(id, Type::Wrong);
            self.error_in(
                file,
                "E011",
                span,
                "Too many values in a row need the type of the next one",
                "write the type of this one, or put them in the order in which they need each other",
            );
        } else {
            self.body(id);
        }
        self.busy.remove(&id);
        self.value_types.get(&id).cloned().unwrap_or(Type::Wrong)
    }

    /// Checks a body in a place of its own and takes it out with its locals.
    fn alone(&mut self, id: Id, work: impl FnOnce(&mut Self) -> Block) -> Body {
        self.within(id, |c| {
            let block = work(c);
            let mut body = Body::new(std::mem::take(&mut c.ctx.locals), block);
            c.settle(&mut body);
            body
        })
    }

    /// `earlier { }` comes first in a test, because there the app wasn't open yet, and `older` is only in one.
    fn earlier(&mut self, body: &Body) {
        let (earlier, older) = (self.known.earlier, self.known.older);
        let first: Vec<Span> = body.earlier(earlier).map(|(call, _)| call).collect();
        each_expr(Part::Block(&body.block), &mut |value| {
            let ExprKind::Call(call) = &value.kind else {
                return;
            };
            let Target::Decl(id) = call.to else {
                return;
            };
            let within = |it: &Span| it.start <= value.span.start && value.span.end <= it.end;
            if id == earlier && !first.contains(&value.span) {
                self.error(
                    "E081",
                    value.span,
                    "`earlier { }` comes first in a `test`",
                    "write it on a line of its own at the start of the test, because the app closes after it",
                );
            } else if id == older && !first.iter().any(within) {
                self.error(
                    "E081",
                    value.span,
                    "`older` works only in `earlier { }`",
                    "write `earlier { older(\"weekly\", true) }` at the start of the test",
                );
            } else if id == older
                && let Some(Some(name)) = call.inputs.first()
                && !written(name).is_some_and(is_saved_name)
            {
                self.error(
                    "E081",
                    name.span,
                    "This isn't the name of a `saved`",
                    "write it as in the older release: `\"weekly\"`, or `\"settings.weekly\"` when it was in another file",
                );
            } else if id == older
                && let [Some(name), Some(saved)] = &*call.inputs
                && let Some(name) = written(name)
            {
                self.older_type(name, saved);
            }
        });
    }

    /// The source may say which type an older value had, and a test that gives it another one would find nothing of it.
    fn older_type(&mut self, name: &str, saved: &Expr) {
        let file = &self.files[self.ctx.file].name;
        let whole = if name.contains('.') {
            name.to_string()
        } else {
            format!("{file}.{name}")
        };
        let mut olds = self.decls.iter().flat_map(|decl| &decl.was);
        let turn = olds.find(|old| old.name == whole).and_then(|old| old.turn);
        let Some(DeclKind::Fn(function)) = turn.map(|turn| &self.decls[turn].kind) else {
            return;
        };
        let want = function.inputs[0].ty.clone();
        if may_be_old(&want, &saved.ty) {
            return;
        }
        let (want, got) = (self.show(&want), self.show(&saved.ty));
        self.error(
            "E081",
            saved.span,
            format!(
                "`{name}` was {}, as its `was` says, but this is {}",
                a(&want),
                a(&got)
            ),
            "give it a value of the old type",
        );
    }

    /// Writes down the types that were still open when a value was checked.
    pub fn settle(&mut self, body: &mut Body) {
        for local in &mut body.locals {
            local.ty = self.known(&local.ty);
        }
        super::walk::each_expr_mut(super::walk::PartMut::Block(&mut body.block), &mut |value| {
            if value.ty.has_open() {
                value.ty = self.known(&value.ty);
            }
            if let ExprKind::Call(call) = &mut value.kind {
                for ty in &mut call.of {
                    *ty = self.known(ty);
                }
            }
        });
    }

    /// One value outside of a function.
    fn value_alone(
        &mut self,
        id: Id,
        tree: &'a tree::Expr,
        want: Option<Type>,
        role: Role,
    ) -> Body {
        self.alone(id, |c| {
            let value = match &want {
                Some(Type::View) => c.view_given(tree, role),
                Some(want) => c.value(tree, want, role),
                None => c.plain(tree, None),
            };
            Block {
                statements: vec![],
                value: Some(Box::new(value)),
                span: tree.span,
            }
        })
    }

    /// Locals for inputs, before a body is checked.
    pub fn input_locals(&mut self, trees: &'a [tree::Field], inputs: &Rc<[Input]>) {
        for (tree, input) in trees.iter().zip(inputs.iter()) {
            self.place(&tree.name, input.ty.clone(), LocalKind::Input);
        }
    }

    fn defaults(&mut self, id: Id, trees: &'a [tree::Field], inputs: &Rc<[Input]>, of: &str) {
        for (tree, input) in trees.iter().zip(inputs.iter()) {
            if let Some(value) = &tree.default {
                let role = Role::Field(&input.name, of);
                let body = self.value_alone(id, value, Some(input.ty.clone()), role);
                let _ = input.default.set(body);
            }
        }
    }

    /// Only the first values of what a screen takes, without the screen.
    pub(super) fn screen_defaults(&mut self, id: Id, it: &'a tree::Screen) {
        if let DeclKind::Screen(screen) = &self.decls[id].kind {
            let (inputs, name) = (screen.inputs.clone(), self.decls[id].name.clone());
            self.defaults(id, &it.inputs, &inputs, &name);
        }
    }

    pub(super) fn body(&mut self, id: Id) {
        if !self.done.insert(id) {
            return;
        }
        let name = self.decls[id].name.clone();
        match self.nodes[id] {
            Node::Let(it) => {
                let written = it.ty.as_ref().map(|_| self.value_type(id));
                let body = self.value_alone(id, &it.value, written.clone(), Role::Name(&name));
                self.finish_value(id, written, body, it.value.span, |value| {
                    DeclKind::Let(value)
                });
            }
            Node::State(it) => {
                let written = it.ty.as_ref().map(|_| self.value_type(id));
                let body = self.value_alone(id, &it.value, written.clone(), Role::Name(&name));
                let restart = it
                    .restart
                    .as_ref()
                    .map(|tree| self.value_alone(id, tree, None, Role::Result));
                let saved = it.saved;
                self.finish_value(id, written, body, it.value.span, |value| DeclKind::State {
                    saved,
                    value,
                    restart,
                });
                if saved.is_some()
                    && let Some(ty) = self.value_types.get(&id).cloned()
                {
                    let span = it.ty.as_ref().map_or(it.name.span, |ty| ty.span);
                    self.within(id, |c| c.can_be_saved_there(id, &name, &ty, span));
                }
                if saved.is_some()
                    && let Some(tree) = &it.restart
                    && let DeclKind::State {
                        restart: Some(body),
                        ..
                    } = &self.decls[id].kind
                    && let Some(value) = &body.block.value
                {
                    let r_ty = value.ty.clone();
                    let span = tree.span;
                    self.within(id, |c| {
                        c.can_be_saved_for(&name, &r_ty, span);
                    });
                }
            }
            Node::Source(it) => self.source_body(id, it, &name),
            Node::Scope(it) => {
                if let DeclKind::Scope { inputs, .. } = &self.decls[id].kind {
                    let inputs = inputs.clone();
                    self.defaults(id, &it.inputs, &inputs, &name);
                }
            }
            // The field has said what is wrong with its default, and has the texts for the translators.
            Node::Fn(it) if name.starts_with("default ") => {
                let (errors, words) = (self.errors.len(), self.words.len());
                self.function_decl(id, &it.inputs, &it.body, &name);
                self.errors.truncate(errors);
                self.words.truncate(words);
            }
            Node::Fn(it) => self.function_decl(id, &it.inputs, &it.body, &name),
            Node::Turn(it, saved) => self.turn(id, it, saved, &name),
            Node::Screen(it) => {
                let over = it
                    .over
                    .as_ref()
                    .and_then(|path| self.within(id, |c| c.over_path(path)));
                let needs = it.needs.as_ref().and_then(|path| {
                    let (effect, part) = self.within(id, |c| c.effect_path(path, false))?;
                    Some((effect, part, path.span))
                });
                if let DeclKind::Screen(screen) = &mut self.decls[id].kind {
                    screen.over = over;
                    screen.needs = needs;
                }
                self.function_decl(id, &it.inputs, &it.body, &name);
            }
            Node::View(it) | Node::Built(it, _) => {
                self.function_decl(id, &it.inputs, &it.body, &name)
            }
            Node::Behavior(it) => self.function_decl(id, &it.inputs, &it.body, &name),
            Node::Record(it) => {
                if let tree::TypeKind::Record(trees) = &it.kind {
                    let fields = self.fields(id);
                    self.defaults(id, trees, &fields, &name);
                    for (tree, field) in trees.iter().zip(fields.iter().filter(|_| it.is_value)) {
                        if let Some(part) = self.changing_part(&field.ty) {
                            self.error(
                                "E038",
                                tree.ty.span,
                                format!("{part} isn't a value, so `{name}` can't hold it"),
                                "a value type holds numbers, texts, an `enum`, lists, maps and other value types. Leave `value` out, or write \
                                 `value` before that type too",
                            );
                        }
                    }
                }
            }
            Node::Effect(it) => {
                if let DeclKind::Effect { inputs, calls } = &self.decls[id].kind {
                    let mut all = vec![(&it.inputs, inputs.clone())];
                    for (tree, call) in it.parts.iter().zip(calls) {
                        if let (
                            tree::EffectKind::Call { inputs: trees, .. },
                            EffectKind::Call { inputs, .. },
                        ) = (&tree.kind, &call.kind)
                        {
                            all.push((trees, inputs.clone()));
                        }
                    }
                    for (trees, inputs) in all {
                        self.defaults(id, trees, &inputs, &name);
                    }
                    self.effect_of_the_web(id);
                }
            }
            Node::Theme(it) => self.theme(id, it),
            Node::Look(it) => {
                let kind = self.within(id, |c| c.look(it));
                self.decls[id].kind = DeclKind::Look(kind);
            }
            Node::On(it) => {
                let on = self.within(id, |c| {
                    let (event, _, block) = c.on(it);
                    if matches!(event, Event::Back) {
                        c.error(
                            "E075",
                            it.event.span,
                            "`on back` counts while something is shown, and nothing is drawn here",
                            "write it in the screen or the view that it's for, such as in an `if` there",
                        );
                    }
                    let mut body = Body::new(std::mem::take(&mut c.ctx.locals), block);
                    c.settle(&mut body);
                    On {
                        event,
                        body,
                        core: Default::default(),
                    }
                });
                self.decls[id].kind = DeclKind::On(on);
            }
            Node::Test(it) => {
                let result = Type::OrError(Rc::new(Type::Nil), self.known.error);
                let body = self.alone(id, |c| {
                    c.ctx.test = true;
                    c.ctx.result = Some(result);
                    c.block(&it.body)
                });
                self.earlier(&body);
                self.decls[id].name.clone_from(&it.name);
                self.decls[id].kind = DeclKind::Test(body);
            }
            Node::Always(it) => {
                let body = self.alone(id, |c| {
                    c.ctx.always = true;
                    c.block(&it.body)
                });
                self.decls[id].name.clone_from(&it.name);
                self.decls[id].kind = DeclKind::Always(body);
            }
            Node::Word(it) => self.word(id, it),
            Node::Needs(it) => self.needs(id, it),
            Node::Answer(effect, with, parts) => self.answer_with(id, effect, with, parts),
            Node::StandIn(effect, parts) => self.stand_in(id, effect, parts),
            Node::New(_) | Node::Enum(_) => {}
        }
    }

    /// What makes the value of a `saved` from one that had another type.
    fn turn(&mut self, id: Id, it: &'a tree::Turn, saved: Id, name: &str) {
        let result = self.value_type(saved);
        let DeclKind::Fn(function) = &mut self.decls[id].kind else {
            return;
        };
        function.result = result;
        let (old, ty) = (&it.inputs[0], function.inputs[0].ty.clone());
        self.within(id, |c| c.can_be_saved(&old.name.text, &ty, old.ty.span));
        self.function_decl(id, &it.inputs, &it.body, name);
    }

    fn finish_value(
        &mut self,
        id: Id,
        written: Option<Type>,
        body: Body,
        span: Span,
        kind: impl FnOnce(Value) -> DeclKind,
    ) {
        let got = body
            .block
            .value
            .as_ref()
            .map_or(Type::Wrong, |value| value.ty.clone());
        let ty = written.unwrap_or(got);
        let ty = self.within(id, |c| c.can_be_kept(ty, span));
        self.value_types.insert(id, ty.clone());
        self.decls[id].kind = kind(Value { ty, body });
    }

    /// `let x = nil` says nothing about `x`.
    fn can_be_kept(&mut self, ty: Type, span: Span) -> Type {
        match ty {
            Type::Nil => {
                let source = self.source(span);
                let message = if source == "nil" {
                    "Nothing here says what this will hold when it isn't `nil`".to_string()
                } else {
                    format!(
                        "`{}` gives nothing to keep",
                        source.lines().next().unwrap_or("")
                    )
                };
                let fix = if source == "nil" {
                    "write its type, as in `state note: text? = nil`"
                } else {
                    "call it on a line of its own"
                };
                self.error("E011", span, message, fix);
                Type::Wrong
            }
            Type::View => {
                self.error(
                    "E071",
                    span,
                    "A part of a screen can't be kept in a name",
                    "write it where it should be drawn",
                );
                Type::Wrong
            }
            Type::Never => Type::Wrong,
            ty => ty,
        }
    }

    /// A `saved` is in a file with the keys of the scopes around it.
    fn can_be_saved_there(&mut self, id: Id, name: &str, ty: &Type, span: Span) {
        self.can_be_saved(name, ty, span);
        let mut around = self.decls[id].scope;
        while let Some(scope) = around {
            let DeclKind::Scope { inputs, within } = &self.decls[scope].kind else {
                return;
            };
            around = *within;
            let keys: Vec<Type> = inputs.iter().map(|input| input.ty.clone()).collect();
            if keys.iter().any(|ty| self.private_part(ty).is_some()) {
                let shown = self.path_of(scope);
                self.error(
                    "E077",
                    span,
                    format!("`{name}` can't be saved, because the key of `{shown}` is private"),
                    "the key says in the file which value it is, so it can't be sealed. Use `state`, or a key that isn't private",
                );
                return;
            }
        }
    }

    /// The same for one in a screen or a view.
    fn can_be_saved_here(&mut self, name: &str, ty: &Type, span: Span) {
        match self.ctx.owner {
            Some(owner) => self.can_be_saved_there(owner, name, ty, span),
            None => self.can_be_saved(name, ty, span),
        }
    }

    pub(super) fn can_be_saved(&mut self, name: &str, ty: &Type, span: Span) {
        if let Some(part) = self.unsaved_part(ty) {
            self.error(
                "E074",
                span,
                format!("`{name}` can't be saved, because it holds {part}"),
                "functions and what the engine owns can't be saved. Use `state`, or leave that part out",
            );
        }
    }

    /// What follows `for` on a `saved` has to be saved and compared by value across restarts. A record with a `key` counts by its `key`.
    pub(super) fn can_be_saved_for(
        &mut self,
        name: &str,
        ty: &Type,
        span: Span,
    ) -> (Type, Option<usize>) {
        let (inner, is_private) = match ty {
            Type::Private(of) => (&**of, true),
            _ => (ty, false),
        };
        if let Some((field, key_ty)) = self.key_of(inner) {
            let key_ty = if is_private {
                Type::Private(key_ty.into())
            } else {
                key_ty
            };
            return (key_ty, Some(field));
        }
        self.can_be_saved(name, ty, span);
        if !self.has_ability(ty, Ability::Equal) {
            let shown = self.show(ty);
            self.error(
                "E019",
                span,
                format!("`{name}` can't use `{shown}` after `for`, because it can't be compared with `==`"),
                "use a value that can be compared, or leave out the `for`",
            );
        }
        let record = self.part_where(ty, &|part| match part {
            Type::Named(id, _)
                if matches!(self.nodes[*id], Node::Record(_))
                    && !self.is_handle(*id)
                    && !self.is_value(*id) =>
            {
                Some((self.show(part), ""))
            }
            _ => None,
        });
        if let Some(part) = record {
            self.error(
                "E073",
                span,
                format!("`{name}` can't use {part} after `for`, because records are compared by identity, which changes after a restart"),
                "write `key` before a field of its type, or use one of its fields after `for`",
            );
        }
        (ty.clone(), None)
    }

    fn function_decl(
        &mut self,
        id: Id,
        trees: &'a [tree::Field],
        block: &'a tree::Block,
        name: &str,
    ) {
        let (DeclKind::Fn(function)
        | DeclKind::Screen(function)
        | DeclKind::View(function)
        | DeclKind::Behavior(function)) = &self.decls[id].kind
        else {
            return;
        };
        let (inputs, result) = (function.inputs.clone(), function.result.clone());
        self.defaults(id, trees, &inputs, name);
        let maker = self.maker_of(id).and_then(|it| self.maker(id, it));
        // An empty body in the language's file is work for the engine.
        let engine = self.decls[id].file == self.language && block.statements.is_empty()
            || self.maker_of(id).is_some();
        let draws = !matches!(self.nodes[id], Node::Fn(_) | Node::Turn(..));
        let body = (!engine).then(|| {
            self.alone(id, |c| {
                c.input_locals(trees, &inputs);
                if draws {
                    c.ctx.drawing = true;
                    c.ctx.result = Some(Type::View);
                    c.block(block)
                } else {
                    c.ctx.result = Some(result.clone());
                    c.function_body(block, &result)
                }
            })
        });
        if let DeclKind::Fn(function)
        | DeclKind::Screen(function)
        | DeclKind::View(function)
        | DeclKind::Behavior(function) = &mut self.decls[id].kind
        {
            function.does.fails = matches!(function.result, Type::OrError(..));
            function.body = body;
            function.maker = maker;
        }
    }

    /// The function after `made by`, which gets a `Shape` for each `T` and gives a text.
    fn maker(&mut self, id: Id, name: &'a tree::Name) -> Option<Id> {
        const FIX: &str = "write one such as `fn decoder(shape: Shape) -> text { }`";
        let file = self.decls[id].file;
        let count = self.generics(id).len();
        if count == 0 || !matches!(self.nodes[id], Node::Fn(it) if it.kind == tree::FnKind::Plain) {
            let of = &self.decls[id].name;
            let message = if count == 0 {
                format!("`{of}` is for one type, so there is nothing to make it from")
            } else {
                "Only a plain `fn` can be made by another one".to_string()
            };
            let fix = "write its body, or a `<T>` after its name";
            self.error_in(file, "E057", name.span, message, fix);
            return None;
        }
        let Some(maker) = self.own[file].get(&*name.text).copied() else {
            let message = format!("There is no function called `{}` in this file", name.text);
            self.error_in(file, "E057", name.span, message, FIX);
            return None;
        };
        self.mark_in(file, name.span, || Means::Decl(maker));
        if !self.writes(maker, count) {
            let shapes = super::count(count, "`Shape`").replace("`Shape`s", "`Shape`");
            let (name, place) = (&name.text, self.decls[maker].span);
            let message =
                format!("`{name}` can't make a function. It takes {shapes} and gives a `text`");
            self.error_in(file, "E057", self.maker_of(id)?.span, message, FIX)
                .note(file, place, "it's declared here");
            return None;
        }
        Some(maker)
    }

    fn source_body(&mut self, id: Id, it: &'a tree::Source, name: &str) {
        let DeclKind::Source { inputs, .. } = &self.decls[id].kind else {
            return;
        };
        let inputs = inputs.clone();
        self.defaults(id, &it.inputs, &inputs, name);
        let written = it.ty.as_ref().map(|_| self.value_type(id));
        let fetch = self.alone(id, |c| {
            c.input_locals(&it.inputs, &inputs);
            let value = c.fetch(&it.value, written.as_ref(), name);
            Block {
                statements: vec![],
                span: value.span,
                value: Some(Box::new(value)),
            }
        });
        let ty = match (&written, fetch.block.value.as_ref().map(|value| &value.ty)) {
            (Some(ty), _) => ty.clone(),
            (None, Some(Type::OrError(of, _))) => (**of).clone(),
            _ => Type::Wrong,
        };
        self.value_types.insert(id, ty.clone());
        let mut age = |tree: &'a Option<tree::Expr>| {
            tree.as_ref().map(|tree| {
                self.alone(id, |c| {
                    c.input_locals(&it.inputs, &inputs);
                    let role = Role::Other("the age of a source is");
                    let value = c.value(tree, &Type::Duration, role);
                    Block {
                        statements: vec![],
                        value: Some(Box::new(value)),
                        span: tree.span,
                    }
                })
            })
        };
        let (fresh_for, keep_for) = (age(&it.fresh_for), age(&it.keep_for));
        if let Some(age) = &it.fresh_for
            && self.stays_connected(id)
        {
            self.within(id, |c| {
                c.error(
                    "E089",
                    age.span,
                    format!("`{name}` stays connected, and it's old exactly when that connection is gone"),
                    "leave out `fresh for`. `keep for` says when an old answer isn't shown any more",
                );
            });
        }
        if it.saved {
            let span = it.ty.as_ref().map_or(it.name.span, |ty| ty.span);
            self.within(id, |c| c.can_be_saved_there(id, name, &ty, span));
        }
        self.decls[id].kind = DeclKind::Source {
            saved: it.saved.then(|| self.source_place_of(id, it.place)),
            inputs,
            ty,
            fetch,
            fresh_for,
            keep_for,
        };
    }

    /// Whether this is a source whose answer comes more than once.
    pub(super) fn stays_connected(&self, source: Id) -> bool {
        let Node::Source(it) = self.nodes[source] else {
            return false;
        };
        let tree::ExprKind::Call { of, .. } = &it.value.kind else {
            return false;
        };
        let own = &self.own[self.decls[source].file];
        matches!(&of.kind, tree::ExprKind::Name(name) if &**name == "connected" && !own.contains_key(&**name))
    }

    /// The right side of a source, which gives a `T!`.
    fn fetch(&mut self, tree: &'a tree::Expr, want: Option<&Type>, name: &str) -> Expr {
        let event = std::mem::replace(&mut self.ctx.event, true);
        let around = self.ctx.fetch.replace(tree.span);
        let value = self.infer(tree, want);
        (self.ctx.event, self.ctx.fetch) = (event, around);
        let role = format!("the source `{name}` holds");
        match value.ty.clone() {
            Type::OrError(of, kind) => {
                if let Some(want) = want {
                    let got = Expr {
                        kind: ExprKind::Wrong,
                        ty: (*of).clone(),
                        span: value.span,
                    };
                    if *of != *want && self.fit(got, want, Role::Other(&role)).ty.is_wrong() {
                        return wrong(value.span);
                    }
                    return Expr {
                        ty: Type::OrError(Rc::new(want.clone()), kind),
                        ..value
                    };
                }
                value
            }
            ty if ty.is_wrong() => value,
            ty => {
                let (source, shown) = (self.source(tree.span), self.show(&ty));
                let source = source.lines().next().unwrap_or("");
                self.error(
                    "E045",
                    tree.span,
                    format!("What fetches a source gives a `T!`, but `{source}` is {}", a(&shown)),
                    "call a function that can fail, such as one with `Http.get`. Use `let` or `state` for anything else",
                );
                wrong(tree.span)
            }
        }
    }

    fn word(&mut self, id: Id, it: &'a tree::Word) {
        let word = &it.word.names[it.word.names.len() - 1];
        let file = self.decls[id].file;
        let found: Vec<Id> = if it.word.names.len() > 1 {
            let within = it.word.names[0].text.clone();
            let at = self.uses[file]
                .iter()
                .copied()
                .find(|&at| self.files[at].name == within);
            match at {
                Some(at) => {
                    self.mark_in(file, it.word.names[0].span, || Means::File(at));
                    self.within(id, |c| c.find_in(at, &word.text, word.span))
                        .into_iter()
                        .collect()
                }
                None => {
                    let span = it.word.names[0].span;
                    self.within(id, |c| c.unknown(&within, span, "plugin"));
                    return;
                }
            }
        } else {
            self.uses[file]
                .iter()
                .filter_map(|&at| self.own[at].get(&*word.text).copied())
                .filter(|&id| self.decls[id].public)
                .filter(|&id| matches!(self.nodes[id], Node::Fn(f) if f.kind == tree::FnKind::Word))
                .collect()
        };
        let Some(&first) = found.first() else {
            if it.word.names.len() == 1 {
                let known = (0..self.language).find(|&at| {
                    self.own[at].get(&*word.text).is_some_and(|&id| {
                        self.decls[id].public
                            && matches!(self.nodes[id], Node::Fn(f) if f.kind == tree::FnKind::Word)
                    })
                });
                let plugin = known.map(|at| self.files[at].name.clone());
                let fix = match &plugin {
                    Some(plugin) => format!("add `use {plugin}` at the top of the file"),
                    None => "a word comes from a plugin, so `use` the one that has it".to_string(),
                };
                let error = self.error_in(
                    file,
                    "E006",
                    word.span,
                    format!("There is no word `{}`", word.text),
                    fix,
                );
                if let Some(plugin) = plugin {
                    error.edit(Span::default(), format!("use {plugin}\n"));
                }
            }
            return;
        };
        if let Some(&second) = found.get(1) {
            let message = format!("Two plugins have a `{}`", word.text);
            let fix = self.one_of_two(first, second);
            self.error_in(file, "E009", word.span, message, fix);
            return;
        }
        self.mark_in(file, word.span, || Means::Decl(first));
        if !matches!(self.nodes[first], Node::Fn(f) if f.kind == tree::FnKind::Word) {
            let (shown, what) = self.within(id, |c| (c.path_of(first), c.what(first)));
            self.error_in(
                file,
                "E054",
                it.word.span,
                format!("`{shown}` is {what}, so it can't make a name"),
                "only a `word fn` can",
            );
            return;
        }
        let body = self.alone(id, |c| {
            let value = c.word_call(first, it);
            Block {
                statements: vec![],
                span: value.span,
                value: Some(Box::new(value)),
            }
        });
        let ty = body
            .block
            .value
            .as_ref()
            .map_or(Type::Wrong, |value| value.ty.clone());
        self.value_types.insert(id, ty.clone());
        self.decls[id].kind = DeclKind::Word(Value { ty, body });
    }

    fn needs(&mut self, id: Id, it: &'a tree::Expr) {
        let kind = self.within(id, |c| {
            let (of, args) = match &it.kind {
                Tree::Call { of, inputs, .. } => (&**of, inputs.as_slice()),
                _ => (it, &[][..]),
            };
            let effect = c.effect_of(of)?;
            c.needed.insert((c.ctx.file, effect));
            let DeclKind::Effect { inputs, .. } = &c.decls[effect].kind else {
                return None;
            };
            let inputs = inputs.clone();
            let shown = c.path_of(effect);
            let given = c.effect_inputs(effect, &shown, &inputs, args, it.span);
            let of_android = inputs.first().is_some_and(|it| it.name == PART);
            for value in given.iter().flatten() {
                if of_android {
                    c.part_needed(value);
                } else {
                    c.host_needed(value);
                }
            }
            Some((effect, given))
        });
        if let Some((effect, given)) = kind {
            let inputs = given
                .into_iter()
                .map(|value| {
                    value.map(|value| {
                        let span = value.span;
                        let block = Block {
                            statements: vec![],
                            value: Some(Box::new(value)),
                            span,
                        };
                        Body::new(vec![], block)
                    })
                })
                .collect();
            self.decls[id].kind = DeclKind::Needs { effect, inputs };
        }
    }

    /// A package or a class of Android, as in `needs Os("android.webkit")`.
    fn part_needed(&mut self, value: &Expr) {
        if value.ty.is_wrong() {
            return;
        }
        let (message, fix) = match written(value) {
            None => (
                "This part of Android is only known later".to_string(),
                "write it here as a text, so that everyone can see what the file uses",
            ),
            Some(part) if !is_part(part) => (
                format!("`{part}` isn't a package or a class of Android"),
                "write it like `\"android.content.Intent\"`",
            ),
            Some(_) => return,
        };
        self.error("E084", value.span, message, fix);
    }

    /// A release says which addresses it may ask, so each has to be known when it's built.
    fn host_needed(&mut self, value: &Expr) {
        if value.ty.is_wrong() {
            return;
        }
        let Some(host) = written(value) else {
            let fix =
                "write it here as a text, so that everyone can see where the file sends something";
            self.error("E084", value.span, "This address is only known later", fix);
            return;
        };
        if let Err(why) = drip_code::needs::is_host(host) {
            let raw_name = self.source(value.span).trim();
            let env_name = raw_name.rsplit('.').next().unwrap_or(raw_name);
            let message = if self.env_names.contains_key(env_name) {
                "This environment name must contain a host without a path or scheme".to_string()
            } else {
                format!("`{host}` can't be an address here: {why}")
            };
            self.error(
                "E084",
                value.span,
                message,
                "write it like `\"example.com\"`",
            );
        }
    }

    /// The engine compares the address of each call with those that a file needs. It can't check anything else yet, so an effect
    /// that asks for something else would only look safe.
    fn effect_of_the_web(&mut self, id: Id) {
        let DeclKind::Effect { inputs, calls } = &self.decls[id].kind else {
            return;
        };
        let is = |input: &Input, name| input.name == name && input.ty == Type::Text;
        let mut wrong = vec![];
        match &**inputs {
            [] => return,
            // The build compares it with the names that a file says.
            [part] if is(part, PART) && !part.has_default => {}
            [host] if is(host, "host") || is(host, "wss") => {
                if host.has_default {
                    let message = format!("The `{}` of an effect can't have a default", host.name);
                    let fix = "leave it out, so that each file that needs it says which addresses it may ask";
                    wrong.push((host.span, message, fix));
                }
                for call in calls {
                    if let EffectKind::Call { inputs, .. } = &call.kind
                        && !inputs.first().is_some_and(|input| is(input, "url"))
                        && !uses_opened(calls, inputs)
                    {
                        let message =
                            format!("The first input of `{}` isn't `url: text`", call.name);
                        let fix = "the engine compares it with the `host` that a file needs";
                        wrong.push((call.span, message, fix));
                    }
                }
            }
            [first, ..] => {
                let message = "An effect can only ask for `host: text`".to_string();
                wrong.push((
                    first.span,
                    message,
                    "leave the other inputs to its functions",
                ));
            }
        }
        let file = self.decls[id].file;
        for (span, message, fix) in wrong {
            self.error_in(file, "E084", span, message, fix);
        }
    }

    /// Every `needs` is looked at before the bodies, because those ask for it.
    pub(super) fn note_needs(&mut self) {
        for id in 0..self.nodes.len() {
            if matches!(self.nodes[id], Node::Needs(_)) {
                self.body(id);
            }
        }
    }

    fn effect_of(&mut self, tree: &'a tree::Expr) -> Option<Id> {
        if let Some(super::values::Head::Decl(id)) = self.head(tree)
            && matches!(self.nodes[id], Node::Effect(_))
        {
            return Some(id);
        }
        let source = self.source(tree.span).to_string();
        if let Tree::Name(name) = &tree.kind
            && self.find(name, tree.span).is_none()
        {
            self.unknown(name, tree.span, "effect");
        } else {
            self.error("E080", tree.span, format!("`{source}` isn't an effect"), "");
        }
        None
    }

    // Blocks.

    /// The names of a block end with it.
    pub fn block(&mut self, block: &'a tree::Block) -> Block {
        let (visible, there) = (self.ctx.visible.len(), self.ctx.there.len());
        let was_list = std::mem::replace(&mut self.ctx.in_list, false);
        let mut statements = vec![];
        for statement in &block.statements {
            if let tree::StmtKind::Let(it) = &statement.kind
                && it.apart
            {
                self.apart(it, statement.span, &mut statements);
                continue;
            }
            let done = self.statement(statement);
            // After `if x == nil { return }` it's there.
            if let StmtKind::Expr {
                value:
                    Expr {
                        kind:
                            ExprKind::If {
                                branches,
                                otherwise: None,
                            },
                        ..
                    },
                ..
            } = &done.kind
                && let [
                    Branch {
                        condition: Condition::Is(value),
                        body,
                    },
                ] = branches.as_slice()
                && leaves(body)
            {
                let facts = self.facts(value, false);
                self.ctx.there.extend(facts);
            }
            statements.push(done);
        }
        self.ctx.in_list = was_list;
        self.ctx.visible.truncate(visible);
        self.ctx.there.truncate(there);
        Block {
            statements,
            value: None,
            span: block.span,
        }
    }

    /// The body of a function. One expression gives its value, and a longer one uses `return`.
    pub fn function_body(&mut self, block: &'a tree::Block, result: &Type) -> Block {
        if *result == Type::View {
            return self.block(block);
        }
        let nothing = match result {
            Type::OrError(of, _) => **of == Type::Nil,
            ty => *ty == Type::Nil,
        };
        if let [
            tree::Stmt {
                kind:
                    tree::StmtKind::Expr {
                        value,
                        handler: None,
                    },
                span,
            },
        ] = block.statements.as_slice()
        {
            let fails = matches!(result, Type::OrError(..));
            // An `if` alone that only sometimes returns is a longer body with its end missing.
            let ends = matches!(&value.kind, Tree::If { otherwise: None, branches } if branches.iter().any(|branch| {
                matches!(branch.body.statements.last(), Some(tree::Stmt { kind: tree::StmtKind::Return(_), .. }))
            }));
            let call = matches!(value.kind, Tree::Call { .. });
            if (!nothing || fails && call) && !ends {
                let value = self.result_value(value, result);
                // `{ flush() }` for a `nil!`: a call that gives nothing and can't fail.
                if value.ty == Type::Nil && nothing {
                    let kind = StmtKind::Expr {
                        value,
                        handler: None,
                    };
                    return Block {
                        statements: vec![Stmt { kind, span: *span }],
                        value: None,
                        span: block.span,
                    };
                }
                return Block {
                    statements: vec![],
                    value: Some(Box::new(value)),
                    span: block.span,
                };
            }
        }
        let done = self.block(block);
        if !nothing && !result.is_wrong() && !leaves(&done) {
            let end = Span {
                start: block.span.end.saturating_sub(1).max(block.span.start),
                end: block.span.end,
            };
            if result.has_open() {
                // A function that is passed on and gives nothing.
                self.learn_result(result, None);
                return done;
            }
            let shown = self.show(result);
            let last = block.statements.last().map(|statement| &statement.kind);
            let fix = match last {
                Some(tree::StmtKind::Expr {
                    value,
                    handler: None,
                }) if !matches!(value.kind, Tree::If { .. } | Tree::Match { .. }) => {
                    format!(
                        "write `return {}`",
                        self.source(value.span).lines().next().unwrap_or("")
                    )
                }
                _ => "write `return` with the value, also at the end".to_string(),
            };
            self.error(
                "E044",
                end,
                format!(
                    "This function gives {}, but it can end without a value",
                    a(&shown)
                ),
                fix,
            );
        }
        done
    }

    /// A value that a function gives back. A call can hand on its own error when the kinds are the same.
    pub fn result_value(&mut self, tree: &'a tree::Expr, result: &Type) -> Expr {
        let result = self.known(result);
        let Type::OrError(of, kind) = &result else {
            let rule =
                |id: Id| matches!(self.nodes[id], Node::Fn(it) if it.kind == tree::FnKind::Rule);
            let role = match self.ctx.owner {
                Some(id) if rule(id) => Role::Rule,
                _ => Role::Result,
            };
            return self.value(tree, &result, role);
        };
        if let Tree::If { .. } | Tree::Match { .. } = &tree.kind {
            let value = self.infer(tree, Some(&result));
            return if value.ty == self.known(&result) || value.ty.is_wrong() {
                value
            } else {
                self.fit(value, of, Role::Result)
            };
        }
        let value = self.infer(tree, Some(of));
        let Type::OrError(got, from) = &value.ty else {
            if value.ty == Type::Nil && **of == Type::Nil {
                return value;
            }
            let span = value.span;
            let value = self.fit(value, of, Role::Result);
            return Expr { span, ..value };
        };
        if from != kind {
            let (from, kind) = (*from, *kind);
            if self.pass(from, kind).is_some() {
                let (left, right) = (self.path_of(from), self.path_of(kind));
                self.error(
                    "E040",
                    value.span,
                    format!("This fails with a `{left}`, but the function with a `{right}`"),
                    "write `let x = .. else fail` and then `return x`",
                );
            } else {
                self.kinds_differ(from, kind, value.span);
            }
            return wrong(value.span);
        }
        // As for `timeout(5s) { load() }`, which gives what `load` does.
        self.learn(&result, &value.ty);
        let of = &Rc::new(self.known(of));
        if got != of {
            let got = Expr {
                kind: ExprKind::Wrong,
                ty: (**got).clone(),
                span: value.span,
            };
            let shown = self.show(of);
            if self.convert(got, of).is_ok() {
                self.error(
                    "E010",
                    value.span,
                    format!("This gives another type than `{shown}`, and it can still fail"),
                    "write `let x = .. else fail` and then `return x`",
                );
                return wrong(value.span);
            }
            let got = self.known(&value.ty);
            let (got, want) = (self.show(&got), self.show(&result));
            self.error(
                "E010",
                value.span,
                format!("This is {}, but this function gives {}", a(&got), a(&want)),
                "",
            );
            return wrong(value.span);
        }
        value
    }

    /// Makes a name visible. `_` stands for something that isn't used.
    pub fn add_local(&mut self, name: &tree::Name, ty: Type, kind: LocalKind) -> Option<LocalId> {
        if name.text == "_" {
            return None;
        }
        let before = self
            .ctx
            .visible
            .iter()
            .copied()
            .find(|&id| self.ctx.locals[id].name == name.text);
        if let Some(before) = before {
            let (file, first) = (self.ctx.file, self.ctx.locals[before].span);
            let var = self.ctx.locals[before].kind == LocalKind::Var;
            let fix = if var {
                format!(
                    "write `{} = ..` to set the first one, or use another name",
                    name.text
                )
            } else {
                "use another name".to_string()
            };
            self.error(
                "E007",
                name.span,
                format!("`{}` would hide the one that is already here", name.text),
                fix,
            )
            .note(file, first, "the first one is here");
        }
        self.ctx.locals.push(Local {
            name: name.text.clone(),
            span: name.span,
            ty,
            kind,
            depth: self.ctx.depth,
        });
        let id = self.ctx.locals.len() - 1;
        self.ctx.visible.push(id);
        self.mark_found(name.span, super::names::Found::Local(id));
        Some(id)
    }

    /// The same for something that always has a place, also when it's called `_`.
    fn place(&mut self, name: &tree::Name, ty: Type, kind: LocalKind) -> LocalId {
        if let Some(id) = self.add_local(name, ty.clone(), kind) {
            return id;
        }
        let depth = self.ctx.depth;
        self.ctx.locals.push(Local {
            name: "_".into(),
            span: name.span,
            ty,
            kind,
            depth,
        });
        self.ctx.locals.len() - 1
    }

    // Statements.

    fn statement(&mut self, statement: &'a tree::Stmt) -> Stmt {
        let span = statement.span;
        let kind = match &statement.kind {
            tree::StmtKind::Let(it) if it.names.len() > 1 => return self.together(it, span),
            tree::StmtKind::Let(it) => return self.let_(it, &it.names[0], span),
            tree::StmtKind::Expr { value, handler } => {
                return Stmt {
                    span,
                    ..self.statement_value(value, handler.as_ref())
                };
            }
            tree::StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => self.set(to, *with, value, handler.as_ref(), span),
            tree::StmtKind::Return(value) => self.return_(value.as_ref(), span),
            tree::StmtKind::Break | tree::StmtKind::Continue => {
                let stops = matches!(statement.kind, tree::StmtKind::Break);
                if self.ctx.loops == 0 {
                    let word = if stops { "break" } else { "continue" };
                    let inside = self.ctx.depth > 0;
                    self.error(
                        "E046",
                        span,
                        format!("`{word}` works only in a `for` or a `while`"),
                        if inside {
                            "a block is a function of its own. Use `return` to leave it"
                        } else {
                            "use `return` to leave the function"
                        },
                    );
                }
                if stops {
                    StmtKind::Break
                } else {
                    StmtKind::Continue
                }
            }
            tree::StmtKind::For { names, over, body } => self.for_(names, over, body),
            tree::StmtKind::While { condition, body } => {
                let condition = self.condition(condition);
                let there = self.ctx.there.len();
                let facts = self.facts(&condition, true);
                self.ctx.there.extend(facts);
                self.ctx.loops += 1;
                let body = self.block(body);
                self.ctx.loops -= 1;
                self.ctx.there.truncate(there);
                StmtKind::While { condition, body }
            }
            tree::StmtKind::State(it) => {
                let written = it.ty.as_ref().map(|ty| self.ty(ty));
                let name = &it.name.text;
                let value = match &written {
                    Some(want) => self.value(&it.value, want, Role::Name(name)),
                    None => self.plain(&it.value, None),
                };
                let restart = it.restart.as_ref().map(|tree| self.plain(tree, None));
                let ty = written.unwrap_or_else(|| self.known(&value.ty));
                let ty = self.can_be_kept(ty, it.value.span);
                if it.saved.is_some() {
                    let span = it.ty.as_ref().map_or(it.name.span, |ty| ty.span);
                    self.can_be_saved_here(name, &ty, span);
                }
                let local = self.place(&it.name, ty.clone(), LocalKind::State);
                if let (Some(place), Some(owner)) = (it.saved, self.ctx.owner) {
                    if let Some(old) = it.was.iter().find(|old| old.turn.is_some()) {
                        self.error(
                            "E078",
                            old.path.span,
                            "A `saved` in a view can't be made from one of another type",
                            "leave out the `was`, and it starts anew. One in a file or a scope can be made from an old one",
                        );
                    }
                    let own = self.full_path(owner);
                    let was = it.was.iter().map(|old| match old.path.names.as_slice() {
                        [name] => format!("{own}.{}", name.text),
                        names => {
                            let names = names.iter().map(|name| &*name.text);
                            names.collect::<Vec<_>>().join(".")
                        }
                    });
                    let saved = kept::LocalSaved {
                        name: name.clone(),
                        span: it.name.span,
                        ty,
                        place,
                        was: was.collect(),
                        restart: restart.as_ref().map(|expr| (expr.ty.clone(), expr.span)),
                    };
                    self.local_saved.insert((owner, local), saved);
                }
                StmtKind::State {
                    local,
                    saved: it.saved,
                    value,
                    restart,
                }
            }
            tree::StmtKind::Source(it) => self.local_source(it),
            tree::StmtKind::On(it) => {
                let (event, names, body) = self.on(it);
                if matches!(event, Event::Back) && !self.ctx.drawing {
                    self.error(
                        "E075",
                        it.event.span,
                        "`on back` counts while something is shown, and nothing is drawn here",
                        "write it in the screen or the view that it's for, such as in an `if` there",
                    );
                }
                StmtKind::On { event, names, body }
            }
            tree::StmtKind::Look(it) => StmtKind::Look(self.look(it)),
        };
        Stmt { kind, span }
    }

    fn local_source(&mut self, it: &'a tree::Source) -> StmtKind {
        let visible = self.ctx.visible.len();
        let written = it.ty.as_ref().map(|ty| self.ty(ty));
        let inputs = self.inputs(&it.inputs);
        let mut locals = vec![];
        for (tree, input) in it.inputs.iter().zip(inputs.iter()) {
            locals.extend(self.add_local(&tree.name, input.ty.clone(), LocalKind::Input));
        }
        let name = &it.name.text;
        let drawing = std::mem::replace(&mut self.ctx.drawing, false);
        let fetch = self.fetch(&it.value, written.as_ref(), name);
        self.ctx.drawing = drawing;
        let role = Role::Other("the age of a source is");
        let mut age = |tree: &'a Option<tree::Expr>| {
            tree.as_ref()
                .map(|tree| self.value(tree, &Type::Duration, role))
        };
        let (fresh_for, keep_for) = (age(&it.fresh_for), age(&it.keep_for));
        self.ctx.visible.truncate(visible);
        let ty = match (written, &fetch.ty) {
            (Some(ty), _) => ty,
            (None, Type::OrError(of, _)) => (**of).clone(),
            _ => Type::Wrong,
        };
        if it.saved {
            let span = it.ty.as_ref().map_or(it.name.span, |ty| ty.span);
            self.can_be_saved_here(name, &ty, span);
        }
        let ty = Type::named(self.known.source, &[ty]);
        let local = self.place(&it.name, ty, LocalKind::Source);
        self.local_inputs.insert((self.ctx.owner, local), inputs);
        StmtKind::Source {
            local,
            saved: it.saved,
            inputs: locals,
            fetch,
            fresh_for,
            keep_for,
        }
    }

    pub fn local_source_inputs(&self, local: LocalId) -> Rc<[Input]> {
        self.local_inputs
            .get(&(self.ctx.owner, local))
            .cloned()
            .unwrap_or_default()
    }

    fn let_(&mut self, it: &'a tree::Let, name: &tree::Name, span: Span) -> Stmt {
        let written = it.ty.as_ref().map(|ty| self.ty(ty));
        let kind = if it.var {
            LocalKind::Var
        } else {
            LocalKind::Let
        };
        let value = self.infer(&it.value, written.as_ref());
        let (value, handler) = self.handle(value, it.handler.as_ref());
        // The value inside a `T?` or `T!` is what the name holds.
        let got = if handler.is_some() {
            inside(&self.known(&value.ty))
        } else {
            self.known(&value.ty)
        };
        let (value, ty) = match &written {
            Some(want) if handler.is_some() => {
                let checked = Expr {
                    kind: ExprKind::Wrong,
                    ty: got.clone(),
                    span: value.span,
                };
                if got != *want {
                    self.fit(checked, want, Role::Name(&name.text));
                }
                (value, want.clone())
            }
            Some(want) => (self.fit(value, want, Role::Name(&name.text)), want.clone()),
            None => {
                let value = self.handled_unless(value, handler.is_some());
                let ty = if value.ty.is_wrong() {
                    Type::Wrong
                } else {
                    got
                };
                (value, self.can_be_kept(ty, it.value.span))
            }
        };
        let local = self.place(name, ty, kind);
        Stmt {
            kind: StmtKind::Let {
                local,
                value,
                handler,
            },
            span,
        }
    }

    /// `let { attended, total } = course` is a `let` for each field. What isn't a name yet gets one that nobody sees, so it's worked out
    /// once.
    fn apart(&mut self, it: &'a tree::Let, span: Span, into: &mut Vec<Stmt>) {
        let of = it.value.span;
        let hidden = tree::Name {
            text: "_".into(),
            span: of,
        };
        let first = self.let_(it, &hidden, span);
        let StmtKind::Let {
            local,
            value,
            handler,
        } = &first.kind
        else {
            return;
        };
        let local = *local;
        let source = self.source(of);
        let ty = self.known(&self.ctx.locals[local].ty.clone());
        match ty.open().0 {
            Type::Named(id, types)
                if matches!(self.nodes[*id], Node::Record(_)) && !self.is_handle(*id) =>
            {
                let wants = format!("a field of `{}`", self.path_of(*id));
                for name in &it.names {
                    self.probe_name(name.span, &wants, |c| c.fields_left(*id, types, it, name));
                }
            }
            ty if ty.is_wrong() => {}
            Type::Maybe(_) => {
                self.error(
                    "E013",
                    of,
                    format!("`{source}` can be `nil`, so it may have no fields to take"),
                    "add `else { return }`, or look inside with `if let` first",
                );
                self.ctx.locals[local].ty = Type::Wrong;
            }
            _ => {
                let shown = self.show(&ty);
                self.error(
                    "E010",
                    of,
                    format!(
                        "`{source}` is {}, and only a record can be taken apart",
                        a(&shown)
                    ),
                    "write one `let` for each value",
                );
                self.ctx.locals[local].ty = Type::Wrong;
            }
        }
        // A name can be read as often as needed.
        let (local, ty, is_name) = match value.kind {
            ExprKind::Local(id) if handler.is_none() && !self.ctx.locals[local].ty.is_wrong() => {
                (id, value.ty.clone(), true)
            }
            _ => {
                into.push(first);
                (local, self.ctx.locals[local].ty.clone(), false)
            }
        };
        for name in &it.names {
            let record = expr(ExprKind::Local(local), ty.clone(), of);
            let value = self.field_apart(record, name, it);
            let ty = value.ty.clone();
            let before = self.errors.len();
            let local = self.place(name, ty, LocalKind::Let);
            if let Some(error) = self.errors[before..].first_mut() {
                let name = &name.text;
                error.fix = Some(match is_name {
                    true => format!("write `let other = {source}.{name}` on a line of its own"),
                    false => format!(
                        "name the record with `let x = ..`, and then write `let other = x.{name}`"
                    ),
                });
            }
            into.push(Stmt {
                kind: StmtKind::Let {
                    local,
                    value,
                    handler: None,
                },
                span: name.span,
            });
        }
    }

    /// One field of a record that is taken apart.
    fn field_apart(&mut self, of: Expr, name: &tree::Name, it: &tree::Let) -> Expr {
        let ty = self.known(&of.ty);
        if let Type::Named(id, _) = ty.open().0
            && self.fields(*id).iter().all(|field| field.name != name.text)
        {
            let taken: Vec<&str> = it.names.iter().map(|name| &*name.text).collect();
            self.no_field(*id, name, &taken);
            return wrong(name.span);
        }
        self.member_of(of, name, name.span)
    }

    /// The fields that a `let { }` can still take at one of its names.
    fn fields_left(&self, id: Id, types: &[Type], it: &tree::Let, at: &tree::Name) -> Vec<Fit> {
        let taken = |name: &str| {
            it.names
                .iter()
                .any(|it| it.text == name && it.span != at.span)
        };
        let fields = self.fields(id);
        let left = fields.iter().filter(|field| !taken(&field.name));
        left.map(|field| Fit {
            name: field.name.clone(),
            ty: self.show(&field.ty.fill(id, types)),
            kind: "field",
        })
        .collect()
    }

    fn handled_unless(&mut self, value: Expr, handler: bool) -> Expr {
        if handler { value } else { self.handled(value) }
    }

    fn together(&mut self, it: &'a tree::Let, span: Span) -> Stmt {
        let args: &[tree::Arg] = match &it.value.kind {
            Tree::Call { inputs, .. } => inputs,
            _ => &[],
        };
        if args.len() != it.names.len() {
            self.error(
                "E020",
                it.value.span,
                format!(
                    "There are {} for {}",
                    super::count(it.names.len(), "name"),
                    super::count(args.len(), "call")
                ),
                "write one name for each call",
            );
        }
        let mut calls = vec![];
        for arg in args {
            let value = self.infer(&arg.value, None);
            if !matches!(value.ty, Type::OrError(..)) && !value.ty.is_wrong() {
                let (source, shown) = (self.source(value.span), self.show(&value.ty));
                self.error(
                    "E015",
                    value.span,
                    format!(
                        "Each part of `together` gives a `T!`, but `{source}` is {}",
                        a(&shown)
                    ),
                    "work it out before or after, on a line of its own",
                );
                calls.push(wrong(value.span));
                continue;
            }
            calls.push(value);
        }
        // Errors of different kinds become a plain `Error`.
        let mut kinds = calls.iter().filter_map(|call| match call.ty {
            Type::OrError(_, kind) => Some(kind),
            _ => None,
        });
        let first = kinds.next().unwrap_or(self.known.error);
        let kind = if kinds.all(|kind| kind == first) {
            first
        } else {
            self.known.error
        };
        let handler = match &it.handler {
            Some(handler) => self.handler(handler, Some(kind)),
            None => {
                if calls.iter().any(|call| !call.ty.is_wrong()) {
                    self.error(
                        "E014",
                        it.value.span,
                        "`together` can fail, and nothing handles that",
                        "add `else err { }`, or `else fail` to hand the error on",
                    );
                }
                Handler {
                    kind: HandlerKind::Undo(Some(Pass::Same)),
                    error: true,
                    span,
                }
            }
        };
        let mut locals = vec![];
        for (at, name) in it.names.iter().enumerate() {
            let ty = calls
                .get(at)
                .map_or(Type::Wrong, |call| inside(&self.known(&call.ty)));
            locals.push(self.place(name, ty, LocalKind::Let));
        }
        Stmt {
            kind: StmtKind::Together {
                locals,
                calls,
                handler,
            },
            span,
        }
    }

    /// A value on a line of its own: a call, or an `if` or a `match` that gives nothing.
    pub fn statement_value(
        &mut self,
        tree: &'a tree::Expr,
        handler: Option<&'a tree::Handler>,
    ) -> Stmt {
        let span = tree.span;
        let value = match &tree.kind {
            Tree::If {
                branches,
                otherwise,
            } => {
                self.probe(span, None);
                self.if_(
                    branches,
                    otherwise.as_ref(),
                    super::signs::Choice::Statement,
                    span,
                )
            }
            Tree::Match { value, arms } => {
                self.probe(span, None);
                self.match_(value, arms, super::signs::Choice::Statement, span)
            }
            _ => self.infer(tree, None),
        };
        let (value, handler) = match handler {
            Some(_) => self.handle(value, handler),
            None => (self.handled(value), None),
        };
        if handler.is_none() {
            self.unused(&value);
        }
        Stmt {
            kind: StmtKind::Expr { value, handler },
            span,
        }
    }

    /// Reports a value that goes nowhere, and a part that isn't drawn.
    pub fn unused(&mut self, value: &Expr) {
        let ty = self.known(&value.ty);
        // `a?.b` is an `if` with the same place as what it gives.
        if let ExprKind::If { branches, .. } = &value.kind
            && let Some(mut given) = branches[0].body.value.as_deref()
            && given.span == value.span
        {
            if let ExprKind::Some(of) = &given.kind {
                given = of;
            }
            return self.unused(given);
        }
        if ty.is_wrong() || matches!(value.kind, ExprKind::If { .. } | ExprKind::Match { .. }) {
            return;
        }
        let source = self
            .source(value.span)
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        if ty == Type::View {
            if !self.ctx.drawing {
                let name = source
                    .split(['(', ' ', '{'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                self.error(
                    "E071",
                    value.span,
                    format!("`{name}` draws something, and nothing is drawn here"),
                    "put it in a `view` or a `screen`. To show it after a tap, set a `state` and ask for it there with `if`",
                );
            } else if !matches!(value.kind, ExprKind::Call(_)) {
                // It's a function, as every view that a view gets.
                let call = format!("{source}()");
                self.error(
                    "E082",
                    value.span,
                    format!("`{source}` alone draws nothing"),
                    format!("write `{call}`"),
                )
                .edit(value.span, call);
            }
            return;
        }
        if matches!(value.kind, ExprKind::Call(_)) && !self.ctx.drawing {
            return;
        }
        if matches!(value.kind, ExprKind::Call(_)) && ty == Type::Nil {
            return;
        }
        if matches!(value.kind, ExprKind::Binary(tree::Binary::Else, ..)) && ty == Type::Nil {
            return;
        }
        let fix = match (&value.kind, self.ctx.drawing, ty.open().0) {
            (ExprKind::Binary(tree::Binary::Equal, ..), false, _) => {
                "to set a value, use one `=`".to_string()
            }
            (_, true, Type::Text) => format!("write `text({source})` to show it"),
            (_, true, Type::Int | Type::Num) => {
                format!("write `text(\"{{{source}}}\")` to show it")
            }
            (ExprKind::Fn(_), ..) => format!("write `{source}()` to call it"),
            _ => "give it a name with `let`, or leave it out".to_string(),
        };
        self.error(
            "E082",
            value.span,
            format!("`{source}` is worked out here, but nothing uses it"),
            fix,
        );
    }

    /// Puts a value and its `else` together. A `T!` without one is left for the caller to report.
    fn handle(
        &mut self,
        value: Expr,
        handler: Option<&'a tree::Handler>,
    ) -> (Expr, Option<Handler>) {
        let Some(tree) = handler else {
            return (value, None);
        };
        let ty = self.known(&value.ty);
        match ty.open().0 {
            Type::OrError(_, kind) => {
                let kind = *kind;
                let done = self.handler(tree, Some(kind));
                (value, Some(done))
            }
            Type::Maybe(_) => {
                let done = self.handler(tree, None);
                (value, Some(done))
            }
            ty if ty.is_wrong() => {
                let done = self.handler(tree, Some(self.known.error));
                (value, Some(done))
            }
            _ => {
                let source = self
                    .source(value.span)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                self.error(
                    "E015",
                    tree.span,
                    format!("`{source}` can't fail and is never `nil`, so the `else` does nothing"),
                    "leave out the `else`",
                )
                .edit(
                    Span {
                        start: value.span.end,
                        end: tree.span.end,
                    },
                    "",
                );
                (value, None)
            }
        }
    }

    /// `error` is the kind of a `T!`, and nothing for a `T?`.
    fn handler(&mut self, tree: &'a tree::Handler, error: Option<Id>) -> Handler {
        let span = tree.span;
        let done = |kind: HandlerKind| Handler {
            kind,
            error: error.is_some(),
            span,
        };
        match &tree.kind {
            tree::HandlerKind::Fail => {
                let result = self.ctx.result.clone();
                let word = Span {
                    start: span.end.saturating_sub(4),
                    end: span.end,
                };
                match (&result, error) {
                    (Some(Type::Wrong), _) => done(HandlerKind::Fail(Pass::Same)),
                    (Some(Type::OrError(_, to)), Some(from)) => match self.pass(from, *to) {
                        Some(pass) => done(HandlerKind::Fail(pass)),
                        None => {
                            self.kinds_differ(from, *to, span);
                            done(HandlerKind::Fail(Pass::Same))
                        }
                    },
                    (Some(Type::OrError(..)), None) => {
                        self.error("E015", span, "Nothing went wrong here, the value is only `nil`. So there is no error to hand on", "write `else { fail(\"why\") }` and say what is missing");
                        done(HandlerKind::Fail(Pass::Same))
                    }
                    (result, _) => {
                        self.cannot_fail(
                            word,
                            result.as_ref(),
                            "`else fail` hands the error to the caller",
                        );
                        done(HandlerKind::Fail(Pass::Same))
                    }
                }
            }
            tree::HandlerKind::Undo => {
                if error.is_none() {
                    self.error(
                        "E043",
                        span,
                        "`else undo` works only where an effect can fail, and this is only `nil`",
                        "write `else { return }`",
                    );
                }
                // Whether it has to be handed on is only known with the rest of what the function does.
                let pass = match (&self.ctx.result, error) {
                    (Some(Type::OrError(_, to)), Some(from)) => self.pass(from, *to),
                    (Some(Type::Wrong), _) | (_, None) => Some(Pass::Same),
                    _ => None,
                };
                done(HandlerKind::Undo(pass))
            }
            tree::HandlerKind::Block { error: name, body } => {
                let visible = self.ctx.visible.len();
                let mut local = None;
                if let Some(name) = name {
                    let ty = match error {
                        Some(kind) => Type::named(kind, &[]),
                        None => {
                            self.error(
                                "E015",
                                name.span,
                                "This is only `nil`, so there is no error to name",
                                "write `else { .. }`",
                            )
                            .edit(
                                Span {
                                    start: name.span.start,
                                    end: body.span.start,
                                },
                                "",
                            );
                            Type::Wrong
                        }
                    };
                    local = self.add_local(name, ty, LocalKind::Let);
                }
                // After a value that is only `nil`, a new error is about that.
                let caught = local.filter(|_| error.is_some());
                let caught = std::mem::replace(&mut self.ctx.caught, caught);
                let block = self.block(body);
                self.ctx.caught = caught;
                self.ctx.visible.truncate(visible);
                if !leaves(&block) && !any_wrong(&block) {
                    let end = Span {
                        start: body.span.end.saturating_sub(1).max(body.span.start),
                        end: body.span.end,
                    };
                    let fails = matches!(self.ctx.result, Some(Type::OrError(..)));
                    let named = name.as_ref().map(|name| &name.text);
                    let fix = match (self.ctx.loops > 0, fails, named) {
                        (true, ..) => "end it with `continue`, `break` or `return`".to_string(),
                        (_, true, Some(name)) => format!("end it with `fail({name})` or `return`"),
                        (_, true, None) => "end it with `fail(\"why\")` or `return`".to_string(),
                        _ => "end it with `return`".to_string(),
                    };
                    self.error("E016", end, "The block after `else` has to leave, because there is no value to go on with", fix);
                }
                done(HandlerKind::Block {
                    error: local,
                    body: block,
                })
            }
        }
    }

    fn return_(&mut self, value: Option<&'a tree::Expr>, span: Span) -> StmtKind {
        if self.ctx.drawing {
            self.error(
                "E044",
                span,
                "A view has nothing to return",
                "put what should be left out in an `if`",
            );
            return StmtKind::Return(None);
        }
        let result = self.ctx.result.clone().unwrap_or(Type::Nil);
        let nothing = match &result {
            Type::OrError(of, _) => **of == Type::Nil,
            ty => *ty == Type::Nil,
        };
        match value {
            Some(tree) if nothing => {
                let value = match &result {
                    // `return sync()` hands on a `nil!`.
                    Type::OrError(..) => self.infer(tree, Some(&Type::Nil)),
                    _ => self.plain(tree, None),
                };
                if value.ty == result || value.ty.is_wrong() || value.ty == Type::Nil {
                    return StmtKind::Return(Some(value));
                }
                let shown = self.show(&value.ty);
                let (fix, message) = if self.ctx.depth > 0
                    || !matches!(self.ctx.owner.map(|id| self.nodes[id]), Some(Node::Fn(_)))
                {
                    (
                        "write only `return`".to_string(),
                        "Nothing takes a value here",
                    )
                } else {
                    (
                        format!(
                            "write `-> {shown}` after the inputs of the function, or only `return`"
                        ),
                        "This function gives nothing, so it can't return a value",
                    )
                };
                self.error("E044", tree.span, message, fix);
                StmtKind::Return(None)
            }
            Some(tree) => {
                let value = self.result_value(tree, &result);
                if result.has_open() {
                    let ty = value.ty.clone();
                    self.learn(&result, &ty);
                }
                StmtKind::Return(Some(value))
            }
            None => {
                if !nothing && !result.is_wrong() && !result.has_open() {
                    let shown = self.show(&result);
                    self.error(
                        "E044",
                        span,
                        format!(
                            "This function gives {}, so `return` needs a value",
                            a(&shown)
                        ),
                        "write `return ..` with the value",
                    );
                }
                if result.has_open() {
                    self.learn_result(&result, None);
                }
                StmtKind::Return(None)
            }
        }
    }

    fn for_(
        &mut self,
        names: &'a [tree::Name],
        over: &'a tree::Expr,
        body: &'a tree::Block,
    ) -> StmtKind {
        let over = self.plain(over, None);
        let ty = self.known(&over.ty);
        let (inner, private) = ty.open();
        let hide = |ty: &Type| {
            if private {
                Type::private(ty.clone())
            } else {
                ty.clone()
            }
        };
        let types = match inner {
            Type::List(item) => [hide(item), Type::Int],
            Type::Map(key, value) => [hide(key), hide(value)],
            ty if ty.is_wrong() => [Type::Wrong, Type::Wrong],
            _ => {
                let (source, shown) = (self.source(over.span), self.show(&ty));
                let fix = match inner {
                    Type::Int => format!("write `0..{source}` for the numbers up to it"),
                    Type::Maybe(_) => format!("write `{source} ?? []`"),
                    Type::Named(id, _) if *id == self.known.source => {
                        format!("write `{source}.value`")
                    }
                    _ => String::new(),
                };
                self.error(
                    "E010",
                    over.span,
                    format!(
                        "A `for` goes over a list or a map, but `{source}` is {}",
                        a(&shown)
                    ),
                    fix,
                );
                [Type::Wrong, Type::Wrong]
            }
        };
        let visible = self.ctx.visible.len();
        let locals = names
            .iter()
            .zip(types)
            .map(|(name, ty)| self.add_local(name, ty, LocalKind::Let))
            .collect();
        self.ctx.loops += 1;
        let body = self.block(body);
        self.ctx.loops -= 1;
        self.ctx.visible.truncate(visible);
        StmtKind::For {
            names: locals,
            over,
            body,
        }
    }

    fn set(
        &mut self,
        to: &'a tree::Expr,
        with: Option<tree::Binary>,
        value: &'a tree::Expr,
        handler: Option<&'a tree::Handler>,
        span: Span,
    ) -> StmtKind {
        let errors = self.errors.len();
        // What a test showed about it isn't true any more once it's set.
        let there = std::mem::take(&mut self.ctx.there);
        let mut to = self.plain(to, None);
        self.ctx.there = there;
        if !to.ty.is_wrong() {
            self.can_change(&to, to.span);
        }
        let changes = errors == self.errors.len();
        // `m["a"] = 1` takes the value itself. It says nothing about the keys, as a look at one does.
        if let ExprKind::Index(of, _) = &to.kind
            && let (Type::Map(_, value), private) = of.ty.open()
        {
            let value = (**value).clone();
            to.ty = if private { Type::private(value) } else { value };
        }
        let shown = self.source(to.span).to_string();
        let want = if changes {
            self.known(&to.ty)
        } else {
            Type::Wrong
        };
        let role = Role::Set(&shown);
        if let Some(with) = with {
            let (left, right) = (
                Expr {
                    kind: ExprKind::Wrong,
                    ty: to.ty.clone(),
                    span: to.span,
                },
                self.plain(value, None),
            );
            let (left, right) = (left.ty, right);
            let value = self.compound(with, &left, right, &shown, span);
            if handler.is_some() {
                self.handle(expr(ExprKind::Wrong, Type::Int, span), handler);
            }
            return StmtKind::Set {
                to,
                with: Some(with),
                value,
                handler: None,
            };
        }
        let got = self.infer(value, Some(&want));
        let (got, handler) = self.handle(got, handler);
        let value = if handler.is_some() {
            let ty = inside(&self.known(&got.ty));
            if ty != want {
                let checked = Expr {
                    kind: ExprKind::Wrong,
                    ty: ty.clone(),
                    span: got.span,
                };
                self.fit(checked, &want, role);
            }
            got
        } else {
            self.fit(got, &want, role)
        };
        StmtKind::Set {
            to,
            with: None,
            value,
            handler,
        }
    }

    /// `likes += 1`
    fn compound(
        &mut self,
        with: tree::Binary,
        left: &Type,
        right: Expr,
        shown: &str,
        span: Span,
    ) -> Expr {
        let (l, r) = (
            left.open().0.clone(),
            self.known(&right.ty).open().0.clone(),
        );
        if l.is_wrong() || r.is_wrong() {
            return right;
        }
        let number = |ty: &Type| matches!(ty, Type::Int | Type::Num);
        let sign = super::signs::sign(with);
        let adds = matches!(with, tree::Binary::Add | tree::Binary::Sub);
        let divides = with == tree::Binary::Div;
        match (&l, &r) {
            (Type::Num, r) if number(r) => return self.fit(right, left, Role::Set(shown)),
            (Type::Int, Type::Int) if !divides => return self.fit(right, left, Role::Set(shown)),
            (Type::Duration | Type::Time, Type::Duration) if adds => {
                if right.ty.open().1 && !left.open().1 {
                    return self.fit(right, &Type::Duration, Role::Set(shown));
                }
                return right;
            }
            (Type::Duration, r) if number(r) && !adds => {
                if right.ty.open().1 && !left.open().1 {
                    return self.fit(right, r, Role::Set(shown));
                }
                return right;
            }
            _ => {}
        }
        let source = self.source(right.span).to_string();
        let (left, got) = (self.show(&l), self.show(&r));
        let fix = match (&l, &r) {
            (Type::List(of), r) if **of == *r => format!("write `{shown}.push({source})`"),
            (Type::Text, _) => format!("write `{shown} = \"{{{shown}}}{{{source}}}\"`"),
            (Type::Int, Type::Int) => format!("write `{shown} = div({shown}, {source})`"),
            (Type::Int, Type::Num) => format!("write `{shown} = round({shown} {sign} {source})`"),
            (Type::Maybe(_), _) => format!("write `{shown} = ({shown} ?? 0) {sign} {source}`"),
            _ => String::new(),
        };
        let message = match (&l, &r) {
            (Type::Int, _) if number(&r) => {
                format!("`{shown}` is an `int`, but this gives a `num`")
            }
            _ => format!("`{sign}=` doesn't work on {} and {}", a(&left), a(&got)),
        };
        self.error("E028", span, message, fix);
        wrong(right.span)
    }

    // What can change.

    /// Reports why a value can't be set or changed here: only a `var`, a state and the field of a record can.
    pub fn can_change(&mut self, value: &Expr, span: Span) -> bool {
        let source = self.source(value.span).to_string();
        match &value.kind {
            ExprKind::Wrong => true,
            ExprKind::Open(of) => self.can_change(of, span),
            ExprKind::Local(id) => {
                let local = &self.ctx.locals[*id];
                let (name, kind, depth, place) =
                    (local.name.clone(), local.kind, local.depth, local.span);
                let file = self.ctx.file;
                match kind {
                    LocalKind::State | LocalKind::Source => true,
                    LocalKind::Var if depth == self.ctx.depth => true,
                    LocalKind::Var => {
                        self.error(
                            "E034",
                            span,
                            format!("A function inside another one can't set `{name}`"),
                            "give the new value back, use a `for`, or keep it in a `state`",
                        )
                        .note(
                            file,
                            place,
                            format!("`{name}` belongs to the function around it"),
                        );
                        false
                    }
                    LocalKind::Input => {
                        let list = matches!(value.ty.open().0, Type::List(_) | Type::Map(..));
                        self.error(
                            "E030",
                            span,
                            format!("`{name}` is an input, and inputs never change"),
                            if list {
                                format!("change a copy, `var copy = {name}`, and give it back")
                            } else {
                                format!(
                                    "give the new value a name of its own: `let new_{name} = ..`"
                                )
                            },
                        );
                        false
                    }
                    // What a `?.` looks into has no name to say.
                    LocalKind::Let if name == "_" => {
                        let of = self.texts[file][place.start..place.end].to_string();
                        self.error(
                            "E030",
                            span,
                            format!("What `{of}?.` looks into never changes, as with `if let`"),
                            format!("copy it first: `if let x = {of} {{ var copy = x  .. }}`"),
                        );
                        false
                    }
                    LocalKind::Let => {
                        // The word before the name, when it's really a `let` and not a `for`.
                        let text = &self.texts[file][..place.start];
                        let word = text.trim_end();
                        let is_let = word.ends_with("let") && !word.ends_with("if let");
                        let error = self.error(
                            "E030",
                            span,
                            format!("`{name}` is a `let`, and that never changes"),
                            if is_let {
                                format!("write `var {name}`")
                            } else {
                                format!("copy it first: `var copy = {name}`")
                            },
                        );
                        error.note(file, place, "it's declared here");
                        if is_let {
                            let start = word.len() - 3;
                            error.edit(
                                Span {
                                    start,
                                    end: start + 3,
                                },
                                "var",
                            );
                        }
                        false
                    }
                }
            }
            ExprKind::Decl(id, _) => {
                let decl = &self.decls[*id];
                let (name, file, place) = (decl.name.clone(), decl.file, decl.span);
                match self.nodes[*id] {
                    Node::State(_) if file == self.home() => true,
                    Node::State(_)
                        if file == self.language && name == "updates_now" && self.ctx.test =>
                    {
                        true
                    }
                    Node::State(_)
                        if file == self.language
                            && matches!(name.as_str(), "updates_now" | "updates_state") =>
                    {
                        self.error(
                            "E031",
                            span,
                            format!("`{source}` changes only with updates"),
                            "leave this out",
                        );
                        false
                    }
                    Node::State(_) if file == self.language => {
                        let message = format!("`{source}` changes only with the window of the app");
                        self.error("E031", span, message, "leave this out");
                        false
                    }
                    Node::State(_) => {
                        let from = self.files[file].name.clone();
                        self.error(
                            "E031",
                            span,
                            format!("`{source}` belongs to `{from}.drip`, so only that file can change it"),
                            format!("write a `pub fn` in `{from}.drip` that does it, and call that"),
                        )
                        .note(file, place, "it's declared here");
                        false
                    }
                    _ => {
                        self.error(
                            "E030",
                            span,
                            format!("`{name}` is a `let`, and that never changes"),
                            format!("write `state {name}` where it's declared"),
                        )
                        .note(file, place, "it's declared here");
                        false
                    }
                }
            }
            ExprKind::ScopeInput(..) => {
                self.error(
                    "E030",
                    span,
                    format!("`{source}` says which scope this is, so it never changes"),
                    "open another one with `open`",
                );
                false
            }
            ExprKind::Field(of, at) => self.can_change_field(of, *at, value, span),
            ExprKind::Index(of, _) => self.can_change(of, span),
            _ => {
                self.error(
                    "E030",
                    span,
                    format!(
                        "`{}` is worked out here, so changing it would be lost",
                        source.lines().next().unwrap_or("")
                    ),
                    "give it a name first: `var copy = ..`",
                );
                false
            }
        }
    }

    fn can_change_field(&mut self, of: &Expr, at: usize, value: &Expr, span: Span) -> bool {
        let source = self.source(value.span).to_string();
        let Type::Named(id, _) = of.ty.open().0 else {
            self.error(
                "E030",
                span,
                format!("`{source}` is worked out, so it can't be set"),
                "",
            );
            return false;
        };
        let id = *id;
        if id == self.known.source {
            let file = match &of.kind {
                ExprKind::Source { of, .. } => Some(self.decls[*of].file),
                ExprKind::LocalSource { .. } => Some(self.home()),
                _ => None,
            };
            let field = self.fields(id)[at].name.clone();
            if field != "value" {
                self.error(
                    "E030",
                    span,
                    format!("`{source}` is kept by the engine, so it can't be set"),
                    "use `refresh()` to fetch, or `expire()` to count it as old",
                );
                return false;
            }
            if file == Some(self.home()) {
                return true;
            }
            let from = file.map(|file| self.files[file].name.clone());
            let fix = from.map_or(String::new(), |from| {
                format!("write a `pub fn` in `{from}.drip` that does it, and call that")
            });
            self.error(
                "E031",
                span,
                format!("`{source}` belongs to another file, so only that file can change it"),
                fix,
            );
            return false;
        }
        let DeclKind::Record { fields, key, .. } = &self.decls[id].kind else {
            return true;
        };
        let (name, key, place) = (fields[at].name.clone(), *key == Some(at), fields[at].span);
        let (file, shown) = (self.decls[id].file, self.path_of(id));
        if !self.is_here(file) {
            if file == self.language {
                self.error(
                    "E032",
                    span,
                    format!("The engine sets `{name}` of `{shown}`"),
                    "",
                );
                return false;
            }
            let from = self.files[file].name.clone();
            let functions = self.functions_for(id, file);
            let whole = self.source(of.span).to_string();
            let fix = if functions.is_empty() {
                format!("write a `pub fn` in `{from}.drip` that does it, and call that")
            } else {
                let calls: Vec<String> = functions
                    .iter()
                    .take(3)
                    .map(|name| format!("{from}.{name}({whole})"))
                    .collect();
                format!(
                    "call one of its functions, such as {}",
                    super::all_of(&calls)
                )
            };
            self.error(
                "E032",
                span,
                format!("Only `{from}.drip` can set the fields of `{shown}`"),
                fix,
            )
            .note(file, place, format!("`{name}` is declared here"));
            return false;
        }
        if self.is_value(id) {
            self.error(
                "E037",
                span,
                format!("`{shown}` is a value type, so its fields can't be set"),
                format!("make a changed copy: `{shown} {{ ..old, {name}: .. }}`"),
            )
            .note(file, place, format!("`{name}` is declared here"));
            return false;
        }
        if self.rules.contains_key(&id) {
            self.error(
                "E036",
                span,
                format!("`{shown}` has rules, so its fields can't be set"),
                format!(
                    "make another record, which looks at them: `{shown} {{ ..old, {name}: .. }}`"
                ),
            );
            return false;
        }
        if key {
            self.error(
                "E033",
                span,
                format!("`{name}` is the `key` of `{shown}`, so it can't change"),
                format!("make another record: `{shown} {{ ..old, {name}: .. }}`"),
            );
            return false;
        }
        true
    }

    /// The `pub fn` of a file that take one of its records.
    fn functions_for(&self, id: Id, file: usize) -> Vec<String> {
        let mut names: Vec<String> = self.own[file]
            .iter()
            .filter(|(_, f)| self.decls[**f].public)
            .filter_map(|(name, f)| match &self.decls[*f].kind {
                DeclKind::Fn(function) => match function.inputs.first().map(|input| &input.ty) {
                    Some(Type::Named(of, _))
                        if *of == id
                            && function.inputs.len() == 1
                            && function.result == Type::Nil =>
                    {
                        Some(name.to_string())
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        names.sort();
        names
    }

    // Events.

    /// The event, the names of what it gives, and the block.
    fn on(&mut self, it: &'a tree::On) -> (Event, Vec<LocalId>, Block) {
        let (event, gives) = self.event(&it.event);
        let drawing = std::mem::replace(&mut self.ctx.drawing, false);
        let (visible, there) = (self.ctx.visible.len(), self.ctx.there.len());
        let result = self.ctx.result.replace(Type::Nil);
        let on_change = matches!(&event, Event::Value(Expr { kind: ExprKind::Call(Call { to: Target::Decl(id), .. }), .. }) if *id == self.known.change);
        (self.ctx.event, self.ctx.on_change) = (true, on_change);
        self.ctx.depth += 1;
        let mut names = vec![];
        if let Some(name) = it.body.names.first() {
            let extra = it.body.names.len() > 1 || gives == Type::Nil;
            if extra {
                let source = self.source(it.event.span).to_string();
                let what = if gives == Type::Nil {
                    "nothing"
                } else {
                    "one value"
                };
                self.error(
                    "E020",
                    name.span,
                    format!(
                        "`{source}` gives {what}, but this block names {}",
                        it.body.names.len()
                    ),
                    if gives == Type::Nil {
                        "leave out the names and the `=>`"
                    } else {
                        "write one name"
                    },
                );
            }
            for name in &it.body.names {
                let ty = if extra { Type::Wrong } else { gives.clone() };
                names.extend(self.add_local(name, ty, LocalKind::Input));
            }
        }
        let body = self.block(&it.body);
        self.ctx.depth -= 1;
        (self.ctx.event, self.ctx.on_change) = (false, false);
        self.ctx.result = result;
        self.ctx.visible.truncate(visible);
        self.ctx.there.truncate(there);
        self.ctx.drawing = drawing;
        (event, names, body)
    }

    pub(super) fn event(&mut self, tree: &'a tree::Expr) -> (Event, Type) {
        let nothing = |c: &Self| (Event::Value(wrong(tree.span)), c.known(&Type::Wrong));
        if let Tree::Name(name) = &tree.kind
            && let "open" | "back" = &**name
        {
            let back = name == "back";
            self.mark(tree.span, || {
                Means::Word(if back { ON_BACK } else { ON_OPEN })
            });
            let event = if back { Event::Back } else { Event::Open };
            return (event, Type::Nil);
        }
        if let Tree::Member { of, name } = &tree.kind
            && let Some(super::values::Head::Decl(id)) = self.head(of)
            && matches!(self.nodes[id], Node::Effect(_))
        {
            let Some(at) = self.effect_part(id, name) else {
                return nothing(self);
            };
            let DeclKind::Effect { calls, .. } = &self.decls[id].kind else {
                return nothing(self);
            };
            if let EffectKind::Event(ty) = &calls[at].kind {
                return (Event::Effect(id, at), ty.clone());
            }
            let source = self.source(tree.span);
            self.error(
                "E075",
                tree.span,
                format!("`{source}` is a function, not an event"),
                format!("call it: `{source}(..)`"),
            );
            return nothing(self);
        }
        // `on drag.end` and `on courses.changed` have no brackets.
        let value = match &tree.kind {
            Tree::Member { of, name } => {
                let before = self.ctx.listening;
                self.ctx.listening = name.text == "changed";
                let of = self.plain(of, None);
                self.ctx.listening = before;
                self.probe_member(name.span, &of.ty);
                self.event_of(of, name, tree.span)
            }
            _ => self.plain(tree, None),
        };
        let ty = self.known(&value.ty);
        match &ty {
            Type::Named(id, of) if *id == self.known.event => {
                let gives = of[0].clone();
                (Event::Value(value), gives)
            }
            ty if ty.is_wrong() => nothing(self),
            _ => {
                let source = self.source(tree.span);
                self.error(
                    "E075",
                    tree.span,
                    format!("`{source}` isn't an event"),
                    format!("to do something when it changes, write `on change({source}) {{ }}`"),
                );
                nothing(self)
            }
        }
    }

    fn event_of(&mut self, of: Expr, name: &'a tree::Name, span: Span) -> Expr {
        let ty = self.known(&of.ty);
        if ty.is_wrong() {
            return wrong(span);
        }
        let found = self.methods.get(&*name.text).and_then(|ids| {
            ids.iter().copied().find(|&id| match &self.decls[id].kind {
                DeclKind::Fn(function) => {
                    matches!(&function.result, Type::Named(id, _) if *id == self.known.event)
                        && self.same_head(&function.inputs[0].ty, ty.open().0)
                }
                _ => false,
            })
        });
        let Some(id) = found else {
            return self.member_of(of, name, span);
        };
        self.mark(name.span, || Means::Decl(id));
        let DeclKind::Fn(function) = &self.decls[id].kind else {
            return wrong(span);
        };
        let (input, result) = (function.inputs[0].ty.clone(), function.result.clone());
        let opens = self.open_for(id);
        self.learn(&input.fill(id, &opens), &ty);
        // A new answer is compared with the old one by `key`.
        if let Some(Type::Open(_)) = opens.first() {
            let item = self.known(&opens[0]);
            if !item.is_wrong() && self.key_of(&item).is_none() {
                let shown = self.show(&item);
                let fix = self.key_fix(&item, "the field that says which one it is");
                self.error(
                    "E073",
                    span,
                    format!(
                        "`{}` tells records apart by their `key`, and {} has none",
                        name.text,
                        a(&shown)
                    ),
                    fix,
                );
                return wrong(span);
            }
        }
        let result = self.known(&result.fill(id, &opens));
        let call = Call {
            to: Target::Decl(id),
            inputs: vec![Some(of)],
            names: vec![],
            of: opens.iter().map(|ty| self.known(ty)).collect(),
            scope: None,
            looks: vec![],
            look: None,
            shared: None,
            mark: None,
            above_flights: None,
            does: Does::default(),
        };
        expr(ExprKind::Call(call), result, span)
    }
}

/// The value inside a `T!` or a `T?`.
pub(super) fn inside(ty: &Type) -> Type {
    match ty {
        Type::OrError(of, _) | Type::Maybe(of) => (**of).clone(),
        Type::Private(of) => match &**of {
            Type::Maybe(of) => Type::private((**of).clone()),
            _ => ty.clone(),
        },
        ty => ty.clone(),
    }
}

/// Whether a statement had a mistake, so that nothing follows from what it seems to do.
fn any_wrong(block: &Block) -> bool {
    block
        .statements
        .iter()
        .any(|statement| match &statement.kind {
            StmtKind::Expr { value, .. } => matches!(value.kind, ExprKind::Wrong),
            _ => false,
        })
}
