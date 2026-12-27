//! Random apps with states, effects, `together`, `single fn` and `else undo` do the same as a second, simple way to run them: the one
//! in this file, which goes through the tree. A state is a list of all writes there, `else undo` takes those of its event out, and its value
//! is what the others make: `=` sets it, and `+=` adds to what is there by then.
//!
//! Each app is a test in Drip. It starts events, moves the clock, and compares every state after each step.

use drip_compiler::{Source, build_to_run, check};
use drip_vm::Limits;
use live::{MadeUp, Outcome};
use std::collections::HashMap;
use std::fmt::Write;

#[path = "../../drip/src/live.rs"]
mod live;

struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }

    fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }
}

/// Where a number is.
const CELLS: [&str; 4] = ["a", "b", "cards[0].n", "cards[1].n"];
/// The place of the list after them.
const LOG: usize = CELLS.len();

const START: &str = "\
type Card { key id: int, n: int }
state a = 0
state b = 0
state cards = [Card { id: 0, n: 0 }, Card { id: 1, n: 0 }]
state log: [int] = []
fn effect0(n: int) -> int! { wait(1ms)  return n }
fn effect1(n: int) -> int! { wait(1ms)  return n }
";

type Name = usize;

#[derive(Clone)]
enum Expr {
    Const(i64),
    Name(Name),
    Cell(usize),
    /// How many items `log` has
    Len,
    Add(Box<[Expr; 2]>),
}

#[derive(Clone, Copy)]
enum To {
    Effect(usize),
    Fn(usize),
}

struct Call {
    to: To,
    input: Expr,
}

enum Else {
    Fail,
    Undo,
    /// Its last one leaves.
    Do(Vec<Stmt>),
}

enum Stmt {
    Set(usize, Expr),
    Add(usize, Expr),
    Push(Expr),
    Wait(i64),
    /// A function that gives nothing
    Plain(usize, Expr),
    /// With several calls it's a `together`.
    Let(Vec<Name>, Vec<Call>, Else),
    If(Expr, Expr, Vec<Stmt>, Vec<Stmt>),
    For(Name, i64, Vec<Stmt>),
    /// Without a value in what gives nothing
    Return(Option<Expr>),
    Fail,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Gives nothing.
    Plain,
    /// Gives an `int!`.
    Fails,
    Single,
}

struct Function {
    kind: Kind,
    input: Name,
    body: Vec<Stmt>,
    /// It may pause, so `else undo` can come after it.
    pauses: bool,
    /// It can undo the event that calls it, so a `single fn` can't call it.
    undoes: bool,
}

enum Step {
    Answer(usize, Option<i64>, i64),
    Event(Vec<Stmt>),
    Move(i64),
}

/// Makes the functions and events.
struct Maker {
    random: Random,
    funcs: Vec<Function>,
    /// Those that can be read here
    names: Vec<Name>,
    next: Name,
    /// Of the function that is being made. An event has none.
    kind: Option<Kind>,
    pauses: bool,
    undoes: bool,
}

impl Maker {
    fn name(&mut self) -> Name {
        self.next += 1;
        self.next - 1
    }

    fn expr(&mut self) -> Expr {
        match self.random.below(9) {
            0..3 => Expr::Const(self.random.below(7) as i64 - 2),
            3..5 if !self.names.is_empty() => {
                Expr::Name(self.names[self.random.below(self.names.len())])
            }
            5..7 => Expr::Cell(self.random.below(CELLS.len())),
            7 => Expr::Len,
            _ => Expr::Add([Expr::Const(1), Expr::Cell(self.random.below(CELLS.len()))].into()),
        }
    }

