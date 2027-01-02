//! Calls: which declaration is meant, and which value goes to which input.

use super::marks::{
    ABOVE_FLIGHTS, ANSWER, BACK, CALLS, CLOSE, CURRENT, FORGET, HAPPEN, MARK, Means, OPEN, SHADER,
    SHARED,
};
use super::names::Found;
use super::values::{Head, OF_THEME, Role, a, capital, expr, wrong};
use super::{Checker, Node, all_of, closest, count};
use crate::error::Span;
use crate::tree::{self, ExprKind as Tree};
use crate::typed::*;
use std::rc::Rc;

/// Something that can be called.
struct Sig {
    /// Its name, for messages.
    shown: String,
    /// The declaration with the `T`s.
    owner: Option<Id>,
    /// What has the inputs.
    of: Of,
    /// A view can also get looks.
    view: Option<Id>,
    inputs: Rc<[Input]>,
    result: Type,
}

/// Where the inputs of a call are written.
#[derive(Clone, Copy)]
enum Of {
    Decl(Id),
    /// A part of an effect.
    Part(Id, usize),
    /// The inputs of a source inside a view.
    Local,
    /// They have no names.
    Value,
}

/// What a call was given, in the order of the inputs.
struct Given {
    inputs: Vec<Option<Expr>>,
    names: Vec<String>,
    of: Vec<Type>,
    result: Type,
    looks: Vec<(usize, Expr)>,
    look: Option<Box<Expr>>,
    shared: Option<Box<Expr>>,
    mark: Option<Box<Expr>>,
    above_flights: Option<Box<Expr>>,
}

