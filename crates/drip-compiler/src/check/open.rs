//! What an effect opens for a block, as in `Camera.open() { camera => .. }`, is closed when the block is over. So a value of such a
//! type goes only down into calls. Nothing keeps it, gives it back, or takes it along to where the block is over.

use super::Checker;
use super::does::each_body;
use super::walk::{Part, each_expr};
use crate::error::Span;
use crate::tree::FnKind;
use crate::typed::*;
use std::collections::HashSet;

const FIX: &str = "give it to a function, and keep what that gives";

impl Checker<'_> {
    pub(super) fn what_is_open(&mut self) {
        let mut opened = HashSet::new();
        let mut wrong = vec![];
        for decl in &self.decls {
            let DeclKind::Effect { calls, .. } = &decl.kind else {
                continue;
            };
            for call in calls {
                if let EffectKind::Call { inputs, result, .. } = &call.kind {
                    match self.opened_by(inputs, result) {
                        Ok(id) => opened.extend(id),
                        Err((message, fix)) => wrong.push((decl.file, call.span, message, fix)),
                    }
                }
            }
        }
        for (file, span, message, fix) in wrong {
            self.error_in(file, "E085", span, message, fix);
        }
        // `connected { to => .. }` closes `to` in the same way.
        if (0..self.decls.len()).any(|id| self.stays_connected(id)) {
            opened.insert(self.known.connection);
        }
        if !opened.is_empty() {
            self.leaves(&opened);
        }
    }

    /// The type of what this function of an effect opens. An error when nobody could do that in native code.
    fn opened_by(
        &self,
        inputs: &[Input],
        result: &Type,
    ) -> Result<Option<Id>, (&'static str, &'static str)> {
        let any = |ty: &Type| {
            let found = |ty: &Type| {
                let any = matches!(ty, Type::Fn(..) | Type::View | Type::Generic(..));
                any.then(|| (String::new(), ""))
            };
            let ty = match ty {
                Type::OrError(of, _) => of,
                ty => ty,
            };
            self.part_where(ty, &found).is_some()
        };
        let (last, rest) = match inputs {
            [rest @ .., last] if opens(inputs) => (Some(&last.ty), rest),
            _ => (None, inputs),
        };
        if rest.iter().any(|input| any(&input.ty)) || last.is_none() && any(result) {
            return Err((
                "Native code can't take a function, a view or a value of any type",
                "only the last input can be a function: the block for which something is open",
            ));
        }
        let Some(Type::Fn(takes, gives)) = last else {
            return Ok(None);
        };
        if let [Type::Named(id, _)] = &**takes
            && matches!(self.decls[*id].kind, DeclKind::Handle(_))
            && matches!(result, Type::OrError(..))
            && **gives == *result
        {
            return Ok(Some(*id));
        }
        Err((
            "The block of an effect gets one thing that is open, and gives what the function gives",
            "write it as `open<T>(run: (Session) -> T!) -> T!`, with a `type Session { }`",
        ))
    }

    fn leaves(&mut self, opened: &HashSet<Id>) {
        let mut found: Vec<(usize, Span)> = vec![];
        for decl in self.decls.iter().filter(|it| it.file != self.language) {
            let own = |ty: &Type| is_open(ty, opened);
            let mut wrong: Vec<(&Type, Span)> = vec![];
            let all = |inputs: &'_ [Input]| -> Vec<Span> {
                let kept = inputs.iter().filter(|it| keeps(&it.ty, opened));
                kept.map(|it| it.span).collect()
            };
            // Those that only hand it on for as long as they run.
            let hands_on = |inputs: &'_ [Input]| -> Vec<Span> {
                let kept = inputs.iter();
                let kept = kept.filter(|it| !own(&it.ty) && keeps(&it.ty, opened));
                kept.map(|it| it.span).collect()
            };
            let mut spans = vec![];
            match &decl.kind {
                DeclKind::Let(it) | DeclKind::State { value: it, .. } => {
                    wrong.push((&it.ty, decl.span));
                }
                DeclKind::New(ty) => wrong.push((ty, decl.span)),
                DeclKind::Fn(it) => {
                    spans = if it.kind == FnKind::Plain {
                        hands_on(&it.inputs)
                    } else {
                        all(&it.inputs)
                    };
                    wrong.push((&it.result, decl.span));
                }
                DeclKind::Screen(it) | DeclKind::View(it) | DeclKind::Behavior(it) => {
                    spans = all(&it.inputs);
                    wrong.push((&it.result, decl.span));
                }
                DeclKind::Record { fields, .. } => spans = all(fields),
                DeclKind::Scope { inputs, .. } => spans = all(inputs),
                DeclKind::Source { inputs, ty, .. } => {
                    spans = all(inputs);
                    wrong.push((ty, decl.span));
                }
                DeclKind::Enum { cases, .. } => {
                    let values = cases.iter().flat_map(|case| &case.values);
                    wrong.extend(values.map(|value| (&value.1, decl.span)));
                }
                DeclKind::Effect { calls, .. } => {
                    for call in calls {
                        match &call.kind {
                            EffectKind::Call { inputs, result, .. } => {
                                spans.extend(hands_on(inputs));
                                wrong.push((result, call.span));
                            }
                            EffectKind::Event(ty) => wrong.push((ty, call.span)),
                        }
                    }
                }
                _ => {}
            }
            let kept = wrong.into_iter().filter(|(ty, _)| keeps(ty, opened));
            spans.extend(kept.map(|it| it.1));
            found.extend(spans.into_iter().map(|span| (decl.file, span)));
        }
        let plain =
            |decl: &Decl| matches!(&decl.kind, DeclKind::Fn(it) if it.kind == FnKind::Plain);
        let plain: Vec<bool> = self.decls.iter().map(plain).collect();
        for decl in &mut self.decls {
            let file = decl.file;
            if file == self.language {
                continue;
            }
            each_body(&mut decl.kind, &mut |body| {
                let mut walk = Walk {
                    opened,
                    locals: &body.locals,
                    plain: &plain,
                    found: vec![],
                };
                each_expr(Part::Block(&body.block), &mut |value| walk.value(value));
                found.extend(walk.found.into_iter().map(|span| (file, span)));
            });
        }
        // A function that gives nothing can run later, when the block is over.
        let taken = self.acts.taken().filter(|it| opened.contains(&it.1.ty));
        let taken = taken.map(|(file, it)| (file, it.span));
        let told = |&(file, span): &(usize, Span)| {
            let inside = |it: &(usize, Span)| {
                it.0 == file && it.1.start <= span.start && span.end <= it.1.end
            };
            file != self.language && !found.iter().any(inside)
        };
        let taken: Vec<_> = taken.filter(told).collect();
        found.extend(taken);
        for (file, span) in found {
            let message = "What is open here is closed after its block, so nothing can keep it";
            self.error_in(file, "E086", span, message, FIX);
        }
    }
}

