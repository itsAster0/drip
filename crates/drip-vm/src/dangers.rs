//! What `docs/events.md` calls dangers, with one test for each. The last ones run random apps and look at everything that is kept.

use crate::heap::{Kind, Owner};
use crate::task::Wait;
use crate::{Limits, Vm};
use drip_code::border::{APP, Cell, Code, Engine, Interpreter, More, Rest, Value};
use drip_code::host::{Host, Now};
use drip_code::{
    Bug, Effect, Func, Ins, Module, Op, Record, Scope, ScopeState, Start, State, Type, check,
};
use drip_fuzz::{Simple, moved, random_tasks};

const LIMITS: Limits = Limits {
    steps: 10_000,
    depth: 50,
    copies: 10_000,
    bytes: 1 << 20,
    event: 9 << 10,
};

/// Keeps every note, and the scopes that are open: the one around it, the kind and the number.
#[derive(Default)]
struct Notes {
    notes: Vec<(Cell, u64)>,
    open: Vec<(u64, u32, u64)>,
    host: Option<Host>,
}

impl drip_code::views::Hears for Notes {
    fn host(&mut self) -> Option<&mut Host> {
        self.host.as_mut()
    }
}

impl Engine for Notes {
    fn noted(&self, _: Cell) -> bool {
        false
    }
    fn changes(&mut self, cell: Cell, old: u64, _: Option<More>) {
        self.notes.push((cell, old));
    }
    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        let mut open = self.open.iter();
        open.find(|it| (it.0, it.1) == (parent, kind))
            .map(|it| it.2)
    }
    fn saved(&self, _: u64, _: u32) -> Option<&drip_code::border::Kept> {
        None
    }

    fn rows(&self, _: &mut dyn FnMut(drip_code::border::Row)) {}

    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        self.notes.iter().for_each(|&(cell, old)| each(cell, old));
    }
}

const INT: u16 = 0;
const BOOL: u16 = 1;
const TEXT: u16 = 2;
const INTS: u16 = 3;
/// Record 0: a List(Int) and an Int.
const NOTE: u16 = 4;
const LISTS: u16 = 5;
const ACCOUNT: u16 = 6;
const BUS: u16 = 7;
const COUNTS: u16 = 8;
/// Record 1: holds itself.
const NODE: u16 = 9;
const MAYBE: u16 = 10;

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: &[u16], results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs: inputs.len() as u8,
        lent: vec![false; inputs.len()],
        results: results.to_vec(),
        regs: [inputs, regs].concat(),
        code: code.to_vec(),
        pauses: true,
        sets: true,
        inside: false,
    }
}

fn first(inputs: &[u16], results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        pauses: false,
        sets: false,
        ..func(inputs, results, regs, code)
    }
}

/// The states: 0 `list` of the app starts as [7], 1 `note` of the app as a new record, 2 `mine` of an account as [3], and 3 `count` of the
/// app as 5. Functions 0 to 3 give these. The rest are the starts, `0`, `1`, and so on.
fn module(funcs: Vec<Func>) -> Module {
    let of = |scope, name: &str, first| ScopeState {
        scope,
        name: name.into(),
        means: String::new(),
        saved: None,
        private: false,
        place: drip_code::Place::Files,
        first,
    };
    let list = |n: i32| {
        [
            i(Op::Int, 1, 0, 0, n),
            i(Op::NewL, 2, 0, 0, 0),
            i(Op::Push, 2, 1, 0, 0),
            i(Op::Ret, 2, 0, 0, 0),
        ]
    };
    let mut all = vec![
        first(&[], &[INTS], &[INT, INT, INTS], &list(7)),
        first(
            &[],
            &[NOTE],
            &[INTS, INT, NOTE],
            &[
                i(Op::NewL, 0, 0, 0, 0),
                i(Op::Int, 1, 0, 0, 1),
                i(Op::Push, 0, 1, 0, 0),
                i(Op::New, 2, 0, 0, 0),
                i(Op::Ret, 2, 0, 0, 0),
            ],
        ),
        first(&[ACCOUNT], &[INTS], &[INT, INTS], &list(3)),
        first(
            &[],
            &[INT],
            &[INT],
            &[i(Op::Int, 0, 0, 0, 5), i(Op::Ret, 0, 0, 0, 0)],
        ),
    ];
    let starts = (0..funcs.len()).map(|at| Start {
        name: at.to_string(),
        func: at as u32 + 4,
        after: false,
        every: false,
    });
    let starts = starts.collect();
    all.extend(funcs);
    let effect = |name: &str, inputs: &[u16], results: &[u16]| Effect {
        name: name.into(),
        tells: false,
        inputs: inputs.to_vec(),
        results: results.to_vec(),
    };
    Module {
        types: vec![
            Type::Int,
            Type::Bool,
            Type::Text,
            Type::List(INT),
            Type::Record(0),
            Type::List(INTS),
            Type::Scope(1),
            Type::Scope(2),
            Type::Map(TEXT, INT),
            Type::Record(1),
            Type::Opt(NODE),
        ],
        records: vec![
            Record {
                name: "Note".into(),
                fields: vec![INTS, INT],
            },
            Record {
                name: "Node".into(),
                fields: vec![MAYBE],
            },
        ],
        scopes: vec![
            Scope {
                name: "Account".into(),
                parent: 0,
                key: vec![TEXT],
                many: false,
            },
            Scope {
                name: "Bus".into(),
                parent: 0,
                key: vec![],
                many: false,
            },
        ],
        states: vec![
            of(0, "list", 0),
            of(0, "note", 1),
            of(1, "mine", 2),
            of(0, "count", 3),
        ],
        effects: vec![
            effect("wait", &[], &[]),
            effect("show", &[INTS], &[]),
            effect("lists", &[], &[LISTS, COUNTS]),
            effect("scope", &[], &[ACCOUNT]),
            effect("node", &[NODE], &[NODE]),
            effect("text", &[TEXT], &[TEXT]),
            effect("note", &[NOTE], &[]),
        ],
        starts,
        texts: vec!["ab".into(), "a".into(), "b".into()],
        funcs: all,
        ..Module::default()
    }
}

struct App {
    vm: Vm,
    notes: Notes,
    code: Code,
    /// The number of the type `LISTS`.
    lists: u16,
    last: u64,
}

impl App {
    fn new(module: Module) -> App {
        let mut vm = Vm::empty(LIMITS);
        vm.always_clean(Some(usize::MAX));
        let code = vm.load(1, check(module).unwrap());
        let mut notes = Notes::default();
        assert!(vm.open(APP, 0, 0, 0, &mut notes));
        App {
            lists: vm.world.versions[0].types[usize::from(LISTS)],
            vm,
            notes,
            code,
            last: 100,
        }
    }

    fn of(funcs: Vec<Func>) -> App {
        App::new(module(funcs))
    }

    fn begin_in(&mut self, start: usize, scope: u64, inputs: Vec<Value>) -> Option<u64> {
        self.last += 1;
        let name = self.vm.name(&start.to_string());
        let version = self.vm.world.versions.last().unwrap().number;
        let good = self.vm.begin(self.last, version, name, scope, inputs);
        good.then_some(self.last)
    }

    fn begin(&mut self, start: usize) -> u64 {
        self.begin_in(start, APP, vec![]).expect("no inputs")
    }

    fn run(&mut self, task: u64) -> Rest {
        let rest = Interpreter::run(&mut self.vm, task, &mut 0, &mut self.notes);
        self.look();
        rest
    }

    /// Runs up to the effect with this name, and gives its inputs.
    fn asks(&mut self, task: u64, name: &str) -> Vec<Value> {
        let rest = self.run(task);
        let effect = self.vm.name(name);
        assert_eq!(rest, Rest::Ask { effect }, "{:?}", self.vm.failure());
        self.vm.asked(task)
    }

    fn look(&self) {
        look(&self.vm, &self.notes.notes);
    }

