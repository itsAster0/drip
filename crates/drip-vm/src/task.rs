//! Tasks, and the calls of the engine. `drip_code::border` says what each of them does.

use crate::heap::Kind;
use crate::load::load;
use crate::run::{Halt, MOST_CALLS, go};
use crate::value::Records;
use crate::world::{Key, Scope, Spot, StateAt, Version, frames, way_back};
use crate::{Failure, Slot, Vm};
use drip_code::border::{APP, Cell, Code, Engine, Interpreter, Kept, Rest, Row as Place, Value};
use drip_code::fits;
use drip_code::views::Held;
use drip_code::{Bug, Checked, Ins, Op, Type};

/// What it costs to begin or go on, in steps. Without it, an event that only starts tasks would take minutes to use up its steps.
const RUN: u64 = 1_000;

/// How many bugs wait for `Vm::failures`.
const FAILURES: usize = 32;

/// Where the registers of the first function are in a stack. Before them is room for 8 results, which is the most.
pub const FIRST: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wait {
    /// It can run.
    Nothing,
    Answer,
    Run,
    Parts,
    /// For the scope that it opens, with the number of its key.
    Scope(u64),
    /// Its results are right before place `FIRST`.
    Done,
    /// It ended without results.
    Over,
}

pub struct Task {
    pub number: u64,
    pub version: u64,
    /// The first function.
    pub func: usize,
    /// Registers of all running functions, which lie on each other. The one before those of each function has the place of
    /// its `Call`.
    pub stack: Vec<u64>,
    /// The place in `Version::code` of the instruction that comes next, or that it waits at.
    pub at: usize,
    /// The first register of the last function.
    pub base: usize,
    /// Calls, steps and copies that are left until the next pause.
    pub calls: u64,
    pub steps: u64,
    pub copies: u64,
    /// See `Heap::epoch`.
    pub epoch: u32,
    /// It gives something its first value, so it may do nothing. See "What a function may do" in the contract.
    pub quiet: bool,
    pub wait: Wait,
    /// The inputs that it began with, for `Interpreter::same`. Nothing when that can't compare them.
    pub began: Vec<Slot>,
}

impl Task {
    pub fn results(&self, count: usize) -> &[u64] {
        &self.stack[FIRST - count..FIRST]
    }
}

/// The registers of an instruction that asks the engine.
struct Row {
    ins: Ins,
    /// The places in the stack of the first result and the first input.
    results: usize,
    inputs: usize,
    /// Their types, by the numbers of all versions.
    gives: Vec<u16>,
    takes: Vec<u16>,
}

impl Vm {
    /// A task that starts with this function. Its inputs still have to be put in its stack, and then `ready` called.
    pub(crate) fn new_task(&mut self, number: u64, version: usize, func: usize) -> Task {
        let of = &self.world.versions[version];
        let mut task = self.spare.pop().unwrap_or_else(|| Task {
            number,
            version: 0,
            func,
            stack: Vec::new(),
            at: 0,
            base: FIRST,
            calls: 0,
            steps: 0,
            copies: 0,
            epoch: 0,
            quiet: false,
            wait: Wait::Nothing,
            began: Vec::new(),
        });
        if task.stack.len() < of.stack.max(FIRST) {
            // Memory that is zero from the start costs nothing until it's used.
            task.stack = vec![0; of.stack.max(FIRST)];
        }
        task.number = number;
        task.version = of.number;
        task.func = func;
        task.quiet = false;
        task.at = of.funcs[func].start as usize;
        task.base = FIRST;
        task.stack[FIRST - 1] = way_back(0, 0);
        task.calls = u64::from(self.limits.depth.saturating_sub(1)).min(MOST_CALLS);
        task.wait = Wait::Nothing;
        self.new_part(&mut task);
        task
    }

    /// The task starts, or is at a pause.
    fn new_part(&mut self, task: &mut Task) {
        task.steps = self.limits.steps;
        task.copies = self.limits.copies;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        task.epoch = self.epoch;
    }

    fn spot(&self, task: &mut Task) -> Spot {
        Spot {
            version: self.world.version(task.version),
            stack: task.stack.as_mut_ptr(),
            at: task.at,
            base: task.base,
        }
    }

    pub(crate) fn recycle(&mut self, mut task: Task) {
        task.began.clear();
        self.spare.push(task);
    }

    fn take(&mut self, number: u64) -> Task {
        let at = self.world.tasks.iter().position(|it| it.number == number);
        self.world.tasks.swap_remove(at.expect("no such task"))
    }

    /// The task has its inputs, or what it waited for, and can run.
    fn ready(&mut self, mut task: Task) {
        task.wait = Wait::Nothing;
        let spot = self.spot(&mut task);
        // SAFETY: the task stands between two instructions, as `go` or `new_task` left it.
        unsafe { self.world.learn(spot) };
        self.world.tasks.push(task);
    }

    /// Runs a task that isn't in `World::tasks`. What it made for the event is still there when it's `Done`. `used` is as in
    /// `Interpreter::run`.
    pub(crate) fn resume(
        &mut self,
        task: &mut Task,
        used: &mut u64,
        engine: &mut impl Engine,
    ) -> Rest {
        loop {
            if let Some(rest) = self.resume_some(task, self.piece, used, engine) {
                return rest;
            }
        }
    }

