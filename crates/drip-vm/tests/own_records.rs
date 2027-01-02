//! `Undo` leaves the fields of a record alone that the task made itself since its last pause. The first values of a scope that it
//! opens in between make records too, and these must not hide which ones are its own.

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row};
use drip_code::{Func, Ins, Module, Op, Place, Record, Scope, ScopeState, Start, Type, check};
use drip_vm::{Limits, Vm};

#[derive(Default)]
struct Counts(usize);

impl drip_code::views::Hears for Counts {}

impl Engine for Counts {
    fn noted(&self, _: Cell) -> bool {
        false
    }
    fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {
        self.0 += 1;
    }
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
}

#[test]
fn a_record_stays_its_own_when_a_scope_opens() {
    let i = |op, a, b, k| Ins { op, a, b, c: 0, k };
    let (int, record, scope) = (0, 1, 2);
    let first = Func {
        inputs: 1,
        lent: vec![false],
        results: vec![record],
        regs: vec![scope, int, record],
        code: vec![
            i(Op::Int, 1, 0, 0),
            i(Op::New, 2, 1, 0),
            i(Op::Ret, 2, 0, 0),
        ],
        pauses: false,
        sets: false,
        inside: false,
    };
    let event = Func {
        inputs: 0,
        lent: vec![],
        results: vec![],
        regs: vec![int, record, scope],
        code: vec![
            i(Op::Int, 0, 0, 0),
            i(Op::New, 1, 0, 0),
            i(Op::Open, 2, 0, 1),
            i(Op::SetF, 1, 0, 0),
            i(Op::Ret, 0, 0, 0),
        ],
        pauses: false,
        sets: true,
        inside: false,
    };
    let module = Module {
        settings: Default::default(),
        exports: vec![],
        types: vec![Type::Int, Type::Record(0), Type::Scope(1)],
        records: vec![Record {
            name: "Note".into(),
            fields: vec![int],
        }],
        values: vec![],
        scopes: vec![Scope {
            name: "Account".into(),
            parent: 0,
            key: vec![],
            many: false,
        }],
        states: vec![ScopeState {
            scope: 1,
            name: "note".into(),
            means: String::new(),
            saved: None,
            private: false,
            place: Place::Files,
            first: 0,
        }],
        shapes: vec![],
        effects: vec![],
        tells: vec![],
        starts: vec![Start {
            name: "event".into(),
            func: 1,
            after: false,
            every: false,
        }],
        sources: vec![],
        groups: vec![],
        was: vec![],
        ints: vec![],
        nums: vec![],
        texts: vec![],
        funcs: vec![first, event],
    };
    let limits = Limits {
        steps: 100,
        depth: 10,
        copies: 100,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let (mut vm, mut engine) = (Vm::empty(limits), Counts::default());
    let code = vm.load(1, check(module).expect("a good module"));
    assert!(vm.open(APP, 0, 0, 0, &mut engine));
    assert!(vm.begin(1, 1, code.starts[0].name, APP, vec![]));
    let Rest::Open { parent, kind, key } = Interpreter::run(&mut vm, 1, &mut 0, &mut engine) else {
        panic!("it opens a scope")
    };
    assert!(vm.open(2, parent, kind, key, &mut engine));
    vm.opened(1, 2);
    assert_eq!(
        Interpreter::run(&mut vm, 1, &mut 0, &mut engine),
        Rest::Done
    );
    assert_eq!(engine.0, 0, "its own record needs no note");
}
