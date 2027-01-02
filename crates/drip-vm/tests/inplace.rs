//! In-place list and map mutation in states and record fields: copy budget, notes/undo, differs,
//! zero-record fallback, and memory-retry / incremental GC safety.

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row, Value};
use drip_code::{Bug, Func, Ins, Module, Op, Place, Record, ScopeState, Start, Type, check};
use drip_vm::{Limits, Vm};

#[derive(Default)]
struct Track {
    part: u64,
    notes: Vec<(u64, Cell, u64)>,
    differs: Vec<Cell>,
    changes: usize,
}

impl Track {
    fn pause(&mut self) {
        self.part += 1;
    }

    fn undo_part(&mut self, vm: &mut Vm, part: u64) {
        while let Some(&(p, cell, old)) = self.notes.last() {
            if p != part {
                break;
            }
            self.notes.pop();
            vm.set(cell, old);
        }
    }
}

impl drip_code::views::Hears for Track {
    fn differs(&mut self, cell: Cell) {
        self.differs.push(cell);
    }
}

impl Engine for Track {
    fn noted(&self, cell: Cell) -> bool {
        self.notes
            .iter()
            .rev()
            .find(|&&(_, c, _)| c == cell)
            .is_some_and(|&(p, _, _)| p == self.part)
    }

    fn changes(&mut self, cell: Cell, old: u64, _: Option<More>) {
        self.changes += 1;
        if !self.noted(cell) {
            self.notes.push((self.part, cell, old));
        }
    }

    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }

    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }

    fn rows(&self, _: &mut dyn FnMut(Row)) {}

    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        for &(_, cell, old) in &self.notes {
            each(cell, old);
        }
    }
}

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: &[u16], results: &[u16], regs: &[u16], sets: bool, code: &[Ins]) -> Func {
    Func {
        inputs: inputs.len() as u8,
        lent: vec![false; inputs.len()],
        results: results.to_vec(),
        regs: [inputs, regs].concat(),
        code: code.to_vec(),
        pauses: false,
        sets,
        inside: false,
    }
}

fn base_module(funcs: Vec<Func>, starts: Vec<Start>) -> Module {
    // Types: 0 Int, 1 [Int], 2 [Int: Int], 3 Box { items: [Int], counts: [Int: Int] }, 4 Text, 5 [Text]
    let state = |name: &str, first| ScopeState {
        scope: 0,
        name: name.into(),
        means: String::new(),
        saved: None,
        private: false,
        place: Place::Files,
        first,
    };
    Module {
        settings: Default::default(),
        exports: vec![],
        types: vec![
            Type::Int,
            Type::List(0),
            Type::Map(0, 0),
            Type::Record(0),
            Type::Text,
            Type::List(4),
        ],
        records: vec![Record {
            name: "Box".into(),
            fields: vec![1, 2],
        }],
        values: vec![],
        scopes: vec![],
        states: vec![
            state("items", 0),
            state("counts", 1),
            state("box", 2),
            state("words", 3),
        ],
        shapes: vec![],
        effects: vec![],
        tells: vec![],
        starts,
        sources: vec![],
        groups: vec![],
        was: vec![],
        ints: vec![],
        nums: vec![],
        texts: vec!["hello".into()],
        funcs,
    }
}