    /// The same, but after about `most` steps the task comes to rest between two instructions and it gives nothing. Then this goes on with it.
    fn resume_some(
        &mut self,
        task: &mut Task,
        mut most: u64,
        used: &mut u64,
        engine: &mut impl Engine,
    ) -> Option<Rest> {
        if self.limits.depth == 0 {
            let failure = Failure {
                bug: Bug::Depth,
                places: Vec::new(),
            };
            self.failed(task.version, failure);
            task.wait = Wait::Over;
            return Some(Rest::Bug);
        }
        let all = task.steps.min(self.limits.steps.saturating_sub(*used));
        let copies = task.copies;
        // Copying counts as for `Append`.
        let took = |task: &Task| all - task.steps + (copies - task.copies) / 64;
        let halt = loop {
            let steps = all.min(most);
            task.steps = steps;
            let halt = self.go(task, engine);
            task.steps += all - steps;
            if !matches!(halt, Halt::Bug(Bug::Time)) || steps == all {
                break halt;
            }
            if task.steps < all {
                // An instruction without steps hasn't begun yet, so the task stands between two, as at a pause.
                if let Err(bug) = self.leave(task, engine) {
                    break Halt::Bug(bug);
                }
                // Copies count at the end, and those of earlier pieces never. Only the tasks after this one would notice.
                *used = used.saturating_add(all - task.steps);
                return None;
            }
            // One instruction needs more than that, such as sorting a long list.
            most = most.saturating_mul(2);
        };
        *used = used.saturating_add(took(task) + RUN);
        let rest = match halt {
            Halt::Done => {
                task.wait = Wait::Done;
                Ok(Rest::Done)
            }
            Halt::Gone => Ok(Rest::Stopped),
            Halt::Asks => self.ask(task, engine),
            Halt::Bug(bug) => Err(bug),
        };
        let rest = rest.unwrap_or_else(|bug| {
            let failure = self.failure_at(task, bug);
            self.failed(task.version, failure);
            Rest::Bug
        });
        if matches!(rest, Rest::Stopped | Rest::Bug) {
            task.wait = Wait::Over;
        }
        Some(rest)
    }

    fn go(&mut self, task: &mut Task, engine: &mut impl Engine) -> Halt {
        // SAFETY: `new_task` made the stack long enough. The inputs are good because `begin` or `Vm::run` tested them, or they come
        // from registers of the same types. The same goes for each answer. All other registers that are set were so when the
        // task came to rest, and cleanup started from them since then.
        #[cfg(not(feature = "profile"))]
        unsafe {
            go::<_, false>(
                &mut self.heap,
                &mut self.world,
                task,
                engine,
                #[cfg(feature = "slow")]
                &mut self.slow,
            )
        }
        #[cfg(feature = "profile")]
        {
            let each = crate::profile::each();
            crate::profile::enter();
            // SAFETY: as above.
            let halt = unsafe {
                if each {
                    go::<_, true>(
                        &mut self.heap,
                        &mut self.world,
                        task,
                        engine,
                        #[cfg(feature = "slow")]
                        &mut self.slow,
                    )
                } else {
                    go::<_, false>(
                        &mut self.heap,
                        &mut self.world,
                        task,
                        engine,
                        #[cfg(feature = "slow")]
                        &mut self.slow,
                    )
                }
            };
            crate::profile::leave();
            halt
        }
    }

    fn failed(&mut self, version: u64, failure: Failure) {
        // An app that never asks for them shouldn't fill its memory with them.
        if self.failures.len() == FAILURES {
            self.failures.remove(0);
        }
        self.failures.push((version, failure));
    }

    fn failure_at(&self, task: &mut Task, bug: Bug) -> Failure {
        let spot = self.spot(task);
        let version = &self.world.versions[spot.version];
        // SAFETY: `go` left the place of the task in it.
        let frames = unsafe { frames(spot) }.take(Failure::MOST);
        Failure {
            bug,
            places: frames.map(|(_, at, _)| version.place(at)).collect(),
        }
    }

    fn row(&self, task: &Task) -> Row {
        let version = &self.world.versions[self.world.version(task.version)];
        let place = version.place(task.at);
        let func = &version.module.funcs[place.func];
        let ins = func.code[place.at];
        let row = version.module.row(ins).expect("it asks for something");
        let first = ins.row().expect("it asks for something");
        let types = |first: usize, len: usize| {
            let regs = func.regs[first..][..len].iter();
            regs.map(|&ty| version.types[usize::from(ty)]).collect()
        };
        let inputs = first + row.before_inputs();
        Row {
            ins,
            results: task.base + first,
            inputs: task.base + inputs,
            // The check wants the registers to have just the types of the row.
            gives: types(first, row.results.len()),
            takes: types(inputs, row.inputs.len()),
        }
    }

    /// What the task still uses moves out of the arena, because something else runs before it goes on.
    fn leave(&mut self, task: &mut Task, engine: &impl Engine) -> Result<(), Bug> {
        #[cfg(feature = "slow")]
        let start = if self.slow.active {
            crate::slow::cpu_ns()
        } else {
            0
        };
        let spot = self.spot(task);
        // SAFETY: `go` left the place of the task in it, so `World::roots` and `World::kept` give all that is used.
        let result = unsafe {
            self.world.learn(spot);
            let kept = self.world.kept(engine);
            self.heap.clean(self.world.roots(spot), &kept, true)
        };
        #[cfg(feature = "slow")]
        self.slow.record_gc(start);
        result
    }

