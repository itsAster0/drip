//! A simple engine for tests of an interpreter. It keeps one list of notes, and what runs next is random. The rules are those of
//! `docs/events.md`, in the plainest way, without `after`.

use crate::Rng;
use drip_code::border::{APP, Cell, Code, Engine, Interpreter, Kept, More, Rest, Row, Value};
use drip_code::{Checked, Module, Type};

struct Note {
    /// The event that made the change, and the part of it between two pauses.
    event: u64,
    part: u64,
    cell: Cell,
    old: u64,
}

struct Scope {
    number: u64,
    parent: u64,
    kind: u32,
    key: u64,
}

/// What the interpreter may ask in the middle of a run.
#[derive(Default)]
struct Answers {
    notes: Vec<Note>,
    scopes: Vec<Scope>,
    event: u64,
    part: u64,
    /// How often `changes` came.
    changes: usize,
}

impl Answers {
    fn newest(&self, cell: Cell) -> Option<usize> {
        self.notes.iter().rposition(|note| note.cell == cell)
    }

    fn open(&self, parent: u64, kind: u32) -> Option<&Scope> {
        let mut scopes = self.scopes.iter();
        scopes.find(|it| it.parent == parent && it.kind == kind)
    }
}

impl drip_code::views::Hears for Answers {}

impl Engine for Answers {
    fn noted(&self, cell: Cell) -> bool {
        self.newest(cell).map(|at| self.notes[at].part) == Some(self.part)
    }

    fn changes(&mut self, cell: Cell, old: u64, _: Option<More>) {
        self.changes += 1;
        let newest = self.newest(cell).map(|at| self.notes[at].part);
        if newest != Some(self.part) {
            self.notes.push(Note {
                event: self.event,
                part: self.part,
                cell,
                old,
            });
        }
    }

    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        self.open(parent, kind).map(|it| it.number)
    }

    /// Nothing is kept on the phone here.
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }

    fn rows(&self, _: &mut dyn FnMut(Row)) {}

    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        for note in &self.notes {
            each(note.cell, note.old);
        }
    }
}

enum Wait {
    Nothing,
    Answer(u32),
    /// The start, its scope, and the run that it waits for. Without one it looks again when the one that is there ends.
    Run(u32, u64, Option<u64>),
    Parts(Vec<u64>),
}

struct Task {
    number: u64,
    version: u64,
    /// The task that waits for this one as a part.
    around: Option<u64>,
    /// The outermost task around it, or itself.
    event: u64,
    part: u64,
    /// For the run of a `single fn`: its start and scope.
    single: Option<(u32, u64)>,
    wait: Wait,
    done: bool,
    /// The steps of its event since that had an answer from outside. Only the outermost task counts them.
    used: u64,
}

/// How often something happened.
#[derive(Default, Debug)]
pub struct Seen {
    pub answers: usize,
    pub runs: usize,
    pub joined: usize,
    pub parts: usize,
    pub failed_parts: usize,
    pub opened: usize,
    pub closed: usize,
    pub stopped: usize,
    pub undone: usize,
    pub bugs: usize,
    pub done: usize,
    pub changes: usize,
}

impl Seen {
    fn all(&mut self) -> [&mut usize; 12] {
        [
            &mut self.answers,
            &mut self.runs,
            &mut self.joined,
            &mut self.parts,
            &mut self.failed_parts,
            &mut self.opened,
            &mut self.closed,
            &mut self.stopped,
            &mut self.undone,
            &mut self.bugs,
            &mut self.done,
            &mut self.changes,
        ]
    }

    pub fn add(&mut self, mut other: Seen) {
        for (sum, more) in self.all().into_iter().zip(other.all()) {
            *sum += *more;
        }
    }

    /// How often the rarest one happened.
    pub fn least(&mut self) -> usize {
        self.all()
            .into_iter()
            .map(|count| *count)
            .min()
            .unwrap_or(0)
    }
}

struct Version {
    number: u64,
    module: Checked,
    code: Code,
}

