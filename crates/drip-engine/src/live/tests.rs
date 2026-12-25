//! Saved values on the real interpreter and a pretend disk: random types that change with a release, and stopping at every write.

mod model;
mod types;

use super::{APP, End, Live, Out, Outside};
use crate::saved::pretend::{Pretend, Rng};
use crate::saved::promises::many;
use crate::saved::{Saved, ToyVault};
use drip_code::border::{Interpreter, Value};
use drip_code::{
    Bug, Checked, Effect, Func, Ins, Is, Module, Op, Place, Scope, ScopeState, Shape, Start, Type,
    check,
};
use drip_vm::{Limits, Vm};
use std::sync::atomic::{AtomicUsize, Ordering};
use types::{Program, Renamed, Tree, convert, make, read, records, show};

fn ins(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: u8, results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs,
        lent: vec![false; inputs.into()],
        results: results.to_vec(),
        regs: regs.to_vec(),
        code: code.to_vec(),
        pauses: false,
        sets: results.is_empty(),
        inside: false,
    }
}

const LIMITS: Limits = Limits {
    steps: 1_000_000,
    depth: 200,
    copies: 1_000_000,
    bytes: 64 << 20,
    event: 1 << 20,
};

#[derive(Default)]
struct Phone(Vec<Out>);

impl Outside for Phone {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct App {
    live: Live<Vm>,
    phone: Phone,
}

impl App {
    fn start(disk: &Pretend, module: &Checked) -> Self {
        let mut phone = Phone::default();
        let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
        let live = Live::new(Vm::empty(LIMITS), module.clone(), Some(saved), &mut phone);
        App { live, phone }
    }

    fn event(&mut self, name: &str, inputs: &[i64]) {
        let start = self.live.vm.name(name);
        let inputs = inputs.iter().map(|&n| Value::Int(n)).collect();
        self.live.event(&mut self.phone, APP, start, inputs);
    }

    /// Answers the `Ask` that the last event waits at.
    fn answer(&mut self) {
        let calls = self.phone.0.iter().rev();
        let mut calls = calls.filter_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        let call = calls.next().expect("it asked");
        self.live.answer(&mut self.phone, call, Vec::new());
        let ended = matches!(self.phone.0.last(), Some(Out::Ended { end: End::Done, .. }));
        assert!(ended, "{:?}", self.phone.0);
    }

    /// The only state
    fn shown(&self, program: &Program) -> String {
        let first = self.live.versions[0].states[0].first;
        let values = self.live.vm.state_values(APP, first);
        read(program, &self.live.vm, &values.expect("it isn't deep"))
    }

    fn no_fit(&self) -> bool {
        let bad = |out: &Out| matches!(out, Out::BadFirst | Out::BadTurn { .. });
        assert!(!self.phone.0.iter().any(bad));
        let mut said = self.phone.0.iter();
        said.any(|out| matches!(out, Out::NoFit { .. }))
    }

    /// Those of the state with this name
    fn entries(&mut self, name: &str) -> usize {
        let all = self.live.saved().expect("it saves").under(b"");
        all.filter(|(key, _)| is_of(key, name)).count()
    }

    fn flush(&mut self) -> bool {
        self.live.saved().expect("it saves").flush().is_ok()
    }
}

/// Whether this is a key of the state with this name.
fn is_of(key: &[u8], name: &str) -> bool {
    key.windows(name.len()).any(|part| part == name.as_bytes())
}

/// One release: what its state is after `set` before the pause, and after it.
struct Release {
    program: Program,
    set: Tree,
    after: Tree,
    module: Checked,
}

impl Release {
    fn random(program: Program, rng: &mut Rng) -> Option<Self> {
        let set = program.random_value(rng);
        let mut after = set.clone();
        let changes = (0..rng.below(4)).filter_map(|_| program.random_change(&mut after, rng));
        let changes: Vec<_> = changes.collect();
        let module = make(&program, &set, &after, &changes)?;
        Some(Release {
            program,
            set,
            after,
            module,
        })
    }

    fn two(rng: &mut Rng) -> Option<(Self, Self)> {
        let old = Program::random(rng);
        let mut new = old.clone();
        for _ in 0..rng.below(3) {
            new = new.changed(rng);
        }
        Some((Self::random(old, rng)?, Self::random(new, rng)?))
    }