    /// Uses the free places and blocks again, so that whatever cleanup forgot shows.
    fn garbage(&mut self) {
        while Interpreter::clean(&mut self.vm, usize::MAX, &self.notes) {}
        let texts: Vec<_> = (0..40)
            .map(|_| Value::List(vec![Value::Int(99); 3]))
            .collect();
        let make = Value::List(texts);
        for _ in 0..3 {
            let make = std::slice::from_ref(&make);
            self.vm.values(make.to_vec(), &[self.lists]).unwrap();
        }
    }

    /// An account with this key, opened by a task that stands at its `Open`.
    fn open(&mut self, task: u64, scope: u64) -> bool {
        let rest = self.run(task);
        let Rest::Open { parent, kind, key } = rest else {
            panic!("{rest:?}")
        };
        let good = self.vm.open(scope, parent, kind, key, &mut self.notes);
        if good {
            self.notes.open.push((parent, kind, scope));
            self.vm.opened(task, scope);
        }
        good
    }

    fn close(&mut self, scope: u64) {
        self.vm.close(scope);
        self.notes.open.retain(|it| it.2 != scope);
    }

    fn undo(&mut self) {
        while let Some((cell, old)) = self.notes.notes.pop() {
            self.vm.set(cell, old);
        }
    }
}

/// Everything that is kept has its type down to the last item. Each list or map in a second place has the mark, and one without
/// it has one owner.
fn look(vm: &Vm, notes: &[(Cell, u64)]) {
    assert!(!vm.heap.has_event(), "something is still in the arena");
    let mut seen = std::collections::HashSet::new();
    let mut owned = std::collections::HashSet::new();
    let world = &vm.world;
    for (&scope_id, scope) in &world.scopes {
        if !scope.open {
            continue;
        }
        for (slot_idx, slot) in scope.values.iter().enumerate() {
            let value = world
                .values
                .iter()
                .position(|it| it.kind == scope.kind && it.slot as usize == slot_idx)
                .expect("every open state slot has a value id") as u32;
            walk(
                vm,
                slot.value,
                slot.ty,
                Expect::Cell(Cell::State {
                    scope: scope_id,
                    value,
                }),
                &mut seen,
            );
        }
    }
    for slot in world.keys.iter().flat_map(|key| &key.parts) {
        walk(vm, slot.value, slot.ty, Expect::Shared, &mut seen);
    }
    for &(cell, old) in notes {
        let ty = match cell {
            Cell::State { value, .. } => {
                let at = world.values[value as usize];
                world.kinds[usize::from(at.kind)].values[at.slot as usize].ty
            }
            Cell::Field { column, row } => {
                let record = Type::Record(vm.heap.record_of[column as usize]);
                let ty = vm.heap.types.iter().position(|&it| it == record).unwrap();
                walk(vm, row.into(), ty as u16, Expect::Shared, &mut seen);
                vm.heap.field_types[column as usize]
            }
        };
        walk(vm, old, ty, Expect::Shared, &mut seen);
    }
    for task in &world.tasks {
        let version = &world.versions[world.version(task.version)];
        match task.wait {
            Wait::Over => continue,
            Wait::Done => {
                let results = version.results(task.func);
                let count = results.len();
                for (ty, &value) in results.zip(task.results(count)) {
                    walk(vm, value, ty, Expect::Reg, &mut seen);
                }
                continue;
            }
            _ => {}
        }
        for (base, at, waits) in crate::world::frames(&task.stack, world.spot(task)) {
            let place = version.place(at);
            let states = if waits {
                version.module.waiting(place.func, place.at)
            } else {
                version.module.states(place.func, place.at)
            };
            for (reg, state) in states.iter().enumerate() {
                if *state == State::Unset {
                    continue;
                }
                let ty = version.types[usize::from(version.module.funcs[place.func].regs[reg])];
                let value = task.stack[base + reg];
                walk(vm, value, ty, Expect::Reg, &mut seen);
                if *state == State::Owned && owner_of(vm, value, ty) == Some(Owner::Reg) {
                    let new = owned.insert((vm.heap.kinds[usize::from(ty)] == Kind::Map, value));
                    assert!(new, "one unshared list has two owners");
                }
            }
        }
    }
    vm.heap.count();
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    Shared,
    Reg,
    Cell(Cell),
}

impl Expect {
    fn key(self) -> (u8, u64, u32) {
        match self {
            Expect::Shared => (0, 0, 0),
            Expect::Reg => (1, 0, 0),
            Expect::Cell(Cell::State { scope, value }) => (2, scope, value),
            Expect::Cell(Cell::Field { column, row }) => (3, u64::from(column), row),
        }
    }
}

/// The owner of a list or map, or None for any other value (including `SOME_ZERO`).
fn owner_of(vm: &Vm, value: u64, ty: u16) -> Option<Owner> {
    if value == u64::MAX {
        return None;
    }
    match vm.heap.kinds[usize::from(ty)] {
        Kind::List => Some(vm.heap.lists[value as usize].owner),
        Kind::Map => Some(vm.heap.maps[value as usize].owner),
        _ => None,
    }
}

fn walk(
    vm: &Vm,
    value: u64,
    ty: u16,
    expect: Expect,
    seen: &mut std::collections::HashSet<(u64, u16, (u8, u64, u32))>,
) {
    let mut left = vec![(value, ty, expect)];
    while let Some((value, ty, expect)) = left.pop() {
        if !seen.insert((value, ty, expect.key())) {
            continue;
        }
        assert!(vm.world.has(&vm.heap, value, ty), "not a value of its type");
        if let Some(owner) = owner_of(vm, value, ty) {
            let ok = match expect {
                Expect::Shared => owner == Owner::Shared,
                Expect::Reg => matches!(owner, Owner::Reg | Owner::Shared),
                Expect::Cell(cell) => owner == Owner::Shared || owner == Owner::Cell(cell),
            };
            assert!(
                ok,
                "wrong owner {owner:?} for {expect:?} (value {value}, ty {ty})"
            );
        }
        let at = value as usize;
        match vm.heap.types[usize::from(ty)] {
            Type::Opt(_) if value == 0 || value == u64::MAX => {}
            Type::Opt(inner) => left.push((value, inner, expect)),
            Type::List(item) => {
                let items = vm.heap.lists[at].items.iter();
                left.extend(items.map(|&value| (value, item, Expect::Shared)));
            }
            Type::Map(key, item) => {
                let map = &vm.heap.maps[at];
                left.extend(map.keys.iter().map(|&value| (value, key, Expect::Shared)));
                left.extend(
                    map.values
                        .iter()
                        .map(|&value| (value, item, Expect::Shared)),
                );
            }
            Type::Record(record) => {
                let table = &vm.heap.tables[usize::from(record)];
                for column in table.first..table.first + table.width {
                    let value = vm.heap.columns[column][at];
                    let field_expect = if at == 0 {
                        Expect::Shared
                    } else {
                        Expect::Cell(Cell::Field {
                            column: column as u32,
                            row: at as u32,
                        })
                    };
                    left.push((value, vm.heap.field_types[column], field_expect));
                }
            }
            _ => {}
        }
    }
}

fn list(items: &[i64]) -> Value {
    Value::List(items.iter().map(|&n| Value::Int(n)).collect())
}

