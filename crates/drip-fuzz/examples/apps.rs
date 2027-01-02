//! Random apps for `model/compare`. `apps <count> <seed> <file>` runs each app with a simple engine. It writes every call of the
//! engine to the file, so that the model can do the same calls, and prints what each of them gave. `docs/module.md` has the format.

use drip_code::border::{Cell, Code, Engine, Interpreter, Kept, More, Rest, Row, Value};
use drip_code::views::{Draws, Hears, Held, Told};
use drip_code::{Bug, Checked, Ins, Op, check, encode};
use drip_fuzz::{Simple, moved, random_tasks};
use drip_vm::{Limits, Vm};
use std::cell::RefCell;
use std::fmt::Write as _;
use std::io::{self, BufWriter, Write};

/// An interpreter that keeps every call to it, with what came back.
struct Recorder {
    vm: Vm,
    calls: Vec<u8>,
    gave: String,
    /// Every call of `Engine::changes`. A note is one of these.
    changes: Vec<(Cell, u64)>,
    /// The names of the starts of each version, because the model names them by their places.
    starts: Vec<(u64, Vec<u32>)>,
    /// The model has no limit on memory, so such an app doesn't count.
    full: bool,
}

/// The engine, as a run sees it.
struct Listener<'a, E> {
    engine: &'a mut E,
    changes: &'a mut Vec<(Cell, u64)>,
    /// Each answer of `current`: around, kind, scope
    currents: RefCell<Vec<[u64; 3]>>,
    /// What it told, as the name of who hears it, and its inputs by their numbers
    told: Vec<(u32, Vec<(u16, Said)>)>,
}

enum Said {
    Shown(String),
    /// The start with this name
    Start(u32),
}

impl<E: Engine> Hears for Listener<'_, E> {
    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
        let shown = |input: Told<'_>| match input {
            Told::Nil => text(&Value::Nil),
            Told::Int(n) => text(&Value::Int(n)),
            Told::Num(x) => text(&Value::Num(x)),
            Told::Bool(b) => text(&Value::Bool(b)),
            Told::Text(it) => text(&Value::Text(it.into())),
            Told::Start(_) => unreachable!("only the interpreter knows the name"),
            Told::Nums(_) => unreachable!("no effect here has a name of the engine"),
            Told::Held(_) => "held".into(),
        };
        let inputs = inputs.map(|(at, input)| match input {
            Told::Start(name) => (at, Said::Start(name)),
            input => (at, Said::Shown(shown(input))),
        });
        self.told.push((effect, inputs.collect()));
    }
}

impl<E: Engine> Engine for Listener<'_, E> {
    fn noted(&self, cell: Cell) -> bool {
        self.engine.noted(cell)
    }
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>) {
        self.changes.push((cell, old));
        self.engine.changes(cell, old, more);
    }
    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        let scope = self.engine.current(parent, kind);
        self.currents
            .borrow_mut()
            .push([parent, kind.into(), scope.unwrap_or(0)]);
        scope
    }
    /// The model doesn't know what a phone keeps, so nothing is there.
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        self.engine.notes(each);
    }
}

impl Recorder {
    fn call(&mut self, call: u8, numbers: &[u64]) {
        self.calls.push(call);
        numbers.iter().for_each(|&number| self.number(number));
    }

    fn number(&mut self, number: u64) {
        let number = u32::try_from(number).expect("tests stay small");
        self.calls.extend(number.to_le_bytes());
    }