    /// A call that can fail.
    fn call(&mut self) -> Call {
        let single = self.kind == Some(Kind::Single);
        let fits = |it: &&usize| {
            let func = &self.funcs[**it];
            func.kind != Kind::Plain && !(single && func.undoes)
        };
        let all: Vec<usize> = (0..self.funcs.len()).collect();
        let all: Vec<usize> = all.iter().filter(fits).copied().collect();
        let to = if all.is_empty() || self.random.percent(35) {
            To::Effect(self.random.below(2))
        } else {
            To::Fn(all[self.random.below(all.len())])
        };
        // Few different ones, so that calls of a `single fn` often join.
        let input = if self.random.percent(60) {
            Expr::Const(self.random.below(2) as i64)
        } else {
            self.expr()
        };
        if let To::Fn(at) = to {
            self.undoes |= self.funcs[at].undoes && self.funcs[at].kind != Kind::Single;
        }
        Call { to, input }
    }

    fn leave(&mut self) -> Stmt {
        match self.kind {
            Some(Kind::Fails | Kind::Single) if self.random.percent(40) => Stmt::Fail,
            Some(Kind::Fails | Kind::Single) => Stmt::Return(Some(self.expr())),
            _ => Stmt::Return(None),
        }
    }

    /// The names in it are gone after it.
    fn block(&mut self, deep: usize, leaves: bool) -> Vec<Stmt> {
        let before = self.names.len();
        let count = self.random.below(3) + usize::from(!leaves);
        let mut all: Vec<Stmt> = (0..count).map(|_| self.stmt(deep + 1)).collect();
        if leaves {
            all.push(self.leave());
        }
        self.names.truncate(before);
        all
    }

    fn stmt(&mut self, deep: usize) -> Stmt {
        let cell = self.random.below(CELLS.len());
        match self.random.below(if deep > 2 { 10 } else { 26 }) {
            0..2 => Stmt::Set(cell, self.expr()),
            2..6 => Stmt::Add(cell, self.expr()),
            6..8 => Stmt::Push(self.expr()),
            8..10 => {
                self.pauses = true;
                Stmt::Wait(self.random.below(4) as i64)
            }
            10..13 => {
                let plain = (0..self.funcs.len()).filter(|&at| {
                    let func = &self.funcs[at];
                    func.kind == Kind::Plain && !(self.kind == Some(Kind::Single) && func.undoes)
                });
                let plain: Vec<usize> = plain.collect();
                if plain.is_empty() {
                    return Stmt::Push(self.expr());
                }
                let at = plain[self.random.below(plain.len())];
                self.pauses |= self.funcs[at].pauses;
                self.undoes |= self.funcs[at].undoes;
                Stmt::Plain(at, self.expr())
            }
            13..15 => Stmt::If(
                self.expr(),
                self.expr(),
                self.block(deep, false),
                self.block(deep, false),
            ),
            15 => {
                let name = self.name();
                self.names.push(name);
                let body = self.block(deep, false);
                self.names.pop();
                Stmt::For(name, self.random.below(3) as i64, body)
            }
            _ => {
                let count = if self.random.percent(45) {
                    2 + self.random.below(2)
                } else {
                    1
                };
                let calls: Vec<Call> = (0..count).map(|_| self.call()).collect();
                let pauses = |call: &Call| match call.to {
                    To::Effect(_) => true,
                    To::Fn(at) => self.funcs[at].pauses,
                };
                self.pauses |= calls.iter().any(pauses);
                let waits = calls.iter().all(pauses);
                // In a `single fn` it takes back only its own.
                let otherwise = if waits && self.random.percent(45) {
                    self.undoes = true;
                    Else::Undo
                } else if self.random.percent(50)
                    && matches!(self.kind, Some(Kind::Fails | Kind::Single))
                {
                    Else::Fail
                } else {
                    Else::Do(self.block(deep, true))
                };
                let names: Vec<Name> = calls.iter().map(|_| self.name()).collect();
                self.names.extend(&names);
                Stmt::Let(names, calls, otherwise)
            }
        }
    }

