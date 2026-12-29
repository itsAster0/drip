//! Warns when a value that was read before a pause is written back to the same field after it.
//!
//! Each body is followed once, in the order in which it runs. Every local name remembers which fields its value was worked out
//! from, and whether there may have been a pause since. Both branches count, and a loop is followed twice, so that its end is
//! seen before its start. For a function it's noted which fields its result comes from and what it writes, so a call can be
//! followed without going through it again.
//!
//! It says something only where it's certain that both are the same field: the same names, or a name that was given to the
//! same record and can't change. An answer of `if` counts, but not what its condition asked about.

use super::does::{Act, each_call, gives_nothing, is_state};
use super::walk::{Part, in_expr};
use super::{Checker, Node, needed_first};
use crate::error::{Note, Span};
use crate::tree::FnKind;
use crate::typed::*;
use drip_code::host::Now;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// One field, as the names that lead to it.
#[derive(Clone, PartialEq, Debug)]
struct Path {
    root: Root,
    steps: Vec<Step>,
}

#[derive(Clone, PartialEq, Debug)]
enum Root {
    /// In a function the first ones are its inputs.
    Local(LocalId),
    Decl(Id),
    /// Something in an open scope that has a name.
    Member(Box<Path>, Id),
}

#[derive(Clone, PartialEq, Debug)]
enum Step {
    Field(usize),
    Place(i64),
    Key(String),
    /// A name that never changes.
    Name(LocalId),
}

#[derive(Clone, PartialEq, Debug)]
struct Pause {
    file: usize,
    span: Span,
    to: Option<Id>,
}

#[derive(Clone, PartialEq, Debug)]
enum From {
    Field(Path),
    /// Whatever the caller gives for this input.
    Input(usize),
}

/// One thing that a value was worked out from.
#[derive(Clone, PartialEq, Debug)]
struct Read {
    from: From,
    file: usize,
    span: Span,
    /// The first pause since.
    paused: Option<Pause>,
}

#[derive(PartialEq)]
struct Write {
    path: Path,
    /// As it's written there.
    field: String,
    number: bool,
    reads: Vec<Read>,
    file: usize,
    span: Span,
}

/// What a caller has to know about a function.
#[derive(Default)]
struct Summary {
    result: Vec<Read>,
    writes: Vec<Write>,
}

struct Warning {
    file: usize,
    span: Span,
    field: String,
    number: bool,
    /// The function that writes it, when that isn't here.
    through: Option<(String, usize, Span)>,
    read: Read,
}

/// More than this comes only from very long functions, and then the first ones are enough.
const MOST: usize = 16;

#[derive(Clone, Default)]
struct Env {
    reads: HashMap<LocalId, Vec<Read>>,
    /// Names for a record that has another name already.
    same: HashMap<LocalId, Path>,
    /// Nothing after `return` is reached.
    ended: bool,
}

fn add(all: &mut Vec<Read>, more: Vec<Read>) {
    for read in more {
        match all.iter().position(|old| old.from == read.from) {
            Some(at) if all[at].paused.is_none() && read.paused.is_some() => all[at] = read,
            None if all.len() < MOST => all.push(read),
            _ => {}
        }
    }
}

impl Env {
    /// Either of two ways was taken.
    fn join(&mut self, other: Env) {
        if other.ended {
            return;
        }
        if self.ended {
            *self = other;
            return;
        }
        for (local, reads) in other.reads {
            add(self.reads.entry(local).or_default(), reads);
        }
        self.same.extend(other.same);
    }
}

#[derive(Default)]
struct Shared {
    summaries: HashMap<Id, Rc<Summary>>,
    warnings: Vec<Warning>,
}

struct Follow<'c, 'a, 't> {
    c: &'t Checker<'a>,
    shared: &'c mut Shared,
    file: usize,
    /// How many of the locals are inputs of the function.
    inputs: usize,
    locals: &'t [Local],
    env: Env,
    /// Values that are worked out already, while the rest of an expression runs.
    waiting: Vec<Vec<Read>>,
    bound: HashMap<LocalId, &'t Expr>,
    result: Vec<Read>,
    /// The ways that left a function or a loop early.
    left: Vec<Env>,
    left_loop: Vec<Env>,
    writes: Vec<Write>,
}

impl<'t> Follow<'_, '_, 't> {
    // Statements.

