//! Runs random modules that `check` accepted, on frames that lie on each other as in the real interpreter, with several tasks
//! that wait for one another. Each list and each scope is a number here, and every rule that keeps memory safe is looked at
//! while it runs. The engine is as wild as the contract allows: any task that can go on may be the next one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::{
    Checked, Effect, Func, FuncCase, Ins, Module, Op, Place, Record, Scope, ScopeState, Start,
    State, Type, Values, check,
};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % n as u64) as usize
    }
}

const LIST: Type = Type::List(0);
const BOOL: Type = Type::Bool;
const ACCOUNT: Type = Type::Scope(1);
const FUNCTION: Type = Type::Func(0);

/// What a number stands for: a list, a scope, a Bool or a function.
struct Thing {
    ty: Type,
    marked: bool,
    /// Of a function: which one it is, and the list that it took along. None when there is no function.
    calls: Option<(usize, Option<usize>)>,
}

/// A slot of the stack. `None` was never written, or is the way back.
type Slot = Option<usize>;

/// How often something happened that the rules are about.
#[derive(Default, Debug)]
struct Seen {
    changed_in_place: usize,
    lent_input: usize,
    waiting_unset: usize,
    returned: usize,
    accepted: usize,
    /// A list changed in place while another task waited.
    others_wait: usize,
    answered: usize,
    shared_runs: usize,
    parts: usize,
    stopped_parts: usize,
    taken_back: usize,
    stopped_inside: usize,
    gone_scopes: usize,
    read_in_scope: usize,
    called_values: usize,
    gave_along: usize,
}

impl Seen {
    fn all(&self) -> [usize; 16] {
        [
            self.changed_in_place,
            self.lent_input,
            self.waiting_unset,
            self.returned,
            self.accepted,
            self.others_wait,
            self.answered,
            self.shared_runs,
            self.parts,
            self.stopped_parts,
            self.taken_back,
            self.stopped_inside,
            self.gone_scopes,
            self.read_in_scope,
            self.called_values,
            self.gave_along,
        ]
    }
}

/// The answers for one module, kept as the interpreter does. The last part is whether the function waits.
type Known = RefCell<HashMap<(usize, usize, bool), Rc<Vec<State>>>>;

struct Frame {
    func: usize,
    at: usize,
    /// Its first slot
    base: usize,
    /// The scope that it's inside of, as it was at the start
    scope: Slot,
}

enum Wait {
    /// It can go on.
    Nothing,
    /// For an effect
    Answer,
    Run(usize),
    /// The numbers of its parts, and the results of those that are over
    Parts(Vec<(usize, Option<Vec<usize>>)>),
}

struct Task {
    number: usize,
    stack: Vec<Slot>,
    /// All but the last wait for a call.
    frames: Vec<Frame>,
    wait: Wait,
    /// What states held before: the scope, or none for the app, and the values.
    notes: Vec<(Slot, Vec<usize>)>,
}

struct Ghost<'a> {
    m: &'a Checked,
    known: &'a Known,
    things: Vec<Thing>,
    /// The values of the state of the app, and of the one in each scope that isn't gone.
    states: HashMap<Slot, Vec<usize>>,
    open: Slot,
    tasks: Vec<Task>,
    running: Option<usize>,
    next: usize,
    seen: &'a mut Seen,
}