    /// What this release shows of what `other` saved, and whether that fits.
    fn of(&self, other: &Self, tree: &Tree) -> (String, bool) {
        let found = convert(&other.program, &self.program, tree);
        let shown = show(&self.program, found.as_ref().unwrap_or(&self.program.first));
        (shown, found.is_some())
    }

    /// Sets the state, and looks at it and its entries before and after the pause.
    fn sets(&self, app: &mut App) {
        app.event("set", &[]);
        for (at, tree) in [&self.set, &self.after].into_iter().enumerate() {
            if at == 1 {
                app.answer();
            }
            assert_eq!(app.shown(&self.program), show(&self.program, tree));
            let entries = app.entries(self.program.name());
            assert_eq!(entries, 1 + records(tree), "nothing is left over");
        }
    }

    /// Starts the app with what `other` saved.
    fn finds(&self, disk: &Pretend, other: &Self, tree: &Tree) -> App {
        let app = App::start(disk, &self.module);
        let (shown, fits) = self.of(other, tree);
        assert_eq!(app.no_fit(), !fits);
        assert_eq!(app.shown(&self.program), shown);
        app
    }

    /// Starts the app after that.
    fn finds_first(&self, disk: &Pretend) {
        let app = App::start(disk, &self.module);
        assert!(!app.no_fit());
        assert_eq!(
            app.shown(&self.program),
            show(&self.program, &self.program.first)
        );
    }

