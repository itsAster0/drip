//! Operators, choices and failing.

use super::marks::Means;
use super::values::{Role, a, capital, expr, wrong};
use super::{Checker, Node, all_of, count};
use crate::error::Span;
use crate::tree::{self, Binary, ExprKind as Tree, Unary};
use crate::typed::*;

pub(crate) fn sign(with: Binary) -> &'static str {
    match with {
        Binary::Mul => "*",
        Binary::Div => "/",
        Binary::Rem => "%",
        Binary::Add => "+",
        Binary::Sub => "-",
        Binary::Range => "..",
        Binary::Less => "<",
        Binary::LessEqual => "<=",
        Binary::More => ">",
        Binary::MoreEqual => ">=",
        Binary::Equal => "==",
        Binary::NotEqual => "!=",
        Binary::And => "&&",
        Binary::Or => "||",
        Binary::OrElse => "??",
        Binary::Else => "else",
    }
}

/// An `enum`, the types of its `T`s, and whether the value is private.
type Cases = (Id, std::rc::Rc<[Type]>, bool);

/// Each branch accepts the same shorthand as the whole expression.
#[derive(Clone, Copy)]
pub(super) enum Choice<'t> {
    Statement,
    Value(Option<&'t Type>),
    Look(&'t Type, &'t str),
    Fail(&'t Type),
}

impl<'t> Choice<'t> {
    pub(super) fn hint(self) -> Option<&'t Type> {
        match self {
            Self::Statement => None,
            Self::Value(hint) => hint,
            Self::Look(ty, _) | Self::Fail(ty) => Some(ty),
        }
    }
}