    fn values(&mut self, values: &[Value]) {
        self.number(values.len() as u64);
        values.iter().for_each(|value| self.value(value));
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Nil => self.calls.push(0),
            Value::Int(n) => {
                self.calls.push(1);
                self.calls.extend(n.to_le_bytes());
            }
            Value::Num(x) => {
                self.calls.push(2);
                self.calls.extend(x.to_bits().to_le_bytes());
            }
            Value::Bool(b) => self.calls.extend([3, u8::from(*b)]),
            Value::Text(text) => {
                self.calls.push(4);
                self.number(text.len() as u64);
                self.calls.extend(text.as_bytes());
            }
            Value::List(items) => {
                self.calls.push(5);
                self.values(items);
            }
            Value::Map(items) => {
                self.calls.push(6);
                self.number(items.len() as u64);
                for (key, value) in items {
                    self.value(key);
                    self.value(value);
                }
            }
            Value::Record(fields) => {
                self.calls.push(7);
                self.values(fields);
            }
            Value::Scope(scope) => {
                self.calls.push(8);
                self.number(*scope);
            }
            Value::Row(_) | Value::Kept(_) => unreachable!("only for saved values"),
        }
    }

    /// Lets the interpreter do something with the engine, and keeps what that one said.
    fn with<T>(
        &mut self,
        engine: &mut impl Engine,
        run: impl FnOnce(&mut Vm, &mut Listener<'_, &mut dyn Any>) -> T,
    ) -> T {
        let mut any: &mut dyn Any = engine;
        let mut listener = Listener {
            engine: &mut any,
            changes: &mut self.changes,
            currents: RefCell::default(),
            told: vec![],
        };
        let gave = run(&mut self.vm, &mut listener);
        let (currents, told) = (listener.currents.into_inner(), listener.told);
        for (effect, inputs) in told {
            let mut line = format!("tells {}", self.vm.text(effect));
            for (at, said) in inputs {
                let said = match said {
                    Said::Shown(it) => it,
                    Said::Start(name) => {
                        format!("start {}", text(&Value::Text(self.vm.text(name).into())))
                    }
                };
                write!(line, " {at}={said}").expect("a String has room");
            }
            self.show(line);
        }
        self.number(currents.len() as u64);
        currents
            .iter()
            .flatten()
            .for_each(|&number| self.number(number));
        self.full |= self
            .vm
            .failure()
            .is_some_and(|(_, failure)| failure.bug == Bug::Memory);
        gave
    }

    fn show(&mut self, what: impl std::fmt::Display) {
        writeln!(self.gave, "{what}").expect("a String has room");
    }
}

/// `Engine`, for any engine at once.
trait Any {
    fn noted(&self, cell: Cell) -> bool;
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>);
    fn current(&self, parent: u64, kind: u32) -> Option<u64>;
    fn notes(&self, each: &mut dyn FnMut(Cell, u64));
}

impl<E: Engine> Any for E {
    fn noted(&self, cell: Cell) -> bool {
        Engine::noted(self, cell)
    }
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>) {
        Engine::changes(self, cell, old, more);
    }
    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        Engine::current(self, parent, kind)
    }
    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        Engine::notes(self, each);
    }
}

impl Hears for &mut dyn Any {}

impl Engine for &mut dyn Any {
    fn noted(&self, cell: Cell) -> bool {
        (**self).noted(cell)
    }
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>) {
        (**self).changes(cell, old, more);
    }
    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        (**self).current(parent, kind)
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        (**self).notes(each);
    }
}

fn shown(values: &[Value]) -> String {
    let all: Vec<String> = values.iter().map(text).collect();
    all.join(" ")
}

fn text(value: &Value) -> String {
    match value {
        Value::Nil => "nil".into(),
        Value::Int(n) => n.to_string(),
        Value::Num(x) if x.is_nan() => "nan".into(),
        Value::Num(x) => format!("0x{:016x}", x.to_bits()),
        Value::Bool(b) => b.to_string(),
        Value::Text(text) => {
            let bytes: Vec<String> = text.bytes().map(|byte| format!("{byte:02x}")).collect();
            format!("\"{}\"", bytes.concat())
        }
        Value::List(items) => format!("[{}]", shown(items)),
        Value::Map(items) => {
            let items = items
                .iter()
                .map(|(k, v)| format!("{}:{}", text(k), text(v)));
            format!("{{{}}}", items.collect::<Vec<_>>().join(" "))
        }
        Value::Record(fields) => format!("({})", shown(fields)),
        Value::Scope(scope) => scope.to_string(),
        Value::Row(_) | Value::Kept(_) => unreachable!("only for saved values"),
    }
}

impl Draws for Recorder {
    // No app here has a screen or an `always`.
    fn begin_held(&mut self, _: u64, _: u64, _: u32, _: u64, _: &[Held], _: Vec<Value>) -> bool {
        unreachable!()
    }
    fn alike(&self, _: Held, _: Held) -> bool {
        unreachable!()
    }
    fn items(&self, _: Held, _: &mut dyn FnMut(Held, u64)) {
        unreachable!()
    }
    fn copied(&self, _: Held, _: &mut dyn FnMut(Cell)) -> Option<Value> {
        unreachable!()
    }
}