    /// Does the instruction that the task stands at, as far as that needs no engine. With a bug, nothing has changed.
    fn ask(&mut self, task: &mut Task, engine: &impl Engine) -> Result<Rest, Bug> {
        let version = &self.world.versions[self.world.version(task.version)];
        let place = version.place(task.at);
        let ins = version.module.funcs[place.func].code[place.at];
        let k = ins.k as usize;
        match ins.op {
            Op::Quit => return Ok(Rest::Stopped),
            Op::Close => {
                let scope = task.stack[task.base + usize::from(ins.a)];
                if !self.world.is_open(scope) {
                    return Ok(Rest::Stopped);
                }
                self.leave(task, engine)?;
                task.at += 1;
                return Ok(Rest::Close { scope });
            }
            Op::Undo => {
                // This has to work, so it doesn't look at the limit.
                #[cfg(feature = "slow")]
                let start = if self.slow.active {
                    crate::slow::cpu_ns()
                } else {
                    0
                };
                let spot = self.spot(task);
                // SAFETY: as in `leave`.
                let result = unsafe {
                    self.world.learn(spot);
                    self.heap.empty_arena(self.world.roots(spot))
                };
                #[cfg(feature = "slow")]
                self.slow.record_gc(start);
                result?;
                task.at += 1;
                return Ok(Rest::Undo);
            }
            _ => {}
        }
        let version = version.number;
        let row = self.row(task);
        let first = task.stack.get(row.inputs).copied();
        // An `Open`, a `Forget` or a `Single` in a scope that is gone.
        let of = &self.world.versions[self.world.version(version)];
        let inside = match ins.op {
            Op::Open | Op::Forget => of.module.scopes[k - 1].parent != 0,
            Op::Single => of.module.funcs[of.module.starts[k].func as usize].inside,
            _ => false,
        };
        let scope = if inside { first.unwrap_or(0) } else { APP };
        if !self.world.is_open(scope) {
            return Ok(Rest::Stopped);
        }
        let rest = match ins.op {
            Op::Ask => {
                let effect = of.effects[k];
                for (at, &ty) in row.takes.iter().enumerate() {
                    let value = task.stack[row.inputs + at];
                    self.heap
                        .measure(value, ty, Records::Copied, 0, &mut task.copies)?;
                }
                Rest::Ask { effect }
            }
            Op::Single => Rest::Single {
                start: of.starts[k],
                scope,
            },
            Op::Together => Rest::Together {
                parts: fits!(of.module.groups[k].len(), u32),
            },
            op => {
                let (parent, kind, key) = (scope, of.scopes[k].into(), 0);
                match op {
                    Op::Open => Rest::Open { parent, kind, key },
                    _ => Rest::Forget { parent, kind, key },
                }
            }
        };
        self.leave(task, engine)?;
        if let Rest::Open { parent, kind, .. } | Rest::Forget { parent, kind, .. } = rest {
            // The inputs may have moved, so it reads them only now.
            let from = usize::from(inside);
            let parts = (row.takes[from..].iter()).zip(&task.stack[row.inputs + from..]);
            let parts = parts.map(|(&ty, &value)| self.slot_of(ty, value)).collect();
            let key = self.key(fits!(kind, u16), parts);
            if ins.op == Op::Forget {
                task.at += 1;
                return Ok(Rest::Forget { parent, kind, key });
            }
            task.wait = Wait::Scope(key);
            return Ok(Rest::Open { parent, kind, key });
        }
        task.wait = match rest {
            Rest::Ask { .. } => Wait::Answer,
            Rest::Single { .. } => Wait::Run,
            _ => Wait::Parts,
        };
        self.new_part(task);
        Ok(rest)
    }

    fn slot_of(&self, ty: u16, value: u64) -> Slot {
        Slot {
            ty,
            kind: self.heap.kinds[usize::from(ty)],
            value,
        }
    }

    /// The number of this key. Equal ones have the same, as long as a scope is open with it or a task waits for one.
    fn key(&mut self, kind: u16, parts: Vec<Slot>) -> u64 {
        let same = |key: &&Key| key.kind == kind && self.same_slots(&key.parts, &parts);
        if let Some(key) = self.world.keys.iter().find(same) {
            return key.number;
        }
        self.world.last_key += 1;
        self.world.keys.push(Key {
            number: self.world.last_key,
            kind,
            parts,
        });
        self.world.last_key
    }

    fn same_slots(&self, left: &[Slot], right: &[Slot]) -> bool {
        let same = |(left, right): (&Slot, &Slot)| {
            left.ty == right.ty
                && if left.kind == Kind::Text {
                    self.heap.same_text(left.value, right.value)
                } else {
                    left.value == right.value
                }
        };
        left.len() == right.len() && left.iter().zip(right).all(same)
    }

    fn forget_keys(&mut self) {
        let world = &mut self.world;
        world.keys.retain(|key| {
            let mut scopes = world.scopes.values();
            let mut tasks = world.tasks.iter();
            scopes.any(|scope| scope.open && scope.key == key.number)
                || tasks.any(|task| task.wait == Wait::Scope(key.number))
        });
    }

    /// The results are there, so the task goes on after its instruction.
    fn goes_on(&mut self, mut task: Task) {
        task.at += 1;
        self.ready(task);
    }

