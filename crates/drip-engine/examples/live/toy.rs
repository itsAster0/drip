//! Runs the instructions of the model in `model/Drip/Live.lean`, so that the same app runs there and here. It also stands in
//! for memory and the phone, and writes down what it hears in the form of docs/live.md.

#![allow(dead_code, reason = "the example and the tests each use a part of it")]

use drip_engine::live::{
    Cell, Code, End, Func, Live, Out, Outside, Rest, Root, Running, State, With,
};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// `r` and `a` are registers. `up` counts outwards: 0 is the scope of the task, 1 the one around it.
#[derive(Clone, Debug)]
pub enum Ins {
    /// r = n
    Num(usize, i64),
    /// r = a + n
    Add(usize, usize, i64),
    /// r, up, name of the state
    Read(usize, usize, u32),
    /// up, name of the state, a
    Write(usize, u32, usize),
    /// r, up, kind, key, name: state of the source with these inputs right inside that scope, or 0
    Peek(usize, usize, u32, u64, u32),
    /// r = a new record
    Make(usize),
    /// r = a.field
    Get(usize, usize, u32),
    /// a.field = r
    Set(usize, u32, usize),
    /// r = effect(a), and whether a failure means `else undo`. Without it, a failure gives 0.
    Call(usize, u32, usize, bool),
    /// r = the `single fn` of this name in the scope `up`, called with a
    Single(usize, u32, usize, usize, bool),
    /// r, a function and the register of its input for each part, and whether a failure means `else undo`. Then r is 1 and the
    /// answers are in the registers after it, or r is 0.
    Together(usize, Vec<(u32, usize)>, bool),
    /// up, kind, key
    Enter(usize, u32, u64),
    /// up, kind
    Exit(usize, u32),
    Done(usize),
    Fail,
    Bug,
    /// Not in the model. Calls code of the scope whose number is in a, as `account.page()` does.
    Into(usize),
    /// Back from there.
    Back,
}

/// A slot is a number times two, or a row times two and one.
pub fn number(n: i64) -> u64 {
    (n as u64) << 1
}

fn as_row(value: u64) -> Option<u32> {
    (value & 1 == 1).then_some((value >> 1) as u32)
}

fn as_number(value: u64) -> Option<i64> {
    (value & 1 == 0).then_some(value as i64 >> 1)
}

fn shown(value: u64) -> String {
    as_number(value).map_or("record".into(), |n| n.to_string())
}

#[derive(Clone, Debug, Default)]
pub struct Module {
    /// Kind of the scope, name, shape
    pub states: Vec<(u32, u32, u64)>,
    pub funcs: Vec<(u32, Vec<Ins>)>,
    /// The shape of what each function takes
    pub input: u64,
}

impl Module {
    fn code(&self) -> Code {
        let state = |&(kind, name, shape): &_| State { kind, name, shape };
        let func = |(name, _): &(u32, _)| Func {
            name: *name,
            input: self.input,
        };
        Code {
            states: self.states.iter().map(state).collect(),
            funcs: self.funcs.iter().map(func).collect(),
        }
    }
}

struct Frame {
    place: usize,
    regs: [u64; 8],
    into: usize,
    undo: bool,
}

#[derive(Default)]
pub struct Phone {
    modules: BTreeMap<u64, Rc<Module>>,
    /// Gets its number while it loads.
    new: Option<Rc<Module>>,
    pub state: BTreeMap<(u64, u32), u64>,
    rows: Vec<BTreeMap<u32, u64>>,
    frames: BTreeMap<u64, Frame>,
    said: Vec<Out>,
}

impl Phone {
    fn get(&self, cell: Cell) -> u64 {
        let value = match cell {
            Cell::State { scope, name } => self.state.get(&(scope, name)),
            Cell::Field { column, row } => self.rows[row as usize].get(&column),
        };
        value.copied().unwrap_or(0)
    }

    fn write(&mut self, task: &mut Running, cell: Cell, value: u64) {
        task.changes(cell, self.get(cell));
        self.set(cell, value);
    }

