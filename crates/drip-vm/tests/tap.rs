//! A tap that an app does all the time makes no call to the system's allocator once it's warm.
//! `cargo test --release -p drip-vm --test tap -- --nocapture` also shows how long one takes.

use drip_code::border::{self, APP, Engine, Interpreter, Rest};
use drip_code::{Func, Ins, Module, Op, Place, Record, ScopeState, Start, Type, check};
use drip_vm::{Limits, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

struct Counted;

thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    CALLS.set(CALLS.get() + 1);
}

// SAFETY: passes everything on to the system's allocator.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the rules of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        count();
        // SAFETY: the caller keeps the rules of `dealloc`.
        unsafe { System.dealloc(block, layout) }
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the rules of `realloc`.
        unsafe { System.realloc(block, layout, size) }
    }
}

#[global_allocator]
static GLOBAL: Counted = Counted;

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

const INT: u16 = 0;
const TEXT: u16 = 1;
const TEXTS: u16 = 2;
const ROW: u16 = 3;
const ROWS: u16 = 4;

/// Makes 300 texts and a list of 100 of them, and gives back three records that hold the list and two of the texts.
fn tap() -> Module {
    // Registers: 0 the records of the last tap, 1 to 3 a new one, 4 n, 5 its end, 6 a text, 7 and 8 the words around it,
    // 9 the texts, 10 a record, 11 the new records
    let regs = [
        ROWS, TEXT, TEXTS, INT, INT, INT, TEXT, TEXT, TEXT, TEXTS, ROW, ROWS,
    ];
    let code = [
        i(Op::Int, 3, 0, 0, 0),
        i(Op::Int, 4, 0, 0, 0),
        i(Op::NewL, 9, 0, 0, 0),
        i(Op::NewL, 11, 0, 0, 0),
        i(Op::Text, 1, 0, 0, 2),
        i(Op::Int, 5, 0, 0, 100),
        i(Op::Text, 7, 0, 0, 0),
        i(Op::Text, 8, 0, 0, 1),
        i(Op::IntT, 6, 4, 0, 0),
        i(Op::Join, 6, 7, 6, 0),
        i(Op::Join, 6, 6, 8, 0),
        i(Op::Push, 9, 6, 0, 0),
        i(Op::Loop, 4, 5, 0, 8),
        i(Op::Move, 2, 9, 0, 0),
        i(Op::New, 10, 1, 0, 0),
        i(Op::Push, 11, 10, 0, 0),
        i(Op::NewL, 2, 0, 0, 0),
        i(Op::Move, 1, 6, 0, 0),
        i(Op::New, 10, 1, 0, 0),
        i(Op::Push, 11, 10, 0, 0),
        i(Op::GetL, 1, 9, 3, 0),
        i(Op::New, 10, 1, 0, 0),
        i(Op::Push, 11, 10, 0, 0),
        i(Op::Ret, 11, 0, 0, 0),
    ];
    Module {
        types: vec![
            Type::Int,
            Type::Text,
            Type::List(TEXT),
            Type::Record(0),
            Type::List(ROW),
        ],
        records: vec![Record {
            name: String::new(),
            fields: vec![TEXT, TEXTS, INT],
        }],
        texts: vec!["Attended ".into(), " of 40 classes".into(), String::new()],
        funcs: vec![Func {
            inputs: 1,
            lent: vec![true],
            results: vec![ROWS],
            regs: regs.to_vec(),
            code: code.to_vec(),
            pauses: false,
            sets: true,
            inside: false,
        }],
        ..Module::default()
    }
}

#[test]
fn a_warm_tap_asks_the_system_for_nothing() {
    let limits = Limits {
        steps: 10_000,
        depth: 200,
        copies: 10_000,
        bytes: 16 << 20,
        event: 1 << 20,
    };
    let mut vm = Vm::new(check(tap()).expect("a good module"), limits);
    let slot = vm.add_slot(ROWS);
    let mut taps = |n: u32| {
        let (calls, start) = (CALLS.get(), Instant::now());
        for _ in 0..n {
            let rows = vm.run(0, &[vm.slot(slot)]).unwrap()[0];
            vm.set_slot(slot, rows).unwrap();
        }
        (CALLS.get() - calls, start.elapsed() / n)
    };
    // Each cleanup ends at another point, so it takes a while until all tables have been as large as they get.
    let cold = taps(10_000);
    let warm = taps(5_000);
    println!("cold: {cold:?}, warm: {warm:?}, calls to the allocator and time of one tap");
    assert!(cold.0 > 0, "nothing was counted");
    assert_eq!(warm.0, 0);
}

/// Notes for `Undo` until the event ends, in a list that stays as long as it was.
struct Notes(Vec<(border::Cell, u64)>);

impl drip_code::views::Hears for Notes {}

impl Engine for Notes {
    fn noted(&self, _: border::Cell) -> bool {
        false
    }
    fn changes(&mut self, cell: border::Cell, old: u64, _: Option<border::More>) {
        self.0.push((cell, old));
    }
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&drip_code::border::Kept> {
        None
    }

    fn rows(&self, _: &mut dyn FnMut(drip_code::border::Row)) {}

    fn notes(&self, each: &mut dyn FnMut(border::Cell, u64)) {
        self.0.iter().for_each(|&(cell, old)| each(cell, old));
    }
}

/// The same tap as a task of an engine. It reads the records in a state, and sets that to new ones.
#[test]
fn a_warm_tap_that_sets_a_state_asks_the_system_for_nothing() {
    let mut module = tap();
    let empty = Func {
        inputs: 0,
        lent: vec![],
        regs: vec![ROWS],
        code: vec![i(Op::NewL, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
        sets: false,
        ..module.funcs[0].clone()
    };
    let tap = &mut module.funcs[0];
    (tap.inputs, tap.lent, tap.results) = (0, vec![], vec![]);
    tap.code.pop();
    tap.code
        .extend([i(Op::SetS, 11, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)]);
    tap.code.insert(0, i(Op::GetS, 0, 0, 0, 0));
    for ins in tap.code.iter_mut().filter(|ins| ins.op == Op::Loop) {
        ins.k += 1;
    }
    module.funcs.push(empty);
    module.states.push(ScopeState {
        scope: 0,
        name: "rows".into(),
        means: String::new(),
        saved: None,
        private: false,
        place: Place::Files,
        first: 1,
    });
    module.starts.push(Start {
        name: "tap".into(),
        func: 0,
        after: false,
        every: false,
    });
    let mut vm = Vm::empty(Limits {
        steps: 10_000,
        depth: 200,
        copies: 10_000,
        bytes: 16 << 20,
        event: 1 << 20,
    });
    let mut notes = Notes(Vec::new());
    vm.load(1, check(module).expect("a good module"));
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    let start = vm.name("tap");
    let mut taps = |n: u32| {
        let (calls, began) = (CALLS.get(), Instant::now());
        for task in 1..=u64::from(n) {
            assert!(vm.begin(task, 1, start, APP, Vec::new()));
            assert_eq!(
                Interpreter::run(&mut vm, task, &mut 0, &mut notes),
                Rest::Done
            );
            vm.free(task);
            notes.0.clear();
        }
        (CALLS.get() - calls, began.elapsed() / n)
    };
    let cold = taps(10_000);
    let warm = taps(5_000);
    println!("cold: {cold:?}, warm: {warm:?}, calls to the allocator and time of one tap");
    assert!(cold.0 > 0, "nothing was counted");
    assert_eq!(warm.0, 0);
}