impl Ghost<'_> {
    fn ask(&self, func: usize, at: usize, waits: bool) -> Rc<Vec<State>> {
        let answer = || {
            Rc::new(if waits {
                self.m.waiting(func, at)
            } else {
                self.m.states(func, at)
            })
        };
        let mut known = self.known.borrow_mut();
        known
            .entry((func, at, waits))
            .or_insert_with(answer)
            .clone()
    }

    /// Every register that cleanup starts from: its task, its slot there, its type, its state and what it holds.
    fn registers(&self) -> Vec<(usize, usize, Type, State, usize)> {
        let mut all = Vec::new();
        for (t, task) in self.tasks.iter().enumerate() {
            for (n, frame) in task.frames.iter().enumerate() {
                let states = self.ask(frame.func, frame.at, n + 1 < task.frames.len());
                for (r, state) in states.iter().enumerate() {
                    if *state != State::Unset {
                        let ty = self.m.types[self.m.funcs[frame.func].regs[r] as usize];
                        let slot = frame.base + r;
                        let held = task.stack[slot].expect("a set register was never written");
                        if let State::Lent(s) = state {
                            assert_eq!(states[*s as usize], State::Owned);
                            assert_eq!(task.stack[frame.base + *s as usize], Some(held));
                        }
                        all.push((t, slot, ty, *state, held));
                    }
                }
            }
        }
        all
    }

    /// What lasts: states and notes.
    fn kept(&self) -> impl Iterator<Item = usize> {
        let notes = self.tasks.iter().flat_map(|task| &task.notes);
        let notes = notes.map(|(_, values)| values);
        self.states.values().chain(notes).flatten().copied()
    }

    /// What cleanup sees: every register that is set holds a value of its type, and one without the mark has one owner.
    fn look(&self) {
        let mut owned = vec![false; self.things.len()];
        for (_, _, ty, state, held) in self.registers() {
            let thing = &self.things[held];
            let ty = if ty == Type::Opt(1) { LIST } else { ty };
            assert_eq!(thing.ty, ty, "a register holds another type");
            if state == State::Owned && ty == LIST && !thing.marked {
                assert!(!owned[held], "one unshared list has two owners");
                owned[held] = true;
            }
        }
        let taken = |thing: &Thing| thing.calls.and_then(|it| it.1);
        for held in self.kept().chain(self.things.iter().filter_map(taken)) {
            assert_eq!(self.things[held].ty, LIST);
            assert!(
                self.things[held].marked,
                "a state or a function holds a list without the mark"
            );
        }
        for frame in self.tasks.iter().flat_map(|task| &task.frames) {
            assert_eq!(frame.scope.is_some(), self.m.funcs[frame.func].inside);
        }
        for task in &self.tasks {
            for frame in task.frames.iter().filter(|frame| frame.scope.is_some()) {
                assert_eq!(task.stack[frame.base], frame.scope, "its own scope is lost");
            }
        }
    }

    /// Nobody else may still see the list that changes in place, once the instruction is done.
    fn nobody_else(&self, list: usize, t: usize, slot: usize) {
        for (task, other, _, _, held) in self.registers() {
            let same_place = (task, other) == (t, slot);
            assert!(
                held != list || same_place,
                "a change shows in another register"
            );
        }
        assert!(
            self.kept().all(|held| held != list),
            "a change shows in a state"
        );
    }

    fn thing(&mut self, ty: Type) -> usize {
        self.things.push(Thing {
            ty,
            marked: false,
            calls: None,
        });
        self.things.len() - 1
    }

    fn mark(&mut self, values: &[usize]) {
        for &value in values {
            self.things[value].marked = true;
        }
    }

    /// New values of these types, with the mark, as the first ones of a state or in place of a part that was stopped.
    fn marked(&mut self, types: &[Type]) -> Vec<usize> {
        let values: Vec<usize> = types.iter().map(|&ty| self.thing(ty)).collect();
        self.mark(&values);
        values
    }

    /// A new task for a function. Another one may still have the inputs.
    fn begin(&mut self, func: usize, inputs: &[usize]) -> usize {
        self.mark(inputs);
        let mut stack = vec![None; 40];
        for (slot, &input) in stack.iter_mut().zip(inputs) {
            *slot = Some(input);
        }
        self.next += 1;
        self.tasks.push(Task {
            number: self.next,
            frames: vec![Frame {
                func,
                at: 0,
                base: 0,
                scope: stack[0].filter(|_| self.m.funcs[func].inside),
            }],
            stack,
            wait: Wait::Nothing,
            notes: Vec::new(),
        });
        self.next
    }

    /// The task stands at an instruction that asked. Its results come, and it can go on.
    fn answer(&mut self, t: usize, results: &[usize]) {
        let task = &mut self.tasks[t];
        let frame = task.frames.last_mut().unwrap();
        let first = frame.base + self.m.funcs[frame.func].code[frame.at].a as usize;
        for (slot, &result) in task.stack[first..].iter_mut().zip(results) {
            *slot = Some(result);
        }
        frame.at += 1;
        task.wait = Wait::Nothing;
    }

    /// The task is over. Without results, the ones that wait for it stop too.
    fn end(&mut self, number: usize, results: Option<Vec<usize>>) {
        let Some(t) = self.tasks.iter().position(|task| task.number == number) else {
            return;
        };
        let task = self.tasks.swap_remove(t);
        if self.running == Some(number) {
            self.running = None;
        }
        if let Wait::Parts(parts) = task.wait {
            for (part, _) in parts {
                self.end(part, None);
            }
        }
        let numbers: Vec<usize> = self.tasks.iter().map(|task| task.number).collect();
        for waits in numbers {
            let Some(t) = self.tasks.iter().position(|task| task.number == waits) else {
                continue;
            };
            let mut all = None;
            match &mut self.tasks[t].wait {
                Wait::Run(run) if *run == number => all = Some(results.clone()),
                Wait::Parts(parts) => {
                    if let Some(part) = parts.iter_mut().find(|part| part.0 == number) {
                        part.1 = results.clone();
                        if results.is_none() {
                            all = Some(None);
                        } else if parts.iter().all(|part| part.1.is_some()) {
                            all = Some(Some(
                                parts.iter().flat_map(|p| p.1.clone().unwrap()).collect(),
                            ));
                        }
                    }
                }
                _ => {}
            }
            match all {
                Some(Some(results)) => {
                    if matches!(self.tasks[t].wait, Wait::Run(_)) {
                        self.mark(&results);
                    } else {
                        self.seen.parts += 1;
                    }
                    self.answer(t, &results);
                }
                Some(None) => self.end(waits, None),
                None => {}
            }
        }
    }

    /// One part has failed, so the others are stopped, and the task goes on.
    fn fail_part(&mut self, random: &mut Random) {
        let with_parts = |task: &Task| matches!(task.wait, Wait::Parts(_));
        let Some(t) = self.tasks.iter().position(with_parts) else {
            return;
        };
        let number = self.tasks[t].number;
        let Wait::Parts(parts) = std::mem::replace(&mut self.tasks[t].wait, Wait::Answer) else {
            unreachable!()
        };
        // At least one is over by itself, and that is the one that failed.
        if random.below(2) == 0 || parts.iter().all(|part| part.1.is_none()) {
            self.tasks[t].wait = Wait::Parts(parts);
            return;
        }
        let mut results = Vec::new();
        for (part, over) in parts {
            results.extend(over.unwrap_or_else(|| {
                self.end(part, None);
                self.marked(&[BOOL, LIST])
            }));
        }
        let t = self.tasks.iter().position(|task| task.number == number);
        self.answer(t.unwrap(), &results);
        self.seen.stopped_parts += 1;
    }

    /// Nothing runs. Scopes that closed go, with the tasks that are inside them.
    fn tidy(&mut self) {
        let open = self.open;
        self.states
            .retain(|scope, _| scope.is_none() || *scope == open);
        let lost = |task: &Task| {
            let mut scopes = task.frames.iter().filter_map(|frame| frame.scope);
            scopes.any(|scope| Some(scope) != open)
        };
        while let Some(task) = self.tasks.iter().find(|task| lost(task)) {
            self.end(task.number, None);
            self.seen.stopped_inside += 1;
        }
    }

    fn run(&mut self, random: &mut Random) {
        let first = self.marked(&[LIST, LIST]);
        self.states.insert(None, first);
        for _ in 0..3 {
            self.begin(0, &[]);
        }
        for _ in 0..200 {
            self.look();
            if let Some(number) = self.running {
                let t = self.tasks.iter().position(|task| task.number == number);
                self.step(t.unwrap(), random);
                continue;
            }
            self.tidy();
            self.fail_part(random);
            self.look();
            let can = |task: &&Task| matches!(task.wait, Wait::Nothing | Wait::Answer);
            let can: Vec<usize> = self.tasks.iter().filter(can).map(|t| t.number).collect();
            if can.is_empty() {
                return;
            }
            let number = can[random.below(can.len())];
            let t = self.tasks.iter().position(|task| task.number == number);
            let t = t.unwrap();
            if matches!(self.tasks[t].wait, Wait::Answer) {
                let frame = self.tasks[t].frames.last().unwrap();
                let row = self.m.row(self.m.funcs[frame.func].code[frame.at]).unwrap();
                // From outside, so nobody else has them.
                let results: Vec<_> = row.results.iter().map(|&ty| self.thing(ty)).collect();
                self.answer(t, &results);
                self.seen.answered += 1;
            }
            self.running = Some(number);
        }
    }

    fn step(&mut self, t: usize, random: &mut Random) {
        let number = self.tasks[t].number;
        let depth = self.tasks[t].frames.len();
        let &Frame { func, at, base, .. } = self.tasks[t].frames.last().unwrap();
        let f = &self.m.funcs[func];
        let ins = f.code[at];
        let Ins { op, a, b, k, .. } = ins;
        let slot = |r: u8| base + r as usize;
        let get =
            |ghost: &Self, r: u8| ghost.tasks[t].stack[slot(r)].expect("an unset register is read");
        let mut next = at + 1;
        let mut changed = None;
        match op {
            Op::NewL | Op::Bool | Op::NoRow => {
                let ty = match op {
                    Op::NewL => LIST,
                    Op::Bool => BOOL,
                    _ => FUNCTION,
                };
                self.tasks[t].stack[slot(a)] = Some(self.thing(ty));
            }
            Op::NewF => {
                let case = self.m.values[0].case(k).unwrap();
                let list = case.takes.map(|_| get(self, b));
                self.mark(list.as_slice());
                let made = self.thing(FUNCTION);
                self.things[made].calls = Some((case.func as usize, list));
                self.tasks[t].stack[slot(a)] = Some(made);
            }
            Op::Some => {
                let value = get(self, b);
                self.mark(&[value]);
                self.tasks[t].stack[slot(a)] = Some(value);
            }
            Op::Move | Op::Take | Op::Lend | Op::MoveW | Op::TakeW | Op::LendW => {
                let (to, from) = ins.moves().unwrap();
                let value = self.tasks[t].stack[base + from].expect("an unset register is read");
                if matches!(op, Op::Move | Op::MoveW) {
                    self.mark(&[value]);
                }
                self.tasks[t].stack[base + to] = Some(value);
            }
            Op::JumpNil => {
                if random.below(2) == 0 {
                    next = k as usize;
                } else {
                    let list = get(self, b);
                    self.mark(&[list]);
                    self.tasks[t].stack[slot(a)] = Some(list);
                }
            }
            Op::Append => {
                let (list, from) = (get(self, a), get(self, b));
                if self.things[list].marked {
                    self.tasks[t].stack[slot(a)] = Some(self.thing(LIST));
                } else {
                    assert_ne!(list, from, "a list is read while it changes");
                    changed = Some((list, a));
                }
            }
            Op::Jump | Op::Back => next = k as usize,
            Op::JumpIf => {
                if random.below(2) == 0 {
                    next = k as usize;
                }
            }

            Op::GetS | Op::SetS => {
                let state = &self.m.states[k as usize];
                let scope = (state.scope != 0).then(|| get(self, b));
                let Some(old) = self.states.get(&scope).cloned() else {
                    // The scope is gone, and the task ends.
                    self.seen.gone_scopes += 1;
                    return self.end(number, None);
                };
                self.seen.read_in_scope += usize::from(scope.is_some());
                let row = slot(a)..slot(a) + old.len();
                if op == Op::GetS {
                    for (to, value) in self.tasks[t].stack[row].iter_mut().zip(old) {
                        *to = Some(value);
                    }
                } else {
                    let new = self.tasks[t].stack[row].iter();
                    let new: Vec<usize> = new.map(|value| value.unwrap()).collect();
                    self.mark(&new);
                    self.tasks[t].notes.push((scope, old));
                    self.states.insert(scope, new);
                }
            }
            Op::Undo => {
                while let Some((scope, old)) = self.tasks[t].notes.pop() {
                    if let Some(state) = self.states.get_mut(&scope) {
                        *state = old;
                        self.seen.taken_back += 1;
                    }
                }
            }
            Op::Quit => return self.end(number, None),
            Op::Current => {
                let found = self.thing(BOOL);
                // No scope is a value too, and nothing works with it.
                let scope = self.open.unwrap_or_else(|| self.thing(ACCOUNT));
                self.tasks[t].stack[slot(a)] = Some(found);
                self.tasks[t].stack[slot(a) + 1] = Some(scope);
            }
            Op::Open => {
                if self.open.is_none() || random.below(2) == 0 {
                    let scope = self.thing(ACCOUNT);
                    let first = self.marked(&[LIST]);
                    self.states.insert(Some(scope), first);
                    self.open = Some(scope);
                }
                return self.answer(t, &[self.open.unwrap()]);
            }
            Op::Forget => self.open = None,
            // The engine reads them, and nothing in the task changes.
            Op::Tell => {}
            Op::Close => {
                if self.open == Some(get(self, a)) {
                    self.open = None;
                }
            }

            Op::Ask | Op::Single | Op::Together => {
                self.running = None;
                let row = self.m.row(ins).unwrap();
                let first = slot(a) + row.before_inputs();
                let inputs = self.tasks[t].stack[first..].iter().take(row.inputs.len());
                let mut inputs: Vec<usize> = inputs.map(|it| it.expect("an unset input")).collect();
                self.tasks[t].wait = match op {
                    Op::Ask => Wait::Answer,
                    Op::Single => {
                        let func = self.m.starts[k as usize].func as usize;
                        let runs = |task: &&Task| task.frames[0].func == func;
                        let run = self.tasks.iter().find(runs).map(|task| task.number);
                        let run = run.filter(|&run| run != number && random.below(2) == 0);
                        self.seen.shared_runs += usize::from(run.is_some());
                        Wait::Run(run.unwrap_or_else(|| self.begin(func, &inputs)))
                    }
                    _ => {
                        let mut parts = Vec::new();
                        for &func in &self.m.groups[k as usize] {
                            let takes = self.m.funcs[func as usize].inputs.into();
                            let rest = inputs.split_off(takes);
                            parts.push((self.begin(func as usize, &inputs), None));
                            inputs = rest;
                        }
                        Wait::Parts(parts)
                    }
                };
                return;
            }

            Op::Call | Op::CallF => {
                let mut to = Some((k as usize, None));
                if op == Op::CallF {
                    let value = get(self, a + self.m.values[k as usize].before_inputs() as u8);
                    to = self.things[value].calls;
                }
                let Some((to, takes)) = to.filter(|_| depth < 5) else {
                    return self.end(number, None);
                };
                let called = &self.m.funcs[to];
                let first = slot(a) + called.before_inputs();
                let before = self.ask(func, at, false);
                let kept = self.ask(func, at, true);
                self.seen.waiting_unset += usize::from(before[..kept.len()] != kept[..]);
                let task = &mut self.tasks[t];
                task.stack[slot(a)..first].fill(None);
                task.stack.resize((first + 40).max(task.stack.len()), None);
                if op == Op::CallF {
                    // The list that it took along comes in place of the function, or nothing does.
                    self.seen.called_values += 1;
                    self.seen.gave_along += usize::from(takes.is_some());
                    task.stack[first] = takes;
                    if takes.is_none() {
                        task.stack.copy_within(first + 1..first + 3, first);
                        task.stack[first + 2] = None;
                    }
                }
                task.frames.push(Frame {
                    func: to,
                    at: 0,
                    base: first,
                    scope: task.stack[first].filter(|_| called.inside),
                });
                return;
            }
            Op::Ret => {
                let results = slot(a)..slot(a) + f.results.len();
                self.seen.returned += 1;
                if depth == 1 {
                    let results = self.tasks[t].stack[results].iter();
                    let results = results.map(|value| value.unwrap()).collect();
                    return self.end(number, Some(results));
                }
                let task = &mut self.tasks[t];
                task.frames.pop();
                task.frames.last_mut().unwrap().at += 1;
                task.stack.copy_within(results, base - f.before_inputs());
                return;
            }
            _ => return self.end(number, None),
        }
        self.tasks[t].frames.last_mut().unwrap().at = next;
        if let Some((list, r)) = changed {
            self.nobody_else(list, t, slot(r));
            self.seen.changed_in_place += 1;
            self.seen.others_wait += usize::from(self.tasks.len() > 1);
            let lent = |state: &State| *state == State::LentInput;
            let states = self.ask(func, next, false);
            self.seen.lent_input += usize::from(states.iter().any(lent));
        }
    }
}

