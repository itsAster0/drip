//! What explains to the user why the app asks. The question waits for it, so nothing in it may wait for a question.

use crate::check::walk::{Part, in_block, in_expr};
use crate::error::Error;
use crate::native::shown_part;
use crate::typed::*;
use std::collections::HashSet;

struct Walk<'t> {
    app: &'t App,
    /// The language's `open`. What it opens takes the place of the explanation, which is over then.
    opens: Option<Id>,
    seen: HashSet<Id>,
    /// Declarations to look at.
    next: Vec<Id>,
    file: usize,
    errors: Vec<Error>,
}

/// The calls in `Reason.explain`, or in a screen that it asks, that need the user's yes themselves.
pub(crate) fn waits_for_itself(app: &App) -> Vec<Error> {
    if app.asks_user.is_empty() {
        return vec![];
    }
    let own = |name: &str| {
        let mut decls = app.decls.iter();
        decls.position(|it| it.file == app.files.len() - 1 && it.name == name)
    };
    let explain = own("Reason").and_then(|reason| app.answer_of(reason, 0));
    let mut walk = Walk {
        app,
        opens: own("open"),
        seen: HashSet::new(),
        next: explain.into_iter().collect(),
        file: 0,
        errors: vec![],
    };
    while let Some(id) = walk.next.pop() {
        if walk.seen.insert(id) {
            walk.decl(id);
        }
    }
    walk.errors
}

impl<'t> Walk<'t> {
    fn decl(&mut self, id: Id) {
        let decl = &self.app.decls[id];
        self.file = decl.file;
        match &decl.kind {
            DeclKind::Fn(it)
            | DeclKind::Screen(it)
            | DeclKind::View(it)
            | DeclKind::Behavior(it) => {
                if let Some(body) = &it.body {
                    self.part(Part::Block(&body.block));
                }
            }
            DeclKind::Let(value) | DeclKind::State { value, .. } | DeclKind::Word(value) => {
                self.part(Part::Block(&value.body.block));
            }
            DeclKind::Source { fetch, .. } => self.part(Part::Block(&fetch.block)),
            _ => {}
        }
    }

    fn part(&mut self, part: Part<'t>) {
        let value = match part {
            Part::Block(block) => return in_block(block, &mut |part| self.part(part)),
            Part::Expr(value) => value,
        };
        match &value.kind {
            ExprKind::Decl(id, _)
            | ExprKind::Source { of: id, .. }
            | ExprKind::Fn(Target::Decl(id)) => self.next.push(*id),
            ExprKind::Call(call) => match call.to {
                Target::Decl(id) if Some(id) == self.opens => {
                    for input in call.inputs.iter().flatten() {
                        // Only what the screen gets is worked out before.
                        in_expr(input, &mut |part| self.part(part));
                    }
                    return;
                }
                Target::Decl(id) => self.next.push(id),
                Target::Effect(id, at) => match self.app.answer_of(id, at) {
                    Some(answer) => self.next.push(answer),
                    None if self.app.asks_user.contains_key(&(id, at)) => {
                        let name = shown_part(self.app, id, at);
                        self.errors.push(Error {
                            code: "E049".into(),
                            file: self.file,
                            span: value.span,
                            message: format!(
                                "`{name}` would wait for itself: the user has to allow it, and this is part of what explains such a question"
                            ),
                            fix: Some("leave it out of `Reason.explain` and of the screens that it asks".into()),
                            ..Error::default()
                        });
                    }
                    None => {}
                },
                _ => {}
            },
            _ => {}
        }
        in_expr(value, &mut |part| self.part(part));
    }
}
