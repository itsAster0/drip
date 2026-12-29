//! Statements, choices and loops, and what happens when something fails.

use super::*;
use crate::check::walk::{Part, each_expr, in_expr, in_statement};
use crate::tree::{Binary, Unary};

/// Where a choice puts its value: these slots, for a value of this type.
type Into<'s> = Option<(&'s [Slot], &'s Type)>;

impl<'t> Lower<'t> {
    /// The body of a function, which gives a value of the type `result`.
    pub(super) fn body(&mut self, block: &'t Block) {
        self.statements(block);
        let result = self.f.result.clone();
        if let Some(value) = &block.value {
            return self.give_value(value, &result);
        }
        // Reached only when nothing has to be given.
        self.give_nothing();
    }

    /// Ends a function that gives nothing, or a `nil!` that didn't fail.
    fn give_nothing(&mut self) {
        let result = self.f.result.clone();
        let nothing = match &result {
            Type::OrError(of, _) => **of == Type::Nil,
            ty => self.slots(ty).is_empty(),
        };
        if self.f.test.is_some() {
            let slots = self.zeros_of_test();
            self.end(End::Give(vec![slots]));
        } else if nothing {
            let slots = self.adapt(vec![], &Type::Nil, &result);
            self.give(slots);
        } else {
            self.stop("The end of a function that gives a value was reached");
        }
    }

    /// Ends the function with this value. A choice ends it in each branch.
    pub(super) fn give_value(&mut self, value: &'t Expr, result: &Type) {
        if self.f.test.is_some() {
            // What a test calls last can fail like any other call.
            let ty = self.ty(&value.ty);
            let slots = self.expr(value);
            if let Type::OrError(_, kind) = &ty {
                self.unfailed(slots, *kind, value.span);
            }
            return self.give_nothing();
        }
        match &value.kind {
            ExprKind::If {
                branches,
                otherwise: Some(otherwise),
            } => {
                for branch in branches {
                    if let Condition::Is(cond) = &branch.condition
                        && let Some(known) = self.known_has(cond)
                    {
                        if known {
                            return self.body(&branch.body);
                        }
                        continue;
                    }
                    let no = self.branch(branch);
                    self.body(&branch.body);
                    self.begin(no);
                }
                self.body(otherwise);
            }
            ExprKind::Match { value, arms } => {
                self.arms(value, arms, &mut |lower, body| lower.body(body));
            }
            _ => {
                let slots = self.expr_as(value, result);
                self.give(slots);
            }
        }
    }