    fn function(&mut self) {
        let kind = [Kind::Plain, Kind::Fails, Kind::Fails, Kind::Single][self.random.below(4)];
        let input = self.name();
        self.kind = Some(kind);
        self.names = vec![input];
        (self.pauses, self.undoes) = (false, false);
        let mut body: Vec<Stmt> = (0..=self.random.below(4)).map(|_| self.stmt(0)).collect();
        if kind != Kind::Plain {
            body.push(Stmt::Return(Some(self.expr())));
        }
        self.funcs.push(Function {
            kind,
            input,
            body,
            // Whoever calls a `single fn` waits for it.
            pauses: self.pauses || kind == Kind::Single,
            undoes: self.undoes,
        });
    }

    fn step(&mut self) -> Step {
        match self.random.below(10) {
            0..3 => {
                let given = self.random.percent(60);
                Step::Answer(
                    self.random.below(2),
                    given.then(|| self.random.below(5) as i64),
                    self.random.below(4) as i64,
                )
            }
            3..8 => {
                self.kind = None;
                self.names.clear();
                Step::Event((0..=self.random.below(3)).map(|_| self.stmt(0)).collect())
            }
            _ => Step::Move(1 + self.random.below(5) as i64),
        }
    }
}

// How it's written.

fn expr(it: &Expr) -> String {
    match it {
        Expr::Const(n) => n.to_string(),
        Expr::Name(name) => format!("v{name}"),
        Expr::Cell(at) => CELLS[*at].into(),
        Expr::Len => "log.len".into(),
        Expr::Add(both) => format!("{} + {}", expr(&both[0]), expr(&both[1])),
    }
}

fn block(body: &[Stmt], deep: usize, out: &mut String) {
    let edge = "  ".repeat(deep);
    for stmt in body {
        *out += &edge;
        match stmt {
            Stmt::Set(at, value) => *out += &format!("{} = {}\n", CELLS[*at], expr(value)),
            Stmt::Add(at, value) => *out += &format!("{} += {}\n", CELLS[*at], expr(value)),
            Stmt::Push(value) => *out += &format!("log.push({})\n", expr(value)),
            Stmt::Wait(time) => *out += &format!("wait({time}ms)\n"),
            Stmt::Plain(at, value) => *out += &format!("f{at}({})\n", expr(value)),
            Stmt::Let(names, calls, otherwise) => {
                let names: Vec<String> = names.iter().map(|name| format!("v{name}")).collect();
                let calls = calls.iter().map(|call| match call.to {
                    To::Effect(at) => format!("effect{at}({})", expr(&call.input)),
                    To::Fn(at) => format!("f{at}({})", expr(&call.input)),
                });
                let calls: Vec<String> = calls.collect();
                let calls = match &*calls {
                    [one] => one.clone(),
                    all => format!("together({})", all.join(", ")),
                };
                *out += &format!("let {} = {calls} else ", names.join(", "));
                match otherwise {
                    Else::Fail => *out += "fail\n",
                    Else::Undo => *out += "undo\n",
                    Else::Do(body) => {
                        *out += "{\n";
                        block(body, deep + 1, out);
                        *out += &format!("{edge}}}\n");
                    }
                }
            }
            Stmt::If(left, right, yes, no) => {
                *out += &format!("if {} < {} {{\n", expr(left), expr(right));
                block(yes, deep + 1, out);
                *out += &format!("{edge}}} else {{\n");
                block(no, deep + 1, out);
                *out += &format!("{edge}}}\n");
            }
            Stmt::For(name, count, body) => {
                *out += &format!("for v{name} in 0..{count} {{\n");
                block(body, deep + 1, out);
                *out += &format!("{edge}}}\n");
            }
            Stmt::Return(Some(value)) => *out += &format!("return {}\n", expr(value)),
            Stmt::Return(None) => *out += "return\n",
            Stmt::Fail => *out += "return fail(\"no\")\n",
        }
    }
}

// The simple way to run it.