    fn go(&mut self, task: &mut Running, frame: &mut Frame) -> Rest {
        let module = self.modules[&task.version()].clone();
        let (_, code) = module
            .funcs
            .iter()
            .find(|f| f.0 == task.func())
            .expect("the function is there");
        loop {
            let ins = code.get(frame.place).cloned().unwrap_or(Ins::Done(0));
            frame.place += 1;
            let regs = &mut frame.regs;
            match ins {
                Ins::Num(r, n) => regs[r] = number(n),
                Ins::Add(r, a, n) => match as_number(regs[a]) {
                    Some(x) => regs[r] = number(x + n),
                    None => return Rest::End(End::Bug),
                },
                Ins::Read(r, up, name) => {
                    let scope = task.scope(up);
                    regs[r] = self.get(Cell::State { scope, name });
                }
                Ins::Peek(r, up, kind, key, name) => {
                    let found = task.live().find(task.scope(up), kind, number(key as i64));
                    regs[r] = found.map_or(0, |scope| self.get(Cell::State { scope, name }));
                }
                Ins::Write(up, name, a) => {
                    let scope = task.scope(up);
                    self.write(task, Cell::State { scope, name }, regs[a]);
                }
                Ins::Make(r) => {
                    regs[r] = (self.rows.len() as u64) << 1 | 1;
                    self.rows.push(BTreeMap::new());
                }
                Ins::Get(r, a, column) => match as_row(regs[a]) {
                    Some(row) => regs[r] = self.get(Cell::Field { column, row }),
                    None => return Rest::End(End::Bug),
                },
                Ins::Set(a, column, r) => match as_row(regs[a]) {
                    Some(row) => self.write(task, Cell::Field { column, row }, regs[r]),
                    None => return Rest::End(End::Bug),
                },
                Ins::Call(r, effect, a, undo) => {
                    let input = regs[a];
                    (frame.into, frame.undo) = (r, undo);
                    return Rest::Call { effect, input };
                }
                Ins::Single(r, func, up, a, undo) => {
                    let (scope, input) = (task.scope(up), regs[a]);
                    (frame.into, frame.undo) = (r, undo);
                    return Rest::Single { scope, func, input };
                }
                Ins::Together(r, parts, undo) => {
                    (frame.into, frame.undo) = (r, undo);
                    for (func, a) in parts {
                        task.part(func, regs[a]);
                    }
                    return Rest::Together;
                }
                Ins::Enter(up, kind, key) => {
                    task.open(self, task.scope(up), kind, key);
                }
                Ins::Exit(up, kind) => task.close(self, task.scope(up), kind),
                Ins::Done(a) => return Rest::End(End::Done(regs[a])),
                Ins::Fail => return Rest::End(End::Failed),
                Ins::Bug => return Rest::End(End::Bug),
                Ins::Into(a) => {
                    let scope = as_number(regs[a]).expect("the number of a scope");
                    if task.enter(scope as u64).is_err() {
                        return Rest::End(End::Stopped);
                    }
                }
                Ins::Back => task.leave(),
            }
        }
    }
}

impl Outside for Phone {
    fn run(&mut self, task: &mut Running, with: With) -> Rest {
        let mut frame = match (with, self.frames.remove(&task.number())) {
            (With::Start(input), None) => Frame {
                place: 0,
                regs: [input, 0, 0, 0, 0, 0, 0, 0],
                into: 0,
                undo: false,
            },
            (With::Answer(value), Some(mut frame)) => {
                frame.regs[frame.into] = value;
                frame
            }
            (With::Parts, Some(mut frame)) => {
                frame.regs[frame.into] = number(1);
                frame
            }
            (With::Failed, Some(frame)) if frame.undo => return Rest::End(End::Undone),
            (With::Failed, Some(mut frame)) => {
                frame.regs[frame.into] = 0;
                frame
            }
            _ => panic!("a task starts once, and gets answers after that"),
        };
        let rest = self.go(task, &mut frame);
        self.frames.insert(task.number(), frame);
        rest
    }

    fn part(&mut self, task: u64, place: u32, value: u64) {
        let frame = self.frames.get_mut(&task).expect("it waits");
        frame.regs[frame.into + 1 + place as usize] = value;
    }

    fn set(&mut self, cell: Cell, value: u64) {
        match cell {
            Cell::State { scope, name } => self.state.insert((scope, name), value),
            Cell::Field { column, row } => self.rows[row as usize].insert(column, value),
        };
    }

    fn same(&self, _: u32, a: u64, b: u64) -> bool {
        a == b
    }

    fn forget(&mut self, scope: u64, name: u32) {
        self.state.remove(&(scope, name));
    }

    fn unload(&mut self, version: u64) {
        self.modules.remove(&version).expect("it was loaded");
    }

    fn say(&mut self, out: Out) {
        match out {
            Out::Loaded { version } => {
                let new = self.new.take().expect("a module that loads");
                self.modules.insert(version, new);
            }
            Out::Ended { task, .. } => {
                self.frames.remove(&task);
            }
            _ => {}
        }
        self.said.push(out);
    }
}

/// An app that runs, and one method for each thing that can happen to it.
pub struct App {
    pub live: Live,
    pub phone: Phone,
}

impl App {
    pub fn new(module: Module) -> Self {
        let live = Live::new(module.code());
        let mut phone = Phone::default();
        phone.modules.insert(0, Rc::new(module));
        App { live, phone }
    }

    pub fn event(&mut self, scope: u64, func: u32, input: i64) {
        self.live.event(&mut self.phone, scope, func, number(input));
    }

    pub fn answer(&mut self, call: u64, answer: Option<i64>) {
        self.live.answer(&mut self.phone, call, answer.map(number));
    }

    pub fn refresh(&mut self, scope: u64, source: u32) {
        self.live.refresh(&mut self.phone, scope, source);
    }

    pub fn leave(&mut self, scope: u64, source: u32) {
        self.live.leave(&mut self.phone, scope, source);
    }

    pub fn source(&mut self, scope: u64, kind: u32, key: i64, shown: bool) -> Option<u64> {
        self.live
            .source(&mut self.phone, scope, kind, number(key), shown)
    }