fn is_open(ty: &Type, opened: &HashSet<Id>) -> bool {
    matches!(ty, Type::Named(id, _) if opened.contains(id))
}

/// Whether a value of this type can have something open in it, or give it.
fn keeps(ty: &Type, opened: &HashSet<Id>) -> bool {
    let inside = |ty: &Type| keeps(ty, opened);
    match ty {
        Type::Named(id, of) => opened.contains(id) || of.iter().any(inside),
        Type::Maybe(of) | Type::List(of) | Type::Private(of) | Type::OrError(of, _) => inside(of),
        Type::Map(key, value) => inside(key) || inside(value),
        Type::Fn(takes, gives) => {
            let mut takes = takes.iter();
            takes.any(|ty| !is_open(ty, opened) && inside(ty)) || inside(gives)
        }
        _ => false,
    }
}

/// Finds the values in a body that would keep something open.
struct Walk<'c> {
    opened: &'c HashSet<Id>,
    locals: &'c [Local],
    /// Which declarations are functions that only run while they are called.
    plain: &'c [bool],
    found: Vec<Span>,
}

impl Walk<'_> {
    fn value(&mut self, value: &Expr) {
        // A screen, or a `single fn`, can still be there when the block is over. A kept function that gives a value can't use what is open:
        // see E051.
        // What it opens itself, as a button does in its block, is closed there too.
        if let ExprKind::Call(call) = &value.kind
            && let Target::Decl(id) = call.to
            && !self.plain[id]
        {
            for input in call.inputs.iter().flatten() {
                each_expr(Part::Expr(input), &mut |value| {
                    if is_open(&value.ty, self.opened) && !self.is_from(value, input.span) {
                        self.wrong(value.span);
                    }
                });
            }
        }
        let named = matches!(value.kind, ExprKind::Local(_)) && is_open(&value.ty, self.opened);
        if !named && keeps(&value.ty, self.opened) {
            self.wrong(value.span);
        }
    }

    /// Whether this is a name that was given inside of `around`.
    fn is_from(&self, value: &Expr, around: Span) -> bool {
        let ExprKind::Local(local) = value.kind else {
            return false;
        };
        let given = self.locals[local].span;
        around.start <= given.start && given.end <= around.end
    }

    /// The whole of it comes first, and one message is enough.
    fn wrong(&mut self, span: Span) {
        let inside = |it: &Span| it.start <= span.start && span.end <= it.end;
        if !self.found.iter().any(inside) {
            self.found.push(span);
        }
    }
}