impl<'a> Checker<'a> {
    pub fn unary(
        &mut self,
        with: Unary,
        of: &'a tree::Expr,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        if with == Unary::Not {
            let of = self.condition(of);
            if !self.gives_value(&of, "!") {
                return wrong(span);
            }
            let ty = of.ty.clone();
            return expr(ExprKind::Unary(with, Box::new(of)), ty, span);
        }
        let of = self.plain(of, hint);
        if !self.gives_value(&of, "-") {
            return wrong(span);
        }
        let ty = self.known(&of.ty);
        match (&of.kind, ty.open().0) {
            (ExprKind::Int(number), _) => expr(ExprKind::Int(number.wrapping_neg()), ty, span),
            (ExprKind::Num(number), _) => expr(ExprKind::Num(-number), ty, span),
            (_, Type::Wrong | Type::Never) => wrong(span),
            (_, Type::Int | Type::Num | Type::Duration) => {
                expr(ExprKind::Unary(with, Box::new(of)), ty, span)
            }
            _ => {
                let shown = self.show(&ty);
                self.error(
                    "E028",
                    span,
                    format!("`-` works on numbers, and this is {}", a(&shown)),
                    "",
                );
                wrong(span)
            }
        }
    }

    /// A value that has to be a `bool`. It can be private: what an `if` does then isn't followed.
    pub fn condition(&mut self, tree: &'a tree::Expr) -> Expr {
        let value = self.infer(tree, Some(&Type::Bool));
        if value.ty == Type::private(Type::Bool) {
            return value;
        }
        self.fit(value, &Type::Bool, Role::Condition)
    }

    pub(super) fn binary(
        &mut self,
        with: Binary,
        left: &'a tree::Expr,
        right: &'a tree::Expr,
        choice: Choice<'_>,
        span: Span,
    ) -> Expr {
        match with {
            Binary::And | Binary::Or => {
                let left = self.condition(left);
                // The right side counts only when the left is true, or false for `||`.
                let there = self.ctx.there.len();
                let facts = self.facts(&left, with == Binary::And);
                self.ctx.there.extend(facts);
                let right = self.condition(right);
                self.ctx.there.truncate(there);
                if !self.gives_value(&left, sign(with)) || !self.gives_value(&right, sign(with)) {
                    return wrong(span);
                }
                let private = left.ty.open().1 || right.ty.open().1;
                return self.sign(with, left, right, Type::Bool, private, span);
            }
            Binary::Range => {
                let role = Role::Other("a range goes over whole numbers, so this has to be");
                let left = self.value(left, &Type::Int, role);
                let right = self.value(right, &Type::Int, role);
                if !self.gives_value(&left, sign(with)) || !self.gives_value(&right, sign(with)) {
                    return wrong(span);
                }
                return self.sign(with, left, right, Type::list(Type::Int), false, span);
            }
            Binary::OrElse => return self.or_else(left, right, choice, span),
            Binary::Else => return self.else_value(left, right, choice, span),
            _ => {}
        }
        // `.Failed == err`: the side that says the type goes first.
        let swap = matches!(left.kind, Tree::Dot(_));
        let (first, second) = if swap { (right, left) } else { (left, right) };
        let first = self.plain(first, None);
        let compares = matches!(with, Binary::Equal | Binary::NotEqual);
        let hint = Some(self.known(&first.ty)).filter(|ty| compares || !ty.is_wrong());
        let place = second.span;
        let second = self.plain(second, hint.as_ref().filter(|_| compares));
        // Next to a sign, the type of the other side is what fits best.
        self.probe(place, hint.as_ref());
        let (left, right) = if swap {
            (second, first)
        } else {
            (first, second)
        };
        let private = left.ty.open().1 || right.ty.open().1;
        let (l, r) = (left.ty.open().0.clone(), right.ty.open().0.clone());
        if !self.gives_value(&left, sign(with)) || !self.gives_value(&right, sign(with)) {
            return wrong(span);
        }
        if l.is_wrong() || r.is_wrong() {
            return wrong(span);
        }
        if compares {
            return self.compare(with, left, right, private, span);
        }
        for side in [&left, &right] {
            if matches!(side.ty.open().0, Type::Maybe(_) | Type::Nil) {
                let source = self.source(side.span);
                self.error(
                    "E013",
                    side.span,
                    format!(
                        "`{source}` can be `nil`, and `{}` needs a value",
                        sign(with)
                    ),
                    format!(
                        "write `({source} ?? 0)` for another value, or look inside with `if let`"
                    ),
                );
                return wrong(span);
            }
        }
        let number = |ty: &Type| matches!(ty, Type::Int | Type::Num);
        let result = match (with, &l, &r) {
            (Binary::Less | Binary::LessEqual | Binary::More | Binary::MoreEqual, l, r) => {
                let same = l == r || number(l) && number(r);
                (same && self.has_ability(l, Ability::Order)).then_some(Type::Bool)
            }
            (Binary::Div, l, r) if number(l) && number(r) => Some(Type::Num),
            (Binary::Add | Binary::Sub | Binary::Mul | Binary::Rem, Type::Int, Type::Int) => {
                Some(Type::Int)
            }
            (_, l, r) if number(l) && number(r) => Some(Type::Num),
            (Binary::Sub, Type::Time, Type::Time)
            | (Binary::Add | Binary::Sub | Binary::Rem, Type::Duration, Type::Duration) => {
                Some(Type::Duration)
            }
            (Binary::Add | Binary::Sub, Type::Time, Type::Duration)
            | (Binary::Add, Type::Duration, Type::Time) => Some(Type::Time),
            (Binary::Mul, Type::Duration, r) if number(r) => Some(Type::Duration),
            (Binary::Mul, l, Type::Duration) if number(l) => Some(Type::Duration),
            (Binary::Div, Type::Duration, r) if number(r) => Some(Type::Duration),
            (Binary::Div, Type::Duration, Type::Duration) => Some(Type::Num),
            _ => None,
        };
        let Some(result) = result else {
            self.wrong_sign(with, &left, &right, span);
            return wrong(span);
        };
        // Numbers of two kinds become `num`, and `/` works on those only.
        let as_num =
            number(&l) && number(&r) && (with == Binary::Div || l == Type::Num || r == Type::Num);
        let (left, right) = if as_num {
            (self.as_num(left), self.as_num(right))
        } else {
            (left, right)
        };
        self.sign(with, left, right, result, private, span)
    }

    /// Reports a side such as `fail("why")`, which leaves before the sign has anything to work on.
    fn gives_value(&mut self, value: &Expr, sign: &str) -> bool {
        // What was reported already has the same type.
        if value.ty != Type::Never || matches!(value.kind, ExprKind::Wrong) {
            return true;
        }
        self.error(
            "E028",
            value.span,
            format!("This leaves without a value, and `{sign}` needs one"),
            if sign == "??" {
                "leave where the value gets its name, as in `let n = maybe else { fail(\"why\") }`"
            } else if sign == "else" {
                "put it in braces: `else { .. }`"
            } else {
                "leave before this line, as in `if n < 0 { fail(\"why\") }`, or give a value here"
            },
        );
        false
    }

    fn as_num(&self, value: Expr) -> Expr {
        let (ty, private) = value.ty.open();
        if *ty != Type::Int {
            return value;
        }
        let want = if private {
            Type::private(Type::Num)
        } else {
            Type::Num
        };
        self.convert(value, &want).unwrap_or_else(|value| value)
    }

    fn sign(
        &self,
        with: Binary,
        left: Expr,
        right: Expr,
        ty: Type,
        private: bool,
        span: Span,
    ) -> Expr {
        let ty = if private { Type::private(ty) } else { ty };
        expr(
            ExprKind::Binary(with, Box::new(left), Box::new(right)),
            ty,
            span,
        )
    }

    fn compare(
        &mut self,
        with: Binary,
        left: Expr,
        right: Expr,
        private: bool,
        span: Span,
    ) -> Expr {
        // Both become the type of the one that takes the other: `num` for an `int`, `T?` for a `T`.
        let plain = |value: Expr| {
            let ty = value.ty.open().0.clone();
            Expr { ty, ..value }
        };
        let (left, right) = (plain(left), plain(right));
        let (l, r) = (left.ty.clone(), right.ty.clone());
        // Whether something is `nil` can be told without comparing what is inside.
        let nil = [&left, &right]
            .iter()
            .any(|side| matches!(side.kind, ExprKind::Nil));
        // The same goes for a case without a value.
        let case =
            |side: &Expr| matches!(&side.kind, ExprKind::Case { values, .. } if values.is_empty());
        let only_which = nil || case(&left) || case(&right);
        let private =
            private || !only_which && (self.compares_private(&l) || self.compares_private(&r));
        for (ty, side) in [(&l, &left), (&r, &right)] {
            if !nil && !self.has_ability(ty, Ability::Equal) {
                let shown = self.show(ty);
                let inside = match ty {
                    Type::Maybe(of) | Type::List(of) => of,
                    ty => ty,
                };
                let fix = if matches!(inside, Type::Generic(..)) {
                    let name = self.show(inside);
                    format!("write `{name}: Equal` where `{name}` is declared")
                } else {
                    String::new()
                };
                self.error(
                    "E019",
                    side.span,
                    format!(
                        "{} can't be compared with `{}`",
                        capital(&a(&shown)),
                        sign(with)
                    ),
                    fix,
                );
                return wrong(span);
            }
        }
        if matches!((&l, &r), (Type::Nil, ty) | (ty, Type::Nil) if !matches!(ty, Type::Maybe(_) | Type::Nil))
        {
            let side = if l == Type::Nil { &right } else { &left };
            let source = self.source(side.span);
            let always = if with == Binary::Equal {
                "false"
            } else {
                "true"
            };
            self.error(
                "E028",
                span,
                format!("`{source}` is never `nil`, so this is always `{always}`"),
                "leave out the test",
            );
            return wrong(span);
        }
        let (left, right) = match self.convert(right, &l) {
            Ok(right) => (left, right),
            Err(right) => match self.convert(left, &r) {
                Ok(left) => (left, right),
                Err(left) => {
                    let (l, r) = (self.show(&l), self.show(&r));
                    let (first, second) = (self.source(left.span), self.source(right.span));
                    let mut fix = String::new();
                    let inside = |c: &Self, ty: &Type| match ty {
                        Type::Named(id, _) => c.inside.get(id).cloned(),
                        _ => None,
                    };
                    if inside(self, &left.ty).as_ref() == Some(&right.ty) {
                        fix = format!("write `{l}({second})`, or `{first}.raw`");
                    } else if inside(self, &right.ty).as_ref() == Some(&left.ty) {
                        fix = format!("write `{r}({first})`, or `{second}.raw`");
                    }
                    self.error(
                        "E010",
                        span,
                        format!("{} and {} are never equal", capital(&a(&l)), a(&r)),
                        fix,
                    );
                    return wrong(span);
                }
            },
        };
        self.sign(with, left, right, Type::Bool, private, span)
    }

    fn wrong_sign(&mut self, with: Binary, left: &Expr, right: &Expr, span: Span) {
        let (l, r) = (left.ty.open().0, right.ty.open().0);
        let shown = sign(with);
        if with == Binary::Add && (*l == Type::Text || *r == Type::Text) {
            let text = self
                .joined(left)
                .zip(self.joined(right))
                .map(|(l, r)| format!("\"{l}{r}\""));
            let fix = match &text {
                Some(text) => format!("write `{text}`"),
                None => "write `\"{a}{b}\"`".to_string(),
            };
            let error = self.error("E028", span, "`+` doesn't join text", fix);
            if let Some(text) = text {
                error.edit(span, text);
            }
            return;
        }
        let (left_type, right_type) = (self.show(l), self.show(r));
        let fix = match (with, l, r) {
            (Binary::Add | Binary::Sub, Type::Date, Type::Duration) => {
                let days = if with == Binary::Sub { "-1" } else { "1" };
                format!("write `day.plus(days: {days})` for a calendar day. `1d` means 24 hours")
            }
            (Binary::Sub, Type::Date, Type::Date) => {
                "write `start.days_until(end)` for the number of calendar days".to_string()
            }
            (_, Type::Time, Type::Time) => "`time - time` gives a `duration`".to_string(),
            (_, Type::Duration, Type::Int | Type::Num)
            | (_, Type::Int | Type::Num, Type::Duration) => {
                let number = if *l == Type::Duration { right } else { left };
                let source = self.source(number.span);
                match number.kind {
                    ExprKind::Int(_) => format!("write `{source}s`, or the unit that you mean"),
                    _ => format!("say which unit the number has, as in `{source} * 1s`"),
                }
            }
            (_, Type::Generic(..), _) => {
                format!("write `{left_type}: Order`, or take a function that gives a number")
            }
            _ if self.inside.contains_key(&id_of(l)) || self.inside.contains_key(&id_of(r)) => {
                "take the value inside with `.raw`".to_string()
            }
            _ => String::new(),
        };
        let message = if left_type == right_type {
            format!("`{shown}` doesn't work on two values of the type `{left_type}`")
        } else {
            format!(
                "`{shown}` doesn't work on {} and {}",
                a(&left_type),
                a(&right_type)
            )
        };
        self.error("E028", span, message, fix);
    }

    /// The value as a part of a text: `Hello ` for `"Hello "` and `{name}` for a name.
    fn joined(&self, value: &Expr) -> Option<String> {
        let source = self.source(value.span);
        if source.contains('\n') {
            return None;
        }
        if matches!(value.kind, ExprKind::Text(_)) && source.len() >= 2 && source.starts_with('"') {
            return Some(source[1..source.len() - 1].to_string());
        }
        let plain = matches!(
            value.ty.open().0,
            Type::Text
                | Type::Int
                | Type::Num
                | Type::Bool
                | Type::Duration
                | Type::Time
                | Type::Date
        );
        plain.then(|| format!("{{{source}}}"))
    }

    fn or_else(
        &mut self,
        left: &'a tree::Expr,
        right: &'a tree::Expr,
        choice: Choice<'_>,
        span: Span,
    ) -> Expr {
        let left_hint = choice.hint().map(|ty| Type::maybe(ty.clone()));
        let left = self.infer(left, left_hint.as_ref());
        if !self.gives_value(&left, "??") {
            return wrong(span);
        }
        let ty = self.known(&left.ty);
        let (inner, private) = ty.open();
        let of = match inner {
            Type::Maybe(of) => (**of).clone(),
            Type::OrError(..) => {
                let source = self.source(left.span);
                let text_of_file = self.texts[self.ctx.file];
                let edit = find_word_between(text_of_file, left.span.end, right.span.start, "??")
                    .map(|op| {
                        let bytes = text_of_file.as_bytes();
                        let pad_before = op.start > 0 && !bytes[op.start - 1].is_ascii_whitespace();
                        let pad_after =
                            op.end < bytes.len() && !bytes[op.end].is_ascii_whitespace();
                        let text = match (pad_before, pad_after) {
                            (true, true) => " else ",
                            (true, false) => " else",
                            (false, true) => "else ",
                            (false, false) => "else",
                        };
                        (op, text)
                    });
                let error = self.error(
                    "E015",
                    span,
                    format!("`{source}` can fail, and `??` is only for `T?`"),
                    "write `else` instead of `??`",
                );
                if let Some((op, text)) = edit {
                    error.edit(op, text);
                }
                return wrong(span);
            }
            ty if ty.is_wrong() => {
                self.plain(right, Some(&Type::Wrong));
                return wrong(span);
            }
            _ => {
                let source = self.source(left.span);
                self.error(
                    "E015",
                    span,
                    format!("`{source}` is never `nil`, so `??` does nothing"),
                    "leave out the `??` and what follows",
                )
                .edit(
                    Span {
                        start: left.span.end,
                        end: span.end,
                    },
                    "",
                );
                return wrong(span);
            }
        };
        let rgb = Type::named(self.known.rgb, &[]);
        let color = Type::named(self.known.color, &[]);
        let bare = |ty: &Type| match ty.open().0 {
            Type::Maybe(of) => of.open().0.clone(),
            ty => ty.clone(),
        };
        let right = match choice {
            Choice::Look(ty, _) if *ty == of => {
                let value = self.infer_in(right, choice);
                let value = self.handled(value);
                self.look_number(value, ty)
            }
            // A colour of the theme fits there too, unless an `Rgb` is wanted.
            _ if of == rgb && choice.hint().is_none_or(|ty| bare(ty) != rgb) => {
                self.plain(right, Some(&color))
            }
            _ => self.plain(right, Some(&of)),
        };
        if !self.gives_value(&right, "??") {
            return wrong(span);
        }
        let other = self.known(&right.ty);
        let private = private || other.open().1;
        // `a ?? b ?? 0`: the middle one can be missing too.
        let other = other.open().0.clone();
        let mut left = left;
        let of = match (&of, &other) {
            (Type::Int, Type::Num) => {
                // An `int` that may be missing becomes a `num` that may be.
                let ty = Type::maybe(Type::Num);
                left = expr(ExprKind::ToNum(Box::new(left)), ty, span);
                Type::Num
            }
            (of, other) if *of == rgb && bare(other) == color => {
                let ty = Type::maybe(color.clone());
                let private = left.ty.open().1;
                left.ty = if private { Type::private(ty) } else { ty };
                color
            }
            _ => of,
        };
        let want = if matches!(other, Type::Maybe(_) | Type::Nil) {
            Type::maybe(of)
        } else {
            of
        };
        let left_plain = !left.ty.open().1 || self.plain.contains(&(self.ctx.file, left.span));
        let right_plain = !right.ty.open().1 || self.plain.contains(&(self.ctx.file, right.span));
        let want = if private { Type::private(want) } else { want };
        let role = Role::Other("what stands before the `??` is");
        let right = self.fit(right, &want, role);
        if right.ty.is_wrong() {
            return wrong(span);
        }
        if matches!(want, Type::Private(_)) && left_plain && right_plain {
            self.plain.insert((self.ctx.file, span));
        }
        self.sign(Binary::OrElse, left, right, want, false, span)
    }

    fn else_value(
        &mut self,
        left: &'a tree::Expr,
        right: &'a tree::Expr,
        choice: Choice<'_>,
        span: Span,
    ) -> Expr {
        let left = self.infer(left, choice.hint());
        if !self.gives_value(&left, "else") {
            return wrong(span);
        }
        let ty = self.known(&left.ty);
        let (inner, left_private) = ty.open();
        let (of, of_private) = match inner {
            Type::OrError(of, _) => {
                let (inner, private) = of.open();
                (inner.clone(), private)
            }
            Type::Maybe(_) => {
                let source = self.source(left.span);
                let text_of_file = self.texts[self.ctx.file];
                let edit = find_word_between(text_of_file, left.span.end, right.span.start, "else")
                    .map(|op| {
                        let gap = &text_of_file[left.span.end..op.start];
                        if gap.contains('\n') && !gap.contains("//") {
                            (
                                Span {
                                    start: left.span.end,
                                    end: op.end,
                                },
                                " ??",
                            )
                        } else {
                            (op, "??")
                        }
                    });
                let error = self.error(
                    "E015",
                    span,
                    format!("`{source}` is only `nil`, not an error. Use `??` for another value"),
                    "write `??` instead of `else`",
                );
                if let Some((op, text)) = edit {
                    error.edit(op, text);
                }
                return wrong(span);
            }
            ty if ty.is_wrong() => {
                self.plain(right, Some(&Type::Wrong));
                return wrong(span);
            }
            _ => {
                let source = self.source(left.span);
                self.error(
                    "E015",
                    span,
                    format!("`{source}` can't fail, so the `else` does nothing"),
                    "leave out the `else` and what follows",
                )
                .edit(
                    Span {
                        start: left.span.end,
                        end: span.end,
                    },
                    "",
                );
                return wrong(span);
            }
        };
        let right_hint = match &of {
            Type::Maybe(inner) => (**inner).clone(),
            _ => of.clone(),
        };
        let right = match choice {
            Choice::Look(ty, _) if *ty == of => {
                let value = self.infer_in(right, choice);
                let value = self.handled(value);
                self.look_number(value, ty)
            }
            _ => self.plain(right, Some(&right_hint)),
        };
        if !self.gives_value(&right, "else") {
            return wrong(span);
        }
        let other_ty = self.known(&right.ty);
        let private = left_private || of_private || other_ty.open().1;
        let other = other_ty.open().0.clone();
        let of = match (&of, &other) {
            (Type::Int, Type::Num) => Type::Num,
            (Type::Int, Type::Maybe(inner)) if **inner == Type::Num => Type::Num,
            (Type::Maybe(a), Type::Num) if **a == Type::Int => Type::maybe(Type::Num),
            (Type::Maybe(a), Type::Maybe(b)) if **a == Type::Int && **b == Type::Num => {
                Type::maybe(Type::Num)
            }
            _ => of,
        };
        let want = match (&of, &other) {
            (Type::Nil | Type::Maybe(_), _) => of,
            (_, Type::Maybe(_) | Type::Nil) => Type::maybe(of),
            _ => of,
        };
        let left_plain =
            !(left_private || of_private) || self.plain.contains(&(self.ctx.file, left.span));
        let right_plain = !right.ty.open().1 || self.plain.contains(&(self.ctx.file, right.span));
        let want = if private { Type::private(want) } else { want };
        let role = Role::Other("what stands before the `else` is");
        let right = self.fit(right, &want, role);
        if right.ty.is_wrong() {
            return wrong(span);
        }
        if matches!(want, Type::Private(_)) && left_plain && right_plain {
            self.plain.insert((self.ctx.file, span));
        }
        self.sign(Binary::Else, left, right, want, false, span)
    }

    // What a test shows.

    /// Locals of the type `T?` that are there when this is true, or when it's false. Only what can't change meanwhile: a `let`
    /// and an input. A proposal from the plan. To take it out, give back nothing here.
    pub fn facts(&self, value: &Expr, when: bool) -> Vec<LocalId> {
        match &value.kind {
            ExprKind::Binary(with @ (Binary::Equal | Binary::NotEqual), left, right) => {
                let local = match (&left.kind, &right.kind) {
                    (ExprKind::Local(id), ExprKind::Nil) | (ExprKind::Nil, ExprKind::Local(id)) => {
                        *id
                    }
                    _ => return vec![],
                };
                let fixed = matches!(
                    self.ctx.locals[local].kind,
                    LocalKind::Let | LocalKind::Input
                );
                if fixed && (*with == Binary::NotEqual) == when {
                    vec![local]
                } else {
                    vec![]
                }
            }
            ExprKind::Binary(Binary::And, left, right) if when => {
                let mut facts = self.facts(left, when);
                facts.extend(self.facts(right, when));
                facts
            }
            ExprKind::Binary(Binary::Or, left, right) if !when => {
                let mut facts = self.facts(left, when);
                facts.extend(self.facts(right, when));
                facts
            }
            ExprKind::Unary(Unary::Not, of) => self.facts(of, !when),
            _ => vec![],
        }
    }

    // Choices.

    pub(super) fn if_(
        &mut self,
        branches: &'a [tree::Branch],
        otherwise: Option<&'a tree::Block>,
        choice: Choice<'_>,
        span: Span,
    ) -> Expr {
        let (visible, there) = (self.ctx.visible.len(), self.ctx.there.len());
        let mut done = vec![];
        for branch in branches {
            let scope = (self.ctx.visible.len(), self.ctx.there.len());
            let condition = match &branch.condition {
                tree::Condition::Is(value) => Condition::Is(self.condition(value)),
                tree::Condition::Let(name, value) => {
                    let value = self.plain(value, None);
                    let ty = self.known(&value.ty);
                    let of = match ty.open() {
                        (Type::Maybe(of), true) => Type::private((**of).clone()),
                        (Type::Maybe(of), false) => (**of).clone(),
                        (ty, _) if ty.is_wrong() => Type::Wrong,
                        _ => {
                            let source = self.source(value.span);
                            self.error(
                                "E015",
                                value.span,
                                format!("`{source}` is never `nil`, so `if let` asks nothing"),
                                format!("write `let {} = {source}`", name.text),
                            );
                            Type::Wrong
                        }
                    };
                    let local = self.add_local(name, of, LocalKind::Let);
                    Condition::Let(local.unwrap_or(0), value)
                }
                tree::Condition::Case(pattern, value) => {
                    let value = self.plain(value, None);
                    let of = self.cases_of(&value, "if let");
                    let pattern = self.pattern(pattern, None, of.as_ref(), &[]);
                    let any = Pattern {
                        case: None,
                        names: vec![],
                        test: None,
                    };
                    Condition::Case(pattern.unwrap_or(any), value)
                }
            };
            let (yes, no) = match &condition {
                Condition::Is(value) => (self.facts(value, true), self.facts(value, false)),
                Condition::Let(..) | Condition::Case(..) => (vec![], vec![]),
            };
            self.ctx.there.extend(yes);
            let body = self.branch(&branch.body, choice, "if");
            self.ctx.visible.truncate(scope.0);
            self.ctx.there.truncate(scope.1);
            // What comes after knows that this one was false.
            self.ctx.there.extend(no);
            done.push(Branch { condition, body });
        }
        let otherwise = otherwise.map(|block| self.branch(block, choice, "if"));
        self.ctx.visible.truncate(visible);
        self.ctx.there.truncate(there);
        if matches!(choice, Choice::Statement) {
            let leaves = done
                .iter()
                .all(|branch| super::statements::leaves(&branch.body))
                && otherwise.as_ref().is_some_and(super::statements::leaves);
            let ty = if leaves { Type::Never } else { Type::Nil };
            let kind = ExprKind::If {
                branches: done,
                otherwise,
            };
            return expr(kind, ty, span);
        }
        let Some(mut last) = otherwise else {
            let word = Span {
                start: span.start,
                end: span.start + 2,
            };
            self.error(
                "E044",
                word,
                "This `if` has to give a value, but it has no `else`",
                "add `else { .. }` with the value for every other case",
            );
            return wrong(span);
        };
        let mut blocks: Vec<&mut Block> = done
            .iter_mut()
            .map(|branch| &mut branch.body)
            .chain([&mut last])
            .collect();
        let ty = self.join_blocks(&mut blocks, choice.hint(), span);
        let kind = ExprKind::If {
            branches: done,
            otherwise: Some(last),
        };
        expr(kind, ty, span)
    }

    /// A branch of an `if` or a `match`. When a value is wanted, it's one expression or it leaves.
    fn branch(&mut self, block: &'a tree::Block, choice: Choice<'_>, in_what: &str) -> Block {
        if matches!(choice, Choice::Statement) {
            return self.block(block);
        }
        if let [
            tree::Stmt {
                kind:
                    tree::StmtKind::Expr {
                        value,
                        handler: None,
                    },
                ..
            },
        ] = block.statements.as_slice()
        {
            let was_list = std::mem::replace(&mut self.ctx.in_list, false);
            let value = self.branch_value(value, choice);
            self.ctx.in_list = was_list;
            return Block {
                statements: vec![],
                value: Some(Box::new(value)),
                span: block.span,
            };
        }
        let done = self.block(block);
        if !super::statements::leaves(&done) {
            let end = Span {
                start: block.span.start,
                end: block.span.start + 1,
            };
            let empty = block.statements.is_empty();
            self.error(
                "E044",
                end,
                if empty {
                    "This branch is empty, but it has to give a value"
                } else {
                    "This branch has to give a value, so it's one expression or it leaves"
                },
                format!("write only the value, or work it out before the `{in_what}`"),
            );
            return Block {
                value: Some(Box::new(wrong(block.span))),
                ..done
            };
        }
        done
    }

    fn branch_value(&mut self, value: &'a tree::Expr, choice: Choice<'_>) -> Expr {
        match choice {
            Choice::Look(ty, name) => return self.look_value(value, ty, name),
            Choice::Fail(want) => {
                let got = self.infer_in(value, choice);
                let got = self.handled(got);
                if self.known(&got.ty).open().0 == &Type::Text {
                    self.kind_is_lost(&got, value, true);
                    let text = self.fit(got, &Type::Text, Role::Message);
                    let span = text.span;
                    let error = self.known.error;
                    let case = self
                        .cases(error)
                        .iter()
                        .position(|it| it.name == "Failed")
                        .expect("`Error` has `Failed`");
                    let failed = expr(
                        ExprKind::Case {
                            case,
                            values: vec![text],
                        },
                        Type::named(error, &[]),
                        span,
                    );
                    if let Type::Named(kind, _) = want
                        && *kind != error
                    {
                        if let Some(case) = self.case_with_error(*kind) {
                            return expr(
                                ExprKind::Case {
                                    case,
                                    values: vec![failed],
                                },
                                want.clone(),
                                span,
                            );
                        }
                        self.no_text_case(*kind, span);
                        return wrong(span);
                    }
                    return failed;
                }
                return self.fit(got, want, Role::Other("`fail` takes"));
            }
            _ => {}
        }
        let hint = choice.hint();
        match hint {
            // What a function gives may fail: the call in a branch hands its error on.
            Some(want @ Type::OrError(..)) => self.result_value(value, want),
            Some(want) if !want.has_open() => self.value(value, want, Role::Result),
            _ => self.plain(value, hint),
        }
    }

    /// Makes the values of all branches one type.
    fn join_blocks(&mut self, blocks: &mut [&mut Block], hint: Option<&Type>, span: Span) -> Type {
        if let Some(want) = hint
            && !want.has_open()
        {
            // Each was fitted already, so only a branch that never ends has another type.
            let all_leave = blocks.iter().all(|block| {
                block
                    .value
                    .as_ref()
                    .is_none_or(|value| value.ty == Type::Never)
            });
            if !all_leave && matches!(want, Type::Private(_)) {
                // Plain branches fitted to a `private` input stay plain as a whole, so `drip show` doesn't hide them.
                let file = self.ctx.file;
                let all_plain = blocks.iter().all(|block| {
                    block.value.as_ref().is_none_or(|value| {
                        value.ty == Type::Never
                            || !value.ty.open().1
                            || self.plain.contains(&(file, value.span))
                    })
                });
                if all_plain {
                    self.plain.insert((file, span));
                }
            }
            return if all_leave { Type::Never } else { want.clone() };
        }
        let mut values = vec![];
        for block in blocks.iter_mut() {
            values.push(
                block
                    .value
                    .take()
                    .map_or(expr(ExprKind::Wrong, Type::Never, block.span), |value| {
                        *value
                    }),
            );
        }
        let had: Vec<bool> = values
            .iter()
            .map(|value| value.ty != Type::Never || !matches!(value.kind, ExprKind::Wrong))
            .collect();
        let values = self.join(values, Role::Branch);
        let ty = values
            .iter()
            .find(|value| !value.ty.is_wrong())
            .map(|value| value.ty.clone());
        let any_wrong = values.iter().any(|value| value.ty == Type::Wrong);
        for ((block, value), had) in blocks.iter_mut().zip(values).zip(had) {
            if had {
                block.value = Some(Box::new(value));
            }
        }
        match ty {
            Some(ty) => ty,
            None if any_wrong => Type::Wrong,
            None => Type::Never,
        }
    }

    pub(super) fn match_(
        &mut self,
        value: &'a tree::Expr,
        arms: &'a [tree::Arm],
        choice: Choice<'_>,
        span: Span,
    ) -> Expr {
        let value = self.plain(value, None);
        let Some(of) = self.cases_of(&value, "match") else {
            // The arms may hold mistakes of their own.
            for arm in arms {
                self.arm(arm, None, &[], choice);
            }
            return wrong(span);
        };
        let id = of.0;
        let cases = self.cases(id);
        let shown = self.path_of(id);
        let mut seen: Vec<usize> = vec![];
        // Cases with an `if` or a value, which can also not fit.
        let mut partly: Vec<(usize, Span)> = vec![];
        let mut rest: Option<Span> = None;
        let mut done = vec![];
        let mut good = true;
        for arm in arms {
            if let Some(first) = rest {
                let file = self.ctx.file;
                self.error(
                    "E025",
                    arm.span,
                    "This is never reached, because `_` before it takes every case",
                    "put the `_` last",
                )
                .note(file, first, "the `_` is here");
                break;
            }
            let Some(arm_done) = self.arm(arm, Some(&of), &seen, choice) else {
                good = false;
                continue;
            };
            match (arm_done.pattern.case, &arm_done.pattern.test) {
                (Some(case), None) => seen.push(case),
                (Some(case), Some(_)) => partly.push((case, arm.span)),
                (None, None) => rest = Some(arm.span),
                (None, Some(_)) => {}
            }
            done.push(arm_done);
        }
        let missing: Vec<String> = cases
            .iter()
            .enumerate()
            .filter(|(at, _)| !seen.contains(at))
            .map(|(_, case)| format!(".{}", case.name))
            .collect();
        let word = Span {
            start: span.start,
            end: span.start + 5,
        };
        let outside = self.files[self.decls[id].file].from != From::App
            && self.decls[id].file != self.home()
            // What was made knows all cases that there are in this build.
            && self.written_at(self.ctx.file).is_none();
        if rest.is_none() && good {
            if !missing.is_empty() {
                let some = &missing[..missing.len().min(6)];
                let more = missing.len() - some.len();
                let names = if more > 0 {
                    format!("{} and {more} more", all_of(some))
                } else {
                    all_of(some)
                };
                let file = self.ctx.file;
                let error = self.error(
                    "E023",
                    word,
                    format!("This `match` doesn't cover {names}"),
                    format!(
                        "add `{} => ..`, or `_ => ..` for every other case",
                        missing[0]
                    ),
                );
                // One place is enough for each case.
                partly.retain(|(case, _)| !seen.contains(case));
                partly.dedup_by_key(|(case, _)| *case);
                for (case, span) in partly {
                    let name = &cases[case].name;
                    let why = format!("this one takes `.{name}` only sometimes");
                    error.note(file, span, &why);
                }
            } else if outside {
                let from = if self.decls[id].file == self.language {
                    "the engine".to_string()
                } else {
                    format!("the plugin `{}`", self.files[self.decls[id].file].name)
                };
                self.error(
                    "E024",
                    word,
                    format!("`{shown}` comes from {from}, and a newer one can add a case"),
                    "add `_ => ..` for cases that don't exist yet",
                );
            }
        }
        let mut blocks: Vec<&mut Block> = done.iter_mut().map(|arm| &mut arm.body).collect();
        let ty = if matches!(choice, Choice::Statement) {
            let leaves =
                !blocks.is_empty() && blocks.iter().all(|block| super::statements::leaves(block));
            if leaves { Type::Never } else { Type::Nil }
        } else {
            self.join_blocks(&mut blocks, choice.hint(), span)
        };
        let value = Box::new(value);
        expr(ExprKind::Match { value, arms: done }, ty, span)
    }

    /// The `enum` that a `match` or an `if let` asks about, with the types of its `T`s and whether it's private.
    fn cases_of(&mut self, value: &Expr, word: &str) -> Option<Cases> {
        let ty = self.known(&value.ty);
        let (inner, private) = ty.open();
        match inner {
            Type::Named(id, of) if matches!(self.nodes[*id], Node::Enum(_)) => {
                return Some((*id, of.clone(), private));
            }
            ty if ty.is_wrong() => return None,
            _ => {}
        }
        let (source, shown) = (self.source(value.span), self.show(&ty));
        let fix = match inner {
            Type::Maybe(of) if matches!(**of, Type::Named(..)) => {
                format!("write `if let x = {source} {{ match x {{ }} }}`")
            }
            Type::Maybe(_) => format!("write `if let x = {source} {{ }}`"),
            _ => "use `if`".to_string(),
        };
        let does = if word == "match" {
            "goes over"
        } else {
            "with a case asks for one of"
        };
        self.error(
            "E010",
            value.span,
            format!(
                "`{word}` {does} the cases of an `enum`, but `{source}` is {}",
                a(&shown)
            ),
            fix,
        );
        None
    }

    /// One case of a `match`. Nothing when there is no such case.
    fn arm(
        &mut self,
        arm: &'a tree::Arm,
        of: Option<&Cases>,
        seen: &[usize],
        choice: Choice<'_>,
    ) -> Option<Arm> {
        let (visible, there) = (self.ctx.visible.len(), self.ctx.there.len());
        let pattern = self.pattern(&arm.pattern, arm.test.as_ref(), of, seen);
        let body = self.arm_body(arm, choice);
        self.ctx.visible.truncate(visible);
        self.ctx.there.truncate(there);
        Some(Arm {
            pattern: pattern?,
            body,
        })
    }

    /// Brings in the names of a pattern. What its test shows holds from here on.
    fn pattern(
        &mut self,
        pattern: &'a tree::Pattern,
        test: Option<&'a tree::Expr>,
        of: Option<&Cases>,
        seen: &[usize],
    ) -> Option<Pattern> {
        let mut done = match pattern {
            tree::Pattern::Any => Some(Pattern {
                case: None,
                names: vec![],
                test: None,
            }),
            tree::Pattern::Case { name, values } => {
                let case = of.and_then(|of| self.case_named(name, values.len(), of, seen));
                let types = match &case {
                    Some((_, types)) => types.clone(),
                    None => vec![Type::Wrong; values.len()],
                };
                let (names, test) = self.held(name, values, &types);
                case.map(|(case, _)| Pattern {
                    case: Some(case),
                    names,
                    test: test.map(Box::new),
                })
            }
        };
        if let Some(test) = test {
            let test = self.condition(test);
            if let Some(done) = &mut done {
                let first = done.test.take().map(|first| *first);
                done.test = Some(Box::new(self.both(first, test)));
            }
        }
        if let Some(test) = done.as_ref().and_then(|done| done.test.as_ref()) {
            let facts = self.facts(test, true);
            self.ctx.there.extend(facts);
        }
        done
    }

    /// Finds a case and the types of its values, as many as are written.
    fn case_named(
        &mut self,
        name: &tree::Name,
        written: usize,
        (id, of, private): &Cases,
        seen: &[usize],
    ) -> Option<(usize, Vec<Type>)> {
        let cases = self.cases(*id);
        let Some(at) = cases.iter().position(|case| case.name == name.text) else {
            if self.decls[*id].file == self.language
                && self.decls[*id].name == "Way"
                && let Some(new) = super::renamed::way_case(&name.text)
            {
                let shown = self.path_of(*id);
                self.error(
                    "E006",
                    name.span,
                    format!("`{shown}` has no case `{}` (it is now `{new}`)", name.text),
                    format!("write `.{new}`"),
                )
                .edit(name.span, new);
                return None;
            }
            let names: Vec<String> = cases
                .iter()
                .enumerate()
                .filter(|(at, _)| !seen.contains(at))
                .map(|(_, case)| case.name.clone())
                .collect();
            let close =
                super::closest(&name.text, names.iter().map(String::as_str)).map(str::to_string);
            let fix = match &close {
                Some(close) => format!("write `.{close}`"),
                None => format!("it has {}", all_of(&names[..names.len().min(8)])),
            };
            let shown = self.path_of(*id);
            let error = self.error(
                "E006",
                name.span,
                format!("`{shown}` has no case `{}`", name.text),
                fix,
            );
            if let Some(close) = close {
                error.edit(name.span, close);
            }
            return None;
        };
        self.mark(name.span, || Means::Case(*id, at));
        if seen.contains(&at) {
            self.error(
                "E025",
                name.span,
                format!("`.{}` is here twice, and only the first counts", name.text),
                "leave out one of them",
            );
        }
        let types = cases[at].values.iter().map(|(_, ty)| ty.fill(*id, of));
        let types: Vec<Type> = if *private {
            types.map(Type::private).collect()
        } else {
            types.collect()
        };
        if written == 0 || written == types.len() {
            return Some((at, types));
        }
        self.error(
            "E025",
            name.span,
            format!(
                "`.{}` holds {}, but {} named here",
                name.text,
                count(types.len(), "value"),
                if written == 1 {
                    "1 is".to_string()
                } else {
                    format!("{written} are")
                }
            ),
            if types.is_empty() {
                format!("write only `.{}`", name.text)
            } else {
                "write a name for each, or `_` for one you don't use".to_string()
            },
        );
        Some((at, vec![Type::Wrong; written]))
    }

    /// The names for the values of a case, and what compares those that are written out.
    fn held(
        &mut self,
        case: &tree::Name,
        values: &'a [tree::Held],
        types: &[Type],
    ) -> (Vec<Option<LocalId>>, Option<Expr>) {
        let mut names = vec![None; types.len()];
        let mut test = None;
        for ((held, ty), name) in values.iter().zip(types).zip(&mut names) {
            let value = match held {
                tree::Held::Name(held) => {
                    *name = self.add_local(held, ty.clone(), LocalKind::Let);
                    continue;
                }
                tree::Held::Value(value) => self.plain(value, Some(ty)),
            };
            if ty.is_wrong() || value.ty.is_wrong() {
                continue;
            }
            self.ctx.locals.push(Local {
                name: String::new(),
                span: value.span,
                ty: ty.clone(),
                kind: LocalKind::Let,
                depth: self.ctx.depth,
            });
            let local = self.ctx.locals.len() - 1;
            *name = Some(local);
            let private = ty.open().1;
            let (local, span) = (
                expr(ExprKind::Local(local), ty.clone(), case.span),
                value.span,
            );
            let same = self.compare(Binary::Equal, local, value, private, span);
            test = Some(self.both(test, same));
        }
        (names, test)
    }

    fn both(&self, first: Option<Expr>, second: Expr) -> Expr {
        let Some(first) = first else { return second };
        let private = first.ty.open().1 || second.ty.open().1;
        let span = Span {
            start: first.span.start,
            end: second.span.end,
        };
        self.sign(Binary::And, first, second, Type::Bool, private, span)
    }

    fn arm_body(&mut self, arm: &'a tree::Arm, choice: Choice<'_>) -> Block {
        match &arm.body {
            tree::SmallBody::Block(block) => self.branch(block, choice, "match"),
            tree::SmallBody::Expr(value) if !matches!(choice, Choice::Statement) => {
                let value = self.branch_value(value, choice);
                Block {
                    statements: vec![],
                    span: value.span,
                    value: Some(Box::new(value)),
                }
            }
            tree::SmallBody::Expr(value) => Block {
                statements: vec![self.statement_value(value, None)],
                value: None,
                span: value.span,
            },
        }
    }

    // Failing.

    /// How an error of the kind `from` goes on as one of the kind `to`.
    pub fn pass(&self, from: Id, to: Id) -> Option<Pass> {
        if from == to {
            Some(Pass::Same)
        } else if to == self.known.error {
            Some(Pass::Plain)
        } else {
            self.case_with_error(to).map(Pass::Inside)
        }
    }

    /// In a function of a type with rules for a `let` of a file, where `fail` is a bug.
    fn is_sure(&self) -> bool {
        let node = self.ctx.owner.map(|id| self.nodes[id]);
        matches!(node, Some(Node::Fn(it)) if it.kind == tree::FnKind::Sure)
    }

    fn no_text_case(&mut self, kind: Id, span: Span) {
        let shown = self.path_of(kind);
        self.error(
            "E040",
            span,
            format!("`{shown}` has no case that holds an `Error`, so `fail` with a text can't become one"),
            format!("name a case, as in `fail(.{})`, or add `Other(Error)` to `{shown}`", self.cases(kind).first().map_or("Name", |case| &case.name)),
        );
    }

    pub fn fail(
        &mut self,
        why: &'a tree::Expr,
        message: Option<&'a tree::Expr>,
        span: Span,
    ) -> Expr {
        let never = |kind: ExprKind| expr(kind, Type::Never, span);
        let word = Span {
            start: span.start,
            end: span.start + 4,
        };
        let kind = match &self.ctx.result {
            Some(Type::OrError(_, kind)) => *kind,
            _ if self.is_sure() => self.known.error,
            Some(Type::Wrong) => {
                self.plain(why, Some(&Type::Wrong));
                return never(ExprKind::Wrong);
            }
            result => {
                let result = result.clone();
                self.cannot_fail(
                    word,
                    result.as_ref(),
                    "`fail` ends a function that gives a `T!`",
                );
                self.infer(why, Some(&Type::Wrong));
                return never(ExprKind::Wrong);
            }
        };
        let want = Type::named(kind, &[]);
        // With a replacement message every branch must supply an error with a kind.
        let choice = if message.is_some() {
            Choice::Value(Some(&want))
        } else {
            Choice::Fail(&want)
        };
        let value = self.infer_in(why, choice);
        let value = self.handled(value);
        let ty = self.known(&value.ty);
        let pass = match ty.open() {
            (ty, _) if ty.is_wrong() => return never(ExprKind::Wrong),
            (Type::Text, false) => {
                self.kind_is_lost(&value, why, false);
                match self.pass(self.known.error, kind) {
                    Some(pass) => pass,
                    None => {
                        self.no_text_case(kind, span);
                        return never(ExprKind::Wrong);
                    }
                }
            }
            (Type::Named(from, _), false) if matches!(self.nodes[*from], Node::Enum(_)) => {
                match self.pass(*from, kind) {
                    Some(Pass::Same) => Pass::Same,
                    Some(pass) => {
                        if let Some(case) = self.case_without_message(*from) {
                            let from = self.path_of(*from);
                            self.error(
                                "E042",
                                value.span,
                                format!("`{from}` can't be an error, because `{case}` doesn't say what went wrong"),
                                format!("write a text after `{case}`, or use a text here"),
                            );
                            return never(ExprKind::Wrong);
                        }
                        pass
                    }
                    None => {
                        self.kinds_differ(*from, kind, value.span);
                        return never(ExprKind::Wrong);
                    }
                }
            }
            _ => {
                let role = Role::Other("`fail` takes a text or an error, not");
                let got = self.show(&ty);
                if ty.open().1 {
                    self.fit(value, &Type::Text, Role::Message);
                } else {
                    self.error(
                        "E010",
                        value.span,
                        format!("{role} {}", a(&got)),
                        "say why it failed, as in `fail(\"There is no network\")`",
                    );
                }
                return never(ExprKind::Wrong);
            }
        };
        let is_text = *ty.open().0 == Type::Text;
        let message = message.map(|text| Box::new(self.value(text, &Type::Text, Role::Message)));
        if let Some(text) = &message
            && is_text
        {
            self.error(
                "E020",
                text.span,
                "A second text says nothing more",
                "write one text, or an error and a text: `fail(err, \"why\")`",
            );
        }
        never(ExprKind::Fail {
            why: Box::new(value),
            pass,
            message,
        })
    }

    /// Points at the line where an error becomes only a text, because its kind can't be found out after that.
    fn kind_is_lost(&mut self, value: &Expr, tree: &'a tree::Expr, branch: bool) {
        let found = match &value.kind {
            ExprKind::Message(of) => Some((&**of, true)),
            ExprKind::Text(pieces) => pieces.iter().find_map(|piece| match piece {
                Piece::Value(Expr {
                    kind: ExprKind::Message(of),
                    ..
                }) => Some((&**of, false)),
                _ => None,
            }),
            _ => None,
        };
        let text = self.source(tree.span).to_string();
        let (from, err, right, why) = if let Some((of, whole)) = found {
            let ExprKind::Local(_) = of.kind else { return };
            let Type::Named(from, _) = of.ty else { return };
            let err = self.source(of.span).to_string();
            let right = if whole {
                err.clone()
            } else {
                format!("{err}, {text}")
            };
            (from, err, right, "Only the text of")
        } else {
            let Some(caught) = self.ctx.caught else {
                return;
            };
            let caught = &self.ctx.locals[caught];
            let Type::Named(from, _) = caught.ty else {
                return;
            };
            let err = caught.name.clone();
            (from, err.clone(), format!("{err}, {text}"), "Nothing of")
        };
        let kind = match &self.ctx.result {
            Some(Type::OrError(_, kind)) => *kind,
            _ => return,
        };
        if self.pass(from, kind).is_none() {
            return;
        }
        let first = self
            .cases(from)
            .first()
            .map_or(String::new(), |case| case.name.clone());
        let warning = self.error(
            "W02",
            tree.span,
            format!("{why} `{err}` goes on from here. Whoever calls this can no longer tell its kind, such as `.{first}`"),
            if right == err {
                format!("write `fail({err})`, or `fail({err}, \"why\")` for other words")
            } else {
                format!("write `fail({right})`")
            },
        );
        // Only the whole input can be replaced with two arguments.
        if !branch || (right == err && from == kind) {
            warning.edit(tree.span, right);
        }
    }

    pub fn kinds_differ(&mut self, from: Id, to: Id, span: Span) {
        let (left, right) = (self.path_of(from), self.path_of(to));
        self.error(
            "E040",
            span,
            format!("An error of the kind `{left}` can't become a `{right}` by itself"),
            format!("handle it with `else err {{ }}` and pick a case of `{right}`, or add `Other(Error)` to `{right}`"),
        );
    }

    /// `fail` or `else fail` where nobody would get the error.
    pub fn cannot_fail(&mut self, span: Span, result: Option<&Type>, message: &str) {
        let owner = self.ctx.owner.filter(|_| self.ctx.depth == 0);
        let function = owner.and_then(|id| match self.nodes[id] {
            Node::Fn(it) => Some(it),
            _ => None,
        });
        match (function, result) {
            (Some(it), Some(result)) => {
                let shown = self.show(result);
                let name = &it.name.text;
                self.error(
                    "E041",
                    span,
                    format!("{message}, but `{name}` gives `{shown}`"),
                    format!("write `-> {shown}!` as the result of `{name}`"),
                );
            }
            _ => {
                self.error(
                    "E041",
                    span,
                    format!("{message}, and here nobody would get the error"),
                    "handle it here: show `err.message`, and leave with `return`",
                );
            }
        }
    }
}

fn id_of(ty: &Type) -> Id {
    match ty {
        Type::Named(id, _) => *id,
        _ => usize::MAX,
    }
}

/// Finds `word` between two byte offsets in `source`, skipping `//` comments.
fn find_word_between(source: &str, from: usize, to: usize, word: &str) -> Option<Span> {
    let slice = source.get(from..to)?;
    let bytes = slice.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if slice[i..].starts_with(word) {
            let is_id = word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            let before_ok =
                !is_id || i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after = i + word.len();
            let after_ok = !is_id
                || after >= bytes.len()
                || !(bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_');
            if before_ok && after_ok {
                return Some(Span {
                    start: from + i,
                    end: from + after,
                });
            }
        }
        i += 1;
    }
    None
}