    /// Copies registers with these types to another task, as its inputs. That one is now a second place for them.
    fn give(&mut self, from: &[u64], types: &[u16], to: &mut Task) {
        for (&value, &ty) in from.iter().zip(types) {
            self.heap
                .share(self.heap.kinds[usize::from(ty)].code(), value);
        }
        to.stack[FIRST..][..from.len()].copy_from_slice(from);
    }

    /// Keeps the inputs when all are of types that `Interpreter::same` compares.
    fn keep_inputs(&self, task: &mut Task, types: &[u16]) {
        let plain = |ty: &u16| {
            let ty = self.heap.types[usize::from(*ty)];
            matches!(
                ty,
                Type::Int | Type::Num | Type::Bool | Type::Text | Type::Scope(_)
            )
        };
        if types.iter().all(plain) {
            let inputs = types.iter().zip(&task.stack[FIRST..]);
            let inputs = inputs.map(|(&ty, &value)| self.slot_of(ty, value));
            task.began.extend(inputs);
        }
    }

    /// Gives states of this scope their first values, those of the newest version first, unless they have them already.
    /// A state whose first value has a bug stays zero. Gives how many of those there are, and stops at one when `all` is false.
    pub(crate) fn first_values(
        &mut self,
        scope: u64,
        all: bool,
        engine: &mut impl Engine,
    ) -> usize {
        let mut bugs = 0;
        for version in (0..self.world.versions.len()).rev() {
            for place in 0..self.world.versions[version].states.len() {
                let state = self.world.versions[version].states[place];
                let slot = state.slot as usize;
                let open = self.world.open_mut(scope).expect("it was just opened");
                if open.kind != state.kind || std::mem::replace(&mut open.there[slot], true) {
                    continue;
                }
                if self.world.versions[version].module.states[place]
                    .saved
                    .is_some()
                    && let Some(values) = engine.saved(scope, state.first)
                    && self.restore(scope, state, values)
                {
                    continue;
                }
                let (task, good) = self.run_alone(version, state.func, &[scope], engine);
                if self.heap.bounded {
                    // Each initializer and the export draw from the same call budget.
                    self.limits.steps = task.steps;
                    self.limits.copies = task.copies;
                }
                if good {
                    let count = usize::from(state.count);
                    let open = self.world.open_mut(scope).expect("nothing closed it");
                    let values = &mut open.values[slot..][..count];
                    for (to, &value) in values.iter_mut().zip(&task.stack[FIRST - count..]) {
                        let stored = self.heap.incoming(|heap| heap.store(to.kind, value));
                        if let Err(bug) = stored
                            && self.heap.bounded
                        {
                            self.failed(
                                task.version,
                                Failure {
                                    bug,
                                    places: Vec::new(),
                                },
                            );
                            return 1;
                        }
                        // On the phone a failed first value stays zero.
                        to.value = stored.unwrap_or(0);
                    }
                }
                self.end_event();
                self.recycle(task);
                bugs += usize::from(!good);
                if !good && !all {
                    return bugs;
                }
            }
        }
        bugs
    }

    /// Runs a function that takes these or nothing, and gives a value. Whether it ended well comes with it.
    fn run_alone(
        &mut self,
        version: usize,
        func: u32,
        inputs: &[u64],
        engine: &mut impl Engine,
    ) -> (Task, bool) {
        let mut task = self.new_task(0, version, func as usize);
        // Without inputs, nothing reads these registers before they are set.
        task.stack[FIRST..][..inputs.len()].copy_from_slice(inputs);
        // The task that opens this scope still has to know which records are its own.
        task.epoch = 0;
        task.quiet = true;
        let good = self.resume(&mut task, &mut 0, engine) == Rest::Done;
        (task, good)
    }

    /// Sets a state to what the phone kept, when it has the types.
    fn restore(&mut self, scope: u64, state: StateAt, kept: &Kept) -> bool {
        let slots = state.slot as usize..state.slot as usize + usize::from(state.count);
        let open = self.world.open(scope).expect("it was just opened");
        let types: Vec<u16> = open.values[slots.clone()].iter().map(|it| it.ty).collect();
        let Some(values) = self.kept(kept, &types) else {
            return false;
        };
        let open = self.world.open_mut(scope).expect("nothing closed it");
        for (to, value) in open.values[slots].iter_mut().zip(values) {
            let stored = self.heap.unlimited(|heap| heap.store(to.kind, value));
            to.value = stored.unwrap_or(0);
        }
        true
    }

    /// Nothing needs what the last run left in the arena.
    fn end_event(&mut self) {
        #[cfg(feature = "slow")]
        let start = if self.slow.active {
            crate::slow::cpu_ns()
        } else {
            0
        };
        // SAFETY: without roots nothing moves, and what lasts never leads to the arena.
        let done = unsafe { self.heap.empty_arena(std::iter::empty()) };
        #[cfg(feature = "slow")]
        self.slow.record_gc(start);
        done.expect("nothing had to move");
    }

    /// This task waits for a worker that had a bug, so it's a bug of the task too. The places in the worker come first, then those of the
    /// task. Both are in the same version.
    pub fn failed_beside(&mut self, task: u64, mut failure: Failure) {
        let task = self.world.task(task);
        let number = task.version;
        let version = &self.world.versions[self.world.version(number)];
        // SAFETY: the task stands where its last run left it.
        let frames = unsafe { frames(self.world.spot(task)) };
        let places = frames.map(|(_, at, _)| version.place(at));
        let left = Failure::MOST.saturating_sub(failure.places.len());
        failure.places.extend(places.take(left));
        self.failed(number, failure);
    }

