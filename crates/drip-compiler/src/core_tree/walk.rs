//! Goes through everything inside a value or a block of the core tree, in the order in which it runs.

use super::*;

pub enum Part<'t> {
    Expr(&'t Expr),
    Block(&'t Block),
}

/// What is right inside a value.
pub fn in_expr<'t>(value: &'t Expr, f: &mut dyn FnMut(Part<'t>)) {
    match &value.kind {
        ExprKind::Wrong
        | ExprKind::Later(_)
        | ExprKind::Nil
        | ExprKind::Bool(_)
        | ExprKind::Int(_)
        | ExprKind::Num(_)
        | ExprKind::Local(_)
        | ExprKind::Has(_)
        | ExprKind::Stop(_)
        | ExprKind::Look(..)
        | ExprKind::ThemeValue(..)
        | ExprKind::Current(_) => {}
        ExprKind::Text(pieces) => {
            for piece in pieces {
                if let Piece::Value(value) = piece {
                    f(Part::Expr(value));
                }
            }
        }
        ExprKind::Decl(_, scope) | ExprKind::ScopeInput(_, _, scope) => {
            scope.iter().for_each(|scope| f(Part::Expr(scope)));
        }
        ExprKind::Source { scope, inputs, .. } => {
            scope.iter().for_each(|scope| f(Part::Expr(scope)));
            inputs.iter().flatten().for_each(|it| f(Part::Expr(it)));
        }
        ExprKind::Fn(target) => {
            if let Target::Value(value) = target {
                f(Part::Expr(value));
            }
        }
        ExprKind::Field(of, _)
        | ExprKind::Message(of)
        | ExprKind::Not(of)
        | ExprKind::Minus(of)
        | ExprKind::As(of) => f(Part::Expr(of)),
        ExprKind::Index(left, right)
        | ExprKind::Sign(_, left, right)
        | ExprKind::Range(left, right) => {
            f(Part::Expr(left));
            f(Part::Expr(right));
        }
        ExprKind::Call(call) => {
            if let Target::Value(value) = &call.to {
                f(Part::Expr(value));
            }
            call.scope.iter().for_each(|it| f(Part::Expr(it)));
            let inputs = call.inputs.iter().flatten();
            let looks = call.looks.iter().map(|it| &it.1);
            inputs.chain(looks).for_each(|it| f(Part::Expr(it)));
            let rest = [&call.look, &call.shared, &call.mark, &call.above_flights];
            rest.into_iter().flatten().for_each(|it| f(Part::Expr(it)));
        }
        ExprKind::Check(test) => in_test(test, f),
        ExprKind::Record { from, fields, .. } => {
            from.iter().for_each(|from| f(Part::Expr(from)));
            fields.iter().for_each(|(_, value)| f(Part::Expr(value)));
        }
        ExprKind::Case { values, .. } | ExprKind::List(values) => {
            values.iter().for_each(|value| f(Part::Expr(value)));
        }
        ExprKind::Map(entries) => {
            for (key, value) in entries {
                f(Part::Expr(key));
                f(Part::Expr(value));
            }
        }
        ExprKind::Shader(shader) => {
            let args = shader.args.iter().filter_map(|arg| arg.value.as_ref());
            args.for_each(|value| f(Part::Expr(value)));
            f(Part::Expr(&shader.fallback));
        }
        ExprKind::Small { body, .. } => f(Part::Block(body)),
        ExprKind::If { test, yes, no } => {
            in_test(test, f);
            f(Part::Block(yes));
            f(Part::Block(no));
        }
        ExprKind::Match { value, arms } => {
            f(Part::Expr(value));
            for arm in arms {
                if let Some(test) = &arm.test {
                    in_test(test, f);
                }
                f(Part::Block(&arm.body));
            }
        }
        ExprKind::Fail { why, message, .. } => {
            f(Part::Expr(why));
            message.iter().for_each(|it| f(Part::Expr(it)));
        }
    }
}

/// The values that a test asks for.
fn in_test<'t>(test: &'t Test, f: &mut dyn FnMut(Part<'t>)) {
    match &test.kind {
        TestKind::Has(_) => {}
        TestKind::Is(of)
        | TestKind::There { of, .. }
        | TestKind::Fits { of, .. }
        | TestKind::Worked { of, .. } => f(Part::Expr(of)),
        TestKind::Not(of) => in_test(of, f),
        TestKind::And(left, right) | TestKind::Or(left, right) => {
            in_test(left, f);
            in_test(right, f);
        }
    }
}

fn in_look<'t>(entries: &'t [Entry], f: &mut dyn FnMut(Part<'t>)) {
    for entry in entries {
        match entry {
            Entry::Value(_, value) => f(Part::Expr(value)),
            Entry::When(_, entries) => in_look(entries, f),
        }
    }
}

/// What is right inside a block.
pub fn in_block<'t>(block: &'t Block, f: &mut dyn FnMut(Part<'t>)) {
    for statement in &block.statements {
        in_statement(statement, f);
    }
    block.value.iter().for_each(|value| f(Part::Expr(value)));
}

/// What is right inside a statement.
pub fn in_statement<'t>(statement: &'t Stmt, f: &mut dyn FnMut(Part<'t>)) {
    match &statement.kind {
        StmtKind::Let { value, .. } | StmtKind::Expr(value) => f(Part::Expr(value)),
        StmtKind::Together {
            calls, otherwise, ..
        } => {
            calls.iter().for_each(|call| f(Part::Expr(call)));
            f(Part::Block(otherwise));
        }
        StmtKind::State { value, restart, .. } => {
            f(Part::Expr(value));
            restart.iter().for_each(|it| f(Part::Expr(it)));
        }
        StmtKind::On { event, body, .. } => {
            if let Event::Value(value) = event {
                f(Part::Expr(value));
            }
            f(Part::Block(body));
        }
        StmtKind::Look(entries) => in_look(entries, f),
        StmtKind::Set { to, value, .. } => {
            f(Part::Expr(to));
            f(Part::Expr(value));
        }
        StmtKind::Return(value) => value.iter().for_each(|value| f(Part::Expr(value))),
        StmtKind::Undo { .. } | StmtKind::Break | StmtKind::Continue => {}
        StmtKind::For { over, body, .. } => {
            match over {
                Over::Range(from, to) | Over::Down(from, to) => {
                    f(Part::Expr(from));
                    f(Part::Expr(to));
                }
                Over::Each(of) => f(Part::Expr(of)),
            }
            f(Part::Block(body));
        }
        StmtKind::Loop(body) => f(Part::Block(body)),
    }
}

/// Every value in a block, from the outside in.
pub fn each_expr<'t>(part: Part<'t>, f: &mut dyn FnMut(&'t Expr)) {
    match part {
        Part::Expr(value) => {
            f(value);
            in_expr(value, &mut |part| each_expr(part, f));
        }
        Part::Block(block) => in_block(block, &mut |part| each_expr(part, f)),
    }
}