impl Interpreter for Recorder {
    fn name(&mut self, text: &str) -> u32 {
        self.vm.name(text)
    }
    fn text(&self, name: u32) -> &str {
        self.vm.text(name)
    }
    fn load(&mut self, version: u64, module: Checked) -> Code {
        let bytes = encode(&module);
        self.call(0, &[version, bytes.len() as u64]);
        self.calls.extend(bytes);
        let code = self.vm.load(version, module);
        self.starts.push((
            version,
            code.starts.iter().map(|start| start.name).collect(),
        ));
        code
    }
    fn unload(&mut self, version: u64) {
        self.call(1, &[version]);
        self.vm.unload(version);
    }
    fn open(
        &mut self,
        scope: u64,
        parent: u64,
        kind: u32,
        key: u64,
        engine: &mut impl Engine,
    ) -> bool {
        self.call(2, &[scope]);
        let good = self.with(engine, |vm, engine| {
            vm.open(scope, parent, kind, key, engine)
        });
        self.show(format_args!("open {good}"));
        good
    }
    fn fill(&mut self, engine: &mut impl Engine) -> usize {
        self.call(3, &[]);
        let bugs = self.with(engine, |vm, engine| vm.fill(engine));
        self.show(format_args!("fill {bugs}"));
        bugs
    }
    fn close(&mut self, scope: u64) {
        self.call(4, &[scope]);
        self.vm.close(scope);
    }
    fn set(&mut self, cell: Cell, old: u64) {
        // An old value that a note still has can't be another one by now, so the last one is right.
        let change = self.changes.iter().rposition(|it| *it == (cell, old));
        self.call(5, &[change.expect("a note is from a change") as u64]);
        self.vm.set(cell, old);
    }
    fn forget(&mut self, scope: u64, first: u32) {
        self.call(6, &[scope, first.into()]);
        self.vm.forget(scope, first);
    }
    fn key_values(&self, key: u64) -> Vec<Value> {
        self.vm.key_values(key)
    }
    fn state_values(&self, scope: u64, first: u32) -> Option<Vec<Value>> {
        self.vm.state_values(scope, first)
    }
    fn row_values(&self, row: Row) -> Option<Vec<Value>> {
        self.vm.row_values(row)
    }
    fn record(&self, column: u32) -> u32 {
        self.vm.record(column)
    }
    fn default_value(
        &mut self,
        version: u64,
        func: u32,
        engine: &mut impl Engine,
    ) -> Option<Vec<Value>> {
        self.vm.default_value(version, func, engine)
    }
    fn turn(
        &mut self,
        version: u64,
        func: u32,
        old: &Kept,
        engine: &mut impl Engine,
    ) -> Option<Kept> {
        self.vm.turn(version, func, old, engine)
    }
    fn begin(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        inputs: Vec<Value>,
    ) -> bool {
        let starts = self
            .starts
            .iter()
            .find(|it| it.0 == version)
            .expect("it is loaded");
        let at = starts
            .1
            .iter()
            .position(|&name| name == start)
            .expect("it is there");
        self.call(7, &[task, version, at as u64, scope]);
        self.values(&inputs);
        let good = self.vm.begin(task, version, start, scope, inputs);
        self.show(format_args!("begin {good}"));
        good
    }
    fn begin_single(&mut self, task: u64, caller: u64) {
        self.call(8, &[task, caller]);
        self.vm.begin_single(task, caller);
    }
    fn begin_part(&mut self, task: u64, caller: u64, part: u32) {
        self.call(9, &[task, caller, part.into()]);
        self.vm.begin_part(task, caller, part);
    }
    fn run(&mut self, task: u64, used: &mut u64, engine: &mut impl Engine) -> Rest {
        self.call(10, &[task, *used]);
        let rest = self.with(engine, |vm, engine| {
            Interpreter::run(vm, task, used, engine)
        });
        self.number(*used);
        let what = match rest {
            Rest::Ask { effect } => format!("ask {}", self.vm.text(effect)),
            Rest::Single { start, scope } => format!("single {} {scope}", self.vm.text(start)),
            Rest::Together { parts } => format!("together {parts}"),
            // The number of the key is the interpreter's own.
            Rest::Open { parent, kind, .. } => format!("open {parent} {kind}"),
            Rest::Forget { parent, kind, key } => {
                format!("forget {parent} {kind} {}", shown(&self.vm.key_values(key)))
            }
            Rest::Close { scope } => format!("close {scope}"),
            Rest::Undo => "undo".into(),
            Rest::Done => "done".into(),
            Rest::Stopped => "stopped".into(),
            Rest::Bug => match self.vm.failure().expect("it just had one").1.bug {
                Bug::Stop(k) => format!("bug Stop {k}"),
                bug => format!("bug {bug:?}"),
            },
        };
        let (changes, states) = (self.changes.len(), self.vm.show_states());
        self.show(format_args!("{task} {what}, {changes} changes\n{states}"));
        rest
    }
    fn inside(&self, task: u64) -> Vec<u64> {
        self.vm.inside(task)
    }
    fn free(&mut self, task: u64) {
        self.call(11, &[task]);
        self.vm.free(task);
    }
    fn asked(&self, task: u64) -> Vec<Value> {
        self.vm.asked(task)
    }
    fn asked_packed(
        &self,
        task: u64,
        limit: usize,
    ) -> Result<drip_code::pack::Packed, drip_code::Bug> {
        self.vm.asked_packed(task, limit)
    }
    fn answer_held(&mut self, _: u64, _: Held) -> bool {
        unreachable!("these apps have no screens")
    }
    fn answer(&mut self, task: u64, results: Vec<Value>) -> bool {
        // `asked` can't write, and nothing has changed since then.
        let asked = shown(&self.vm.asked(task));
        let inside = self.vm.inside(task);
        self.call(12, &[task]);
        self.values(&results);
        let good = self.vm.answer(task, results);
        self.show(format_args!("{inside:?} asked {asked}, answer {good}"));
        good
    }
    fn answer_packed(&mut self, task: u64, results: drip_code::pack::Packed) -> bool {
        self.vm.answer_packed(task, results)
    }
    fn opened(&mut self, task: u64, scope: u64) {
        self.call(13, &[task, scope]);
        self.vm.opened(task, scope);
        self.show("opened, the key is right");
    }
    fn same(&self, run: u64, caller: u64) -> bool {
        self.vm.same(run, caller)
    }
    fn pass(&mut self, run: u64, caller: u64) {
        let same = self.vm.same(run, caller);
        self.call(14, &[run, caller]);
        self.vm.pass(run, caller);
        self.show(format_args!("pass, same {same}"));
    }
    fn failed(&self, part: u64) -> bool {
        self.vm.failed(part)
    }
    fn join(&mut self, parts: &[Option<u64>], caller: u64) {
        let failed: Vec<bool> = parts
            .iter()
            .flatten()
            .map(|&part| self.vm.failed(part))
            .collect();
        self.call(15, &[caller, parts.len() as u64]);
        parts.iter().for_each(|part| self.number(part.unwrap_or(0)));
        self.vm.join(parts, caller);
        self.show(format_args!("join {failed:?}"));
    }
    fn clean(&mut self, work: usize, engine: &impl Engine) -> bool {
        Interpreter::clean(&mut self.vm, work, engine)
    }
}