pub struct Simple<I> {
    pub vm: I,
    answers: Answers,
    tasks: Vec<Task>,
    versions: Vec<Version>,
    /// All scopes that ever were, with their kinds.
    known: Vec<(u64, u32)>,
    last: u64,
    pub rng: Rng,
    /// All that the outside sees.
    pub trace: Vec<String>,
    pub seen: Seen,
    /// Answers that the interpreter didn't take.
    pub refused: usize,
}

impl<I: Interpreter> Simple<I> {
    pub fn new(vm: I, module: Checked, seed: u64) -> Self {
        let mut simple = Simple {
            vm,
            answers: Answers::default(),
            tasks: vec![],
            versions: vec![],
            known: vec![(APP, 0)],
            last: APP,
            rng: Rng::new(seed),
            trace: vec![],
            seen: Seen::default(),
            refused: 0,
        };
        simple.load_first(module);
        simple
    }

    fn load_first(&mut self, module: Checked) {
        let code = self.vm.load(1, module.clone());
        self.versions.push(Version {
            number: 1,
            module,
            code,
        });
        self.answers.scopes.push(Scope {
            number: APP,
            parent: 0,
            kind: 0,
            key: 0,
        });
        let good = self.vm.open(APP, 0, 0, 0, &mut self.answers);
        self.trace.push(format!("app {good}"));
    }

    /// Between two runs, a new version comes. All tasks stop when a state changed its type, and those of the oldest version when
    /// it would be the third.
    pub fn load(&mut self, module: Checked) {
        let number = self.next();
        let code = self.vm.load(number, module.clone());
        let other = |old: &Version| {
            let states = old.code.states.iter();
            let mut both = states.flat_map(|a| code.states.iter().map(move |b| (a, b)));
            both.any(|(a, b)| (a.kind, a.name) == (b.kind, b.name) && a.first != b.first)
        };
        let all = self.versions.iter().any(other);
        let oldest = (self.versions.len() == 2).then(|| self.versions[0].number);
        while let Some(task) = self
            .tasks
            .iter()
            .find(|task| all || Some(task.version) == oldest)
        {
            self.stop(task.number);
        }
        self.versions.push(Version {
            number,
            module,
            code,
        });
        self.tidy_versions();
        let has = |kind: u32| {
            let mut kinds = self.versions.iter().flat_map(|version| &version.code.kinds);
            kind == 0 || kinds.any(|it| it.kind == kind)
        };
        let gone = self.answers.scopes.iter().filter(|it| !has(it.kind));
        for scope in gone.map(|it| it.number).collect::<Vec<_>>() {
            self.close(scope);
        }
        let bugs = self.vm.fill(&mut self.answers);
        self.trace.push(format!("version {number} {bugs}"));
    }

    fn tidy_versions(&mut self) {
        let newest = self.versions.last().map(|version| version.number);
        while let Some(at) = self.versions.iter().position(|version| {
            let used = self.tasks.iter().any(|task| task.version == version.number);
            Some(version.number) != newest && !used
        }) {
            let gone = self.versions.remove(at);
            self.vm.unload(gone.number);
            for state in gone.code.states {
                let mut left = self.versions.iter().flat_map(|it| &it.code.states);
                if left.any(|it| it.first == state.first) {
                    continue;
                }
                for scope in &self.answers.scopes {
                    if scope.kind == state.kind {
                        self.vm.forget(scope.number, state.first);
                    }
                }
                let values = state.first..state.first + state.count;
                self.answers.notes.retain(|note| match note.cell {
                    Cell::State { value, .. } => !values.contains(&value),
                    Cell::Field { .. } => true,
                });
            }
        }
    }

    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn task(&mut self, number: u64) -> &mut Task {
        let task = self.tasks.iter_mut().find(|task| task.number == number);
        task.expect("the task is there")
    }

