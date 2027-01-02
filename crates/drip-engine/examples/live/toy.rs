//! Runs the instructions of the model in `model/Drip/Live.lean`, so that the same app runs there and here. It stands in for the
//! interpreter, with made-up steps, and writes down what the outside hears in the form of docs/live.md.

#![allow(dead_code, reason = "the example and the tests each use a part of it")]

use drip_code::border::{
    Cell, Code, Engine, Interpreter, Kept, Kind, More, Rest, Row, Source, Start, State, Value,
};
use drip_code::told;
use drip_code::views::{Draws, Held, Told};
use drip_code::{
    Checked, Field, Func, Is, Op, Place, Record, Scope, ScopeState, Shape, Type, check,
};
use drip_engine::live::{APP, End, Live, Out, Outside};
use drip_engine::saved::Saved;
use drip_engine::window::{Letters, Window};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::LazyLock;

/// What a function says about the screens. The number in the register is the view, or the answer of `Back`.
#[derive(Clone, Copy, Debug)]
pub enum Tells {
    Go,
    Open,
    /// Right before a [`Call`](Ins::Call) of [`ANSWERS`]
    Ask,
    Back,
}

impl Tells {
    /// The name of the effect
    fn name(self) -> &'static str {
        match self {
            Tells::Go => "screen.go",
            Tells::Open => "screen.open",
            Tells::Ask => "screen.ask",
            Tells::Back => "screen.back",
        }
    }
}

/// The event of the button of the phone, as bytes
const BACK: u8 = 8;

/// The effect that waits until a screen gives its answer
pub const ANSWERS: u32 = 100;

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
    /// up, name of the state, a: adds it, as `+=` does
    More(usize, u32, usize),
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
    /// up, kind, key: forgets what is saved for it, and closes it
    Forget(usize, u32, u64),
    Done(usize),
    Fail,
    Bug,
    /// Not in the model. Calls code of the scope whose number is in a, as `account.page()` does.
    Into(usize),
    /// Back from there.
    Back,
    /// Takes back all that the event changed, and goes on.
    Undo,
    /// Ends the whole event. What it changed stays.
    Quit,
    /// What, a
    Tell(Tells, usize),
}

/// The mark of a slot with a row. All others are numbers, as the engine writes them too.
const ROW: u64 = 1 << 62;

pub fn number(n: i64) -> u64 {
    n.cast_unsigned()
}

// Unlike typed apps, a random app can undo a number back to a record under a later +=.
// The model's Val.plus leaves a record alone. Keep its index above the low word so the
// small signed additions of these apps cannot change it when the engine replays them.
fn record(row: u64) -> u64 {
    assert!(row < 1 << 30);
    ROW | (row << 32) | (1 << 31)
}

fn as_row(value: u64) -> Option<u32> {
    (value >> 62 == ROW >> 62).then_some(((value ^ ROW) >> 32) as u32)
}

fn as_number(value: u64) -> Option<i64> {
    as_row(value).is_none().then_some(value.cast_signed())
}

fn shown(value: u64) -> String {
    as_number(value).map_or("record".into(), |n| n.to_string())
}

/// A record with fields 20 and 21, which are numbers
pub const CARD: u64 = 2;

/// A source that the engine looks after, with the names of its states. The first one is the value, and the function that fetches it.
/// `updated` is one number here: 0 when it was never fetched, less when it was given by hand, and else the time.
#[derive(Clone, Debug)]
pub struct Managed {
    pub kind: u32,
    pub name: u32,
    pub updated: u32,
    pub old: u32,
    pub loading: u32,
    pub fresh: Option<u32>,
    pub keep: Option<u32>,
}

/// What a screen shows: sources of the app, and buttons, each with the function of the app that it starts.
#[derive(Clone, Debug)]
pub struct View {
    pub name: u32,
    pub shows: Vec<u32>,
    pub buttons: Vec<u32>,
}

/// Added to the number of a view, it stands for the function that `go` gets. All smaller ones are functions of buttons.
const SHOWS: u64 = 1 << 20;

/// What a run does that only tells
enum Draw {
    /// Which view a screen shows
    Names(u32),
    View(u64, u32),
}

#[derive(Clone, Debug, Default)]
pub struct Module {
    /// Kind of the scope, name, shape. In a `saved`, shape [`CARD`] is a record and all others are numbers.
    pub states: Vec<(u32, u32, u64)>,
    pub funcs: Vec<(u32, Vec<Ins>)>,
    /// The shape of what each function takes
    pub input: u64,
    /// The functions with `after`: kind of the scope, name
    pub after: Vec<(u32, u32)>,
    /// The same for `every`
    pub every: Vec<(u32, u32)>,
    /// Kind, name and first value of a state, or none when working it out has a bug. All others start as zero.
    pub firsts: Vec<(u32, u32, Option<i64>)>,
    /// Kinds of scopes that this version doesn't have
    pub gone: Vec<u32>,
    /// The key of a scope whose first values have a bug
    pub bad: Option<u64>,
    /// The names of states that are `saved`
    pub saved: Vec<u32>,
    pub sources: Vec<Managed>,
    /// Kinds of scopes of which many are open at once
    pub many: Vec<u32>,
    pub views: Vec<View>,
}

enum Next {
    Go,
    /// `else undo`
    Undo,
    Over(Rest),
}

/// How a task that is done ended.
#[derive(Clone, Copy, PartialEq)]
enum Result {
    Good(u64),
    Failed,
    /// Failed after it took back everything
    Undone,
}