    /// The bugs since the last call of this, each with the number of the version that its places are in. They stay when other tasks end
    /// well after them, because the engine runs all that can go on before the app hears of any of it. An answer of the wrong type
    /// isn't here, because no instruction is at fault.
    pub fn failures(&mut self) -> Vec<(u64, Failure)> {
        std::mem::take(&mut self.failures)
    }

    /// The last bug that `failures` would give.
    pub fn failure(&self) -> Option<(u64, &Failure)> {
        let (version, failure) = self.failures.last()?;
        Some((*version, failure))
    }
}

impl Interpreter for Vm {
    fn name(&mut self, text: &str) -> u32 {
        self.names.name(text)
    }

    fn text(&self, name: u32) -> &str {
        &self.names.texts[name as usize]
    }

    fn load(&mut self, version: u64, module: Checked) -> Code {
        load(self, version, module)
    }

    fn unload(&mut self, version: u64) {
        let used = self.world.tasks.iter().any(|task| task.version == version);
        assert!(!used, "a task still needs this version");
        let at = self.world.version(version);
        let gone = self.world.versions.remove(at);
        self.heap.unloaded(gone.text_bytes);
    }

    fn open(
        &mut self,
        scope: u64,
        parent: u64,
        kind: u32,
        key: u64,
        engine: &mut impl Engine,
    ) -> bool {
        assert!(
            scope != 0 && !self.world.scopes.contains_key(&scope),
            "the number of a scope is used again"
        );
        assert_eq!(scope == APP, kind == 0, "only the app has kind 0");
        let of = &self.world.kinds[kind as usize];
        if kind != 0 {
            let right = self.world.is_open(parent) && self.world.is_scope(parent, of.parent);
            assert!(right, "a scope is opened inside another kind than its own");
            let known = |it: &Key| it.number == key && u32::from(it.kind) == kind;
            let good = key == 0 && of.key.is_empty() || self.world.keys.iter().any(known);
            assert!(good, "an unknown key");
        }
        let new = Scope {
            kind: fits!(kind, u16),
            open: true,
            parent,
            key,
            values: of.values.clone(),
            there: vec![false; of.values.len()],
        };
        self.world.scopes.insert(scope, new);
        self.first_values(scope, false, engine) == 0
    }

    fn fill(&mut self, engine: &mut impl Engine) -> usize {
        let open = self.world.scopes.iter().filter(|(_, scope)| scope.open);
        let mut open: Vec<u64> = open.map(|(&scope, _)| scope).collect();
        open.sort_unstable();
        open.into_iter()
            .map(|scope| self.first_values(scope, true, engine))
            .sum()
    }

    fn close(&mut self, scope: u64) {
        let mut held = false;
        if let Some(scope) = self.world.open_mut(scope) {
            held = (scope.values.iter()).any(|slot| slot.kind != Kind::Plain && slot.value != 0);
            let kind = scope.kind;
            scope.open = false;
            scope.values = Vec::new();
            scope.there = Vec::new();
            // Those of rows come and go while a list scrolls. Cleanup would never end if each of them started it.
            held &= !self.world.kinds[usize::from(kind)].many;
        }
        self.forget_keys();
        if held {
            self.heap.start_clean();
        }
    }

    fn set(&mut self, cell: Cell, old: u64) {
        match cell {
            Cell::State { scope, value } => {
                let at = self.world.values[value as usize];
                let Some(open) = self.world.open(scope).filter(|it| it.kind == at.kind) else {
                    return;
                };
                let ty = open.values[at.slot as usize].ty;
                assert!(self.world.has(&self.heap, old, ty), "not what was there");
                let open = self.world.open_mut(scope).expect("it was just there");
                open.values[at.slot as usize].value = old;
            }
            Cell::Field { column, row } => {
                let column = column as usize;
                let (row, record) = (row as usize, usize::from(self.heap.record_of[column]));
                let there = self.heap.has_row(record, row as u64);
                let good = self
                    .world
                    .has(&self.heap, old, self.heap.field_types[column]);
                assert!(there && row != 0 && good, "not what was there");
                // It lasts already. But a cleanup that runs has to know that it's here again.
                let stored = self.heap.store_field(column, old);
                self.heap.columns[column][row] = stored.expect("nothing had to move");
            }
        }
    }

    fn forget(&mut self, scope: u64, first: u32) {
        let at = self.world.values[first as usize];
        let values = self.world.values[first as usize..].iter();
        let count = values.take_while(|value| value.first == at.first).count();
        if let Some(open) = self.world.open_mut(scope)
            && open.kind == at.kind
        {
            let slot = at.slot as usize;
            open.there[slot] = false;
            for value in &mut open.values[slot..][..count] {
                value.value = 0;
            }
        }
    }

    fn key_values(&self, key: u64) -> Vec<Value> {
        let key = self.world.keys.iter().find(|it| it.number == key);
        let parts = key.expect("an unknown key").parts.iter();
        parts
            .map(|part| self.heap.value(part.value, part.ty, Records::Copied))
            .collect()
    }

    fn state_values(&self, scope: u64, first: u32) -> Option<Vec<Value>> {
        let at = self.world.values[first as usize];
        let values = self.world.values[first as usize..].iter();
        let count = values.take_while(|value| value.first == at.first).count();
        let open = self.world.open(scope).filter(|it| it.kind == at.kind)?;
        let values = open.values[at.slot as usize..][..count].iter();
        self.look(values.map(|it| (it.value, it.ty)))
    }