    /// Goes on with what a call gave, or ends the function with its error.
    fn unfailed(&mut self, given: Vec<Slot>, kind: Id, span: Span) -> Vec<Slot> {
        let (failed, error, value) = self.parts(given, kind);
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: failed,
            yes,
            no,
        });
        self.begin(yes);
        self.fail_with(error, kind, Pass::Same, None, span);
        self.begin(no);
        value
    }

    /// Whether it failed, the error and the value of a `T!`.
    pub(super) fn parts(&mut self, mut slots: Vec<Slot>, kind: Id) -> (Slot, Vec<Slot>, Vec<Slot>) {
        let errors = self.slots(&Type::named(kind, &[])).len();
        let value = slots.split_off(1 + errors);
        let error = slots.split_off(1);
        (slots[0], error, value)
    }

    pub(super) fn statements(&mut self, block: &'t Block) {
        for statement in &block.statements {
            self.statement(statement);
        }
    }

    /// Gives a local its slots. One that can change, or whose value could, gets its own.
    pub(super) fn bind(&mut self, local: LocalId, slots: Vec<Slot>) {
        let var = self.f.code.locals[local].kind == LocalKind::Var;
        let mut own = vec![];
        for slot in slots {
            let copy = if var {
                self.f.taken.contains(&slot)
            } else {
                self.f.changing.contains(&slot)
            };
            let mine = if copy {
                let ty = self.f.func.slots[slot];
                self.fresh(What::Copy, ty, vec![slot])
            } else {
                slot
            };
            self.f.taken.insert(mine);
            if var {
                self.f.changing.insert(mine);
            }
            own.push(mine);
        }
        self.f.code.slots.insert(local, own);
    }

    fn statement(&mut self, statement: &'t Stmt) {
        self.f.place.span = statement.span;
        match &statement.kind {
            StmtKind::Let {
                local,
                value,
                handler,
            } => {
                if let Some(call) = self.drag_call(value) {
                    return self.drag(*local, call, value.span);
                }
                if handler.is_none() && self.f.code.locals[*local].kind == LocalKind::Let {
                    if let ExprKind::Source { .. } = &value.kind {
                        if let Some((source_id, scope)) = self.source_place(value) {
                            self.f.code.sources.insert(*local, source_id);
                            self.source_in_view(*local, value);
                            self.f
                                .code
                                .slots
                                .insert(*local, scope.into_iter().collect());
                        }
                        return;
                    }
                    if let ExprKind::Local(other) = value.kind
                        && let Some(&source_id) = self.f.code.sources.get(&other)
                    {
                        self.f.code.sources.insert(*local, source_id);
                        self.source_in_view(*local, value);
                        let slots = self.f.code.slots.get(&other).cloned().unwrap_or_default();
                        self.f.code.slots.insert(*local, slots);
                        return;
                    }
                }
                let ty = self.ty(&self.f.code.locals[*local].ty);
                let slots = match handler {
                    Some(handler) => {
                        let (slots, got) = self.handled(value, handler);
                        self.adapt(slots, &got, &ty)
                    }
                    None => self.expr_as(value, &ty),
                };
                self.bind(*local, slots);
                if handler.is_none() {
                    self.let_in_view(*local, value);
                }
            }
            StmtKind::Together {
                locals,
                calls,
                handler,
            } => self.together(locals, calls, handler),
            StmtKind::Set {
                to,
                with,
                value,
                handler,
            } => self.set(to, *with, value, handler.as_ref()),
            StmtKind::Return(value) => match value {
                Some(value) => {
                    let result = self.f.result.clone();
                    self.give_value(value, &result);
                }
                None => self.give_nothing(),
            },
            StmtKind::Break | StmtKind::Continue => {
                let Some(loop_at) = self.f.loops.last_mut() else {
                    return self.own_mistake(statement.span, "a `break` outside of a loop");
                };
                let target = if matches!(statement.kind, StmtKind::Break) {
                    loop_at.2 = true;
                    loop_at.1
                } else {
                    loop_at.0
                };
                self.jump(target);
            }
            StmtKind::For { names, over, body } => self.for_(names, over, body),
            StmtKind::While { condition, body } => {
                let (head, start, done) = (self.block(), self.block(), self.block());
                self.jump(head);
                self.f.func.blocks[head].again = true;
                self.begin(head);
                self.test_of(condition, start, done);
                self.begin(start);
                self.looped(body, head, done);
                self.jump(head);
                self.begin(done);
            }
            StmtKind::Expr { value, handler } => match handler {
                Some(handler) => drop(self.handled(value, handler)),
                None => match &value.kind {
                    ExprKind::If {
                        branches,
                        otherwise,
                    } => self.if_(branches, otherwise.as_ref(), None),
                    ExprKind::Match { value, arms } => {
                        let done = self.block();
                        self.arms(value, arms, &mut |lower, body| {
                            lower.branch_body(body, None);
                            lower.jump(done);
                        });
                        self.begin(done);
                    }
                    _ => drop(self.expr(value)),
                },
            },
            StmtKind::State {
                local,
                saved,
                value,
                restart,
            } => self.view_state(
                *local,
                saved.is_some(),
                value,
                restart.as_ref(),
                statement.span,
            ),
            StmtKind::Source { .. } => {
                self.cannot(statement.span, "Sources in a view can't run yet", "");
            }
            StmtKind::On { event, names, body } => {
                self.view_on(event, names, body, statement.span);
            }
            StmtKind::Look(look) => self.wears(&look.entries, 0),
        }
    }

    // Conditions and choices.

    /// Goes on with one of two blocks. Neither may be one that a loop goes back to.
    pub(super) fn test_of(&mut self, value: &'t Expr, yes: BlockId, no: BlockId) {
        match &value.kind {
            ExprKind::Unary(Unary::Not, of) => self.test_of(of, no, yes),
            // The other branch can't be reached, so nothing of it gets into the module.
            ExprKind::Has(effect, part) => {
                let there = self.has(*effect, *part);
                self.jump(if there { yes } else { no });
            }
            ExprKind::HasAsset(kind, name) => {
                let there = self.has_asset(*kind, name);
                self.jump(if there { yes } else { no });
            }
            ExprKind::HasCap(name) => {
                let there = self.has_cap(name);
                self.jump(if there { yes } else { no });
            }
            ExprKind::Binary(with @ (Binary::And | Binary::Or), left, right) => {
                let more = self.block();
                if *with == Binary::And {
                    self.test_of(left, more, no);
                } else {
                    self.test_of(left, yes, more);
                }
                self.begin(more);
                self.test_of(right, yes, no);
            }
            ExprKind::Binary(with @ (Binary::Equal | Binary::NotEqual), left, right)
                if is_nil(left) || is_nil(right) =>
            {
                let of = if is_nil(left) { right } else { left };
                let ty = self.ty(&of.ty);
                let slots = self.expr(of);
                let (there, missing) = if *with == Binary::Equal {
                    (no, yes)
                } else {
                    (yes, no)
                };
                self.is_there(&slots, &ty, there, missing);
            }
            _ => match *self.expr(value) {
                [test] => self.end(End::If { test, yes, no }),
                // It never gets here, because the value leaves.
                _ => self.jump(no),
            },
        }
    }

    /// Looks into a `T?`. What it gives is there only in the block `there`.
    pub(super) fn is_there(
        &mut self,
        slots: &[Slot],
        ty: &Type,
        there: BlockId,
        missing: BlockId,
    ) -> Vec<Slot> {
        let raw = slots
            .first()
            .map(|&slot| self.types.raw[usize::from(self.f.func.slots[slot])]);
        match (ty, raw) {
            (Type::Maybe(_), Some(Raw::Opt(inside))) => {
                let value = self.slot(inside);
                self.end(End::Nil {
                    of: slots[0],
                    value,
                    there,
                    missing,
                });
                vec![value]
            }
            (Type::Maybe(_), Some(_)) => {
                self.end(End::If {
                    test: slots[0],
                    yes: there,
                    no: missing,
                });
                slots[1..].to_vec()
            }
            // `nil` alone is never there.
            _ => {
                self.jump(missing);
                vec![]
            }
        }
    }

    /// The value in a `T?` as a `want`. For a `T` that is a `T?` itself they are the same.
    pub(super) fn inside(
        &mut self,
        slots: Vec<Slot>,
        ty: &Type,
        want: &Type,
        value: Vec<Slot>,
    ) -> Vec<Slot> {
        match ty {
            _ if ty == want => slots,
            Type::Maybe(of) => self.adapt(value, of, want),
            _ => self.zeros(want),
        }
    }

    /// Goes into a branch, and gives the block for when it isn't taken.
    fn branch(&mut self, branch: &'t Branch) -> BlockId {
        let (yes, no) = (self.block(), self.block());
        match &branch.condition {
            Condition::Is(value) => {
                self.test_of(value, yes, no);
                self.begin(yes);
            }
            Condition::Let(local, value) => {
                let ty = self.ty(&value.ty);
                let slots = self.expr(value);
                let inner = self.is_there(&slots, &ty, yes, no);
                self.begin(yes);
                let want = self.ty(&self.f.code.locals[*local].ty);
                let inner = self.inside(slots, &ty, &want, inner);
                self.bind(*local, inner);
            }
            Condition::Case(pattern, value) => {
                if let Some((slots, cases)) = self.cased(value) {
                    let which = self.case_of(&slots, &cases);
                    self.fits(pattern, &slots, &cases, which, no);
                    self.jump(yes);
                }
                self.begin(yes);
            }
        }
        no
    }

    /// Whether this condition's truth is already known at build time (from `has`), without running anything.
    pub(super) fn known_has(&self, value: &Expr) -> Option<bool> {
        match &value.kind {
            ExprKind::Bool(b) => Some(*b),
            ExprKind::Has(effect, part) => Some(self.has(*effect, *part)),
            ExprKind::HasAsset(kind, name) => Some(self.has_asset(*kind, name)),
            ExprKind::HasCap(name) => Some(self.has_cap(name)),
            ExprKind::Unary(Unary::Not, of) => self.known_has(of).map(|b| !b),
            ExprKind::Binary(Binary::And, left, right) => match self.known_has(left)? {
                false => Some(false),
                true => self.known_has(right),
            },
            ExprKind::Binary(Binary::Or, left, right) => match self.known_has(left)? {
                true => Some(true),
                false => self.known_has(right),
            },
            _ => None,
        }
    }

    pub(super) fn if_(&mut self, branches: &'t [Branch], otherwise: Option<&'t Block>, into: Into) {
        let done = self.block();
        let mut fell_through = true;
        for branch in branches {
            if let Condition::Is(cond) = &branch.condition
                && let Some(known) = self.known_has(cond)
            {
                if known {
                    self.branch_body(&branch.body, into);
                    self.jump(done);
                    fell_through = false;
                    break;
                }
                continue;
            }
            let no = self.branch(branch);
            self.branch_body(&branch.body, into);
            self.jump(done);
            self.begin(no);
        }
        if fell_through {
            if let Some(block) = otherwise {
                self.branch_body(block, into);
            }
            self.jump(done);
        }
        self.begin(done);
    }

    pub(super) fn branch_body(&mut self, block: &'t Block, into: Into) {
        self.statements(block);
        match (&block.value, into) {
            (Some(value), Some((to, ty))) => {
                let slots = self.expr_as(value, ty);
                self.copy_all(&slots, to);
            }
            (Some(value), None) => drop(self.expr(value)),
            (None, _) => {}
        }
    }

    /// A `match`. `body` ends each arm, and nothing goes on after them unless it says so.
    pub(super) fn arms(
        &mut self,
        value: &'t Expr,
        arms: &'t [Arm],
        body: &mut dyn FnMut(&mut Self, &'t Block),
    ) {
        let Some((slots, cases)) = self.cased(value) else {
            return;
        };
        let which = self.case_of(&slots, &cases);
        for arm in arms {
            if arm.pattern.case.is_none() && arm.pattern.test.is_none() {
                return body(self, &arm.body);
            }
            let no = self.block();
            self.fits(&arm.pattern, &slots, &cases, which, no);
            body(self, &arm.body);
            self.begin(no);
        }
        self.stop("A `match` had no case for this value");
    }

    /// The value of an `enum` and its cases. Nothing when the value leaves before anything is chosen.
    fn cased(&mut self, value: &'t Expr) -> Option<(Vec<Slot>, Rc<types::Cases>)> {
        let ty = self.ty(&value.ty);
        let slots = self.expr(value);
        let Type::Named(id, of) = &ty else {
            self.stop("A choice without a value was reached");
            return None;
        };
        let cases = self.types.cases(*id, of);
        self.report_type();
        Some((slots, cases))
    }

    /// Goes on with the names of the pattern when the value fits it, and else with the block `no`.
    fn fits(
        &mut self,
        pattern: &'t Pattern,
        slots: &[Slot],
        cases: &types::Cases,
        which: Slot,
        no: BlockId,
    ) {
        if let Some(case) = pattern.case {
            let yes = self.block();
            let number = self.int(case as i64);
            let test = self.act(Op::EqI, Raw::Bool, &[which, number]);
            self.end(End::If { test, yes, no });
            self.begin(yes);
            for (at, name) in pattern.names.iter().enumerate() {
                if let Some(local) = name {
                    let value = self.case_value(slots, cases, case, at);
                    self.bind(*local, value);
                }
            }
        }
        if let Some(test) = &pattern.test {
            let yes = self.block();
            self.test_of(test, yes, no);
            self.begin(yes);
        }
    }

    // Loops.

    /// The body of a loop. It leaves the end of it open, and says whether anything jumped to `done`.
    fn looped(&mut self, body: &'t Block, next: BlockId, done: BlockId) -> bool {
        self.f.loops.push((next, done, false));
        self.statements(body);
        self.f.loops.pop().is_some_and(|it| it.2)
    }

    fn for_(&mut self, names: &'t [Option<LocalId>], over: &'t Expr, body: &'t Block) {
        let name = |at: usize| names.get(at).copied().flatten();
        let draws = draws_views(body);
        match &over.kind {
            ExprKind::Binary(Binary::Range, from, to) => {
                let both = self.operands(&[(from, &Type::Int), (to, &Type::Int)]);
                let (from, to) = (both[0][0], both[1][0]);
                // The end stays what it was, whatever the body does.
                let ends = self.fixed(vec![from, to]);
                let (from, to) = (ends[0], ends[1]);
                if draws {
                    let site = self.own_site("loop");
                    self.tell("draw.loop", vec![site], vec![]);
                }
                self.count(from, to, |lower, at| {
                    lower.numbers(name(0), at);
                    if let Some(local) = name(1) {
                        // The place of an item in the range.
                        let place = lower.act(Op::SubI, Raw::Int, &[at, from]);
                        lower.bind(local, vec![place]);
                    }
                    (body, draws.then(|| vec![at]))
                });
                if draws {
                    self.tell("draw.end", vec![], vec![]);
                }
            }
            ExprKind::Call(Call {
                to: Target::Decl(id),
                inputs,
                ..
            }) if self.is_language(*id, "down")
                && name(1).is_none()
                && inputs.iter().flatten().count() == 2 =>
            {
                let given = self.in_order(inputs, &[Type::Int, Type::Int]);
                let (from, to) = (given[0][0], given[1][0]);
                self.count_down(from, to, name(0), body, draws);
            }
            _ => {
                let ty = self.ty(&over.ty);
                let slots = self.expr(over);
                let [all] = *slots else { return };
                // It goes over what was there at the start, whatever the body does.
                let all = self.fixed(vec![all])[0];
                match ty {
                    Type::List(of) => self.for_list(all, &of, [name(0), name(1)], body, draws),
                    Type::Map(key, of) => {
                        self.for_map(all, &key, &of, [name(0), name(1)], body, draws);
                    }
                    _ => self.own_mistake(over.span, "a loop over something else than a list"),
                }
            }
        }
    }

    /// Whether items of this type are matched by key in a drawing `for` loop.
    fn has_for_key(&self, ty: &Type) -> bool {
        match ty {
            Type::Int | Type::Num | Type::Text => true,
            Type::Named(id, _) => matches!(
                self.app.decls[*id].kind,
                DeclKind::Record { key: Some(_), .. }
            ),
            _ => false,
        }
    }

    /// Runs the body of one loop iteration, wrapped in `draw.item` .. `draw.end` when keyed.
    fn looped_item(
        &mut self,
        body: &'t Block,
        next: BlockId,
        done: BlockId,
        key: Option<Vec<Slot>>,
    ) {
        let Some(key) = key else {
            self.looped(body, next, done);
            self.jump(next);
            return;
        };
        self.tell("draw.item", key, vec![]);
        let next_item = self.block();
        let break_item = self.block();
        let broke = self.looped(body, next_item, break_item);
        self.jump(next_item);
        self.begin(next_item);
        self.tell("draw.end", vec![], vec![]);
        self.jump(next);
        if broke {
            self.begin(break_item);
            self.tell("draw.end", vec![], vec![]);
            self.jump(done);
        }
    }

    fn numbers(&mut self, name: Option<LocalId>, at: Slot) {
        if let Some(local) = name {
            self.f.taken.insert(at);
            self.f.code.slots.insert(local, vec![at]);
        }
    }

    /// Counts from one number up to another one. `start` begins each round and gives the rest of it and an optional key.
    fn count(
        &mut self,
        from: Slot,
        to: Slot,
        start: impl FnOnce(&mut Self, Slot) -> (&'t Block, Option<Vec<Slot>>),
    ) {
        let int = self.raw(Raw::Int);
        let at = self.fresh(What::Copy, int, vec![from]);
        self.f.taken.insert(at);
        let (again, next, done) = (self.block(), self.block(), self.block());
        let test = self.act(Op::LtI, Raw::Bool, &[at, to]);
        self.end(End::If {
            test,
            yes: again,
            no: done,
        });
        self.f.func.blocks[again].again = true;
        self.begin(again);
        let (body, key) = start(self, at);
        self.looped_item(body, next, done, key);
        self.begin(next);
        self.end(End::Loop {
            at,
            to,
            again,
            done,
        });
        self.begin(done);
    }

    fn count_down(
        &mut self,
        from: Slot,
        to: Slot,
        name: Option<LocalId>,
        body: &'t Block,
        draws: bool,
    ) {
        let int = self.raw(Raw::Int);
        let to = self.fixed(vec![to])[0];
        let at = self.fresh(What::Copy, int, vec![from]);
        self.f.taken.insert(at);
        if draws {
            let site = self.own_site("loop");
            self.tell("draw.loop", vec![site], vec![]);
        }
        let (head, start, done) = (self.block(), self.block(), self.block());
        self.jump(head);
        self.f.func.blocks[head].again = true;
        self.begin(head);
        let test = self.act(Op::LtI, Raw::Bool, &[to, at]);
        self.end(End::If {
            test,
            yes: start,
            no: done,
        });
        self.begin(start);
        let one = self.int(1);
        self.step(What::Do(Op::SubI), Some(at), vec![at, one]);
        self.numbers(name, at);
        self.looped_item(body, head, done, draws.then(|| vec![at]));
        self.begin(done);
        if draws {
            self.tell("draw.end", vec![], vec![]);
        }
    }

    fn for_list(
        &mut self,
        all: Slot,
        of: &Type,
        [item, place]: [Option<LocalId>; 2],
        body: &'t Block,
        draws: bool,
    ) {
        if let Some(item) = item
            && self.at_once(all, item, body)
        {
            return;
        }
        let keyed = draws && self.has_for_key(of);
        if keyed {
            let site = self.own_site("loop");
            self.tell("draw.loop", vec![site], vec![]);
        }
        let at = self.int(-1);
        self.f.taken.insert(at);
        let ty = self.item(of);
        let value = self.slot(ty);
        let (again, next, done) = (self.block(), self.block(), self.block());
        self.end(End::Enter { next, again });
        self.f.func.blocks[again].again = true;
        self.begin(again);
        let key = keyed.then(|| match of {
            Type::Int | Type::Num | Type::Text => self.all_slots(value, of),
            _ => self.key_of(value, of),
        });
        if let Some(local) = item {
            let value = self.all_slots(value, of);
            self.bind(local, value);
        }
        self.numbers(place, at);
        self.looped_item(body, next, done, key);
        self.begin(next);
        self.end(End::Each {
            of: all,
            at,
            value,
            again,
            done,
        });
        self.begin(done);
        if keyed {
            self.tell("draw.end", vec![], vec![]);
        }
    }

    /// A whole loop that one instruction does: `for x in xs { all.push(x) }` and `for x in xs { sum += x.field }`.
    fn at_once(&mut self, all: Slot, item: LocalId, body: &'t Block) -> bool {
        let ([statement], None) = (&*body.statements, &body.value) else {
            return false;
        };
        let var = |of: &Expr| match of.kind {
            ExprKind::Local(local) if self.f.code.locals[local].kind == LocalKind::Var => {
                match self.f.code.slots.get(&local).map(Vec::as_slice) {
                    Some(&[slot]) => Some(slot),
                    _ => None,
                }
            }
            _ => None,
        };
        let is_item = |of: &Expr| matches!(of.kind, ExprKind::Local(local) if local == item);
        match &statement.kind {
            StmtKind::Expr {
                value:
                    Expr {
                        kind: ExprKind::Call(call),
                        ..
                    },
                handler: None,
            } => {
                let (Target::Decl(id), [Some(to), Some(value)]) = (&call.to, &*call.inputs) else {
                    return false;
                };
                let Some(to) = var(to).filter(|_| self.is_language(*id, "push") && is_item(value))
                else {
                    return false;
                };
                // The items of the other list may be kept in another way.
                if self.f.func.slots[to] != self.f.func.slots[all] {
                    return false;
                }
                self.f.place.span = statement.span;
                self.step(What::Change(Op::Append), Some(to), vec![to, all]);
                true
            }
            StmtKind::Set {
                to,
                with: Some(Binary::Add),
                value,
                handler: None,
            } => {
                let Some(to) = var(to) else { return false };
                // Only what starts with zero gives the same as adding one by one.
                let steps = &self.f.func.blocks[self.f.now].steps;
                let set = steps.iter().rposition(|step| step.out.contains(&to));
                let zero = set.is_some_and(|at| match steps[at].what {
                    What::Int(value) => value == 0,
                    What::Num(value) => value.to_bits() == 0,
                    _ => false,
                });
                let Some(field) = self.one_field(value, item).filter(|_| zero) else {
                    return false;
                };
                if field.1 != self.f.func.slots[to] {
                    return false;
                }
                self.f.place.span = statement.span;
                self.step(What::Sum(field.0), Some(to), vec![all]);
                true
            }
            _ => false,
        }
    }

    /// The field and its type of the module, when the value is one plain number of the record in this local.
    pub(super) fn one_field(&mut self, value: &'t Expr, item: LocalId) -> Option<(u16, u16)> {
        let ExprKind::Field(of, field) = &value.kind else {
            return None;
        };
        let ExprKind::Local(local) = of.kind else {
            return None;
        };
        let ty = self.ty(&of.ty);
        let Type::Named(id, types) = &ty else {
            return None;
        };
        if local != item || !matches!(self.app.decls[*id].kind, DeclKind::Record { .. }) {
            return None;
        }
        let row = self.types.row(*id, types);
        self.report_type();
        let (ty, places) = &row.fields[*field];
        let types = self.slots(ty);
        match (&**places, &*types) {
            (&[place], &[ty]) if matches!(self.types.raw[usize::from(ty)], Raw::Int | Raw::Num) => {
                Some((place, ty))
            }
            _ => None,
        }
    }

    fn for_map(
        &mut self,
        all: Slot,
        key: &Type,
        of: &Type,
        [name, value]: [Option<LocalId>; 2],
        body: &'t Block,
        draws: bool,
    ) {
        let keyed = draws && self.has_for_key(key);
        if keyed {
            let site = self.own_site("loop");
            self.tell("draw.loop", vec![site], vec![]);
        }
        let start = self.int(0);
        let len = self.act(Op::LenM, Raw::Int, &[all]);
        self.count(start, len, |lower, at| {
            let ty = lower.slots(key)[0];
            let one = lower.fresh(What::Do(Op::KeyM), ty, vec![all, at]);
            if let Some(local) = value {
                let found = lower.find(Op::TryM, all, one, of, |lower| {
                    lower.stop("A key of a map had no value");
                });
                lower.bind(local, found);
            }
            let item_key = keyed.then(|| lower.key_slots(one, key));
            if let Some(local) = name {
                let slots = lower.key_slots(one, key);
                lower.bind(local, slots);
            }
            (body, item_key)
        });
        if keyed {
            self.tell("draw.end", vec![], vec![]);
        }
    }

    /// The item at a place of a list or for a key of a map. `missing` has to end the block when there is none.
    pub(super) fn find(
        &mut self,
        op: Op,
        of: Slot,
        at: Slot,
        ty: &Type,
        missing: impl FnOnce(&mut Self),
    ) -> Vec<Slot> {
        let item = self.item(ty);
        let value = self.slot(item);
        let (there, not) = (self.block(), self.block());
        self.end(End::Find {
            op,
            of,
            at,
            value,
            there,
            missing: not,
        });
        self.begin(not);
        missing(self);
        self.begin(there);
        self.all_slots(value, ty)
    }

    // Failing.

    /// The value in a `T!` or a `T?`, after its `else` took care of the rest.
    pub(super) fn handled(&mut self, value: &'t Expr, handler: &'t Handler) -> (Vec<Slot>, Type) {
        let ty = self.ty(&value.ty);
        let slots = self.expr(value);
        match &ty {
            Type::OrError(of, kind) => {
                let (failed, error, value) = self.parts(slots, *kind);
                self.unless(failed, error, *kind, handler);
                (value, (**of).clone())
            }
            Type::Maybe(of) => {
                let (there, missing) = (self.block(), self.block());
                let value = self.is_there(&slots, &ty, there, missing);
                self.begin(missing);
                if let HandlerKind::Block { body, .. } = &handler.kind {
                    self.statements(body);
                }
                // The block always leaves.
                self.stop("An `else` went on without a value");
                self.begin(there);
                (value, (**of).clone())
            }
            _ => (slots, ty),
        }
    }

    /// Runs the `else` when it failed, and then never goes on.
    fn unless(&mut self, failed: Slot, error: Vec<Slot>, kind: Id, handler: &'t Handler) {
        let (yes, no) = (self.block(), self.block());
        self.end(End::If {
            test: failed,
            yes,
            no,
        });
        self.begin(yes);
        self.failed(error, kind, handler);
        self.begin(no);
    }

    /// The `else` itself, which never goes on.
    fn failed(&mut self, error: Vec<Slot>, kind: Id, handler: &'t Handler) {
        match &handler.kind {
            HandlerKind::Fail(pass) => self.fail_with(error, kind, *pass, None, handler.span),
            HandlerKind::Undo(pass) => {
                self.f.place.span = handler.span;
                self.step(What::Undo, None, vec![]);
                // Others wait for a `single fn`, so they get the error. Anything else is over with the whole event.
                match pass {
                    Some(pass) if self.f.single => {
                        // The engine ran each `always` when it took all back.
                        let always = std::mem::take(&mut self.f.always);
                        self.fail_with(error, kind, *pass, None, handler.span);
                        self.f.always = always;
                    }
                    _ => self.end(End::Quit),
                }
            }
            HandlerKind::Block { error: name, body } => {
                if let Some(local) = name {
                    self.bind(*local, error);
                }
                self.statements(body);
            }
        }
        self.stop("An `else` went on without a value");
    }

    /// Parts that can't pause run one after the other, because a first value may have some too, and that can't pause. It gives the same
    /// as all at once: each has its inputs before the first one begins, and the first that fails is the last.
    fn together(&mut self, locals: &'t [LocalId], calls: &'t [Expr], handler: &'t Handler) {
        let mut pauses = false;
        for call in calls {
            each_expr(Part::Expr(call), &mut |value| {
                pauses |= matches!(&value.kind, ExprKind::Call(call) if call.does.pauses);
            });
        }
        let parts = self.prepared(calls);
        let types: Vec<Type> = parts.iter().map(|it| it.2.clone()).collect();
        let (mut later, mut given) = (vec![].into_iter(), vec![].into_iter());
        if pauses {
            given = self.parts_at_once(parts).into_iter();
        } else {
            later = parts.into_iter();
        }
        let mut kinds = vec![];
        for call in calls {
            if let Type::OrError(_, kind) = self.ty(&call.ty) {
                kinds.push(kind);
            }
        }
        let same = kinds.windows(2).all(|two| two[0] == two[1]);
        // The error has one name for all calls, so what handles it is there only once.
        let mut error = None;
        let (bad, done) = (self.block(), self.block());
        let mut values = vec![];
        for (call, ty) in calls.iter().zip(types) {
            let slots = match later.next() {
                Some((func, from, _)) => self.call_function(func, from, &ty),
                None => given.next().unwrap_or_default(),
            };
            let Type::OrError(_, kind) = &ty else {
                return self.own_mistake(call.span, "a part of `together` that can't fail");
            };
            let kind = *kind;
            let to = if same { kind } else { self.types.error };
            let into = match &error {
                Some(slots) => Vec::clone(slots),
                None => self.new_slots(&Type::named(to, &[])),
            };
            error = Some(into.clone());
            let (failed, why, value) = self.parts(slots, kind);
            let (yes, no) = (self.block(), self.block());
            self.end(End::If {
                test: failed,
                yes,
                no,
            });
            self.begin(yes);
            let pass = if same { Pass::Same } else { Pass::Plain };
            let why = self.passed(why, kind, to, pass);
            self.copy_all(&why, &into);
            self.jump(bad);
            self.begin(no);
            values.push(value);
        }
        self.jump(done);
        self.begin(bad);
        let to = match kinds.first() {
            Some(kind) if same => *kind,
            _ => self.types.error,
        };
        self.failed(error.unwrap_or_default(), to, handler);
        self.begin(done);
        for (local, value) in locals.iter().zip(values) {
            self.bind(*local, value);
        }
    }

    /// `fail(why)` and `else fail`: ends the function with an error.
    pub(super) fn fail_with(
        &mut self,
        error: Vec<Slot>,
        kind: Id,
        pass: Pass,
        message: Option<Slot>,
        span: Span,
    ) {
        let place = self.f.place;
        let (to, of) = match &self.f.result {
            Type::OrError(of, to) => (*to, (**of).clone()),
            // A test takes every error.
            _ if self.f.test.is_some() => (self.types.error, Type::Nil),
            _ => return self.own_mistake(span, "an error that nobody takes"),
        };
        let mut slots = self.passed(error, kind, to, pass);
        if let Some(message) = message {
            slots = self.with_message(slots, to, message);
        }
        self.f.place.span = span;
        if self.f.test.is_some() {
            let text = self.message(slots, to);
            self.failed_test(CheckKind::Error(0), &[text]);
        } else {
            let mut all = vec![self.bool(true)];
            all.extend(slots);
            all.extend(self.zeros(&of));
            self.give(all);
        }
        self.f.place = place;
    }

    // Tests.

    /// The test, or the `earlier { }` with this number. All give the same report.
    pub(super) fn test(&mut self, decl: Id, body: &'t Body, part: usize) {
        if !self.reports.contains_key(&decl) {
            let record = self.types.new_record();
            let number = self.raw(Raw::Int);
            let report = Report {
                record,
                shared: Shared {
                    slots: vec![number],
                },
                checks: vec![],
            };
            self.reports.insert(decl, report);
        }
        let record = self.reports[&decl].record;
        self.f.test = Some(decl);
        let ty = self.raw(Raw::Record(record));
        self.f.func.results = vec![self.raw(Raw::Opt(ty))];
        let earlier: Vec<&Block> = (body.earlier(self.names["earlier"][0]))
            .map(|it| it.1)
            .collect();
        if part > 0 {
            return self.body(earlier[part - 1]);
        }
        // A test can't run when one of these can't.
        for part in 1..=earlier.len() {
            let earlier = self.function(Key::Test(decl, part));
            self.f.func.with.push(earlier);
        }
        self.body(&body.block);
    }

    /// Only for `drip sim`: lowers leading pure `let`s and `answer(..)` calls so a restarted VM keeps the test's effect answers.
    pub(super) fn sim_setup_body(&mut self, _decl: Id, body: &'t Body) {
        self.gives(&Type::Nil);
        for stmt in &body.block.statements {
            match &stmt.kind {
                StmtKind::Let {
                    local,
                    value,
                    handler: None,
                } if is_pure_setup(value) => {
                    let ty = self.ty(&value.ty);
                    let slots = self.expr_as(value, &ty);
                    self.bind(*local, slots);
                }
                StmtKind::Expr {
                    value,
                    handler: None,
                } => match &value.kind {
                    ExprKind::Call(call) if matches!(call.to, Target::Answer) => {
                        self.answer_with(call, value.span);
                    }
                    ExprKind::Call(call) if matches!(call.to, Target::Decl(id) if self.is_language(id, "earlier")) =>
                        {}
                    _ => break,
                },
                _ => break,
            }
        }
        self.ask(crate::GAVE.into(), vec![], &Type::Nil);
        self.give(vec![]);
    }

    fn zeros_of_test(&mut self) -> Slot {
        let ty = self.f.func.results[0];
        self.fresh(What::Do(Op::Nil), ty, vec![])
    }

    fn report(&mut self) -> Option<&mut Report> {
        self.reports.get_mut(&self.f.test?)
    }

    /// Ends the test with a report: which check it was, and these values.
    pub(super) fn failed_test(&mut self, kind: CheckKind, values: &[Slot]) {
        let types: Vec<u16> = values.iter().map(|&it| self.f.func.slots[it]).collect();
        let mut places = vec![];
        if let Some(report) = self.report() {
            places = report.shared.place(&types, &mut vec![0]);
        }
        let kind = match kind {
            CheckKind::Error(_) => CheckKind::Error(places[0]),
            CheckKind::Halves(mut halves) => {
                let mut left = places.iter().copied();
                for half in &mut halves {
                    match &mut half.of {
                        Of::Nothing => {}
                        Of::Sides(sides) => {
                            for (ty, places) in sides {
                                *places = left.by_ref().take(self.shown_slots(ty)).collect();
                            }
                        }
                        Of::Shows(place) => *place = left.next().unwrap_or(0),
                    }
                }
                CheckKind::Halves(halves)
            }
        };
        let place = self.f.place;
        let Some(report) = self.report() else {
            return;
        };
        report.checks.push(Check { place, kind });
        let (number, record) = (report.checks.len() as i64 - 1, report.record);
        let mut fields = vec![0];
        fields.extend(&places);
        let mut from = vec![self.int(number)];
        from.extend(values);
        let ty = self.raw(Raw::Record(record));
        let one = self.fresh(What::New(fields), ty, from);
        let ty = self.f.func.results[0];
        let some = self.fresh(What::Do(Op::Some), ty, vec![one]);
        self.end(End::Give(vec![some]));
    }

    /// How many slots of a value a report has: none of a private one.
    pub(super) fn shown_slots(&mut self, ty: &Type) -> usize {
        if matches!(ty, Type::Private(_)) {
            return 0;
        }
        let ty = self.types.stored(ty);
        self.slots(&ty).len()
    }
}

pub(super) fn is_nil(value: &Expr) -> bool {
    matches!(value.kind, ExprKind::Nil)
}

/// Whether this block draws any screen part, view, `on`, or `look` (not counting nested closures such as `canvas` or `tap`).
fn draws_views(block: &Block) -> bool {
    fn walk_part(part: Part<'_>, found: &mut bool) {
        if *found {
            return;
        }
        match part {
            Part::Expr(expr) => {
                if expr.ty == Type::View {
                    *found = true;
                    return;
                }
                if matches!(expr.kind, ExprKind::Small { .. }) {
                    return;
                }
                in_expr(expr, &mut |sub| walk_part(sub, found));
            }
            Part::Block(block) => {
                for stmt in &block.statements {
                    if matches!(stmt.kind, StmtKind::On { .. } | StmtKind::Look(_)) {
                        *found = true;
                        return;
                    }
                    in_statement(stmt, &mut |sub| walk_part(sub, found));
                    if *found {
                        return;
                    }
                }
                if let Some(value) = &block.value {
                    walk_part(Part::Expr(value), found);
                }
            }
        }
    }
    let mut found = false;
    walk_part(Part::Block(block), &mut found);
    found
}

fn is_pure_setup(value: &Expr) -> bool {
    let mut pure = true;
    each_expr(Part::Expr(value), &mut |expr| {
        if let ExprKind::Call(call) = &expr.kind
            && (call.does.pauses || call.does.changes)
        {
            pure = false;
        }
    });
    pure
}