    fn add(&mut self, version: u64, around: Option<u64>, single: Option<(u32, u64)>) -> u64 {
        let number = self.last;
        let part = self.next();
        let event = around.map_or(number, |around| self.task(around).event);
        self.tasks.push(Task {
            number,
            version,
            around,
            event,
            part,
            single,
            wait: Wait::Nothing,
            done: false,
            used: 0,
        });
        number
    }

    /// Starts something of the newest version, with random inputs.
    pub fn begin(&mut self) {
        let version = self.versions.last().expect("there is always one");
        if version.module.starts.is_empty() {
            return;
        }
        let k = self.rng.below(version.module.starts.len());
        let (start, number) = (version.code.starts[k], version.number);
        let func = &version.module.funcs[version.module.starts[k].func as usize];
        let types = func.regs[usize::from(func.inside)..func.inputs.into()].to_vec();
        let mut scopes = self
            .answers
            .scopes
            .iter()
            .filter(|it| it.kind == start.kind);
        let Some(scope) = scopes.next().map(|it| it.number) else {
            return;
        };
        let inputs = self.values(number, &types);
        let task = self.next();
        let shown = format!("{inputs:?}");
        let good = self.vm.begin(task, number, start.name, scope, inputs);
        assert!(good, "the inputs have the right types");
        self.add(number, None, None);
        self.trace.push(format!("begin {task} {k} {shown}"));
    }

    fn values(&mut self, version: u64, types: &[u16]) -> Vec<Value> {
        let versions = self.versions.iter();
        let version = versions.rev().find(|it| it.number == version);
        let version = version.expect("the version is loaded");
        let kinds: Vec<u32> = version.code.kinds.iter().map(|it| it.kind).collect();
        let mut scope = |rng: &mut Rng, kind: u16| {
            let kind = kinds[usize::from(kind) - 1];
            let known = self.known.iter().rev().filter(|it| it.1 == kind).take(3);
            let known: Vec<u64> = known.map(|it| it.0).chain([0]).collect();
            known[if rng.percent(70) {
                0
            } else {
                rng.below(known.len())
            }]
        };
        let module = &version.module;
        let values = types
            .iter()
            .map(|&ty| value(&mut self.rng, module, ty, 0, &mut scope));
        values.collect()
    }

    /// Runs or answers one of the tasks that can go on. Gives `false` when there is none.
    pub fn step(&mut self) -> bool {
        let can = |task: &&Task| !task.done && matches!(task.wait, Wait::Nothing | Wait::Answer(_));
        let can: Vec<u64> = self.tasks.iter().filter(can).map(|it| it.number).collect();
        if can.is_empty() {
            return false;
        }
        let number = self.rng.pick(&can);
        let task = self.task(number);
        if let Wait::Answer(effect) = task.wait {
            let version = task.version;
            let versions = self.versions.iter();
            let of = versions.rev().find(|it| it.number == version);
            let module = &of.expect("the version is loaded").module;
            let name = self.vm.text(effect);
            let effect = module.effects.iter().find(|it| it.name == name);
            let types = effect.expect("the module has this effect").results.clone();
            if !types.is_empty() && self.rng.percent(3) {
                let changed = self.vm.answer(number, vec![]);
                assert!(!changed, "an answer without its values");
            }
            let results = self.values(version, &types);
            self.trace.push(format!("answer {number} {results:?}"));
            if !self.vm.answer(number, results) {
                // Only when two effects have the same name.
                self.trace.push(format!("refused {number}"));
                self.refused += 1;
                self.stop(number);
                return true;
            }
            self.seen.answers += 1;
            let event = self.task(number).event;
            self.task(event).used = 0;
        }
        self.run(number);
        self.tidy_versions();
        true
    }