struct Frame {
    version: u64,
    func: u32,
    scope: u64,
    /// Scopes whose functions it's in right now, called from outside of them.
    inside: Vec<u64>,
    place: usize,
    regs: [u64; 8],
    /// What it began with, for a run of a `single fn`
    input: Option<u64>,
    next: Next,
    into: usize,
    undo: bool,
    /// Function and input of the `Single` or of each part that it waits for, or the input of the effect
    wanted: Vec<(u32, u64)>,
    single: u64,
    result: Option<Result>,
    /// For a part: the task that waits for it, and the place there.
    around: Option<(u64, u32)>,
}

impl Frame {
    /// Goes on with a value, or after a failure.
    fn got(&mut self, value: Option<u64>) {
        self.wanted.clear();
        match value {
            None if self.undo => self.next = Next::Undo,
            value => self.regs[self.into] = value.unwrap_or(0),
        }
    }
}

/// The numbers of a test's states and functions are their own names, and all are below this. The other names come after them.
const OWN: usize = 10_000;

#[derive(Default)]
pub struct Toy {
    modules: BTreeMap<u64, Rc<Module>>,
    /// Gets its number while it loads.
    new: Option<Rc<Module>>,
    names: Vec<String>,
    /// Kind, name and shape of each state. Its place is its number.
    cells: Vec<(u32, u32, u64)>,
    /// The first of each state that is a Bool
    flags: BTreeSet<u32>,
    /// The first of each `updated`, which has two values for the engine. The one number is in the first.
    times: BTreeSet<u32>,
    state: BTreeMap<(u64, u32), u64>,
    rows: Vec<Option<BTreeMap<u32, u64>>>,
    /// Parent, kind and key of each scope that isn't closed yet
    scopes: BTreeMap<u64, (u64, u32, u64)>,
    /// Those of them that a `Forget` closed. The interpreter hears that only when no task runs.
    forgotten: BTreeSet<u64>,
    /// The kinds of scopes that hold a source with inputs
    sources: BTreeSet<u32>,
    frames: BTreeMap<u64, Frame>,
    /// How each task ended that was ever done
    results: BTreeMap<u64, Result>,
    drawing: BTreeMap<u64, Draw>,
    /// The numbers that drawing took. The model has none for it.
    drawn: BTreeSet<u64>,
}

impl Toy {
    fn get(&self, cell: Cell) -> u64 {
        let value = match cell {
            Cell::State { scope, value } => self.state.get(&(scope, value)),
            Cell::Field { column, row } => self.row(row).get(&column),
        };
        value.copied().unwrap_or(0)
    }

    fn row(&self, row: u32) -> &BTreeMap<u32, u64> {
        self.rows[row as usize].as_ref().expect("nobody freed it")
    }

    fn write(&mut self, engine: &mut impl Engine, cell: Cell, value: u64) {
        engine.changes(cell, self.get(cell), None);
        self.set(cell, value);
    }

    fn outside(value: u64) -> Value {
        match as_row(value) {
            Some(row) => Value::Row(Row { record: 0, row }),
            None => Value::Int(as_number(value).expect("a number")),
        }
    }

    fn keep(&mut self, kept: &Kept) -> u64 {
        let first = self.rows.len() as u64;
        let slot = |value: &Value| match value {
            Value::Nil => 0,
            Value::Int(n) => number(*n),
            Value::Kept(at) => record(first + u64::from(*at)),
            _ => panic!("no such value here"),
        };
        for fields in &kept.rows {
            let fields = [20, 21].into_iter().zip(fields);
            let row = fields.map(|(column, v)| (column, slot(v))).collect();
            self.rows.push(Some(row));
        }
        slot(&kept.values[0])
    }

    /// All are 0, apart from what the phone kept.
    fn first_values(&mut self, scope: u64, engine: &impl Engine) {
        let kind = self.scopes[&scope].1;
        for first in 0..self.cells.len() as u32 {
            let (state_kind, name, _) = self.cells[first as usize];
            if state_kind == kind
                && self.modules.values().any(|m| m.saved.contains(&name))
                && !self.state.contains_key(&(scope, first))
                && let Some(kept) = engine.saved(scope, first)
            {
                let value = self.keep(kept);
                self.state.insert((scope, first), value);
            }
        }
    }

    fn cell(&self, version: u64, scope: u64, name: u32) -> Option<Cell> {
        let &(_, kind, _) = self.scopes.get(&scope)?;
        let states = &self.modules[&version].states;
        let state = states.iter().find(|s| (s.0, s.1) == (kind, name))?;
        let value = self.cells.iter().position(|c| c == state)? as u32;
        Some(Cell::State { scope, value })
    }

    fn up(&self, frame: &Frame, up: usize) -> u64 {
        let own = *frame.inside.last().unwrap_or(&frame.scope);
        (0..up).fold(own, |scope, _| self.scopes[&scope].0)
    }

    /// The scope with this parent, kind and key that no `Forget` closed
    fn find(&self, wanted: (u64, u32, u64)) -> Option<u64> {
        let mut scopes = self.scopes.iter();
        let found = scopes.find(|&(it, what)| *what == wanted && !self.forgotten.contains(it));
        found.map(|it| *it.0)
    }

    /// Whether the scope is still open. The interpreter only hears that it closed when no task runs.
    fn is_open(&self, engine: &impl Engine, scope: u64) -> bool {
        scope == APP
            || self.scopes.get(&scope).is_some_and(|&(parent, kind, _)| {
                let open = engine.current(parent, kind) == Some(scope);
                open && self.is_open(engine, parent)
            })
    }

