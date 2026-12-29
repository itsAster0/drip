//! Work in a view whose answer is kept until something in it changes: a filter, a sort or a sum. `docs/views.md` says how it
//! works.
//!
//! Only work with a loop is kept, because a test and four states cost more than anything short. Nobody can see whether an answer was
//! kept, so what makes records isn't: a record is only like itself.

use super::blocks::is_truth;
use super::sources::Own;
use super::*;
use crate::improve::{Improvement, is_on};
use std::collections::BTreeMap;

/// The states of one kept answer.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Holds {
    /// Whether nothing changed since then. The engine sets it back.
    Good,
    /// How often it was worked out, for what is worked out from it.
    Turn,
    Answer(Type),
    /// One of the values that it comes from.
    From(usize, Type),
}

/// Where a list in a `let` comes from. It can't be compared quickly, but it can be read again.
#[derive(Clone)]
pub(super) enum Again<'t> {
    Value(&'t Expr),
    /// What `page(source)` found.
    Page {
        source: Id,
        scope: Option<Slot>,
        ty: Type,
    },
}

/// What a view knows for its kept answers.
#[derive(Clone, Default)]
pub(super) struct Keeping<'t> {
    /// How many there are so far.
    count: usize,
    /// How often the answer in this local was worked out.
    turns: HashMap<LocalId, Slot>,
    again: HashMap<LocalId, Again<'t>>,
    /// The sources under a name of their own.
    sources: HashMap<LocalId, &'t Expr>,
    /// The last one, for the `let` around it.
    last: Option<(*const Expr, Slot)>,
}

/// What the answer depends on, besides the cells that it reads.
#[derive(Default)]
struct From<'t> {
    values: Vec<(Vec<Slot>, Type)>,
    /// In the order in which they were written, because a later one can need one before it.
    again: BTreeMap<LocalId, Again<'t>>,
    /// It uses an input of the view that can't be compared here.
    inputs: bool,
}

/// What a value or a function does that matters here.
#[derive(Clone, Copy)]
pub(super) struct Work {
    /// It gives the same for the same.
    pure: bool,
    /// It has a loop.
    long: bool,
}

const LITTLE: Work = Work {
    pure: true,
    long: false,
};

impl Work {
    fn and(&mut self, other: Work) {
        self.pure &= other.pure;
        self.long |= other.long;
    }
}