/// Lists, an Opt of one, and a Bool with an account. Then a row for two parts: twice a Bool and a list, and their two inputs.
/// The next one is for the function inside an account: its result, the account and a list. The last one is for a function that is a
/// value: its result, the function and two lists.
const REGS: [u16; 22] = [
    1, 1, 1, 1, 1, 1, 2, 3, 4, 3, 1, 3, 1, 1, 1, 1, 4, 1, 1, 5, 1, 1,
];
const OPT: u8 = 6;
const FLAG: u8 = 7;
const SCOPE: u8 = 8;
const PARTS: u8 = 9;
const INSIDE: u8 = 15;
const VALUE: u8 = 18;
/// Function 4 is inside an account. The ones after it that `random_ins` doesn't name are for parts and first values.
const IN_ACCOUNT: usize = 4;
const LEN: usize = 38;
const SETUP: usize = 20;

fn random_ins(random: &mut Random, at: usize) -> Ins {
    use Op::*;
    const OPS: [Op; 38] = [
        NewL, NewL, Move, Take, Lend, Lend, Lend, Append, Append, Append, Append, Call, Call, Call,
        Call, JumpIf, JumpIf, Back, Some, JumpNil, Jump, GetS, GetS, SetS, SetS, Current, Open,
        Ask, Single, Together, Undo, Close, Forget, NewF, NewF, CallF, CallF, CallF,
    ];
    let op = if random.below(60) == 0 {
        Quit
    } else {
        OPS[random.below(OPS.len())]
    };
    let mut r = || random.below(6) as u8;
    let (mut a, mut b) = (r(), r());
    let mut k = match op {
        Back => at.saturating_sub(random.below(5)),
        _ => (at + 1 + random.below(3)).min(LEN - 1),
    };
    match op {
        Some => a = OPT,
        JumpNil => b = OPT,
        JumpIf | Current => a = FLAG,
        Call | Single | Ask => {
            a %= 4;
            k = random.below(4);
            // An effect that takes two lists, and one that a part could be.
            if op == Ask {
                k %= 2;
                a = if k == 1 { PARTS + 2 } else { a };
            } else if k == 3 {
                a = INSIDE;
            }
            k += usize::from(op == Call);
        }
        NewF => (a, k) = (VALUE + 1, random.below(2)),
        CallF => (a, k) = (VALUE, 0),
        Open | Close | Forget => a = SCOPE,
        Together => (a, k) = (PARTS, 0),
        GetS | SetS => (b, k) = (SCOPE, random.below(2)),
        // Only the function inside an account has one there, and it may not lose it.
        Move | Take if random.below(8) == 0 => (a, b) = (0, SCOPE),
        // Now and then other registers, also those for rows.
        Move | Take | Lend if random.below(3) == 0 => {
            a = random.below(REGS.len()) as u8;
            b = random.below(REGS.len()) as u8;
        }
        _ => {}
    }
    if matches!(op, Current | Open | Forget) {
        k = 1;
    }
    // The row of these starts at a + 256 b.
    if matches!(op, Call | CallF | Ask | Single | Together | Open | Forget) {
        b = 0;
    }
    if random.below(2) == 0 {
        let wide = |op| Ins::wide(op, a.into(), b.into());
        match op {
            Move => return wide(MoveW),
            Take => return wide(TakeW),
            Lend => return wide(LendW),
            _ => {}
        }
    }
    Ins {
        op,
        a,
        b,
        c: 0,
        k: k as i32,
    }
}

