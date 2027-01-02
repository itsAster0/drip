//! Which sources have their `.state` read somewhere that is built. Only those need quiet copies of `updated` and `loading`.

use crate::check::walk::{Part, in_expr};
use crate::typed::*;
use std::collections::{HashMap, HashSet, VecDeque};

type Locals = HashMap<LocalId, Id>;

/// The sources whose `.state` is read in code reachable from these roots.
pub(super) fn state_readers(app: &App, roots: &[Id]) -> HashSet<Id> {
    let mut found = HashSet::new();
    let mut reached = HashSet::new();
    let mut queue: VecDeque<Id> = roots.iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        if !reached.insert(id) {
            continue;
        }
        let decl = &app.decls[id];
        let mut bodies: Vec<&Body> = vec![];
        match &decl.kind {
            DeclKind::Let(value) | DeclKind::Word(value) => bodies.push(&value.body),
            DeclKind::State { value, restart, .. } => {
                bodies.push(&value.body);
                bodies.extend(restart);
            }
            DeclKind::Source {
                inputs,
                fetch,
                fresh_for,
                keep_for,
                ..
            } => {
                bodies.extend(defaults(inputs));
                bodies.push(fetch);
                bodies.extend(fresh_for.iter().chain(keep_for));
                for (on, other) in app.decls.iter().enumerate() {
                    if matches!(other.kind, DeclKind::On(_)) && listens_to(app, on, id) {
                        queue.push_back(on);
                    }
                }
            }
            DeclKind::Scope { inputs, .. } | DeclKind::Record { fields: inputs, .. } => {
                bodies.extend(defaults(inputs));
            }
            DeclKind::Fn(it)
            | DeclKind::Screen(it)
            | DeclKind::View(it)
            | DeclKind::Behavior(it) => {
                bodies.extend(defaults(&it.inputs).chain(&it.body));
            }
            DeclKind::Theme { values, .. } => {
                bodies.extend(values.iter().map(|it| &it.value));
            }
            DeclKind::On(on) => {
                if let Event::Value(value) = &on.event {
                    scan_expr(app, value, &Locals::new(), &mut found, &mut queue);
                }
                bodies.push(&on.body);
            }
            DeclKind::Test(body) | DeclKind::Always(body) => bodies.push(body),
            DeclKind::Effect { .. }
            | DeclKind::Needs { .. }
            | DeclKind::Look(_)
            | DeclKind::New(_)
            | DeclKind::Handle(_)
            | DeclKind::Enum { .. }
            | DeclKind::Answer { .. }
            | DeclKind::Idle
            | DeclKind::StandIn { .. } => {}
        }
        for body in bodies {
            scan_block(app, &body.block, &Locals::new(), &mut found, &mut queue);
        }
    }
    found
}

fn defaults(inputs: &[Input]) -> impl Iterator<Item = &Body> {
    inputs.iter().filter_map(|it| it.default.get())
}

fn reach(app: &App, queue: &mut VecDeque<Id>, id: Id) {
    if app
        .decls
        .get(id)
        .is_some_and(|it| it.file != app.files.len() - 1)
    {
        queue.push_back(id);
    }
}

/// Whether an `on` declaration listens to changes of this source.
fn listens_to(app: &App, on: Id, source: Id) -> bool {
    let DeclKind::On(on) = &app.decls[on].kind else {
        return false;
    };
    let Event::Value(value) = &on.event else {
        return false;
    };
    let ExprKind::Call(call) = &value.kind else {
        return false;
    };
    let Target::Decl(changed) = call.to else {
        return false;
    };
    if app.decls[changed].file != app.files.len() - 1 || app.decls[changed].name != "changed" {
        return false;
    }
    let Some(Some(of)) = call.inputs.first() else {
        return false;
    };
    matches!(&of.kind, ExprKind::Source { of, .. } if *of == source)
}

fn scan_expr(
    app: &App,
    value: &Expr,
    locals: &Locals,
    found: &mut HashSet<Id>,
    queue: &mut VecDeque<Id>,
) {
    match &value.kind {
        ExprKind::Field(of, 5) => {
            if let Some(source) = source_of(of, locals) {
                found.insert(source);
            }
        }
        ExprKind::Call(call) => {
            if let Target::Decl(id) = call.to {
                reach(app, queue, id);
            }
        }
        ExprKind::Source { of, .. } => reach(app, queue, *of),
        ExprKind::Decl(id, _) => reach(app, queue, *id),
        ExprKind::Fn(Target::Decl(id)) => reach(app, queue, *id),
        _ => {}
    }
    in_expr(value, &mut |part| match part {
        Part::Expr(value) => scan_expr(app, value, locals, found, queue),
        Part::Block(block) => scan_block(app, block, locals, found, queue),
    });
}