#[derive(Clone, PartialEq, Debug)]
enum Value {
    Int(i64),
    List(Vec<i64>),
}

#[derive(Clone)]
enum Wrote {
    Set(Value),
    More(i64),
}

type Given = Option<Vec<i64>>;

enum Frame<'a> {
    Block(&'a [Stmt], usize),
    /// The body of a function, and whether it gives something.
    Fn(&'a [Stmt], usize, bool),
    /// The next number, the end, and where it is in the body.
    For(Name, i64, i64, &'a [Stmt], usize),
}

enum Wait {
    /// Can go on, with what it waited for.
    Go(Option<Given>),
    /// Has to make this call first.
    Call(To, i64),
    /// When it's over, the place in the order of all calls, and what it gives.
    Time(i64, u64, Option<Given>),
    /// For the run of a `single fn`.
    Run(u64),
    /// For its turn at this one.
    Turn(u64, usize, i64),
    Parts,
}

struct Task<'a> {
    number: u64,
    /// The task that began the event, or the run of a `single fn`. `else undo` takes back what all of these wrote.
    event: u64,
    outers: Vec<u64>,
    single: Option<(usize, i64)>,
    frames: Vec<Frame<'a>>,
    names: HashMap<Name, i64>,
    /// The `let`s that wait for what a call gives.
    lets: Vec<(&'a [Name], &'a Else)>,
    wait: Wait,
    /// What its parts gave so far.
    parts: Vec<(u64, Option<i64>)>,
}

enum Rest {
    Waits(Wait),
    /// What it gave, or nothing for an error.
    Ends(Given),
    Undone,
}

struct Run<'a> {
    funcs: &'a [Function],
    /// Each write with the event that did it.
    cells: Vec<Vec<(u64, Wrote)>>,
    /// The one that waits longest comes first.
    tasks: Vec<Task<'a>>,
    answers: [(Option<i64>, i64); 2],
    now: i64,
    next: u64,
    ended: Vec<u64>,
    work: usize,
    counts: Counts,
}

/// How often the things happened that this is about.
#[derive(Default, Clone, Copy, Debug)]
struct Counts {
    undone: usize,
    singles_undone: usize,
    joined: usize,
    turns: usize,
    cancelled: usize,
    /// Undone when another event had written the same state since
    mixed: usize,
}

impl<'a> Run<'a> {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn int(&self, at: usize) -> i64 {
        let mut more = 0;
        for (_, write) in self.cells[at].iter().rev() {
            match write {
                Wrote::More(n) => more += n,
                Wrote::Set(Value::Int(n)) => return n + more,
                Wrote::Set(Value::List(_)) => unreachable!("only `log` is a list"),
            }
        }
        unreachable!("the first value stays")
    }

    fn log(&self) -> Vec<i64> {
        match &self.cells[LOG].last().expect("the first value stays").1 {
            Wrote::Set(Value::List(all)) => all.clone(),
            _ => unreachable!("`log` is a list"),
        }
    }

    fn expr(&self, task: &Task, it: &Expr) -> i64 {
        match it {
            Expr::Const(n) => *n,
            Expr::Name(name) => task.names[name],
            Expr::Cell(at) => self.int(*at),
            Expr::Len => self.log().len() as i64,
            Expr::Add(both) => self.expr(task, &both[0]) + self.expr(task, &both[1]),
        }
    }