    fn run(&mut self, number: u64) {
        let (event, part) = (self.task(number).event, self.next());
        self.task(number).part = part;
        self.task(number).wait = Wait::Nothing;
        (self.answers.event, self.answers.part) = (event, part);
        let before = self.answers.changes;
        // Closed for all others, but this task still sees them.
        let mut closing = vec![];
        let mut used = self.task(event).used;
        let rest = loop {
            let rest = self.vm.run(number, &mut used, &mut self.answers);
            match rest {
                Rest::Open { parent, kind, key } => {
                    let mut open = self.answers.scopes.iter();
                    let same = |it: &&Scope| (it.parent, it.kind, it.key) == (parent, kind, key);
                    if let Some(old) = open.find(same) {
                        self.vm.opened(number, old.number);
                        continue;
                    }
                    if !self.answers.scopes.iter().any(|it| it.number == parent) {
                        break Rest::Stopped;
                    }
                    let scope = self.next();
                    self.known.push((scope, kind));
                    let good = self.vm.open(scope, parent, kind, key, &mut self.answers);
                    self.trace.push(format!("open {scope} {kind} {good}"));
                    if !good {
                        self.vm.close(scope);
                        break Rest::Bug;
                    }
                    let kinds = self.versions.iter().flat_map(|it| &it.code.kinds);
                    let many = kinds.clone().any(|it| it.kind == kind && it.many);
                    if !many && let Some(old) = self.answers.open(parent, kind).map(|it| it.number)
                    {
                        self.leave(old, &mut closing);
                    }
                    self.answers.scopes.push(Scope {
                        number: scope,
                        parent,
                        kind,
                        key,
                    });
                    self.vm.opened(number, scope);
                    self.seen.opened += 1;
                }
                Rest::Close { scope } => {
                    self.trace.push(format!("close {scope}"));
                    self.leave(scope, &mut closing);
                }
                Rest::Forget { parent, kind, key } => {
                    self.trace.push(format!("forget {parent} {kind}"));
                    let mut open = self.answers.scopes.iter();
                    let same = |it: &&Scope| (it.parent, it.kind, it.key) == (parent, kind, key);
                    if let Some(it) = open.find(same) {
                        let scope = it.number;
                        self.leave(scope, &mut closing);
                    }
                }
                Rest::Undo => {
                    self.trace.push(format!("undo {number}"));
                    self.take_back(|note| note.event == event);
                    self.seen.undone += 1;
                }
                rest => break rest,
            }
        };
        self.seen.changes += self.answers.changes - before;
        self.task(event).used = used;
        self.rest(number, rest);
        for scope in closing {
            self.vm.close(scope);
        }
        self.stop_lost();
    }

    /// The task came to a pause or an end.
    fn rest(&mut self, number: u64, rest: Rest) {
        match rest {
            Rest::Ask { effect } => {
                let asked = self.vm.asked(number);
                let name = self.vm.text(effect);
                self.trace.push(format!("ask {number} {name} {asked:?}"));
                self.task(number).wait = Wait::Answer(effect);
            }
            Rest::Single { start, scope } => {
                self.trace.push(format!("single {number} {scope}"));
                self.task(number).wait = Wait::Run(start, scope, None);
                self.find_run(number);
            }
            Rest::Together { parts } => {
                self.trace.push(format!("together {number} {parts}"));
                let version = self.task(number).version;
                let mut all = vec![];
                for part in 0..parts {
                    let task = self.next();
                    self.vm.begin_part(task, number, part);
                    all.push(self.add(version, Some(number), None));
                }
                self.task(number).wait = Wait::Parts(all);
                self.seen.parts += 1;
            }
            Rest::Done => {
                self.trace.push(format!("done {number}"));
                self.seen.done += 1;
                self.done(number);
            }
            Rest::Stopped => {
                self.trace.push(format!("stopped {number}"));
                self.stop(number);
            }
            Rest::Bug => {
                self.trace.push(format!("bug {number}"));
                self.seen.bugs += 1;
                let part = self.answers.part;
                self.take_back(|note| note.part == part);
                self.stop(number);
            }
            _ => unreachable!("not the end of a run"),
        }
    }