fn plain(op: Op, a: u8, k: usize) -> Ins {
    Ins {
        op,
        a,
        b: 0,
        c: 0,
        k: k as i32,
    }
}

/// Sets every register that isn't an input, and then only goes on to its end.
fn func(lent: &[bool], results: &[u16], end: u8, inside: bool) -> Func {
    let mut regs = REGS.to_vec();
    if inside {
        regs[0] = 4;
    }
    let mut code: Vec<_> = (0..LEN - 1).map(|at| plain(Op::Jump, 0, at + 1)).collect();
    let set = (2..REGS.len() as u8).filter(|r| ![OPT, SCOPE].contains(r));
    for (at, r) in (1..).zip(set) {
        code[at] = match regs[r as usize] {
            1 => plain(Op::NewL, r, 0),
            3 if r == FLAG => plain(Op::Current, r, 1),
            3 => plain(Op::Bool, r, 0),
            5 => plain(Op::NoRow, r, 0),
            _ => Ins {
                b: SCOPE,
                ..plain(Op::Move, r, 0)
            },
        };
    }
    if lent.is_empty() {
        // It opens an account first, so that there is one more often.
        code[0] = plain(Op::Open, SCOPE, 1);
    }
    code.push(plain(Op::Ret, end, 0));
    Func {
        inputs: lent.len() as u8,
        lent: lent.to_vec(),
        results: results.to_vec(),
        regs,
        code,
        pauses: true,
        sets: true,
        inside,
    }
}