/// Another version of the module: with other code, and in some with a state that is new, gone or of another meaning, or with another
/// kind of scope of the same name.
fn second(seed: u64) -> Option<Checked> {
    let mut m = moved(random_tasks(seed, seed + 1));
    if seed.is_multiple_of(5) {
        m.scopes[1].many = true;
    }
    if seed.is_multiple_of(3) {
        m.states[0].means = "other".into();
    } else if seed % 3 == 1 {
        m.states.pop();
        // It may have been one of theirs.
        m.sources.clear();
        let count = m.states.len() as i32;
        for ins in m.funcs.iter_mut().flat_map(|f| &mut f.code) {
            if matches!(ins.op, Op::GetS | Op::SetS | Op::AddS) && ins.k == count {
                // Without that state, its code ends there.
                *ins = Ins {
                    op: Op::Stop,
                    a: 0,
                    b: 0,
                    c: 0,
                    k: 0,
                };
            }
        }
    }
    check(m).ok()
}

/// Nothing for an app that needed too much memory.
fn app(seed: u64) -> Option<(Vec<u8>, String)> {
    let first = check(random_tasks(seed, seed)).ok()?;
    let second = second(seed)?;
    let limits = Limits {
        // Each run counts as 1,000 of them.
        steps: 10_000,
        depth: 200,
        // The model only counts what an `Ask` copies.
        copies: 1_000_000,
        bytes: 64 << 20,
        event: 1 << 16,
    };
    let recorder = Recorder {
        vm: Vm::empty(limits),
        calls: vec![],
        gave: String::new(),
        changes: vec![],
        starts: vec![],
        full: false,
    };
    let mut app = Simple::new(recorder, first.clone(), seed);
    for step in 0..60 {
        match app.rng.below(20) {
            0..5 => app.begin(),
            5 if app.rng.percent(30) => app.close_one(),
            _ => {
                app.step();
            }
        }
        match step {
            20 => app.load(second.clone()),
            45 => app.load(first.clone()),
            _ => {}
        }
    }
    (!app.vm.full).then_some((app.vm.calls, app.vm.gave))
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (count, seed): (u64, u64) = (args[0].parse().unwrap(), args[1].parse().unwrap());
    let mut calls = BufWriter::new(std::fs::File::create(&args[2])?);
    let mut out = BufWriter::new(io::stdout().lock());
    for seed in seed..seed + count {
        let Some((app, gave)) = app(seed) else {
            continue;
        };
        calls.write_all(&(app.len() as u32).to_le_bytes())?;
        calls.write_all(&app)?;
        write!(out, "app\n{gave}")?;
    }
    calls.flush()?;
    out.flush()
}