fn is_within(inner: Span, outer: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl<'t> Lower<'t> {
    /// Whether a view may have an answer that it keeps. Then it needs states.
    pub(super) fn may_keep(&mut self, id: Id) -> bool {
        let app = self.app;
        let decl = &app.decls[id];
        let (DeclKind::View(function) | DeclKind::Screen(function)) = &decl.kind else {
            return false;
        };
        let Some(body) = &function.body else {
            return false;
        };
        if !is_on(Improvement::Kept)
            || decl.file == self.language
            || !function.generics.is_empty()
            || function.over.is_some()
        {
            return false;
        }
        let mut found = false;
        each_expr(Part::Block(&body.core(app).block), &mut |value| {
            found = found || self.is_long_work(value);
        });
        found
    }

    fn is_long_work(&mut self, value: &'t Expr) -> bool {
        let is_one = match &value.kind {
            ExprKind::Call(_) | ExprKind::Match { .. } => true,
            // Only the long parts of a test are kept, so that a short one that changes doesn't work them out again.
            ExprKind::If { yes, no, .. } => !is_truth(yes, no),
            _ => false,
        };
        if !is_one || !self.can_stay(&value.ty, 0) {
            return false;
        }
        let work = self.work_of(value);
        work.pure && work.long
    }

    /// Lowers a value that can be kept. Any other one is none of its business.
    pub(super) fn kept(&mut self, value: &'t Expr) -> Option<Vec<Slot>> {
        self.f.keeping.as_ref()?;
        if !self.f.loops.is_empty() || !self.is_long_work(value) {
            return None;
        }
        let mut from = From::default();
        self.comes_from(value, &mut from).then_some(())?;
        Some(self.keep_answer(value, from))
    }

    fn keep_answer(&mut self, value: &'t Expr, from: From<'t>) -> Vec<Slot> {
        let owner = self.f.code.owner;
        let scope = self.f.code.scope.map(|(_, slot)| slot);
        let keeping = self.f.keeping.as_mut().expect("it was looked at");
        let number = keeping.count;
        keeping.count += 1;
        let of = |holds| Hidden::Kept(owner, number, holds);
        let ty = self.ty(&value.ty);
        let (answer, turn) = (self.new_slots(&ty), self.new_slots(&Type::Int));
        let (work, done) = (self.block(), self.block());

        let good = self.state_in(&of(Holds::Good), scope)[0];
        let mut next = self.block();
        self.end(End::If {
            test: good,
            yes: next,
            no: work,
        });
        for (at, (slots, ty)) in from.values.iter().enumerate() {
            self.begin(next);
            next = self.block();
            let old = self.state_in(&of(Holds::From(at, ty.clone())), scope);
            let test = self.same(slots, ty, &old, ty);
            self.end(End::If {
                test,
                yes: next,
                no: work,
            });
        }
        self.begin(next);
        let name = self.int(number as i64);
        self.tell("kept.used", vec![name], vec![]);
        let old = self.state_in(&of(Holds::Answer(ty.clone())), scope);
        self.copy_all(&old, &answer);
        let old = self.state_in(&of(Holds::Turn), scope);
        self.copy_all(&old, &turn);
        self.jump(done);

        self.begin(work);
        let (name, inputs) = (self.int(number as i64), self.bool(from.inputs));
        self.tell("kept.begin", vec![name, inputs], vec![]);
        // What they read has to be among the reads of this answer.
        let mut before = vec![];
        for (local, again) in from.again {
            let slots = self.read_again(&again);
            before.push((local, self.f.code.slots.insert(local, slots)));
        }
        let new = self.value(value);
        for (local, slots) in before {
            self.f.code.slots.extend(slots.map(|slots| (local, slots)));
        }
        self.write_state(&of(Holds::Answer(ty.clone())), scope, new.clone());
        self.copy_all(&new, &answer);
        for (at, (slots, ty)) in from.values.into_iter().enumerate() {
            self.write_state(&of(Holds::From(at, ty)), scope, slots);
        }
        let old = self.state_in(&of(Holds::Turn), scope)[0];
        let one = self.int(1);
        let new = self.act(Op::AddI, Raw::Int, &[old, one]);
        self.write_state(&of(Holds::Turn), scope, vec![new]);
        self.copy_all(&[new], &turn);
        let yes = self.bool(true);
        self.write_state(&of(Holds::Good), scope, vec![yes]);
        self.tell("kept.end", vec![], vec![]);
        self.jump(done);
        self.begin(done);
        if let Some(keeping) = &mut self.f.keeping {
            keeping.last = Some((std::ptr::from_ref(value), turn[0]));
        }
        answer
    }

    /// `let local = value` in a view.
    pub(super) fn let_in_view(&mut self, local: LocalId, value: &'t Expr) {
        let Some(keeping) = &mut self.f.keeping else {
            return;
        };
        // A `var` can get another value after this. So what comes from it depends on its value there, and not on how often this was worked out.
        if self.f.code.locals[local].kind != LocalKind::Let {
            return;
        }
        match keeping.last {
            Some((of, turn)) if std::ptr::eq(of, value) => {
                keeping.turns.insert(local, turn);
                self.f.taken.insert(turn);
            }
            _ => {
                let work = self.work_of(value);
                if work.pure
                    && !work.long
                    && !self.reads_a_var(value)
                    && let Some(keeping) = &mut self.f.keeping
                {
                    keeping.again.insert(local, Again::Value(value));
                }
            }
        }
    }

    /// Whether it uses a `var` from outside of it. Read again later, that one could have another value.
    fn reads_a_var(&self, value: &'t Expr) -> bool {
        let mut found = false;
        each_expr(Part::Expr(value), &mut |it| {
            if let ExprKind::Local(local) = &it.kind {
                let own = &self.f.code.locals[*local];
                found |= own.kind == LocalKind::Var && !is_within(own.span, value.span);
            }
        });
        found
    }

    /// `let local = source` in a view
    pub(super) fn source_in_view(&mut self, local: LocalId, source: &'t Expr) {
        if let Some(keeping) = &mut self.f.keeping {
            keeping.sources.insert(local, source);
        }
    }

    /// `page(source) { local => .. }`
    pub(super) fn page_in_view(&mut self, local: LocalId, source: Id, scope: Option<Slot>) {
        let ty = self.ty(&self.f.code.locals[local].ty);
        if let Some(keeping) = &mut self.f.keeping {
            let page = Again::Page { source, scope, ty };
            keeping.again.insert(local, page);
        }
    }

    fn read_again(&mut self, again: &Again<'t>) -> Vec<Slot> {
        let (source, scope, want) = match again {
            Again::Value(value) => {
                let ty = self.ty(&value.ty);
                return self.expr_as(value, &ty);
            }
            Again::Page { source, scope, ty } => (*source, *scope, ty),
        };
        let kept = self.value_type(source);
        let value = self.state_in(&Hidden::Source(source, Own::Value), scope);
        if !matches!(kept, Type::Maybe(_)) {
            return value;
        }
        let (full, hollow) = (self.block(), self.block());
        let inner = self.is_there(&value, &kept, full, hollow);
        self.begin(hollow);
        self.stop("A value that was there is gone");
        self.begin(full);
        self.inside(value, &kept, want, inner)
    }

    /// Collects what a value depends on. Gives `false` when that can't be compared.
    fn comes_from(&mut self, value: &'t Expr, from: &mut From<'t>) -> bool {
        let mut locals = vec![];
        each_expr(Part::Expr(value), &mut |value| {
            if let ExprKind::Local(local) = &value.kind {
                locals.push(*local);
            }
        });
        locals.sort_unstable();
        locals.dedup();
        // The first locals are the inputs of the view. A block has inputs too, but the engine doesn't know them.
        let inputs = views::drawn(self.app, self.f.code.owner).map_or(0, |it| it.inputs.len());
        for local in locals {
            let own = &self.f.code.locals[local];
            // The engine hears of what is read from a state, and the others begin inside of the value.
            if own.kind == LocalKind::State || is_within(own.span, value.span) {
                continue;
            }
            // Its slot is a place and no value, so what counts is what stands behind the name.
            if self.f.code.sources.contains_key(&local) {
                let source = (self.f.keeping.as_ref()).and_then(|it| it.sources.get(&local));
                let Some(&source) = source else {
                    return false;
                };
                if !self.work_of(source).pure || !self.comes_from(source, from) {
                    return false;
                }
                continue;
            }
            let Some(slots) = self.f.code.slots.get(&local).cloned() else {
                return false;
            };
            let ty = self.ty(&own.ty);
            let Some(keeping) = &self.f.keeping else {
                return false;
            };
            if let Some(&turn) = keeping.turns.get(&local) {
                from.values.push((vec![turn], Type::Int));
            } else if self.is_quick(&ty, 0) {
                from.values.push((slots, ty));
            } else if local < inputs {
                from.inputs = true;
            } else if let Some(again) = keeping.again.get(&local).cloned() {
                if let Again::Value(value) = again
                    && !self.comes_from(value, from)
                {
                    return false;
                }
                from.again.insert(local, again);
            } else {
                return false;
            }
        }
        true
    }

    // Types.

    /// Whether comparing two of them takes only a few steps.
    fn is_quick(&self, ty: &Type, depth: usize) -> bool {
        match ty {
            Type::Int
            | Type::Num
            | Type::Bool
            | Type::Text
            | Type::Duration
            | Type::Time
            | Type::Date => true,
            Type::Maybe(of) => self.is_quick(of, depth),
            Type::Named(id, _) => match &self.app.decls[*id].kind {
                DeclKind::Record {
                    is_value: true,
                    fields,
                    ..
                } => (fields.iter()).all(|it| depth < 3 && self.is_quick(&it.ty, depth + 1)),
                DeclKind::Record { .. } | DeclKind::Scope { .. } => true,
                DeclKind::New(of) => self.is_quick(of, depth),
                DeclKind::Enum { cases, .. } => cases
                    .iter()
                    .flat_map(|case| case.values.iter())
                    .all(|value| depth < 3 && self.is_quick(&value.1, depth + 1)),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether a state may hold it, and whether whoever gets it can't tell the kept one from another.
    fn can_stay(&self, ty: &Type, depth: usize) -> bool {
        match ty {
            Type::List(of) | Type::Maybe(of) => self.can_stay(of, depth),
            Type::Map(key, of) => self.can_stay(key, depth) && self.can_stay(of, depth),
            Type::Named(id, of) => match &self.app.decls[*id].kind {
                DeclKind::Record { .. } | DeclKind::Scope { .. } => true,
                DeclKind::New(of) => self.can_stay(of, depth),
                DeclKind::Enum { cases, .. } => {
                    of.iter().all(|ty| self.can_stay(ty, depth))
                        && cases
                            .iter()
                            .flat_map(|case| case.values.iter())
                            .all(|value| depth < 3 && self.can_stay(&value.1, depth + 1))
                }
                _ => false,
            },
            Type::Generic(..) => depth > 0,
            _ => self.is_quick(ty, depth),
        }
    }

    // What it does.

    /// What a value does, also through the functions that it calls.
    fn work_of(&mut self, value: &'t Expr) -> Work {
        let mut calls = vec![];
        let mut work = self.own_work(Part::Expr(value), false, &mut calls);
        for id in calls {
            work.and(self.work_of_function(id));
        }
        work
    }

    /// The same for a function that it calls. One that calls itself is a loop.
    fn work_of_function(&mut self, id: Id) -> Work {
        if let Some(work) = self.works.get(&id) {
            return *work;
        }
        let (mut seen, mut left, mut all) = (HashSet::from([id]), vec![id], LITTLE);
        while let Some(at) = left.pop() {
            let mut calls = vec![];
            all.and(self.work_in(at, &mut calls));
            for to in calls {
                let own = self.app.decls[to].file != self.language;
                all.long |= to == id && own;
                if seen.insert(to) {
                    left.push(to);
                }
            }
        }
        self.works.insert(id, all);
        all
    }

    /// What a function does itself.
    fn work_in(&self, id: Id, calls: &mut Vec<Id>) -> Work {
        const NEVER: Work = Work {
            pure: false,
            long: false,
        };
        let app = self.app;
        let decl = &app.decls[id];
        let DeclKind::Fn(function) = &decl.kind else {
            return NEVER;
        };
        let own = decl.file == self.language;
        let speaks = ["log", "span_begins", "span_ends"];
        // Whoever counts or answers calls in a test sees each one.
        if self.is_answered(id) || function.maker.is_some() || own && speaks.contains(&&*decl.name)
        {
            return NEVER;
        }
        let Some(body) = &function.body else {
            return if own { LITTLE } else { NEVER };
        };
        let mut work = self.own_work(Part::Block(&body.core(app).block), true, calls);
        if own {
            // Those for texts and dates have loops too, but only short ones.
            let first = function.inputs.first().map(|it| &it.ty);
            work.long &= matches!(first, Some(Type::List(_) | Type::Map(..)));
        }
        work
    }

    /// What stands here. `inside` a function, statements can only change what is its own.
    fn own_work(&self, part: Part<'t>, inside: bool, calls: &mut Vec<Id>) -> Work {
        let mut work = LITTLE;
        match part {
            Part::Expr(value) => {
                work.pure = match &value.kind {
                    ExprKind::Wrong
                    | ExprKind::Record { .. }
                    | ExprKind::Later(_)
                    | ExprKind::Look(..)
                    | ExprKind::ThemeValue(..) => false,
                    ExprKind::Source { inputs, .. } => inputs.is_empty(),
                    ExprKind::Fail { .. } => inside,
                    ExprKind::Fn(Target::Decl(id)) => {
                        calls.push(*id);
                        true
                    }
                    ExprKind::Fn(target) => matches!(target, Target::Value(_)),
                    ExprKind::Call(call) => match &call.to {
                        Target::Decl(id) => {
                            if !self.is_change(*id) {
                                calls.push(*id);
                            }
                            inside || !self.is_change(*id)
                        }
                        to => matches!(to, Target::Value(_)),
                    },
                    _ => true,
                };
                in_expr(value, &mut |part| {
                    work.and(self.own_work(part, inside, calls))
                });
            }
            Part::Block(block) => {
                for statement in &block.statements {
                    match &statement.kind {
                        StmtKind::Let { .. } | StmtKind::Expr(_) => {}
                        StmtKind::For { .. } | StmtKind::Loop(_) => {
                            work.pure &= inside;
                            work.long = true;
                        }
                        StmtKind::Set { .. }
                        | StmtKind::Return(_)
                        | StmtKind::Undo { .. }
                        | StmtKind::Break
                        | StmtKind::Continue => work.pure &= inside,
                        _ => work.pure = false,
                    }
                }
                in_block(block, &mut |part| {
                    work.and(self.own_work(part, inside, calls))
                });
            }
        }
        work
    }
}