    fn block(&mut self, block: &'t Block) -> Vec<Read> {
        for statement in &block.statements {
            if self.env.ended {
                return vec![];
            }
            self.statement(statement);
        }
        block
            .value
            .as_ref()
            .map_or(vec![], |value| self.value(value))
    }

    fn statement(&mut self, statement: &'t Stmt) {
        match &statement.kind {
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                if matches!(value.kind, ExprKind::Small { .. } | ExprKind::Fn(_)) {
                    self.bound.insert(*local, value);
                    return;
                }
                let reads = self.value(value);
                self.handler(handler.as_ref());
                self.env.reads.insert(*local, reads);
                if self.locals[*local].kind == LocalKind::Let {
                    self.same_as(*local, value);
                }
            }
            StmtKind::Together { calls, handler, .. } => {
                for call in calls {
                    self.value(call);
                }
                self.handler(Some(handler));
            }
            StmtKind::State { value, .. } => {
                self.value(value);
            }
            StmtKind::Source { .. } | StmtKind::Look(_) => {}
            StmtKind::On { body, .. } => self.event(body),
            StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => {
                let reads = self.value(value);
                self.handler(handler.as_ref());
                self.set(to, with.is_some(), reads, statement.span);
            }
            StmtKind::Return(value) => {
                let reads = value.as_ref().map_or(vec![], |value| self.value(value));
                add(&mut self.result, reads);
                self.left.push(self.env.clone());
                self.env.ended = true;
            }
            StmtKind::Break | StmtKind::Continue => {
                self.left_loop.push(self.env.clone());
                self.env.ended = true;
            }
            StmtKind::For { names, over, body } => {
                let reads = self.value(over);
                if let Some(Some(item)) = names.first() {
                    self.env.reads.insert(*item, reads);
                }
                self.twice(|c| {
                    c.block(body);
                });
            }
            StmtKind::While { condition, body } => self.twice(|c| {
                c.value(condition);
                c.block(body);
            }),
            StmtKind::Expr { value, handler } => {
                self.value(value);
                self.handler(handler.as_ref());
            }
        }
    }

    /// A loop runs any number of times, also never.
    fn twice(&mut self, mut body: impl FnMut(&mut Self)) {
        let outside = std::mem::take(&mut self.left_loop);
        for _ in 0..2 {
            let before = self.env.clone();
            body(self);
            for left in std::mem::take(&mut self.left_loop) {
                self.env.join(left);
            }
            self.env.join(before);
        }
        self.left_loop = outside;
    }

    fn handler(&mut self, handler: Option<&'t Handler>) {
        if let Some(Handler {
            kind: HandlerKind::Block { body, .. },
            ..
        }) = handler
        {
            let good = self.env.clone();
            self.block(body);
            self.env.join(good);
        }
    }

    /// Something that runs later, with the names around it as they are now.
    fn event(&mut self, body: &'t Block) {
        let env = self.env.clone();
        let (left, result) = (
            std::mem::take(&mut self.left),
            std::mem::take(&mut self.result),
        );
        self.block(body);
        (self.left, self.result) = (left, result);
        self.env = env;
    }

    /// A function that is kept. Only one that gives nothing can pause, and it runs later.
    fn kept(&mut self, function: &'t Expr) {
        if let ExprKind::Small { body, .. } = &function.kind
            && gives_nothing(&function.ty)
        {
            self.event(body);
        }
    }

    fn set(&mut self, to: &'t Expr, with: bool, reads: Vec<Read>, span: Span) {
        // `balance -= 100` reads and writes at once.
        let shared = is_state(to, self.locals);
        let Some(path) = self.path(to) else { return };
        if !shared {
            let Root::Local(id) = path.root else { return };
            if path.steps.is_empty() && !with {
                self.env.reads.insert(id, reads);
            } else {
                add(self.env.reads.entry(id).or_default(), reads);
            }
            return;
        }
        if with {
            return;
        }
        let field = self.c.texts[self.file][to.span.start..to.span.end].to_string();
        let number = matches!(to.ty.open().0, Type::Int | Type::Num | Type::Duration);
        let old = reads
            .iter()
            .find(|read| read.paused.is_some() && read.from == From::Field(path.clone()));
        if let Some(read) = old {
            self.warn(&field, number, None, read.clone(), span);
        }
        let file = self.file;
        self.note(Write {
            path,
            field,
            number,
            reads,
            file,
            span,
        });
    }

    /// Keeps a write for the callers, without what can never be older than a pause for one: a field that is read here with no pause since. A
    /// function that many ways lead to would otherwise bring the same write along thousands of times.
    fn note(&mut self, mut write: Write) {
        let inside = |step: &Step| matches!(step, Step::Name(_));
        if write.path.steps.iter().any(inside) {
            return;
        }
        (write.reads).retain(|it| it.paused.is_some() || matches!(it.from, From::Input(_)));
        if !write.reads.is_empty() && !self.writes.contains(&write) {
            self.writes.push(write);
        }
    }

    fn warn(
        &mut self,
        field: &str,
        number: bool,
        through: Option<(String, usize, Span)>,
        read: Read,
        span: Span,
    ) {
        let (file, field) = (self.file, field.to_string());
        if !self
            .shared
            .warnings
            .iter()
            .any(|old| old.file == file && old.span == span)
        {
            self.shared.warnings.push(Warning {
                file,
                span,
                field,
                number,
                through,
                read,
            });
        }
    }

    /// What a case holds comes from the value itself.
    fn pattern(&mut self, pattern: &'t Pattern, reads: &[Read]) {
        for name in pattern.names.iter().flatten() {
            self.env.reads.insert(*name, reads.to_vec());
        }
        if let Some(test) = &pattern.test {
            self.value(test);
        }
    }

    /// Another name for the same record, when neither can change.
    fn same_as(&mut self, local: LocalId, value: &Expr) {
        if !matches!(value.ty.open().0, Type::Named(id, _) if matches!(self.c.nodes[*id], Node::Record(_) | Node::Scope(_)))
        {
            return;
        }
        let Some(path) = self.path(value).filter(|path| path.steps.is_empty()) else {
            return;
        };
        let certain = match &path.root {
            Root::Local(id) => matches!(self.locals[*id].kind, LocalKind::Let | LocalKind::Input),
            Root::Decl(id) => matches!(self.c.nodes[*id], Node::Let(_)),
            Root::Member(..) => false,
        };
        if certain {
            self.env.same.insert(local, path);
        }
    }

    /// The names that lead to a value, when each of them is certain.
    fn path(&self, value: &Expr) -> Option<Path> {
        let root = |root| {
            Some(Path {
                root,
                steps: vec![],
            })
        };
        let more = |of: &Expr, step| {
            let mut path = self.path(of)?;
            path.steps.push(step);
            Some(path)
        };
        match &value.kind {
            ExprKind::Local(id) => match self.env.same.get(id) {
                Some(path) => Some(path.clone()),
                None => root(Root::Local(*id)),
            },
            ExprKind::LocalSource { of, inputs } if inputs.is_empty() => root(Root::Local(*of)),
            ExprKind::Decl(id, None) => root(Root::Decl(*id)),
            ExprKind::Source {
                of,
                scope: None,
                inputs,
            } if inputs.is_empty() => root(Root::Decl(*of)),
            ExprKind::Decl(id, Some(scope))
            | ExprKind::Source {
                of: id,
                scope: Some(scope),
                ..
            } => root(Root::Member(Box::new(self.path(scope)?), *id)),
            ExprKind::Field(of, at) => more(of, Step::Field(*at)),
            ExprKind::Index(of, at) => {
                let step = match &at.kind {
                    ExprKind::Int(at) => Step::Place(*at),
                    ExprKind::Text(pieces) => match pieces.as_slice() {
                        [Piece::Text(text)] => Step::Key(text.clone()),
                        _ => return None,
                    },
                    ExprKind::Local(id)
                        if matches!(self.locals[*id].kind, LocalKind::Let | LocalKind::Input) =>
                    {
                        Step::Name(*id)
                    }
                    _ => return None,
                };
                more(of, step)
            }
            ExprKind::Open(of) | ExprKind::Some(of) | ExprKind::ToNum(of) => self.path(of),
            _ => None,
        }
    }

    // Values.

    /// What a value was worked out from.
    fn value(&mut self, value: &'t Expr) -> Vec<Read> {
        match &value.kind {
            ExprKind::Local(id) if self.locals[*id].kind != LocalKind::State => {
                if let Some(bound) = self.bound.get(id).copied() {
                    self.kept(bound);
                }
                return self.env.reads.get(id).cloned().unwrap_or_default();
            }
            ExprKind::Call(call) => return self.call(value, call),
            ExprKind::Binary(
                crate::tree::Binary::OrElse | crate::tree::Binary::Else,
                left,
                right,
            ) => {
                let mut reads = self.value(left);
                let good = self.env.clone();
                add(&mut reads, self.value(right));
                self.env.join(good);
                return reads;
            }
            ExprKind::Small { .. } | ExprKind::Fn(_) => {
                self.kept(value);
                return vec![];
            }
            ExprKind::If {
                branches,
                otherwise,
            } => {
                let (mut out, mut result) = (
                    Env {
                        ended: true,
                        ..Env::default()
                    },
                    vec![],
                );
                for branch in branches {
                    let mut names = None;
                    match &branch.condition {
                        Condition::Is(value) => {
                            self.value(value);
                        }
                        Condition::Let(local, value) => {
                            names = Some((*local, self.value(value), value))
                        }
                        Condition::Case(pattern, value) => {
                            let reads = self.value(value);
                            self.pattern(pattern, &reads);
                        }
                    }
                    let not_taken = self.env.clone();
                    if let Some((local, reads, value)) = names {
                        self.env.reads.insert(local, reads);
                        self.same_as(local, value);
                    }
                    add(&mut result, self.block(&branch.body));
                    out.join(std::mem::replace(&mut self.env, not_taken));
                }
                if let Some(block) = otherwise {
                    add(&mut result, self.block(block));
                }
                self.env.join(out);
                return result;
            }
            ExprKind::Match { value, arms } => {
                let reads = self.value(value);
                let (mut out, mut result) = (
                    Env {
                        ended: true,
                        ..Env::default()
                    },
                    vec![],
                );
                let mut before = self.env.clone();
                for arm in arms {
                    self.env = before.clone();
                    self.pattern(&arm.pattern, &reads);
                    // The next one may come after the test of this one.
                    if arm.pattern.test.is_some() {
                        before = self.env.clone();
                    }
                    add(&mut result, self.block(&arm.body));
                    out.join(std::mem::take(&mut self.env));
                }
                self.env = out;
                return result;
            }
            ExprKind::Fail { why, message, .. } => {
                self.value(why);
                if let Some(message) = message {
                    self.value(message);
                }
                self.left.push(self.env.clone());
                self.env.ended = true;
                return vec![];
            }
            ExprKind::Field(..) | ExprKind::Index(..) | ExprKind::Decl(..) | ExprKind::Local(_)
                if is_state(value, self.locals) =>
            {
                if let Some(path) = self.path(value) {
                    let from = From::Field(path);
                    return vec![Read {
                        from,
                        file: self.file,
                        span: value.span,
                        paused: None,
                    }];
                }
            }
            _ => {}
        }
        let mut parts = vec![];
        in_expr(value, &mut |part| {
            if let Part::Expr(value) = part {
                parts.push(value);
            }
        });
        self.values(&parts)
    }

    /// Several values, one after the other. An early one can get old while a later one waits.
    fn values(&mut self, values: &[&'t Expr]) -> Vec<Read> {
        for value in values {
            let reads = self.value(value);
            self.waiting.push(reads);
        }
        let mut all = vec![];
        for reads in self.waiting.split_off(self.waiting.len() - values.len()) {
            add(&mut all, reads);
        }
        all
    }

    fn pause(&mut self, span: Span, to: Option<Id>) {
        let pause = Pause {
            file: self.file,
            span,
            to,
        };
        for read in self
            .env
            .reads
            .values_mut()
            .chain(&mut self.waiting)
            .flatten()
        {
            read.paused.get_or_insert_with(|| pause.clone());
        }
    }

    fn call(&mut self, value: &'t Expr, call: &'t Call) -> Vec<Read> {
        let span = value.span;
        match &call.to {
            Target::Decl(id) => self.call_decl(*id, call, span),
            Target::Effect(id, at) => {
                let args: Vec<&Expr> = call.inputs.iter().flatten().collect();
                self.values(&args);
                if self.c.is_waiting(*id, *at) {
                    self.pause(span, None);
                }
                vec![]
            }
            Target::Value(to) => {
                let args: Vec<&Expr> = call.inputs.iter().flatten().collect();
                let mut reads = self.values(&args);
                match &to.kind {
                    ExprKind::Local(id) if self.bound.contains_key(id) => {
                        let bound = self.bound[id];
                        add(&mut reads, self.run(bound, span));
                    }
                    // An input that is a function: only its callers know, and it can wait.
                    ExprKind::Local(id) if *id < self.inputs => self.pause(span, None),
                    // Nobody knows which function it is, and one that gives nothing can wait.
                    _ if gives_nothing(&to.ty) => self.pause(span, None),
                    _ => {}
                }
                reads
            }
            Target::Scope(..) => {
                for input in call.inputs.iter().flatten() {
                    if matches!(input.kind, ExprKind::Small { .. }) {
                        self.run(input, span);
                    } else {
                        self.value(input);
                    }
                }
                vec![]
            }
            Target::Answer | Target::Calls => vec![],
            Target::Back
            | Target::Happen(..)
            | Target::Follows(..)
            | Target::SimErrors(..)
            | Target::SimEvent(..) => {
                let args: Vec<&Expr> = call.inputs.iter().flatten().collect();
                self.values(&args);
                vec![]
            }
        }
    }

    /// The body of a function that is called here.
    fn run(&mut self, function: &'t Expr, span: Span) -> Vec<Read> {
        match &function.kind {
            ExprKind::Small { body, .. } => {
                let left = std::mem::take(&mut self.left);
                let outer = std::mem::take(&mut self.result);
                let reads = self.block(body);
                for left in std::mem::replace(&mut self.left, left) {
                    self.env.join(left);
                }
                let mut result = std::mem::replace(&mut self.result, outer);
                add(&mut result, reads);
                result
            }
            ExprKind::Fn(Target::Decl(id)) => {
                if self.c.does(*id, Act::Wait) {
                    self.pause(span, Some(*id));
                }
                vec![]
            }
            ExprKind::Fn(Target::Effect(id, at)) => {
                if self.c.is_waiting(*id, *at) {
                    self.pause(function.span, None);
                }
                vec![]
            }
            ExprKind::Local(id) => match self.bound.get(id).copied() {
                Some(bound) => self.run(bound, span),
                None => {
                    if *id < self.inputs || gives_nothing(&function.ty) {
                        self.pause(span, None);
                    }
                    vec![]
                }
            },
            _ => {
                let reads = self.value(function);
                if gives_nothing(&function.ty) {
                    self.pause(span, None);
                }
                reads
            }
        }
    }

    fn call_decl(&mut self, id: Id, call: &'t Call, span: Span) -> Vec<Read> {
        let c = self.c;
        let (DeclKind::Fn(function)
        | DeclKind::View(function)
        | DeclKind::Screen(function)
        | DeclKind::Behavior(function)) = &c.decls[id].kind
        else {
            return vec![];
        };
        let runs = matches!(c.nodes[id], Node::Fn(_)) && function.kind != FnKind::Word;
        let mut functions = vec![];
        for (at, input) in call.inputs.iter().enumerate() {
            let mut reads = vec![];
            if let Some(input) = input {
                if !matches!(input.ty.open().0, Type::Fn(..) | Type::View) {
                    reads = self.value(input);
                } else if runs && (c.acts.runs(id, at) || !gives_nothing(&input.ty)) {
                    functions.push((at, input));
                } else if let ExprKind::Small { body, .. } = &input.kind {
                    self.event(body);
                }
            }
            self.waiting.push(reads);
        }
        let waits = c.does(id, Act::Wait);
        let start = self.waiting.len() - call.inputs.len();
        for (at, input) in functions {
            // It can be called again after a pause of its own, or of the function that calls it.
            let mut result = vec![];
            self.twice(|c| {
                if waits {
                    c.pause(span, Some(id));
                }
                add(&mut result, c.run(input, span));
            });
            self.waiting[start + at] = result;
        }
        let args = self.waiting.split_off(start);
        let of_language = c.decls[id].file == c.language;
        if !runs || of_language {
            if waits {
                self.pause(span, Some(id));
            }
            let mut all = vec![];
            for reads in args {
                add(&mut all, reads);
            }
            // `copy.push(x)` on a list of this function.
            if let Some(Some(first)) = call.inputs.first()
                && function.result == Type::Nil
                && !is_state(first, self.locals)
                && let Some(Path {
                    root: Root::Local(id),
                    ..
                }) = self.path(first)
            {
                add(self.env.reads.entry(id).or_default(), all.clone());
            }
            return all;
        }
        // A function that calls itself knows nothing about itself yet.
        let summary = self.shared.summaries.get(&id).cloned().unwrap_or_default();
        let paths: Vec<Option<Path>> = call
            .inputs
            .iter()
            .map(|input| input.as_ref().and_then(|input| self.path(input)))
            .collect();
        for write in &summary.writes {
            let Some(path) = moved(&write.path, &paths) else {
                continue;
            };
            // What was wrong with the names inside has been said there.
            let old = here(&write.reads, &paths, &args)
                .into_iter()
                .find(|(read, inside)| {
                    read.paused.is_some()
                        && read.from == From::Field(path.clone())
                        && !(*inside && read_same(write, read))
                });
            if let Some((read, _)) = old {
                let through = (c.decls[id].name.clone(), write.file, write.span);
                self.warn(&write.field, write.number, Some(through), read, span);
            }
            let reads = here(&write.reads, &paths, &args)
                .into_iter()
                .map(|(read, _)| read)
                .collect();
            self.note(Write {
                path,
                reads,
                field: write.field.clone(),
                ..*write
            });
        }
        let result = here(&summary.result, &paths, &args)
            .into_iter()
            .map(|(read, _)| read)
            .collect();
        if waits {
            self.pause(span, Some(id));
        }
        result
    }
}