/// Asks "show" with the list in the state.
fn shows(state: i32) -> Func {
    func(
        &[],
        &[],
        &[INT, INTS],
        &[
            i(Op::GetS, 1, 0, 0, state),
            i(Op::Ask, 0, 0, 0, 1),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    )
}

/// Puts 1 at the end of the list of the app.
fn adds(rest: &[Ins]) -> Func {
    let code = [
        i(Op::GetS, 1, 0, 0, 0),
        i(Op::Int, 0, 0, 0, 1),
        i(Op::Push, 1, 0, 0, 0),
        i(Op::SetS, 1, 0, 0, 0),
    ];
    func(
        &[],
        &[],
        &[INT, INTS, INT, INT, INT],
        &[&code, rest].concat(),
    )
}

const RET: Ins = Ins {
    op: Op::Ret,
    a: 0,
    b: 0,
    c: 0,
    k: 0,
};

/// Opens an account with the text that it's given, and gives it back.
fn opens() -> Func {
    func(
        &[TEXT],
        &[],
        &[ACCOUNT, TEXT],
        &[i(Op::Move, 2, 0, 0, 0), i(Op::Open, 1, 0, 0, 1), RET],
    )
}

#[test]
fn a_state_with_another_type_has_another_place() {
    let mut app = App::of(vec![shows(0)]);
    let old = app.begin(0);
    let mut other = moved(module(vec![shows(0)]));
    // The numbers of the types have moved by 2. `list` is a count now, and `count` a list.
    other.states[0].first = 3;
    other.states[3].first = 0;
    other.funcs[4].code[0].k = 3;
    let code = app.vm.load(2, check(other).unwrap());
    let firsts = |code: &Code| code.states.iter().map(|it| it.first).collect::<Vec<_>>();
    let (before, after) = (firsts(&app.code), firsts(&code));
    assert_eq!((before[1], before[2]), (after[1], after[2]));
    assert!(!before.contains(&after[0]) && !before.contains(&after[3]));
    assert_eq!(app.vm.fill(&mut app.notes), 0);
    let new = app.begin(0);
    // Both read their own one.
    assert_eq!(app.asks(old, "show"), [list(&[7])]);
    assert_eq!(app.asks(new, "show"), [list(&[7])]);
    app.look();
}

#[test]
fn equal_types_of_two_versions_are_one() {
    let mut app = App::of(vec![adds(&[RET]), shows(0)]);
    let task = app.begin(0);
    assert_eq!(app.run(task), Rest::Done);
    let again = moved(module(vec![adds(&[RET]), shows(0)]));
    let types = app.vm.heap.types.len();
    let code = app.vm.load(2, check(again).unwrap());
    assert_eq!(code, app.code);
    // Only the two that `moved` made are new.
    assert_eq!(app.vm.heap.types.len(), types + 2);
    app.vm.free(task);
    app.vm.unload(1);
    app.vm.fill(&mut app.notes);
    app.garbage();
    let task = app.begin(1);
    assert_eq!(app.asks(task, "show"), [list(&[7, 1])]);

    // The same records with another case of an `enum`, which only the name says.
    let mut other = module(vec![]);
    other.records[0].name = "Note 2".into();
    let code = app.vm.load(3, check(other).unwrap());
    assert_ne!(code.states[1].first, app.code.states[1].first);
    assert_eq!(code.states[0], app.code.states[0]);
}

#[test]
fn records_that_differ_far_inside_are_two() {
    // A holds B, and B holds A. In the second version only a field of B is another one.
    let two = |inner: u16| Module {
        types: vec![
            Type::Int,
            Type::Bool,
            Type::Record(0),
            Type::Record(1),
            Type::Opt(2),
        ],
        records: vec![
            Record {
                name: "A".into(),
                fields: vec![3],
            },
            Record {
                name: "B".into(),
                fields: vec![4, inner],
            },
        ],
        ..Module::default()
    };
    let mut vm = Vm::empty(LIMITS);
    for (version, inner) in [(1, 0), (2, 0), (3, 1), (4, 1)] {
        vm.load(version, check(two(inner)).unwrap());
    }
    let records = |at: usize| vm.world.versions[at].records.clone();
    assert_eq!((records(0), records(2)), (records(1), records(3)));
    assert_eq!([records(0), records(2)].concat(), [0, 1, 2, 3]);
}

#[test]
fn a_state_is_zero_until_it_has_its_first_values() {
    let mut m = module(vec![shows(0)]);
    // The first values of `list` come from `count`, which is after it in the table. Then a bug.
    m.funcs[0] = first(
        &[],
        &[INTS],
        &[INT, INTS],
        &[
            i(Op::GetS, 0, 0, 0, 3),
            i(Op::NewL, 1, 0, 0, 0),
            i(Op::Push, 1, 0, 0, 0),
            i(Op::Ret, 1, 0, 0, 0),
        ],
    );
    let mut app = App::new(m);
    let task = app.begin(0);
    assert_eq!(app.asks(task, "show"), [list(&[0])]);

    // A new version has a state more, whose first value is a bug. Until `fill` it's zero too.
    let mut more = module(vec![shows(4), shows(5)]);
    let bug = [i(Op::Stop, 0, 0, 0, 3)];
    more.funcs.push(first(&[], &[INTS], &[INTS], &bug));
    more.funcs.push(more.funcs[0].clone());
    for (name, first) in [("bad", 6), ("good", 7)] {
        more.states.push(ScopeState {
            name: name.into(),
            private: false,
            place: drip_code::Place::Files,
            first,
            ..more.states[0].clone()
        });
    }
    app.vm.load(2, check(more).unwrap());
    let tasks = [app.begin(1), app.begin(0)];
    assert_eq!(app.asks(tasks[0], "show"), [list(&[])]);
    assert_eq!(app.vm.fill(&mut app.notes), 1);
    let (version, failure) = app.vm.failure().unwrap();
    assert_eq!((version, failure.bug), (2, Bug::Stop(3)));
    assert_eq!(app.vm.fill(&mut app.notes), 0);
    assert_eq!(app.asks(tasks[1], "show"), [list(&[])]);
    let task = app.begin(1);
    assert_eq!(app.asks(task, "show"), [list(&[7])]);
}

#[test]
fn a_scope_is_only_taken_as_its_own_kind() {
    let bus = func(&[], &[], &[BUS], &[i(Op::Open, 0, 0, 0, 2), RET]);
    let asks = func(
        &[],
        &[],
        &[ACCOUNT, TEXT, INT],
        &[i(Op::Ask, 0, 0, 0, 3), i(Op::KeyS, 1, 0, 0, 0), RET],
    );
    let mut inside = func(&[ACCOUNT, INT], &[], &[], &[RET]);
    inside.inside = true;
    let mut app = App::of(vec![opens(), bus, asks, inside]);
    let task = app
        .begin_in(0, APP, vec![Value::Text("me".into())])
        .unwrap();
    assert!(app.open(task, 2));
    assert_eq!(app.run(task), Rest::Done);
    let task = app.begin(1);
    assert!(app.open(task, 3));
    assert_eq!(app.run(task), Rest::Done);

    let task = app.begin(2);
    assert!(app.asks(task, "scope").is_empty());
    // The bus, the app, one that never was, and another type
    for wrong in [
        Value::Scope(3),
        Value::Scope(APP),
        Value::Scope(9),
        Value::Int(2),
    ] {
        assert!(!app.vm.answer(task, vec![wrong]));
    }
    assert!(app.vm.answer(task, vec![Value::Scope(2)]));
    assert_eq!(app.run(task), Rest::Done);

    let one = || vec![Value::Int(1)];
    for wrong in [APP, 3, 9] {
        assert_eq!(app.begin_in(3, wrong, one()), None);
    }
    let task = app.begin_in(3, 2, one()).unwrap();
    assert_eq!(app.vm.inside(task), [2]);
    app.close(2);
    assert_eq!(app.begin_in(3, 2, one()), None);
}

/// The clock and random numbers are there in the middle of a run, and only a pause lets the clock go on.
#[test]
fn the_clock_and_random_numbers_need_no_pause() {
    let read = |a, now| i(Op::Now, a, 2, 3, now as i32);
    let shows = [
        i(Op::NewL, 5, 0, 0, 0),
        read(0, Now::Clock),
        i(Op::Push, 5, 0, 0, 0),
        read(0, Now::Int),
        i(Op::Push, 5, 0, 0, 0),
        read(0, Now::Clock),
        i(Op::Push, 5, 0, 0, 0),
        i(Op::Ask, 4, 0, 0, 1),
    ];
    let range = [i(Op::Int, 2, 0, 0, 3), i(Op::Int, 3, 0, 0, 1000)];
    let code = [&range[..], &shows, &shows, &[RET]].concat();
    let mut app = App::of(vec![func(
        &[],
        &[],
        &[INT, INT, INT, INT, INT, INTS],
        &code,
    )]);
    // Without a phone, each gives the least.
    let task = app.begin(0);
    assert_eq!(app.asks(task, "show"), [list(&[0, 3, 0])]);

    let mut same = Host::new(70, 9);
    app.notes.host = Some(same.clone());
    let task = app.begin(0);
    let first = same.int(3, 1000);
    assert_eq!(app.asks(task, "show"), [list(&[70, first, 70])]);
    app.notes.host.as_mut().unwrap().clock = 90;
    assert!(app.vm.answer(task, vec![]));
    let second = same.int(3, 1000);
    assert_eq!(app.asks(task, "show"), [list(&[90, second, 90])]);
    let host = app.notes.host.as_ref().unwrap();
    assert_eq!((host.reads(Now::Clock), host.reads(Now::Int)), (4, 2));
}

#[test]
fn no_scope_and_a_closed_one_end_the_task() {
    let uses = [
        i(Op::GetS, 1, 0, 0, 2),
        i(Op::SetS, 1, 0, 0, 2),
        i(Op::KeyS, 2, 0, 0, 0),
        i(Op::Close, 0, 0, 0, 0),
    ];
    let all = uses.map(|ins| {
        let code = [i(Op::NewL, 1, 0, 0, 0), i(Op::Ask, 3, 0, 0, 0), ins, RET];
        func(&[ACCOUNT], &[], &[INTS, TEXT, INT], &code)
    });
    let mut app = App::of([all.to_vec(), vec![opens()]].concat());
    for (at, op) in uses.iter().enumerate() {
        let text = vec![Value::Text("me".into())];
        let task = app.begin_in(4, APP, text).unwrap();
        let scope = 10 + at as u64;
        assert!(app.open(task, scope));
        assert_eq!(app.run(task), Rest::Done);
        let inputs = [0, scope, scope].map(|it| vec![Value::Scope(it)]);
        let [none, open, closed] = inputs.map(|it| app.begin_in(at, APP, it).unwrap());
        for task in [none, open, closed] {
            app.asks(task, "wait");
            assert!(app.vm.answer(task, vec![]));
        }
        assert_eq!(app.run(none), Rest::Stopped);
        let rest = app.run(open);
        if op.op == Op::Close {
            assert_eq!(rest, Rest::Close { scope });
            // It's still there for this task.
            assert_eq!(app.run(open), Rest::Done);
        } else {
            assert_eq!(rest, Rest::Done, "{op:?}");
        }
        app.close(scope);
        assert_eq!(app.run(closed), Rest::Stopped, "{op:?}");
    }
}

#[test]
fn a_kind_is_the_same_only_with_the_same_key_and_place() {
    let mut app = App::of(vec![]);
    let mut other = module(vec![]);
    other.scopes[0].key = vec![INT];
    let mut inside = module(vec![]);
    inside.scopes[1].parent = 1;
    let kinds = |code: Code| code.kinds.iter().map(|it| it.kind).collect::<Vec<_>>();
    let first = kinds(app.code.clone());
    let other = kinds(app.vm.load(2, check(other).unwrap()));
    let inside = kinds(app.vm.load(3, check(inside).unwrap()));
    let same = kinds(app.vm.load(4, check(moved(module(vec![]))).unwrap()));
    assert_eq!(first, same);
    assert!(first[0] != other[0] && first[1] == other[1]);
    assert!(first[0] == inside[0] && first[1] != inside[1]);
}

#[test]
fn an_answer_is_compared_down_to_its_last_item() {
    let mut app = App::of(vec![func(
        &[],
        &[],
        &[LISTS, COUNTS, INT, INTS],
        &[
            i(Op::Ask, 0, 0, 0, 2),
            i(Op::Int, 2, 0, 0, 1),
            i(Op::GetL, 3, 0, 2, 0),
            i(Op::Ask, 2, 0, 0, 1),
            RET,
        ],
    )]);
    let task = app.begin(0);
    assert!(app.asks(task, "lists").is_empty());
    let counts = |keys: &[&str]| {
        let items = keys
            .iter()
            .map(|&key| (Value::Text(key.into()), Value::Int(1)));
        Value::Map(items.collect())
    };
    let lists = |last: Value| Value::List(vec![list(&[1]), Value::List(vec![Value::Int(2), last])]);
    let good = [lists(Value::Int(3)), counts(&["a", "b"])];
    let states = app.vm.show_states();
    for wrong in [
        vec![],
        good[..1].to_vec(),
        vec![good[0].clone(), good[1].clone(), Value::Nil],
        vec![lists(Value::Num(3.0)), good[1].clone()],
        vec![lists(Value::Nil), good[1].clone()],
        vec![good[0].clone(), counts(&["a", "b", "a"])],
        vec![good[1].clone(), good[0].clone()],
    ] {
        assert!(!app.vm.answer(task, wrong));
        app.look();
    }
    assert_eq!(app.vm.show_states(), states);
    assert!(app.vm.answer(task, good.to_vec()));
    app.garbage();
    assert_eq!(app.asks(task, "show"), [list(&[2, 3])]);
}

#[test]
fn cleanup_keeps_what_a_waiting_task_uses() {
    let caller = func(
        &[],
        &[],
        &[INTS, INT, INT, INTS],
        &[
            i(Op::NewL, 0, 0, 0, 0),
            i(Op::Int, 1, 0, 0, 4),
            i(Op::Push, 0, 1, 0, 0),
            i(Op::Lend, 3, 0, 0, 0),
            i(Op::Call, 2, 0, 0, 5),
            // Its own list again, so this changes it in place.
            i(Op::Push, 0, 1, 0, 0),
            i(Op::Lend, 3, 0, 0, 0),
            i(Op::Ask, 2, 0, 0, 1),
            RET,
        ],
    );
    let mut called = func(
        &[INTS],
        &[],
        &[INT, INTS],
        &[
            i(Op::Ask, 1, 0, 0, 0),
            i(Op::Lend, 2, 0, 0, 0),
            i(Op::Ask, 1, 0, 0, 1),
            RET,
        ],
    );
    called.lent[0] = true;
    let mut app = App::of(vec![caller, called]);
    let tasks = [app.begin(0), app.begin(0)];
    for task in tasks {
        app.asks(task, "wait");
        app.garbage();
    }
    for task in tasks {
        assert!(app.vm.answer(task, vec![]));
        app.garbage();
        assert_eq!(app.asks(task, "show"), [list(&[4])]);
        assert!(app.vm.answer(task, vec![]));
        app.garbage();
    }
    for task in tasks {
        assert_eq!(app.asks(task, "show"), [list(&[4, 4])]);
        app.vm.free(task);
    }
}

#[test]
fn cleanup_keeps_what_notes_hold() {
    // Puts another list in the record of the state too.
    let mut app = App::of(vec![
        adds(&[RET]),
        shows(0),
        func(
            &[],
            &[],
            &[INTS, NOTE, INT],
            &[
                i(Op::GetS, 1, 0, 0, 1),
                i(Op::NewL, 0, 0, 0, 0),
                i(Op::SetF, 1, 0, 0, 0),
                i(Op::NoRow, 1, 0, 0, 0),
                i(Op::SetS, 1, 0, 0, 1),
                RET,
            ],
        ),
    ]);
    let before = app.vm.show_states();
    for start in [0, 0, 2] {
        let task = app.begin(start);
        assert_eq!(app.run(task), Rest::Done);
        app.vm.free(task);
        app.garbage();
    }
    assert_eq!(app.notes.notes.len(), 4);
    assert_ne!(app.vm.show_states(), before);
    app.look();
    app.undo();
    app.garbage();
    app.look();
    assert_eq!(app.vm.show_states(), before);
    let task = app.begin(1);
    assert_eq!(app.asks(task, "show"), [list(&[7])]);
}

#[test]
fn an_old_value_goes_back_while_cleanup_runs() {
    let mut app = App::of(vec![adds(&[RET])]);
    app.vm.always_clean(Some(1));
    let before = app.vm.show_states();
    for pieces in 0..if cfg!(miri) { 12 } else { 200 } {
        let task = app.begin(0);
        assert_eq!(app.run(task), Rest::Done);
        app.vm.free(task);
        for _ in 0..pieces {
            Interpreter::clean(&mut app.vm, 1, &app.notes);
        }
        app.undo();
        while Interpreter::clean(&mut app.vm, 1, &app.notes) {}
        app.look();
        assert_eq!(app.vm.show_states(), before);
    }
}

#[test]
fn a_list_in_a_second_place_never_changes() {
    let mut gives = func(
        &[INTS],
        &[INTS],
        &[INT],
        &[i(Op::Int, 1, 0, 0, 2), i(Op::Push, 0, 1, 0, 0), RET],
    );
    gives.code[2].a = 0;
    // Gives its own list to a run, adds something to what that gives, and to its own list.
    let calls = func(
        &[],
        &[],
        &[INTS, INT, INTS, INTS, INT, INTS],
        &[
            i(Op::NewL, 0, 0, 0, 0),
            i(Op::Int, 1, 0, 0, 1),
            i(Op::Push, 0, 1, 0, 0),
            i(Op::Lend, 3, 0, 0, 0),
            i(Op::Single, 2, 0, 0, 2),
            i(Op::Push, 2, 1, 0, 0),
            i(Op::Push, 0, 1, 0, 0),
            i(Op::Lend, 5, 2, 0, 0),
            i(Op::Ask, 4, 0, 0, 1),
            i(Op::Lend, 5, 0, 0, 0),
            i(Op::Ask, 4, 0, 0, 1),
            RET,
        ],
    );
    let quiet = [i(Op::GetS, 1, 0, 0, 0), RET];
    let mut app = App::of(vec![adds(&quiet), calls, gives, shows(0)]);
    let task = app.begin(0);
    assert_eq!(app.run(task), Rest::Done);
    let note = app.notes.notes[0].1;
    assert_eq!(app.vm.heap.lists[note as usize].items[..], [7]);

    let callers = [app.begin(1), app.begin(1)];
    for task in callers {
        assert!(matches!(app.run(task), Rest::Single { scope: APP, .. }));
    }
    app.vm.begin_single(50, callers[0]);
    app.look();
    assert_eq!(app.run(50), Rest::Done);
    for task in callers {
        app.vm.pass(50, task);
    }
    app.look();
    app.vm.free(50);
    for task in callers {
        app.garbage();
        assert_eq!(app.asks(task, "show"), [list(&[1, 2, 1])]);
        assert!(app.vm.answer(task, vec![]));
        assert_eq!(app.asks(task, "show"), [list(&[1, 1])]);
    }
}

#[test]
fn what_a_pause_leaves_moves_out_of_the_arena() {
    // Joins two texts, and waits with that in a register, then in the row of the effect.
    let mut app = App::of(vec![func(
        &[],
        &[],
        &[TEXT, TEXT, TEXT, INT],
        &[
            i(Op::Text, 0, 0, 0, 1),
            i(Op::Text, 1, 0, 0, 2),
            i(Op::Join, 0, 1, 0, 0),
            i(Op::Ask, 3, 0, 0, 0),
            i(Op::Join, 2, 0, 1, 0),
            i(Op::Ask, 1, 0, 0, 5),
            RET,
        ],
    )]);
    app.vm.always_clean(None);
    let tasks: Vec<u64> = (0..if cfg!(miri) { 4 } else { 20 })
        .map(|_| app.begin(0))
        .collect();
    for &task in &tasks {
        app.asks(task, "wait");
        assert!(!app.vm.heap.has_event());
    }
    for &task in &tasks {
        assert!(app.vm.answer(task, vec![]));
        // `b` is gone, because the row starts there.
        assert_eq!(app.asks(task, "text"), [Value::Text("bab".into())]);
        assert!(app.vm.answer(task, vec![Value::Text("é".into())]));
        assert_eq!(app.run(task), Rest::Done);
    }
}

#[test]
fn a_task_is_inside_the_scope_of_each_function() {
    let mut inside = func(&[ACCOUNT], &[], &[INT], &[i(Op::Ask, 1, 0, 0, 0), RET]);
    inside.inside = true;
    let calls = func(
        &[ACCOUNT],
        &[],
        &[INT, ACCOUNT],
        &[
            i(Op::Move, 2, 0, 0, 0),
            i(Op::Call, 1, 0, 0, 5),
            i(Op::Ask, 1, 0, 0, 0),
            RET,
        ],
    );
    let mut m = module(vec![calls, inside, opens()]);
    let mut lost = m.clone();
    lost.funcs[5].code[0] = i(Op::NoRow, 0, 0, 0, 0);
    assert!(check(lost).is_err(), "it lost its scope");
    m.texts.push("me".into());
    let mut app = App::new(m);
    let task = app
        .begin_in(2, APP, vec![Value::Text("me".into())])
        .unwrap();
    assert!(app.open(task, 2));
    let task = app.begin_in(0, APP, vec![Value::Scope(2)]).unwrap();
    assert!(app.vm.inside(task).is_empty());
    app.asks(task, "wait");
    assert_eq!(app.vm.inside(task), [2]);
    assert!(app.vm.answer(task, vec![]));
    app.asks(task, "wait");
    assert!(app.vm.inside(task).is_empty());
}

#[test]
fn only_records_from_before_the_last_pause_have_notes() {
    let app = |wait: &[Ins]| {
        let make = [
            i(Op::NewL, 0, 0, 0, 0),
            i(Op::Int, 1, 0, 0, 1),
            i(Op::New, 2, 0, 0, 0),
        ];
        let change = [i(Op::SetF, 2, 1, 0, 1), RET];
        let code = [&make[..], wait, &change].concat();
        App::of(vec![func(&[], &[], &[INTS, INT, NOTE, INT], &code)])
    };
    let mut plain = app(&[]);
    let task = plain.begin(0);
    assert_eq!(plain.run(task), Rest::Done);
    assert_eq!(plain.notes.notes, []);

    // `Undo` and `Close` are no pauses.
    let mut undoes = app(&[i(Op::Undo, 0, 0, 0, 0)]);
    let task = undoes.begin(0);
    assert_eq!(undoes.run(task), Rest::Undo);
    assert_eq!(undoes.run(task), Rest::Done);
    assert_eq!(undoes.notes.notes, []);

    let mut waits = app(&[i(Op::Ask, 3, 0, 0, 0)]);
    let task = waits.begin(0);
    waits.asks(task, "wait");
    assert!(waits.vm.answer(task, vec![]));
    assert_eq!(waits.run(task), Rest::Done);
    assert_eq!(waits.notes.notes.len(), 1);

    // The record in the state is from its first value, so a task has to note it.
    let mut state = App::of(vec![func(
        &[],
        &[],
        &[NOTE, INT],
        &[
            i(Op::GetS, 0, 0, 0, 1),
            i(Op::Int, 1, 0, 0, 9),
            i(Op::SetF, 0, 1, 0, 1),
            RET,
        ],
    )]);
    let task = state.begin(0);
    assert_eq!(state.run(task), Rest::Done);
    assert_eq!(state.notes.notes.len(), 1);
}

#[test]
fn undo_goes_on_and_quit_ends() {
    let more = [
        i(Op::Undo, 0, 0, 0, 0),
        i(Op::GetS, 1, 0, 0, 0),
        i(Op::Ask, 0, 0, 0, 1),
        i(Op::Quit, 0, 0, 0, 0),
    ];
    let mut app = App::of(vec![adds(&more)]);
    let before = app.vm.show_states();
    let task = app.begin(0);
    assert_eq!(app.run(task), Rest::Undo);
    assert_ne!(app.vm.show_states(), before);
    app.undo();
    assert_eq!(app.asks(task, "show"), [list(&[7])]);
    assert_eq!(app.vm.show_states(), before);
    assert!(app.vm.answer(task, vec![]));
    assert_eq!(app.run(task), Rest::Stopped);
}

#[test]
fn what_is_no_pause_gives_no_more_time() {
    let code = [i(Op::Undo, 0, 0, 0, 0), i(Op::Back, 0, 0, 0, 0)];
    let mut app = App::of(vec![func(&[], &[], &[INT], &code)]);
    app.vm.limits.steps = 50;
    let task = app.begin(0);
    let rests = (0..).take_while(|_| app.run(task) == Rest::Undo).count();
    assert_eq!(app.vm.failure().unwrap().1.bug, Bug::Time);
    assert_eq!(rests, 51);
}

#[test]
fn equal_keys_have_one_number() {
    let mut app = App::of(vec![opens()]);
    let key = |app: &mut App, text: &str| {
        let task = app
            .begin_in(0, APP, vec![Value::Text(text.into())])
            .unwrap();
        match app.run(task) {
            Rest::Open { key, .. } => (task, key),
            rest => panic!("{rest:?}"),
        }
    };
    let (first, a) = key(&mut app, "me");
    let (second, b) = key(&mut app, "me");
    let (_, c) = key(&mut app, "you");
    assert!(a == b && a != c);
    let kind = app.code.kinds[0].kind;
    assert!(app.vm.open(2, APP, kind, a, &mut app.notes));
    app.vm.opened(first, 2);
    app.vm.opened(second, 2);
    app.garbage();
    app.look();
    assert_eq!(key(&mut app, "me").1, a);
    // Nobody can ask for a key that nothing has any more.
    let tasks: Vec<u64> = app.vm.world.tasks.iter().map(|task| task.number).collect();
    tasks.into_iter().for_each(|task| app.vm.free(task));
    app.vm.close(2);
    assert!(app.vm.world.keys.is_empty());
}

#[test]
fn a_bug_in_a_first_value_opens_nothing() {
    let mut m = module(vec![opens(), adds(&[i(Op::Stop, 0, 0, 0, 1)])]);
    m.funcs[2].code = vec![i(Op::Stop, 0, 0, 0, 8)];
    let mut app = App::new(m);
    let task = app
        .begin_in(0, APP, vec![Value::Text("me".into())])
        .unwrap();
    assert!(!app.open(task, 2));
    assert_eq!(app.vm.failure().unwrap().1.bug, Bug::Stop(8));
    app.close(2);
    app.vm.free(task);
    app.look();

    let before = app.vm.show_states();
    let task = app.begin(1);
    assert_eq!(app.run(task), Rest::Bug);
    let (version, failure) = app.vm.failure().unwrap();
    assert_eq!((version, failure.bug), (1, Bug::Stop(1)));
    assert_eq!((failure.places[0].func, failure.places[0].at), (5, 4));
    app.undo();
    assert_eq!(app.vm.show_states(), before);
}

#[test]
fn only_the_same_inputs_join_a_run() {
    let mut app = App::new({
        // Its inputs are gone from its registers when the others come.
        let single = func(
            &[TEXT, INT],
            &[],
            &[INT, INT],
            &[
                i(Op::Text, 0, 0, 0, 1),
                i(Op::Int, 1, 0, 0, 0),
                i(Op::Int, 2, 0, 0, 9),
                // Cleanup gets a chance each time around.
                i(Op::Loop, 1, 2, 0, 3),
                i(Op::Ask, 3, 0, 0, 0),
                RET,
            ],
        );
        let calls = func(
            &[TEXT, INT],
            &[],
            &[INT, TEXT, INT],
            &[
                i(Op::Move, 3, 0, 0, 0),
                i(Op::Move, 4, 1, 0, 0),
                i(Op::Single, 2, 0, 0, 1),
                RET,
            ],
        );
        let lists = func(&[INTS], &[], &[], &[RET]);
        let with_list = func(
            &[],
            &[],
            &[INT, INTS],
            &[i(Op::NewL, 1, 0, 0, 0), i(Op::Single, 0, 0, 0, 3), RET],
        );
        module(vec![calls, single, with_list, lists])
    });
    let caller = |app: &mut App, text: &str, n| {
        let inputs = vec![Value::Text(text.into()), Value::Int(n)];
        let task = app.begin_in(0, APP, inputs).unwrap();
        assert!(matches!(app.run(task), Rest::Single { .. }));
        task
    };
    let first = caller(&mut app, "ab", 1);
    app.vm.begin_single(50, first);
    // Then only the run itself knows what it began with.
    app.vm.free(first);
    app.asks(50, "wait");
    app.garbage();
    for (text, n, right) in [("ab", 1, true), ("a", 1, false), ("ab", 2, false)] {
        let other = caller(&mut app, text, n);
        assert_eq!(app.vm.same(50, other), right);
    }
    let task = app.begin(2);
    assert!(matches!(app.run(task), Rest::Single { .. }));
    app.vm.begin_single(51, task);
    assert!(!app.vm.same(51, task), "lists are never compared");
}

#[test]
fn parts_that_were_stopped_give_zeros() {
    let part = |failed: i32| {
        func(
            &[INT],
            &[BOOL, INTS],
            &[BOOL, INTS],
            &[
                i(Op::Bool, 1, 0, 0, failed),
                i(Op::NewL, 2, 0, 0, 0),
                i(Op::Push, 2, 0, 0, 0),
                i(Op::Ret, 1, 0, 0, 0),
            ],
        )
    };
    let around = func(
        &[],
        &[],
        // Twice a Bool and a list, and the two inputs. Then the row for "show".
        &[BOOL, INTS, BOOL, INTS, INT, INT],
        &[
            i(Op::Int, 4, 0, 0, 8),
            i(Op::Int, 5, 0, 0, 9),
            i(Op::Together, 0, 0, 0, 0),
            i(Op::Append, 1, 3, 0, 0),
            // The row took this register too.
            i(Op::Int, 4, 0, 0, 0),
            i(Op::Push, 1, 4, 0, 0),
            i(Op::SetS, 1, 0, 0, 0),
            RET,
        ],
    );
    let mut m = module(vec![around, part(1), part(0)]);
    m.groups = vec![vec![5, 6]];
    let mut app = App::new(m);
    for stopped in [false, true] {
        let task = app.begin(0);
        assert_eq!(app.run(task), Rest::Together { parts: 2 });
        app.vm.begin_part(50, task, 0);
        app.vm.begin_part(51, task, 1);
        app.garbage();
        assert_eq!(app.run(50), Rest::Done);
        assert!(app.vm.failed(50));
        if !stopped {
            assert_eq!(app.run(51), Rest::Done);
            assert!(!app.vm.failed(51));
        }
        app.garbage();
        app.vm.join(&[Some(50), (!stopped).then_some(51)], task);
        app.look();
        app.vm.free(50);
        app.vm.free(51);
        assert_eq!(app.run(task), Rest::Done);
        let shown = app.vm.show_states();
        let right = if stopped { "[8 0]" } else { "[8 9 0]" };
        assert!(shown.starts_with(&format!("1: {right}")), "{shown}");
    }
}

#[test]
fn a_value_that_goes_outside_has_an_end() {
    let asks = |code: &[Ins]| {
        let ask = [i(Op::Ask, 2, 0, 0, 4), RET];
        func(&[], &[], &[NODE, MAYBE, NODE, NODE], &[code, &ask].concat())
    };
    let node = [i(Op::Nil, 1, 0, 0, 0), i(Op::New, 0, 1, 0, 0)];
    let round = [
        i(Op::Some, 1, 0, 0, 0),
        i(Op::SetF, 0, 1, 0, 0),
        i(Op::Move, 3, 0, 0, 0),
    ];
    let mut app = App::of(vec![
        asks(&[&node[..], &[i(Op::Move, 3, 0, 0, 0)]].concat()),
        asks(&[&node[..], &round].concat()),
        asks(&[i(Op::NoRow, 3, 0, 0, 0)]),
    ]);
    let task = app.begin(0);
    assert_eq!(app.asks(task, "node"), [Value::Record(vec![Value::Nil])]);
    // One node in another, as deep as it may be, and then one more.
    let mut deep = Value::Nil;
    for _ in 0..Value::DEEPEST {
        deep = Value::Record(vec![deep]);
    }
    let deeper = Value::Record(vec![Value::Record(vec![deep.clone()])]);
    assert!(!app.vm.answer(task, vec![deeper]));
    assert!(app.vm.answer(task, vec![deep]));
    app.look();
    assert_eq!(app.run(task), Rest::Done);

    let task = app.begin(1);
    assert_eq!(app.run(task), Rest::Bug);
    assert_eq!(app.vm.failure().unwrap().1.bug, Bug::Depth);
    let task = app.begin(2);
    assert_eq!(app.asks(task, "node"), [Value::Nil]);
}

/// A task that waits keeps nothing that the limit doesn't count, and a full memory is a bug of the one that fills it.
#[test]
fn memory_runs_out_in_a_task() {
    let fills = func(
        &[],
        &[],
        &[INTS, INT, INT, INT],
        &[
            i(Op::NewL, 0, 0, 0, 0),
            i(Op::Int, 1, 0, 0, 0),
            i(Op::Int, 2, 0, 0, 2_000),
            i(Op::Push, 0, 1, 0, 0),
            i(Op::Loop, 1, 2, 0, 3),
            i(Op::Ask, 3, 0, 0, 0),
            RET,
        ],
    );
    let mut vm = Vm::empty(Limits {
        bytes: 64 << 10,
        ..LIMITS
    });
    let mut notes = Notes::default();
    vm.load(1, check(module(vec![fills])).unwrap());
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    let start = vm.name("0");
    let mut waiting = vec![];
    let bug = loop {
        let task = waiting.len() as u64 + 1;
        assert!(vm.begin(task, 1, start, APP, vec![]));
        match Interpreter::run(&mut vm, task, &mut 0, &mut notes) {
            Rest::Bug => break vm.failure().unwrap().1.bug,
            _ => waiting.push(task),
        }
        look(&vm, &[]);
    };
    assert_eq!(bug, Bug::Memory);
    assert!((2..5).contains(&waiting.len()), "{waiting:?}");
    // The others go on.
    for task in waiting {
        assert!(vm.answer(task, vec![]));
        assert_eq!(
            Interpreter::run(&mut vm, task, &mut 0, &mut notes),
            Rest::Done
        );
    }
}

/// Random apps, where all of this is looked at after each step.
#[test]
fn random_apps() {
    let (apps, steps) = if cfg!(miri) { (1, 20) } else { (400, 40) };
    for seed in 0..apps {
        let first = check(random_tasks(seed, seed)).unwrap();
        let second = check(moved(random_tasks(seed, seed + 1))).unwrap();
        let mut vm = Vm::empty(LIMITS);
        vm.always_clean(Some(if seed % 2 == 0 { 1 } else { usize::MAX }));
        let mut app = Simple::new(vm, first, seed);
        for step in 0..steps {
            if app.rng.percent(30) {
                app.begin();
            } else {
                app.step();
            }
            if step == steps / 2 {
                app.load(second.clone());
            }
            if step % 3 == 0 {
                app.clean(5);
            }
            look(&app.vm, &app.notes());
        }
    }
}

/// No function of this module has a register, and the only state has a first value that never comes. The scope is still handed over.
#[test]
fn a_module_without_registers_opens() {
    let module = Module {
        types: vec![Type::Int],
        texts: vec!["not yet".into()],
        states: vec![ScopeState {
            scope: 0,
            name: "count".into(),
            means: String::new(),
            saved: None,
            private: false,
            place: drip_code::Place::Files,
            first: 0,
        }],
        funcs: vec![first(&[], &[INT], &[], &[i(Op::Stop, 0, 0, 0, 0)])],
        ..Module::default()
    };
    let mut vm = Vm::empty(LIMITS);
    vm.load(1, check(module).unwrap());
    // Its state has a bug, so the scope doesn't open.
    assert!(!vm.open(APP, 0, 0, 0, &mut Notes::default()));
    assert_eq!(vm.failure().unwrap().1.bug, Bug::Stop(0));
}

/// A module with `Account` (holding a list of records with texts), `Plain` (holding only an `Int`), and an app state `kept`
/// that can hold one record from an account.
fn closing_module() -> Module {
    let (int, text, item, items, account, plain) = (0, 1, 2, 3, 4, 5);
    let empty_items = first(
        &[account],
        &[items],
        &[items],
        &[i(Op::NewL, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
    );
    let empty_kept = first(
        &[],
        &[item],
        &[item],
        &[i(Op::NoRow, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
    );
    let empty_plain = first(
        &[plain],
        &[int],
        &[int],
        &[i(Op::Int, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
    );
    // fill(account, count): builds `count` records (each with a fresh text) and stores them in Account.items (state 0).
    let fill = Func {
        inputs: 2,
        lent: vec![false, false],
        results: vec![],
        regs: vec![account, int, text, int, item, items, int],
        code: vec![
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Int, 6, 0, 0, 0),
            i(Op::JumpLeI, 1, 6, 0, 8),
            i(Op::IntT, 2, 6, 0, 0),
            i(Op::Move, 3, 6, 0, 0),
            i(Op::New, 4, 2, 0, 0),
            i(Op::Push, 5, 4, 0, 0),
            i(Op::Loop, 6, 1, 0, 3),
            i(Op::SetS, 5, 0, 0, 0),
            RET,
        ],
        pauses: false,
        sets: true,
        inside: true,
    };
    // keep_first(account): puts Account.items[0] into app.kept (state 1).
    let keep_first = Func {
        inputs: 1,
        lent: vec![false],
        results: vec![],
        regs: vec![account, items, int, item],
        code: vec![
            i(Op::GetS, 1, 0, 0, 0),
            i(Op::Int, 2, 0, 0, 0),
            i(Op::GetL, 3, 1, 2, 0),
            i(Op::SetS, 3, 0, 0, 1),
            RET,
        ],
        pauses: false,
        sets: true,
        inside: true,
    };
    // read_kept() -> (text, int): reads both fields of app.kept.
    let read_kept = Func {
        inputs: 0,
        lent: vec![],
        results: vec![text, int],
        regs: vec![item, text, int],
        code: vec![
            i(Op::GetS, 0, 0, 0, 1),
            i(Op::GetF, 1, 0, 0, 0),
            i(Op::GetF, 2, 0, 0, 1),
            i(Op::Ret, 1, 0, 0, 0),
        ],
        pauses: false,
        sets: false,
        inside: false,
    };
    // set_plain(plain, n): sets Plain.n (state 2) to `n`.
    let set_plain = Func {
        inputs: 2,
        lent: vec![false, false],
        results: vec![],
        regs: vec![plain, int],
        code: vec![i(Op::SetS, 1, 0, 0, 2), RET],
        pauses: false,
        sets: true,
        inside: true,
    };
    let state = |scope, name: &str, first| ScopeState {
        scope,
        name: name.into(),
        means: String::new(),
        saved: None,
        private: false,
        place: drip_code::Place::Files,
        first,
    };
    let start = |name: &str, func| Start {
        name: name.into(),
        func,
        after: false,
        every: false,
    };
    Module {
        types: vec![
            Type::Int,
            Type::Text,
            Type::Record(0),
            Type::List(item),
            Type::Scope(1),
            Type::Scope(2),
        ],
        records: vec![Record {
            name: "Item".into(),
            fields: vec![text, int],
        }],
        scopes: vec![
            Scope {
                name: "Account".into(),
                parent: 0,
                key: vec![],
                many: false,
            },
            Scope {
                name: "Plain".into(),
                parent: 0,
                key: vec![],
                many: false,
            },
        ],
        states: vec![state(1, "items", 0), state(0, "kept", 1), state(2, "n", 2)],
        starts: vec![
            start("fill", 3),
            start("keep_first", 4),
            start("read_kept", 5),
            start("set_plain", 6),
        ],
        funcs: vec![
            empty_items,
            empty_kept,
            empty_plain,
            fill,
            keep_first,
            read_kept,
            set_plain,
        ],
        ..Module::default()
    }
}

fn run_task(vm: &mut Vm, task: u64, start: u32, scope: u64, inputs: Vec<Value>) {
    assert!(vm.begin(task, 1, start, scope, inputs));
    let mut notes = Notes::default();
    assert_eq!(
        Interpreter::run(vm, task, &mut 0, &mut notes),
        Rest::Done,
        "{:?}",
        vm.failure()
    );
    vm.free(task);
}

#[test]
fn closing_a_scope_starts_cleanup() {
    let count = if cfg!(miri) { 40 } else { 2_000 };
    let mut vm = Vm::empty(Limits {
        steps: 100_000,
        bytes: 64 << 20,
        ..LIMITS
    });
    vm.load(1, check(closing_module()).unwrap());
    let mut notes = Notes::default();
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    assert!(vm.open(2, APP, 1, 0, &mut notes));
    let fill = vm.name("fill");
    run_task(&mut vm, 10, fill, 2, vec![Value::Int(count)]);
    let held_before = vm.heap.count();
    assert!(held_before > 0);
    // Below the usual threshold, so cleanup isn't due while the scope is open.
    assert!(!Interpreter::clean(&mut vm, 50, &notes));
    assert_eq!(vm.heap.phase, crate::heap::Phase::Idle);

    vm.close(2);
    // Closing starts cleanup immediately in pieces, without finishing in one go for a tiny budget.
    let mut pieces = 0;
    while Interpreter::clean(&mut vm, 50, &notes) {
        pieces += 1;
        assert!(pieces < 10_000, "cleanup did not end");
    }
    assert!(pieces > 0, "cleanup did not run in pieces after close");
    assert_eq!(vm.heap.live_rows(0), 0, "closed scope rows were not freed");
    assert!(
        vm.heap.count() < held_before,
        "memory was not reclaimed: before={held_before}, after={}",
        vm.heap.count()
    );
    look(&vm, &[]);
}

#[test]
fn closing_a_scope_during_cleanup_runs_another_cycle() {
    let count = if cfg!(miri) { 40 } else { 2_000 };
    let mut vm = Vm::empty(Limits {
        steps: 100_000,
        bytes: 64 << 20,
        ..LIMITS
    });
    vm.load(1, check(closing_module()).unwrap());
    let mut notes = Notes::default();
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    assert!(vm.open(2, APP, 1, 0, &mut notes));
    let fill = vm.name("fill");
    run_task(&mut vm, 10, fill, 2, vec![Value::Int(count)]);
    let held_before = vm.heap.count();

    // Start a cycle while scope 2 is still open, so its items are already marked in this cycle.
    vm.heap.clean_at(0);
    assert!(Interpreter::clean(&mut vm, 1, &notes));
    assert_eq!(vm.heap.phase, crate::heap::Phase::Mark);

    // Close scope 2 mid-cycle; the follow-up cycle has to free it.
    vm.close(2);
    let mut turns = 0;
    while Interpreter::clean(&mut vm, usize::MAX, &notes) {
        turns += 1;
        assert!(turns < 10, "follow-up cycle did not end");
    }
    assert_eq!(
        turns, 1,
        "expected one follow-up cycle after closing mid-mark"
    );
    assert_eq!(
        vm.heap.live_rows(0),
        0,
        "follow-up cycle did not free closed scope rows"
    );
    assert!(
        vm.heap.count() < held_before,
        "follow-up cycle did not reclaim closed scope: before={held_before}, after={}",
        vm.heap.count()
    );
    look(&vm, &[]);
}

#[test]
fn closing_a_plain_scope_does_not_start_cleanup() {
    let count = if cfg!(miri) { 20 } else { 500 };
    let mut vm = Vm::empty(Limits {
        steps: 100_000,
        bytes: 64 << 20,
        ..LIMITS
    });
    vm.load(1, check(closing_module()).unwrap());
    let mut notes = Notes::default();
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    assert!(vm.open(2, APP, 1, 0, &mut notes));
    let (fill, set_plain) = (vm.name("fill"), vm.name("set_plain"));
    run_task(&mut vm, 10, fill, 2, vec![Value::Int(count)]);

    // Open and close a scope whose state holds only a plain Int (like a view row with `state open = false`).
    assert!(vm.open(3, APP, 2, 0, &mut notes));
    run_task(&mut vm, 11, set_plain, 3, vec![Value::Int(7)]);
    vm.close(3);
    assert!(!Interpreter::clean(&mut vm, 50, &notes));
    assert_eq!(vm.heap.phase, crate::heap::Phase::Idle);
    look(&vm, &[]);
}

#[test]
fn closing_one_of_many_does_not_start_cleanup() {
    let count = if cfg!(miri) { 20 } else { 500 };
    let mut vm = Vm::empty(Limits {
        steps: 100_000,
        bytes: 64 << 20,
        ..LIMITS
    });
    let mut module = closing_module();
    module.scopes[0].many = true;
    vm.load(1, check(module).unwrap());
    let mut notes = Notes::default();
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    assert!(vm.open(2, APP, 1, 0, &mut notes));
    let fill = vm.name("fill");
    run_task(&mut vm, 10, fill, 2, vec![Value::Int(count)]);
    vm.close(2);
    assert!(!Interpreter::clean(&mut vm, 50, &notes));
    assert_eq!(vm.heap.phase, crate::heap::Phase::Idle);
}

#[test]
fn repeated_account_switches_reuse_memory_and_keep_app_records() {
    let (rounds, count) = if cfg!(miri) { (4, 40) } else { (20, 2_000) };
    let mut vm = Vm::empty(Limits {
        steps: 1_000_000,
        bytes: 64 << 20,
        ..LIMITS
    });
    vm.load(1, check(closing_module()).unwrap());
    let mut notes = Notes::default();
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    let (fill, keep_first, read_kept) =
        (vm.name("fill"), vm.name("keep_first"), vm.name("read_kept"));

    let mut task = 10u64;
    let mut first_held = 0usize;
    let mut peak_held = 0usize;
    for round in 0..rounds {
        let scope = 2 + round as u64;
        assert!(vm.open(scope, APP, 1, 0, &mut notes));
        task += 1;
        run_task(&mut vm, task, fill, scope, vec![Value::Int(count)]);
        if round == 0 {
            first_held = vm.heap.count();
            task += 1;
            run_task(&mut vm, task, keep_first, scope, vec![]);
        }
        peak_held = peak_held.max(vm.heap.count());
        vm.close(scope);
    }
    // Without cleanup on close, 20 rounds grow linearly toward ~10x; with it, peak stays bounded near 2-3x.
    if !cfg!(miri) {
        assert!(
            peak_held <= first_held * 3,
            "peak memory grew too much across {rounds} switches: first={first_held}, peak={peak_held}"
        );
    }
    // Finish the cleanup triggered by the last close, then verify only the kept record remains and is still right.
    while Interpreter::clean(&mut vm, 40_000, &notes) {}
    assert_eq!(
        vm.heap.live_rows(0),
        1,
        "only the record kept by the app should stay alive after cleanup"
    );
    task += 1;
    assert!(vm.begin(task, 1, read_kept, APP, vec![]));
    assert_eq!(
        Interpreter::run(&mut vm, task, &mut 0, &mut notes),
        Rest::Done
    );
    let results = vm.world.task(task).results(2);
    assert_eq!(vm.heap.str(results[0]), "0");
    assert_eq!(results[1], 0);
    vm.free(task);
    look(&vm, &[]);
}