    /// Nothing private is in the files as it is, also when an older release wrote it before it was private.
    fn hides(&self, app: &mut App, disk: &Pretend) {
        if app.flush() {
            let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
            // What an older release has under another name stays where it was.
            let is_there = |(key, _): (&crate::saved::Bytes, _)| {
                !is_of(key, self.program.name()) || saved.is_in(self.program.place, key)
            };
            assert!(saved.under(b"").all(is_there));
        }
        if self.program.private && app.flush() {
            let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
            assert!(saved.under(b"").all(|(key, _)| saved.is_private(key)));
        }
    }
}

/// The phone may clear its cache between two starts, and then nothing is left of a state that was in this place.
fn cleared(place: Place, disk: &Pretend, rng: &mut Rng) -> bool {
    let clears = rng.percent(25);
    if clears {
        disk.world().clear_cache();
    }
    clears && place == Place::Cache
}

/// What the random updates reach.
static SAME: AtomicUsize = AtomicUsize::new(0);
static FITS: AtomicUsize = AtomicUsize::new(0);
static NO_FIT: AtomicUsize = AtomicUsize::new(0);
static CLEARED: AtomicUsize = AtomicUsize::new(0);
static MOVED: AtomicUsize = AtomicUsize::new(0);
static RENAMED: AtomicUsize = AtomicUsize::new(0);
static TURNED: AtomicUsize = AtomicUsize::new(0);

fn update(seed: u64) {
    let rng = &mut Rng(seed);
    let Some((old, new)) = Release::two(rng) else {
        return;
    };
    let disk = Pretend::new(seed);
    let mut app = App::start(&disk, &old.module);
    assert_eq!(
        app.shown(&old.program),
        show(&old.program, &old.program.first)
    );
    old.sets(&mut app);
    let (shown, fits) = new.of(&old, &old.after);
    let reached = match fits {
        true if old.program.means() == new.program.means() => &SAME,
        true => &FITS,
        false => &NO_FIT,
    };
    reached.fetch_add(1, Ordering::Relaxed);
    if old.program.place != new.program.place {
        MOVED.fetch_add(1, Ordering::Relaxed);
    }
    let renamed = new.program.renamed != Renamed::No;
    match new.program.renamed {
        Renamed::No => 0,
        Renamed::Yes => RENAMED.fetch_add(1, Ordering::Relaxed),
        Renamed::Turned => TURNED.fetch_add(1, Ordering::Relaxed),
    };
    let mut app = if rng.percent(30) {
        // While the app runs. A state of the same type goes on.
        app.live.load(&mut app.phone, new.module.clone(), true);
        assert_eq!(app.no_fit(), !fits);
        assert_eq!(app.shown(&new.program), shown);
        app
    } else {
        drop(app);
        if cleared(old.program.place, &disk, rng) {
            CLEARED.fetch_add(1, Ordering::Relaxed);
            new.finds_first(&disk);
            return;
        }
        new.finds(&disk, &old, &old.after)
    };
    new.hides(&mut app, &disk);
    if rng.percent(40) {
        // The new one has only moved it, or copied it to another name. So the older release finds what it left.
        drop(app);
        let place = if renamed { &old } else { &new }.program.place;
        if cleared(place, &disk, rng) {
            old.finds_first(&disk);
            return;
        }
        old.finds(&disk, &old, &old.after);
        return;
    }
    new.sets(&mut app);
    drop(app);
    drop(new.finds(&disk, &new, &new.after));
    // Under another name each has a value of its own.
    let last = if renamed { &old } else { &new };
    old.finds(&disk, last, &last.after);
}

#[test]
fn random_updates_and_going_back() {
    many(25_000, update);
    let reached = [&SAME, &FITS, &NO_FIT, &CLEARED, &MOVED, &RENAMED, &TURNED];
    let reached = reached.map(|n| n.load(Ordering::Relaxed));
    println!(
        "the same type, another that fits, one that doesn't, cleared, moved, renamed, turned: {reached:?}"
    );
    assert!(reached.iter().all(|&n| n > 1_000), "{reached:?}");
}

/// An old release sets its state in two steps, a new one starts and does the same. It stops at every step of the disk.
fn stopped(seed: u64) {
    let rng = &mut Rng(seed);
    let Some((old, new)) = Release::two(rng) else {
        return;
    };
    // Everything that the new release may find, in order.
    let mut may_be = vec![(show(&new.program, &new.program.first), true)];
    may_be.extend([&old.set, &old.after].map(|tree| new.of(&old, tree)));
    may_be.extend([&new.set, &new.after].map(|tree| new.of(&new, tree)));
    let part = rng.below(101);
    for left in 0.. {
        let disk = Pretend::new(seed);
        // Reading is no step, but the first start of a file is.
        let mut safe = 0;
        disk.world().left = left;
        disk.world().part = part;
        let mut at = 0;
        for release in [&old, &new] {
            let mut app = App::start(&disk, &release.module);
            for step in 0..2 {
                match step {
                    0 => app.event("set", &[]),
                    _ => app.answer(),
                }
                at += 1;
                if app.flush() {
                    safe = at;
                }
            }
        }
        let done = !disk.world().stopped;
        disk.world().restart();
        if rng.percent(50) {
            disk.world().lose_power();
        }
        let app = App::start(&disk, &new.module);
        let found = (app.shown(&new.program), !app.no_fit());
        let mut good = may_be[safe..].iter();
        assert!(
            good.any(|it| *it == found),
            "stopped at {left}: {found:?}\nisn't in {:?}",
            &may_be[safe..]
        );
        if done {
            return;
        }
    }
}

#[test]
fn stopping_at_every_write_of_an_update() {
    many(400, stopped);
}

/// `scope Account(key number: int) { saved n = 0 }`, a scope `Page` in it with the same, and `saved log = 0` in the app.
fn accounts() -> Checked {
    use Op::{Forget, GetS, Int, Move, Open, Ret, SetS, Undo};
    let (int, account, page) = (0, 1, 2);
    let state = |scope: u16, name: &str| ScopeState {
        scope,
        name: name.into(),
        means: "int".into(),
        saved: Some(0),
        private: false,
        place: Place::Files,
        first: scope.into(),
    };
    let scope = |name: &str, parent| Scope {
        name: name.into(),
        parent,
        key: vec![int],
        many: false,
    };
    let zero = |of: &[u16]| {
        let to = of.len() as u8;
        let code = [ins(Int, to, 0, 0, 0), ins(Ret, to, 0, 0, 0)];
        func(to, &[int], &[of, &[int]].concat(), &code)
    };
    let end = ins(Ret, 0, 0, 0, 0);
    // Register 0 is the number of the account, and 1 a value.
    let put = [
        ins(Move, 3, 0, 0, 0),
        ins(Open, 2, 0, 0, 1),
        ins(SetS, 1, 2, 0, 1),
        ins(Move, 5, 2, 0, 0),
        ins(Move, 6, 0, 0, 0),
        ins(Open, 4, 0, 0, 2),
        ins(SetS, 1, 4, 0, 2),
    ];
    let forget = [
        ins(SetS, 1, 0, 0, 0),
        ins(Move, 3, 0, 0, 0),
        ins(Forget, 2, 0, 0, 1),
    ];
    let look = [
        ins(Move, 3, 0, 0, 0),
        ins(Open, 2, 0, 0, 1),
        ins(GetS, 1, 2, 0, 1),
        ins(SetS, 1, 0, 0, 0),
    ];
    let starts = [
        ("put", put.to_vec()),
        ("forget", forget.to_vec()),
        ("look", look.to_vec()),
        ("undo", [&forget[..], &[ins(Undo, 0, 0, 0, 0)]].concat()),
        ("again", [&forget[..], &put].concat()),
    ];
    let mut module = Module {
        types: vec![Type::Int, Type::Scope(1), Type::Scope(2)],
        scopes: vec![scope("Account", 0), scope("Page", 1)],
        states: vec![state(0, "log"), state(1, "n"), state(2, "n")],
        shapes: vec![Shape {
            slots: vec![int],
            is: Is::Plain("int".into()),
        }],
        funcs: vec![zero(&[]), zero(&[account]), zero(&[page])],
        ..Module::default()
    };
    for (name, mut code) in starts {
        // `Forget` has an int in the place of a result, and `Open` the scope.
        let regs = match name {
            "forget" | "undo" => vec![int; 4],
            "again" => {
                for one in &mut code[3..] {
                    let moved = |r: u8| if r > 1 { r + 2 } else { r };
                    (one.a, one.b) = (moved(one.a), moved(one.b));
                }
                vec![int, int, int, int, account, int, page, account, int]
            }
            _ => vec![int, int, account, int, page, account, int],
        };
        code.push(end);
        module.starts.push(Start {
            name: name.into(),
            func: module.funcs.len() as u32,
            after: false,
            every: false,
        });
        module.funcs.push(func(2, &[], &regs, &code));
    }
    check(module).unwrap()
}

/// All that is saved, in the order of the keys: `log`, then `n` of each account before that of its page.
fn kept(app: &mut App) -> Vec<i64> {
    let all = app.live.saved().unwrap().under(b"");
    let numbers = all.map(|(_, bytes)| {
        let last = bytes.last_chunk().expect("an int is at the end");
        i64::from_le_bytes(*last)
    });
    numbers.collect()
}

const ONE: i64 = 0x1122_3344_5566_7788;
const TWO: i64 = 0x2233_4455_6677_8811;

/// An event, and what is saved after it.
type Step = (&'static str, [i64; 2], &'static [i64]);

const STEPS: [Step; 9] = [
    ("put", [1, ONE], &[ONE, ONE]),
    // Closes the first one.
    ("put", [2, TWO], &[ONE, ONE, TWO, TWO]),
    ("forget", [3, 5], &[5, ONE, ONE, TWO, TWO]),
    ("forget", [1, 6], &[6, TWO, TWO]),
    ("look", [1, 0], &[0, TWO, TWO]),
    ("put", [1, 7], &[0, 7, 7, TWO, TWO]),
    // The one that is open. What the event does after it counts.
    ("again", [1, 8], &[8, 8, 8, TWO, TWO]),
    // What the event sets goes back. What it forgot doesn't come back.
    ("undo", [1, 9], &[8, TWO, TWO]),
    ("forget", [2, 10], &[10]),
];

#[test]
fn forgetting_an_account() {
    let disk = Pretend::new(1);
    let module = accounts();
    let mut app = App::start(&disk, &module);
    for (name, inputs, wanted) in STEPS {
        app.phone.0.clear();
        app.event(name, &inputs);
        assert_eq!(kept(&mut app), wanted, "{name} {inputs:?}");
        assert!(app.flush());
        for number in [ONE, TWO] {
            let bytes = number.to_le_bytes();
            let world = disk.world();
            let mut files = world.all_bytes().into_iter();
            let there = files.any(|file| file.windows(8).any(|at| at == bytes));
            assert_eq!(there, wanted.contains(&number), "{name} {inputs:?}");
        }
        if name == "again" {
            let closed = app.phone.0.iter();
            let closed = closed.filter(|out| matches!(out, Out::Closed { .. }));
            assert_eq!(closed.count(), 2, "the account and its page");
        }
    }
    drop(app);
    assert_eq!(kept(&mut App::start(&disk, &module)), [10]);
}

#[test]
fn stopping_at_every_write_of_forgetting() {
    let module = accounts();
    for left in 0.. {
        for part in [0, 50, 100] {
            for power in [false, true] {
                let disk = Pretend::new(left as u64);
                disk.world().left = left;
                disk.world().part = part;
                let mut app = App::start(&disk, &module);
                let mut safe = 0;
                for (at, (name, inputs, _)) in STEPS.iter().enumerate() {
                    app.event(name, inputs);
                    if app.flush() {
                        safe = at + 1;
                    }
                }
                drop(app);
                let done = !disk.world().stopped;
                disk.world().restart();
                if power {
                    disk.world().lose_power();
                }
                let found = kept(&mut App::start(&disk, &module));
                let mut may_be = vec![&[][..]];
                may_be.extend(STEPS.iter().map(|step| step.2));
                assert!(may_be[safe..].contains(&&found[..]), "{left}: {found:?}");
                if done && part == 100 && power {
                    return;
                }
            }
        }
    }
}

/// Events that go on for ever, and some that only look like it. `wait` is an effect, and `Single` 0 gives an int.
fn loops() -> Checked {
    use Op::{Ask, Back, Int, Loop, Ret, Single, Together};
    let int = 0;
    let end = ins(Ret, 0, 0, 0, 0);
    let one = [ins(Int, 0, 0, 0, 1), end];
    let fetch = [ins(Ask, 0, 0, 0, 0), ins(Int, 0, 0, 0, 1), end];
    // Registers from 1 on are a row: a result, or a place for one, and then inputs.
    let forever = |op, k| [ins(op, 1, 0, 0, k), ins(Back, 0, 0, 0, 0)];
    // This many times, as input 0 says.
    let many = |op, k| [ins(op, 2, 0, 0, k), ins(Loop, 1, 0, 0, 0), end];
    let count = |op, k| {
        let mut code = vec![ins(Int, 1, 0, 0, 0)];
        code.extend(many(op, k).map(|mut one| {
            // `Loop` goes back to the instruction after the first one.
            if one.op == Loop {
                one.k = 1;
            }
            one
        }));
        code
    };
    let single = |code: &[Ins], pauses| Func {
        pauses,
        sets: false,
        ..func(0, &[int], &[int, int], code)
    };
    let part = |code: &[Ins]| Func {
        pauses: true,
        sets: false,
        ..func(0, &[1], &[1, 1, 1], code)
    };
    let event = |inputs, code: &[Ins]| Func {
        pauses: true,
        ..func(inputs, &[], &[int, int, int, int], code)
    };
    let both = |code: &[Ins]| Func {
        pauses: true,
        ..func(0, &[], &[int, 1, 1], code)
    };
    let funcs = [
        ("one", single(&one, false)),
        ("fetch", single(&fetch, true)),
        ("singles", event(0, &forever(Single, 0))),
        ("asks", event(0, &forever(Ask, 0))),
        ("fetches", event(0, &forever(Single, 1))),
        ("count", event(1, &count(Single, 0))),
        ("parts", both(&forever(Together, 0))),
        // A part that waits for two more of itself, and so on
        ("grows", both(&forever(Together, 1))),
        ("", part(&[ins(Op::Bool, 0, 0, 0, 0), end])),
        (
            "",
            part(&[ins(Together, 1, 0, 0, 1), ins(Op::Bool, 0, 0, 0, 0), end]),
        ),
    ];
    let mut module = Module {
        types: vec![Type::Int, Type::Bool],
        effects: vec![Effect {
            name: "wait".into(),
            tells: false,
            inputs: Vec::new(),
            results: Vec::new(),
        }],
        groups: vec![vec![8, 8], vec![9, 9]],
        ..Module::default()
    };
    for (at, (name, func)) in funcs.into_iter().enumerate() {
        if !name.is_empty() {
            module.starts.push(Start {
                name: name.into(),
                func: at as u32,
                after: false,
                every: false,
            });
        }
        module.funcs.push(func);
    }
    check(module).unwrap()
}

/// How the first task that began in this event ended.
fn ending(app: &App) -> Option<End> {
    let mut said = app.phone.0.iter();
    let first = said.find_map(|out| match out {
        Out::Began { task, .. } => Some(*task),
        _ => None,
    });
    said.find_map(|out| match out {
        Out::Ended { task, end } if Some(*task) == first => Some(*end),
        _ => None,
    })
}

#[test]
fn an_event_that_never_ends_is_a_bug() {
    let mut app = App::start(&Pretend::new(1), &loops());
    // The limit is a million steps, and each run counts as a thousand.
    for name in ["singles", "parts", "grows"] {
        app.phone.0.clear();
        app.event(name, &[]);
        assert_eq!(ending(&app), Some(End::Bug), "{name}");
        let (_, failure) = app.live.vm.failure().expect("it says where");
        assert_eq!(failure.bug, Bug::Time, "{name}");
        assert!(app.live.tasks.is_empty(), "{name}");
    }
    // Each time a run of the event and one of `one`
    for (times, end) in [(400, End::Done), (600, End::Bug)] {
        app.phone.0.clear();
        app.event("count", &[times]);
        assert_eq!(ending(&app), Some(end), "{times}");
    }
}

#[test]
fn an_event_that_waits_for_the_network_goes_on() {
    for name in ["asks", "fetches"] {
        let mut app = App::start(&Pretend::new(1), &loops());
        app.event(name, &[]);
        for _ in 0..5_000 {
            let calls = app.phone.0.iter().rev();
            let mut calls = calls.filter_map(|out| match out {
                Out::Start { call, .. } => Some(*call),
                _ => None,
            });
            let call = calls.next().expect("it asked");
            app.phone.0.clear();
            app.live.answer(&mut app.phone, call, Vec::new());
            // Another event that takes most of its own steps
            app.event("count", &[300]);
            let asks = matches!(app.phone.0[..], [.., Out::Ended { end: End::Done, .. }]);
            assert!(asks, "{name}");
        }
    }
}

#[test]
fn record_entry_id_u32_max_does_not_panic_on_open() {
    use crate::live::shape::{Shapes, put, put_number};
    use crate::saved::{Changes, Value as SavedValue};
    // Module with one saved record state `r: R` where `type R { x: int }`.
    let module = check(Module {
        types: vec![Type::Int, Type::Record(0)],
        records: vec![drip_code::Record {
            name: "R".into(),
            fields: vec![0],
        }],
        shapes: vec![
            Shape {
                slots: vec![0],
                is: Is::Plain("int".into()),
            },
            Shape {
                slots: vec![1],
                is: Is::Record {
                    name: "R".into(),
                    fields: vec![drip_code::Field {
                        name: "x".into(),
                        shape: 0,
                        default: None,
                    }],
                },
            },
        ],
        funcs: vec![func(
            0,
            &[1],
            &[1, 0],
            &[
                ins(Op::Int, 1, 0, 0, 0),
                ins(Op::New, 0, 1, 0, 0),
                ins(Op::Ret, 0, 1, 0, 0),
            ],
        )],
        scopes: vec![Scope {
            name: "app".into(),
            parent: 0,
            key: vec![],
            many: false,
        }],
        states: vec![ScopeState {
            scope: 0,
            name: "r".into(),
            means: String::new(),
            saved: Some(1),
            private: false,
            place: Place::Files,
            first: 0,
        }],
        ..Module::default()
    })
    .unwrap();

    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    let shapes = Shapes::new(&module);
    // Key for root state `r`: `\0` + len(1) + `r`
    let mut key = vec![0u8];
    put(&mut key, b"r");
    let mut root = Vec::new();
    put(&mut root, &shapes.describe(1));
    put_number(&mut root, u32::MAX as usize);
    let mut row_key = key.clone();
    row_key.extend(u32::MAX.to_be_bytes());
    let row_body = 42_i64.to_le_bytes().to_vec();
    let mut changes = Changes::new();
    changes.insert(
        key.into(),
        Some(SavedValue {
            bytes: root.into(),
            place: Place::Files,
            private: false,
        }),
    );
    changes.insert(
        row_key.into(),
        Some(SavedValue {
            bytes: row_body.into(),
            place: Place::Files,
            private: false,
        }),
    );
    saved.write(changes, false).unwrap();
    saved.flush().unwrap();
    drop(saved);

    // Opening must not panic on `u32::MAX + 1`, and the saved field value `42` must be restored.
    let app = App::start(&disk, &module);
    let first = app.live.versions[0].states[0].first;
    let [Value::Row(row)] = &app.live.vm.state_values(APP, first).unwrap()[..] else {
        panic!("expected restored record");
    };
    assert_eq!(app.live.vm.row_values(*row).unwrap(), [Value::Int(42)]);
}