    fn go(&mut self, frame: &mut Frame, engine: &mut impl Engine) -> Rest {
        match frame.next {
            Next::Go => {}
            Next::Undo => {
                // Whoever waits for a run of a `single fn` gets the failure.
                frame.next = Next::Over(if frame.input.is_some() {
                    frame.result = Some(Result::Undone);
                    Rest::Done
                } else {
                    Rest::Stopped
                });
                return Rest::Undo;
            }
            Next::Over(rest) => return rest,
        }
        let module = self.modules[&frame.version].clone();
        let mut funcs = module.funcs.iter();
        let (_, code) = funcs.find(|f| f.0 == frame.func).expect("it's there");
        loop {
            let ins = code.get(frame.place).cloned().unwrap_or(Ins::Done(0));
            frame.place += 1;
            match ins {
                Ins::Num(r, n) => frame.regs[r] = number(n),
                Ins::Add(r, a, n) => match as_number(frame.regs[a]) {
                    Some(x) => frame.regs[r] = number(x + n),
                    None => return Rest::Bug,
                },
                Ins::Read(r, up, name) => {
                    let cell = self.cell(frame.version, self.up(frame, up), name);
                    frame.regs[r] = self.get(cell.expect("the state is there"));
                }
                Ins::Peek(r, up, kind, key, name) => {
                    let parent = self.up(frame, up);
                    let wanted = (parent, kind, number(key as i64));
                    let found = self.find(wanted).filter(|_| self.is_open(engine, parent));
                    let cell = found.and_then(|scope| self.cell(frame.version, scope, name));
                    frame.regs[r] = cell.map_or(0, |cell| self.get(cell));
                }
                Ins::Write(up, name, a) => {
                    let cell = self.cell(frame.version, self.up(frame, up), name);
                    self.write(engine, cell.expect("the state is there"), frame.regs[a]);
                }
                Ins::More(up, name, a) => {
                    let cell = self.cell(frame.version, self.up(frame, up), name);
                    let cell = cell.expect("the state is there");
                    // Only numbers can be added.
                    let (old, more) = (self.get(cell), as_number(frame.regs[a]));
                    let (Some(_), Some(more)) = (as_number(old), more) else {
                        return Rest::Bug;
                    };
                    let more = More::Int(more);
                    engine.changes(cell, old, Some(more));
                    self.set(cell, more.on(old));
                }
                Ins::Make(r) => {
                    frame.regs[r] = record(self.rows.len() as u64);
                    self.rows.push(Some(BTreeMap::new()));
                }
                Ins::Get(r, a, column) => match as_row(frame.regs[a]) {
                    Some(row) => frame.regs[r] = self.get(Cell::Field { column, row }),
                    None => return Rest::Bug,
                },
                Ins::Set(a, column, r) => match as_row(frame.regs[a]) {
                    Some(row) => self.write(engine, Cell::Field { column, row }, frame.regs[r]),
                    None => return Rest::Bug,
                },
                Ins::Call(r, effect, a, undo) => {
                    (frame.into, frame.undo) = (r, undo);
                    frame.wanted = vec![(effect, frame.regs[a])];
                    return Rest::Ask { effect };
                }
                Ins::Single(r, start, up, a, undo) => {
                    let scope = self.up(frame, up);
                    (frame.into, frame.undo, frame.single) = (r, undo, scope);
                    frame.wanted = vec![(start, frame.regs[a])];
                    return Rest::Single { start, scope };
                }
                Ins::Together(r, parts, undo) => {
                    (frame.into, frame.undo) = (r, undo);
                    let input = |(func, a): (u32, usize)| (func, frame.regs[a]);
                    frame.wanted = parts.into_iter().map(input).collect();
                    let parts = frame.wanted.len() as u32;
                    return Rest::Together { parts };
                }
                Ins::Enter(up, kind, key) => {
                    let parent = self.up(frame, up);
                    return Rest::Open { parent, kind, key };
                }
                Ins::Exit(up, kind) => {
                    // In the model this is a step also when nothing is open there. No scope has the number 0.
                    let scope = engine.current(self.up(frame, up), kind).unwrap_or(0);
                    return Rest::Close { scope };
                }
                Ins::Forget(up, kind, key) => {
                    let (parent, key) = (self.up(frame, up), number(key as i64));
                    self.forgotten.extend(self.find((parent, kind, key)));
                    return Rest::Forget { parent, kind, key };
                }
                Ins::Done(a) => {
                    let value = frame.regs[a];
                    // A source is fetched by the function with its name, which sets it at the end.
                    if let Some(cell) = self.cell(frame.version, frame.scope, frame.func) {
                        self.write(engine, cell, value);
                    }
                    frame.result = Some(Result::Good(value));
                    return Rest::Done;
                }
                Ins::Fail => {
                    frame.result = Some(Result::Failed);
                    return Rest::Done;
                }
                Ins::Bug => return Rest::Bug,
                Ins::Into(a) => {
                    let scope = as_number(frame.regs[a]).expect("the number of a scope");
                    if !self.scopes.contains_key(&(scope as u64)) {
                        return Rest::Stopped;
                    }
                    frame.inside.push(scope as u64);
                }
                Ins::Back => {
                    frame.inside.pop();
                }
                Ins::Undo => return Rest::Undo,
                Ins::Tell(what, a) => {
                    let view = if matches!(what, Tells::Back) {
                        0
                    } else {
                        SHOWS
                    };
                    let input = as_number(frame.regs[a]).map_or(Told::Nil, |n| {
                        Told::Held(Held {
                            ty: 0,
                            value: view + number(n),
                        })
                    });
                    let effect = self.name(what.name());
                    engine.tells(effect, &mut std::iter::once((told::go::SCREEN, input)));
                }
                Ins::Quit => return Rest::Stopped,
            }
        }
    }