    fn row_values(&self, row: Place) -> Option<Vec<Value>> {
        self.look(self.heap.fields(fits!(row.record, u16), row.row as usize))
    }

    fn record(&self, column: u32) -> u32 {
        self.heap.record_of[column as usize].into()
    }

    fn default_value(
        &mut self,
        version: u64,
        func: u32,
        engine: &mut impl Engine,
    ) -> Option<Vec<Value>> {
        let version = self.world.version(version);
        let (task, good) = self.run_alone(version, func, &[0], engine);
        let of = &self.world.versions[version];
        let results: Vec<u16> = of.results(func as usize).collect();
        let values = task.stack[FIRST - results.len()..].iter().zip(results);
        let values = values.map(|(&value, ty)| {
            self.heap
                .measure(value, ty, Records::Copied, 0, &mut u64::MAX.clone())
                .ok()?;
            Some(self.heap.value(value, ty, Records::Copied))
        });
        // After a bug there are no results to look at.
        let values = if good { values.collect() } else { None };
        self.end_event();
        self.recycle(task);
        values
    }

    fn turn(
        &mut self,
        version: u64,
        func: u32,
        old: &Kept,
        engine: &mut impl Engine,
    ) -> Option<Kept> {
        let version = self.world.version(version);
        let of = &self.world.versions[version];
        let code = &of.module.funcs[func as usize];
        let inputs = code.regs[..usize::from(code.inputs)].iter();
        let inputs: Vec<u16> = inputs.map(|&ty| of.types[usize::from(ty)]).collect();
        let results: Vec<u16> = of.results(func as usize).collect();
        let inputs = self.kept(old, &inputs)?;
        let (task, good) = self.run_alone(version, func, &inputs, engine);
        let values = task.stack[FIRST - results.len()..].iter();
        let values = values.copied().zip(results);
        // After a bug there are no results to look at.
        let new = if good { self.keep(values) } else { None };
        self.end_event();
        self.recycle(task);
        new
    }

    fn begin(
        &mut self,
        number: u64,
        version: u64,
        start: u32,
        scope: u64,
        inputs: Vec<Value>,
    ) -> bool {
        self.begin_with(number, version, start, scope, &[], inputs)
    }

    fn begin_single(&mut self, number: u64, caller: u64) {
        let caller = self.take(caller);
        assert_eq!(caller.wait, Wait::Run, "it doesn't wait for a run");
        let row = self.row(&caller);
        let version = self.world.version(caller.version);
        let func = self.world.versions[version].module.starts[row.ins.k as usize].func;
        let mut task = self.new_task(number, version, func as usize);
        let from = &caller.stack[row.inputs..][..row.takes.len()];
        self.give(from, &row.takes, &mut task);
        self.keep_inputs(&mut task, &row.takes);
        self.world.tasks.push(caller);
        self.ready(task);
    }

    fn begin_part(&mut self, number: u64, caller: u64, part: u32) {
        let caller = self.take(caller);
        assert_eq!(caller.wait, Wait::Parts, "it doesn't wait for parts");
        let row = self.row(&caller);
        let version = self.world.version(caller.version);
        let module = &self.world.versions[version].module;
        let group = &module.groups[row.ins.k as usize];
        let inputs = |func: u32| usize::from(module.funcs[func as usize].inputs);
        let (before, func) = (&group[..part as usize], group[part as usize]);
        let first = before.iter().map(|&func| inputs(func)).sum::<usize>();
        let count = inputs(func);
        let mut task = self.new_task(number, version, func as usize);
        let from = &caller.stack[row.inputs + first..][..count];
        self.give(from, &row.takes[first..], &mut task);
        self.world.tasks.push(caller);
        self.ready(task);
    }

    fn run(&mut self, task: u64, used: &mut u64, engine: &mut impl Engine) -> Rest {
        let rest = self.run_some(task, u64::MAX, used, engine);
        rest.expect("it had all of its steps")
    }

    fn inside(&self, task: u64) -> Vec<u64> {
        let task = self.world.task(task);
        if matches!(task.wait, Wait::Done | Wait::Over) {
            return Vec::new();
        }
        let version = &self.world.versions[self.world.version(task.version)];
        let mut scopes = Vec::new();
        // SAFETY: the task stands where its last run left it.
        for (base, at, _) in unsafe { frames(self.world.spot(task)) } {
            let scope = task.stack[base];
            if version.module.funcs[version.place(at).func].inside && !scopes.contains(&scope) {
                scopes.push(scope);
            }
        }
        scopes
    }

    fn free(&mut self, task: u64) {
        if self.world.tasks.iter().any(|it| it.number == task) {
            let task = self.take(task);
            self.recycle(task);
        }
    }

    fn asked(&self, task: u64) -> Vec<Value> {
        let task = self.world.task(task);
        assert_eq!(task.wait, Wait::Answer, "it doesn't wait for an effect");
        let row = self.row(task);
        let inputs = row.takes.iter().zip(&task.stack[row.inputs..]);
        inputs
            .map(|(&ty, &value)| self.heap.value(value, ty, Records::Copied))
            .collect()
    }