fn scan_block(
    app: &App,
    block: &Block,
    outer: &Locals,
    found: &mut HashSet<Id>,
    queue: &mut VecDeque<Id>,
) {
    let mut locals = outer.clone();
    for statement in &block.statements {
        scan_statement(app, statement, &mut locals, found, queue);
    }
    if let Some(value) = &block.value {
        scan_expr(app, value, &locals, found, queue);
    }
}

fn scan_handler(
    app: &App,
    handler: &Handler,
    locals: &Locals,
    found: &mut HashSet<Id>,
    queue: &mut VecDeque<Id>,
) {
    if let HandlerKind::Block { body, .. } = &handler.kind {
        scan_block(app, body, locals, found, queue);
    }
}

fn scan_optional_handler(
    app: &App,
    handler: &Option<Handler>,
    locals: &Locals,
    found: &mut HashSet<Id>,
    queue: &mut VecDeque<Id>,
) {
    if let Some(handler) = handler {
        scan_handler(app, handler, locals, found, queue);
    }
}

fn scan_statement(
    app: &App,
    statement: &Stmt,
    locals: &mut Locals,
    found: &mut HashSet<Id>,
    queue: &mut VecDeque<Id>,
) {
    match &statement.kind {
        StmtKind::Let {
            local,
            value,
            handler,
        } => {
            scan_expr(app, value, locals, found, queue);
            if let Some(source) = source_of(value, locals) {
                locals.insert(*local, source);
            } else {
                locals.remove(local);
            }
            scan_optional_handler(app, handler, locals, found, queue);
        }
        StmtKind::Together { calls, handler, .. } => {
            for call in calls {
                scan_expr(app, call, locals, found, queue);
            }
            scan_handler(app, handler, locals, found, queue);
        }
        StmtKind::State { value, restart, .. } => {
            scan_expr(app, value, locals, found, queue);
            if let Some(restart) = restart {
                scan_expr(app, restart, locals, found, queue);
            }
        }
        StmtKind::Source {
            fetch,
            fresh_for,
            keep_for,
            ..
        } => {
            scan_expr(app, fetch, locals, found, queue);
            for age in [fresh_for, keep_for].into_iter().flatten() {
                scan_expr(app, age, locals, found, queue);
            }
        }
        StmtKind::On { event, body, .. } => {
            if let Event::Value(value) = event {
                scan_expr(app, value, locals, found, queue);
            }
            scan_block(app, body, locals, found, queue);
        }
        StmtKind::Look(look) => scan_entries(app, &look.entries, locals, found, queue),
        StmtKind::Set {
            to, value, handler, ..
        } => {
            scan_expr(app, to, locals, found, queue);
            scan_expr(app, value, locals, found, queue);
            scan_optional_handler(app, handler, locals, found, queue);
        }
        StmtKind::Return(Some(value)) => scan_expr(app, value, locals, found, queue),
        StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        StmtKind::For { over, body, .. } => {
            scan_expr(app, over, locals, found, queue);
            scan_block(app, body, locals, found, queue);
        }
        StmtKind::While { condition, body } => {
            scan_expr(app, condition, locals, found, queue);
            scan_block(app, body, locals, found, queue);
        }
        StmtKind::Expr { value, handler } => {
            scan_expr(app, value, locals, found, queue);
            scan_optional_handler(app, handler, locals, found, queue);
        }
    }
}

fn scan_entries(
    app: &App,
    entries: &[Entry],
    locals: &Locals,
    found: &mut HashSet<Id>,
    queue: &mut VecDeque<Id>,
) {
    for entry in entries {
        match entry {
            Entry::Value(_, value) => scan_expr(app, value, locals, found, queue),
            Entry::When(_, inside) => scan_entries(app, inside, locals, found, queue),
        }
    }
}

fn source_of(value: &Expr, locals: &Locals) -> Option<Id> {
    match &value.kind {
        ExprKind::Source { of, .. } => Some(*of),
        ExprKind::Local(local) => locals.get(local).copied(),
        _ => None,
    }
}