    /// Puts back what these notes hold, newest first.
    fn take_back(&mut self, which: impl Fn(&Note) -> bool) {
        while let Some(at) = self.answers.notes.iter().rposition(&which) {
            let note = self.answers.notes.remove(at);
            let newer = self.answers.notes[at..]
                .iter_mut()
                .find(|it| it.cell == note.cell);
            match newer {
                Some(newer) => newer.old = note.old,
                None => self.vm.set(note.cell, note.old),
            }
        }
    }

    /// What an event changed stays: its notes go, and all older ones for the same cells.
    fn settle(&mut self, event: u64) {
        while let Some(at) = self.answers.notes.iter().rposition(|it| it.event == event) {
            let cell = self.answers.notes[at].cell;
            let mut place = 0;
            self.answers.notes.retain(|note| {
                place += 1;
                note.cell != cell || place > at + 1
            });
        }
    }

    fn find_run(&mut self, caller: u64) {
        let (version, wait) = (self.task(caller).version, &self.task(caller).wait);
        let &Wait::Run(start, scope, None) = wait else {
            return;
        };
        let mut tasks = self.tasks.iter();
        let run = tasks.find(|it| it.single == Some((start, scope)) && it.number != caller);
        let run = match run.map(|it| (it.number, it.version)) {
            None => {
                let task = self.next();
                self.vm.begin_single(task, caller);
                self.seen.runs += 1;
                self.add(version, None, Some((start, scope)))
            }
            Some((run, of)) if of == version && self.vm.same(run, caller) => {
                self.seen.joined += 1;
                run
            }
            // Looks again when that one ends.
            Some(_) => return,
        };
        self.trace.push(format!("{caller} waits for {run}"));
        self.task(caller).wait = Wait::Run(start, scope, Some(run));
    }

    /// Those that wait for this run of a `single fn`.
    fn callers(&self, run: u64) -> Vec<u64> {
        let waits = |task: &&Task| matches!(task.wait, Wait::Run(_, _, Some(it)) if it == run);
        self.tasks
            .iter()
            .filter(waits)
            .map(|it| it.number)
            .collect()
    }

    fn done(&mut self, number: u64) {
        self.task(number).done = true;
        let Some(around) = self.task(number).around else {
            let used = self.task(number).used;
            for caller in self.callers(number) {
                self.vm.pass(number, caller);
                let event = self.task(caller).event;
                self.task(event).used += used;
                self.task(caller).wait = Wait::Nothing;
            }
            return self.end(number);
        };
        let failed = self.vm.failed(number);
        let Wait::Parts(parts) = &self.task(around).wait else {
            unreachable!("it waits for its parts")
        };
        let parts = parts.clone();
        let over: Vec<bool> = parts.iter().map(|&part| self.task(part).done).collect();
        if !failed && over.contains(&false) {
            return;
        }
        self.seen.failed_parts += usize::from(failed);
        let mut results = vec![];
        for (&part, over) in parts.iter().zip(over) {
            if !over {
                self.remove(part);
            }
            results.push(over.then_some(part));
        }
        self.trace.push(format!("join {around} {results:?}"));
        self.vm.join(&results, around);
        self.task(around).wait = Wait::Nothing;
        for part in results.into_iter().flatten() {
            self.remove(part);
        }
    }

    /// Takes a task away, with its parts.
    fn remove(&mut self, number: u64) {
        if let Wait::Parts(parts) = &self.task(number).wait {
            for part in parts.clone() {
                self.remove(part);
            }
        }
        self.vm.free(number);
        self.tasks.retain(|task| task.number != number);
    }

    /// The end of an event, however it came.
    fn end(&mut self, event: u64) {
        let single = self.task(event).single;
        self.remove(event);
        self.settle(event);
        if single.is_some() {
            let numbers: Vec<u64> = self.tasks.iter().map(|it| it.number).collect();
            numbers.into_iter().for_each(|it| self.find_run(it));
        }
    }

    /// Stops the whole event of this task, and those that wait for its results.
    fn stop(&mut self, number: u64) {
        let event = self.task(number).event;
        let callers = self.callers(event);
        self.end(event);
        self.seen.stopped += 1;
        for caller in callers {
            // One of them may have been a part of another one.
            if self.tasks.iter().any(|task| task.number == caller) {
                self.stop(caller);
            }
        }
    }