/// Whether a write and what it reads name the same field already inside the function.
fn read_same(write: &Write, read: &Read) -> bool {
    write.reads.iter().any(|inside| {
        inside.span == read.span
            && inside.file == read.file
            && inside.from == From::Field(write.path.clone())
    })
}

/// A field of a function, with the caller's name for it.
fn moved(path: &Path, inputs: &[Option<Path>]) -> Option<Path> {
    // A name inside the function means nothing outside.
    if path.steps.iter().any(|step| matches!(step, Step::Name(_))) {
        return None;
    }
    match &path.root {
        Root::Decl(_) => Some(path.clone()),
        Root::Local(id) => {
            let mut outer = inputs.get(*id)?.clone()?;
            outer.steps.extend(path.steps.iter().cloned());
            Some(outer)
        }
        Root::Member(of, id) => Some(Path {
            root: Root::Member(Box::new(moved(of, inputs)?), *id),
            steps: path.steps.clone(),
        }),
    }
}

/// What a function read, as its caller sees it, and whether the function read it itself.
fn here(reads: &[Read], paths: &[Option<Path>], args: &[Vec<Read>]) -> Vec<(Read, bool)> {
    let mut all = vec![];
    for read in reads {
        match &read.from {
            From::Field(path) => {
                if let Some(path) = moved(path, paths) {
                    all.push((
                        Read {
                            from: From::Field(path),
                            ..read.clone()
                        },
                        true,
                    ));
                }
            }
            From::Input(at) => {
                for arg in args.get(*at).into_iter().flatten() {
                    let paused = arg.paused.clone().or_else(|| read.paused.clone());
                    all.push((
                        Read {
                            paused,
                            ..arg.clone()
                        },
                        false,
                    ));
                }
            }
        }
    }
    all
}