fn first(inputs: &[u16], results: &[u16]) -> Func {
    Func {
        inputs: inputs.len() as u8,
        lent: vec![false; inputs.len()],
        results: results.to_vec(),
        regs: inputs.to_vec(),
        code: vec![plain(Op::Stop, 0, 0)],
        pauses: false,
        sets: false,
        inside: false,
    }
}

fn module() -> Module {
    let state = |scope, first| ScopeState {
        scope,
        name: "lists".into(),
        means: String::new(),
        saved: None,
        private: false,
        place: Place::Files,
        first,
    };
    let start = |func: u32| Start {
        name: func.to_string(),
        func,
        after: false,
        every: false,
    };
    let effect = |inputs, results| Effect {
        name: String::new(),
        tells: false,
        inputs,
        results,
    };
    Module {
        types: vec![Type::Int, LIST, Type::Opt(1), BOOL, ACCOUNT, FUNCTION],
        records: vec![Record {
            name: String::new(),
            fields: vec![1],
        }],
        // One changes its first input and reads the second one. The other one took a list along and changes that.
        values: vec![Values {
            name: String::new(),
            inputs: vec![1, 1],
            lent: vec![false, true],
            results: vec![1],
            cases: vec![
                FuncCase {
                    func: 8,
                    takes: None,
                },
                FuncCase {
                    func: 9,
                    takes: Some(0),
                },
            ],
        }],
        scopes: vec![Scope {
            name: "Account".into(),
            parent: 0,
            key: vec![],
            many: false,
        }],
        states: vec![state(0, 6), state(1, 7)],
        effects: vec![effect(vec![1, 1], vec![1]), effect(vec![1], vec![3, 1])],
        starts: vec![start(1), start(2), start(3), start(IN_ACCOUNT as u32)],
        sources: vec![],
        groups: vec![vec![5, 5]],
        funcs: vec![
            func(&[], &[], 0, false),
            func(&[false, true], &[1, 1], 4, false),
            func(&[true, true], &[1], 4, false),
            func(&[true, false, false], &[], 0, false),
            func(&[false, false], &[1], 4, true),
            func(&[false], &[3, 1], PARTS, false),
            first(&[], &[1, 1]),
            first(&[4], &[1]),
            func(&[false, true], &[1], 4, false),
            func(&[false, true, true], &[1], 4, false),
        ],
        ..Module::default()
    }
}