    /// The scope and all inside it aren't open any more.
    fn leave(&mut self, scope: u64, closing: &mut Vec<u64>) {
        let Some(at) = self.answers.scopes.iter().position(|it| it.number == scope) else {
            return;
        };
        self.answers.scopes.remove(at);
        closing.push(scope);
        self.seen.closed += 1;
        let inner = self.answers.scopes.iter().filter(|it| it.parent == scope);
        for scope in inner.map(|it| it.number).collect::<Vec<_>>() {
            self.leave(scope, closing);
        }
    }

    fn close(&mut self, scope: u64) {
        let mut closing = vec![];
        self.leave(scope, &mut closing);
        closing.into_iter().for_each(|scope| self.vm.close(scope));
        self.stop_lost();
    }

    /// Closes any scope from outside.
    pub fn close_one(&mut self) {
        if self.answers.scopes.len() > 1 {
            let at = 1 + self.rng.below(self.answers.scopes.len() - 1);
            self.close(self.answers.scopes[at].number);
        }
    }

    /// Stops the tasks that are inside a scope that isn't open.
    fn stop_lost(&mut self) {
        while let Some(task) = self.tasks.iter().find(|task| {
            let open = |scope: &u64| self.answers.scopes.iter().any(|it| it.number == *scope);
            !self.vm.inside(task.number).iter().all(open)
        }) {
            let number = task.number;
            self.trace.push(format!("lost {number}"));
            self.stop(number);
        }
    }

    /// Some cleanup between two runs.
    pub fn clean(&mut self, work: usize) -> bool {
        self.vm.clean(work, &self.answers)
    }

    /// Every note, for a test that looks at what they hold.
    pub fn notes(&self) -> Vec<(Cell, u64)> {
        let notes = self.answers.notes.iter();
        notes.map(|note| (note.cell, note.old)).collect()
    }
}

/// A random value of this type. Scopes come from `scope`.
fn value(
    rng: &mut Rng,
    m: &Module,
    ty: u16,
    depth: usize,
    scope: &mut impl FnMut(&mut Rng, u16) -> u64,
) -> Value {
    let few = if depth > 3 { 1 } else { 4 };
    match m.types[usize::from(ty)] {
        Type::Int => Value::Int(rng.below(30) as i64 - 5),
        Type::Num => Value::Num(rng.pick(&[0.0, 1.5, -0.25, 1e6])),
        Type::Bool => Value::Bool(rng.percent(40)),
        Type::Text => Value::Text(rng.pick(&["", "a", "key", "é", "🙂 smile"]).into()),
        Type::Scope(kind) => Value::Scope(scope(rng, kind)),
        // No function comes from outside.
        Type::Func(_) => Value::Nil,
        Type::Opt(_) if depth > 3 || rng.percent(30) => Value::Nil,
        // One that holds itself has to end.
        Type::Record(_) if depth > 2 || rng.percent(5) => Value::Nil,
        Type::Opt(inner) => value(rng, m, inner, depth, scope),
        Type::List(item) => {
            let count = rng.below(few);
            let items = (0..count).map(|_| value(rng, m, item, depth + 1, scope));
            Value::List(items.collect())
        }
        Type::Map(key, item) => {
            let mut items: Vec<(Value, Value)> = vec![];
            for _ in 0..rng.below(few) {
                let key = value(rng, m, key, depth + 1, scope);
                if items.iter().all(|(other, _)| *other != key) {
                    items.push((key, value(rng, m, item, depth + 1, scope)));
                }
            }
            Value::Map(items)
        }
        Type::Record(record) => {
            let fields = m.records[usize::from(record)].fields.iter();
            Value::Record(
                fields
                    .map(|&ty| value(rng, m, ty, depth + 1, scope))
                    .collect(),
            )
        }
    }
}