    fn task(&mut self, event: Option<u64>) -> Task<'a> {
        let number = self.number();
        Task {
            number,
            event: event.unwrap_or(number),
            outers: vec![],
            single: None,
            frames: vec![],
            names: HashMap::new(),
            lets: vec![],
            wait: Wait::Go(None),
            parts: vec![],
        }
    }

    /// Runs the task until it waits or ends.
    fn go(&mut self, mut task: Task<'a>) {
        let rest = match std::mem::replace(&mut task.wait, Wait::Parts) {
            Wait::Go(Some(given)) => self.gives(&mut task, given),
            Wait::Go(None) => None,
            Wait::Call(to, input) => self.call(&mut task, to, input),
            Wait::Turn(_, func, input) => self.call(&mut task, To::Fn(func), input),
            _ => unreachable!("it can't go on"),
        };
        let rest = rest.unwrap_or_else(|| self.steps(&mut task));
        match rest {
            Rest::Waits(wait) => {
                task.wait = wait;
                self.tasks.push(task);
            }
            Rest::Undone => {
                self.counts.undone += 1;
                self.undo(task.event);
                self.tasks.retain(|it| it.event != task.event);
            }
            Rest::Ends(given) => self.ends(&task, &given),
        }
    }

    fn undo(&mut self, event: u64) {
        for writes in &mut self.cells {
            let first = writes.iter().position(|it| it.0 == event);
            let mixed = first.is_some_and(|at| writes[at..].iter().any(|it| it.0 != event));
            self.counts.mixed += usize::from(mixed);
            writes.retain(|it| it.0 != event);
        }
    }

    fn ends(&mut self, task: &Task<'a>, given: &Given) {
        if task.single.is_some() {
            for other in &mut self.tasks {
                match other.wait {
                    Wait::Run(run) if run == task.number => {
                        other.wait = Wait::Go(Some(given.clone()));
                    }
                    Wait::Turn(run, func, input) if run == task.number => {
                        other.wait = Wait::Call(To::Fn(func), input);
                    }
                    _ => {}
                }
            }
        } else if let Some(&outer) = task.outers.first() {
            let at = self.tasks.iter().position(|it| it.number == outer);
            let it = &mut self.tasks[at.expect("it waits for its parts")];
            let own = it.parts.iter_mut().find(|part| part.0 == task.number);
            own.expect("it's one of them").1 = given.as_ref().map(|all| all[0]);
            let all: Option<Vec<i64>> = it.parts.iter().map(|part| part.1).collect();
            if given.is_none() || all.is_some() {
                it.wait = Wait::Go(Some(all));
                let before = self.tasks.len();
                self.tasks.retain(|it| !it.outers.contains(&outer));
                self.counts.cancelled += before - self.tasks.len();
            }
        } else {
            self.ended.push(task.number);
        }
    }

    /// What a call gave goes to the `let` that waits for it. A task that is only one call ends with it.
    fn gives(&mut self, task: &mut Task<'a>, given: Given) -> Option<Rest> {
        let Some((names, otherwise)) = task.lets.pop() else {
            return Some(Rest::Ends(given));
        };
        if let Some(values) = given {
            task.names.extend(names.iter().copied().zip(values));
            return None;
        }
        match otherwise {
            Else::Fail => self.leaves(task, None),
            Else::Undo if task.single.is_some() => {
                self.counts.singles_undone += 1;
                self.undo(task.number);
                self.leaves(task, None)
            }
            Else::Undo => Some(Rest::Undone),
            Else::Do(body) => {
                task.frames.push(Frame::Block(body, 0));
                None
            }
        }
    }

    /// The function that runs is over.
    fn leaves(&mut self, task: &mut Task<'a>, given: Given) -> Option<Rest> {
        while let Some(frame) = task.frames.pop() {
            match frame {
                Frame::Fn(_, _, true) => return self.gives(task, given),
                Frame::Fn(_, _, false) => return None,
                _ => {}
            }
        }
        Some(Rest::Ends(given))
    }

    /// Something that waits for a time.
    fn wait(&mut self, time: i64, then: Option<Given>) -> Rest {
        let call = self.number();
        Rest::Waits(Wait::Time(self.now + time, call, then))
    }

    fn call(&mut self, task: &mut Task<'a>, to: To, input: i64) -> Option<Rest> {
        let at = match to {
            To::Effect(at) => {
                let (given, time) = self.answers[at];
                return Some(self.wait(time, Some(given.map(|n| vec![n]))));
            }
            To::Fn(at) => at,
        };
        let func = &self.funcs[at];
        if func.kind != Kind::Single {
            task.frames
                .push(Frame::Fn(&func.body, 0, func.kind == Kind::Fails));
            task.names.insert(func.input, input);
            return None;
        }
        let mut runs = self.tasks.iter();
        if let Some(run) = runs.find(|it| it.single.is_some_and(|it| it.0 == at)) {
            let number = run.number;
            if run.single == Some((at, input)) {
                self.counts.joined += 1;
                return Some(Rest::Waits(Wait::Run(number)));
            }
            self.counts.turns += 1;
            return Some(Rest::Waits(Wait::Turn(number, at, input)));
        }
        let mut run = self.task(None);
        let number = run.number;
        run.single = Some((at, input));
        run.frames.push(Frame::Block(&func.body, 0));
        run.names.insert(func.input, input);
        self.tasks.push(run);
        Some(Rest::Waits(Wait::Run(number)))
    }

    /// Parts that can't pause run right away, so nothing else comes between them. The first that fails is the last.
    fn in_place(&mut self, task: &Task<'a>, calls: &'a [Call], inputs: &[i64]) -> Given {
        let mut all = vec![];
        for (call, &input) in calls.iter().zip(inputs) {
            let mut part = self.task(Some(task.event));
            let rest = self.call(&mut part, call.to, input);
            match rest.unwrap_or_else(|| self.steps(&mut part)) {
                Rest::Ends(given) => all.push(given?[0]),
                _ => unreachable!("it can't pause"),
            }
        }
        Some(all)
    }

    fn write(&mut self, task: &Task, at: usize, write: Wrote) {
        self.cells[at].push((task.event, write));
    }

    fn steps(&mut self, task: &mut Task<'a>) -> Rest {
        loop {
            self.work += 1;
            let Some(frame) = task.frames.last_mut() else {
                return Rest::Ends(Some(vec![]));
            };
            let (Frame::Block(body, at) | Frame::Fn(body, at, _) | Frame::For(_, _, _, body, at)) =
                frame;
            let body: &'a [Stmt] = body;
            let Some(stmt) = body.get(*at) else {
                match frame {
                    Frame::For(name, next, end, _, at) if *next < *end => {
                        task.names.insert(*name, *next);
                        *next += 1;
                        *at = 0;
                    }
                    _ => drop(task.frames.pop()),
                }
                continue;
            };
            *at += 1;
            let rest = match stmt {
                Stmt::Set(at, value) => {
                    let value = self.expr(task, value);
                    self.write(task, *at, Wrote::Set(Value::Int(value)));
                    None
                }
                Stmt::Add(at, value) => {
                    let more = self.expr(task, value);
                    self.write(task, *at, Wrote::More(more));
                    None
                }
                Stmt::Push(value) => {
                    let mut all = self.log();
                    all.push(self.expr(task, value));
                    self.write(task, LOG, Wrote::Set(Value::List(all)));
                    None
                }
                Stmt::Wait(time) => Some(self.wait(*time, None)),
                Stmt::Plain(at, input) => {
                    let input = self.expr(task, input);
                    self.call(task, To::Fn(*at), input)
                }
                Stmt::Let(names, calls, otherwise) => {
                    let inputs: Vec<i64> =
                        calls.iter().map(|it| self.expr(task, &it.input)).collect();
                    task.lets.push((names, otherwise));
                    let pauses = |call: &Call| match call.to {
                        To::Effect(_) => true,
                        To::Fn(at) => self.funcs[at].pauses,
                    };
                    if let [one] = &calls[..] {
                        self.call(task, one.to, inputs[0])
                    } else if !calls.iter().any(pauses) {
                        let given = self.in_place(task, calls, &inputs);
                        self.gives(task, given)
                    } else {
                        for (call, input) in calls.iter().zip(inputs) {
                            let mut part = self.task(Some(task.event));
                            part.outers = [&[task.number], &task.outers[..]].concat();
                            part.wait = Wait::Call(call.to, input);
                            task.parts.push((part.number, None));
                            self.tasks.push(part);
                        }
                        Some(Rest::Waits(Wait::Parts))
                    }
                }
                Stmt::If(left, right, yes, no) => {
                    let less = self.expr(task, left) < self.expr(task, right);
                    let body = if less { yes } else { no };
                    task.frames.push(Frame::Block(body, 0));
                    None
                }
                Stmt::For(name, count, body) => {
                    let end = body.len();
                    task.frames.push(Frame::For(*name, 0, *count, body, end));
                    None
                }
                Stmt::Return(value) => {
                    let given = value.iter().map(|it| self.expr(task, it)).collect();
                    self.leaves(task, Some(given))
                }
                Stmt::Fail => self.leaves(task, None),
            };
            if let Some(rest) = rest {
                return rest;
            }
        }
    }

    /// All that can go on do.
    fn settle(&mut self) {
        let ready = |it: &Task| matches!(it.wait, Wait::Go(_) | Wait::Call(..));
        while let Some(at) = self.tasks.iter().position(ready) {
            let mut task = self.tasks.remove(at);
            if let Wait::Go(Some(_)) = task.wait {
                task.parts.clear();
            }
            self.go(task);
        }
    }

    /// Everything that is due until then, in the order of the times and then of the calls.
    fn until(&mut self, time: i64) {
        loop {
            let due = self
                .tasks
                .iter()
                .enumerate()
                .filter_map(|(at, it)| match it.wait {
                    Wait::Time(due, call, _) if due <= time => Some((due, call, at)),
                    _ => None,
                });
            let Some((due, _, at)) = due.min() else {
                break;
            };
            self.now = due;
            let mut task = self.tasks.remove(at);
            if let Wait::Time(_, _, then) = task.wait {
                task.wait = Wait::Go(then);
            }
            self.go(task);
            self.settle();
        }
        self.now = time;
    }

    /// Gives whether it came to its end by now.
    fn event(&mut self, body: &'a [Stmt]) -> bool {
        let mut task = self.task(None);
        let number = task.number;
        task.frames.push(Frame::Block(body, 0));
        self.go(task);
        self.settle();
        self.until(self.now);
        self.ended.contains(&number)
    }
}