#[test]
fn accepted_modules_keep_memory_safe() {
    check(module()).expect("the module that all start from");
    let mut seen = Seen::default();
    for seed in 1..=400 {
        let mut random = Random(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(seed));
        let mut m = module();
        for tried in 0..120 {
            let mut changed = m.clone();
            for _ in 0..=random.below(3) {
                let f = random.below(8);
                // The two for first values stay as they are.
                let f = if f < 6 { f } else { f + 2 };
                // Mostly after the start, or most registers would soon be unset.
                let at = if random.below(8) == 0 {
                    1 + random.below(LEN - 2)
                } else {
                    SETUP + random.below(LEN - 1 - SETUP)
                };
                let one = random_ins(&mut random, at);
                changed.funcs[f].code[at] = one;
                if [Op::Call, Op::CallF].contains(&one.op) && random.below(4) == 0 {
                    let first = one.a + 1 + u8::from(one.op == Op::CallF);
                    // Lending one input to another is what a call has to be careful with, and also lending one to what stays.
                    let to = if random.below(3) == 0 { 0 } else { first };
                    changed.funcs[f].code[at - 1] = Ins {
                        b: first + random.below(3) as u8,
                        ..plain(Op::Lend, to + random.below(3) as u8, 0)
                    };
                }
            }
            let Ok(checked) = check(changed.clone()) else {
                continue;
            };
            m = changed;
            if tried % 16 != 0 {
                continue;
            }
            seen.accepted += 1;
            let known = Known::default();
            for _ in 0..2 {
                Ghost {
                    m: &checked,
                    known: &known,
                    things: vec![],
                    states: HashMap::new(),
                    open: None,
                    tasks: vec![],
                    running: None,
                    next: 0,
                    seen: &mut seen,
                }
                .run(&mut random);
            }
        }
    }
    println!("{seen:?}");
    // Or else the search looked at nothing.
    assert!(seen.all().iter().all(|count| *count > 25), "{seen:?}");
}