    fn asked_packed(&self, task: u64, limit: usize) -> Result<drip_code::pack::Packed, Bug> {
        let task = self.world.task(task);
        assert_eq!(task.wait, Wait::Answer, "it doesn't wait for an effect");
        let row = self.row(task);
        let values = &task.stack[row.inputs..][..row.takes.len()];
        self.pack_values(values, &row.takes, limit)
    }

    fn answer(&mut self, task: u64, results: Vec<Value>) -> bool {
        let waits = self.world.task(task);
        assert_eq!(waits.wait, Wait::Answer, "it doesn't wait for an effect");
        let row = self.row(waits);
        let Some(values) = self.values(results, &row.gives) else {
            return false;
        };
        let mut task = self.take(task);
        task.stack[row.results..][..values.len()].copy_from_slice(&values);
        self.goes_on(task);
        true
    }

    fn answer_packed(&mut self, task: u64, results: drip_code::pack::Packed) -> bool {
        let waits = self.world.task(task);
        assert_eq!(waits.wait, Wait::Answer, "it doesn't wait for an effect");
        let row = self.row(waits);
        let Some(values) = self.unpack_values(&results, &row.gives) else {
            return false;
        };
        let mut task = self.take(task);
        task.stack[row.results..][..values.len()].copy_from_slice(&values);
        self.goes_on(task);
        true
    }

    fn answer_held(&mut self, task: u64, held: Held) -> bool {
        let waits = self.world.task(task);
        assert_eq!(waits.wait, Wait::Answer, "it doesn't wait for an effect");
        let row = self.row(waits);
        // Another version can have another type for it.
        if row.gives != [held.ty] {
            return false;
        }
        // A value of the engine is good, because `held` gives it to cleanup. This finds a mistake there.
        let good = self.world.has(&self.heap, held.value, held.ty);
        assert!(good, "not a value that was kept");
        let mut task = self.take(task);
        (self.heap).share(self.heap.kinds[usize::from(held.ty)].code(), held.value);
        task.stack[row.results] = held.value;
        self.goes_on(task);
        true
    }

    fn opened(&mut self, task: u64, scope: u64) {
        let mut task = self.take(task);
        let row = self.row(&task);
        let right = matches!(task.wait, Wait::Scope(_))
            && self.world.has(&self.heap, scope, row.gives[0])
            && self.world.is_open(scope);
        assert!(right, "not the scope that it opens");
        task.stack[row.results] = scope;
        self.goes_on(task);
        self.forget_keys();
    }

    fn same(&self, run: u64, caller: u64) -> bool {
        let (run, caller) = (self.world.task(run), self.world.task(caller));
        assert_eq!(caller.wait, Wait::Run, "it doesn't wait for a run");
        let row = self.row(caller);
        let func = self.func(run).inputs;
        let inputs = row.takes.iter().zip(&caller.stack[row.inputs..]);
        let inputs: Vec<Slot> = inputs
            .map(|(&ty, &value)| self.slot_of(ty, value))
            .collect();
        usize::from(func) == run.began.len() && self.same_slots(&run.began, &inputs)
    }

    fn pass(&mut self, run: u64, caller: u64) {
        let mut caller = self.take(caller);
        assert_eq!(caller.wait, Wait::Run, "it doesn't wait for a run");
        let row = self.row(&caller);
        let results = self.results_of(run, &row.gives);
        for (&value, &ty) in results.iter().zip(&row.gives) {
            // Others may get them too.
            self.heap
                .share(self.heap.kinds[usize::from(ty)].code(), value);
        }
        caller.stack[row.results..][..results.len()].copy_from_slice(&results);
        self.goes_on(caller);
    }

    fn failed(&self, part: u64) -> bool {
        let part = self.world.task(part);
        assert_eq!(part.wait, Wait::Done, "the part isn't done");
        part.stack[FIRST - self.func(part).results.len()] != 0
    }

    fn join(&mut self, parts: &[Option<u64>], caller: u64) {
        let mut caller = self.take(caller);
        assert_eq!(caller.wait, Wait::Parts, "it doesn't wait for parts");
        let row = self.row(&caller);
        let module = &self.world.versions[self.world.version(caller.version)].module;
        let group = &module.groups[row.ins.k as usize];
        assert_eq!(group.len(), parts.len(), "another number of parts");
        let counts = group
            .iter()
            .map(|&func| module.funcs[func as usize].results.len());
        let counts: Vec<usize> = counts.collect();
        let mut first = 0;
        for (part, count) in parts.iter().zip(counts) {
            let types = &row.gives[first..][..count];
            let to = row.results + first;
            let to = &mut caller.stack[to..][..count];
            match part {
                None => to.fill(0),
                Some(part) => {
                    to.copy_from_slice(&self.results_of(*part, types));
                    // They belong to the caller now, which may change its lists in place.
                    self.world.task_mut(*part).wait = Wait::Over;
                }
            }
            first += count;
        }
        self.goes_on(caller);
    }

    fn clean(&mut self, work: usize, engine: &impl Engine) -> bool {
        // SAFETY: nothing runs, so `World::kept` gives all that is used.
        unsafe { self.heap.clean_between(&self.world.kept(engine), work) }
    }
}