fn init_funcs() -> Vec<Func> {
    vec![
        // 0: items = []
        func(
            &[],
            &[1],
            &[1],
            false,
            &[i(Op::NewL, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
        ),
        // 1: counts = [:]
        func(
            &[],
            &[2],
            &[2],
            false,
            &[i(Op::NewM, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
        ),
        // 2: box = Box { [], [:] }
        func(
            &[],
            &[3],
            &[1, 2, 3],
            false,
            &[
                i(Op::NewL, 0, 0, 0, 0),
                i(Op::NewM, 1, 0, 0, 0),
                i(Op::New, 2, 0, 0, 0),
                i(Op::Ret, 2, 0, 0, 0),
            ],
        ),
        // 3: words = []
        func(
            &[],
            &[5],
            &[5],
            false,
            &[i(Op::NewL, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
        ),
    ]
}

fn run_start(vm: &mut Vm, task: u64, name: &str, inputs: Vec<Value>, engine: &mut Track) -> Rest {
    let start = vm.name(name);
    assert!(vm.begin(task, 1, start, APP, inputs));
    let rest = Interpreter::run(vm, task, &mut 0, engine);
    if rest == Rest::Done {
        vm.free(task);
    }
    rest
}

#[test]
fn state_list_and_map_mutate_in_place_within_tiny_copy_budget() {
    let count = if cfg!(miri) { 40 } else { 200 };
    let mut funcs = init_funcs();
    // 4: push `count` ints into state `items`, set, insert, remove, append empty, append [99],
    //    and mutate state `counts` (insert `count` entries, overwrite, remove existing, remove missing).
    // regs: 0=n(Int), 1=i(Int), 2=tmp_list([Int]), 3=val(Int), 4=empty([Int]), 5=one([Int]), 6=tmp_map([Int:Int])
    funcs.push(func(
        &[0],
        &[],
        &[0, 1, 0, 1, 1, 2],
        true,
        &[
            // i = 0
            i(Op::Int, 1, 0, 0, 0),
            // loop: items.push(i)
            i(Op::GetS, 2, 0, 0, 0),
            i(Op::Push, 2, 1, 0, 0),
            i(Op::SetS, 2, 0, 0, 0),
            i(Op::Loop, 1, 0, 0, 1),
            // items[0] = 777
            i(Op::Int, 1, 0, 0, 0),
            i(Op::Int, 3, 0, 0, 777),
            i(Op::GetS, 2, 0, 0, 0),
            i(Op::SetL, 2, 1, 3, 0),
            i(Op::SetS, 2, 0, 0, 0),
            // items.insert(1, 888)
            i(Op::Int, 1, 0, 0, 1),
            i(Op::Int, 3, 0, 0, 888),
            i(Op::GetS, 2, 0, 0, 0),
            i(Op::Insert, 2, 1, 3, 0),
            i(Op::SetS, 2, 0, 0, 0),
            // items.remove(2)
            i(Op::Int, 1, 0, 0, 2),
            i(Op::GetS, 2, 0, 0, 0),
            i(Op::RemoveL, 2, 1, 0, 0),
            i(Op::SetS, 2, 0, 0, 0),
            // items.append([]) (no-op)
            i(Op::NewL, 4, 0, 0, 0),
            i(Op::GetS, 2, 0, 0, 0),
            i(Op::Append, 2, 4, 0, 0),
            i(Op::SetS, 2, 0, 0, 0),
            // items.append([99])
            i(Op::NewL, 5, 0, 0, 0),
            i(Op::Int, 3, 0, 0, 99),
            i(Op::Push, 5, 3, 0, 0),
            i(Op::GetS, 2, 0, 0, 0),
            i(Op::Append, 2, 5, 0, 0),
            i(Op::SetS, 2, 0, 0, 0),
            // map loop: counts[i] = i * 2
            i(Op::Int, 1, 0, 0, 0),
            i(Op::MulIK, 3, 1, 0, 2),
            i(Op::GetS, 6, 0, 0, 1),
            i(Op::SetM, 6, 1, 3, 0),
            i(Op::SetS, 6, 0, 0, 1),
            i(Op::Loop, 1, 0, 0, 30),
            // counts.remove(0) and counts.remove(999999)
            i(Op::Int, 1, 0, 0, 0),
            i(Op::GetS, 6, 0, 0, 1),
            i(Op::RemoveM, 6, 1, 0, 0),
            i(Op::SetS, 6, 0, 0, 1),
            i(Op::Int, 1, 0, 0, 999_999),
            i(Op::GetS, 6, 0, 0, 1),
            i(Op::RemoveM, 6, 1, 0, 0),
            i(Op::SetS, 6, 0, 0, 1),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    ));
    let starts = vec![Start {
        name: "go".into(),
        func: 4,
        after: false,
        every: false,
    }];
    // Tiny copies limit: copying on each of `count` pushes would need ~count^2/2 >> 5 copies!
    let limits = Limits {
        steps: 100_000,
        depth: 32,
        copies: 5,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let mut vm = Vm::empty(limits);
    let code = vm.load(1, check(base_module(funcs, starts)).unwrap());
    let mut track = Track::default();
    assert!(vm.open(APP, 0, 0, 0, &mut track));

    assert_eq!(
        run_start(&mut vm, 1, "go", vec![Value::Int(count)], &mut track),
        Rest::Done
    );
    let items_id = code.states[0].first;
    let counts_id = code.states[1].first;
    let Value::List(items) = &vm.state_values(APP, items_id).unwrap()[0] else {
        panic!("expected list");
    };
    assert_eq!(items.len(), count as usize + 1);
    assert_eq!(items[0], Value::Int(777));
    assert_eq!(items[1], Value::Int(888));
    assert_eq!(items[2], Value::Int(2));
    assert_eq!(*items.last().unwrap(), Value::Int(99));

    let Value::Map(counts) = &vm.state_values(APP, counts_id).unwrap()[0] else {
        panic!("expected map");
    };
    assert_eq!(counts.len(), count as usize - 1);

    // Every actual mutation fired `differs`, while no-op append([]) and remove(999999) did not.
    let items_cell = Cell::State {
        scope: APP,
        value: items_id,
    };
    let counts_cell = Cell::State {
        scope: APP,
        value: counts_id,
    };
    let items_differs = track.differs.iter().filter(|&&c| c == items_cell).count();
    let counts_differs = track.differs.iter().filter(|&&c| c == counts_cell).count();
    assert_eq!(items_differs, count as usize + 4); // count pushes + set + insert + remove + append([99])
    assert_eq!(counts_differs, count as usize + 1); // count sets + remove(0); remove(999999) is no-op

    // Undoing part 0 restores both states to empty!
    track.undo_part(&mut vm, 0);
    assert_eq!(
        vm.state_values(APP, items_id).unwrap(),
        vec![Value::List(vec![])]
    );
    assert_eq!(
        vm.state_values(APP, counts_id).unwrap(),
        vec![Value::Map(vec![])]
    );
}

#[test]
fn field_list_and_map_mutate_in_place_fresh_and_after_pause() {
    let count = if cfg!(miri) { 30 } else { 150 };
    let mut funcs = init_funcs();
    // 4: make fresh Box, push `count` items into box.items and `count` entries into box.counts, store into state `box`.
    // regs: 0=n, 1=emptyL, 2=emptyM, 3=rec(Box), 4=i, 5=tmpL, 6=tmpM
    funcs.push(func(
        &[0],
        &[],
        &[1, 2, 3, 0, 1, 2],
        true,
        &[
            i(Op::NewL, 1, 0, 0, 0),
            i(Op::NewM, 2, 0, 0, 0),
            i(Op::New, 3, 1, 0, 0),
            i(Op::Int, 4, 0, 0, 0),
            // fresh record field list push
            i(Op::GetF, 5, 3, 0, 0),
            i(Op::Push, 5, 4, 0, 0),
            i(Op::SetF, 3, 5, 0, 0),
            // fresh record field map set
            i(Op::GetF, 6, 3, 0, 1),
            i(Op::SetM, 6, 4, 4, 0),
            i(Op::SetF, 3, 6, 0, 1),
            i(Op::Loop, 4, 0, 0, 4),
            i(Op::SetS, 3, 0, 0, 2),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    ));
    // 5: in a later event (record is NOT fresh), push `count` more items into state `box`.items and `box`.counts.
    // regs: 0=n, 1=rec(Box), 2=i, 3=val, 4=tmpL, 5=tmpM
    funcs.push(func(
        &[0],
        &[],
        &[3, 0, 0, 1, 2],
        true,
        &[
            i(Op::GetS, 1, 0, 0, 2),
            i(Op::Int, 2, 0, 0, 0),
            i(Op::AddIK, 3, 2, 0, 1000),
            i(Op::GetF, 4, 1, 0, 0),
            i(Op::Push, 4, 3, 0, 0),
            i(Op::SetF, 1, 4, 0, 0),
            i(Op::GetF, 5, 1, 0, 1),
            i(Op::SetM, 5, 3, 3, 0),
            i(Op::SetF, 1, 5, 0, 1),
            i(Op::Loop, 2, 0, 0, 2),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    ));
    let starts = vec![
        Start {
            name: "make".into(),
            func: 4,
            after: false,
            every: false,
        },
        Start {
            name: "more".into(),
            func: 5,
            after: false,
            every: false,
        },
    ];
    // Event 2 needs only `count` copies ONCE for items and `count` copies ONCE for counts (total 2 * count),
    // NOT count * (count + count/2) which would exceed 3 * count!
    let limits = Limits {
        steps: 200_000,
        depth: 32,
        copies: (count * 2 + 5) as u64,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let mut vm = Vm::empty(limits);
    let code = vm.load(1, check(base_module(funcs, starts)).unwrap());
    let mut track = Track::default();
    assert!(vm.open(APP, 0, 0, 0, &mut track));

    assert_eq!(
        run_start(&mut vm, 1, "make", vec![Value::Int(count)], &mut track),
        Rest::Done
    );
    // Fresh record fields needed ZERO notes (only the SetS of `box` was noted).
    assert_eq!(track.notes.len(), 1);

    track.pause();
    assert_eq!(
        run_start(&mut vm, 2, "more", vec![Value::Int(count)], &mut track),
        Rest::Done
    );
    let box_id = code.states[2].first;
    let Value::Row(row) = vm.state_values(APP, box_id).unwrap()[0] else {
        panic!("expected row");
    };
    let fields = vm.row_values(row).unwrap();
    let Value::List(items) = &fields[0] else {
        panic!("expected list");
    };
    let Value::Map(counts) = &fields[1] else {
        panic!("expected map");
    };
    assert_eq!(items.len(), (count * 2) as usize);
    assert_eq!(counts.len(), (count * 2) as usize);

    // Undoing part 1 restores the exact post-part-0 lists and maps!
    track.undo_part(&mut vm, 1);
    let Value::Row(row) = vm.state_values(APP, box_id).unwrap()[0] else {
        panic!("expected row");
    };
    let fields = vm.row_values(row).unwrap();
    let Value::List(items) = &fields[0] else {
        panic!("expected list");
    };
    let Value::Map(counts) = &fields[1] else {
        panic!("expected map");
    };
    assert_eq!(items.len(), count as usize);
    assert_eq!(counts.len(), count as usize);
    assert!(counts.iter().all(|(k, _)| *k != Value::Int(1000)));
}

#[test]
fn no_row_fallback_matches_unfused_bugs_and_places() {
    let mut funcs = init_funcs();
    // 4: NoRow + GetF + SetL(out of range) + SetF -> Bug::Range at instruction 4 (SetL)
    funcs.push(func(
        &[],
        &[],
        &[3, 0, 1],
        true,
        &[
            i(Op::NoRow, 0, 0, 0, 0),
            i(Op::Int, 1, 0, 0, 0),
            i(Op::GetF, 2, 0, 0, 0),
            i(Op::SetL, 2, 1, 1, 0),
            i(Op::SetF, 0, 2, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    ));
    // 5: NoRow + GetF + Push + SetF -> Bug::NoRecord at instruction 4 (SetF)
    funcs.push(func(
        &[],
        &[],
        &[3, 0, 1],
        true,
        &[
            i(Op::NoRow, 0, 0, 0, 0),
            i(Op::Int, 1, 0, 0, 7),
            i(Op::GetF, 2, 0, 0, 0),
            i(Op::Push, 2, 1, 0, 0),
            i(Op::SetF, 0, 2, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    ));
    let starts = vec![
        Start {
            name: "range".into(),
            func: 4,
            after: false,
            every: false,
        },
        Start {
            name: "norec".into(),
            func: 5,
            after: false,
            every: false,
        },
    ];
    let limits = Limits {
        steps: 10_000,
        depth: 32,
        copies: 10_000,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let mut vm = Vm::empty(limits);
    vm.load(1, check(base_module(funcs, starts)).unwrap());
    let mut track = Track::default();
    assert!(vm.open(APP, 0, 0, 0, &mut track));

    assert_eq!(
        run_start(&mut vm, 1, "range", vec![], &mut track),
        Rest::Bug
    );
    let (_, f1) = vm.failure().unwrap();
    assert_eq!(f1.bug, Bug::Range);
    assert_eq!(f1.places[0].at, 3);
    vm.free(1);

    assert_eq!(
        run_start(&mut vm, 2, "norec", vec![], &mut track),
        Rest::Bug
    );
    let (_, f2) = vm.failure().unwrap();
    assert_eq!(f2.bug, Bug::NoRecord);
    assert_eq!(f2.places[0].at, 4);
    vm.free(2);
}

#[test]
fn memory_retry_and_incremental_gc_during_in_place_mutation() {
    let count = if cfg!(miri) { 30 } else { 300 };
    let mut funcs = init_funcs();
    // 4: push `count` freshly formatted texts into state `words`, also inserting at 0 every 10th step
    //    to exercise `marks.rest` incremental GC tracking + event-to-lasts settling!
    // regs: 0=n, 1=i, 2=text, 3=tmp([Text]), 4=zero
    funcs.push(func(
        &[0],
        &[],
        &[0, 4, 5, 0],
        true,
        &[
            i(Op::Int, 1, 0, 0, 0),
            i(Op::Int, 4, 0, 0, 0),
            i(Op::IntT, 2, 1, 0, 0),
            i(Op::GetS, 3, 0, 0, 3),
            i(Op::Push, 3, 2, 0, 0),
            i(Op::SetS, 3, 0, 0, 3),
            i(Op::GetS, 3, 0, 0, 3),
            i(Op::Insert, 3, 4, 2, 0),
            i(Op::SetS, 3, 0, 0, 3),
            i(Op::Loop, 1, 0, 0, 2),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    ));
    let starts = vec![Start {
        name: "words".into(),
        func: 4,
        after: false,
        every: false,
    }];
    let limits = Limits {
        steps: 200_000,
        depth: 32,
        copies: 5,
        bytes: 1 << 20,
        event: 4096,
    };
    let mut vm = Vm::empty(limits);
    vm.always_clean(Some(1));
    let code = vm.load(1, check(base_module(funcs, starts)).unwrap());
    let mut track = Track::default();
    assert!(vm.open(APP, 0, 0, 0, &mut track));

    assert_eq!(
        run_start(&mut vm, 1, "words", vec![Value::Int(count)], &mut track),
        Rest::Done
    );
    let words_id = code.states[3].first;
    let Value::List(words) = &vm.state_values(APP, words_id).unwrap()[0] else {
        panic!("expected list");
    };
    assert_eq!(words.len(), (count * 2) as usize);
    assert_eq!(words[0], Value::Text((count - 1).to_string()));
    assert_eq!(*words.last().unwrap(), Value::Text((count - 1).to_string()));
}