    /// Runs what only tells.
    fn draw(&mut self, draw: &Draw, engine: &mut impl Engine) {
        let (version, view) = match *draw {
            Draw::Names(view) => {
                let effect = self.name(&format!("view {view}"));
                return engine.tells(effect, &mut std::iter::once((told::SITE, Told::Int(0))));
            }
            Draw::View(version, view) => (version, view),
        };
        let module = self.modules[&version].clone();
        let view = module.views.iter().find(|it| it.name == view);
        let view = view.expect("only what is there is drawn");
        for &source in &view.shows {
            if module.sources.iter().any(|it| it.name == source) {
                engine.reads(self.cell(version, APP, source).expect("its value"));
            }
        }
        let name = format!("page {}", view.name);
        let text = [
            (told::SITE, Told::Int(-1)),
            (told::text::VALUE, Told::Text(&name)),
        ];
        engine.tells(self.name("draw.text"), &mut text.into_iter());
        for &func in &view.buttons {
            let held = Told::Held(Held {
                ty: 0,
                value: func.into(),
            });
            let name = format!("button {func}");
            let button = [
                (told::SITE, Told::Int(func.into())),
                (told::button::LABEL, Told::Text(&name)),
                (told::button::RUN, held),
            ];
            engine.tells(self.name("draw.button"), &mut button.into_iter());
        }
    }

    /// Gives every state that isn't there yet its first value, that of the newest version. Counts those with a bug.
    fn start_states(&mut self, scope: u64, kind: u32) -> usize {
        let mut bugs = 0;
        for module in self.modules.values().rev() {
            for state in module.states.iter().filter(|s| s.0 == kind) {
                let first = module.firsts.iter().find(|f| (f.0, f.1) == (kind, state.1));
                bugs += usize::from(first.is_some_and(|f| f.2.is_none()));
                let value = first.and_then(|f| f.2).map_or(0, number);
                let at = self.cells.iter().position(|c| c == state);
                let at = at.expect("it got its place at the load") as u32;
                self.state.entry((scope, at)).or_insert(value);
            }
        }
        bugs
    }

    fn add(&mut self, task: u64, version: u64, func: u32, scope: u64, input: u64) -> &mut Frame {
        let frame = Frame {
            version,
            func,
            scope,
            inside: Vec::new(),
            place: 0,
            regs: [input, 0, 0, 0, 0, 0, 0, 0],
            input: None,
            next: Next::Go,
            into: 0,
            undo: false,
            wanted: Vec::new(),
            single: 0,
            result: None,
            around: None,
        };
        assert!(self.frames.insert(task, frame).is_none(), "a new number");
        self.frames.get_mut(&task).unwrap()
    }

    /// The engine looks after a source with this name.
    fn manages(&self, name: u32) -> bool {
        let newest = self.modules.values().next_back();
        newest.is_some_and(|it| it.sources.iter().any(|s| s.name == name))
    }

    /// What the function of a source gets
    fn inputs_of(&self, scope: u64) -> u64 {
        let (_, kind, key) = self.scopes[&scope];
        if self.sources.contains(&kind) { key } else { 0 }
    }

    fn result(&self, task: u64) -> Result {
        self.frames[&task].result.expect("it's done")
    }

    fn frame(&mut self, task: u64) -> &mut Frame {
        self.frames.get_mut(&task).expect("it's there")
    }
}

impl Interpreter for Toy {
    fn name(&mut self, text: &str) -> u32 {
        let at = self.names.iter().position(|n| n == text);
        let at = at.unwrap_or_else(|| {
            self.names.push(text.into());
            self.names.len() - 1
        });
        (OWN + at) as u32
    }

    fn text(&self, name: u32) -> &str {
        static NUMBERS: LazyLock<Vec<String>> =
            LazyLock::new(|| (0..OWN).map(|n| format!("number {n}")).collect());
        let name = name as usize;
        NUMBERS.get(name).unwrap_or_else(|| &self.names[name - OWN])
    }

    fn load(&mut self, version: u64, _: Checked) -> Code {
        let module = self.new.take().expect("a module that loads");
        let own = module.states.iter().map(|state| state.1);
        let mut own = own.chain(module.funcs.iter().map(|func| func.0));
        assert!(own.all(|number| (number as usize) < OWN));
        let kinds = (1..10).filter(|k| !module.gone.contains(k));
        let kinds = kinds.map(|kind| Kind {
            kind,
            name: self.name(&format!("kind {kind}")),
            parent: 0,
            many: module.many.contains(&kind),
        });
        let kinds = kinds.collect();
        let state = |state: &(u32, u32, u64)| {
            let all = &module.sources;
            let is_time = all.iter().any(|s| s.updated == state.1);
            let known = self.cells.iter().position(|c| c == state);
            let first = known.unwrap_or_else(|| {
                self.cells.push(*state);
                let first = self.cells.len() - 1;
                if is_time {
                    self.cells.push((u32::MAX, state.1, state.2));
                    self.times.insert(first as u32);
                }
                if all.iter().any(|s| [s.old, s.loading].contains(&state.1)) {
                    self.flags.insert(first as u32);
                }
                first
            });
            State {
                kind: state.0,
                name: state.1,
                first: first as u32,
                count: 1 + u32::from(is_time),
            }
        };
        let states: Vec<State> = module.states.iter().map(state).collect();
        let first = |name| states.iter().find(|s| s.name == name).unwrap().first;
        let source = |s: &Managed| Source {
            kind: s.kind,
            fetch: s.name,
            value: first(s.name),
            updated: first(s.updated),
            old: first(s.old),
            loading: first(s.loading),
            error: first(s.name),
            fresh: s.fresh.map(first),
            keep: s.keep.map(first),
            seen_updated: None,
            seen_loading: None,
            changed: vec![],
        };
        let sources = module.sources.iter().map(source).collect();
        let of = |all: &[(u32, u32)], name| all.iter().find(|a| a.1 == name).map(|a| a.0);
        let start = |&(name, _): &(u32, _)| Start {
            name,
            kind: (of(&module.after, name).or(of(&module.every, name))).unwrap_or(0),
            inputs: module.input as u32,
            after: of(&module.after, name).is_some(),
            every: of(&module.every, name).is_some(),
        };
        let mut starts: Vec<Start> = module.funcs.iter().map(start).collect();
        starts.extend(module.views.iter().map(|view| Start {
            name: self.name(&format!("view {}", view.name)),
            kind: 0,
            inputs: 0,
            after: false,
            every: false,
        }));
        let code = Code {
            kinds,
            states,
            starts,
            sources,
        };
        self.modules.insert(version, module);
        code
    }

