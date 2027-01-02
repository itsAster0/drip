//! What `AddF` and `AddS` do, and what they tell the engine: what was there, and how much was added.

use drip_code::border::{APP, Cell, Code, Engine, Interpreter, Kept, More, Rest, Row, Value};
use drip_code::{Bug, Func, Ins, Module, Op, Place, Record, Scope, ScopeState, Start, Type, check};
use drip_vm::{Limits, Vm};

#[derive(Default)]
struct Notes(Vec<(Cell, u64, Option<More>)>);

impl drip_code::views::Hears for Notes {}

impl Engine for Notes {
    fn noted(&self, _: Cell) -> bool {
        false
    }
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>) {
        self.0.push((cell, old, more));
    }
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        self.0.iter().for_each(|&(cell, old, _)| each(cell, old));
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
}

const INT: u16 = 0;
const NUM: u16 = 1;
const NOTE: u16 = 2;
const BOX: u16 = 3;

// The states
const COUNT: i32 = 0;
const WEIGHT: i32 = 1;
const HELD: i32 = 2;
const INSIDE: i32 = 3;

// Registers of the event: 0 its Int, 1 its Num, 2 its scope of kind 1
const R: u8 = 3;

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

/// `state count = 10`, `state weight = 0.1`, `state held = Note { 10, 0.1 }` and in a scope `state inside = 10`
fn module(code: &[Ins]) -> Module {
    let first = |inputs: &[u16], gives, regs: &[u16], code: &[Ins]| Func {
        pauses: false,
        sets: false,
        ..func(inputs, &[gives], regs, code)
    };
    let ten = i(Op::Int, 0, 0, 0, 10);
    let state = |scope, name: &str, first| ScopeState {
        scope,
        name: name.into(),
        means: String::new(),
        saved: None,
        private: false,
        place: Place::Files,
        first,
    };
    Module {
        types: vec![Type::Int, Type::Num, Type::Record(0), Type::Scope(1)],
        records: vec![Record {
            name: "Note".into(),
            fields: vec![INT, NUM],
        }],
        scopes: vec![Scope {
            name: "Box".into(),
            parent: 0,
            key: vec![],
            many: false,
        }],
        states: vec![
            state(0, "count", 0),
            state(0, "weight", 1),
            state(0, "held", 2),
            state(1, "inside", 3),
        ],
        starts: vec![Start {
            name: "event".into(),
            func: 4,
            after: false,
            every: false,
        }],
        nums: vec![0.1],
        funcs: vec![
            first(&[], INT, &[INT], &[ten, i(Op::Ret, 0, 0, 0, 0)]),
            first(
                &[],
                NUM,
                &[NUM],
                &[i(Op::Num, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
            ),
            first(
                &[],
                NOTE,
                &[INT, NUM, NOTE],
                &[
                    ten,
                    i(Op::Num, 1, 0, 0, 0),
                    i(Op::New, 2, 0, 0, 0),
                    i(Op::Ret, 2, 0, 0, 0),
                ],
            ),
            first(
                &[BOX],
                INT,
                &[INT],
                &[i(Op::Int, 1, 0, 0, 10), i(Op::Ret, 1, 0, 0, 0)],
            ),
            func(&[INT, NUM, BOX], &[], &[NOTE, NOTE, INT], code),
        ],
        ..Module::default()
    }
}

struct App {
    vm: Vm,
    notes: Notes,
    code: Code,
    rest: Rest,
}

/// Runs an event with this Int and Num. Number 1 is the app, and 2 the scope of its third input.
fn event(code: &[Ins], int: i64, num: f64) -> App {
    let limits = Limits {
        steps: 100,
        depth: 10,
        copies: 100,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let code = [code, &[i(Op::Ret, 0, 0, 0, 0)]].concat();
    let (mut vm, mut notes) = (Vm::empty(limits), Notes::default());
    let code = vm.load(1, check(module(&code)).expect("a good module"));
    assert!(vm.open(APP, 0, 0, 0, &mut notes));
    assert!(vm.open(2, APP, code.kinds[0].kind, 0, &mut notes));
    assert!(notes.0.is_empty(), "nobody can take a first value back");
    let inputs = vec![Value::Int(int), Value::Num(num), Value::Scope(2)];
    assert!(vm.begin(1, 1, code.starts[0].name, APP, inputs));
    let rest = Interpreter::run(&mut vm, 1, &mut 0, &mut notes);
    App {
        vm,
        notes,
        code,
        rest,
    }
}

impl App {
    fn cell(&self, scope: u64, state: i32) -> Cell {
        let value = self.code.states[state as usize].first;
        Cell::State { scope, value }
    }

    fn state(&self, scope: u64, state: i32) -> Value {
        let first = self.code.states[state as usize].first;
        self.vm.state_values(scope, first).unwrap()[0].clone()
    }

    /// The fields of the record in the state
    fn held(&self) -> Vec<Value> {
        let Value::Row(row) = self.state(APP, HELD) else {
            panic!("there is one")
        };
        self.vm.row_values(row).unwrap()
    }
}

const TENTH: u64 = 0.1_f64.to_bits();

#[test]
fn a_state_gets_the_sum_and_the_engine_what_was_added() {
    for (less, now, more) in [(0, 13, 3), (1, 7, -3)] {
        let app = event(&[i(Op::AddS, 0, 9, less, COUNT)], 3, 0.0);
        let note = (app.cell(APP, COUNT), 10, Some(More::Int(more)));
        assert_eq!((app.rest, &app.notes.0[..]), (Rest::Done, &[note][..]));
        assert_eq!(app.state(APP, COUNT), Value::Int(now));
        let app = event(&[i(Op::AddS, 0, 2, less, INSIDE)], 3, 0.0);
        let note = (app.cell(2, INSIDE), 10, Some(More::Int(more)));
        assert_eq!((app.rest, &app.notes.0[..]), (Rest::Done, &[note][..]));
        assert_eq!(app.state(2, INSIDE), Value::Int(now));
    }
    for (less, now, more) in [(0, 0.1 + 0.2, 0.2), (1, 0.1 - 0.2, -0.2)] {
        let app = event(&[i(Op::AddS, 1, 9, less, WEIGHT)], 0, 0.2);
        let note = (app.cell(APP, WEIGHT), TENTH, Some(More::Num(more)));
        assert_eq!((app.rest, &app.notes.0[..]), (Rest::Done, &[note][..]));
        assert_eq!(app.state(APP, WEIGHT), Value::Num(now));
    }
}

#[test]
fn a_field_gets_the_sum_and_the_engine_what_was_added() {
    let read = i(Op::GetS, R, 9, 0, HELD);
    for less in [0, 1] {
        let sign = if less == 0 { 1 } else { -1 };
        let app = event(&[read, i(Op::AddF, R, 0, less, 0)], 3, 0.0);
        let [(Cell::Field { .. }, 10, Some(More::Int(more)))] = app.notes.0[..] else {
            panic!("{:?}", app.notes.0)
        };
        assert_eq!((app.rest, more), (Rest::Done, 3 * sign));
        assert_eq!(app.held(), [Value::Int(10 + more), Value::Num(0.1)]);
        let app = event(&[read, i(Op::AddF, R, 1, less, 1)], 0, 0.2);
        let [(Cell::Field { .. }, TENTH, Some(More::Num(more)))] = app.notes.0[..] else {
            panic!("{:?}", app.notes.0)
        };
        assert_eq!((app.rest, more), (Rest::Done, 0.2 * sign as f64));
        assert_eq!(app.held(), [Value::Int(10), Value::Num(0.1 + more)]);
    }
}

/// Setting says nothing of a sum, also when it was worked out from the old value.
#[test]
fn what_is_set_has_no_sum() {
    let code = [
        i(Op::GetS, R + 2, 9, 0, COUNT),
        i(Op::AddI, R + 2, R + 2, 0, 0),
        i(Op::SetS, R + 2, 9, 0, COUNT),
        i(Op::GetS, R, 9, 0, HELD),
        i(Op::SetF, R, 0, 0, 0),
    ];
    let app = event(&code, 3, 0.0);
    let more: Vec<_> = app.notes.0.iter().map(|note| note.2).collect();
    assert_eq!(more, [None, None]);
}

/// Nobody else can have a record that the event made itself, so nothing is noted.
#[test]
fn an_own_record_needs_no_note() {
    let code = [
        i(Op::New, R, 0, 0, 0),
        i(Op::AddF, R, 0, 0, 0),
        i(Op::AddF, R, 0, 1, 0),
        i(Op::AddF, R, 0, 0, 0),
        i(Op::GetF, R + 2, R, 0, 0),
        i(Op::AddS, R + 2, 9, 0, COUNT),
    ];
    let app = event(&code, 3, 0.0);
    assert_eq!((app.rest, app.notes.0.len()), (Rest::Done, 1));
    assert_eq!(app.state(APP, COUNT), Value::Int(16));
}

/// Nothing is changed or noted.
#[test]
fn one_that_doesnt_fit_is_a_bug() {
    let read = i(Op::GetS, R, 9, 0, HELD);
    for (int, less) in [
        (i64::MAX, 0),
        (i64::MAX - 9, 0),
        (i64::MIN, 1),
        (-i64::MAX + 9, 1),
    ] {
        let app = event(&[i(Op::AddS, 0, 9, less, COUNT)], int, 0.0);
        assert_eq!((app.rest, app.notes.0.len()), (Rest::Bug, 0));
        assert_eq!(app.vm.failure().unwrap().1.bug, Bug::Overflow);
        assert_eq!(app.state(APP, COUNT), Value::Int(10));
        let app = event(&[read, i(Op::AddF, R, 0, less, 0)], int, 0.0);
        assert_eq!((app.rest, app.notes.0.len()), (Rest::Bug, 0));
        assert_eq!(app.held()[0], Value::Int(10));
    }
    let app = event(&[i(Op::NoRow, R, 0, 0, 0), i(Op::AddF, R, 0, 0, 0)], 1, 0.0);
    assert_eq!(app.vm.failure().unwrap().1.bug, Bug::NoRecord);
    // The largest that does fit
    for (int, less, now) in [
        (i64::MAX - 10, 0, i64::MAX),
        (i64::MIN, 0, i64::MIN + 10),
        (i64::MAX, 1, 10 - i64::MAX),
    ] {
        let app = event(&[i(Op::AddS, 0, 9, less, COUNT)], int, 0.0);
        assert_eq!(app.rest, Rest::Done);
        assert_eq!(app.state(APP, COUNT), Value::Int(now));
    }
}

/// Taking away the smallest Int only works on one below zero, and its opposite is 1 too large to keep.
#[test]
fn the_smallest_int_can_be_taken_away() {
    let code = [
        i(Op::Int, R + 2, 0, 0, 11),
        i(Op::AddS, R + 2, 9, 1, COUNT),
        i(Op::AddS, 0, 9, 1, COUNT),
    ];
    let app = event(&code, i64::MIN, 0.0);
    assert_eq!(app.rest, Rest::Done);
    assert_eq!(app.state(APP, COUNT), Value::Int(i64::MAX));
    assert_eq!(app.notes.0[1].2, Some(More::Int(i64::MAX)));
}

#[test]
fn in_a_closed_scope_the_event_ends() {
    let code = [
        i(Op::Close, 2, 0, 0, 0),
        i(Op::AddS, 0, 2, 0, INSIDE),
        i(Op::AddS, 0, 9, 0, COUNT),
    ];
    let mut app = event(&code, 3, 0.0);
    assert_eq!(app.rest, Rest::Close { scope: 2 });
    app.vm.close(2);
    let rest = Interpreter::run(&mut app.vm, 1, &mut 0, &mut app.notes);
    assert_eq!((rest, app.notes.0.len()), (Rest::Stopped, 0));
}