    pub fn forget(&mut self, kept: usize) {
        self.live.forget(&mut self.phone, kept);
    }

    pub fn load(&mut self, module: Module, now: bool) {
        let code = module.code();
        self.phone.new = Some(Rc::new(module));
        self.live.load(&mut self.phone, code, now);
    }

    /// Moves every row that something still needs, and frees the rest.
    pub fn cleanup(&mut self) {
        let phone = &mut self.phone;
        let mut found = Vec::new();
        let mut find = |value: u64| found.extend(as_row(value));
        phone.state.values().for_each(|&v| find(v));
        phone
            .frames
            .values()
            .flat_map(|f| f.regs)
            .for_each(&mut find);
        self.live.roots(|root| match root {
            Root::Input { value, .. } | Root::Answer { value, .. } => find(*value),
            Root::Old { cell, value } => {
                find(*value);
                if let Cell::Field { row, .. } = cell {
                    find(u64::from(*row) << 1 | 1);
                }
            }
        });
        let mut needed = BTreeSet::new();
        while let Some(row) = found.pop() {
            if needed.insert(row) {
                found.extend(
                    phone.rows[row as usize]
                        .values()
                        .copied()
                        .filter_map(as_row),
                );
            }
        }
        // The last one becomes the first, so that nearly every row gets another number.
        let places: BTreeMap<u32, u32> = needed.iter().rev().copied().zip(0..).collect();
        let place = |value: &mut u64| {
            if let Some(row) = as_row(*value) {
                *value = u64::from(places[&row]) << 1 | 1;
            }
        };
        phone.rows = needed
            .iter()
            .rev()
            .map(|&row| std::mem::take(&mut phone.rows[row as usize]))
            .collect();
        phone
            .rows
            .iter_mut()
            .flat_map(BTreeMap::values_mut)
            .for_each(place);
        phone.state.values_mut().for_each(place);
        phone
            .frames
            .values_mut()
            .flat_map(|f| &mut f.regs)
            .for_each(place);
        self.live.roots(|root| match root {
            Root::Input { value, .. } | Root::Answer { value, .. } => place(value),
            Root::Old { cell, value } => {
                place(value);
                if let Cell::Field { row, .. } = cell {
                    *row = places[row];
                }
            }
        });
    }

    /// What the outside heard since the last time.
    pub fn said(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.phone.said)
    }

    pub fn rows(&self) -> usize {
        self.phone.rows.len()
    }

    /// Records inside `deep` others are only called so.
    pub fn value(&self, value: u64, deep: usize) -> String {
        match as_row(value) {
            Some(row) if deep > 0 => {
                let field =
                    |column| self.value(self.phone.get(Cell::Field { column, row }), deep - 1);
                format!("({} {})", field(20), field(21))
            }
            _ => shown(value),
        }
    }

    pub fn state(&self, scope: u64, name: u32) -> u64 {
        self.phone.get(Cell::State { scope, name })
    }

    /// Loaded versions, waiting tasks, and all state that a loaded version knows.
    pub fn text(&self, deep: usize) -> String {
        let code: Vec<_> = self.live.versions().map(|v| v.to_string()).collect();
        let tasks: Vec<_> = self.live.tasks().map(|(t, v)| format!("{t}@{v}")).collect();
        let mut state = Vec::new();
        for (scope, kind) in self.live.scopes() {
            let mut names = Vec::new();
            for version in self.live.versions() {
                for &(k, name, _) in &self.phone.modules[&version].states {
                    if k == kind && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            for name in names {
                let value = self.value(self.state(scope, name), deep);
                state.push(format!("{scope}.{name}={value}"));
            }
        }
        format!(
            "code {} | tasks {} | {}",
            or_dash(code, " "),
            or_dash(tasks, " "),
            state.join(" ")
        )
    }
}

fn or_dash(parts: Vec<String>, between: &str) -> String {
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(between)
    }
}

pub fn said_text(said: &[Out]) -> String {
    let text = |out: &Out| match *out {
        Out::Began { task, version } => format!("began {task} {version}"),
        Out::Start {
            call,
            effect,
            input,
        } => format!("start {call} {effect} {}", shown(input)),
        Out::Cancel { call } => format!("cancel {call}"),
        Out::Dropped { call } => format!("dropped {call}"),
        Out::Ended { task, end } => match end {
            End::Done(value) => format!("ended {task} done {}", shown(value)),
            End::Failed => format!("ended {task} failed"),
            End::Undone => format!("ended {task} undone"),
            End::Bug => format!("ended {task} bug"),
            End::Stopped => format!("ended {task} stopped"),
        },
        Out::Opened { scope } => format!("opened {scope}"),
        Out::Closed { scope } => format!("closed {scope}"),
        Out::Loaded { version } => format!("loaded {version}"),
        Out::Later => "later".into(),
        Out::Joined { task } => format!("joined {task}"),
        Out::Refused => "refused".into(),
    };
    or_dash(said.iter().map(text).collect(), ", ")
}