    fn unload(&mut self, version: u64) {
        self.modules.remove(&version).expect("it was loaded");
        assert!(self.frames.values().all(|f| f.version != version));
    }

    fn open(
        &mut self,
        scope: u64,
        parent: u64,
        kind: u32,
        key: u64,
        engine: &mut impl Engine,
    ) -> bool {
        self.scopes.insert(scope, (parent, kind, key));
        self.first_values(scope, engine);
        self.start_states(scope, kind) == 0 && self.modules.values().all(|m| m.bad != Some(key))
    }

    fn fill(&mut self, engine: &mut impl Engine) -> usize {
        let scopes: Vec<_> = self.scopes.iter().map(|(&s, about)| (s, about.1)).collect();
        let mut bugs = 0;
        for (scope, kind) in scopes {
            self.first_values(scope, engine);
            bugs += self.start_states(scope, kind);
        }
        bugs
    }

    fn close(&mut self, scope: u64) {
        self.scopes.remove(&scope).expect("it was open");
        self.forgotten.remove(&scope);
        self.state.retain(|&(s, _), _| s != scope);
    }

    fn set(&mut self, cell: Cell, value: u64) {
        match cell {
            Cell::State { scope, value: at } => {
                assert!(self.scopes.contains_key(&scope), "the scope is there");
                // The engine sets whether it was fetched, and then when.
                let second = at > 0 && self.times.contains(&(at - 1));
                self.state.insert((scope, at - u32::from(second)), value);
            }
            Cell::Field { column, row } => {
                let row = self.rows[row as usize].as_mut();
                row.expect("nobody freed it").insert(column, value);
            }
        }
    }

    fn forget(&mut self, scope: u64, first: u32) {
        self.state.remove(&(scope, first));
    }

    fn key_values(&self, key: u64) -> Vec<Value> {
        vec![Value::Int(key as i64)]
    }

    fn state_values(&self, scope: u64, first: u32) -> Option<Vec<Value>> {
        let shape = self.cells[first as usize].2;
        let value = self.get(Cell::State {
            scope,
            value: first,
        });
        if self.flags.contains(&first) {
            return Some(vec![Value::Bool(as_number(value) != Some(0))]);
        }
        if self.times.contains(&first) {
            let time = as_number(value).expect("a time");
            return Some(vec![Value::Bool(time > 0), Value::Int(time.abs())]);
        }
        // Without a value, a record is the one that nobody may write.
        Some(vec![match value {
            0 if shape == CARD => Value::Nil,
            value => Toy::outside(value),
        }])
    }

    fn row_values(&self, row: Row) -> Option<Vec<Value>> {
        let field = |column| {
            self.get(Cell::Field {
                column,
                row: row.row,
            })
        };
        Some([20, 21].map(|column| Toy::outside(field(column))).into())
    }

    fn record(&self, _: u32) -> u32 {
        0
    }

    fn default_value(&mut self, _: u64, _: u32, _: &mut impl Engine) -> Option<Vec<Value>> {
        unreachable!("no field has one here")
    }

    fn turn(&mut self, _: u64, _: u32, _: &Kept, _: &mut impl Engine) -> Option<Kept> {
        unreachable!("no type changes here")
    }

    fn begin(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        inputs: Vec<Value>,
    ) -> bool {
        let input = match inputs[..] {
            [] => self.inputs_of(scope),
            [Value::Int(n)] => number(n),
            _ => return false,
        };
        // A `get()` can wait for it, so it always ends with a result.
        let managed = self.manages(start).then_some(input);
        self.add(task, version, start, scope, input).input = managed;
        true
    }

    fn begin_single(&mut self, task: u64, caller: u64) {
        let caller = &self.frames[&caller];
        let (version, scope, (func, input)) = (caller.version, caller.single, caller.wanted[0]);
        let input = if self.manages(func) {
            self.inputs_of(scope)
        } else {
            input
        };
        self.add(task, version, func, scope, input).input = Some(input);
    }

    fn begin_part(&mut self, task: u64, caller: u64, part: u32) {
        let frame = &self.frames[&caller];
        let (func, input) = frame.wanted[part as usize];
        // In the model a part is in all scopes that the task around it is in.
        let (version, scope, inside) = (frame.version, frame.scope, frame.inside.clone());
        let new = self.add(task, version, func, scope, input);
        (new.inside, new.around) = (inside, Some((caller, part)));
    }

    fn run(&mut self, task: u64, _: &mut u64, engine: &mut impl Engine) -> Rest {
        if let Some(draw) = self.drawing.remove(&task) {
            self.draw(&draw, engine);
            return Rest::Done;
        }
        let mut frame = self.frames.remove(&task).expect("it's there");
        assert!(frame.wanted.is_empty(), "it got what it waited for");
        assert!(frame.result.is_none() || matches!(frame.next, Next::Over(_)));
        let rest = self.go(&mut frame, engine);
        if rest == Rest::Done {
            self.results.insert(task, frame.result.expect("it's done"));
            frame.regs = [0; 8];
        }
        self.frames.insert(task, frame);
        rest
    }

