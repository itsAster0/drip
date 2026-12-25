//! What a function that is a value costs, and what it gets when it's called.

use crate::{Limits, Vm};
use drip_code::{Func, FuncCase, Ins, Module, Op, Record, Type, Values, check};

const INT: u16 = 0;
const FUNCTION: u16 = 1;
const FUNCTIONS: u16 = 2;

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: u8, results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs,
        lent: vec![false; inputs.into()],
        results: results.into(),
        regs: regs.into(),
        code: code.into(),
        pauses: false,
        sets: false,
        inside: false,
    }
}

/// The functions 1 and 2 are the cases of `(int) -> int`, and the second one takes an Int along.
fn module(main: Func) -> Module {
    let case = |func, takes| FuncCase { func, takes };
    Module {
        types: vec![Type::Int, Type::Func(0), Type::List(FUNCTION)],
        records: vec![Record {
            name: String::new(),
            fields: vec![INT],
        }],
        values: vec![Values {
            name: "(int) -> int".into(),
            inputs: vec![INT],
            lent: vec![false],
            results: vec![INT],
            cases: vec![case(1, None), case(2, Some(0))],
        }],
        funcs: vec![
            main,
            func(
                1,
                &[INT],
                &[INT],
                &[i(Op::MulIK, 0, 0, 0, 2), i(Op::Ret, 0, 0, 0, 0)],
            ),
            func(
                2,
                &[INT],
                &[INT, INT],
                &[i(Op::SubI, 0, 0, 1, 0), i(Op::Ret, 0, 0, 0, 0)],
            ),
        ],
        ..Module::default()
    }
}

/// The rows that it made, without cleanup, and what it gives.
fn made(main: Func) -> (usize, String) {
    let limits = Limits {
        steps: 10_000,
        depth: 10,
        copies: 10_000,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let ty = main.results[0];
    let mut vm = Vm::new(check(module(main)).unwrap(), limits);
    let before = vm.heap.columns[0].len();
    let results = vm.run(0, &[]).unwrap();
    let after = vm.heap.columns[0].len();
    (after - before, vm.show(results[0], ty))
}

#[test]
fn one_that_takes_nothing_needs_no_memory() {
    let hundred = |case| {
        made(func(
            0,
            &[INT],
            &[INT, INT, FUNCTIONS, FUNCTION, INT],
            &[
                i(Op::Int, 0, 0, 0, 0),
                i(Op::Int, 1, 0, 0, 100),
                i(Op::NewL, 2, 0, 0, 0),
                i(Op::Int, 4, 0, 0, 30),
                i(Op::NewF, 3, 4, 0, case),
                i(Op::Push, 2, 3, 0, 0),
                i(Op::Loop, 0, 1, 0, 4),
                i(Op::LenL, 0, 2, 0, 0),
                i(Op::Ret, 0, 0, 0, 0),
            ],
        ))
    };
    assert_eq!(hundred(0), (0, "100".into()));
    assert_eq!(hundred(1), (100, "100".into()));
}

#[test]
fn what_it_took_along_comes_before_the_inputs() {
    let call = |case| {
        made(func(
            0,
            &[INT],
            &[INT, FUNCTION, INT],
            &[
                i(Op::Int, 0, 0, 0, 30),
                i(Op::NewF, 1, 0, 0, case),
                i(Op::Int, 2, 0, 0, 9),
                i(Op::CallF, 0, 0, 0, 0),
                i(Op::Ret, 0, 0, 0, 0),
            ],
        ))
    };
    assert_eq!(call(0).1, "18");
    assert_eq!(call(1).1, "21");
}
