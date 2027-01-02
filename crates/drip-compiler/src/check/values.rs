//! Values: which type each has, and whether it fits where it stands.

use super::marks::{CURRENT, MESSAGE, Means, RAW};
use super::names::{Found, HABITS};
use super::signs::Choice;
use super::{Checker, Node, all_of, closest};
use crate::error::Span;
use crate::tree::{self, ExprKind as Tree};
use crate::typed::*;
use drip_code::told::{field_named, is_look};
use std::fmt;

/// What takes a value, for the message when it doesn't fit.
#[derive(Clone, Copy)]
pub(crate) enum Role<'r> {
    /// An input and what has it: the input `id` of `CourseDetail`.
    Input(&'r str, &'r str),
    Field(&'r str, &'r str),
    /// `threshold` in `let threshold: int = ..`
    Name(&'r str),
    /// What stands before the `=`.
    Set(&'r str),
    Result,
    Rule,
    Condition,
    Item,
    Key,
    Place,
    Branch,
    Message,
    /// A `for` or a source, in words of its own.
    Other(&'r str),
}

impl fmt::Display for Role<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Role::Input("", of) => write!(f, "`{of}` takes"),
            Role::Input(name, of) => write!(f, "the input `{name}` of `{of}` takes"),
            Role::Field(name, of) => write!(f, "the field `{name}` of `{of}` takes"),
            Role::Name(name) => write!(f, "`{name}` holds"),
            Role::Set(name) => write!(f, "`{name}` holds"),
            Role::Result => write!(f, "this function gives"),
            Role::Rule => write!(f, "a rule is"),
            Role::Condition => write!(f, "a condition is"),
            Role::Item => write!(f, "this list holds"),
            Role::Key => write!(f, "the keys of this map are"),
            Role::Place => write!(f, "a place in a list is"),
            Role::Branch => write!(f, "the other branches give"),
            Role::Message => write!(f, "the message of an error is"),
            Role::Other(what) => write!(f, "{what}"),
        }
    }
}

/// `a` or `an`, for a type in a message.
pub(crate) fn a(shown: &str) -> String {
    let article = if shown == "Rgb" || shown.starts_with(['i', 'a', 'e', 'E', 'A', 'I', 'O', 'o']) {
        "an"
    } else {
        "a"
    };
    format!("{article} `{shown}`")
}

pub(crate) fn wrong(span: Span) -> Expr {
    Expr {
        kind: ExprKind::Wrong,
        ty: Type::Wrong,
        span,
    }
}

pub(crate) fn expr(kind: ExprKind, ty: Type, span: Span) -> Expr {
    Expr { kind, ty, span }
}

/// What to do about a colour of the theme where its red, green and blue have to be known.
pub(super) const OF_THEME: &str = "use `with_alpha`, or put the mix into the theme";

/// A type has at most this many parts.
const LARGEST: usize = 100;

impl<'a> Checker<'a> {
    /// A value that has to be of this type.
    pub fn value(&mut self, tree: &'a tree::Expr, want: &Type, role: Role) -> Expr {
        let want = self.known(want);
        let value = self.infer(tree, Some(&want));
        self.fit(value, &want, role)
    }

    /// In `Item { id }` and `Row(id:)` one name says two things. A repair of the value keeps the first one: `id: it`.
    pub fn repair_both(&mut self, before: usize, name: &tree::Name, tree: &tree::Expr) {
        if !name.is_all(tree) {
            return;
        }
        let after = &self.texts[self.ctx.file][name.span.end..];
        let colon = after.len() - after.trim_start().len();
        let is_call = after[colon..].starts_with(':');
        for error in &mut self.errors[before..] {
            for edit in error.edits.iter_mut().filter(|it| it.span == name.span) {
                edit.text = format!("{}: {}", name.text, edit.text);
                error.fix = Some(format!("write `{}`", edit.text));
                if is_call {
                    edit.span.end += colon + 1;
                }
            }
        }
    }

    /// A value of any type that isn't an error waiting to be handled.
    pub fn plain(&mut self, tree: &'a tree::Expr, hint: Option<&Type>) -> Expr {
        let value = self.infer(tree, hint);
        self.handled(value)
    }

    /// Reports a `T!` that nobody handles, and goes on with its value.
    pub fn handled(&mut self, mut value: Expr) -> Expr {
        let Type::OrError(of, _) = &value.ty else {
            return value;
        };
        let of = (**of).clone();
        self.not_handled(value.span);
        value.ty = Type::Wrong;
        if matches!(of, Type::Wrong) {
            value.ty = of;
        }
        value
    }

    fn not_handled(&mut self, span: Span) {
        let call = self
            .source(span)
            .split(['(', '{'])
            .next()
            .unwrap_or("")
            .trim();
        let what = if call.contains('\n') || call.is_empty() {
            "This call".to_string()
        } else {
            format!("`{call}`")
        };
        // A record of a type with rules
        let ruled = self.source(span).ends_with('}');
        let fails = matches!(self.ctx.result, Some(Type::OrError(..)));
        let fix = if ruled && self.ctx.result.is_none() {
            "make it in a `let` of the file, where a broken rule is a mistake of the build, and use that here"
        } else if fails {
            "write `else fail` after it, as in `let x = f() else fail`, or handle it with `else err { }`"
        } else {
            "write `else err { }` after it, as in `let x = f() else err { return }`, and say in the block what happens then"
        };
        self.error(
            "E014",
            span,
            format!("{what} can fail, and nothing handles that"),
            fix,
        );
    }

    /// Turns a value into the type that is wanted here, or reports why it can't be.
    pub fn fit(&mut self, value: Expr, want: &Type, role: Role) -> Expr {
        self.learn(want, &value.ty);
        let (want, got) = (self.known(want), self.known(&value.ty));
        let value = Expr { ty: got, ..value };
        if matches!(want, Type::Private(_)) && !value.ty.open().1 {
            self.plain.insert((self.ctx.file, value.span));
        }
        match self.convert(value, &want) {
            Ok(value) => value,
            Err(value) => {
                self.does_not_fit(&value, &want, role);
                wrong(value.span)
            }
        }
    }

    /// Whether `want` is `got` with `Color` in the place of an `Rgb`, also in lists, maps and what may be `nil`. Those are values, so nobody
    /// can put a `Color` into the one of `got` later. Both are the same number, so nothing has to be done for it.
    pub(super) fn is_rgb_to_color(&self, got: &Type, want: &Type) -> bool {
        match (got, want) {
            (Type::Named(from, _), Type::Named(to, _)) => {
                *from == self.known.rgb && *to == self.known.color
            }
            (Type::List(got), Type::List(want)) | (Type::Maybe(got), Type::Maybe(want)) => {
                self.is_rgb_to_color(got, want)
            }
            (Type::Map(key, got), Type::Map(want_key, want)) => {
                key == want_key && self.is_rgb_to_color(got, want)
            }
            _ => false,
        }
    }