    fn inside(&self, task: u64) -> Vec<u64> {
        let frame = &self.frames[&task];
        let all = std::iter::once(&frame.scope).chain(&frame.inside);
        all.copied().filter(|&s| s != APP).collect()
    }

    fn free(&mut self, task: u64) {
        if !self.drawn.contains(&task) {
            self.frames.remove(&task).expect("it's freed once");
        }
    }

    fn asked(&self, task: u64) -> Vec<Value> {
        let (_, input) = self.frames[&task].wanted[0];
        vec![as_number(input).map_or(Value::Record(Vec::new()), Value::Int)]
    }

    fn asked_packed(
        &self,
        _: u64,
        _: usize,
    ) -> std::result::Result<drip_code::pack::Packed, drip_code::Bug> {
        unreachable!("the model has no workers")
    }

    fn answer(&mut self, task: u64, results: Vec<Value>) -> bool {
        let is_screen = self.frames[&task].wanted[0].0 == ANSWERS;
        let value = match results[..] {
            [Value::Nil] if is_screen => None,
            [Value::Bool(true), _] => None,
            [Value::Bool(false), Value::Int(n)] => Some(number(n)),
            _ => return false,
        };
        self.frame(task).got(value);
        true
    }

    fn answer_packed(&mut self, _: u64, _: drip_code::pack::Packed) -> bool {
        unreachable!("the model has no workers")
    }

    fn answer_held(&mut self, task: u64, answer: Held) -> bool {
        self.frame(task).got(Some(answer.value));
        true
    }

    fn opened(&mut self, _: u64, scope: u64) {
        assert!(self.scopes.contains_key(&scope));
    }

    /// Two records are compared too, because the model does it.
    fn same(&self, run: u64, caller: u64) -> bool {
        let run = &self.frames[&run];
        self.manages(run.func) || run.input == Some(self.frames[&caller].wanted[0].1)
    }

    fn pass(&mut self, run: u64, caller: u64) {
        let value = match self.result(run) {
            Result::Good(value) => Some(value),
            _ => None,
        };
        self.frame(caller).got(value);
    }

    fn failed(&self, part: u64) -> bool {
        !matches!(self.result(part), Result::Good(_))
    }

    fn join(&mut self, parts: &[Option<u64>], caller: u64) {
        assert_eq!(parts.len(), self.frames[&caller].wanted.len());
        let mut good = true;
        for (place, part) in parts.iter().enumerate() {
            // The model leaves what is in the register of one that was stopped.
            match part.map(|part| self.result(part)) {
                Some(Result::Good(value)) => {
                    let frame = self.frame(caller);
                    frame.regs[frame.into + 1 + place] = value;
                }
                _ => good = false,
            }
        }
        self.frame(caller).got(good.then_some(number(1)));
    }

    /// Frees every row that nothing needs.
    fn clean(&mut self, _: usize, engine: &impl Engine) -> bool {
        let mut found: Vec<u32> = Vec::new();
        engine.notes(&mut |cell, old| {
            found.extend(as_row(old));
            if let Cell::Field { row, .. } = cell {
                found.push(row);
            }
        });
        engine.rows(&mut |row| found.push(row.row));
        found.extend(self.state.values().copied().filter_map(as_row));
        // The result of a part that is done takes the place of what its register held.
        let mut taken = BTreeSet::new();
        for frame in self.frames.values() {
            if let (Some((caller, place)), Some(Result::Good(value))) = (frame.around, frame.result)
            {
                taken.insert((caller, self.frames[&caller].into + 1 + place as usize));
                found.extend(as_row(value));
            }
        }
        for (&task, frame) in &self.frames {
            let regs = frame.regs.iter().enumerate();
            let regs = regs.filter(|(at, _)| !taken.contains(&(task, *at)));
            found.extend(regs.filter_map(|(_, &value)| as_row(value)));
            found.extend(frame.input.and_then(as_row));
        }
        let mut needed = BTreeSet::new();
        while let Some(row) = found.pop() {
            if needed.insert(row) {
                found.extend(self.row(row).values().copied().filter_map(as_row));
            }
        }
        for (at, row) in self.rows.iter_mut().enumerate() {
            if !needed.contains(&(at as u32)) {
                *row = None;
            }
        }
        false
    }
}

impl Draws for Toy {
    fn begin_held(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        held: &[Held],
        _: Vec<Value>,
    ) -> bool {
        let view = self.text(start).strip_prefix("view ");
        let draw = match (view, held) {
            (Some(view), _) => Draw::View(version, view.parse().expect("its number")),
            // The function of a button. It can be gone by now.
            (None, &[Held { value, .. }]) if value < SHOWS => {
                let func = value as u32;
                let there = self.modules[&version].funcs.iter().any(|f| f.0 == func);
                if there {
                    self.add(task, version, func, scope, 0);
                }
                return there;
            }
            (None, &[Held { value, .. }]) => Draw::Names((value - SHOWS) as u32),
            _ => return false,
        };
        self.drawing.insert(task, draw);
        self.drawn.insert(task)
    }

    fn alike(&self, one: Held, other: Held) -> bool {
        one == other
    }

    fn items(&self, _: Held, _: &mut dyn FnMut(Held, u64)) {
        unreachable!("it has no lists")
    }

    fn copied(&self, _: Held, _: &mut dyn FnMut(Cell)) -> Option<Value> {
        unreachable!("it has no native views")
    }
}

#[derive(Default)]
pub struct Phone {
    said: Vec<Out>,
}

impl Outside for Phone {
    fn say(&mut self, out: Out) {
        self.said.push(out);
    }
}