/// The app and what happened in it. Nothing when a loop makes it too long.
fn app(seed: u64) -> Option<(String, Counts)> {
    let mut maker = Maker {
        random: Random(seed),
        funcs: vec![],
        names: vec![],
        next: 0,
        kind: None,
        pauses: false,
        undoes: false,
    };
    for _ in 0..3 + maker.random.below(5) {
        maker.function();
    }
    let steps: Vec<Step> = (0..10).map(|_| maker.step()).collect();
    let funcs = maker.funcs;

    let mut out = START.to_string();
    for (at, func) in funcs.iter().enumerate() {
        let (word, gives) = match func.kind {
            Kind::Plain => ("", ""),
            Kind::Fails => ("", " -> int!"),
            Kind::Single => ("single ", " -> int!"),
        };
        writeln!(out, "{word}fn f{at}(v{}: int){gives} {{", func.input).unwrap();
        block(&func.body, 1, &mut out);
        out += "}\n";
    }
    out += "test \"it\" {\n  answer(effect0, 1)\n  answer(effect1, 2, after: 1ms)\n";

    let mut run = Run {
        funcs: &funcs,
        cells: vec![vec![(0, Wrote::Set(Value::Int(0)))]; CELLS.len()],
        tasks: vec![],
        answers: [(Some(1), 0), (Some(2), 1)],
        now: 0,
        next: 0,
        ended: vec![],
        work: 0,
        counts: Counts::default(),
    };
    run.cells.push(vec![(0, Wrote::Set(Value::List(vec![])))]);
    for (at, step) in steps.iter().enumerate() {
        match step {
            Step::Answer(effect, given, time) => {
                run.answers[*effect] = (*given, *time);
                let given = given.map_or("fail(\"no\")".into(), |n| n.to_string());
                writeln!(out, "  answer(effect{effect}, {given}, after: {time}ms)").unwrap();
                continue;
            }
            Step::Event(body) => {
                writeln!(out, "  let done{at} = event {{").unwrap();
                block(body, 2, &mut out);
                let done = if run.event(body) { "" } else { "!" };
                writeln!(out, "  }}\n  check({done}done{at})").unwrap();
            }
            Step::Move(time) => {
                writeln!(out, "  Clock.move({time}ms)").unwrap();
                run.until(run.now + time);
            }
        }
        for (at, name) in CELLS.iter().enumerate() {
            writeln!(out, "  check({name} == {})", run.int(at)).unwrap();
        }
        writeln!(out, "  check(log == {:?})", run.log()).unwrap();
        if run.work > 20_000 {
            return None;
        }
    }
    out += "}\n";
    Some((out, run.counts))
}

