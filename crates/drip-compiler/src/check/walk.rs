//! Goes through everything inside a value or a block, in the order in which it runs.

use crate::typed::*;

pub(crate) enum Part<'t> {
    Expr(&'t Expr),
    Block(&'t Block),
}

pub(crate) enum PartMut<'t> {
    Expr(&'t mut Expr),
    Block(&'t mut Block),
}

/// Both versions differ only in `mut`.
macro_rules! walk {
    ($part:ident, $in_expr:ident, $in_block:ident, $in_statement:ident, $in_look:ident, $in_handler:ident $(, $m:tt)?) => {
        /// What is right inside a value.
        pub(crate) fn $in_expr<'t>(value: &'t $($m)? Expr, f: &mut dyn FnMut($part<'t>)) {
            match &$($m)? value.kind {
                ExprKind::Wrong
                | ExprKind::Nil
                | ExprKind::Bool(_)
                | ExprKind::Int(_)
                | ExprKind::Num(_)
                | ExprKind::Duration(_)
                | ExprKind::Color(_)
                | ExprKind::Local(_)
                | ExprKind::Has(..)
                | ExprKind::HasAsset(..)
                | ExprKind::HasCap(..)
                | ExprKind::Look(..)
                | ExprKind::ThemeValue(..)
                | ExprKind::Current(_) => {}
                ExprKind::Text(pieces) => {
                    for piece in pieces {
                        if let Piece::Value(value) = piece {
                            f($part::Expr(value));
                        }
                    }
                }
                ExprKind::Decl(_, scope) | ExprKind::ScopeInput(_, _, scope) => {
                    if let Some(scope) = scope {
                        f($part::Expr(scope));
                    }
                }
                ExprKind::Source { scope, inputs, .. } => {
                    if let Some(scope) = scope {
                        f($part::Expr(scope));
                    }
                    for input in inputs.into_iter().flatten() {
                        f($part::Expr(input));
                    }
                }
                ExprKind::LocalSource { inputs, .. } => {
                    for input in inputs.into_iter().flatten() {
                        f($part::Expr(input));
                    }
                }
                ExprKind::Fn(target) => {
                    if let Target::Value(value) = target {
                        f($part::Expr(value));
                    }
                }
                ExprKind::Field(of, _)
                | ExprKind::Raw(of)
                | ExprKind::Message(of)
                | ExprKind::New(of)
                | ExprKind::Unary(_, of)
                | ExprKind::ToNum(of)
                | ExprKind::Some(of)
                | ExprKind::Open(of) => f($part::Expr(of)),
                ExprKind::Index(left, right) | ExprKind::Binary(_, left, right) => {
                    f($part::Expr(left));
                    f($part::Expr(right));
                }
                ExprKind::Call(call) => {
                    if let Target::Value(value) = &$($m)? call.to {
                        f($part::Expr(value));
                    }
                    if let Some(scope) = &$($m)? call.scope {
                        f($part::Expr(scope));
                    }
                    for input in (&$($m)? call.inputs).into_iter().flatten() {
                        f($part::Expr(input));
                    }
                    for (_, value) in &$($m)? call.looks {
                        f($part::Expr(value));
                    }
                    if let Some(look) = &$($m)? call.look {
                        f($part::Expr(look));
                    }
                    if let Some(shared) = &$($m)? call.shared {
                        f($part::Expr(shared));
                    }
                    if let Some(mark) = &$($m)? call.mark {
                        f($part::Expr(mark));
                    }
                    if let Some(above_flights) = &$($m)? call.above_flights {
                        f($part::Expr(above_flights));
                    }
                }
                ExprKind::Record { from, fields, .. } => {
                    if let Some(from) = from {
                        f($part::Expr(from));
                    }
                    for (_, value) in fields {
                        f($part::Expr(value));
                    }
                }
                ExprKind::Case { values, .. } | ExprKind::List(values) => {
                    for value in values {
                        f($part::Expr(value));
                    }
                }
                ExprKind::Map(entries) => {
                    for (key, value) in entries {
                        f($part::Expr(key));
                        f($part::Expr(value));
                    }
                }
                ExprKind::Shader(shader) => {
                    for arg in &$($m)? shader.args {
                        if let Some(value) = &$($m)? arg.value {
                            f($part::Expr(value));
                        }
                    }
                    f($part::Expr(&$($m)? shader.fallback));
                }
                ExprKind::Small { body, .. } => f($part::Block(body)),
                ExprKind::If { branches, otherwise } => {
                    for branch in branches {
                        match &$($m)? branch.condition {
                            Condition::Is(value) | Condition::Let(_, value) => f($part::Expr(value)),
                            Condition::Case(pattern, value) => {
                                f($part::Expr(value));
                                if let Some(test) = &$($m)? pattern.test {
                                    f($part::Expr(test));
                                }
                            }
                        }
                        f($part::Block(&$($m)? branch.body));
                    }
                    if let Some(block) = otherwise {
                        f($part::Block(block));
                    }
                }
                ExprKind::Match { value, arms } => {
                    f($part::Expr(value));
                    for arm in arms {
                        if let Some(test) = &$($m)? arm.pattern.test {
                            f($part::Expr(test));
                        }
                        f($part::Block(&$($m)? arm.body));
                    }
                }
                ExprKind::Fail { why, message, .. } => {
                    f($part::Expr(why));
                    if let Some(message) = message {
                        f($part::Expr(message));
                    }
                }
            }
        }

        fn $in_handler<'t>(handler: &'t $($m)? Option<Handler>, f: &mut dyn FnMut($part<'t>)) {
            if let Some(Handler { kind: HandlerKind::Block { body, .. }, .. }) = handler {
                f($part::Block(body));
            }
        }

        pub(crate) fn $in_look<'t>(entries: &'t $($m)? Vec<Entry>, f: &mut dyn FnMut($part<'t>)) {
            for entry in entries {
                match entry {
                    Entry::Value(_, value) => f($part::Expr(value)),
                    Entry::When(_, entries) => $in_look(entries, f),
                }
            }
        }

        /// What is right inside a block.
        pub(crate) fn $in_block<'t>(block: &'t $($m)? Block, f: &mut dyn FnMut($part<'t>)) {
            for statement in &$($m)? block.statements {
                $in_statement(statement, f);
            }
            if let Some(value) = &$($m)? block.value {
                f($part::Expr(value));
            }
        }

        /// What is right inside a statement.
        pub(crate) fn $in_statement<'t>(statement: &'t $($m)? Stmt, f: &mut dyn FnMut($part<'t>)) {
            match &$($m)? statement.kind {
                StmtKind::Let { value, handler, .. } | StmtKind::Expr { value, handler } => {
                    f($part::Expr(value));
                    $in_handler(handler, f);
                }
                StmtKind::Together { calls, handler, .. } => {
                    for call in calls {
                        f($part::Expr(call));
                    }
                    if let HandlerKind::Block { body, .. } = &$($m)? handler.kind {
                        f($part::Block(body));
                    }
                }
                StmtKind::State { value, restart, .. } => {
                    f($part::Expr(value));
                    if let Some(restart) = restart {
                        f($part::Expr(restart));
                    }
                }
                StmtKind::Source { fetch, fresh_for, keep_for, .. } => {
                    f($part::Expr(fetch));
                    for age in [fresh_for, keep_for].into_iter().flatten() {
                        f($part::Expr(age));
                    }
                }
                StmtKind::On { event, body, .. } => {
                    if let Event::Value(value) = event {
                        f($part::Expr(value));
                    }
                    f($part::Block(body));
                }
                StmtKind::Look(look) => $in_look(&$($m)? look.entries, f),
                StmtKind::Set { to, value, handler, .. } => {
                    f($part::Expr(to));
                    f($part::Expr(value));
                    $in_handler(handler, f);
                }
                StmtKind::Return(value) => {
                    if let Some(value) = value {
                        f($part::Expr(value));
                    }
                }
                StmtKind::Break | StmtKind::Continue => {}
                StmtKind::For { over, body, .. } => {
                    f($part::Expr(over));
                    f($part::Block(body));
                }
                StmtKind::While { condition, body } => {
                    f($part::Expr(condition));
                    f($part::Block(body));
                }
            }
        }
    };
}

walk!(Part, in_expr, in_block, in_statement, in_look, in_handler);
walk!(
    PartMut,
    in_expr_mut,
    in_block_mut,
    in_statement_mut,
    in_look_mut,
    in_handler_mut,
    mut
);

/// Every value in a block, from the outside in.
pub(crate) fn each_expr<'t>(part: Part<'t>, f: &mut dyn FnMut(&'t Expr)) {
    match part {
        Part::Expr(value) => {
            f(value);
            in_expr(value, &mut |part| each_expr(part, f));
        }
        Part::Block(block) => in_block(block, &mut |part| each_expr(part, f)),
    }
}

pub(crate) fn each_expr_mut(part: PartMut, f: &mut dyn FnMut(&mut Expr)) {
    match part {
        PartMut::Expr(value) => {
            f(value);
            in_expr_mut(value, &mut |part| each_expr_mut(part, f));
        }
        PartMut::Block(block) => in_block_mut(block, &mut |part| each_expr_mut(part, f)),
    }
}