/// What the engine reads by itself: the types of what is saved.
fn module_of(toy: &Module) -> Checked {
    if toy.saved.is_empty() {
        return check(drip_code::Module::default()).expect("an empty module");
    }
    let mut module = drip_code::Module {
        types: vec![Type::Int, Type::Record(0)],
        records: vec![Record {
            name: "Card".into(),
            fields: vec![0, 0],
        }],
        ..drip_code::Module::default()
    };
    for kind in 1..10 {
        module.types.push(Type::Scope(kind));
        module.scopes.push(Scope {
            name: format!("kind {kind}"),
            parent: 0,
            key: vec![0],
            many: false,
        });
    }
    for shape in 0..10 {
        let name = format!("shape {shape}");
        let field = |name: &str| Field {
            name: name.into(),
            shape: 0,
            default: None,
        };
        let fields = vec![field("20"), field("21")];
        module.shapes.push(Shape {
            slots: vec![u16::from(shape == CARD)],
            is: match shape {
                CARD => Is::Record { name, fields },
                _ => Is::Plain(name),
            },
        });
    }
    for (place, &(kind, name, shape)) in toy.states.iter().enumerate() {
        let inputs: Vec<u16> = (kind != 0).then_some(kind as u16 + 1).into_iter().collect();
        module.states.push(ScopeState {
            scope: kind as u16,
            name: format!("state {name}"),
            means: String::new(),
            saved: toy.saved.contains(&name).then_some(shape as u16),
            private: false,
            place: Place::Files,
            first: place as u32,
        });
        module.funcs.push(Func {
            inputs: inputs.len() as u8,
            lent: vec![false; inputs.len()],
            results: vec![u16::from(shape == CARD)],
            regs: inputs,
            code: vec![drip_code::Ins {
                op: Op::Stop,
                a: 0,
                b: 0,
                c: 0,
                k: 0,
            }],
            pauses: false,
            sets: false,
            inside: false,
        });
    }
    check(module).expect("a good module")
}

/// An app that runs, and one method for each thing that can happen to it.
pub struct App {
    pub live: Live<Toy>,
    pub phone: Phone,
    window: Window,
}

impl App {
    pub fn new(module: Module) -> Self {
        Self::with(module, None)
    }

    pub fn with(module: Module, saved: Option<Saved>) -> Self {
        let saves = module_of(&module);
        let vm = Toy {
            new: Some(Rc::new(module)),
            ..Toy::default()
        };
        let mut phone = Phone::default();
        let live = Live::new(vm, saves, saved, &mut phone);
        let window = Window::default();
        App {
            live,
            phone,
            window,
        }
    }

    /// Draws until nothing more happens because of it, and says whether that came. It never does for an `after` that asks something again
    /// each time that its question closes.
    pub fn draw(&mut self) -> bool {
        for _ in 0..100 {
            let said = self.phone.said.len();
            let bytes = self.live.present(&mut self.phone, &mut Letters);
            let shown = bytes.and_then(|bytes| self.window.apply(&bytes));
            shown.expect("a window can show it");
            if self.phone.said.len() == said {
                return true;
            }
        }
        false
    }

    /// The window that this app is in. Without it, nothing can be drawn.
    pub fn opens(&mut self) {
        let window = Window::begins();
        let good = self.live.deliver(&mut self.phone, &window);
        good.expect("a good event");
    }

    /// Taps the button for this function, if the window shows it.
    pub fn tap(&mut self, func: u32) {
        let views = &self.live.views;
        let tap = self
            .window
            .press(&format!("button {func}"), "", |it| views.parent(it));
        if let Some(tap) = tap {
            let good = self.live.deliver(&mut self.phone, &tap);
            good.expect("a good event");
        }
    }

    pub fn back(&mut self) {
        let good = self.live.deliver(&mut self.phone, &[BACK]);
        good.expect("a good event");
    }

    /// Which view the window shows
    pub fn page(&self) -> String {
        let page = (0..10).find(|view| self.window.shows(&format!("page {view}")));
        page.map_or("-".into(), |view| view.to_string())
    }

    /// The number that the model has for a scope, a task, a call or a version.
    pub fn number(&self, number: u64) -> u64 {
        number - self.live.vm.drawn.range(..number).count() as u64
    }

    pub fn event(&mut self, scope: u64, func: u32, input: i64) {
        let inputs = vec![Value::Int(input)];
        self.live.event(&mut self.phone, scope, func, inputs);
    }

    pub fn on(&mut self, scope: u64, func: u32, input: i64) {
        let inputs = vec![Value::Int(input)];
        self.live.on(&mut self.phone, scope, func, inputs);
    }

    pub fn answer(&mut self, call: u64, answer: Option<i64>) {
        let results = vec![
            Value::Bool(answer.is_none()),
            Value::Int(answer.unwrap_or(0)),
        ];
        self.live.answer(&mut self.phone, call, results);
    }

    pub fn refresh(&mut self, scope: u64, source: u32) {
        self.live.refresh(&mut self.phone, scope, source);
    }

    pub fn leave(&mut self, scope: u64, source: u32) {
        self.live.leave(&mut self.phone, scope, source);
    }

    pub fn source(&mut self, scope: u64, kind: u32, key: i64, shown: bool) -> Option<u64> {
        self.live.vm.sources.insert(kind);
        self.live
            .source(&mut self.phone, scope, kind, number(key), shown)
    }

    pub fn forget(&mut self, kept: usize) {
        self.live.forget(&mut self.phone, kept);
    }

    /// Whether a screen shows this source
    pub fn look(&mut self, scope: u64, source: u32, shown: bool) {
        self.live.look(&mut self.phone, scope, source, shown);
    }

    pub fn tick(&mut self, now: i64) {
        self.live.tick(&mut self.phone, now);
    }

    pub fn online(&mut self) {
        self.live.online(&mut self.phone);
    }