    /// The value as another type, or the value back when that isn't possible.
    #[expect(
        clippy::result_large_err,
        reason = "the value goes back to who wants to say what is wrong"
    )]
    pub fn convert(&self, value: Expr, want: &Type) -> Result<Expr, Expr> {
        let span = value.span;
        if value.ty == *want || want.is_wrong() || value.ty.is_wrong() {
            return Ok(value);
        }
        // The inside of a call that isn't settled yet is compared once more at its end.
        if want.has_open() || value.ty.has_open() {
            return if self.could_be(&value.ty, want) {
                Ok(value)
            } else {
                Err(value)
            };
        }
        match (&value.ty, want) {
            (Type::Int, Type::Num) => Ok(match value.kind {
                ExprKind::Int(number) => expr(ExprKind::Num(number as f64), Type::Num, span),
                kind => {
                    let inner = expr(kind, Type::Int, span);
                    expr(ExprKind::ToNum(Box::new(inner)), Type::Num, span)
                }
            }),
            (Type::Private(got), Type::Private(of)) => {
                let (got, of) = ((**got).clone(), (**of).clone());
                let inner = self.convert(Expr { ty: got, ..value }, &of);
                match inner {
                    Ok(inner) => Ok(Expr {
                        ty: want.clone(),
                        ..inner
                    }),
                    Err(inner) => {
                        let ty = Type::private(inner.ty.clone());
                        Err(Expr { ty, ..inner })
                    }
                }
            }
            (got, Type::Private(of)) => {
                // `[private text]` is as private as `private [text]`.
                let inside = |ty: &Type| {
                    ty.with(&mut |ty| match ty {
                        Type::Private(of) => Some((**of).clone()),
                        _ => None,
                    })
                };
                if matches!(got, Type::List(_) | Type::Map(..)) && inside(got) == **of {
                    return Ok(Expr {
                        ty: want.clone(),
                        ..value
                    });
                }
                let of = (**of).clone();
                self.convert(value, &of).map(|value| Expr {
                    ty: want.clone(),
                    ..value
                })
            }
            (Type::Nil, Type::Maybe(_)) => Ok(Expr {
                ty: want.clone(),
                ..value
            }),
            (Type::Maybe(got), Type::Maybe(of)) if (&**got, &**of) == (&Type::Int, &Type::Num) => {
                Ok(expr(ExprKind::ToNum(Box::new(value)), want.clone(), span))
            }
            (got, want) if self.is_rgb_to_color(got, want) => Ok(Expr {
                ty: want.clone(),
                ..value
            }),
            (Type::Maybe(_), Type::Maybe(_)) => Err(value),
            (_, Type::Maybe(of)) => {
                let of = (**of).clone();
                self.convert(value, &of)
                    .map(|value| expr(ExprKind::Some(Box::new(value)), want.clone(), span))
            }
            (Type::Duration, Type::Named(id, _)) if *id == self.known.transition => {
                let case = self
                    .cases(*id)
                    .iter()
                    .position(|case| matches!(case.values.as_slice(), [(_, Type::Duration)]))
                    .expect("`Transition` has `Time`");
                Ok(expr(
                    ExprKind::Case {
                        case,
                        values: vec![value],
                    },
                    want.clone(),
                    span,
                ))
            }
            (Type::Int | Type::Num, Type::Named(id, _)) if *id == self.known.moving => {
                let number = self
                    .convert(value, &Type::Num)
                    .unwrap_or_else(|value| value);
                Ok(expr(
                    ExprKind::Case {
                        case: 0,
                        values: vec![number],
                    },
                    want.clone(),
                    span,
                ))
            }
            (Type::Named(from, _), Type::Named(to, _))
                if (*from == self.known.color || *from == self.known.rgb)
                    && *to == self.known.brush =>
            {
                let inner = if *from == self.known.rgb {
                    Expr {
                        ty: Type::named(self.known.color, &[]),
                        ..value
                    }
                } else {
                    value
                };
                Ok(expr(
                    ExprKind::Case {
                        case: 0,
                        values: vec![inner],
                    },
                    want.clone(),
                    span,
                ))
            }
            (Type::Int | Type::Num, Type::Named(id, _))
                if *id == self.known.moving || *id == self.known.rest =>
            {
                let inner = if value.ty == Type::Int {
                    expr(ExprKind::ToNum(Box::new(value)), Type::Num, span)
                } else {
                    value
                };
                Ok(expr(
                    ExprKind::Case {
                        case: 0,
                        values: vec![inner],
                    },
                    want.clone(),
                    span,
                ))
            }
            // In a look, a number stands for the one case that holds a number, or for a size.
            _ => Err(value),
        }
    }

    /// Whether two types can turn out to be the same.
    fn could_be(&self, got: &Type, want: &Type) -> bool {
        match (got, want) {
            (Type::Open(_), _) | (_, Type::Open(_)) => true,
            (got, want) if got.is_wrong() || want.is_wrong() => true,
            (Type::Int, Type::Num) | (Type::Nil, Type::Maybe(_)) => true,
            (Type::Duration, Type::Named(id, _)) if *id == self.known.transition => true,
            (Type::Int | Type::Num, Type::Named(id, _))
                if *id == self.known.moving || *id == self.known.rest =>
            {
                true
            }
            (Type::Named(from, _), Type::Named(to, _))
                if *from == self.known.rgb
                    && (*to == self.known.color || *to == self.known.brush) =>
            {
                true
            }
            (Type::Named(from, _), Type::Named(to, _))
                if *from == self.known.color && *to == self.known.brush =>
            {
                true
            }
            (Type::List(a), Type::List(b)) | (Type::Maybe(a), Type::Maybe(b)) => {
                self.could_be(a, b)
            }
            (Type::OrError(a, k), Type::OrError(b, l)) => k == l && self.could_be(a, b),
            (Type::Private(a), Type::Private(b)) => self.could_be(a, b),
            (a, Type::Maybe(b)) | (a, Type::Private(b)) => self.could_be(a, b),
            (Type::Map(a, b), Type::Map(c, d)) => self.could_be(a, c) && self.could_be(b, d),
            (Type::Fn(a, b), Type::Fn(c, d)) => {
                a.len() == c.len()
                    && a.iter().zip(c.iter()).all(|(a, c)| self.could_be(a, c))
                    && self.could_be(b, d)
            }
            (Type::Named(a, of), Type::Named(b, of2)) => {
                a == b && of.iter().zip(of2.iter()).all(|(a, b)| self.could_be(a, b))
            }
            (a, b) => a == b,
        }
    }

    fn does_not_fit(&mut self, value: &Expr, want: &Type, role: Role) {
        // Part of it comes from a mistake that is already reported.
        let mut broken = false;
        value.ty.with(&mut |ty| {
            broken |= matches!(ty, Type::Wrong);
            None
        });
        if broken {
            return;
        }
        let span = value.span;
        let (got, shown) = (self.show(&value.ty), self.show(want));
        // It takes a private one too, but nobody has to know that to repair it.
        let shown = match role {
            Role::Rule => "bool".to_string(),
            _ => shown,
        };
        let source = self.source(span);
        let named = if source.len() <= 30 && !source.contains('\n') {
            format!("`{source}`")
        } else {
            "this".to_string()
        };
        match (&value.ty, want) {
            (Type::OrError(..), _) if !matches!(want, Type::OrError(..)) => {
                return self.not_handled(span);
            }
            (Type::Maybe(of), _) if self.could_be(of, want) => {
                let fix = match role {
                    Role::Condition => format!("write `{source} == true`, or `{source} != nil`"),
                    _ => "use `??` for another value, `if let` to look inside, or `else { return }` after a `let`"
                        .to_string(),
                };
                self.error(
                    "E013",
                    span,
                    format!("{} can be `nil`, but {role} {}", capital(&named), a(&shown)),
                    fix,
                );
                return;
            }
            (Type::Private(of), _) if self.could_be(of, want) || **of == *want => {
                self.error(
                    "E090",
                    span,
                    format!("{} is private, but {role} a plain `{shown}`", capital(&named)),
                    format!("use something that isn't private, or make what takes it a `private {shown}`"),
                );
                return;
            }
            (Type::Num, Type::Int) => {
                let whole = matches!(value.kind, ExprKind::Binary(tree::Binary::Div, ..));
                let fix = if whole {
                    "`/` always gives a `num`. Write `div(a, b)` for a whole number".to_string()
                } else {
                    format!("write `round({source})`, or use `floor` or `ceil`")
                };
                self.error(
                    "E010",
                    span,
                    format!("{} is a `num`, but {role} an `int`", capital(&named)),
                    fix,
                );
                return;
            }
            (Type::View, Type::Named(id, _)) if *id == self.known.screen => {
                let name = source.split('(').next().unwrap_or("").to_string();
                self.error(
                    "E010",
                    span,
                    format!("`{name}` is a view, and only a screen can be opened"),
                    format!("write `screen {name}`, or draw it where it belongs"),
                );
                return;
            }
            (Type::Int, Type::Duration) => {
                let mut fix = "say which unit, as in `300ms` or `5s`".to_string();
                if matches!(value.kind, ExprKind::Int(_)) {
                    fix = format!("say which unit: `{source}ms` or `{source}s`");
                }
                self.error(
                    "E010",
                    span,
                    format!("{} is a number, but {role} a `duration`", capital(&named)),
                    fix,
                );
                return;
            }
            (Type::Int, Type::Named(id, _)) if *id == self.known.transition => {
                let fix = if matches!(value.kind, ExprKind::Int(_)) {
                    format!("say which unit, as in `{source}ms`, or write `spring()`")
                } else {
                    "say which unit, as in `300ms`, or write `spring()`".to_string()
                };
                self.error(
                    "E010",
                    span,
                    format!(
                        "{} is a number, but {role} a `duration` or `spring(..)`",
                        capital(&named)
                    ),
                    fix,
                );
                return;
            }
            (Type::Named(from, _), Type::Named(to, _))
                if *from == self.known.color && *to == self.known.rgb =>
            {
                self.error(
                    "E010",
                    span,
                    format!(
                        "{} is a `Color` — a colour of the theme isn't known here",
                        capital(&named)
                    ),
                    OF_THEME,
                );
                return;
            }
            _ => {}
        }
        let mut fits = self.names_that_fit(want);
        // A function can fit by chance only.
        fits.retain(|name| name != source && !name.ends_with("(..)") || name.starts_with('.'));
        // The type has a name of its own, so a plain value goes into it.
        let made = match want.open().0 {
            Type::Named(id, _) => match self.inside.get(id) {
                Some(of)
                    if self
                        .convert(
                            Expr {
                                kind: ExprKind::Wrong,
                                ty: value.ty.clone(),
                                span,
                            },
                            of,
                        )
                        .is_ok() =>
                {
                    Some(format!("{}({source})", self.path_of(*id)))
                }
                _ => None,
            },
            _ => None,
        };
        let raw = match &value.ty {
            Type::Named(id, _) if self.inside.get(id) == Some(want) => {
                Some(format!("{source}.raw"))
            }
            _ => None,
        };
        let fix = match (fits.as_slice(), raw, made) {
            (_, Some(raw), _) => format!("write `{raw}`"),
            ([], None, Some(made)) => format!("write `{made}` if it is one"),
            (names, None, _) if !names.is_empty() => {
                let names = &names[..names.len().min(4)];
                let fit = if names.len() == 1 { "fits" } else { "fit" };
                format!("{} {fit} here", all_of(names))
            }
            _ => String::new(),
        };
        let message = match role {
            Role::Condition => format!("A condition is a `bool`, but {named} is {}", a(&got)),
            _ if named == "this" => format!("This is {}, but {role} {}", a(&got), a(&shown)),
            _ => format!("{named} is {}, but {role} {}", a(&got), a(&shown)),
        };
        let fix = match (role, &value.ty) {
            (Role::Condition, Type::Text) => format!("write `{source}.len > 0`"),
            (Role::Condition, Type::List(_) | Type::Map(..)) => format!("write `{source}.len > 0`"),
            (Role::Condition, Type::Int | Type::Num) => format!("write `{source} != 0`"),
            _ => fix,
        };
        self.error("E010", span, message, fix);
    }

    /// Names that can be written here and have this type: local ones and their fields, then those of the file.
    pub fn names_that_fit(&mut self, want: &Type) -> Vec<String> {
        self.fitting(want)
            .into_iter()
            .map(|(name, _, _)| name)
            .collect()
    }

    /// The same with their types and what they are.
    pub fn fitting(&mut self, want: &Type) -> Vec<(String, Type, &'static str)> {
        let want = self.known(want);
        let mut found: Vec<(String, Type, &'static str)> = vec![];
        if want.is_wrong() || want.has_open() || want == Type::Nil {
            return found;
        }
        let fits = |c: &Self, ty: &Type| {
            let value = expr(ExprKind::Wrong, ty.clone(), Span::default());
            !ty.is_wrong() && c.convert(value, &want).is_ok()
        };
        for (name, what) in self.visible_names() {
            let (ty, kind) = match what {
                Found::Local(id) => {
                    let local = &self.ctx.locals[id];
                    let kind = match local.kind {
                        LocalKind::Let => "let",
                        LocalKind::Var => "var",
                        LocalKind::Input => "input",
                        LocalKind::State => "state",
                        LocalKind::Source => "source",
                    };
                    (local.ty.clone(), kind)
                }
                Found::ScopeInput(scope, at) => match &self.decls[scope].kind {
                    DeclKind::Scope { inputs, .. } => (inputs[at].ty.clone(), "input"),
                    _ => continue,
                },
                Found::File(_) => continue,
                Found::Decl(id) => match self.nodes[id] {
                    Node::Let(_) | Node::State(_) if self.decls[id].file != self.language => {
                        let kind = if matches!(self.nodes[id], Node::Let(_)) {
                            "let"
                        } else {
                            "state"
                        };
                        (self.type_so_far(id), kind)
                    }
                    Node::Fn(_) | Node::Screen(_)
                        if self.decls[id].file != self.language
                            || matches!(want.open().0, Type::Named(..)) =>
                    {
                        if let Some(ty) = self.gives(id)
                            && fits(self, &ty)
                        {
                            found.push((format!("{name}(..)"), ty, "function"));
                        }
                        continue;
                    }
                    Node::Enum(_) if want.open().0 == &Type::named(id, &[]) => {
                        for case in self.cases(id).iter() {
                            let values = if case.values.is_empty() { "" } else { "(..)" };
                            found.push((format!(".{}{values}", case.name), want.clone(), "case"));
                        }
                        continue;
                    }
                    _ => continue,
                },
            };
            if fits(self, &ty) {
                found.push((name, ty, kind));
            } else if let Type::Named(id, of) = ty.open().0 {
                for field in self.fields(*id).iter() {
                    let mut inner = field.ty.fill(*id, of);
                    if ty.open().1 {
                        inner = Type::private(inner);
                    }
                    if fits(self, &inner) {
                        found.push((format!("{name}.{}", field.name), inner, "field"));
                    }
                }
            }
        }
        found
    }

    /// The type of a value, without working it out only to offer its name.
    fn type_so_far(&self, id: Id) -> Type {
        self.value_types.get(&id).cloned().unwrap_or(Type::Wrong)
    }

    /// What can be named or called here, without what the language brings.
    pub fn values_here(&mut self) -> Vec<(String, Type, &'static str)> {
        let mut found = vec![];
        for (name, what) in self.visible_names() {
            match what {
                Found::Local(id) => found.push((name, self.ctx.locals[id].ty.clone(), "name")),
                Found::Decl(id) if self.decls[id].file != self.language => {
                    let ty = match &self.decls[id].kind {
                        DeclKind::Fn(function)
                        | DeclKind::View(function)
                        | DeclKind::Screen(function) => {
                            let inputs = function
                                .inputs
                                .iter()
                                .map(|input| input.ty.clone())
                                .collect();
                            Type::Fn(inputs, std::rc::Rc::new(function.result.clone()))
                        }
                        _ => match self.nodes[id] {
                            Node::Let(_) | Node::State(_) | Node::Source(_) => self.type_so_far(id),
                            _ => continue,
                        },
                    };
                    let kind = match self.nodes[id] {
                        Node::Let(_) => "let",
                        Node::State(_) => "state",
                        Node::Source(_) => "source",
                        Node::View(_) => "view",
                        Node::Screen(_) => "screen",
                        _ => "function",
                    };
                    found.push((name, ty, kind));
                }
                _ => {}
            }
        }
        found
    }

    /// What a call of this gives, when no `T` is in it.
    fn gives(&self, id: Id) -> Option<Type> {
        let result = match &self.decls[id].kind {
            DeclKind::Fn(function) => match &function.result {
                Type::OrError(of, _) => (**of).clone(),
                ty => ty.clone(),
            },
            DeclKind::Screen(function) => {
                Type::named(self.known.screen, std::slice::from_ref(&function.result))
            }
            _ => return None,
        };
        let open = result.any(&mut |ty| matches!(ty, Type::Generic(..)));
        (!open && result != Type::Nil).then_some(result)
    }

    // Each kind of value.

    pub fn infer(&mut self, tree: &'a tree::Expr, hint: Option<&Type>) -> Expr {
        self.infer_in(tree, Choice::Value(hint))
    }

    pub(super) fn infer_in(&mut self, tree: &'a tree::Expr, choice: Choice<'_>) -> Expr {
        self.deep += 1;
        let value = self.any_value(tree, choice);
        self.deep -= 1;
        // A value made of the one before, and so on, has a type that can double in size with every line.
        let mut parts = 0;
        let too_big = self.known(&value.ty).any(&mut |_| {
            parts += 1;
            parts > LARGEST
        });
        if too_big {
            self.error(
                "E011",
                tree.span,
                format!("The type of this is made of more than {LARGEST} others"),
                "use a `type` with a name for a part of it",
            );
            return wrong(tree.span);
        }
        value
    }

    fn any_value(&mut self, tree: &'a tree::Expr, choice: Choice<'_>) -> Expr {
        let hint = choice.hint();
        self.probe(tree.span, hint);
        let span = tree.span;
        let hint = hint.map(|ty| self.known(ty));
        // Around a value it makes no difference whether it can be missing or is private.
        let inner = hint.as_ref().map(|ty| {
            let mut ty = ty.clone();
            while let Type::Maybe(of) | Type::Private(of) | Type::OrError(of, _) = &ty {
                ty = (**of).clone();
            }
            ty
        });
        let inner = inner.as_ref();
        match &tree.kind {
            Tree::Nil => match &hint {
                Some(ty @ Type::Maybe(_)) => expr(ExprKind::Nil, ty.clone(), span),
                _ => expr(ExprKind::Nil, Type::Nil, span),
            },
            Tree::Bool(value) => expr(ExprKind::Bool(*value), Type::Bool, span),
            Tree::Int(value) => expr(ExprKind::Int(*value), Type::Int, span),
            Tree::Num(value) => expr(ExprKind::Num(*value), Type::Num, span),
            Tree::Duration(value) => expr(ExprKind::Duration(*value), Type::Duration, span),
            Tree::Color(value) => expr(
                ExprKind::Color(*value),
                Type::named(self.known.rgb, &[]),
                span,
            ),
            Tree::Text(pieces) => self.text(pieces, span),
            Tree::Name(name) => self.name(name, span, inner),
            Tree::Dot(name) => self.dot(name, &[], inner, span),
            Tree::Member { of, name } => self.member(of, name, span, inner),
            Tree::IfThere { of, then } => self.if_there(of, then, inner, span),
            Tree::There => match self.ctx.looked_into.last() {
                Some(&id) => self.local(id, span),
                None => wrong(span),
            },
            Tree::Index { of, index } => self.index(of, index, span),
            Tree::Call { of, inputs, block } => {
                self.call(of, inputs, block.as_ref(), hint.as_ref(), span)
            }
            Tree::Record { path, from, fields } => {
                self.record(path, from.as_deref(), fields, inner, span)
            }
            Tree::List(items) => self.list(items, inner, span),
            Tree::Map(items) => self.map(items, inner, span),
            Tree::Unary(with, of) => self.unary(*with, of, inner, span),
            Tree::Binary(with, left, right) => self.binary(*with, left, right, choice, span),
            Tree::Small { names, body } => {
                let (inputs, result) = match inner {
                    Some(Type::Fn(inputs, result)) => (inputs.to_vec(), (**result).clone()),
                    _ if names.is_empty() => {
                        self.opens.push(None);
                        (vec![], Type::Open(self.opens.len() - 1))
                    }
                    _ => {
                        let name = &names[0].text;
                        self.error(
                            "E011",
                            names[0].span,
                            format!("Nothing here says which type `{name}` has"),
                            format!("write the type of the function, as in `let f: (int) -> int = {name} => ..`"),
                        );
                        return wrong(span);
                    }
                };
                self.small(names, body, &inputs, &result, span)
            }
            Tree::If {
                branches,
                otherwise,
            } => self.if_(branches, otherwise.as_ref(), choice, span),
            Tree::Match { value, arms } => self.match_(value, arms, choice, span),
            Tree::Has(path) => self.has(path, span),
            Tree::HasAsset(kind, name) => {
                expr(ExprKind::HasAsset(*kind, name.clone()), Type::Bool, span)
            }
            Tree::Fail(why, message) => self.fail(why, message.as_deref(), span),
            Tree::Paren(of) => {
                let was_list = std::mem::replace(&mut self.ctx.in_list, false);
                let value = self.infer_in(of, choice);
                self.ctx.in_list = was_list;
                if self.plain.contains(&(self.ctx.file, value.span)) {
                    self.plain.insert((self.ctx.file, span));
                }
                Expr { span, ..value }
            }
        }
    }

    /// `a?.b` is what `if let x = a { x.b } else { nil }` is. When `b` gives nothing, there is no `else`.
    fn if_there(
        &mut self,
        of: &'a tree::Expr,
        then: &'a tree::Expr,
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        let of = self.infer(of, None);
        let ty = self.known(&of.ty);
        let (source, rest) = (self.source(of.span), self.source(span));
        // From the dot on
        let rest = rest[of.span.end - span.start..]
            .trim_start()
            .trim_start_matches('?');
        let handler = match self.ctx.result {
            Some(Type::OrError(..)) => "else fail",
            _ => "else err { return }",
        };
        let asks = matches!(ty.open().0, Type::Maybe(_));
        match ty.open().0 {
            ty if asks || ty.is_wrong() => {}
            Type::OrError(..) => {
                let message =
                    format!("`{source}` can fail, and `?.` only looks into what can be `nil`");
                let fix =
                    format!("write `let x = {source} {handler}` before it, and then `x{rest}`");
                self.error("E014", of.span, message, fix);
            }
            _ => {
                let message = format!("`{source}` is never `nil`, so `?.` asks nothing");
                let fix = format!("write `{source}{rest}`");
                let place = Span {
                    start: of.span.end,
                    end: then_dot(self.texts[self.ctx.file], of.span.end),
                };
                self.error("E015", of.span, message, fix).edit(place, "");
            }
        }
        self.ctx.locals.push(Local {
            name: "_".into(),
            span: of.span,
            ty: super::statements::inside(&ty),
            kind: LocalKind::Let,
            depth: self.ctx.depth,
        });
        let local = self.ctx.locals.len() - 1;
        self.ctx.looked_into.push(local);
        let there = self.infer(then, hint);
        self.ctx.looked_into.pop();
        let got = self.known(&there.ty);
        if let Type::OrError(..) = got {
            let message = format!(
                "`{}` can fail, and nothing after a `?.` handles that",
                self.source(span)
            );
            let fix = format!("write `if let x = {source} {{ x{rest} {handler} }}`");
            self.error("E014", span, message, fix);
            return wrong(span);
        }
        if !asks || got.is_wrong() {
            return wrong(span);
        }
        let condition = Condition::Let(local, of);
        let (body, otherwise, ty) = if matches!(got.open().0, Type::Nil | Type::View) {
            self.unused(&there);
            let kind = StmtKind::Expr {
                value: there,
                handler: None,
            };
            let body = Block {
                statements: vec![Stmt { kind, span }],
                value: None,
                span,
            };
            (body, None, Type::Nil)
        } else {
            let gives = |value| Block {
                statements: vec![],
                value: Some(Box::new(value)),
                span,
            };
            let nil = expr(ExprKind::Nil, Type::Nil, span);
            let mut both = self
                .join(vec![there, nil], Role::Branch)
                .into_iter()
                .map(gives);
            let body = both.next().unwrap_or_default();
            let ty = body
                .value
                .as_ref()
                .map_or(Type::Wrong, |value| value.ty.clone());
            (body, both.next(), ty)
        };
        let branches = vec![Branch { condition, body }];
        let kind = ExprKind::If {
            branches,
            otherwise,
        };
        expr(kind, ty, span)
    }

    fn text(&mut self, pieces: &'a [tree::Piece], span: Span) -> Expr {
        let mut private = false;
        let pieces = pieces
            .iter()
            .map(|piece| match piece {
                tree::Piece::Text(text) => Piece::Text(text.clone()),
                tree::Piece::Value(value) => {
                    let value = self.plain(value, None);
                    private |= value.ty.open().1;
                    self.can_be_text(&value);
                    Piece::Value(value)
                }
            })
            .collect();
        let ty = if private {
            Type::private(Type::Text)
        } else {
            Type::Text
        };
        expr(ExprKind::Text(pieces), ty, span)
    }

    fn can_be_text(&mut self, value: &Expr) {
        let mut ty = self.known(&value.ty).open().0.clone();
        while let Type::Named(id, _) = &ty
            && let Some(of) = self.inside.get(id)
        {
            ty = of.open().0.clone();
        }
        if matches!(
            ty,
            Type::Wrong
                | Type::Never
                | Type::Int
                | Type::Num
                | Type::Bool
                | Type::Text
                | Type::Duration
                | Type::Time
                | Type::Date
        ) {
            return;
        }
        let (source, shown) = (self.source(value.span), self.show(&value.ty));
        if matches!(ty, Type::Maybe(_)) {
            self.error(
                "E013",
                value.span,
                format!("`{source}` can be `nil`, and then the text has nothing to show"),
                format!("write `{source} ?? ..` with what to show then"),
            );
            return;
        }
        let fields: Vec<String> = match &ty {
            Type::Named(id, _) => self
                .fields(*id)
                .iter()
                .filter(|field| field.ty == Type::Text)
                .map(|field| format!("{source}.{}", field.name))
                .collect(),
            _ => vec![],
        };
        let fix = match (&ty, fields.as_slice()) {
            (_, [first, ..]) => format!("write one of its fields, such as `{first}`"),
            (Type::List(of), _) if **of == Type::Text => format!("write `{source}.join(\", \")`"),
            _ => "write what of it should be shown".to_string(),
        };
        self.error(
            "E010",
            value.span,
            format!("{} can't be put in a text", capital(&a(&shown))),
            fix,
        );
    }

    pub fn local(&self, id: LocalId, span: Span) -> Expr {
        let ty = self.known(&self.ctx.locals[id].ty);
        if self.ctx.locals[id].kind == LocalKind::Source {
            return expr(
                ExprKind::LocalSource {
                    of: id,
                    inputs: vec![],
                },
                ty,
                span,
            );
        }
        // A test before this showed that it's there.
        if self.ctx.there.contains(&id)
            && let (Type::Maybe(of), private) = ty.open()
        {
            let of = if private {
                Type::private((**of).clone())
            } else {
                (**of).clone()
            };
            let inner = expr(ExprKind::Local(id), ty.clone(), span);
            return expr(ExprKind::Open(Box::new(inner)), of, span);
        }
        expr(ExprKind::Local(id), ty, span)
    }

    fn name(&mut self, name: &str, span: Span, hint: Option<&Type>) -> Expr {
        match self.find(name, span) {
            Some(Found::Local(id)) => self.local(id, span),
            Some(Found::Decl(id)) => {
                let result = self.decl(id, None, span, hint);
                if self.env_names.get(name) == Some(&self.decls[id].file)
                    && let Node::Let(binding) = self.nodes[id]
                {
                    match (&binding.value.kind, &result.ty) {
                        (Tree::Bool(b), Type::Bool) => {
                            return expr(ExprKind::Bool(*b), Type::Bool, span);
                        }
                        (Tree::Int(n), Type::Int) => {
                            return expr(ExprKind::Int(*n), Type::Int, span);
                        }
                        (Tree::Num(f), Type::Num) => {
                            return expr(ExprKind::Num(*f), Type::Num, span);
                        }
                        (Tree::Nil, ty @ Type::Maybe(_)) => {
                            return expr(ExprKind::Nil, ty.clone(), span);
                        }
                        (Tree::Text(parts), Type::Text) => {
                            let mut text = String::new();
                            for piece in parts {
                                let tree::Piece::Text(s) = piece else {
                                    return result;
                                };
                                text.push_str(s);
                            }
                            return expr(ExprKind::Text(vec![Piece::Text(text)]), Type::Text, span);
                        }
                        _ => {}
                    }
                }
                result
            }
            Some(Found::ScopeInput(scope, at)) => self.scope_input(scope, at, None, span),
            Some(Found::File(_)) => {
                self.error(
                    "E008",
                    span,
                    format!("`{name}` is a file, not a value"),
                    format!("write `{name}.` and a name from it"),
                );
                wrong(span)
            }
            None => {
                if crate::at::is_hole(name) {
                    return wrong(span);
                }
                // A look or a case without its dot.
                self.unknown(name, span, "name");
                wrong(span)
            }
        }
    }

    fn scope_input(&mut self, scope: Id, at: usize, of: Option<Box<Expr>>, span: Span) -> Expr {
        let ty = match &self.decls[scope].kind {
            DeclKind::Scope { inputs, .. } => inputs[at].ty.clone(),
            _ => Type::Wrong,
        };
        expr(ExprKind::ScopeInput(scope, at, of), ty, span)
    }

    /// A declaration as a value.
    pub fn decl(
        &mut self,
        id: Id,
        scope: Option<Box<Expr>>,
        span: Span,
        hint: Option<&Type>,
    ) -> Expr {
        let shown = self.path_of(id);
        match self.nodes[id] {
            Node::Let(_) | Node::State(_) | Node::Word(_) => {
                let ty = self.value_type(id);
                expr(ExprKind::Decl(id, scope), ty, span)
            }
            Node::Theme(_) => expr(
                ExprKind::Decl(id, None),
                Type::named(self.known.theme, &[]),
                span,
            ),
            Node::Source(it) => {
                let ty = self.value_type(id);
                if !it.inputs.is_empty() {
                    if self.ctx.asked {
                        let kind = ExprKind::Source {
                            of: id,
                            scope,
                            inputs: it.inputs.iter().map(|_| None).collect(),
                        };
                        return expr(kind, Type::named(self.known.source, &[ty]), span);
                    }
                    let names: Vec<_> = it.inputs.iter().map(|input| &*input.name.text).collect();
                    self.error(
                        "E020",
                        span,
                        format!(
                            "`{shown}` has one value for each `{}`",
                            names.join("` and `")
                        ),
                        format!("write `{shown}({})`", names.join(", ")),
                    );
                    return wrong(span);
                }
                let kind = ExprKind::Source {
                    of: id,
                    scope,
                    inputs: vec![],
                };
                expr(kind, Type::named(self.known.source, &[ty]), span)
            }
            Node::Fn(_) | Node::View(_) => {
                let (DeclKind::Fn(function) | DeclKind::View(function)) = &self.decls[id].kind
                else {
                    return wrong(span);
                };
                let inputs: Vec<Type> = function.inputs.iter().map(|i| i.ty.clone()).collect();
                let ty = Type::Fn(inputs.into(), std::rc::Rc::new(function.result.clone()));
                let opens = self.open_for(id);
                let ty = ty.fill(id, &opens);
                if !opens.is_empty() {
                    let Some(hint) = hint else {
                        self.error(
                            "E011",
                            span,
                            format!("Nothing here says which types `{shown}` is for"),
                            "call it, or write the type of the name it goes to",
                        );
                        return wrong(span);
                    };
                    self.learn(&ty, hint);
                }
                self.fills |= id == self.known.fill_language;
                self.stills |= id == self.known.still || id == self.known.capture;
                expr(ExprKind::Fn(Target::Decl(id)), ty, span)
            }
            Node::Screen(_) | Node::Behavior(_) => {
                let what = self.what(id);
                self.error(
                    "E008",
                    span,
                    format!("`{shown}` is {what}, and it isn't called here"),
                    format!("write `{shown}(..)`"),
                );
                wrong(span)
            }
            _ => {
                let what = self.what(id);
                let fix = match self.nodes[id] {
                    Node::Enum(it) => match it.cases.first() {
                        Some(case) => format!(
                            "name one of its cases, such as `{shown}.{}`",
                            case.name.text
                        ),
                        None => String::new(),
                    },
                    Node::Record(_) => format!("write `{shown} {{ .. }}` to make one"),
                    Node::New(_) => format!("write `{shown}(..)` to make one"),
                    Node::Scope(_) => format!("write `{shown}.current` for the one that is open"),
                    _ => String::new(),
                };
                self.error(
                    "E008",
                    span,
                    format!("`{shown}` is {what}, not a value"),
                    fix,
                );
                wrong(span)
            }
        }
    }

    /// Fresh types to work out for the `T`s of a declaration.
    pub fn open_for(&mut self, id: Id) -> Vec<Type> {
        let start = self.opens.len();
        let count = self.generics(id).len();
        self.opens.extend((0..count).map(|_| None));
        (start..start + count).map(Type::Open).collect()
    }

    // Dots.

    /// `.small` or `.Failed(why)`, which mean something only with the type that is wanted.
    pub fn dot(
        &mut self,
        name: &'a tree::Name,
        values: &'a [tree::Arg],
        want: Option<&Type>,
        span: Span,
    ) -> Expr {
        let text = &name.text;
        match want {
            Some(Type::Wrong) => return wrong(span),
            Some(Type::Look(part)) => {
                let (part, own) = (*part, name.span);
                return self.look_name(part, text, span, own);
            }
            Some(want @ Type::Named(id, _)) => {
                if let Some(group) = self.theme_group(want) {
                    return self.theme_value(group, name, want, span);
                }
                if *id == self.known.rgb
                    && values.is_empty()
                    && self.theme_names("colors").contains(&text.as_str())
                {
                    self.error(
                        "E010",
                        span,
                        format!("`.{text}` is a colour of the theme, so it isn't known here"),
                        OF_THEME,
                    );
                    return wrong(span);
                }
                if *id == self.known.brush
                    && values.is_empty()
                    && !self.cases(*id).iter().any(|case| case.name == *text)
                {
                    let color = Type::named(self.known.color, &[]);
                    let inner = self.theme_value("colors", name, &color, span);
                    return expr(
                        ExprKind::Case {
                            case: 0,
                            values: vec![inner],
                        },
                        want.clone(),
                        span,
                    );
                }
                if matches!(self.nodes[*id], Node::Enum(_)) {
                    return self.case(*id, want, name, values, span);
                }
            }
            // `cards.sum(.likes)` is short for `cards.sum(c => c.likes)`.
            Some(Type::Fn(inputs, result)) if inputs.len() == 1 && values.is_empty() => {
                let input = self.known(&inputs[0]);
                self.ctx.locals.push(Local {
                    name: "_".into(),
                    span,
                    ty: input.clone(),
                    kind: LocalKind::Input,
                    depth: self.ctx.depth + 1,
                });
                let local = self.ctx.locals.len() - 1;
                let of = expr(ExprKind::Local(local), input.clone(), span);
                let value = self.member_of(of, name, span);
                let value = self.fit(value, result, Role::Other("the function here gives"));
                let ty = Type::Fn([input].into(), std::rc::Rc::new(value.ty.clone()));
                let body = Block {
                    statements: vec![],
                    value: Some(Box::new(value)),
                    span,
                };
                let inputs = vec![Some(local)];
                return expr(ExprKind::Small { inputs, body }, ty, span);
            }
            _ => {}
        }
        let mut owners: Vec<String> = vec![];
        for (shown, found) in self.visible_names() {
            if let Found::Decl(id) = found
                && self.cases(id).iter().any(|case| case.name == *text)
            {
                owners.push(format!("{shown}.{text}"));
            }
        }
        let (message, fix) = match want {
            Some(want) if !want.has_open() => {
                let shown = self.show(want);
                (
                    format!(
                        "`.{text}` means nothing here, because this takes {}",
                        a(&shown)
                    ),
                    String::new(),
                )
            }
            _ => (
                format!("Nothing here says what `.{text}` belongs to"),
                match owners.first() {
                    Some(first) => format!("write `{first}`"),
                    None => "write the name of its `enum` before the dot".into(),
                },
            ),
        };
        self.error("E011", span, message, fix);
        wrong(span)
    }

    /// A case of an `enum`, with its values.
    fn case(
        &mut self,
        id: Id,
        want: &Type,
        name: &'a tree::Name,
        values: &'a [tree::Arg],
        span: Span,
    ) -> Expr {
        let cases = self.cases(id);
        let shown = self.path_of(id);
        let found = cases
            .iter()
            .position(|case| case.name == name.text)
            .or_else(|| {
                // Choices such as `.between` are written like looks. They come only with the language and with plugins.
                let from_outside = self.files[self.decls[id].file].from != From::App;
                let plain = cases.iter().all(|case| case.message.is_none());
                cases
                    .iter()
                    .position(|case| from_outside && plain && snake(&case.name) == name.text)
            });
        let Some(at) = found else {
            if self.decls[id].file == self.language
                && self.decls[id].name == "Way"
                && let Some(new) = super::renamed::way_case(&name.text)
            {
                self.error(
                    "E006",
                    name.span,
                    format!("`{shown}` has no case `{}` (it is now `{new}`)", name.text),
                    format!("write `.{new}`"),
                )
                .edit(name.span, new);
                return wrong(span);
            }
            let names: Vec<String> = cases.iter().map(|case| case.name.clone()).collect();
            let close = closest(&name.text, names.iter().map(String::as_str)).map(str::to_string);
            let fix = match &close {
                Some(close) => format!("write `.{close}`"),
                None => format!("it has {}", all_of(&names[..names.len().min(8)])),
            };
            let error = self.error(
                "E006",
                name.span,
                format!("`{shown}` has no case `{}`", name.text),
                fix,
            );
            if let Some(close) = close {
                error.edit(name.span, close);
            }
            return wrong(span);
        };
        if id == self.known.brush && at == 4 && self.ctx.file != self.language {
            self.error(
                "E092",
                span,
                "`Brush.Shader` is made only by `shader(..)`",
                "write `shader(fn_name, .., else: .card)` instead",
            );
            return wrong(span);
        }
        self.mark(name.span, || Means::Case(id, at));
        let of = match want {
            Type::Named(_, of) => of.clone(),
            _ => [].into(),
        };
        let case = &cases[at];
        if values.len() != case.values.len() {
            let wanted: Vec<String> = case
                .values
                .iter()
                .map(|(name, ty)| {
                    let ty = self.show(&ty.fill(id, &of));
                    if name.is_empty() {
                        ty
                    } else {
                        format!("{name}: {ty}")
                    }
                })
                .collect();
            let fix = if wanted.is_empty() {
                format!("write only `.{}`", case.name)
            } else {
                format!("write `.{}({})`", case.name, wanted.join(", "))
            };
            self.error(
                "E020",
                span,
                format!(
                    "`.{}` holds {}, but there {} {}",
                    case.name,
                    super::count(case.values.len(), "value"),
                    if values.len() == 1 { "is" } else { "are" },
                    values.len()
                ),
                fix,
            );
            return wrong(span);
        }
        let mut given: Vec<Option<Expr>> = case.values.iter().map(|_| None).collect();
        let mut next = 0;
        for value in values {
            let place = match &value.name {
                Some(name) => case.values.iter().position(|(n, _)| *n == name.text),
                None => (next..given.len()).find(|&at| given[at].is_none()),
            };
            let Some(place) = place.filter(|&at| given[at].is_none()) else {
                let name = value.name.as_ref();
                let text = name.map_or("", |name| &name.text);
                self.error(
                    "E020",
                    name.map_or(value.value.span, |name| name.span),
                    format!("`.{}` has no value `{text}` left", case.name),
                    "",
                );
                return wrong(span);
            };
            next = place + 1;
            if let Some(name) = &value.name {
                self.mark(name.span, || Means::Held(id, at, place));
            }
            let (field, ty) = &case.values[place];
            let ty = ty.fill(id, &of);
            let before = self.errors.len();
            let was_list = std::mem::replace(&mut self.ctx.in_list, true);
            given[place] = Some(self.value(&value.value, &ty, Role::Input(field, &case.name)));
            self.ctx.in_list = was_list;
            if let Some(name) = &value.name {
                self.repair_both(before, name, &value.value);
            }
        }
        if id == self.known.transition && at == 1 {
            self.check_spring(&given);
        }
        let values = given.into_iter().flatten().collect();
        expr(ExprKind::Case { case: at, values }, want.clone(), span)
    }

    /// What stands before a dot, when that isn't a value: a file, a type, an effect or a scope.
    pub fn head(&mut self, tree: &'a tree::Expr) -> Option<Head> {
        match &tree.kind {
            Tree::Name(name) => match self.find(name, tree.span)? {
                Found::File(file) => Some(Head::File(file)),
                Found::Decl(id) => match self.nodes[id] {
                    Node::Enum(_)
                    | Node::Record(_)
                    | Node::New(_)
                    | Node::Scope(_)
                    | Node::Effect(_) => Some(Head::Decl(id)),
                    _ => None,
                },
                _ => None,
            },
            Tree::Member { of, name } => {
                let Tree::Name(first) = &of.kind else {
                    return None;
                };
                if let Some(id) = self.seen_type(first, &name.text) {
                    self.mark(name.span, || Means::Decl(id));
                    return Some(Head::Decl(id));
                }
                let Some(Found::File(file)) = self.find(first, of.span) else {
                    return None;
                };
                // There is none yet when it's still to be made.
                let id = *self.own.get(file)?.get(&*name.text)?;
                let named = matches!(
                    self.nodes[id],
                    Node::Enum(_)
                        | Node::Record(_)
                        | Node::New(_)
                        | Node::Scope(_)
                        | Node::Effect(_)
                );
                if !named || !self.decls[id].public {
                    return None;
                }
                self.mark(name.span, || Means::Decl(id));
                Some(Head::Decl(id))
            }
            _ => None,
        }
    }

    fn member(
        &mut self,
        of: &'a tree::Expr,
        name: &'a tree::Name,
        span: Span,
        hint: Option<&Type>,
    ) -> Expr {
        if matches!(&of.kind, Tree::Name(n) if n == "settings")
            && !self.visible_names().iter().any(|(n, _)| n == "settings")
            && let Some(idx) = self
                .plugin_settings
                .iter()
                .position(|s| s.file == self.ctx.file && s.name == name.text)
        {
            use crate::settings::Literal;
            self.mark(of.span, || Means::Word("the settings of this plugin"));
            self.mark(name.span, || Means::Setting(idx));
            let setting = &self.plugin_settings[idx];
            let (kind, ty) = match &setting.value {
                Literal::Number(n) if setting.ty == "duration" => {
                    (ExprKind::Duration(*n), Type::Duration)
                }
                Literal::Number(n) => (ExprKind::Int(*n), Type::Int),
                Literal::Text(text) => {
                    (ExprKind::Text(vec![Piece::Text(text.clone())]), Type::Text)
                }
                Literal::Bool(b) => (ExprKind::Bool(*b), Type::Bool),
                Literal::Case(case) => {
                    let Some(&id) = self.own[self.ctx.file].get(&*setting.ty) else {
                        return wrong(span);
                    };
                    (
                        ExprKind::Case {
                            case: *case,
                            values: vec![],
                        },
                        Type::named(id, &[]),
                    )
                }
            };
            return expr(kind, ty, span);
        }
        match self.head(of) {
            Some(Head::File(file)) => match self.find_in(file, &name.text, name.span) {
                Some(id) => self.decl(id, None, span, hint),
                None => wrong(span),
            },
            Some(Head::Decl(id)) => self.static_member(id, name, span),
            None => {
                if self.ctx.in_list
                    && matches!(of.kind, Tree::Dot(_))
                    && self.texts[self.ctx.file]
                        .get(of.span.end..name.span.start)
                        .is_some_and(|gap| gap.contains('\n'))
                {
                    let source = self.source(of.span);
                    self.error(
                        "E008",
                        name.span,
                        format!(
                            "`.{}` on a new line goes on with `{source}` above it",
                            name.text
                        ),
                        "put a `,` after the line above to begin a new item",
                    )
                    .edit(
                        Span {
                            start: of.span.end,
                            end: of.span.end,
                        },
                        ",",
                    );
                    return wrong(span);
                }
                let of = self.plain(of, None);
                self.probe_member(name.span, &of.ty);
                self.member_of(of, name, span)
            }
        }
    }

    /// `Filter.All`, `Account.current` or `Http.get` as a value.
    fn static_member(&mut self, id: Id, name: &'a tree::Name, span: Span) -> Expr {
        self.probe_static(name.span, id);
        // `App.wide`
        if let Some(own) = self.belongs_to(id, &name.text)
            && matches!(self.nodes[own], Node::State(_))
        {
            self.mark(name.span, || Means::Decl(own));
            return expr(ExprKind::Decl(own, None), self.value_type(own), span);
        }
        match self.nodes[id] {
            Node::Enum(it) if it.generics.is_empty() => {
                self.case(id, &Type::named(id, &[]), name, &[], span)
            }
            Node::Scope(_) if name.text == "current" => {
                self.mark(name.span, || Means::Word(CURRENT));
                let ty = Type::maybe(Type::named(id, &[]));
                expr(ExprKind::Current(id), ty, span)
            }
            Node::Scope(_) if self.ctx.listening => match self.scope_source(id, name) {
                Some(Some(source)) => self.decl(source, None, span, None),
                Some(None) => wrong(span),
                None => {
                    let shown = self.path_of(id);
                    self.error(
                        "E008",
                        name.span,
                        format!("`{shown}` has no `{}`", name.text),
                        format!("write `{shown}.current` for the one that is open"),
                    );
                    wrong(span)
                }
            },
            Node::Effect(_) => {
                let Some(at) = self.effect_part(id, name) else {
                    return wrong(span);
                };
                let DeclKind::Effect { calls, .. } = &self.decls[id].kind else {
                    return wrong(span);
                };
                match &calls[at].kind {
                    EffectKind::Call { inputs, .. } if opens(inputs) && !self.ctx.asked => {
                        self.error(
                            "E085",
                            span,
                            format!(
                                "`{}` is open while a block runs, so it can only be called",
                                name.text
                            ),
                            format!("write `{}.{}() {{ .. }}`", self.path_of(id), name.text),
                        );
                        wrong(span)
                    }
                    EffectKind::Call { inputs, result, .. } => {
                        // A test answers whether it opens, and the block still runs.
                        let (inputs, result) = plain(inputs, result);
                        let inputs: Vec<Type> = inputs.iter().map(|i| i.ty.clone()).collect();
                        let ty = Type::Fn(inputs.into(), std::rc::Rc::new(result.clone()));
                        self.effect_needed(id, span);
                        expr(ExprKind::Fn(Target::Effect(id, at)), ty, span)
                    }
                    EffectKind::Event(_) => {
                        let shown = self.path_of(id);
                        self.error(
                            "E075",
                            span,
                            format!("`{shown}.{}` is an event, not a value", name.text),
                            format!(
                                "write `on {shown}.{} {{ }}` at the top of the file or in a view",
                                name.text
                            ),
                        );
                        wrong(span)
                    }
                }
            }
            _ => {
                let (shown, what) = (self.path_of(id), self.what(id));
                self.error(
                    "E008",
                    name.span,
                    format!("`{shown}` is {what}, and has no `{}` of its own", name.text),
                    format!("`{}` is asked of one `{shown}`, not of the type", name.text),
                );
                wrong(span)
            }
        }
    }

    /// The place of a call or an event in an effect. The error is noted.
    pub fn effect_part(&mut self, id: Id, name: &tree::Name) -> Option<usize> {
        let DeclKind::Effect { calls, .. } = &self.decls[id].kind else {
            return None;
        };
        let found = calls.iter().position(|call| call.name == name.text);
        if let Some(at) = found {
            self.mark(name.span, || Means::Part(id, at));
            return found;
        }
        let names: Vec<String> = calls.iter().map(|call| call.name.clone()).collect();
        let shown = self.path_of(id);
        let close = closest(&name.text, names.iter().map(String::as_str)).map(str::to_string);
        let fix = match &close {
            Some(close) => format!("write `{shown}.{close}`"),
            None => format!("it has {}", all_of(&names)),
        };
        let error = self.error(
            "E008",
            name.span,
            format!("`{shown}` has no `{}`", name.text),
            fix,
        );
        if let Some(close) = close {
            error.edit(name.span, close);
        }
        None
    }

    /// A field, or what a built-in type has.
    pub fn member_of(&mut self, of: Expr, name: &tree::Name, span: Span) -> Expr {
        let ty = self.known(&of.ty);
        let (inner, private) = ty.open();
        let hide = |ty: Type| if private { Type::private(ty) } else { ty };
        let text = name.text.as_str();
        match inner {
            Type::Wrong | Type::Never => return wrong(span),
            Type::Maybe(_) => {
                let source = self.source(of.span);
                let local = matches!(of.kind, ExprKind::Local(id) if self.ctx.locals[id].kind != LocalKind::Var);
                let fix = if local {
                    format!(
                        "write `if {source} != nil {{ }}` around it, or `let x = {source} else {{ return }}` before it"
                    )
                } else {
                    format!(
                        "write `if let x = {source} {{ x.{text} }}`, or `let x = {source} else {{ return }}` before it"
                    )
                };
                self.error(
                    "E013",
                    of.span,
                    format!("`{source}` can be `nil`, so it may have no `{text}`"),
                    fix,
                );
                return wrong(span);
            }
            Type::Named(id, types) => {
                let id = *id;
                match self.nodes[id] {
                    Node::Record(_) => {
                        let fields = self.fields(id);
                        if let Some(at) = fields.iter().position(|field| field.name == text) {
                            self.mark(name.span, || Means::Field(id, at));
                            let ty = self.field_type(id, &fields[at], types);
                            return expr(ExprKind::Field(Box::new(of), at), hide(ty), span);
                        }
                    }
                    Node::New(_) if text == "raw" => {
                        self.mark(name.span, || Means::Word(RAW));
                        let ty = self.inside.get(&id).cloned().unwrap_or(Type::Wrong);
                        return expr(ExprKind::Raw(Box::new(of)), hide(ty), span);
                    }
                    Node::Enum(_) if text == "message" => {
                        self.mark(name.span, || Means::Word(MESSAGE));
                        if let Some(case) = self.case_without_message(id) {
                            let shown = self.path_of(id);
                            self.error(
                                "E042",
                                name.span,
                                format!(
                                    "`{shown}` has no `message`, because `{case}` doesn't say one"
                                ),
                                "use a `match`, or write a text after each case",
                            );
                            return wrong(span);
                        }
                        return expr(ExprKind::Message(Box::new(of)), hide(Type::Text), span);
                    }
                    Node::Scope(_) => {
                        if let Some(value) = self.scope_member(id, of, name, span) {
                            let ty = hide(value.ty);
                            return Expr { ty, ..value };
                        }
                        return wrong(span);
                    }
                    _ => {}
                }
            }
            _ => {
                let (id, types) = match inner {
                    Type::Text => (self.known.text, vec![]),
                    Type::Num => (self.known.num, vec![]),
                    Type::List(item) => (self.known.list, vec![(**item).clone()]),
                    Type::Map(key, value) => {
                        (self.known.map, vec![(**key).clone(), (**value).clone()])
                    }
                    _ => (usize::MAX, vec![]),
                };
                if id != usize::MAX {
                    let fields = self.fields(id);
                    if let Some(at) = fields.iter().position(|field| field.name == text) {
                        self.mark(name.span, || Means::Field(id, at));
                        let ty = fields[at].ty.fill(id, &types);
                        return expr(ExprKind::Field(Box::new(of), at), hide(ty), span);
                    }
                }
            }
        }
        self.no_member(&of, name);
        wrong(span)
    }

    /// A name inside an open scope: `account.login`.
    fn scope_member(&mut self, scope: Id, of: Expr, name: &tree::Name, span: Span) -> Option<Expr> {
        if let DeclKind::Scope { inputs, .. } = &self.decls[scope].kind
            && let Some(at) = inputs.iter().position(|input| input.name == name.text)
        {
            self.mark(name.span, || Means::Field(scope, at));
            return Some(self.scope_input(scope, at, Some(Box::new(of)), span));
        }
        let found = self
            .members
            .get(&scope)
            .into_iter()
            .flatten()
            .copied()
            .find(|&id| self.decls[id].name == name.text);
        let Some(id) = found else {
            self.no_member(&of, name);
            return None;
        };
        self.mark(name.span, || Means::Decl(id));
        if self.decls[id].file != self.home() && !self.decls[id].public {
            let (file, place) = (self.decls[id].file, self.decls[id].span);
            let shown = self.path_of(scope);
            self.error(
                "E004",
                name.span,
                format!("`{}` of `{shown}` is private to its file", name.text),
                format!(
                    "write `pub` before it in `{}.drip`, if others may read it",
                    self.files[file].name
                ),
            )
            .note(file, place, "it's declared here");
            return None;
        }
        Some(self.decl(id, Some(Box::new(of)), span, None))
    }

    /// Looks up a source declared inside `scope` for `on Scope.source.changed`.
    /// Returns `None` if no source has that name, `Some(None)` if it exists but is private, or `Some(Some(id))`.
    pub(super) fn scope_source(&mut self, scope: Id, name: &tree::Name) -> Option<Option<Id>> {
        let id = self
            .members
            .get(&scope)
            .into_iter()
            .flatten()
            .copied()
            .find(|&id| {
                self.decls[id].name == name.text && matches!(self.nodes[id], Node::Source(_))
            })?;
        self.mark(name.span, || Means::Decl(id));
        if self.decls[id].file != self.home() && !self.decls[id].public {
            let (file, place) = (self.decls[id].file, self.decls[id].span);
            let shown = self.path_of(scope);
            self.error(
                "E004",
                name.span,
                format!("`{}` of `{shown}` is private to its file", name.text),
                format!(
                    "write `pub` before it in `{}.drip`, if others may read it",
                    self.files[file].name
                ),
            )
            .note(file, place, "it's declared here");
            return Some(None);
        }
        Some(Some(id))
    }

    fn field_type(&self, id: Id, field: &Input, types: &[Type]) -> Type {
        let ty = field.ty.fill(id, types);
        match ty.open() {
            // The value of a source with a list or a map is never `nil`, also when it's private.
            (Type::Maybe(of), hides)
                if id == self.known.source
                    && field.name == "value"
                    && matches!(**of, Type::List(_) | Type::Map(..)) =>
            {
                let of = (**of).clone();
                if hides { Type::private(of) } else { of }
            }
            _ => ty,
        }
    }

    /// Everything that can stand after the dot of a value of this type, with what it gives.
    pub fn members_of(&mut self, ty: &Type) -> Vec<(String, Type, &'static str)> {
        let ty = self.known(ty);
        let (inner, _) = ty.open();
        let mut names = vec![];
        let (id, types): (Id, Vec<Type>) = match inner {
            Type::Named(id, of) => (*id, of.to_vec()),
            Type::Text => (self.known.text, vec![]),
            Type::Num => (self.known.num, vec![]),
            Type::List(item) => (self.known.list, vec![(**item).clone()]),
            Type::Map(key, value) => (self.known.map, vec![(**key).clone(), (**value).clone()]),
            _ => (usize::MAX, vec![]),
        };
        if id != usize::MAX {
            for field in self.fields(id).iter() {
                let ty = self.field_type(id, field, &types);
                names.push((field.name.clone(), ty, "field"));
            }
            match self.nodes[id] {
                Node::New(_) => {
                    let of = self.inside.get(&id).cloned().unwrap_or(Type::Wrong);
                    names.push(("raw".into(), of, "field"));
                }
                Node::Enum(_) if self.case_without_message(id).is_none() => {
                    names.push(("message".into(), Type::Text, "field"));
                }
                Node::Scope(_) => {
                    if let DeclKind::Scope { inputs, .. } = &self.decls[id].kind {
                        for input in inputs.iter() {
                            names.push((input.name.clone(), input.ty.clone(), "input"));
                        }
                    }
                    let inside = self.members.get(&id).cloned().unwrap_or_default();
                    let functions = (0..self.decls.len()).filter(|&f| {
                        self.decls[f].scope == Some(id) && matches!(self.nodes[f], Node::Fn(_))
                    });
                    let all: Vec<Id> = inside.into_iter().chain(functions).collect();
                    for id in all {
                        if self.decls[id].file == self.home() || self.decls[id].public {
                            let ty = self.gives(id).unwrap_or(Type::Nil);
                            names.push((self.decls[id].name.clone(), ty, "member"));
                        }
                    }
                }
                _ => {}
            }
        }
        let mut methods: Vec<(&str, Vec<Id>)> = self
            .methods
            .iter()
            .map(|(name, ids)| (*name, ids.clone()))
            .collect();
        methods.sort();
        // Those of this file and of the type's own file, which can be called with a dot too.
        let home = self.home_of(inner);
        let mut own: Vec<(&str, Vec<Id>)> = self
            .own_files()
            .chain(home)
            .flat_map(|file| &self.own[file])
            .filter(|&(_, &id)| {
                let theirs = !self.is_here(self.decls[id].file);
                (!theirs || self.decls[id].public) && self.goes_before(id, inner)
            })
            .map(|(name, &id)| (*name, vec![id]))
            .collect();
        own.sort();
        let language = methods.len();
        methods.extend(own);
        for (at, (name, ids)) in methods.into_iter().enumerate() {
            for id in ids {
                let DeclKind::Fn(function) = &self.decls[id].kind else {
                    continue;
                };
                if at >= language || self.same_head(&function.inputs[0].ty, inner) {
                    let result = function.result.clone();
                    let (first, inner) = (function.inputs[0].ty.clone(), inner.clone());
                    let opens = self.open_for(id);
                    self.learn(&first.fill(id, &opens), &inner);
                    let result = self.known(&result.fill(id, &opens));
                    names.push((format!("{name}(..)"), result, "function"));
                    break;
                }
            }
        }
        names
    }

    pub fn no_member(&mut self, of: &Expr, name: &tree::Name) {
        let (shown, source) = (self.show(&of.ty), self.source(of.span));
        let after = &self.texts[self.ctx.file][name.span.end..];
        if self.ctx.in_list
            && !after.starts_with('(')
            && self.texts[self.ctx.file]
                .get(of.span.end..name.span.start)
                .is_some_and(|gap| gap.contains('\n'))
        {
            self.error(
                "E008",
                name.span,
                format!(
                    "{} has no `{}`, because a line that starts with `.` goes on with the line above",
                    capital(&a(&shown)),
                    name.text
                ),
                "put a `,` after the line above to begin a new item",
            )
            .edit(
                Span {
                    start: of.span.end,
                    end: of.span.end,
                },
                ",",
            );
            return;
        }
        let all: Vec<String> = self
            .members_of(&of.ty)
            .into_iter()
            .map(|(name, _, _)| name)
            .collect();
        let plain = |name: &str| name.trim_end_matches("(..)").to_string();
        if all
            .iter()
            .any(|other| *other == format!("{}(..)", name.text))
        {
            self.error(
                "E008",
                name.span,
                format!("`{}` is a function, and it isn't called here", name.text),
                format!("write `{source}.{}(..)`", name.text),
            );
            return;
        }
        // A function of another file keeps its name in front.
        let elsewhere = self.uses[self.home()].iter().find_map(|&file| {
            let id = *self.own[file].get(&*name.text)?;
            (self.decls[id].public && self.goes_before(id, &of.ty)).then_some(id)
        });
        if let Some(id) = elsewhere {
            let path = self.path_of(id);
            self.error(
                "E008",
                name.span,
                format!("{} has no `{}`", capital(&a(&shown)), name.text),
                format!("write `{path}({source})`. A dot reaches only this file and the file of the type"),
            );
            return;
        }
        let names: Vec<String> = all.iter().map(|name| plain(name)).collect();
        let after = &self.texts[self.ctx.file][name.span.end..];
        let brackets = after.starts_with("()");
        // `first(..)` and `first { .. }` look for something.
        let looks = !brackets && (after.starts_with('(') || after.starts_with(" {"));
        let list = matches!(of.ty.open().0, Type::List(_));
        let fits = |ours: &str| match ours {
            "for" => list,
            // A map has a `get` too, but no first place.
            "get(0)" => list && !looks,
            _ => names
                .iter()
                .any(|name| Some(&**name) == ours.split(' ').next()),
        };
        let habit = HABITS
            .iter()
            .find(|(habit, ours)| *habit == name.text && fits(ours))
            .map(|(_, ours)| *ours);
        let close = habit.or_else(|| closest(&name.text, names.iter().map(String::as_str)));
        let fix = match close {
            Some("for") => format!("write `for item in {source} {{ }}`"),
            Some(close) => format!("write `{source}.{close}`"),
            None if names.is_empty() => String::new(),
            None => format!("it has {}", all_of(&names[..names.len().min(10)])),
        };
        // `!xs.isEmpty` can't become `!xs.len == 0`, and a `for` isn't a value.
        let edit = close.filter(|close| *close != "for" && !close.contains(' '));
        let edit = edit.map(|close| {
            let mut span = name.span;
            if brackets && close == "get(0)" {
                span.end += 2;
            }
            (span, close.to_string())
        });
        let mut message = format!("{} has no `{}`", capital(&a(&shown)), name.text);
        if matches!(of.ty, Type::Generic(..)) {
            message = format!("`{shown}` can be anything, so it has no `{}`", name.text);
        }
        let fix = if matches!(of.ty, Type::Generic(..)) {
            "take another function as an input that does this".to_string()
        } else {
            fix
        };
        let error = self.error("E008", name.span, message, fix);
        if let Some((span, close)) = edit {
            error.edit(span, close);
        }
    }

    // Lists, maps and records.

    fn index(&mut self, of: &'a tree::Expr, index: &'a tree::Expr, span: Span) -> Expr {
        let of = self.plain(of, None);
        let ty = self.known(&of.ty);
        let (inner, mut private) = ty.open();
        let (index, ty) = match inner {
            Type::List(item) => {
                let item = (**item).clone();
                (self.value(index, &Type::Int, Role::Place), item)
            }
            Type::Map(key, value) => {
                let (key, value) = ((**key).clone(), (**value).clone());
                // What is found says which keys there are.
                private |= self.compares_private(&key);
                (self.value(index, &key, Role::Key), Type::maybe(value))
            }
            Type::Wrong | Type::Never => {
                self.plain(index, None);
                return wrong(span);
            }
            Type::Maybe(_) => {
                let source = self.source(of.span);
                self.error(
                    "E013",
                    of.span,
                    format!("`{source}` can be `nil`, so it may have nothing in it"),
                    format!("write `let x = {source} else {{ return }}` before it"),
                );
                return wrong(span);
            }
            _ => {
                let shown = self.show(&of.ty);
                self.error(
                    "E010",
                    of.span,
                    format!("Only a list or a map has places, and this is {}", a(&shown)),
                    "",
                );
                return wrong(span);
            }
        };
        let ty = if private { Type::private(ty) } else { ty };
        expr(ExprKind::Index(Box::new(of), Box::new(index)), ty, span)
    }

    fn list(&mut self, items: &'a [tree::Expr], hint: Option<&Type>, span: Span) -> Expr {
        let wanted = match hint {
            Some(Type::List(of)) if !of.has_open() => Some((**of).clone()),
            _ => None,
        };
        if items.is_empty() {
            let ty = match (hint, &wanted) {
                (_, Some(of)) => Type::list(of.clone()),
                (Some(ty @ Type::List(_)), None) => ty.clone(),
                (Some(Type::Wrong), _) => Type::Wrong,
                (Some(ty @ Type::Map(..)), _) => {
                    self.error(
                        "E010",
                        span,
                        "An empty map is `[:]`, and `[]` is a list",
                        "write `[:]`",
                    )
                    .edit(span, "[:]");
                    ty.clone()
                }
                _ => {
                    self.error(
                        "E011",
                        span,
                        "Nothing here says what this empty list will hold",
                        "write its type, as in `var found: [text] = []`",
                    );
                    Type::Wrong
                }
            };
            return expr(ExprKind::List(vec![]), ty, span);
        }
        let was_list = std::mem::replace(&mut self.ctx.in_list, true);
        let values: Vec<Expr> = match &wanted {
            // A form with a password in it is private as a whole.
            Some(of) => items
                .iter()
                .map(|item| self.inside_value(item, of, Role::Item))
                .collect(),
            None => {
                let values: Vec<Expr> = items.iter().map(|item| self.plain(item, None)).collect();
                self.join(values, Role::Item)
            }
        };
        self.ctx.in_list = was_list;
        let private = makes_private(&values, wanted.as_ref());
        let item = match wanted {
            Some(of) => of,
            None => values
                .iter()
                .find(|value| !value.ty.is_wrong())
                .map_or(Type::Wrong, |value| value.ty.open().0.clone()),
        };
        if item == Type::Nil {
            self.error(
                "E011",
                values.first().map_or(span, |value| value.span),
                "Nothing here says what else can be in this list",
                "say it where the list goes, as in `let x: [int?] = ..`",
            );
            return wrong(span);
        }
        let ty = Type::list(item);
        let ty = if private { Type::private(ty) } else { ty };
        expr(ExprKind::List(values), ty, span)
    }

    /// An item of a list or a map, which can be private and makes the whole of it private.
    fn inside_value(&mut self, tree: &'a tree::Expr, want: &Type, role: Role) -> Expr {
        let value = self.infer(tree, Some(want));
        let hidden = self.known(&value.ty).open().1;
        let want = if hidden {
            Type::private(want.clone())
        } else {
            want.clone()
        };
        self.fit(value, &want, role)
    }

    fn map(
        &mut self,
        items: &'a [(tree::Expr, tree::Expr)],
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        let wanted = match hint {
            Some(Type::Map(key, value)) if !key.has_open() && !value.has_open() => {
                Some(((**key).clone(), (**value).clone()))
            }
            _ => None,
        };
        if items.is_empty() {
            let ty = match (hint, &wanted) {
                (Some(ty @ Type::Map(..)), _) => ty.clone(),
                (Some(Type::Wrong), _) => Type::Wrong,
                (Some(ty @ Type::List(_)), _) => {
                    self.error(
                        "E010",
                        span,
                        "An empty list is `[]`, and `[:]` is a map",
                        "write `[]`",
                    )
                    .edit(span, "[]");
                    ty.clone()
                }
                _ => {
                    self.error(
                        "E011",
                        span,
                        "Nothing here says what this empty map will hold",
                        "write its type, as in `var found: [text: int] = [:]`",
                    );
                    Type::Wrong
                }
            };
            return expr(ExprKind::Map(vec![]), ty, span);
        }
        let was_list = std::mem::replace(&mut self.ctx.in_list, true);
        let (keys, values): (Vec<Expr>, Vec<Expr>) = match &wanted {
            Some((key, value)) => items
                .iter()
                .map(|(k, v)| {
                    let key = self.inside_value(k, key, Role::Key);
                    let role = Role::Other("the values of this map are");
                    (key, self.inside_value(v, value, role))
                })
                .unzip(),
            None => {
                let (keys, values): (Vec<Expr>, Vec<Expr>) = items
                    .iter()
                    .map(|(k, v)| (self.plain(k, None), self.plain(v, None)))
                    .unzip();
                let role = Role::Other("the other values of this map are");
                (self.join(keys, Role::Key), self.join(values, role))
            }
        };
        self.ctx.in_list = was_list;
        let (of_keys, of_values) = wanted.as_ref().map(|(k, v)| (k, v)).unzip();
        let private = makes_private(&keys, of_keys) || makes_private(&values, of_values);
        let first = |all: &[Expr]| {
            all.iter()
                .find(|value| !value.ty.is_wrong())
                .map_or(Type::Wrong, |value| value.ty.open().0.clone())
        };
        let (key, value) = wanted.unwrap_or_else(|| (first(&keys), first(&values)));
        if value == Type::Nil {
            self.error(
                "E011",
                values[0].span,
                "Nothing here says what else can be in this map",
                "say it where the map goes, as in `let x: [text: int?] = ..`",
            );
            return wrong(span);
        }
        if !self.has_ability(&key, Ability::Key) {
            let shown = self.show(&key);
            self.error(
                "E019",
                keys[0].span,
                format!("A `{shown}` can't be the key of a map"),
                "a key is an `int`, a `text`, an `enum` without values, or a `new` type of these",
            );
            return wrong(span);
        }
        let ty = Type::Map(key.into(), value.into());
        let ty = if private { Type::private(ty) } else { ty };
        expr(
            ExprKind::Map(keys.into_iter().zip(values).collect()),
            ty,
            span,
        )
    }

    /// Values that have to be of one type: the first says which, except that an `int` beside a `num` becomes one and `nil`
    /// makes the others a `T?`.
    pub fn join(&mut self, values: Vec<Expr>, role: Role) -> Vec<Expr> {
        let mut want = Type::Never;
        let mut nil = false;
        let mut private = false;
        for value in &values {
            let ty = self.known(&value.ty);
            let (ty, hidden) = ty.open();
            private |= hidden;
            match (&want, ty) {
                (_, Type::Nil) => nil = true,
                (_, ty) if ty.is_wrong() => {}
                (Type::Never, ty) => want = ty.clone(),
                (Type::Int, Type::Num) => want = Type::Num,
                (Type::Duration, Type::Named(id, _)) if *id == self.known.transition => {
                    want = ty.clone();
                }
                (Type::Int | Type::Num, Type::Named(id, _))
                    if *id == self.known.moving || *id == self.known.rest =>
                {
                    want = ty.clone();
                }
                (Type::Named(from, _), Type::Named(to, _))
                    if *from == self.known.rgb
                        && (*to == self.known.color || *to == self.known.brush) =>
                {
                    want = ty.clone();
                }
                (Type::Named(from, _), Type::Named(to, _))
                    if *from == self.known.color && *to == self.known.brush =>
                {
                    want = ty.clone();
                }
                (Type::Maybe(of), Type::Num) if **of == Type::Int => want = Type::maybe(Type::Num),
                (of, ty) if self.is_rgb_to_color(of, ty) => want = ty.clone(),
                (Type::Maybe(of), ty) if self.is_rgb_to_color(of, ty) => {
                    want = Type::maybe(ty.clone());
                }
                (of, Type::Maybe(ty))
                    if **ty == *of
                        || **ty == Type::Num && *of == Type::Int
                        || self.is_rgb_to_color(of, ty) =>
                {
                    want = Type::Maybe(ty.clone());
                }
                _ => {}
            }
        }
        if nil && want == Type::Never {
            want = Type::Nil;
        } else if nil {
            want = Type::maybe(want);
        }
        if private {
            want = Type::private(want);
        }
        if want == Type::Never {
            return values;
        }
        values
            .into_iter()
            .map(|value| self.fit(value, &want, role))
            .collect()
    }

    /// A record has no field with this name. Gives the nearest one that isn't given yet.
    pub(super) fn no_field(&mut self, id: Id, name: &tree::Name, given: &[&str]) -> Option<String> {
        let names: Vec<String> = self.fields(id).iter().map(|it| it.name.clone()).collect();
        let left = names.iter().map(String::as_str);
        let left: Vec<&str> = left.filter(|it| !given.contains(it)).collect();
        let close = closest(&name.text, left).map(str::to_string);
        let fix = match &close {
            Some(close) => format!("write `{close}`"),
            None => format!("it has {}", all_of(&names[..names.len().min(10)])),
        };
        let message = format!("`{}` has no field `{}`", self.path_of(id), name.text);
        self.error("E008", name.span, message, fix);
        close
    }

    fn record(
        &mut self,
        path: &'a tree::Path,
        from: Option<&'a tree::Expr>,
        fields: &'a [tree::RecordField],
        hint: Option<&Type>,
        span: Span,
    ) -> Expr {
        let Some(id) = self.path(path, "type") else {
            return wrong(span);
        };
        let shown = self.path_of(id);
        match self.nodes[id] {
            Node::Record(_) if !self.is_handle(id) => {}
            // `Swipe { away }` reads like a record, but it's a behaviour with a block of one statement.
            Node::Behavior(_) | Node::View(_) => {
                return self.view_from_record(id, from, fields, span);
            }
            _ => {
                let what = self.what(id);
                let fix = match self.nodes[id] {
                    Node::New(_) => format!("write `{shown}(..)`"),
                    Node::Enum(_) => format!("write `{shown}.` and one of its cases"),
                    Node::Screen(_) => format!("write `{shown}(..)`"),
                    _ => String::new(),
                };
                let message = if self.is_handle(id) {
                    format!("Only the engine makes a `{shown}`")
                } else {
                    format!("`{shown}` is {what}, so it has no fields to fill in")
                };
                self.error("E021", path.span, message, fix);
                return wrong(span);
            }
        }
        let all = self.fields(id);
        let opens = self.open_for(id);
        let ty = Type::named(id, &opens);
        if let Some(hint) = hint
            && matches!(hint, Type::Named(other, _) if *other == id)
        {
            self.learn(&ty, hint);
        }
        let from = from.map(|from| {
            Box::new(self.value(from, &ty, Role::Other("what is copied here has to be")))
        });
        let mut given: Vec<(usize, Expr)> = vec![];
        let mut good = true;
        for field in fields {
            let name = &field.name;
            let Some(at) = all.iter().position(|other| other.name == name.text) else {
                good = false;
                let given: Vec<&str> = fields.iter().map(|field| &*field.name.text).collect();
                let short = name.is_all(&field.value);
                if let Some(close) = self.no_field(id, name, &given)
                    && !short
                    && let Some(error) = self.errors.last_mut()
                {
                    error.edit(name.span, close);
                }
                continue;
            };
            if given.iter().any(|(other, _)| *other == at) {
                self.error(
                    "E020",
                    name.span,
                    format!("The field `{}` is given twice", name.text),
                    "leave out one of them",
                );
                continue;
            }
            self.mark(name.span, || Means::Field(id, at));
            let ty = all[at].ty.fill(id, &opens);
            let role = Role::Field(&name.text, &shown);
            let before = self.errors.len();
            let value = match self.known(&ty) {
                Type::View => self.view_given(&field.value, role),
                _ => self.value(&field.value, &ty, role),
            };
            self.repair_both(before, name, &field.value);
            given.push((at, value));
        }
        let missing: Vec<String> = all
            .iter()
            .enumerate()
            .filter(|(at, field)| !field.has_default && !given.iter().any(|(other, _)| other == at))
            .map(|(_, field)| field.name.clone())
            .collect();
        if from.is_none() && !missing.is_empty() && good {
            let first = &missing[0];
            let ty = all
                .iter()
                .find(|field| field.name == *first)
                .map_or(Type::Wrong, |field| self.known(&field.ty.fill(id, &opens)));
            let fits = self.names_that_fit(&ty);
            let fix = match fits.iter().find(|name| *name == first) {
                Some(_) => format!("add `{first}`"),
                None => format!("add `{first}: ..`, which takes {}", a(&self.show(&ty))),
            };
            self.error(
                "E021",
                path.span,
                format!(
                    "`{shown}` needs {}, which {} no default",
                    all_of(&missing),
                    if missing.len() == 1 { "has" } else { "have" }
                ),
                fix,
            );
        }
        let ty = self.settled(id, &opens, &shown, span, &ty);
        let record = ExprKind::Record {
            of: id,
            from,
            fields: given,
        };
        let record = expr(record, ty, span);
        match self.rules.get(&id).cloned() {
            Some(rules) => self.kept_to(&rules, record, opens),
            None => record,
        }
    }

    /// A view that is given to something else is drawn where that calls it, like a block. A name has one already.
    pub(super) fn view_given(&mut self, tree: &'a tree::Expr, role: Role) -> Expr {
        if matches!(tree.kind, Tree::Name(_)) {
            return self.value(tree, &Type::View, role);
        }
        let (drawing, depth) = (self.ctx.drawing, self.ctx.depth);
        (self.ctx.drawing, self.ctx.depth) = (true, depth + 1);
        let value = self.value(tree, &Type::View, role);
        (self.ctx.drawing, self.ctx.depth) = (drawing, depth);
        let body = Block {
            statements: vec![],
            value: Some(Box::new(value)),
            span: tree.span,
        };
        let kind = ExprKind::Small {
            inputs: vec![],
            body,
        };
        expr(kind, Type::View, tree.span)
    }

    /// The function that looks at the rules of a type gets each new record of it. In a `let` of a file, a broken rule is a mistake that the
    /// build tells.
    fn kept_to(&mut self, rules: &Rules, record: Expr, of: Vec<Type>) -> Expr {
        let node = self.ctx.owner.map(|id| self.nodes[id]);
        let sure = matches!(node, Some(Node::Let(_))) && self.ctx.result.is_none();
        let (to, ty) = match sure {
            true => (rules.sure, record.ty.clone()),
            false => (
                rules.keeps,
                Type::OrError(record.ty.clone().into(), self.known.error),
            ),
        };
        let span = record.span;
        let call = Call {
            to: Target::Decl(to),
            inputs: vec![Some(record)],
            names: vec![],
            of,
            scope: None,
            looks: vec![],
            look: None,
            shared: None,
            mark: None,
            above_flights: None,
            does: Does {
                fails: !sure,
                ..Does::default()
            },
        };
        expr(ExprKind::Call(call), ty, span)
    }

    /// `if has Camera.scan`, an engine capability (`has canvas`, `has look.blur`, ..), or a view that shows a native one.
    fn has(&mut self, path: &'a tree::Path, span: Span) -> Expr {
        if let Some(cap) = self.engine_cap(path) {
            return match cap {
                Ok(name) => expr(ExprKind::HasCap(name), Type::Bool, span),
                Err(()) => wrong(span),
            };
        }
        match self.effect_path(path, true) {
            Some((of, part)) => expr(ExprKind::Has(of, part), Type::Bool, span),
            None => wrong(span),
        }
    }

    /// Recognises compile-time engine capability names for `has`.
    fn engine_cap(&mut self, path: &'a tree::Path) -> Option<Result<String, ()>> {
        let names: Vec<&str> = path.names.iter().map(|it| it.text.as_str()).collect();
        match names.as_slice() {
            ["canvas"] => Some(Ok("canvas".into())),
            ["joined"] => Some(Ok("joined".into())),
            ["capture"] => Some(Ok("capture".into())),
            ["labels"] => Some(Ok("labels".into())),
            ["arranged"] => Some(Ok("arranged".into())),
            ["shader"] => Some(Ok("shader".into())),
            ["hold"] => Some(Ok("hold".into())),
            ["touch"] => Some(Ok("touch".into())),
            ["tap_twice"] => Some(Ok("tap_twice".into())),
            ["carry"] => Some(Ok("carry".into())),
            ["takes"] => Some(Ok("takes".into())),
            ["strokes"] => Some(Ok("strokes".into())),
            ["slip"] => Some(Ok("slip".into())),
            ["slip", "first"] => Some(Ok("slip.first".into())),
            ["slip", "stay"] => Some(Ok("slip.stay".into())),
            ["shared", "above"] => Some(Ok("shared.above".into())),
            ["drag", "part"] => Some(Ok("drag.part".into())),
            ["pager", "scroll"] => Some(Ok("pager.scroll".into())),
            ["on", "back"] => Some(Ok("on.back".into())),
            ["Display", "use"] => Some(Ok("Display.use".into())),
            ["Size", "Least"] => Some(Ok("Size.Least".into())),
            ["edges"] => Some(Ok("edges".into())),
            ["behind_bars"] => Some(Ok("behind_bars".into())),
            ["in_sight"] => Some(Ok("in_sight".into())),
            ["sized"] => Some(Ok("sized".into())),
            ["clipped"] => Some(Ok("clipped".into())),
            ["scroll", "past"] => Some(Ok("scroll.past".into())),
            ["scroll", "turned"] => Some(Ok("scroll.turned".into())),
            ["scroll", "first"] => Some(Ok("scroll.first".into())),
            ["scroll", "show"] => Some(Ok("scroll.show".into())),
            ["scroll", "clip_cross"] => Some(Ok("scroll.clip_cross".into())),
            ["scroll", "inset"] => Some(Ok("scroll.inset".into())),
            ["scroll", "bars"] => Some(Ok("scroll.bars".into())),
            ["input", "selection"] => Some(Ok("input.selection".into())),
            ["paragraph", "pictures"] => Some(Ok("paragraph.pictures".into())),
            ["selectable"] => Some(Ok("selectable".into())),
            ["look", field] => {
                if field_named(field).is_some_and(|it| is_look(it.id)) {
                    Some(Ok(format!("look.{field}")))
                } else if let Some(new) = super::renamed::look_field(field) {
                    self.error(
                        "E080",
                        path.names[1].span,
                        format!("`Look` has no field `{field}` (it is now `{new}`)"),
                        format!("write `has look.{new}`"),
                    )
                    .edit(path.names[1].span, new);
                    Some(Err(()))
                } else {
                    self.error(
                        "E080",
                        path.names[1].span,
                        format!("`Look` has no field `{field}`"),
                        "use a field of `Look`, such as `has look.blur`",
                    );
                    Some(Err(()))
                }
            }
            _ => None,
        }
    }

    /// `Camera` or `Camera.scan`, also with the plugin's name before it.
    pub fn effect_path(
        &mut self,
        path: &'a tree::Path,
        or_view: bool,
    ) -> Option<(Id, Option<usize>)> {
        let names = path.names.as_slice();
        let (id, rest) = match self.find(&names[0].text, names[0].span) {
            Some(Found::File(file)) if names.len() > 1 => (
                self.find_in(file, &names[1].text, names[1].span)?,
                &names[2..],
            ),
            Some(Found::Decl(id)) => (id, &names[1..]),
            Some(_) => {
                let shown = self.source(path.span);
                self.error("E080", path.span, format!("`{shown}` isn't an effect"), "");
                return None;
            }
            None => {
                self.unknown(&names[0].text, names[0].span, "effect");
                return None;
            }
        };
        if or_view && rest.is_empty() && matches!(self.nodes[id], Node::View(_)) {
            self.views_asked.push((self.ctx.file, path.span, id));
            return Some((id, None));
        }
        if !matches!(self.nodes[id], Node::Effect(_)) || rest.len() > 1 {
            let (shown, what) = (self.path_of(id), self.what(id));
            self.error(
                "E080",
                path.span,
                format!("`{shown}` is {what}, not an effect"),
                "",
            );
            return None;
        }
        match rest.first() {
            None => Some((id, None)),
            Some(name) => self.effect_part(id, name).map(|at| (id, Some(at))),
        }
    }
}

/// What stands before a dot when it isn't a value.
#[derive(Clone, Copy)]
pub(crate) enum Head {
    File(usize),
    Decl(Id),
}

pub(crate) fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Where the `.` of the next `?.` is.
fn then_dot(text: &str, from: usize) -> usize {
    text[from..].find('.').map_or(from, |at| from + at)
}

/// `SpaceBetween` as `space_between`.
pub(crate) fn snake(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Whether something private in a list or a map makes the whole of it private. It doesn't where the type that is wanted says it for each one,
/// as in `[private text]`.
fn makes_private(values: &[Expr], wanted: Option<&Type>) -> bool {
    !wanted.is_some_and(|ty| ty.open().1) && values.iter().any(|value| value.ty.open().1)
}