#[derive(Clone, Copy)]
enum Arg<'a> {
    Tree(&'a tree::Expr),
    Block(&'a tree::Block),
}

fn svg_error_span(source: &str, literal: Span, byte_from: usize, byte_to: usize) -> Span {
    let Some(inside) = source
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
    else {
        return literal;
    };
    let bytes = inside.as_bytes();
    let mut raw_at = 0usize;
    let mut decoded_at = 0usize;
    let mut start_raw = None;
    let mut end_raw = None;

    while raw_at < bytes.len() {
        let (raw_len, decoded_len) = if bytes[raw_at] == b'\\' && raw_at + 1 < bytes.len() {
            if bytes[raw_at + 1] == b'u' && raw_at + 2 < bytes.len() && bytes[raw_at + 2] == b'{' {
                if let Some(close_at) = inside[raw_at + 3..].find('}') {
                    let hex = &inside[raw_at + 3..raw_at + 3 + close_at];
                    let letter = u32::from_str_radix(hex, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .unwrap_or('\u{FFFD}');
                    (3 + close_at + 1, letter.len_utf8())
                } else {
                    (2, 1)
                }
            } else {
                (2, 1)
            }
        } else {
            let letter = inside[raw_at..].chars().next().unwrap_or(' ');
            let size = letter.len_utf8();
            (size, size)
        };
        if start_raw.is_none() && byte_from < decoded_at + decoded_len {
            start_raw = Some(raw_at);
        }
        raw_at += raw_len;
        decoded_at += decoded_len;
        if start_raw.is_some() && end_raw.is_none() && decoded_at >= byte_to {
            end_raw = Some(raw_at);
        }
    }

    if let Some(start) = start_raw {
        let end = end_raw.unwrap_or(bytes.len()).max(start + 1);
        Span {
            start: literal.start + 1 + start,
            end: (literal.start + 1 + end).min(literal.end),
        }
    } else {
        // Error is at the end of the text: highlight the closing quote.
        Span {
            start: literal.end.saturating_sub(1).max(literal.start),
            end: literal.end,
        }
    }
}

fn call(to: Target, given: Given, scope: Option<Box<Expr>>, span: Span) -> Expr {
    let fails = matches!(given.result, Type::OrError(..));
    let call = Call {
        to,
        inputs: given.inputs,
        names: given.names,
        of: given.of,
        scope,
        looks: given.looks,
        look: given.look,
        shared: given.shared,
        mark: given.mark,
        above_flights: given.above_flights,
        does: Does {
            fails,
            ..Does::default()
        },
    };
    expr(ExprKind::Call(call), given.result, span)
}

fn simple(result: Type, inputs: Vec<Option<Expr>>) -> Given {
    Given {
        inputs,
        names: vec![],
        of: vec![],
        result,
        looks: vec![],
        look: None,
        shared: None,
        mark: None,
        above_flights: None,
    }
}

impl<'a> Checker<'a> {
    pub fn call(
        &mut self,
        of: &'a tree::Expr,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        match &of.kind {
            Tree::Dot(name) => {
                let mut want = hint.cloned();
                while let Some(Type::Maybe(of) | Type::Private(of) | Type::OrError(of, _)) = &want {
                    want = Some((**of).clone());
                }
                self.dot(name, args, want.as_ref(), span)
            }
            Tree::Name(name) => match self.find(name, of.span) {
                None if name == "back" => {
                    self.mark(of.span, || Means::Word(BACK));
                    self.back(args, span)
                }
                None if name == "answer" => {
                    self.mark(of.span, || Means::Word(ANSWER));
                    self.answer(args, span)
                }
                None if name == "calls" => {
                    self.mark(of.span, || Means::Word(CALLS));
                    self.calls(args, span)
                }
                None if name == "happen" => {
                    self.mark(of.span, || Means::Word(HAPPEN));
                    self.happen(args, span)
                }
                None if name == "shader" => {
                    self.mark(of.span, || Means::Word(SHADER));
                    self.shader_call(args, block, span)
                }
                None if name == "together" => {
                    self.error(
                        "E015",
                        span,
                        "`together` gives several values, so each needs a name",
                        "write `let a, b = together(f(), g()) else err { }`",
                    );
                    wrong(span)
                }
                Some(Found::Decl(id)) => {
                    if id == self.known.own_event && !self.ctx.test {
                        self.error(
                            "E081",
                            span,
                            "`event` works only in a `test`",
                            "call the function as it is. A tap and an `on` are events already",
                        );
                    }
                    if (id == self.known.earlier || id == self.known.older) && !self.ctx.test {
                        let message = format!("`{name}` works only in a `test`");
                        let fix = "to take a value along to a new name, write `saved new = false was old`";
                        self.error("E081", span, message, fix);
                    }
                    let until =
                        |arg: &tree::Arg| arg.name.as_ref().is_some_and(|it| it.text == "until");
                    let id = if id == self.known.wait && args.first().is_some_and(until) {
                        self.known.wait_until
                    } else {
                        id
                    };
                    self.call_decl(id, None, None, args, block, hint, span, of.span)
                }
                Some(Found::Local(id)) => {
                    let value = self.local(id, of.span);
                    self.call_value(value, args, block, span)
                }
                _ => {
                    let missing = self.missing.len();
                    let value = self.infer(of, None);
                    // A name that is missing has its error, and the values may hold others.
                    if missing != self.missing.len() || value.ty.is_wrong() {
                        self.look_at(args, block);
                    }
                    wrong(span)
                }
            },
            Tree::Member { of: left, name }
                if let Tree::Name(file) = &left.kind
                    && let Some(id) = self.seen_type(file, &name.text) =>
            {
                self.call_decl(id, None, None, args, block, hint, span, of.span)
            }
            Tree::Member { of: left, name } => match self.head(left) {
                Some(Head::File(file)) => match self.find_in(file, &name.text, name.span) {
                    Some(id) => self.call_decl(id, None, None, args, block, hint, span, of.span),
                    None => {
                        self.look_at(args, block);
                        wrong(span)
                    }
                },
                Some(Head::Decl(id)) => self.call_static(id, name, args, block, hint, span),
                None if name.text == "follow" && self.is_event(left) => {
                    self.follows_event(left, args, span)
                }
                None => {
                    let value = self.plain(left, None);
                    self.probe_member(name.span, &value.ty);
                    self.method(value, name, args, block, hint, span)
                }
            },
            _ => {
                let value = self.plain(of, None);
                self.call_value(value, args, block, span)
            }
        }
    }

    /// Checks values that have nowhere to go, for mistakes of their own.
    fn look_at(&mut self, args: &'a [tree::Arg], block: Option<&'a tree::Block>) {
        for arg in args {
            // Without the call nothing says what a small function or a dot is for.
            if !matches!(
                arg.value.kind,
                Tree::Small { .. } | Tree::Dot(_) | Tree::List(_)
            ) {
                self.infer(&arg.value, Some(&Type::Wrong));
            }
        }
        if let Some(block) = block {
            let inputs = vec![Type::Wrong; block.names.len()];
            let drawing = self.ctx.drawing;
            let result = if drawing { Type::Wrong } else { Type::Nil };
            self.block_function(block, &inputs, &result, block.span);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_decl(
        &mut self,
        id: Id,
        scope: Option<Box<Expr>>,
        // The value before the dot, as the first input.
        me: Option<Expr>,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        hint: Option<&Type>,
        span: Span,
        name: Span,
    ) -> Expr {
        let shown = if id == self.known.wait_until {
            "wait".into()
        } else {
            self.path_of(id)
        };
        match self.nodes[id] {
            Node::Fn(_) | Node::View(_) | Node::Behavior(_) | Node::Screen(_) => {
                let (DeclKind::Fn(function)
                | DeclKind::View(function)
                | DeclKind::Behavior(function)
                | DeclKind::Screen(function)) = &self.decls[id].kind
                else {
                    return wrong(span);
                };
                let screen = matches!(self.nodes[id], Node::Screen(_));
                let result = if screen {
                    Type::named(self.known.screen, std::slice::from_ref(&function.result))
                } else {
                    function.result.clone()
                };
                let view = if matches!(self.nodes[id], Node::View(_)) {
                    Some(id)
                } else if self.decls[id].file == self.language && self.decls[id].name == "measure" {
                    Some(self.known.text_view)
                } else {
                    None
                };
                let sig = Sig {
                    shown,
                    owner: Some(id),
                    of: Of::Decl(id),
                    view,
                    inputs: function.inputs.clone(),
                    result,
                };
                if id == self.known.with_alpha && me.is_none() && block.is_none() && args.len() == 2
                {
                    let split = match (
                        args[0].name.as_ref().map(|n| n.text.as_str()),
                        args[1].name.as_ref().map(|n| n.text.as_str()),
                    ) {
                        (None | Some("color"), Some("a") | None) => Some((&args[0], &args[1..])),
                        (Some("a"), Some("color")) => Some((&args[1], &args[..1])),
                        _ => None,
                    };
                    if let Some((color_arg, rest)) = split {
                        let color_ty = Type::named(self.known.color, &[]);
                        let rgb_ty = Type::named(self.known.rgb, &[]);
                        let before = self.errors.len();
                        let first = self.infer(&color_arg.value, Some(&color_ty));
                        let first = Expr {
                            ty: self.known(&first.ty),
                            ..first
                        };
                        if first.ty == rgb_ty
                            && let Some(rgb_id) = self.methods.get("with_alpha").and_then(|ids| {
                                ids.iter().copied().find(|&m| match &self.decls[m].kind {
                                    DeclKind::Fn(f) => {
                                        f.inputs.first().is_some_and(|i| i.ty == rgb_ty)
                                    }
                                    _ => false,
                                })
                            })
                        {
                            return self.call_decl(
                                rgb_id,
                                scope,
                                Some(first),
                                rest,
                                None,
                                hint,
                                span,
                                name,
                            );
                        }
                        let fitted = self.fit(first, &color_ty, Role::Input("color", "with_alpha"));
                        if let Some(arg_name) = &color_arg.name {
                            self.repair_both(before, arg_name, &color_arg.value);
                        }
                        let given = self.apply(&sig, Some(fitted), rest, None, hint, span);
                        return call(Target::Decl(id), given, scope, span);
                    }
                }
                let given = self.apply(&sig, me, args, block, hint, span);
                if id == self.known.list_view {
                    self.rows_need_keys(&given);
                }
                if id == self.known.connected && self.ctx.fetch != Some(span) {
                    self.error(
                        "E089",
                        span,
                        "`connected` is only for the whole right side of a source",
                        "write `source posts: [Post] = connected { to => follow(to) }`",
                    );
                }
                let mut given = given;
                if self.maker_of(id).is_some() && self.takes_private(id, &given.of) {
                    given.result = private_result(given.result);
                }
                if id == self.known.tr {
                    self.tr(&given.inputs, span);
                    // What is private stays so.
                    let words = given.inputs.first().and_then(Option::as_ref);
                    if words.is_some_and(is_secret) {
                        given.result = Type::private(Type::Text);
                    }
                }
                self.known_colors(id, &given.inputs);
                if id == self.known.spring {
                    self.check_spring(&given.inputs);
                }
                if id == self.known.svg_path {
                    self.check_svg_path(&mut given);
                }
                self.fills |= id == self.known.fill_language;
                self.stills |= id == self.known.still || id == self.known.capture;
                if [self.known.use_language, self.known.fill_language].contains(&id)
                    && let Some(Some(to)) = given.inputs.first()
                    && let Some(name) = written(to)
                {
                    self.picks.push((self.ctx.file, to.span, name.into()));
                }
                call(Target::Decl(id), given, scope, span)
            }
            Node::New(_) => {
                let of = self.inside.get(&id).cloned().unwrap_or(Type::Wrong);
                let [arg] = args else {
                    self.error(
                        "E020",
                        span,
                        format!(
                            "`{shown}` is made from one value, but there {} {}",
                            if args.len() == 1 { "is" } else { "are" },
                            args.len()
                        ),
                        format!("write `{shown}(..)` with {}", a(&self.show(&of))),
                    );
                    return wrong(span);
                };
                let value = self.value(&arg.value, &of, Role::Input("", &shown));
                let ty = Type::named(id, &[]);
                let ty = if value.ty.open().1 || of.open().1 {
                    Type::private(ty)
                } else {
                    ty
                };
                expr(ExprKind::New(Box::new(value)), ty, span)
            }
            Node::Source(_) => {
                let ty = self.value_type(id);
                let DeclKind::Source { inputs, .. } = &self.decls[id].kind else {
                    return wrong(span);
                };
                let sig = Sig {
                    shown: shown.clone(),
                    owner: None,
                    of: Of::Decl(id),
                    view: None,
                    inputs: inputs.clone(),
                    result: Type::named(self.known.source, &[ty]),
                };
                if sig.inputs.is_empty() {
                    self.not_called(
                        &shown,
                        "a source",
                        Span {
                            start: name.end,
                            end: span.end,
                        },
                    );
                    return wrong(span);
                }
                let given = self.apply(&sig, None, args, block, hint, span);
                let kind = ExprKind::Source {
                    of: id,
                    scope,
                    inputs: given.inputs,
                };
                expr(kind, given.result, span)
            }
            Node::Record(it) => {
                let named = args.iter().all(|arg| arg.name.is_some()) && block.is_none();
                let source = self.source(span);
                // `Item(id:)` is `Item { id }`.
                let short = args
                    .iter()
                    .filter_map(|arg| arg.name.as_ref().filter(|it| it.is_all(&arg.value)));
                let text = self.texts[self.ctx.file];
                let colons: Vec<Span> = short
                    .filter_map(|name| Some(name.span.end + text[name.span.end..].find(':')?))
                    .map(|start| Span {
                        start,
                        end: start + 1,
                    })
                    .collect();
                // Values without a name are meant for the fields in their order.
                let fields = match &it.kind {
                    tree::TypeKind::Record(fields) => &fields[..],
                    _ => &[],
                };
                let mut given = vec![];
                for (at, arg) in args.iter().enumerate() {
                    let name = arg.name.as_ref().or(fields.get(at).map(|it| &it.name));
                    let value = self.source(arg.value.span);
                    if let Some(name) = name.filter(|_| !value.contains('\n')) {
                        given.push(match value == name.text {
                            true => value.to_string(),
                            false => format!("{}: {value}", name.text),
                        });
                    }
                }
                let unknown = args.iter().filter_map(|arg| arg.name.as_ref()).any(|name| {
                    let known = |field: &tree::Field| field.name.text == name.text;
                    !fields.iter().any(known)
                });
                let fix = if unknown {
                    let all = fields.iter().map(|it| format!("{}: ..", it.name.text));
                    let all = all.collect::<Vec<_>>().join(", ");
                    format!("write `{shown} {{ {all} }}`. Those are its fields")
                } else if given.is_empty() || given.len() < args.len() {
                    format!("write `{shown} {{ .. }}`")
                } else {
                    format!("write `{shown} {{ {} }}`", given.join(", "))
                };
                let error = self.error(
                    "E021",
                    span,
                    format!("A record is made with braces, not with `{shown}( )`"),
                    fix,
                );
                if named && !unknown && !it.name.text.is_empty() && source.ends_with(')') {
                    let open = Span {
                        start: name.end,
                        end: name.end + 1,
                    };
                    if args.is_empty() {
                        error.edit(
                            Span {
                                start: name.end,
                                end: span.end,
                            },
                            " { }",
                        );
                    } else {
                        error.edit(open, " { ").edit(
                            Span {
                                start: span.end - 1,
                                end: span.end,
                            },
                            " }",
                        );
                        for colon in colons {
                            error.edit(colon, "");
                        }
                    }
                }
                self.look_at(args, block);
                wrong(span)
            }
            Node::Let(_) | Node::State(_) => {
                let value = self.decl(id, scope, name, None);
                self.call_value(value, args, block, span)
            }
            _ => {
                let what = self.what(id);
                self.error(
                    "E008",
                    span,
                    format!("`{shown}` is {what}, so it can't be called"),
                    "",
                );
                self.look_at(args, block);
                wrong(span)
            }
        }
    }

    /// What writes the body of a function that is `made by` it.
    pub fn maker_of(&self, id: Id) -> Option<&'a tree::Name> {
        match self.nodes[id] {
            Node::Fn(it) => it.maker.as_ref(),
            _ => None,
        }
    }

    /// The functions that were made for this one, each for other types.
    pub fn made_from(&self, id: Id) -> Vec<Id> {
        let decl = &self.decls[id];
        if self.maker_of(id).is_none() {
            return vec![];
        }
        let before = self.given();
        let own = self
            .written
            .iter()
            .enumerate()
            .filter(|(_, it)| it.home == Some(decl.file) && it.of == decl.name);
        own.filter_map(|(at, _)| self.own[before + at].get(&*decl.name).copied())
            .collect()
    }

    /// Whether something in the inputs of a function that is made can be private. Then what it gives is private too: its result
    /// says nothing about the type that it gets. Of a `T` nobody knows it.
    fn takes_private(&self, id: Id, of: &[Type]) -> bool {
        let DeclKind::Fn(function) = &self.decls[id].kind else {
            return false;
        };
        if function.tells_private() {
            return false;
        }
        function.inputs.iter().any(|input| {
            let ty = input.ty.fill(id, of);
            ty.any(&mut |ty| matches!(ty, Type::Generic(..))) || self.private_part(&ty).is_some()
        })
    }

    fn not_called(&mut self, shown: &str, what: &str, brackets: Span) {
        let empty = self.source(brackets).trim() == "()";
        let error = self.error(
            "E008",
            brackets,
            format!("`{shown}` is {what}, so it can't be called"),
            format!("write only `{shown}`"),
        );
        if empty {
            error.edit(brackets, "");
        }
    }

    /// Calls a value that holds a function, such as an input.
    fn call_value(
        &mut self,
        value: Expr,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        span: Span,
    ) -> Expr {
        let source = self.source(value.span).to_string();
        let ty = self.known(&value.ty);
        match &ty {
            Type::Fn(inputs, result) => {
                let sig = Sig {
                    shown: source,
                    owner: None,
                    of: Of::Value,
                    view: None,
                    inputs: inputs.iter().map(|ty| unnamed(ty.clone())).collect(),
                    result: (**result).clone(),
                };
                let given = self.apply(&sig, None, args, block, None, span);
                call(Target::Value(Box::new(value)), given, None, span)
            }
            // `body()` draws the views that were passed in.
            Type::View => {
                if !args.is_empty() || block.is_some() {
                    self.error(
                        "E020",
                        span,
                        format!("`{source}` takes no inputs"),
                        format!("write `{source}()`"),
                    );
                }
                call(
                    Target::Value(Box::new(value)),
                    simple(Type::View, vec![]),
                    None,
                    span,
                )
            }
            ty if ty.is_wrong() => {
                self.look_at(args, block);
                wrong(span)
            }
            Type::Named(id, _) if *id == self.known.source => {
                let ExprKind::LocalSource { of, .. } = value.kind else {
                    let brackets = Span {
                        start: value.span.end,
                        end: span.end,
                    };
                    self.not_called(&source, "a source", brackets);
                    return wrong(span);
                };
                let inputs = self.local_source_inputs(of);
                if inputs.is_empty() {
                    let brackets = Span {
                        start: value.span.end,
                        end: span.end,
                    };
                    self.not_called(&source, "a source", brackets);
                    return wrong(span);
                }
                let sig = Sig {
                    shown: source,
                    owner: None,
                    of: Of::Local,
                    view: None,
                    inputs,
                    result: ty.clone(),
                };
                let given = self.apply(&sig, None, args, block, None, span);
                let kind = ExprKind::LocalSource {
                    of,
                    inputs: given.inputs,
                };
                expr(kind, given.result, span)
            }
            _ => {
                let shown = self.show(&ty);
                let brackets = Span {
                    start: value.span.end,
                    end: span.end,
                };
                let what = a(&shown);
                self.not_called(&source, &what, brackets);
                self.look_at(args, block);
                wrong(span)
            }
        }
    }

    /// `Http.get(url)`, `Account.open(number)`, `Theme.use(Paper)` or `LoginError.Other(err)`.
    fn constant_number(&self, value: &Expr) -> Option<i64> {
        let mut expr = value;
        for _ in 0..32 {
            match expr.kind {
                ExprKind::Int(n) | ExprKind::Duration(n) => return Some(n),
                ExprKind::Decl(id, None) => {
                    let DeclKind::Let(it) = &self.decls[id].kind else {
                        return None;
                    };
                    expr = it.body.block.value.as_deref()?;
                }
                _ => return None,
            }
        }
        None
    }

    /// A number known at build time, for checking values written into `spring(..)`.
    fn constant_num(&self, value: &Expr) -> Option<f64> {
        let mut expr = value;
        for _ in 0..32 {
            match &expr.kind {
                ExprKind::Int(n) => return Some(*n as f64),
                ExprKind::Num(n) => return Some(*n),
                ExprKind::ToNum(inner) => expr = inner,
                ExprKind::Unary(tree::Unary::Minus, inner) => {
                    return self.constant_num(inner).map(|n| -n);
                }
                ExprKind::Binary(tree::Binary::Div, left, right) => {
                    return Some(self.constant_num(left)? / self.constant_num(right)?);
                }
                ExprKind::Decl(id, None) => {
                    let DeclKind::Let(it) = &self.decls[*id].kind else {
                        return None;
                    };
                    expr = it.body.block.value.as_deref()?;
                }
                _ => return None,
            }
        }
        None
    }

    /// Refuses 0, negative numbers and non-finite numbers written into `spring(..)` or `Transition.Spring(..)`.
    pub(super) fn check_spring(&mut self, inputs: &[Option<Expr>]) {
        for (at, (name, example)) in [("stiffness", "300"), ("damping", "0.8")]
            .into_iter()
            .enumerate()
        {
            let Some(Some(value)) = inputs.get(at) else {
                continue;
            };
            if self
                .constant_num(value)
                .is_some_and(|n| !(n > 0.0 && n.is_finite()))
            {
                self.error(
                    "E070",
                    value.span,
                    format!("A spring's `{name}` has to be a number above 0"),
                    format!("write a number above 0, such as `{example}`"),
                );
            }
        }
    }

    /// Parses a written-out `svg_path("...")` at build time: mistakes highlight the exact spot inside the
    /// text, and a valid literal has type `[PathStep]` directly (no `else` needed).
    fn check_svg_path(&mut self, given: &mut Given) {
        let Some(Some(arg)) = given.inputs.first() else {
            return;
        };
        let Some(words) = written(arg) else {
            return;
        };
        if let Err(err) = crate::svg_path::parse(words) {
            let at = svg_error_span(self.source(arg.span), arg.span, err.at, err.end);
            self.error(
                "E070",
                at,
                err.message,
                "write SVG path commands such as `\"M4 4h16v16z\"`",
            );
        }
        given.result = Type::List(Rc::new(Type::named(self.known.path_step, &[])));
    }

    fn call_static(
        &mut self,
        id: Id,
        name: &'a tree::Name,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        self.probe_static(name.span, id);
        if let Some(own) = self.belongs_to(id, &name.text) {
            self.mark(name.span, || Means::Decl(own));
            return self.call_decl(own, None, None, args, block, hint, span, name.span);
        }
        let shown = self.path_of(id);
        match self.nodes[id] {
            Node::Effect(_) => {
                let Some(at) = self.effect_part(id, name) else {
                    self.look_at(args, block);
                    return wrong(span);
                };
                let DeclKind::Effect { calls, .. } = &self.decls[id].kind else {
                    return wrong(span);
                };
                let EffectKind::Call { inputs, result, .. } = &calls[at].kind else {
                    self.error(
                        "E075",
                        span,
                        format!("`{shown}.{}` is an event, so it can't be called", name.text),
                        format!("write `on {shown}.{} {{ }}`", name.text),
                    );
                    return wrong(span);
                };
                let sig = Sig {
                    shown: format!("{shown}.{}", name.text),
                    owner: opens(inputs).then_some(id),
                    of: Of::Part(id, at),
                    view: None,
                    inputs: inputs.clone(),
                    result: result.clone(),
                };
                self.effect_needed(id, span);
                let of_effect = self.decls[id].file == self.language
                    && self.decls[id].name == "Permission"
                    && self.ctx.file != self.language;
                if let ([_], true) = (&*sig.inputs, of_effect) {
                    return self.about_permission(Target::Effect(id, at), &sig, args, block, span);
                }
                let given = self.apply(&sig, None, args, block, hint, span);
                if self.decls[id].file == self.language
                    && self.decls[id].name == "Memory"
                    && let Some(Some(value)) = given.inputs.first()
                {
                    let limit = name.text == "limit";
                    let (low, high) = if limit {
                        (32 << 20, self.settings.memory as i64)
                    } else {
                        (1, 99)
                    };
                    let raw = self.source(value.span);
                    let written_int = matches!(value.kind, ExprKind::Int(_))
                        && raw.bytes().next().is_some_and(|b| b.is_ascii_digit());
                    let wrong = written_int
                        && if limit {
                            raw.ends_with('%')
                        } else {
                            raw.ends_with("MB") || raw.ends_with("KB")
                        };
                    if wrong
                        || self
                            .constant_number(value)
                            .is_some_and(|n| n < low || n > high)
                    {
                        let fix = if limit {
                            format!("choose 32 MB to {} KB", high / 1024)
                        } else {
                            "choose 1% to 99%".into()
                        };
                        self.error(
                            "E097",
                            value.span,
                            format!("Wrong setting for `Memory.{}`", name.text),
                            fix,
                        );
                    }
                }
                for (input, value) in sig.inputs.iter().zip(&given.inputs) {
                    let Some(value) = value else { continue };
                    let Some(setting) = self
                        .plugin_settings
                        .iter()
                        .find(|s| s.file == self.decls[id].file && s.inputs.contains(&input.span))
                    else {
                        continue;
                    };
                    if self.plugin_settings.iter().any(|s| {
                        s.file == setting.file && s.ceiling.as_deref() == Some(&setting.name)
                    }) {
                        self.error(
                            "E097",
                            value.span,
                            format!(
                                "Only app.drip sets `{}`, the ceiling of another setting",
                                setting.name
                            ),
                            "leave this input out",
                        );
                        continue;
                    }
                    let Some((low, high)) = setting.bounds else {
                        continue;
                    };
                    let n = if setting.ty == "text" {
                        written(value).map(|s| s.chars().count() as i64)
                    } else {
                        self.constant_number(value)
                    };
                    let raw = self.source(value.span);
                    let written_int = matches!(value.kind, ExprKind::Int(_))
                        && raw.bytes().next().is_some_and(|b| b.is_ascii_digit());
                    let wrong_unit = written_int
                        && (raw.ends_with('%')
                            || setting.ty != "size"
                                && (raw.ends_with("MB") || raw.ends_with("KB")));
                    if wrong_unit || n.is_some_and(|n| n < low || n > high) {
                        self.error(
                            "E097",
                            value.span,
                            format!("Invalid setting `{}`", setting.name),
                            format!("choose {}", setting.range()),
                        );
                    }
                }
                call(Target::Effect(id, at), given, None, span)
            }
            Node::Scope(_) => self.scope_call(id, name, args, block, span),
            Node::Enum(it) if it.generics.is_empty() => {
                let value = self.dot(name, args, Some(&Type::named(id, &[])), span);
                Expr { span, ..value }
            }
            // `Theme.use(Paper)`: the first input is the one before the dot.
            Node::Record(_) | Node::New(_) => {
                let own = Type::named(id, &self.open_for(id));
                let found = self.methods.get(&*name.text).and_then(|ids| {
                    ids.iter().copied().find(|&method| {
                        matches!(&self.decls[method].kind, DeclKind::Fn(f) if self.same_head(&f.inputs[0].ty, &own))
                    })
                });
                match found {
                    Some(method) if self.decls[method].file == self.language => {
                        self.mark(name.span, || Means::Decl(method));
                        self.call_decl(method, None, None, args, block, hint, span, name.span)
                    }
                    _ => {
                        self.error(
                            "E008",
                            name.span,
                            format!("`{shown}` has no function `{}`", name.text),
                            "",
                        );
                        self.look_at(args, block);
                        wrong(span)
                    }
                }
            }
            _ => {
                self.error(
                    "E008",
                    name.span,
                    format!("`{shown}` has no function `{}`", name.text),
                    "",
                );
                self.look_at(args, block);
                wrong(span)
            }
        }
    }

    /// Reports an effect that takes inputs, such as an address, when the file doesn't say which.
    pub fn effect_needed(&mut self, id: Id, span: Span) {
        let file = self.home();
        let DeclKind::Effect { inputs, .. } = &self.decls[id].kind else {
            return;
        };
        // A call of Android counts by the names in its texts, which can come from another file.
        let of_android = inputs.first().is_some_and(|it| it.name == super::PART);
        if inputs.is_empty() || of_android || self.needed.contains(&(file, id)) {
            return;
        }
        let shown = self.path_of(id);
        let inputs: Vec<String> = inputs
            .iter()
            .map(|input| format!("{}: ..", input.name))
            .collect();
        self.needed.insert((file, id));
        self.error(
            "E080",
            span,
            format!("This file doesn't say that it needs `{shown}`"),
            format!(
                "write `needs {shown}({})` at the top of the file",
                inputs.join(", ")
            ),
        );
    }

    fn scope_call(
        &mut self,
        id: Id,
        name: &'a tree::Name,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        span: Span,
    ) -> Expr {
        let shown = self.path_of(id);
        let DeclKind::Scope { inputs, .. } = &self.decls[id].kind else {
            return wrong(span);
        };
        let inputs = inputs.clone();
        if self.ctx.listening
            && let Some(found) = self.scope_source(id, name)
        {
            let before = self.ctx.listening;
            self.ctx.listening = false;
            let result = match found {
                Some(source) => {
                    self.call_decl(source, None, None, args, block, None, span, name.span)
                }
                None => {
                    self.look_at(args, block);
                    wrong(span)
                }
            };
            self.ctx.listening = before;
            return result;
        }
        let (kind, result) = match name.text.as_str() {
            "open" => (ScopeCall::Open, Type::named(id, &[])),
            "close" => (ScopeCall::Close, Type::Nil),
            "forget" => (ScopeCall::Forget, Type::Nil),
            "current" => {
                self.mark(name.span, || Means::Word(CURRENT));
                let brackets = Span {
                    start: name.span.end,
                    end: span.end,
                };
                self.not_called(&format!("{shown}.current"), "a value", brackets);
                return wrong(span);
            }
            text => {
                let known = ["open", "close", "forget", "current"];
                let fix = match closest(text, known) {
                    Some(close) => format!("write `{shown}.{close}`"),
                    None => format!("it has {}", all_of(&known.map(String::from))),
                };
                self.error(
                    "E008",
                    name.span,
                    format!("The scope `{shown}` has no `{text}`"),
                    fix,
                );
                self.look_at(args, block);
                return wrong(span);
            }
        };
        self.mark(name.span, || {
            Means::Word(match kind {
                ScopeCall::Open => OPEN,
                ScopeCall::Close => CLOSE,
                ScopeCall::Forget => FORGET,
            })
        });
        let sig = Sig {
            shown: format!("{shown}.{}", name.text),
            owner: None,
            of: Of::Decl(id),
            view: None,
            inputs: if kind == ScopeCall::Close {
                Rc::new([])
            } else {
                inputs
            },
            result,
        };
        let filled = if kind == ScopeCall::Open { None } else { block };
        let mut given = self.apply(&sig, None, args, filled, None, span);
        // `Account.open("demo") { answer(semesters, demo) }`
        if kind == ScopeCall::Open
            && let Some(block) = block
        {
            let (scope, filling) = (self.ctx.scope, self.ctx.filling);
            (self.ctx.scope, self.ctx.filling) = (Some(id), true);
            let body = self.block_function(block, &[], &Type::Nil, block.span);
            (self.ctx.scope, self.ctx.filling) = (scope, filling);
            given.inputs.push(Some(body));
        }
        call(Target::Scope(id, kind), given, None, span)
    }

    /// The inputs of `needs Http("example.com")`.
    pub fn effect_inputs(
        &mut self,
        id: Id,
        shown: &str,
        inputs: &Rc<[Input]>,
        args: &'a [tree::Arg],
        span: Span,
    ) -> Vec<Option<Expr>> {
        let (shown, inputs) = (shown.to_string(), inputs.clone());
        let sig = Sig {
            shown,
            owner: None,
            of: Of::Decl(id),
            view: None,
            inputs,
            result: Type::Nil,
        };
        self.apply(&sig, None, args, None, None, span).inputs
    }

    /// `job Refresh(every: 2h) { }`, which gives the name as the first input.
    pub fn word_call(&mut self, id: Id, it: &'a tree::Word) -> Expr {
        let name = &it.name;
        let span = Span {
            start: it.word.span.start,
            end: it.body.span.end,
        };
        let shown = self.path_of(id);
        let DeclKind::Fn(function) = &self.decls[id].kind else {
            return wrong(span);
        };
        let sig = Sig {
            shown,
            owner: Some(id),
            of: Of::Decl(id),
            view: None,
            inputs: function.inputs.clone(),
            result: function.result.clone(),
        };
        if sig
            .inputs
            .first()
            .is_none_or(|input| input.ty != Type::Text)
        {
            // It's reported where the word is declared.
            return wrong(span);
        }
        // The one that the engine tells the plugin, so that no other file has the same.
        let whole = format!("{}.{}", self.files[self.ctx.file].name, name.text);
        let text = ExprKind::Text(vec![Piece::Text(whole)]);
        let me = expr(text, Type::Text, name.span);
        let given = self.apply(&sig, Some(me), &it.inputs, Some(&it.body), None, span);
        call(Target::Decl(id), given, None, span)
    }

    // Functions with a dot.

    /// Whether a value of the type `got` can come before the dot of a function whose first input is `want`.
    pub fn same_head(&self, want: &Type, got: &Type) -> bool {
        match (want, got) {
            (Type::List(want), Type::List(got)) => match (&**want, &**got) {
                (Type::Generic(..), _) | (_, Type::Open(_)) => true,
                (want, got) => want == got.open().0,
            },
            (Type::Map(..), Type::Map(..)) => true,
            (Type::Named(a, of), Type::Named(b, of2)) => {
                // `changed` is only for a source with a list.
                a == b
                    && of.iter().zip(of2.iter()).all(|(want, got)| {
                        !matches!(want, Type::List(_)) || matches!(got, Type::List(_) | Type::Wrong)
                    })
            }
            (a, b) => a == b,
        }
    }

    fn method(
        &mut self,
        value: Expr,
        name: &'a tree::Name,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        let ty = self.known(&value.ty);
        let (inner, private) = ty.open();
        if inner.is_wrong() {
            self.look_at(args, block);
            return wrong(span);
        }
        if matches!(inner, Type::Named(id, _) if *id == self.known.sim) {
            if let Some(block) = block {
                self.look_at(&[], Some(block));
            }
            return match name.text.as_str() {
                "errors" => self.sim_errors(args, span),
                "event" => self.sim_event(args, span),
                other => {
                    self.error(
                        "E007",
                        name.span,
                        format!("`Sim` has no `{other}`"),
                        "write `s.errors(Effect.call, [..])` or `s.event(Effect.event, value)`",
                    );
                    self.look_at(args, None);
                    wrong(span)
                }
            };
        }
        // One text of all of them, which is private when they are.
        let join = name.text == "join";
        let joined = match inner {
            Type::List(item) if join && item.open().1 => Some(Type::list(item.open().0.clone())),
            _ => None,
        };
        let (inner, private) = joined.as_ref().map_or((inner, private), |ty| (ty, true));
        let here = self.after_dot(&name.text, inner);
        // A function or parameterized source in an open scope: `account.page(path)`, `account.folder("inbox")`.
        let in_scope = match inner {
            Type::Named(scope, _) if matches!(self.nodes[*scope], Node::Scope(_)) => {
                (0..self.nodes.len()).find(|&id| {
                    self.decls[id].scope == Some(*scope)
                        && self.decls[id].name == name.text
                        && matches!(self.nodes[id], Node::Fn(_) | Node::Source(_))
                        && (self.decls[id].public || self.decls[id].file == self.home())
                })
            }
            _ => None,
        };
        // A field that holds a function.
        let member = Span {
            start: value.span.start,
            end: name.span.end,
        };
        let field = match inner {
            Type::Named(id, _) if matches!(self.nodes[*id], Node::Record(_) | Node::Scope(_)) => {
                self.fields(*id).iter().any(|field| field.name == name.text)
                    || self
                        .members
                        .get(id)
                        .into_iter()
                        .flatten()
                        .any(|&m| self.decls[m].name == name.text)
            }
            _ => false,
        };
        let candidates: Vec<Id> = self
            .methods
            .get(&*name.text)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| match &self.decls[id].kind {
                DeclKind::Fn(function) => self.same_head(&function.inputs[0].ty, inner),
                _ => false,
            })
            .collect();
        let of_field = field.then(|| self.field_with_function(inner, &name.text));
        let first = match (in_scope, of_field.flatten()) {
            (Some(id), _) => Some(Some(self.decls[id].span)),
            (None, Some(span)) => Some(span),
            _ => (!candidates.is_empty()).then_some(None),
        };
        if here.len() + usize::from(first.is_some()) > 1 {
            self.two_fit(&value, name, inner, first, &here);
            self.look_at(args, block);
            return wrong(span);
        }
        if let Some(id) = in_scope {
            self.mark(name.span, || Means::Decl(id));
            let scope = Some(Box::new(value));
            let call = self.call_decl(id, scope, None, args, block, hint, span, name.span);
            let ty = match private {
                true => private_result(call.ty),
                false => call.ty,
            };
            return Expr { ty, ..call };
        }
        if let [id] = here[..] {
            self.mark(name.span, || Means::Decl(id));
            return self.call_decl(id, None, Some(value), args, block, hint, span, name.span);
        }
        if field || candidates.is_empty() {
            if !field && matches!(inner, Type::Maybe(_)) {
                self.member_of(value, name, member);
                self.look_at(args, block);
                return wrong(span);
            }
            // The file of the type has it, but keeps it to itself.
            let home = self.home_of(inner).filter(|&file| {
                let there = self.own[file].get(&*name.text);
                !field && there.is_some_and(|&id| self.goes_before(id, inner))
            });
            if let Some(file) = home {
                self.find_in(file, &name.text, name.span);
                self.look_at(args, block);
                return wrong(span);
            }
            let before = self.errors.len();
            let known = self.member_exists(inner, &name.text);
            let value = self.member_of(value, name, member);
            if self.errors.len() == before && known {
                return self.call_value(value, args, block, span);
            }
            self.look_at(args, block);
            return wrong(span);
        }
        // `find` takes a key or a function, `sum` a function or nothing.
        let given = args.len() + usize::from(block.is_some());
        let function = block.is_some()
            || args.iter().any(|arg| match &arg.value.kind {
                Tree::Small { .. } | Tree::Dot(_) => true,
                Tree::Name(name) => {
                    matches!(
                        self.find(name, arg.value.span),
                        Some(Found::Decl(id)) if matches!(self.nodes[id], Node::Fn(_))
                    ) || matches!(
                        self.find(name, arg.value.span),
                        Some(Found::Local(id)) if matches!(self.ctx.locals[id].ty, Type::Fn(..))
                    )
                }
                Tree::Member { .. } => matches!(
                    self.function_behind(&arg.value),
                    Some(id) if matches!(self.nodes[id], Node::Fn(_))
                ),
                _ => false,
            });
        let id = candidates
            .iter()
            .copied()
            .find(|&id| {
                let DeclKind::Fn(f) = &self.decls[id].kind else {
                    return false;
                };
                let takes = matches!(f.inputs.last().map(|input| &input.ty), Some(Type::Fn(..)));
                f.inputs.len() == given + 1 && (candidates.len() == 1 || takes == function)
            })
            .unwrap_or(candidates[0]);
        self.mark(name.span, || Means::Decl(id));
        let DeclKind::Fn(function) = &self.decls[id].kind else {
            return wrong(span);
        };
        let (mut inputs, result) = (function.inputs.clone(), function.result.clone());
        let mut private = private;
        let named = |of: &Input, ty| Input {
            name: of.name.clone(),
            ..unnamed(ty)
        };
        if let ([list, key], Type::List(item)) = (&*inputs, inner)
            && self.decls[id].name == "find"
            && key.name == "key"
        {
            let Some((_, ty)) = self.key_of(item) else {
                let shown = self.show(item);
                self.error(
                    "E019",
                    span,
                    format!("`find` looks for a `key`, and {} has none", a(&shown)),
                    "write what to look for, as in `items.find(item => item.name == name)`",
                );
                self.look_at(args, block);
                return wrong(span);
            };
            // Whether something is found says what the key is.
            private |= self.compares_private(&ty);
            inputs = [named(list, list.ty.clone()), named(key, ty)].into();
        }
        // A comparison on a private item gives a private bool. The count stays private too.
        if let ([list, by], Type::List(item)) = (&*inputs, inner)
            && name.text == "count"
            && (private || item.open().1)
            && let Type::Fn(args, _) = &by.ty
        {
            let predicate = Type::Fn(args.clone(), Rc::new(Type::private(Type::Bool)));
            inputs = [named(list, list.ty.clone()), named(by, predicate)].into();
            private = true;
        }
        // Without a result it changes the list itself.
        if result == Type::Nil && matches!(inner, Type::List(_) | Type::Map(..)) {
            self.can_change(&value, span);
        }
        let sig = Sig {
            shown: name.text.clone(),
            owner: Some(id),
            of: Of::Decl(id),
            view: None,
            inputs,
            result,
        };
        let mut value = value;
        value.ty = match inner {
            // What comes out of a private list is private as well.
            Type::List(item) if private && !join => Type::list(Type::private((**item).clone())),
            Type::Map(key, item) if private => {
                let [key, item] = [key, item].map(|it| Rc::new(Type::private((**it).clone())));
                Type::Map(key, item)
            }
            inner => inner.clone(),
        };
        let mut given = self.apply(&sig, Some(value), args, block, hint, span);
        if self.decls[id].file == self.language
            && name.text == "get"
            && let Some(Some(of)) = given.inputs.first()
            && let ExprKind::Source { of, .. } = of.kind
            && self.stays_connected(of)
        {
            let source = &self.decls[of].name;
            let message =
                format!("`{source}` stays connected, so `get()` would wait until that ends");
            let fix =
                "use its `value`, or call the function here that asks the server for everything";
            self.error("E089", span, message, fix);
        }
        self.known_colors(id, &given.inputs);
        if private {
            given.result = private_result(given.result);
        }
        call(Target::Decl(id), given, None, span)
    }

    /// The functions that a dot after a value of this type reaches, besides those of the language: the one of this file, and the one
    /// of the file where the type is. That one has to have `pub`.
    pub fn after_dot(&self, name: &str, ty: &Type) -> Vec<Id> {
        // The language calls its own with a dot only when they say `self`.
        if self.ctx.file == self.language {
            return vec![];
        }
        let own = self
            .own_files()
            .find_map(|it| self.own[it].get(name).copied());
        let theirs = self.home_of(ty).and_then(|file| {
            let id = self.own[file].get(name).copied()?;
            self.decls[id].public.then_some(id)
        });
        let all = own.into_iter().chain(theirs);
        all.filter(|&id| self.goes_before(id, ty)).collect()
    }

    /// The other file in which the type of a value is written.
    pub fn home_of(&self, ty: &Type) -> Option<usize> {
        let Type::Named(id, _) = ty.open().0 else {
            return None;
        };
        let file = self.decls[*id].file;
        (!self.is_here(file) && file != self.language).then_some(file)
    }

    /// Whether `value.f()` can mean this function: its first input takes such a value.
    pub fn goes_before(&self, id: Id, got: &Type) -> bool {
        let Node::Fn(it) = self.nodes[id] else {
            return false;
        };
        let DeclKind::Fn(function) = &self.decls[id].kind else {
            return false;
        };
        let Some(input) = function.inputs.first() else {
            return false;
        };
        let (want, got) = (input.ty.open().0, got.open().0);
        // What becomes another type by itself does so here too.
        let want = match (want, got) {
            (Type::Maybe(_), Type::Maybe(_)) => want,
            (Type::Maybe(of), _) => of,
            _ => want,
        };
        it.kind != tree::FnKind::Word
            && (matches!((want, got), (Type::Num, Type::Int))
                || self.is_rgb_to_color(got, want)
                || alike(id, want, got))
    }

    /// Where a field is that can be called. Nothing when it only holds a value.
    fn field_with_function(&self, ty: &Type, name: &str) -> Option<Option<Span>> {
        let Type::Named(id, _) = ty else { return None };
        let fields = self.fields(*id);
        let Some(field) = fields.iter().find(|field| field.name == name) else {
            // Something in a scope.
            return Some(None);
        };
        matches!(field.ty.open().0, Type::Fn(..) | Type::View).then_some(Some(field.span))
    }

    /// Reports a call that could mean two things, and shows both.
    fn two_fit(
        &mut self,
        value: &Expr,
        name: &tree::Name,
        ty: &Type,
        first: Option<Option<Span>>,
        others: &[Id],
    ) {
        let text = &name.text;
        let (source, shown) = (self.source(value.span).to_string(), self.show(ty));
        let calls: Vec<String> = others
            .iter()
            .map(|&id| format!("`{}({source}, ..)`", self.path_of(id)))
            .map(|call| {
                let more = self.fits_alone(name);
                if more { call.replace(", ..", "") } else { call }
            })
            .collect();
        let fix = match (first, &calls[..]) {
            (None, calls) => format!("write {}", calls.join(" or ")),
            (Some(_), calls) => format!(
                "write {} for the function, and to use what {} has itself, give the function another name",
                calls.join(" or "),
                a(&shown)
            ),
        };
        let notes: Vec<(usize, Span, String)> = others
            .iter()
            .map(|&id| {
                let decl = &self.decls[id];
                (decl.file, decl.span, "this function fits".to_string())
            })
            .collect();
        let own = first.map(|place| match (place, ty) {
            (Some(span), Type::Named(id, _)) => (
                self.decls[*id].file,
                span,
                format!("{} has it itself", a(&shown)),
            ),
            _ => (
                self.language,
                name.span,
                format!("the language has `{text}` for {}", a(&shown)),
            ),
        });
        let error = self.error(
            "E022",
            name.span,
            format!("`{source}.{text}(..)` can mean two things"),
            fix,
        );
        for (file, span, message) in own.into_iter().chain(notes) {
            error.note(file, span, &message);
        }
    }

    /// Whether nothing stands in the brackets after a name.
    fn fits_alone(&self, name: &tree::Name) -> bool {
        self.texts[self.ctx.file][name.span.end..].starts_with("()")
    }

    fn member_exists(&mut self, ty: &Type, name: &str) -> bool {
        self.members_of(ty)
            .iter()
            .any(|(other, _, _)| other == name)
    }

    /// The declaration behind `vtop.fetch`.
    fn function_behind(&mut self, tree: &'a tree::Expr) -> Option<Id> {
        match &tree.kind {
            Tree::Name(name) => match self.find(name, tree.span)? {
                Found::Decl(id) => Some(id),
                _ => None,
            },
            Tree::Member { of, name } => match self.head(of)? {
                Head::File(file) => {
                    let id = *self.own[file].get(&*name.text)?;
                    self.decls[id].public.then_some(id)
                }
                Head::Decl(_) => None,
            },
            _ => None,
        }
    }

    // Inputs.

    /// Notes what the name before the colon of an input means.
    fn mark_input(&mut self, span: Span, sig: &Sig, at: usize) {
        match sig.of {
            Of::Decl(id) => self.mark(span, || Means::Field(id, at)),
            Of::Part(id, part) => self.mark(span, || Means::PartInput(id, part, at)),
            Of::Local => {
                let input = &sig.inputs[at];
                let (own, ty, file) = (input.span, input.ty.clone(), self.ctx.file);
                self.mark(span, || Means::Local(file, own, LocalKind::Input, ty));
            }
            Of::Value => {}
        }
    }

    fn apply(
        &mut self,
        sig: &Sig,
        me: Option<Expr>,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        hint: Option<&Type>,
        span: Span,
    ) -> Given {
        let (shown, first) = (&sig.shown, self.errors.len());
        let opens = sig.owner.map_or(vec![], |id| self.open_for(id));
        let fill = |ty: &Type| sig.owner.map_or(ty.clone(), |id| ty.fill(id, &opens));
        let mut types: Vec<Type> = sig.inputs.iter().map(|input| fill(&input.ty)).collect();
        if self.ctx.test
            && let Of::Decl(id) = sig.of
            && self.decls[id].file == self.language
            && self.decls[id].name == "check"
        {
            types[0] = Type::private(Type::Bool);
        }
        let mut given: Vec<Option<Expr>> = sig.inputs.iter().map(|_| None).collect();
        let mut slots: Vec<Option<Arg>> = vec![None; sig.inputs.len()];
        let skip = usize::from(me.is_some());
        if let Some(me) = me {
            let role = Role::Input("", shown);
            given[0] = Some(self.fit(me, &types[0], role));
        }
        let (mut looks, mut look, mut shared, mut mark, mut above_flights) =
            (vec![], None, None, None, None);
        // Only a `phone` can also do without its block.
        let of_phone = sig.owner == Some(self.known.phone);
        let content = types.iter().position(|ty| of_phone && *ty == Type::View);
        // What a `phone` gets besides its name.
        let mut more: Vec<(String, Expr)> = vec![];
        let mut good = true;
        // A block is always the last input.
        if let Some(block) = block {
            match types.last() {
                Some(Type::Fn(..) | Type::View) => slots[types.len() - 1] = Some(Arg::Block(block)),
                _ => {
                    good = false;
                    let start = Span {
                        start: block.span.start,
                        end: block.span.start + 1,
                    };
                    self.error("E020", start, format!("`{shown}` takes no block"), "");
                }
            }
        }
        let was_list = std::mem::replace(&mut self.ctx.in_list, true);
        for arg in args {
            if let Some(name) = &arg.name {
                if let Some(view) = sig.view {
                    self.probe_view_arg(name.span, sig, skip, view);
                }
                let at = sig
                    .inputs
                    .iter()
                    .skip(skip)
                    .position(|input| input.name == name.text);
                let at = at.map(|at| at + skip);
                if let Some(at) = at {
                    self.mark_input(name.span, sig, at);
                }
                match at {
                    Some(at) if slots[at].is_some() => {
                        good = false;
                        self.given_twice(name);
                    }
                    Some(at) => slots[at] = Some(Arg::Tree(&arg.value)),
                    None if sig.view.is_some() && name.text == "shared" => {
                        self.mark(name.span, || Means::Word(SHARED));
                        if shared.is_some() {
                            good = false;
                            self.given_twice(name);
                        } else if let Some(view) = sig.view {
                            shared = self
                                .shared_input(view, shown, name, &arg.value)
                                .map(Box::new);
                        }
                    }
                    None if sig.view.is_some() && name.text == "mark" => {
                        self.mark(name.span, || Means::Word(MARK));
                        if mark.is_some() {
                            good = false;
                            self.given_twice(name);
                        } else if let Some(view) = sig.view {
                            mark = self.mark_arg(view, shown, name, &arg.value).map(Box::new);
                        }
                    }
                    None if sig.view.is_some() && name.text == "above_flights" => {
                        self.mark(name.span, || Means::Word(ABOVE_FLIGHTS));
                        if above_flights.is_some() {
                            good = false;
                            self.given_twice(name);
                        } else if let Some(view) = sig.view {
                            above_flights = self
                                .above_flights_input(view, shown, name, &arg.value)
                                .map(Box::new);
                        }
                    }
                    None if sig.view.is_some() && self.look_field(&name.text).is_some() => {
                        if let Some((at, value)) = self.look_input(name, &arg.value) {
                            self.check_shader_fill(sig.view, name, &value);
                            self.check_sized_size(sig.view, name, &value);
                            looks.push((at, value));
                        }
                    }
                    None if sig.view.is_some()
                        && super::renamed::look_field(&name.text).is_some() =>
                    {
                        good = false;
                        let new = super::renamed::look_field(&name.text).expect("checked above");
                        let error = self.error(
                            "E020",
                            name.span,
                            format!("`{shown}` has no input `{}` (it is now `{new}`)", name.text),
                            format!("write `{new}`"),
                        );
                        if !name.is_all(&arg.value) {
                            error.edit(name.span, new);
                        }
                    }
                    None if matches!(sig.of, Of::Decl(id) if id == self.known.drag)
                        && name.text == "at" =>
                    {
                        good = false;
                        let literal = (!name.is_all(&arg.value))
                            .then(|| super::renamed::drag_at_literal(args, &arg.value))
                            .flatten()
                            .map(|span| self.source(span).to_string());
                        let error = self.error(
                            "E020",
                            name.span,
                            "`drag` has no input `at` (`place` takes the place itself, not its number in `rest`)",
                            "write `place:` with the value from `rest`, such as `rest: [0, 72], place: 72`",
                        );
                        if let Some(value) = literal {
                            error.edit(name.span, "place");
                            error.edit(arg.value.span, value);
                        }
                    }
                    None if of_phone => {
                        if more.iter().any(|it| it.0 == name.text) {
                            good = false;
                            self.given_twice(name);
                        } else if let Some(value) = self.phone_input(name, &arg.value) {
                            more.push((name.text.clone(), value));
                        }
                    }
                    None => {
                        good = false;
                        self.no_input(sig, skip, name, name.is_all(&arg.value));
                    }
                }
                continue;
            }
            let next = (skip..slots.len()).find(|&at| slots[at].is_none());
            let next = next.filter(|&at| Some(at) != content);
            // `text("Hello", .title)`: after the inputs of a view comes the name of a look.
            if let Some(view) = sig.view
                && look.is_none()
                && is_look_name(&arg.value)
                && !next.is_some_and(|at| {
                    self.takes_dot(&types[at], &arg.value, !sig.inputs[at].has_default)
                })
            {
                let ty = Type::Look(view);
                look = Some(Box::new(self.value(
                    &arg.value,
                    &ty,
                    Role::Input("look", shown),
                )));
                continue;
            }
            match next {
                Some(at) => slots[at] = Some(Arg::Tree(&arg.value)),
                None => {
                    if let Some(view) = sig.view
                        && matches!(arg.value.kind, Tree::Name(_))
                    {
                        self.probe_view_arg(arg.value.span, sig, skip, view);
                    }
                    if good {
                        let takes = self.inputs_of(sig, skip);
                        let source = self.source(arg.value.span).to_string();
                        self.error(
                            "E020",
                            arg.value.span,
                            format!(
                                "`{shown}` takes {}, so `{}` is left over",
                                count(slots.len() - skip - usize::from(content.is_some()), "input"),
                                source.lines().next().unwrap_or("")
                            ),
                            if of_phone {
                                "write a name before it, as in `phone(\"Map\", place: place)`"
                                    .into()
                            } else if takes.is_empty() {
                                format!("write `{shown}()`")
                            } else {
                                format!("its inputs are `{takes}`")
                            },
                        );
                    }
                    good = false;
                }
            }
        }
        // `text.slice(from, to)` accepts private offsets, keeping the result private.
        let text_slice = matches!(
            sig.of,
            Of::Decl(id)
                if self.decls[id].file == self.language && self.decls[id].name == "slice"
        ) && matches!(types.first(), Some(Type::Text));
        let mut slice_private = false;
        // Small functions and names with a dot come last, because the others may say what they are about.
        let before = self.errors.len();
        for late in [false, true] {
            // What the call has to give is only a hint, so it comes after the values.
            if late && let Some(hint) = hint {
                let unsettled = types.iter().any(|ty| self.known(ty).has_open());
                let result = self.known(&fill(&sig.result));
                // A `T` alone gets its type from the inputs, when it's in one of them.
                if result.has_open() && !(unsettled && matches!(sig.result, Type::Generic(..))) {
                    self.learn(&result, hint);
                }
            }
            for at in skip..slots.len() {
                let Some(slot) = slots[at] else { continue };
                if given[at].is_some() || is_late(slot) != late {
                    continue;
                }
                let input = &sig.inputs[at];
                let want = self.known(&types[at]);
                let value = match (slot, &want) {
                    (Arg::Block(block), Type::Fn(inputs, result)) => {
                        self.block_function(block, inputs, result, block.span)
                    }
                    (Arg::Block(block), _) => {
                        let body = self.block_function(block, &[], &Type::View, block.span);
                        Expr {
                            ty: Type::View,
                            ..body
                        }
                    }
                    (Arg::Tree(tree), Type::View) => {
                        self.view_given(tree, Role::Input(&input.name, shown))
                    }
                    (Arg::Tree(tree), _) if text_slice => {
                        let mut value = self.infer(tree, None);
                        let ty = self.known(&value.ty);
                        let (inner, is_private) = ty.open();
                        if is_private {
                            slice_private = true;
                            value.ty = inner.clone();
                        }
                        self.fit(value, &want, Role::Input(&input.name, shown))
                    }
                    (Arg::Tree(tree), _) => {
                        self.value(tree, &want, Role::Input(&input.name, shown))
                    }
                };
                self.learn(&types[at], &value.ty);
                given[at] = Some(value);
            }
        }
        for arg in args {
            if let Some(name) = &arg.name {
                self.repair_both(first, name, &arg.value);
            }
        }
        self.ctx.in_list = was_list;
        self.all_in_one(before, sig, skip, args);
        let missing: Vec<String> = (skip..slots.len())
            .filter(|&at| slots[at].is_none() && !sig.inputs[at].has_default && Some(at) != content)
            .map(|at| sig.inputs[at].name.clone())
            .collect();
        if good && !missing.is_empty() {
            self.missing_inputs(sig, &slots, &missing, skip, span);
            good = false;
        }
        let mut result = self.known(&fill(&sig.result));
        if good && let Some(owner) = sig.owner {
            let start = self.errors.len();
            if before == start {
                result = self.settled(owner, &opens, shown, span, &result);
            }
            // A `T` that was an `int` at first can have become a `num`.
            for (at, value) in given.iter_mut().enumerate() {
                if let Some(old) = value.take() {
                    let want = self.known(&types[at]);
                    *value = Some(if want.has_open() {
                        old
                    } else {
                        self.fit(old, &want, Role::Input(&sig.inputs[at].name, shown))
                    });
                }
            }
        }
        if result.has_open() {
            result = Type::Wrong;
        } else if slice_private || self.compared_inside(sig, &opens) {
            result = private_result(result);
        }
        if good && before == self.errors.len() {
            self.swapped_neighbours(sig, skip, args);
        }
        if good
            && let Of::Decl(id) = sig.of
            && self.decls[id].file == self.language
            && self.decls[id].name == "show"
            && let Some(Some(self_arg)) = given.first()
            && matches!(
                self.known(&self_arg.ty).open().0,
                Type::Named(s, _)
                    if self.decls[*s].file == self.language && self.decls[*s].name == "Scrolled"
            )
            && let Some(Some(key_arg)) = given.get(1)
        {
            self.check_key_expr("show", key_arg);
        }
        if good
            && matches!(sig.of, Of::Decl(id) if id == self.known.drag)
            && let Some(Some(way)) = given.first()
            && matches!(way.kind, ExprKind::Case { case: 2, .. })
            && let Some(Some(rest)) = given.get(1)
            && !matches!(&rest.kind, ExprKind::List(items) if items.is_empty())
        {
            self.error(
                "E020",
                rest.span,
                "`rest` can't be used with `Way.Both`",
                "leave out `rest`, or use `.Across` or `.Down`",
            );
        }
        if good
            && let Of::Decl(id) = sig.of
            && self.decls[id].file == self.language
            && self.decls[id].name == "key"
        {
            if !looks.is_empty() || look.is_some() {
                self.error(
                    "E020",
                    span,
                    "`key` isn't a part of its own, so it takes no look",
                    "put a `box` inside `key(..) { }` and give it the look",
                );
            }
            if let Some(Some(value)) = given.first()
                && !self.can_be_view_key(&value.ty)
            {
                let got = self.show(&self.known(&value.ty));
                self.error(
                    "E019",
                    value.span,
                    format!("{} can't be a `key`", capital(&a(&got))),
                    "use an `int`, `text`, `num`, `bool`, `date`, `time`, `duration`, plain `enum`, `new` type, or a record with a `key` field",
                );
            }
        }
        let (names, more): (Vec<_>, Vec<_>) = more.into_iter().unzip();
        given.extend(more.into_iter().map(Some));
        Given {
            inputs: given,
            names,
            of: opens.iter().map(|ty| self.known(ty)).collect(),
            result,
            looks,
            look,
            shared,
            mark,
            above_flights,
        }
    }

    /// Whether this view draws a part that can take `mark: key` for `scroll.show`.
    fn can_mark(&self, id: Id) -> bool {
        let decl = &self.decls[id];
        if decl.file != self.language {
            return true;
        }
        let DeclKind::View(function) = &decl.kind else {
            return false;
        };
        if function.body.is_some() {
            return !matches!(
                decl.name.as_str(),
                "above" | "dialog" | "sheet" | "menu" | "popover" | "tooltip"
            );
        }
        matches!(
            decl.name.as_str(),
            "box"
                | "card"
                | "column"
                | "row"
                | "stack"
                | "grid"
                | "scroll"
                | "list"
                | "pages"
                | "button"
                | "text"
                | "counting"
                | "paragraph"
                | "link"
                | "input"
                | "icon"
                | "image"
                | "canvas"
                | "labels"
                | "phone"
                | "space"
                | "arranged"
                | "zooms"
                | "behind_bars"
                | "sized"
        )
    }

    /// Whether this view draws a box that can take `shared: key`.
    fn can_share(&self, id: Id) -> bool {
        let decl = &self.decls[id];
        if decl.file != self.language {
            return true;
        }
        let DeclKind::View(function) = &decl.kind else {
            return false;
        };
        if function.body.is_some() {
            return true;
        }
        matches!(
            decl.name.as_str(),
            "box"
                | "card"
                | "column"
                | "row"
                | "stack"
                | "grid"
                | "button"
                | "input"
                | "arranged"
                | "labels"
                | "themed"
                | "zooms"
                | "above"
                | "behind_bars"
                | "sized"
        )
    }

    fn probe_view_arg(&mut self, span: Span, sig: &Sig, skip: usize, view: Id) {
        self.probe_name(span, "an input or look of this view", |c| {
            let mut fits: Vec<crate::at::Fit> = sig.inputs[skip..]
                .iter()
                .filter(|input| !input.name.is_empty() && input.ty != Type::View)
                .map(|input| crate::at::Fit {
                    name: input.name.clone(),
                    ty: c.show(&input.ty),
                    kind: "input",
                })
                .collect();
            if c.can_share(view) {
                fits.push(crate::at::Fit {
                    name: "shared".into(),
                    ty: "text or int".into(),
                    kind: "value",
                });
                if !fits.iter().any(|it| it.name == "above_flights") {
                    fits.push(crate::at::Fit {
                        name: "above_flights".into(),
                        ty: "bool".into(),
                        kind: "value",
                    });
                }
            }
            if c.can_mark(view) && !fits.iter().any(|it| it.name == "mark") {
                fits.push(crate::at::Fit {
                    name: "mark".into(),
                    ty: "text or int".into(),
                    kind: "value",
                });
            }
            for field in c.fields(c.known.look).iter() {
                if !fits.iter().any(|it| it.name == field.name) {
                    fits.push(crate::at::Fit {
                        name: field.name.clone(),
                        ty: c.show(&field.ty),
                        kind: "value",
                    });
                }
            }
            fits
        });
    }

    fn mark_arg(
        &mut self,
        view: Id,
        shown: &str,
        name: &tree::Name,
        value: &'a tree::Expr,
    ) -> Option<Expr> {
        let expr = self.infer(value, None);
        if !self.can_mark(view) {
            self.error(
                "E020",
                name.span,
                format!("`mark` works on a part or view, not on `{shown}`"),
                "put `box(mark: ..) { .. }` around it",
            );
            return None;
        }
        if !self.check_key_expr("mark", &expr) {
            return None;
        }
        Some(expr)
    }

    fn can_be_view_key(&self, ty: &Type) -> bool {
        let ty = self.known(ty);
        let (inner, _) = ty.open();
        match inner {
            Type::Wrong
            | Type::Never
            | Type::Open(_)
            | Type::Int
            | Type::Num
            | Type::Text
            | Type::Bool
            | Type::Date
            | Type::Time
            | Type::Duration => true,
            Type::Named(id, _) if matches!(self.nodes[*id], Node::New(_)) => self
                .inside
                .get(id)
                .is_none_or(|of| self.can_be_view_key(of)),
            _ => self.has_ability(inner, Ability::Key) || self.key_of(inner).is_some(),
        }
    }

    fn check_key_expr(&mut self, what: &str, expr: &Expr) -> bool {
        let ty = self.known(&expr.ty);
        let (inner, _) = ty.open();
        if inner.is_wrong() {
            return true;
        }
        let key_ty = match inner {
            Type::Named(id, _) if matches!(self.nodes[*id], Node::New(_)) => {
                self.inside.get(id).map(|it| it.open().0).unwrap_or(inner)
            }
            other => other,
        };
        if !matches!(key_ty, Type::Text | Type::Int) {
            let got = self.show(&ty);
            self.error(
                "E010",
                expr.span,
                format!("`{what}` needs a `text` or an `int`, not {}", a(&got)),
                "pass a text or whole-number key, such as the item's `id`",
            );
            return false;
        }
        true
    }

    fn shared_input(
        &mut self,
        view: Id,
        shown: &str,
        name: &tree::Name,
        value: &'a tree::Expr,
    ) -> Option<Expr> {
        let expr = self.infer(value, None);
        if !self.can_share(view) {
            self.error(
                "E020",
                name.span,
                format!("`shared` works on a box or view, not on `{shown}`"),
                "put `box(shared: ..) { .. }` around it",
            );
            return None;
        }
        let ty = self.known(&expr.ty);
        let (inner, _) = ty.open();
        if inner.is_wrong() {
            return Some(expr);
        }
        let key_ty = match inner {
            Type::Named(id, _) if matches!(self.nodes[*id], Node::New(_)) => {
                self.inside.get(id).map(|it| it.open().0).unwrap_or(inner)
            }
            other => other,
        };
        if !matches!(key_ty, Type::Text | Type::Int) {
            let got = self.show(&ty);
            self.error(
                "E010",
                value.span,
                format!("`shared` needs a `text` or an `int`, not {}", a(&got)),
                "pass a text or whole-number key, such as the item's `id`",
            );
            return None;
        }
        Some(expr)
    }

    fn above_flights_input(
        &mut self,
        view: Id,
        shown: &str,
        name: &tree::Name,
        value: &'a tree::Expr,
    ) -> Option<Expr> {
        let expr = self.value(value, &Type::Bool, Role::Input("above_flights", shown));
        if !self.can_share(view) {
            self.error(
                "E020",
                name.span,
                format!("`above_flights` works on a box or view, not on `{shown}`"),
                "put `box(above_flights: true) { .. }` around it",
            );
            return None;
        }
        Some(expr)
    }

    /// Whether a function for any type can compare something private, as `has` does, and its result doesn't have that type to say it. What the
    /// function does besides with the answer isn't followed, as with an `if`.
    fn compared_inside(&self, sig: &Sig, opens: &[Type]) -> bool {
        let Some(owner) = sig.owner else { return false };
        // They do something with it later, and give nothing that says what it was.
        let later = |ty: &Type| {
            matches!(ty, Type::Nil | Type::View)
                || matches!(ty, Type::Named(id, _) if *id == self.known.event)
        };
        let generics = self.generics(owner);
        !later(&sig.result)
            && generics
                .iter()
                .zip(opens)
                .enumerate()
                .any(|(at, (it, ty))| {
                    let own = Type::Generic(owner, at);
                    it.ability.is_some()
                        && !sig.result.any(&mut |ty| *ty == own)
                        && self.compares_private(&self.known(ty))
                })
    }

    fn given_twice(&mut self, name: &tree::Name) {
        let message = format!("The input `{}` is given twice", name.text);
        self.error("E020", name.span, message, "leave out one of them");
    }

    /// Something that a native view gets. Nothing declares its type, so the value has to say it.
    fn phone_input(&mut self, name: &tree::Name, tree: &'a tree::Expr) -> Option<Expr> {
        // `close: () => { open = false }` does something, and gives nothing.
        let hint = matches!(&tree.kind, Tree::Small { names, .. } if names.is_empty());
        let hint = hint.then(|| Type::Fn([].into(), Rc::new(Type::Nil)));
        let before = self.errors.len();
        let value = self.plain(tree, hint.as_ref());
        let ty = self.known(&value.ty);
        if (ty == Type::Nil || ty.has_open()) && before == self.errors.len() {
            self.error(
                "E011",
                tree.span,
                format!("Nothing here says which type `{}` has", name.text),
                "make it an input of the view around this, with its type, and pass that on",
            );
            return None;
        }
        Some(value)
    }

    /// Whether a dot means something for this input already, so it isn't a look. An input that can be left out leaves a name that isn't
    /// one of its cases to the look, as in `counting(points, .title)`.
    fn takes_dot(&self, ty: &Type, value: &tree::Expr, required: bool) -> bool {
        match ty.open().0 {
            Type::Named(id, _) if matches!(self.nodes[*id], Node::Enum(_)) => {
                required
                    || dot_name(value).is_some_and(|name| {
                        let cases = self.cases(*id);
                        cases
                            .iter()
                            .any(|it| super::values::snake(&it.name) == name)
                    })
            }
            Type::Named(..) => self.theme_group(ty).is_some(),
            Type::Maybe(of) => self.takes_dot(of, value, required),
            _ => false,
        }
    }

    /// `w: num, h: num`
    fn inputs_of(&self, sig: &Sig, skip: usize) -> String {
        let inputs: Vec<String> = sig.inputs[skip..]
            .iter()
            .map(|input| {
                let ty = self.show(&input.ty);
                if input.name.is_empty() {
                    ty
                } else {
                    format!("{}: {ty}", input.name)
                }
            })
            .collect();
        inputs.join(", ")
    }

    fn no_input(&mut self, sig: &Sig, skip: usize, name: &tree::Name, short: bool) {
        let shown = &sig.shown;
        let names: Vec<String> = sig.inputs[skip..]
            .iter()
            .map(|input| input.name.clone())
            .collect();
        let close = closest(&name.text, names.iter().map(String::as_str)).map(str::to_string);
        // In other languages a block has a name such as `onClick`.
        let handler = name.text.starts_with("on")
            && matches!(sig.inputs.last().map(|input| &input.ty), Some(Type::Fn(..)));
        let fix = match &close {
            Some(close) => format!("write `{close}`"),
            None if handler => format!("write what happens in a block: `{shown}(..) {{ .. }}`"),
            None if names.iter().all(String::is_empty) => "leave out the name".to_string(),
            None => format!("its inputs are `{}`", self.inputs_of(sig, skip)),
        };
        let error = self.error(
            "E020",
            name.span,
            format!("`{shown}` has no input `{}`", name.text),
            fix,
        );
        // `Row(nmae:)` may have the right name for its value.
        if let Some(close) = close
            && !short
        {
            error.edit(name.span, close);
        }
    }

    fn missing_inputs(
        &mut self,
        sig: &Sig,
        slots: &[Option<Arg>],
        missing: &[String],
        skip: usize,
        span: Span,
    ) {
        let shown = &sig.shown;
        let given: Vec<String> = (skip..slots.len())
            .filter_map(|at| match slots[at]? {
                Arg::Tree(tree) => {
                    let source = self.source(tree.span);
                    let source = if source.len() > 30 || source.contains('\n') {
                        ".."
                    } else {
                        source
                    };
                    Some(format!("{}: {source}", sig.inputs[at].name))
                }
                Arg::Block(_) => None,
            })
            .collect();
        let last_is_block = sig.inputs.last().is_some_and(|input| {
            missing == [input.name.clone()] && matches!(input.ty, Type::Fn(..) | Type::View)
        });
        let unnamed = missing.iter().all(String::is_empty);
        let message = if unnamed {
            let wanted = sig.inputs.len() - skip;
            format!(
                "`{shown}` takes {}, but there {} {}",
                count(wanted, "input"),
                if wanted - missing.len() == 1 {
                    "is"
                } else {
                    "are"
                },
                wanted - missing.len()
            )
        } else if given.is_empty() {
            format!("`{shown}` needs {}", all_of(missing))
        } else {
            format!(
                "`{shown}` needs {} too. It has `{}`",
                all_of(missing),
                given.join(", ")
            )
        };
        let fix = if last_is_block {
            format!("add a block: `{shown}(..) {{ .. }}`")
        } else {
            format!("its inputs are `{}`", self.inputs_of(sig, skip))
        };
        self.error("E020", span, message, fix);
    }

    /// Several values that don't fit are most likely one mistake: they are in the wrong order.
    fn all_in_one(&mut self, before: usize, sig: &Sig, skip: usize, args: &'a [tree::Arg]) {
        let wrong: Vec<usize> = (before..self.errors.len())
            .filter(|&at| {
                self.errors[at].code == "E010"
                    && args
                        .iter()
                        .any(|arg| arg.name.is_none() && arg.value.span == self.errors[at].span)
            })
            .collect();
        if wrong.len() < 2 || wrong.len() != self.errors.len() - before {
            return;
        }
        // In any order, a colour of the theme is none that is known.
        let of_theme = |&at: &usize| self.errors[at].fix.as_deref() == Some(OF_THEME);
        if wrong.iter().any(of_theme) {
            return;
        }
        // Reordering values helps only when the inputs don't all want the same type.
        let types: Vec<Type> = sig.inputs[skip..]
            .iter()
            .map(|input| self.known(&input.ty))
            .collect();
        if types.len() < 2 || types.iter().all(|ty| *ty == types[0]) {
            return;
        }
        let span = Span {
            start: self.errors[wrong[0]].span.start,
            end: self.errors[wrong[wrong.len() - 1]].span.end,
        };
        self.errors.truncate(before);
        let values: Vec<&str> = args.iter().map(|arg| self.source(arg.value.span)).collect();
        let inputs = self.inputs_of(sig, skip);
        let shown = &sig.shown;
        self.error(
            "E010",
            span,
            format!(
                "The inputs of `{shown}` are `{inputs}`, but the values are `{}`",
                values.join(", ")
            ),
            "put them in the order of the inputs, or write the name of each: `name: value`",
        );
    }

    /// A proposal from the plan: two neighbours of one type are easily swapped. To take it out, remove this function and its
    /// call.
    fn swapped_neighbours(&mut self, sig: &Sig, skip: usize, args: &'a [tree::Arg]) {
        let Some(owner) = sig.owner else { return };
        // The build can't know the names in what others wrote, and `max(a, b)` has no order.
        if self.files[self.decls[owner].file].from != From::App
            || self.files[self.ctx.file].from != From::App
        {
            return;
        }
        // The last word of a value says enough when it's the name of an input: `c.total`.
        let word = |tree: &tree::Expr| match &tree.kind {
            Tree::Name(name) => Some(name.clone()),
            Tree::Member { name, .. } => Some(name.text.clone()),
            _ => None,
        };
        for at in 1..args.len() {
            let (left, right) = (&args[at - 1], &args[at]);
            let (Some(a), Some(b)) = (sig.inputs.get(skip + at - 1), sig.inputs.get(skip + at))
            else {
                return;
            };
            if left.name.is_some() || right.name.is_some() || a.ty != b.ty {
                continue;
            }
            // Only names tell that something is wrong: each value is called like the input of the other.
            let (first, second) = (word(&left.value), word(&right.value));
            if first.as_ref() != Some(&b.name) && second.as_ref() != Some(&a.name) {
                continue;
            }
            let (first, second) = (self.source(left.value.span), self.source(right.value.span));
            let (a, b) = (a.name.clone(), b.name.clone());
            let span = Span {
                start: left.value.span.start,
                end: right.value.span.end,
            };
            let shown = &sig.shown;
            self.error(
                "W05",
                span,
                format!("`{shown}` takes `{a}` and then `{b}`, and `{first}` and `{second}` look swapped"),
                format!("write the names: `{a}: {second}, {b}: {first}`, or `{a}: {first}, {b}: {second}` if this is right"),
            );
            return;
        }
    }

    /// The type of a call or a record once everything is given. Reports a `T` that nothing decides, or that lacks an ability.
    pub fn settled(&mut self, id: Id, opens: &[Type], shown: &str, span: Span, ty: &Type) -> Type {
        let generics = self.generics(id);
        for (generic, open) in generics.iter().zip(opens) {
            let of = self.known(open);
            if of.has_open() {
                self.error(
                    "E011",
                    span,
                    format!(
                        "Nothing here says which type the `{}` of `{shown}` is",
                        generic.name
                    ),
                    "say it where the value goes, as in `let x: [text] = ..`",
                );
                return Type::Wrong;
            }
            if let Some(ability) = generic.ability
                && !self.has_ability(&of, ability)
            {
                let got = self.show(&of);
                let (cannot, fix) = match ability {
                    Ability::Equal => (
                        "be compared with `==`",
                        "give a function that compares them",
                    ),
                    Ability::Order => (
                        "be put in order",
                        "say by what, as in `items.sort(by: item => item.name)`",
                    ),
                    Ability::Key => (
                        "be the key of a map",
                        "a key is an `int`, a `text`, an `enum` without values, or a `new` type of these",
                    ),
                    Ability::Save => ("be saved", "leave functions and handles out of it"),
                    Ability::Number => {
                        ("be added up", "say which number, as in `items.sum(.price)`")
                    }
                };
                self.error(
                    "E019",
                    span,
                    format!(
                        "{} can't {cannot}, so `{shown}` can't take it",
                        capital(&a(&got))
                    ),
                    fix,
                );
                return Type::Wrong;
            }
        }
        self.known(ty)
    }

    // Functions that are written where they are used.

    /// `c => c.likes`
    pub fn small(
        &mut self,
        names: &'a [tree::Name],
        body: &'a tree::SmallBody,
        inputs: &[Type],
        result: &Type,
        span: Span,
    ) -> Expr {
        if names.len() != inputs.len() {
            self.error(
                "E020",
                span,
                format!(
                    "This function takes {}, but {} wanted here",
                    count(names.len(), "input"),
                    match inputs.len() {
                        0 => "none is".to_string(),
                        1 => "1 is".to_string(),
                        many => format!("{many} are"),
                    }
                ),
                match inputs.len() {
                    0 => "write `() => ..`".to_string(),
                    1 => "write one name, as in `item => ..`".to_string(),
                    _ => "write a name for each, or `_` for one you don't use".to_string(),
                },
            );
            return wrong(span);
        }
        self.function_here(names, inputs, result, span, |c, result| match body {
            tree::SmallBody::Expr(value) => {
                if *result == Type::Nil {
                    let statements = vec![c.statement_value(value, None)];
                    return Block {
                        statements,
                        value: None,
                        span: value.span,
                    };
                }
                let value = c.result_value(value, result);
                Block {
                    span: value.span,
                    value: Some(Box::new(value)),
                    statements: vec![],
                }
            }
            tree::SmallBody::Block(block) => c.function_body(block, result),
        })
    }

    /// `{ new => name = new }` after a call.
    pub fn block_function(
        &mut self,
        block: &'a tree::Block,
        inputs: &[Type],
        result: &Type,
        span: Span,
    ) -> Expr {
        let names = &block.names;
        if !names.is_empty() && names.len() != inputs.len() {
            let first = names[0].span;
            self.error(
                "E020",
                first,
                format!(
                    "This block gets {}, but it names {}",
                    match inputs.len() {
                        0 => "nothing".to_string(),
                        many => count(many, "value"),
                    },
                    names.len()
                ),
                if inputs.is_empty() {
                    "leave out the names and the `=>`"
                } else {
                    "name each value, or none of them"
                },
            );
            for name in names {
                self.add_local(name, Type::Wrong, LocalKind::Input);
            }
            self.ctx
                .visible
                .truncate(self.ctx.visible.len() - names.len().min(self.ctx.visible.len()));
            return wrong(span);
        }
        self.function_here(names, inputs, result, span, |c, result| {
            c.function_body(block, result)
        })
    }

    fn function_here(
        &mut self,
        names: &'a [tree::Name],
        inputs: &[Type],
        result: &Type,
        span: Span,
        body: impl FnOnce(&mut Self, &Type) -> Block,
    ) -> Expr {
        let (visible, there) = (self.ctx.visible.len(), self.ctx.there.len());
        let drawing = std::mem::replace(&mut self.ctx.drawing, *result == Type::View);
        let loops = std::mem::replace(&mut self.ctx.loops, 0);
        let before = self.ctx.result.replace(result.clone());
        // What gives nothing in a view is an event. Anything else runs together with what is around it.
        let event = self.ctx.event;
        self.ctx.event = match result {
            Type::Nil => true,
            Type::View => false,
            _ => event,
        };
        self.ctx.depth += 1;
        let locals: Vec<Option<LocalId>> = if names.is_empty() {
            vec![None; inputs.len()]
        } else {
            names
                .iter()
                .zip(inputs)
                .map(|(name, ty)| {
                    let ty = self.known(ty);
                    if ty.has_open() {
                        self.error(
                            "E011",
                            name.span,
                            format!("Nothing here says which type `{}` has", name.text),
                            "write the types of the other inputs first",
                        );
                    }
                    let ty = if ty.has_open() { Type::Wrong } else { ty };
                    self.add_local(name, ty, LocalKind::Input)
                })
                .collect()
        };
        let body = body(self, result);
        self.ctx.depth -= 1;
        self.ctx.event = event;
        self.ctx.visible.truncate(visible);
        self.ctx.there.truncate(there);
        self.ctx.result = before;
        self.ctx.drawing = drawing;
        self.ctx.loops = loops;
        // A result that wasn't known before is what the body gives.
        if result.has_open()
            && let Some(value) = &body.value
        {
            self.learn_result(result, Some(value));
        }
        let result = self.known(result);
        let inputs = inputs.iter().map(|ty| self.known(ty)).collect();
        let ty = Type::Fn(inputs, Rc::new(result));
        expr(
            ExprKind::Small {
                inputs: locals,
                body,
            },
            ty,
            span,
        )
    }

    // Calls that only the compiler can check.

    fn back(&mut self, args: &'a [tree::Arg], span: Span) -> Expr {
        let screen = self
            .ctx
            .owner
            .filter(|&id| matches!(self.nodes[id], Node::Screen(_)));
        let wanted = screen.and_then(|id| match &self.decls[id].kind {
            DeclKind::Screen(function) => Some((self.path_of(id), function.result.clone())),
            _ => None,
        });
        let inputs = match (args, wanted) {
            ([], _) => vec![],
            ([arg], Some((shown, want))) if want != Type::Nil => {
                let role = format!("the screen `{shown}` answers with");
                vec![Some(self.value(&arg.value, &want, Role::Other(&role)))]
            }
            ([arg], wanted) => {
                let (message, fix) = match wanted {
                    Some((shown, _)) => (
                        format!("The screen `{shown}` has no answer to give"),
                        format!("write `screen {shown}(..) -> {}`, or only `back()`", {
                            let value = self.plain(&arg.value, None);
                            self.show(&value.ty)
                        }),
                    ),
                    None => (
                        "Only a screen can answer with a value".to_string(),
                        "write only `back()`, or call `back(..)` in the screen itself".to_string(),
                    ),
                };
                self.error("E044", span, message, fix);
                return wrong(span);
            }
            _ => {
                self.error("E020", span, "`back` takes one answer at most", "");
                return wrong(span);
            }
        };
        call(Target::Back, simple(Type::Nil, inputs), None, span)
    }

    /// `Permission.ask(Camera.scan)`: the function itself is the input, so that nobody asks for something with a wrong name.
    fn about_permission(
        &mut self,
        to: Target,
        sig: &Sig,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        span: Span,
    ) -> Expr {
        let of = match (args, block) {
            ([arg], None) if arg.name.is_none() => match self.subject(&arg.value) {
                Some(of) => Some(of),
                None => return wrong(span),
            },
            _ => None,
        };
        let Some(Expr {
            kind: kind @ ExprKind::Fn(Target::Effect(..)),
            span: at,
            ..
        }) = of
        else {
            let shown = &sig.shown;
            self.error(
                "E020",
                span,
                format!("`{shown}` takes the function of an effect"),
                format!("write its name without `( )`, as in `{shown}(Camera.scan)`"),
            );
            return wrong(span);
        };
        let of = expr(kind, Type::Text, at);
        call(to, simple(sig.result.clone(), vec![Some(of)]), None, span)
    }

    /// What `answer` and `calls` are about: a function, an effect or a source.
    fn subject(&mut self, tree: &'a tree::Expr) -> Option<Expr> {
        if let Some(id) = self.function_behind(tree)
            && let Node::Source(it) = self.nodes[id]
        {
            let ty = self.value_type(id);
            // For every set of inputs at once.
            let kind = ExprKind::Source {
                of: id,
                scope: None,
                inputs: it.inputs.iter().map(|_| None).collect(),
            };
            return Some(expr(kind, Type::named(self.known.source, &[ty]), tree.span));
        }
        if let Some(id) = self.function_behind(tree)
            && let DeclKind::Screen(function) = &self.decls[id].kind
        {
            let inputs = function.inputs.iter().map(|it| it.ty.clone()).collect();
            if function.result == Type::Nil {
                let shown = self.source(tree.span);
                self.error(
                    "E081",
                    tree.span,
                    format!("Nobody waits for an answer of the screen `{shown}`"),
                    "only a screen with `-> bool` or another type can be asked",
                );
                return None;
            }
            // Someone can always go back without an answer.
            let result = Type::maybe(function.result.clone());
            let ty = Type::Fn(inputs, result.into());
            return Some(expr(ExprKind::Fn(Target::Decl(id)), ty, tree.span));
        }
        self.ctx.asked = true;
        let value = self.infer(tree, None);
        self.ctx.asked = false;
        if value.ty.is_wrong() {
            return None;
        }
        let function = matches!(value.kind, ExprKind::Fn(_));
        if function || matches!(value.kind, ExprKind::Source { .. }) {
            return Some(value);
        }
        let source = self.source(tree.span);
        self.error(
            "E081",
            tree.span,
            format!("`{source}` isn't an effect, a function or a source"),
            "write only its name, without `( )`",
        );
        None
    }

    fn answer(&mut self, args: &'a [tree::Arg], span: Span) -> Expr {
        let is_after = |arg: &tree::Arg| arg.name.as_ref().is_some_and(|name| name.text == "after");
        let (args, after) = match args {
            [args @ .., last] if is_after(last) => (args, Some(last)),
            _ => (args, None),
        };
        let [what, with] = args else {
            self.error(
                "E020",
                span,
                "`answer` takes what is asked and the answer to give",
                "write `answer(Http.get, page)`, or `answer(Http.get, fail(\"why\"), after: 2s)`",
            );
            return wrong(span);
        };
        let Some(subject) = self.subject(&what.value) else {
            return wrong(span);
        };
        let source = matches!(subject.kind, ExprKind::Source { .. });
        if !self.ctx.test && !(self.ctx.filling && source) {
            self.error(
                "E081",
                span,
                "`answer` works only in a `test`",
                "to show sample data, write `answer(source, sample)` in the block of a scope's `open`",
            );
            return wrong(span);
        }
        let (inputs, result) = match &subject.ty {
            Type::Fn(inputs, result) => (inputs.clone(), (**result).clone()),
            Type::Named(_, of) => {
                let source_inputs = match &subject.kind {
                    ExprKind::Source { of: id, inputs, .. }
                        if !inputs.is_empty() && inputs.iter().all(Option::is_none) =>
                    {
                        match &self.decls[*id].kind {
                            DeclKind::Source { inputs, .. } => {
                                inputs.iter().map(|it| it.ty.clone()).collect()
                            }
                            _ => [].into(),
                        }
                    }
                    _ => [].into(),
                };
                (
                    source_inputs,
                    Type::OrError(Rc::new(of[0].clone()), self.known.error),
                )
            }
            _ => return wrong(span),
        };
        if let ExprKind::Fn(Target::Decl(id)) = &subject.kind
            && !matches!(self.nodes[*id], Node::Screen(_))
        {
            self.answered.push((*id, self.ctx.file, what.value.span));
        }
        let of = match &result {
            Type::OrError(of, _) => (**of).clone(),
            ty => ty.clone(),
        };
        // A shortened answer keeps the names in order, so two texts cannot trade places.
        let effect = match &subject.kind {
            ExprKind::Fn(Target::Effect(id, at)) => {
                let DeclKind::Effect { calls, .. } = &self.decls[*id].kind else {
                    return wrong(span);
                };
                let EffectKind::Call { inputs, .. } = &calls[*at].kind else {
                    return wrong(span);
                };
                Some(inputs.clone())
            }
            _ => None,
        };
        // `fail` stands for the answer here, not for the end of the test.
        let before = self.ctx.result.replace(result.clone());
        // `question => ..` gets the inputs of what is asked.
        let hint = if let Tree::Small { names, .. } = &with.value.kind
            && !matches!(of, Type::Fn(..))
        {
            let takes = if effect.is_some() && names.len() < inputs.len() {
                inputs[..names.len()].into()
            } else {
                inputs.clone()
            };
            Type::Fn(takes, result.clone().into())
        } else {
            of.clone()
        };
        let value = self.infer(&with.value, Some(&hint));
        self.ctx.result = before;
        let shown = self.source(what.value.span).to_string();
        let role = format!("`{shown}` gives");
        let value = match &value.ty {
            // A function that works out the answer from the inputs.
            Type::Fn(given, gives) if !matches!(of, Type::Fn(..)) => {
                let mut same = given == &inputs;
                if let Some(effect) = &effect {
                    // The block of an open effect isn't part of its answer.
                    let expected = &effect[..inputs.len()];
                    let labels = match &value.kind {
                        ExprKind::Fn(Target::Decl(id)) => match &self.decls[*id].kind {
                            DeclKind::Fn(f) => f
                                .inputs
                                .iter()
                                .zip(expected)
                                .all(|(it, want)| it.name == want.name),
                            _ => same,
                        },
                        ExprKind::Small { inputs, .. } => {
                            inputs.iter().zip(expected).all(|(id, want)| {
                                id.is_none_or(|id| self.ctx.locals[id].name == want.name)
                            })
                        }
                        // A function value keeps its types but no input names.
                        _ => same,
                    };
                    let optional = expected
                        .get(given.len()..)
                        .is_some_and(|rest| rest.iter().all(|it| it.has_default));
                    same = inputs.starts_with(given) && optional && labels;
                    if !labels || !optional {
                        let list = expected
                            .iter()
                            .map(|it| it.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        self.error("E010", with.value.span,
                            format!("The inputs of `{shown}` are `{list}`, in that order"),
                            "keep their names and types. Only inputs at the end with defaults may be left out");
                        return wrong(span);
                    }
                }
                let same = same && (**gives == of || **gives == result);
                if !same {
                    let (got, want) = (
                        self.show(&value.ty),
                        self.show(&Type::Fn(inputs, Rc::new(result))),
                    );
                    self.error(
                        "E010",
                        with.value.span,
                        format!("This is {}, but `{shown}` is {}", a(&got), a(&want)),
                        "give a value, or a function with the same inputs and result",
                    );
                }
                value
            }
            Type::OrError(..) if value.ty == result => value,
            _ => self.fit(value, &of, Role::Other(&role)),
        };
        let at_once = matches!(&subject.kind, ExprKind::Fn(Target::Effect(id, at)) if self.reads_now(*id, *at));
        let after = after.map(|arg| {
            if let Some(name) = &arg.name {
                self.mark(name.span, || Means::Word(super::marks::AFTER));
            }
            if at_once {
                self.error(
                    "E081",
                    arg.value.span,
                    format!("`{shown}` answers at once, so its answer can't come later"),
                    "leave out `after:`",
                );
            }
            let role = Role::Input("after", "answer");
            self.value(&arg.value, &Type::Duration, role)
        });
        call(
            Target::Answer,
            simple(Type::Nil, vec![Some(subject), Some(value), after]),
            None,
            span,
        )
    }

    fn calls(&mut self, args: &'a [tree::Arg], span: Span) -> Expr {
        let [what] = args else {
            self.error(
                "E020",
                span,
                "`calls` takes the name of one function",
                "write `calls(Http.get)`",
            );
            return wrong(span);
        };
        match self.subject(&what.value) {
            Some(what) => call(
                Target::Calls,
                simple(Type::Int, vec![Some(what)]),
                None,
                span,
            ),
            None => wrong(span),
        }
    }

    fn happen(&mut self, args: &'a [tree::Arg], span: Span) -> Expr {
        if self.ctx.always {
            self.error(
                "E081",
                span,
                "`happen` works only in a `test`",
                "an `always` block only checks state and the screen",
            );
            return wrong(span);
        }
        let [what, with @ ..] = args else {
            self.error(
                "E020",
                span,
                "`happen` takes an event of an effect, and what comes with it",
                "write `happen(Push.opened, note)`",
            );
            return wrong(span);
        };
        let (event, gives) = self.event(&what.value);
        let source = self.source(what.value.span).to_string();
        let Event::Effect(id, at) = event else {
            if !gives.is_wrong() {
                self.error(
                    "E081",
                    what.value.span,
                    format!("`{source}` isn't the event of an effect"),
                    "a test does the rest itself, such as `press(\"Add\")` or `Clock.move(1s)`",
                );
            }
            return wrong(span);
        };
        let inputs = match (with, &gives) {
            ([], Type::Nil) => vec![],
            ([with], gives) if *gives != Type::Nil => {
                let role = format!("`{source}` gives");
                vec![Some(self.value(&with.value, gives, Role::Other(&role)))]
            }
            _ => {
                let (what, write) = match gives {
                    Type::Nil => ("nothing", format!("happen({source})")),
                    _ => ("one value", format!("happen({source}, value)")),
                };
                self.error(
                    "E020",
                    span,
                    format!("`{source}` comes with {what}"),
                    format!("write `{write}`"),
                );
                return wrong(span);
            }
        };
        call(
            Target::Happen(id, at),
            simple(Type::Nil, inputs),
            None,
            span,
        )
    }

    /// Whether this is `Effect.part`.
    fn is_event(&mut self, tree: &'a tree::Expr) -> bool {
        let Tree::Member { of, .. } = &tree.kind else {
            return false;
        };
        matches!(self.head(of), Some(Head::Decl(id)) if matches!(self.nodes[id], Node::Effect(_)))
    }

    /// `Sensors.roll.follow([-20: -12, 20: 12])`. What a plugin sends goes to the renderer, and no script runs for it.
    fn follows_event(&mut self, of: &'a tree::Expr, args: &'a [tree::Arg], span: Span) -> Expr {
        let (event, gives) = self.event(of);
        let Event::Effect(id, at) = event else {
            self.look_at(args, None);
            return wrong(span);
        };
        let source = self.source(of.span).to_string();
        if !matches!(gives, Type::Num | Type::Int) {
            if !gives.is_wrong() {
                self.error(
                    "E075",
                    of.span,
                    format!("`{source}` gives no number, so nothing can follow it"),
                    format!("do something with it in a block: `on {source} {{ }}`"),
                );
            }
            self.look_at(args, None);
            return wrong(span);
        }
        let [points] = args else {
            self.error(
                "E020",
                span,
                "`follow` takes its points",
                format!("write `{source}.follow([-20: -12, 20: 12])`"),
            );
            self.look_at(args, None);
            return wrong(span);
        };
        let want = Type::Map(Type::Int.into(), Type::Num.into());
        let points = self.value(&points.value, &want, Role::Other("points of `follow`"));
        let moving = Type::named(self.known.moving, &[]);
        call(
            Target::Follows(id, at),
            simple(moving, vec![Some(points)]),
            None,
            span,
        )
    }

    fn sim_errors(&mut self, args: &'a [tree::Arg], span: Span) -> Expr {
        let [what, list] = args else {
            self.error(
                "E020",
                span,
                "`s.errors` takes an effect call and a list of errors",
                "write `s.errors(Http.get, [.Offline, .TimedOut])`",
            );
            self.look_at(args, None);
            return wrong(span);
        };
        let Some(subject) = self.subject(&what.value) else {
            self.look_at(&args[1..], None);
            return wrong(span);
        };
        let ExprKind::Fn(Target::Effect(id, at)) = subject.kind else {
            let source = self.source(what.value.span);
            self.error(
                "E081",
                what.value.span,
                format!("`{source}` isn't an effect call"),
                "name an effect call without `( )`, such as `Http.get`",
            );
            self.look_at(&args[1..], None);
            return wrong(span);
        };
        let kind = match &subject.ty {
            Type::Fn(_, result) => match result.as_ref() {
                Type::OrError(_, kind) => *kind,
                _ => {
                    let source = self.source(what.value.span);
                    self.error(
                        "E081",
                        what.value.span,
                        format!("`{source}` doesn't fail with an error"),
                        "only a call whose result ends with `!` can have simulated errors",
                    );
                    self.look_at(&args[1..], None);
                    return wrong(span);
                }
            },
            _ => return wrong(span),
        };
        let want = Type::list(Type::named(kind, &[]));
        let cases = self.value(&list.value, &want, Role::Other("errors for `s.errors`"));
        call(
            Target::SimErrors(id, at),
            simple(Type::Nil, vec![Some(cases)]),
            None,
            span,
        )
    }

    fn sim_event(&mut self, args: &'a [tree::Arg], span: Span) -> Expr {
        let [what, with @ ..] = args else {
            self.error(
                "E020",
                span,
                "`s.event` takes an event of an effect, and what comes with it",
                "write `s.event(Links.opened, \"/broken\")`",
            );
            return wrong(span);
        };
        let (event, gives) = self.event(&what.value);
        let source = self.source(what.value.span).to_string();
        let Event::Effect(id, at) = event else {
            if !gives.is_wrong() {
                self.error(
                    "E081",
                    what.value.span,
                    format!("`{source}` isn't the event of an effect"),
                    "name an effect's `on` event, such as `Links.opened`",
                );
            }
            return wrong(span);
        };
        let inputs = match (with, &gives) {
            ([], Type::Nil) => vec![],
            ([with], gives) if *gives != Type::Nil => {
                let role = format!("`{source}` gives");
                vec![Some(self.value(&with.value, gives, Role::Other(&role)))]
            }
            _ => {
                let (what, write) = match gives {
                    Type::Nil => ("nothing", format!("s.event({source})")),
                    _ => ("one value", format!("s.event({source}, value)")),
                };
                self.error(
                    "E020",
                    span,
                    format!("`{source}` comes with {what}"),
                    format!("write `{write}`"),
                );
                return wrong(span);
            }
        };
        call(
            Target::SimEvent(id, at),
            simple(Type::Nil, inputs),
            None,
            span,
        )
    }

    /// `Swipe { away }`, which was read as a record: a view or a behaviour with a block of names.
    pub fn view_from_record(
        &mut self,
        id: Id,
        from: Option<&'a tree::Expr>,
        fields: &'a [tree::RecordField],
        span: Span,
    ) -> Expr {
        let shown = self.path_of(id);
        if from.is_some() || fields.iter().any(|field| !field.name.is_all(&field.value)) {
            let what = self.what(id);
            self.error(
                "E021",
                span,
                format!("`{shown}` is {what}, so it has no fields to fill in"),
                format!("write its inputs in `( )`: `{shown}(name: value)`"),
            );
            return wrong(span);
        }
        let (DeclKind::Behavior(function) | DeclKind::View(function)) = &self.decls[id].kind else {
            return wrong(span);
        };
        let inputs = function.inputs.clone();
        let mut given: Vec<Option<Expr>> = inputs.iter().map(|_| None).collect();
        let needed: Vec<String> = inputs[..inputs.len().saturating_sub(1)]
            .iter()
            .filter(|input| !input.has_default)
            .map(|input| input.name.clone())
            .collect();
        if !needed.is_empty() {
            self.error(
                "E020",
                span,
                format!("`{shown}` needs {}", all_of(&needed)),
                "",
            );
            return wrong(span);
        }
        match inputs.last().map(|input| input.ty.clone()) {
            Some(Type::Fn(types, result)) => {
                let body = self.function_here(&[], &types, &result, span, |c, _| {
                    let statements = fields
                        .iter()
                        .map(|field| {
                            let value = match c.find(&field.name.text, field.name.span) {
                                Some(Found::Local(id)) => c.local(id, field.name.span),
                                Some(Found::Decl(id)) => c.decl(id, None, field.name.span, None),
                                _ => {
                                    c.unknown(&field.name.text, field.name.span, "name");
                                    wrong(field.name.span)
                                }
                            };
                            c.unused(&value);
                            Stmt {
                                kind: StmtKind::Expr {
                                    value,
                                    handler: None,
                                },
                                span: field.name.span,
                            }
                        })
                        .collect();
                    Block {
                        statements,
                        value: None,
                        span,
                    }
                });
                *given.last_mut().expect("there is an input") = Some(body);
            }
            Some(Type::View) if fields.is_empty() => {
                let body = self.function_here(&[], &[], &Type::View, span, |_, _| Block {
                    span,
                    ..Block::default()
                });
                *given.last_mut().expect("there is an input") = Some(Expr {
                    ty: Type::View,
                    ..body
                });
            }
            _ => {
                self.error(
                    "E020",
                    span,
                    format!("`{shown}` takes no block"),
                    format!("write `{shown}()`"),
                );
                return wrong(span);
            }
        }
        call(Target::Decl(id), simple(Type::View, given), None, span)
    }

    /// Remembers which views stand in the rows of a list: without a `key` they can't keep `saved` values.
    fn rows_need_keys(&mut self, given: &Given) {
        let Some(Some(row)) = given.inputs.last() else {
            return;
        };
        let file = self.ctx.file;
        let mut found = vec![];
        match &row.kind {
            ExprKind::Small { body, .. } => super::does::each_call(body, &mut |call, span| {
                if let Target::Decl(id) = call.to {
                    found.push((id, call.of.to_vec(), file, span));
                }
            }),
            ExprKind::Fn(Target::Decl(id)) => found.push((*id, vec![], file, row.span)),
            _ => {}
        }
        self.rows.extend(found);
    }

    /// `shader(fn_name, arg: val, ..., else: .card)` -> `Brush`.
    fn shader_call(
        &mut self,
        args: &'a [tree::Arg],
        block: Option<&'a tree::Block>,
        span: Span,
    ) -> Expr {
        if block.is_some() {
            self.error(
                "E092",
                span,
                "`shader` takes no block",
                "pass a top-level pure function and `else: ..` inside `shader(...)`",
            );
            self.look_at(args, block);
            return wrong(span);
        }
        let Some(first) = args.first() else {
            self.error(
                "E092",
                span,
                "`shader` needs a function and an `else:` fallback colour",
                "write `shader(shimmer, t: over(1.2s, repeat: true), else: .card)`",
            );
            return wrong(span);
        };
        if first.name.is_some() {
            self.error(
                "E092",
                first.value.span,
                "The first argument to `shader` must be the shader function name",
                "write `shader(my_shader, ..., else: .card)`",
            );
            self.look_at(&args[1..], None);
            return wrong(span);
        }

        // Resolve the target function declaration without calling it.
        let fn_id = match &first.value.kind {
            Tree::Name(name) => match self.find(name, first.value.span) {
                Some(Found::Decl(id)) => Some(id),
                Some(_) => {
                    self.error(
                        "E092",
                        first.value.span,
                        format!("`{name}` isn't a top-level function"),
                        "define a top-level pure `fn` that returns `Color`",
                    );
                    None
                }
                None => {
                    self.unknown(name, first.value.span, "function");
                    None
                }
            },
            Tree::Member { of, name } => match self.head(of) {
                Some(Head::File(file)) => self.find_in(file, &name.text, name.span),
                _ => {
                    self.error(
                        "E092",
                        first.value.span,
                        "A shader must be a plain top-level function",
                        "pass a top-level `fn` name, not an expression or method",
                    );
                    None
                }
            },
            _ => {
                self.error(
                    "E092",
                    first.value.span,
                    "A shader must be a plain top-level function",
                    "pass a top-level `fn` name, not a closure or expression",
                );
                None
            }
        };

        let Some(fn_id) = fn_id else {
            self.look_at(&args[1..], None);
            return wrong(span);
        };
        self.mark(first.value.span, || Means::Decl(fn_id));

        let color_ty = Type::named(self.known.color, &[]);
        let rgb_ty = Type::named(self.known.rgb, &[]);
        let brush_ty = Type::named(self.known.brush, &[]);
        let effect_shader_ty = Type::named(self.known.effect_shader, &[]);
        let moving_ty = Type::named(self.known.moving, &[]);
        let sample_rgb_ty = Type::Fn(Rc::new([Type::Num, Type::Num]), Rc::new(rgb_ty.clone()));
        let sample_color_ty = Type::Fn(Rc::new([Type::Num, Type::Num]), Rc::new(color_ty.clone()));

        let (inputs, result, generics_empty, fn_kind, has_scope, shown) = {
            let decl = &self.decls[fn_id];
            let shown = self.path_of(fn_id);
            match &decl.kind {
                DeclKind::Fn(f) => (
                    f.inputs.clone(),
                    f.result.clone(),
                    f.generics.is_empty(),
                    f.kind,
                    decl.scope.is_some(),
                    shown,
                ),
                _ => {
                    let what = self.what(fn_id);
                    self.error(
                        "E092",
                        first.value.span,
                        format!("`{shown}` is {what}, not a function"),
                        "pass a pure `fn` that returns `Color`",
                    );
                    self.look_at(&args[1..], None);
                    return wrong(span);
                }
            }
        };

        if !generics_empty || has_scope || fn_kind != tree::FnKind::Plain {
            self.error(
                "E092",
                first.value.span,
                format!("`{shown}` can't be used as a shader"),
                "use a plain top-level `fn` without generics, `single`, `worker`, or `in Scope`",
            );
            self.look_at(&args[1..], None);
            return wrong(span);
        }
        if result != color_ty && result != rgb_ty {
            let got = self.show(&result);
            self.error(
                "E092",
                first.value.span,
                format!(
                    "Shader `{shown}` returns `{got}`, but a shader must return `Rgb` or `Color`"
                ),
                "change its return type to `-> Rgb` or `-> Color`",
            );
        }

        // Validate parameter list of the shader function.
        let mut is_effect = false;
        let mut uniforms: Vec<(usize, String, ShaderUniformKind, bool)> = Vec::new();
        for (idx, input) in inputs.iter().enumerate() {
            if input.name == "sample" {
                if input.ty == sample_rgb_ty || input.ty == sample_color_ty {
                    is_effect = true;
                } else {
                    self.error(
                        "E092",
                        input.span,
                        format!("Effect shader `sample` input of `{shown}` must have type `(num, num) -> Rgb`"),
                        "write `sample: (num, num) -> Rgb`",
                    );
                }
                continue;
            }
            if crate::shader::is_auto_param(&input.name) {
                if input.ty != Type::Num {
                    self.error(
                        "E092",
                        input.span,
                        format!(
                            "Shader coordinate `{}` of `{shown}` must have type `num`",
                            input.name
                        ),
                        format!("write `{}: num`", input.name),
                    );
                }
                continue;
            }
            let kind = match &input.ty {
                Type::Num => Some(ShaderUniformKind::Num),
                Type::Int => Some(ShaderUniformKind::Int),
                Type::Bool => Some(ShaderUniformKind::Bool),
                Type::Named(id, of)
                    if (*id == self.known.color || *id == self.known.rgb) && of.is_empty() =>
                {
                    Some(ShaderUniformKind::Color)
                }
                _ => None,
            };
            match kind {
                Some(kind) => uniforms.push((idx, input.name.clone(), kind, input.has_default)),
                None => {
                    let got = self.show(&input.ty);
                    self.error(
                        "E092",
                        input.span,
                        format!(
                            "Shader input `{}` of `{shown}` has type `{got}`, which shaders don't support",
                            input.name
                        ),
                        "shader inputs can be `num`, `int`, `bool` or `Color`",
                    );
                }
            }
        }

        if uniforms.len() > crate::shader::MAX_UNIFORMS {
            self.error(
                "E092",
                first.value.span,
                format!(
                    "Shader `{shown}` has {} inputs besides coordinates; at most {} are allowed",
                    uniforms.len(),
                    crate::shader::MAX_UNIFORMS
                ),
                "pass fewer inputs to the shader function",
            );
        }

        // Check named arguments passed to `shader(...)`.
        let mut given: Vec<Option<Expr>> = (0..uniforms.len()).map(|_| None).collect();
        let mut seen_names: std::collections::HashMap<String, Span> =
            std::collections::HashMap::new();
        let mut fallback: Option<Expr> = None;

        for arg in &args[1..] {
            let Some(name) = &arg.name else {
                self.error(
                    "E092",
                    arg.value.span,
                    "Arguments to `shader` after the function must be named",
                    "write `name: value`, and include `else: .card`",
                );
                continue;
            };
            if let Some(&prev) = seen_names.get(&name.text) {
                let file = self.ctx.file;
                self.error(
                    "E005",
                    name.span,
                    format!("`{}` is given twice", name.text),
                    "leave out one of them",
                )
                .note(file, prev, "the first one is here");
                continue;
            }
            seen_names.insert(name.text.clone(), name.span);

            if name.text == "else" {
                if is_effect {
                    self.error(
                        "E092",
                        name.span,
                        "An effect shader needs no `else:` colour (older phones simply skip the effect)",
                        "leave `else:` out of `shader(...)`",
                    );
                    continue;
                }
                let val = self.value(
                    &arg.value,
                    &color_ty,
                    Role::Other("`else` of `shader` takes"),
                );
                if matches!(val.ty, Type::Private(_)) {
                    self.error(
                        "E092",
                        arg.value.span,
                        "A shader's `else:` fallback can't be `private`",
                        "pass a non-private colour",
                    );
                }
                fallback = Some(val);
                continue;
            }
            if crate::shader::is_auto_param(&name.text) || name.text == "sample" {
                self.error(
                    "E092",
                    name.span,
                    format!(
                        "`{}` is filled in per pixel by the renderer, so don't pass it to `shader`",
                        name.text
                    ),
                    "leave it out of `shader(...)`",
                );
                continue;
            }
            let Some(pos) = uniforms.iter().position(|u| u.1 == name.text) else {
                let names: Vec<String> = uniforms.iter().map(|u| u.1.clone()).collect();
                let fix = match closest(&name.text, names.iter().map(String::as_str)) {
                    Some(close) => format!("write `{close}:`"),
                    None if names.is_empty() => "this shader takes only `else:`".into(),
                    None => format!("it takes {} and `else`", all_of(&names)),
                };
                self.error(
                    "E092",
                    name.span,
                    format!("Shader `{shown}` has no input called `{}`", name.text),
                    fix,
                );
                continue;
            };
            let (_, _, kind, _) = &uniforms[pos];
            let val = match kind {
                ShaderUniformKind::Num => {
                    // Accept `num` (or `int` coerced to `num`) OR a `Moving` track.
                    let raw = self.infer_in(
                        &arg.value,
                        super::signs::Choice::Look(&moving_ty, &name.text),
                    );
                    let raw = self.handled(raw);
                    let raw = self.look_number(raw, &moving_ty);
                    self.fit(raw, &moving_ty, Role::Field(&name.text, &shown))
                }
                ShaderUniformKind::Int => {
                    self.value(&arg.value, &Type::Int, Role::Field(&name.text, &shown))
                }
                ShaderUniformKind::Bool => {
                    self.value(&arg.value, &Type::Bool, Role::Field(&name.text, &shown))
                }
                ShaderUniformKind::Color => {
                    self.value(&arg.value, &color_ty, Role::Field(&name.text, &shown))
                }
            };
            if matches!(val.ty, Type::Private(_)) {
                self.error(
                    "E092",
                    arg.value.span,
                    format!("Shader input `{}` can't be `private`", name.text),
                    "keep private values out of shaders",
                );
            }
            given[pos] = Some(val);
        }

        // Check missing required uniforms.
        for (pos, (_, uname, _, has_default)) in uniforms.iter().enumerate() {
            if given[pos].is_none() && !has_default {
                self.error(
                    "E092",
                    span,
                    format!("Shader `{shown}` needs `{uname}:`"),
                    format!("pass `{uname}: ..` inside `shader(...)`"),
                );
            }
        }

        let fallback = if is_effect {
            expr(ExprKind::Int(0), color_ty.clone(), span)
        } else {
            match fallback {
                Some(fb) => fb,
                None => {
                    self.error(
                        "E092",
                        span,
                        "`shader` requires an `else:` fallback colour",
                        "add `else: .card` for phones below Android 13 or if a shader is refused",
                    );
                    wrong(span)
                }
            }
        };

        self.shader_uses.push((fn_id, self.ctx.file, span));

        let shader_args = uniforms
            .into_iter()
            .zip(given)
            .map(|((input, _, kind, _), value)| ShaderArg { input, kind, value })
            .collect();

        expr(
            ExprKind::Shader(ShaderCall {
                func: fn_id,
                args: shader_args,
                fallback: Box::new(fallback),
            }),
            if is_effect {
                effect_shader_ty
            } else {
                brush_ty
            },
            span,
        )
    }
}

fn unnamed(ty: Type) -> Input {
    Input {
        name: String::new(),
        span: Span::default(),
        ty,
        key: false,
        outside: None,
        has_default: false,
        default: std::cell::OnceCell::new(),
    }
}

/// Whether two types are the same, where a `T` of the function `id` stands for any type.
fn alike(id: Id, want: &Type, got: &Type) -> bool {
    let both = |want: &Rc<Type>, got: &Rc<Type>| alike(id, want, got);
    match (want.open().0, got.open().0) {
        (Type::Generic(of, _), _) if *of == id => true,
        (_, Type::Open(_) | Type::Wrong) => true,
        (Type::List(want), Type::List(got)) | (Type::Maybe(want), Type::Maybe(got)) => {
            both(want, got)
        }
        (Type::Map(key, want), Type::Map(key2, got)) => both(key, key2) && both(want, got),
        (Type::Named(a, of), Type::Named(b, of2)) => {
            a == b
                && of
                    .iter()
                    .zip(of2.iter())
                    .all(|(want, got)| alike(id, want, got))
        }
        (Type::Fn(inputs, result), Type::Fn(inputs2, result2)) => {
            let mut all = inputs.iter().zip(inputs2.iter());
            inputs.len() == inputs2.len()
                && all.all(|(want, got)| alike(id, want, got))
                && both(result, result2)
        }
        (want, got) => want == got,
    }
}

/// `.title`, or an `if` that chooses between such names.
fn is_look_name(tree: &tree::Expr) -> bool {
    match &tree.kind {
        Tree::Dot(name) => name.text.starts_with(|c: char| c.is_ascii_lowercase()),
        Tree::Paren(of) => is_look_name(of),
        Tree::If { branches, otherwise } => branches
            .iter()
            .map(|branch| &branch.body)
            .chain(otherwise)
            .all(|block| {
                matches!(block.statements.as_slice(), [tree::Stmt { kind: tree::StmtKind::Expr { value, handler: None }, .. }] if is_look_name(value))
            }),
        Tree::Match { arms, .. } => arms
            .iter()
            .all(|arm| matches!(&arm.body, tree::SmallBody::Expr(value) if is_look_name(value))),
        _ => false,
    }
}

/// The first name with a dot in what `is_look_name` found.
fn dot_name(tree: &tree::Expr) -> Option<&str> {
    match &tree.kind {
        Tree::Dot(name) => Some(&name.text),
        Tree::Paren(of) => dot_name(of),
        Tree::If { branches, .. } => match &branches.first()?.body.statements.first()?.kind {
            tree::StmtKind::Expr { value, .. } => dot_name(value),
            _ => None,
        },
        Tree::Match { arms, .. } => match &arms.first()?.body {
            tree::SmallBody::Expr(value) => dot_name(value),
            _ => None,
        },
        _ => None,
    }
}

/// Values that need to know what they are for.
fn is_late(arg: Arg) -> bool {
    let Arg::Tree(tree) = arg else { return true };
    match &tree.kind {
        Tree::Small { .. } | Tree::Dot(_) | Tree::Nil => true,
        Tree::Call { of, .. } => matches!(of.kind, Tree::Dot(_)),
        Tree::List(items) => items.is_empty(),
        Tree::Map(items) => items.is_empty(),
        Tree::Paren(of) => is_late(Arg::Tree(of)),
        _ => false,
    }
}

/// Whether a text has something private in it.
fn is_secret(text: &Expr) -> bool {
    let secret = |piece: &Piece| matches!(piece, Piece::Value(value) if value.ty.open().1);
    matches!(&text.kind, ExprKind::Text(pieces) if pieces.iter().any(secret))
}

/// What a call gives when something private went in. Whether it failed isn't private.
fn private_result(ty: Type) -> Type {
    match ty {
        Type::OrError(of, kind) => Type::OrError(Rc::new(Type::private((*of).clone())), kind),
        Type::Nil => Type::Nil,
        ty => Type::private(ty),
    }
}