    pub fn load(&mut self, module: Module, now: bool) {
        let saves = module_of(&module);
        self.live.vm.new = Some(Rc::new(module));
        self.live.load(&mut self.phone, saves, now);
    }

    /// Frees every row that nothing needs.
    pub fn cleanup(&mut self) {
        self.live.clean(1);
    }

    /// How many old values something can still go back to.
    pub fn notes(&self) -> usize {
        self.live.notes_held()
    }

    /// What the outside heard since the last time.
    pub fn said(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.phone.said)
    }

    pub fn rows(&self) -> usize {
        self.live.vm.rows.iter().flatten().count()
    }

    /// Records inside `deep` others are only called so.
    pub fn value(&self, value: u64, deep: usize) -> String {
        match as_row(value) {
            Some(row) if deep > 0 => {
                let field =
                    |column| self.value(self.live.vm.get(Cell::Field { column, row }), deep - 1);
                format!("({} {})", field(20), field(21))
            }
            _ => shown(value),
        }
    }

    /// In the newest version that has it. 0 when the scope is gone.
    pub fn state(&self, scope: u64, name: u32) -> u64 {
        let mut versions = self.live.versions();
        let cell = versions.find_map(|v| self.live.vm.cell(v, scope, name));
        cell.map_or(0, |cell| self.live.vm.get(cell))
    }

    pub fn has_state(&self, scope: u64) -> bool {
        self.live.vm.state.keys().any(|key| key.0 == scope)
    }

    /// Loaded versions, waiting tasks, and all state that a loaded version knows.
    pub fn text(&self, deep: usize) -> String {
        let n = |number| self.number(number);
        let code: Vec<_> = self.live.versions().map(|v| n(v).to_string()).collect();
        let tasks = self.live.tasks();
        let tasks: Vec<_> = tasks.map(|(t, v)| format!("{}@{}", n(t), n(v))).collect();
        let mut state = Vec::new();
        for (scope, kind) in self.live.scopes() {
            let mut names = Vec::new();
            for version in self.live.versions() {
                for &(k, name, _) in &self.live.vm.modules[&version].states {
                    if k == kind && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            for name in names {
                let value = self.value(self.state(scope, name), deep);
                state.push(format!("{}.{name}={value}", n(scope)));
            }
        }
        format!(
            "code {} | tasks {} | {}",
            or_dash(code, " "),
            or_dash(tasks, " "),
            state.join(" ")
        )
    }

    /// A number that was used already, close to the last one
    pub fn last(&self) -> usize {
        let tasks = self.live.tasks().map(|it| it.0);
        let all = tasks.chain(self.live.scopes().map(|it| it.0));
        all.max().unwrap_or(APP) as usize
    }

    /// This number, or the next one that isn't one of drawing
    pub fn other_than_drawing(&self, number: u64) -> u64 {
        let drawn = &self.live.vm.drawn;
        (number..).find(|it| !drawn.contains(it)).expect("it ends")
    }

    /// What was said, and everything that stands after it
    pub fn after(&mut self, said: &[Out]) -> String {
        let notes = self.notes();
        let (said, text, rows) = (self.said_text(said), self.text(3), self.rows());
        let next = self.live.next_tick();
        let next = next.map_or("never".into(), |next| next.max(0).to_string());
        format!("{said} | {text} | {rows} rows, {notes} notes | next {next}")
    }

    /// The same, and which view the window shows
    pub fn after_drawing(&mut self, said: &[Out]) -> String {
        format!("{} | page {}", self.after(said), self.page())
    }

    /// In the form of docs/live.md. The results of a task are in the interpreter.
    pub fn said_text(&self, said: &[Out]) -> String {
        let n = |number: &u64| self.number(*number);
        let text = |out: &Out| match out {
            Out::Began { task, version } => format!("began {} {}", n(task), n(version)),
            Out::Start {
                call,
                effect,
                inputs,
            } => match inputs[..] {
                [Value::Int(input)] => format!("start {} {effect} {input}", n(call)),
                _ => format!("start {} {effect} record", n(call)),
            },
            Out::Cancel { call } => format!("cancel {}", n(call)),
            Out::Dropped { call } => format!("dropped {}", n(call)),
            Out::Ended { task, end } => {
                let how = match end {
                    End::Done => match self.live.vm.results[task] {
                        Result::Good(value) => format!("done {}", shown(value)),
                        Result::Failed => "failed".into(),
                        Result::Undone => "undone".into(),
                    },
                    End::Undone => "undone".into(),
                    End::Bug => "bug".into(),
                    End::Stopped => "stopped".into(),
                };
                format!("ended {} {how}", n(task))
            }
            Out::Opened { scope } => format!("opened {}", n(scope)),
            Out::Closed { scope } => format!("closed {}", n(scope)),
            Out::Loaded { version } => format!("loaded {}", n(version)),
            Out::Later => "later".into(),
            Out::Joined { task } => format!("joined {}", n(task)),
            Out::Refused => "refused".into(),
            Out::BadFirst => "bad first".into(),
            Out::NotSaved(error) => format!("not saved: {error}"),
            Out::NoFit { scope, state } => format!("no fit {scope} {state}"),
            Out::BadTurn { scope, state } => format!("bad turn {scope} {state}"),
            Out::Leave => "leave".into(),
            Out::Tell { effect, .. } => format!("tell {effect}"),
            Out::Log { .. } | Out::SpanBegan { .. } | Out::SpanEnded { .. } | Out::Work { .. } => {
                unreachable!("no toy app says anything")
            }
        };
        or_dash(said.iter().map(text).collect(), ", ")
    }
}

fn or_dash(parts: Vec<String>, between: &str) -> String {
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(between)
    }
}