fn try_app(seed: u64) -> Option<Counts> {
    let (text, counts) = app(seed)?;
    let sources = [Source {
        name: "main",
        text: &text,
        plugin: false,
    }];
    let files = [("main", &*text)];
    let checked = check(&sources);
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    let app = checked.app.unwrap_or_else(|| panic!("{text}\n{shown}"));
    let test = app.decls.iter().position(|it| it.name == "it").unwrap();
    let mut built = build_to_run(&app, &[test]).unwrap_or_else(|errors| {
        let shown: String = errors.iter().map(|it| it.show_in(&files)).collect();
        panic!("{text}\n{shown}")
    });
    // Once with room for all, and once with so little that it cleans up all the time.
    for event in [1 << 20, 9216] {
        let limits = Limits {
            steps: 10_000_000,
            depth: 1000,
            copies: 10_000_000,
            bytes: 1 << 26,
            event,
        };
        let start = &built.runs[0].start;
        let mut time = MadeUp { left: 100_000 };
        match live::run(built.module.clone(), start, limits, &mut time) {
            Outcome::Gave(results) => {
                if let Some((place, _)) = built.failed(test, &results) {
                    let shown =
                        drip_compiler::show_place(&files, place.file, place.span, "It isn't so");
                    panic!("seed {seed}\n{text}\n{shown}");
                }
            }
            Outcome::Bug(failure) => panic!("seed {seed}\n{text}\n{failure}"),
            Outcome::Stopped => panic!("seed {seed}\n{text}\nit was stopped"),
            Outcome::TooLong(_) => panic!("seed {seed}\n{text}\nit never ends"),
            Outcome::Needs(effect) => panic!("seed {seed}\n{text}\nit needs {effect}"),
        }
    }
    Some(counts)
}

fn try_many(first: u64) {
    let all: Vec<Counts> = (0..400).filter_map(|at| try_app(first + at)).collect();
    assert!(all.len() > 350, "only {} are short enough", all.len());
    let sum = |of: fn(&Counts) -> usize| all.iter().filter(|it| of(it) > 0).count();
    let reached = [
        ("undone", sum(|it| it.undone)),
        ("a single undone", sum(|it| it.singles_undone)),
        ("joined", sum(|it| it.joined)),
        ("waited for a turn", sum(|it| it.turns)),
        ("cancelled", sum(|it| it.cancelled)),
        ("undone among others", sum(|it| it.mixed)),
    ];
    println!("of {} apps: {reached:?}", all.len());
    assert!(reached.iter().all(|it| it.1 >= 10), "{reached:?}");
}

#[test]
fn random_apps_1() {
    try_many(0x9e37_79b9_7f4a_7c15);
}

#[test]
fn random_apps_2() {
    try_many(0x2545_f491_4f6c_dd1d);
}