/// These, and all that they lead to.
fn all_from(mut left: Vec<Id>, to: &[Vec<Id>]) -> HashSet<Id> {
    let mut seen: HashSet<Id> = left.iter().copied().collect();
    while let Some(id) = left.pop() {
        left.extend(to[id].iter().filter(|&&it| seen.insert(it)));
    }
    seen
}

impl Checker<'_> {
    /// It has no `->`, so nobody waits for it.
    pub(super) fn is_told(&self, effect: Id, part: usize) -> bool {
        let DeclKind::Effect { calls, .. } = &self.decls[effect].kind else {
            return false;
        };
        matches!(calls[part].kind, EffectKind::Call { told: true, .. })
    }

    /// It reads the clock or a random number, which has its answer at once.
    pub(super) fn reads_now(&self, effect: Id, part: usize) -> bool {
        let decl = &self.decls[effect];
        let DeclKind::Effect { calls, .. } = &decl.kind else {
            return false;
        };
        decl.file == self.language
            && Now::named(&format!("{}.{}", decl.name, calls[part].name)).is_some()
    }

    /// Whether others can run while this part of an effect is asked.
    pub(super) fn is_waiting(&self, effect: Id, part: usize) -> bool {
        !self.is_told(effect, part) && !self.reads_now(effect, part)
    }

    fn follow(&self, id: Id, body: &Body, inputs: usize, shared: &mut Shared) -> Summary {
        let mut follow = Follow {
            c: self,
            shared,
            file: self.decls[id].file,
            inputs,
            locals: &body.locals,
            env: Env::default(),
            waiting: vec![],
            bound: HashMap::new(),
            result: vec![],
            left: vec![],
            left_loop: vec![],
            writes: vec![],
        };
        for (at, local) in body.locals.iter().take(inputs).enumerate() {
            let read = Read {
                from: From::Input(at),
                file: follow.file,
                span: local.span,
                paused: None,
            };
            follow.env.reads.insert(at, vec![read]);
        }
        let reads = follow.block(&body.block);
        add(&mut follow.result, reads);
        Summary {
            result: follow.result,
            writes: follow.writes,
        }
    }

    /// Every body that can meet a pause, and all functions that these call. Nothing in any other one can be older than a pause.
    fn near_pauses(&self) -> HashSet<Id> {
        let calls: Vec<Vec<Id>> = (self.acts.reached())
            .map(|to| {
                to.filter(|&to| self.decls[to].file != self.language)
                    .collect()
            })
            .collect();
        let mut callers: Vec<Vec<Id>> = vec![vec![]; calls.len()];
        for (id, calls) in calls.iter().enumerate() {
            calls.iter().for_each(|&to| callers[to].push(id));
        }
        // What a function gives can be from before its pause, which counts for whoever calls it.
        let own = (0..self.decls.len()).filter(|&id| {
            let takes_one = match &self.decls[id].kind {
                DeclKind::Fn(it)
                | DeclKind::Screen(it)
                | DeclKind::View(it)
                | DeclKind::Behavior(it) => {
                    let mut inputs = it.inputs.iter();
                    inputs.any(|it| matches!(it.ty.open().0, Type::Fn(..)))
                }
                _ => false,
            };
            self.decls[id].file != self.language && (takes_one || self.acts.may_wait(id))
        });
        let near = all_from(own.collect(), &callers);
        all_from(near.into_iter().collect(), &calls)
    }

    pub(super) fn old_values(&mut self) {
        let mut shared = Shared::default();
        let near = self.near_pauses();
        // Each function after those that it calls, so that what they do is known.
        let calls = |id: Id| {
            let mut calls = vec![];
            if let DeclKind::Fn(function) = &self.decls[id].kind
                && let Some(body) = &function.body
            {
                each_call(&body.block, &mut |call, _| {
                    if let Target::Decl(to) = call.to {
                        calls.push(to);
                    }
                });
            }
            calls
        };
        for id in needed_first(self.decls.len(), calls) {
            if near.contains(&id)
                && let DeclKind::Fn(function) = &self.decls[id].kind
                && let Some(body) = &function.body
            {
                let summary = self.follow(id, body, function.inputs.len(), &mut shared);
                shared.summaries.insert(id, Rc::new(summary));
            }
        }
        for (id, decl) in self.decls.iter().enumerate() {
            if !near.contains(&id) {
                continue;
            }
            match &decl.kind {
                DeclKind::Screen(function)
                | DeclKind::View(function)
                | DeclKind::Behavior(function) => {
                    if let Some(body) = &function.body {
                        self.follow(id, body, function.inputs.len(), &mut shared);
                    }
                }
                DeclKind::On(On { body, .. }) | DeclKind::Test(body) | DeclKind::Always(body) => {
                    self.follow(id, body, 0, &mut shared);
                }
                DeclKind::Word(value) => {
                    self.follow(id, &value.body, 0, &mut shared);
                }
                _ => {}
            }
        }
        for warning in shared.warnings {
            let Warning {
                file,
                span,
                field,
                number,
                through,
                read,
            } = warning;
            let Some(pause) = read.paused else { continue };
            let mut notes = vec![Note {
                file: read.file,
                span: read.span,
                message: "it was read here, before the pause".into(),
            }];
            notes.push(Note {
                file: pause.file,
                span: pause.span,
                message: "others can change it during this pause".into(),
            });
            if let Some(to) = pause.to {
                notes.extend(self.way_to(to, Act::Wait));
            }
            let message = match &through {
                Some((name, _, _)) => {
                    format!("`{name}` sets `{field}` to a value that is older than its pause")
                }
                None => format!("`{field}` is set to a value from before a pause"),
            };
            if let Some((_, file, span)) = through {
                notes.push(Note {
                    file,
                    span,
                    message: "it's set here".into(),
                });
            }
            let fix = if number {
                format!(
                    "read it again after the pause, or change it in one step, such as `{field} += ..`"
                )
            } else {
                "read it again after the pause".to_string()
            };
            self.error_in(file, "W01", span, message, fix).notes = notes;
        }
    }
}