impl Vm {
    /// Starts a worker task from a [`Packed`](drip_code::pack::Packed) block.
    pub(crate) fn begin_packed(
        &mut self,
        number: u64,
        version: u64,
        start: u32,
        inputs: &drip_code::pack::Packed,
    ) -> Result<(), Bug> {
        let at = self.world.version(version);
        let of = &self.world.versions[at];
        let Some(k) = of.starts.iter().position(|&name| name == start) else {
            return Err(Bug::Stop(0));
        };
        let func = of.module.starts[k].func as usize;
        let code = &of.module.funcs[func];
        if code.inside {
            return Err(Bug::Stop(0));
        }
        let types = code.regs[..usize::from(code.inputs)].iter();
        let types = types.map(|&ty| of.types[usize::from(ty)]);
        let mut room = std::mem::take(&mut self.types);
        room.clear();
        room.extend(types);
        let types = room;
        let values = self.unpack_inputs(inputs, &types)?;
        let mut task = self.new_task(number, at, func);
        task.stack[FIRST..][..values.len()].copy_from_slice(&values);
        self.keep_inputs(&mut task, &types);
        self.types = types;
        self.ready(task);
        Ok(())
    }

    /// [`Interpreter::run`] for about `most` steps. It gives nothing when the task isn't over by then, and can go on.
    pub(crate) fn run_some(
        &mut self,
        task: u64,
        most: u64,
        used: &mut u64,
        engine: &mut impl Engine,
    ) -> Option<Rest> {
        let mut task = self.take(task);
        assert_eq!(task.wait, Wait::Nothing, "the task can't go on yet");
        std::mem::swap(&mut self.world.began, &mut task.began);
        let rest = self.resume_some(&mut task, most, used, engine);
        std::mem::swap(&mut self.world.began, &mut task.began);
        let Some(mut rest) = rest else {
            self.world.tasks.push(task);
            return None;
        };
        if rest == Rest::Done {
            let version = &self.world.versions[self.world.version(task.version)];
            let results = &version.module.funcs[task.func].results;
            let first = FIRST - results.len();
            let kinds = (results.iter()).map(|&ty| version.type_kinds[usize::from(ty)]);
            let stack = task.stack.as_mut_ptr();
            // SAFETY: the results are good, right before place `FIRST`, and all that is still used of this task. They may go over
            // the limit, and then the next run cleans up.
            let moved = unsafe {
                let roots = kinds
                    .enumerate()
                    .map(|(at, kind)| (kind, stack.add(first + at)));
                self.heap.empty_arena(roots)
            };
            if let Err(bug) = moved {
                task.wait = Wait::Over;
                let failure = Failure {
                    bug,
                    places: Vec::new(),
                };
                self.failed(task.version, failure);
                rest = Rest::Bug;
            }
        }
        if matches!(rest, Rest::Stopped | Rest::Bug) {
            self.end_event();
        }
        if matches!(rest, Rest::Close { .. } | Rest::Forget { .. } | Rest::Undo) {
            self.ready(task);
        } else {
            self.world.tasks.push(task);
        }
        Some(rest)
    }

    pub(crate) fn begin_with(
        &mut self,
        number: u64,
        version: u64,
        start: u32,
        scope: u64,
        held: &[Held],
        inputs: Vec<Value>,
    ) -> bool {
        let at = self.world.version(version);
        let of = &self.world.versions[at];
        let Some(k) = of.starts.iter().position(|&name| name == start) else {
            return false;
        };
        let func = of.module.starts[k].func as usize;
        let code = &of.module.funcs[func];
        let types = code.regs[..usize::from(code.inputs)].iter();
        let types = types.map(|&ty| of.types[usize::from(ty)]);
        // It keeps its room, because every view and every tap begins here. Without a task, it's made again.
        let mut room = std::mem::take(&mut self.types);
        room.clear();
        room.extend(types);
        let types = room;
        let first = usize::from(code.inside);
        let after = first + held.len();
        let fit = |(it, &ty): (&Held, &u16)| it.ty == ty;
        if inputs.len() + after != types.len() || !held.iter().zip(&types[first..]).all(fit) {
            return false;
        }
        if code.inside {
            let Type::Scope(kind) = self.heap.types[usize::from(types[0])] else {
                unreachable!("the check wants a scope here")
            };
            if !self.world.is_open(scope) || !self.world.is_scope(scope, kind) {
                return false;
            }
        }
        let Some(values) = self.values(inputs, &types[after..]) else {
            return false;
        };
        let mut task = self.new_task(number, at, func);
        task.stack[FIRST..][..first].fill(scope);
        for (to, it) in task.stack[FIRST + first..].iter_mut().zip(held) {
            // The engine still has it, so nobody may change it in place.
            self.heap
                .share(self.heap.kinds[usize::from(it.ty)].code(), it.value);
            *to = it.value;
        }
        task.stack[FIRST + after..][..values.len()].copy_from_slice(&values);
        self.keep_inputs(&mut task, &types);
        self.types = types;
        self.ready(task);
        true
    }

    fn func(&self, task: &Task) -> &drip_code::Func {
        let version: &Version = &self.world.versions[self.world.version(task.version)];
        &version.module.funcs[task.func]
    }

    /// The results of a task that is done, which have to be of these types.
    fn results_of(&self, task: u64, types: &[u16]) -> Vec<u64> {
        let task = self.world.task(task);
        assert_eq!(task.wait, Wait::Done, "the task isn't done");
        let version = &self.world.versions[self.world.version(task.version)];
        let same = version.results(task.func).eq(types.iter().copied());
        assert!(same, "its results have other types");
        task.results(types.len()).to_vec()
    }
}
