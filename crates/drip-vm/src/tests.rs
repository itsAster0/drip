use crate::heap::Kind;
use crate::load::{Do, Step, ready};
use crate::{Failure, Limits, Place, Results, Vm};
use drip_code::{Bug, Checked, Func, Ins, Module, Op, Record, Type, check};

/// A small one, so that it's often full.
const EVENT: usize = 32 << 10;

const LIMITS: Limits = Limits {
    steps: 100_000,
    depth: 200,
    copies: u64::MAX,
    bytes: 1 << 20,
    event: EVENT,
};

// The types of every test module.
const INT: u16 = 0;
const NUM: u16 = 1;
const BOOL: u16 = 2;
const TEXT: u16 = 3;
const INTS: u16 = 4;
const LISTS: u16 = 5;
/// Text to Int.
const COUNTS: u16 = 6;
/// Text to List(Int).
const GROUPS: u16 = 7;
/// Record 0: a List(Int), a Map(Text, List(Int)) and an Opt of itself.
const NODE: u16 = 8;
const MAYBE: u16 = 9;
const MAYBE_INTS: u16 = 10;
const MAYBE_TEXT: u16 = 11;
/// Record 1: an Int and a Num.
const PAIR: u16 = 12;
/// Int to List(List(Int)).
const NESTED: u16 = 13;
const FLAGS: u16 = 14;
const TEXTS: u16 = 15;
/// The same as `INTS`, a second time.
const INTS2: u16 = 16;
const NODES: u16 = 17;

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: u8, result: Option<u16>, regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs,
        lent: vec![false; inputs.into()],
        results: result.into_iter().collect(),
        regs: regs.to_vec(),
        code: code.to_vec(),
        pauses: false,
        sets: true,
        inside: false,
    }
}

fn module(funcs: Vec<Func>) -> Module {
    Module {
        types: vec![
            Type::Int,
            Type::Num,
            Type::Bool,
            Type::Text,
            Type::List(INT),
            Type::List(INTS),
            Type::Map(TEXT, INT),
            Type::Map(TEXT, INTS),
            Type::Record(0),
            Type::Opt(NODE),
            Type::Opt(INTS),
            Type::Opt(TEXT),
            Type::Record(1),
            Type::Map(INT, LISTS),
            Type::Map(BOOL, INT),
            Type::List(TEXT),
            Type::List(INT),
            Type::List(NODE),
        ],
        records: [vec![INTS, GROUPS, MAYBE], vec![INT, NUM]]
            .map(|fields| Record {
                name: String::new(),
                fields,
            })
            .into(),
        ints: vec![i64::MAX, i64::MIN, 1 << 40],
        nums: vec![
            0.5,
            f64::NAN,
            1e300,
            -0.0,
            9_223_372_036_854_775_808.0,
            -2.5,
            0.0,
        ],
        texts: vec!["ab".into(), String::new(), "né€😀".into(), "k".into()],
        funcs,
        ..Module::default()
    }
}

/// The check of a module where every register that isn't an input starts as the zero of its type. So the tests don't have to
/// set each one.
fn checked(mut m: Module) -> Checked {
    for func in &mut m.funcs {
        let zero = |(reg, &ty): (usize, &u16)| {
            let op = match m.types[usize::from(ty)] {
                Type::Int => Op::Int,
                Type::Bool => Op::Bool,
                Type::Num => Op::Num,
                Type::Text => Op::Text,
                Type::List(_) => Op::NewL,
                Type::Map(..) => Op::NewM,
                Type::Record(_) => Op::NoRow,
                Type::Scope(_) | Type::Func(_) => Op::NoRow,
                Type::Opt(_) => Op::Nil,
            };
            let k = match op {
                Op::Text => m
                    .texts
                    .iter()
                    .position(String::is_empty)
                    .expect("an empty text"),
                Op::Num => m
                    .nums
                    .iter()
                    .position(|n| n.to_bits() == 0)
                    .expect("a zero"),
                _ => 0,
            };
            i(op, reg as u8, 0, 0, k as i32)
        };
        let regs = func.regs.iter().enumerate();
        let mut code: Vec<Ins> = regs.skip(func.inputs.into()).map(zero).collect();
        let start = code.len() as i32;
        code.extend(func.code.iter().map(|&ins| Ins {
            k: if jumps(ins.op) { ins.k + start } else { ins.k },
            ..ins
        }));
        func.code = code;
    }
    check(m).expect("a good module")
}

fn jumps(op: Op) -> bool {
    matches!(
        op,
        Op::Jump
            | Op::Back
            | Op::JumpIf
            | Op::JumpNot
            | Op::JumpLtI
            | Op::JumpLeI
            | Op::JumpLtIK
            | Op::Loop
            | Op::JumpNil
            | Op::TryL
            | Op::Each
            | Op::TryM
    )
}

/// Runs a function and gives its first result.
fn first(vm: &mut Vm, func: usize, inputs: &[u64]) -> Result<u64, Bug> {
    let results = vm.run(func, inputs);
    results
        .map(|results| results[0])
        .map_err(|failure| failure.bug)
}

fn vm(funcs: Vec<Func>, limits: Limits, always: Option<usize>) -> Vm {
    let mut vm = Vm::new(checked(module(funcs)), limits);
    vm.always_clean(always);
    vm
}

/// The work of a whole cleanup.
const ALL: usize = usize::MAX;

/// Cleanup at every chance, in pieces of this much work, or only when it's due. And how much room an event has: none, almost
/// none, some.
const WAYS: [(Option<usize>, usize); 9] = [
    (Some(1), 9 << 10),
    (Some(ALL), 0),
    (Some(1), 0),
    (Some(ALL), 9 << 10),
    (Some(1), EVENT),
    (Some(ALL), EVENT),
    (Some(5), 9 << 10),
    (None, 9 << 10),
    (None, EVENT),
];

/// Miri is slow, so it does the first two.
fn ways() -> &'static [(Option<usize>, usize)] {
    &WAYS[..if cfg!(miri) { 2 } else { WAYS.len() }]
}

/// Runs function 0 in all of these ways, and gives what all of them answered.
fn answer(funcs: Vec<Func>, limits: Limits) -> Result<String, Bug> {
    let module = checked(module(funcs));
    let mut results = ways().iter().map(|&way| run_way(&module, limits, way));
    let result = results.next().unwrap();
    assert!(results.all(|other| other == result), "{result:?}");
    result.map_err(|failure| failure.bug)
}

fn run_way(
    module: &Checked,
    limits: Limits,
    (always, event): (Option<usize>, usize),
) -> Result<String, Failure> {
    let run = |piece| {
        let mut vm = Vm::new(module.clone(), Limits { event, ..limits });
        vm.always_clean(always);
        vm.in_pieces(piece);
        if (always, event) == WAYS[WAYS.len() - 1] {
            take_apart(&mut vm);
        }
        let results = vm.run(0, &[]);
        vm.heap.count();
        results.map(|results| shown(&vm, module, 0, results))
    };
    let result = run(u64::MAX);
    if (always, event) == WAYS[1] {
        assert_eq!(run(40), result, "in pieces");
    }
    result
}

/// Makes the code of all functions, which else happens at the first call of each. Whether it has such a step then.
fn has_step(vm: &mut Vm, op: Do) -> bool {
    let version = &mut vm.world.versions[0];
    for func in 0..version.funcs.len() {
        let start = version.funcs[func].start as usize;
        if version.code[start].get().op == Do::Unready {
            ready(version, &vm.heap, start);
        }
    }
    version.code.iter().any(|step| step.get().op == op)
}

/// Undoes what `ready` joined, so that the last of the `WAYS` compares both.
fn take_apart(vm: &mut Vm) {
    assert!(!has_step(vm, Do::Unready));
    for step in &vm.world.versions[0].code {
        let op = match step.get().op {
            Do::AddRet => Do::AddI,
            Do::AddCall => Do::AddIK,
            Do::LtRet => Do::JumpLtIK,
            Do::EachF => Do::Each,
            op => op,
        };
        step.set(Step { op, ..step.get() });
    }
}

fn shown(vm: &Vm, module: &Checked, func: usize, results: Results) -> String {
    let types = &module.funcs[func].results;
    let all = results
        .iter()
        .zip(types)
        .map(|(&value, &ty)| vm.show(value, ty));
    let all: Vec<_> = all.collect();
    if all.is_empty() {
        "none".into()
    } else {
        all.join(" ")
    }
}

fn one(regs: &[u16], result: u16, code: &[Ins]) -> Result<String, Bug> {
    answer(vec![func(0, Some(result), regs, code)], LIMITS)
}

/// An instruction on two Ints, with the result in register 0.
fn ints(op: Op, x: i64, y: i64, k: i32, result: u16) -> Result<String, Bug> {
    let code = [
        i(Op::IntK, 1, 0, 0, 0),
        i(Op::IntK, 2, 0, 0, 1),
        i(op, 0, 1, 2, k),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let mut m = module(vec![func(0, Some(result), &[result, INT, INT], &code)]);
    m.ints = vec![x, y];
    let mut vm = Vm::new(checked(m), LIMITS);
    first(&mut vm, 0, &[]).map(|value| vm.show(value, result))
}

fn nums(op: Op, x: f64, y: f64, result: u16) -> Result<u64, Bug> {
    let code = [
        i(Op::Num, 1, 0, 0, 0),
        i(Op::Num, 2, 0, 0, 1),
        i(op, 0, 1, 2, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let mut m = module(vec![func(0, Some(result), &[result, NUM, NUM], &code)]);
    m.nums = vec![x, y, 0.0];
    let mut vm = Vm::new(checked(m), LIMITS);
    first(&mut vm, 0, &[])
}

#[test]
fn whole_numbers() {
    let ok = |op, x, y, k| ints(op, x, y, k, INT).unwrap().parse::<i64>().unwrap();
    assert_eq!(ok(Op::AddI, 3, -5, 0), -2);
    assert_eq!(ok(Op::SubI, 3, -5, 0), 8);
    assert_eq!(ok(Op::MulI, 3, -5, 0), -15);
    assert_eq!(ok(Op::AddIK, 3, 0, -7), -4);
    assert_eq!(ok(Op::MulIK, 3, 0, -7), -21);
    for (x, y, div, rem) in [
        (7, 2, 3, 1),
        (-7, 2, -4, 1),
        (7, -2, -4, -1),
        (-7, -2, 3, -1),
        (6, -2, -3, 0),
        (0, 5, 0, 0),
    ] {
        assert_eq!(
            (ok(Op::DivI, x, y, 0), ok(Op::RemI, x, y, 0)),
            (div, rem),
            "{x} {y}"
        );
    }
    assert_eq!(ok(Op::RemI, i64::MIN, -1, 0), 0);
    assert_eq!(ok(Op::RemIK, 9, 0, 7), 2);
    assert_eq!(ok(Op::RemIK, -9, 0, 7), 5);
    assert_eq!(ok(Op::RemIK, 1 << 40, 0, 7), (1 << 40) % 7);
    for (op, x, y, k) in [
        (Op::AddI, i64::MAX, 1, 0),
        (Op::SubI, i64::MIN, 1, 0),
        (Op::MulI, i64::MAX, 2, 0),
        (Op::DivI, i64::MIN, -1, 0),
        (Op::AddIK, i64::MAX, 0, 1),
        (Op::MulIK, i64::MIN, 0, -1),
    ] {
        assert_eq!(ints(op, x, y, k, INT), Err(Bug::Overflow), "{op:?}");
    }
    assert_eq!(ints(Op::DivI, 1, 0, 0, INT), Err(Bug::DivZero));
    assert_eq!(ints(Op::RemI, 1, 0, 0, INT), Err(Bug::DivZero));
}

#[test]
fn comparing() {
    let is = |op, x, y| ints(op, x, y, 0, BOOL).unwrap() == "true";
    for (x, y) in [(1, 2), (2, 1), (2, 2), (-1, 1), (i64::MIN, i64::MAX)] {
        assert_eq!(is(Op::EqI, x, y), x == y);
        assert_eq!(is(Op::LtI, x, y), x < y);
        assert_eq!(is(Op::LeI, x, y), x <= y);
    }
    for (x, y) in [
        (1.0, 2.0),
        (2.0, 1.0),
        (0.0, -0.0),
        (f64::NAN, f64::NAN),
        (f64::NAN, 1.0),
    ] {
        assert_eq!(nums(Op::EqN, x, y, BOOL), Ok(u64::from(x == y)));
        assert_eq!(nums(Op::LtN, x, y, BOOL), Ok(u64::from(x < y)));
        assert_eq!(nums(Op::LeN, x, y, BOOL), Ok(u64::from(x <= y)));
    }
    let not = [
        i(Op::Bool, 1, 0, 0, 1),
        i(Op::Not, 0, 1, 0, 0),
        i(Op::Not, 1, 0, 0, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    assert_eq!(one(&[BOOL, BOOL], BOOL, &not).unwrap(), "true");
}

#[test]
fn decimals() {
    let is = |op, x: f64, y: f64| f64::from_bits(nums(op, x, y, NUM).unwrap());
    assert_eq!(is(Op::AddN, 1.5, 2.0), 3.5);
    assert_eq!(is(Op::SubN, 1.5, 2.0), -0.5);
    assert_eq!(is(Op::MulN, 1.5, 2.0), 3.0);
    assert_eq!(is(Op::DivN, 1.0, 0.0), f64::INFINITY);
    assert_eq!(nums(Op::Floor, -2.5, 0.0, INT), Ok((-3i64).cast_unsigned()));
    let two63 = 9_223_372_036_854_775_808.0;
    assert_eq!(
        nums(Op::Floor, -two63, 0.0, INT),
        Ok(i64::MIN.cast_unsigned())
    );
    for x in [two63, -two63 * 1.5, f64::NAN, f64::INFINITY] {
        assert_eq!(nums(Op::Floor, x, 0.0, INT), Err(Bug::Overflow));
    }
    // 3 * 0.5 = 1.5, then 1.5 * -2.5 + 3
    let code = [
        i(Op::Int, 0, 0, 0, 3),
        i(Op::Num, 1, 0, 0, 0),
        i(Op::ScaleN, 2, 0, 1, 0),
        i(Op::Num, 1, 0, 0, 5),
        i(Op::ToNum, 3, 0, 0, 0),
        i(Op::MulAddN, 2, 1, 3, 0),
        i(Op::Ret, 2, 0, 0, 0),
    ];
    let right = format!("0x{:016x}", (-0.75f64).to_bits());
    assert_eq!(one(&[INT, NUM, NUM, NUM], NUM, &code).unwrap(), right);
    let nan = [i(Op::Num, 0, 0, 0, 1), i(Op::Ret, 0, 0, 0, 0)];
    assert_eq!(one(&[NUM], NUM, &nan).unwrap(), "nan");
}

#[test]
fn jumping() {
    // Each jump skips the instruction that would set register 2, and one that stays doesn't.
    let jumps = |ins: Ins| {
        let code = [
            i(Op::Int, 0, 0, 0, -1),
            i(Op::Int, 1, 0, 0, 5),
            i(Op::Bool, 3, 0, 0, 1),
            Ins { k: 5, ..ins },
            i(Op::Int, 2, 0, 0, 1),
            i(Op::Ret, 2, 0, 0, 0),
        ];
        one(&[INT, INT, INT, BOOL, BOOL], INT, &code).unwrap() == "0"
    };
    assert!(jumps(i(Op::Jump, 0, 0, 0, 0)));
    assert!(jumps(i(Op::JumpIf, 3, 0, 0, 0)) && !jumps(i(Op::JumpIf, 4, 0, 0, 0)));
    assert!(jumps(i(Op::JumpNot, 4, 0, 0, 0)) && !jumps(i(Op::JumpNot, 3, 0, 0, 0)));
    assert!(jumps(i(Op::JumpLtI, 0, 1, 0, 0)) && !jumps(i(Op::JumpLtI, 1, 1, 0, 0)));
    assert!(jumps(i(Op::JumpLeI, 1, 1, 0, 0)) && !jumps(i(Op::JumpLeI, 1, 0, 0, 0)));
    assert!(jumps(i(Op::JumpLtIK, 1, 0, 6, 0)) && !jumps(i(Op::JumpLtIK, 1, 0, 5, 0)));
    assert!(!jumps(i(Op::JumpLtIK, 1, 0, 0, 0)) && jumps(i(Op::JumpLtIK, 0, 0, 200, 0)));
}

#[test]
fn each_step_counts() {
    let run = |code: &[Ins], steps| {
        let limits = Limits { steps, ..LIMITS };
        answer(
            vec![
                func(0, Some(INT), &[INT, INT], code),
                func(0, None, &[], &[i(Op::Ret, 0, 0, 0, 0)]),
            ],
            limits,
        )
    };
    // Goes round 3 times, and the last `Loop` doesn't jump.
    let looped = [
        i(Op::Int, 1, 0, 0, 3),
        i(Op::Loop, 0, 1, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(run(&looped, 3).unwrap(), "3");
    assert_eq!(run(&looped, 2), Err(Bug::Time));
    let back = [
        i(Op::JumpLtIK, 0, 0, 1, 2),
        i(Op::Ret, 0, 0, 0, 0),
        i(Op::AddIK, 0, 0, 0, 1),
        i(Op::Back, 0, 0, 0, 0),
    ];
    assert_eq!(run(&back, 1).unwrap(), "1");
    assert_eq!(run(&back, 0), Err(Bug::Time));
    let call = [i(Op::Call, 1, 0, 0, 1), i(Op::Ret, 0, 0, 0, 0)];
    assert_eq!(run(&call, 1).unwrap(), "0");
    assert_eq!(run(&call, 0), Err(Bug::Time));
    // The step comes before the number.
    let large = [
        i(Op::IntK, 0, 0, 0, 0),
        i(Op::Loop, 0, 1, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(run(&large, 1), Err(Bug::Overflow));
    assert_eq!(run(&large, 0), Err(Bug::Time));
    // Each run has its own steps.
    let mut vm = vm(
        vec![func(0, Some(INT), &[INT, INT], &looped)],
        Limits { steps: 3, ..LIMITS },
        Some(ALL),
    );
    assert_eq!([(); 2].map(|()| first(&mut vm, 0, &[])), [Ok(3); 2]);
}

#[test]
fn calls() {
    // The second call sees nothing of what the first one left in its registers, or in those of its inputs.
    let mut code = Vec::new();
    for add in [100, 0] {
        code.extend((0..12).map(|n| i(Op::Int, 11 + n, 0, 0, add + i32::from(n))));
        code.push(i(Op::Call, 10, 0, 0, 1));
    }
    code.push(i(Op::Ret, 10, 0, 0, 0));
    let mut sum: Vec<Ins> = (1..30).map(|reg| i(Op::AddI, 0, 0, reg, 0)).collect();
    sum.extend((1..30).map(|reg| i(Op::Int, reg, 0, 0, 1000)));
    sum.push(i(Op::Ret, 0, 0, 0, 0));
    let funcs = vec![
        func(0, Some(INT), &[INT; 23], &code),
        func(12, Some(INT), &[INT; 30], &sum),
    ];
    assert_eq!(answer(funcs, LIMITS).unwrap(), "66");

    // The registers before the results stay as they were.
    let funcs = vec![
        func(
            0,
            Some(INT),
            &[INT, INT, INT],
            &[
                i(Op::Int, 0, 0, 0, 7),
                i(Op::Int, 2, 0, 0, 1),
                i(Op::Call, 1, 0, 0, 1),
                i(Op::Ret, 0, 0, 0, 0),
            ],
        ),
        func(
            1,
            None,
            &[INT],
            &[i(Op::Int, 0, 0, 0, 9), i(Op::Ret, 0, 0, 0, 0)],
        ),
    ];
    assert_eq!(answer(funcs, LIMITS).unwrap(), "7");
    let none = vec![func(0, None, &[], &[i(Op::Ret, 0, 0, 0, 0)])];
    assert_eq!(answer(none, LIMITS).unwrap(), "none");
    let stop = vec![func(0, None, &[], &[i(Op::Stop, 0, 0, 0, -3)])];
    assert_eq!(answer(stop, LIMITS), Err(Bug::Stop(-3)));
}

/// Functions with 0 to 8 results that call each other. Each gives back its input, one more, two more, and so on, and a list
/// in the last place.
#[test]
fn several_results() {
    for count in 1..=8u8 {
        let types: Vec<u16> = (1..count).map(|_| INT).chain([INTS]).collect();
        // Registers: the number and the list, then the results of this function, and those of the call with its inputs.
        let mut regs = vec![INT, INTS];
        regs.extend(&types);
        regs.extend(&types);
        regs.extend([INT, INTS]);
        let own = 2;
        let call = own + count;
        let mut gives: Vec<Ins> = (1..count)
            .map(|n| i(Op::AddIK, own + n - 1, 0, 0, i32::from(n)))
            .collect();
        gives.extend([
            i(Op::Push, 1, 0, 0, 0),
            i(Op::Take, own + count - 1, 1, 0, 0),
            i(Op::Ret, own, 0, 0, 0),
        ]);
        // The number is one more, and what comes back goes on as it is.
        let passes = [
            i(Op::AddIK, call + count, 0, 0, 1),
            i(Op::Push, 1, 0, 0, 0),
            i(Op::Take, call + count + 1, 1, 0, 0),
            i(Op::Call, call, 0, 0, 1),
            i(Op::Ret, call, 0, 0, 0),
        ];
        let start = [
            i(Op::Int, call + count, 0, 0, 10),
            i(Op::Call, call, 0, 0, 2),
            i(Op::Ret, call, 0, 0, 0),
        ];
        let make = |inputs, code: &[Ins]| Func {
            results: types.clone(),
            ..func(inputs, None, &regs, code)
        };
        let funcs = vec![make(0, &start), make(2, &gives), make(2, &passes)];
        let mut right: Vec<String> = (1..count).map(|n| (11 + n).to_string()).collect();
        right.push("[10 11]".into());
        assert_eq!(answer(funcs, LIMITS).unwrap(), right.join(" "));
    }
}

#[test]
fn depth() {
    // Calls itself as often as register 0 says.
    let down = func(
        1,
        None,
        &[INT, INT],
        &[
            i(Op::JumpLtIK, 0, 0, 1, 3),
            i(Op::AddIK, 1, 0, 0, -1),
            i(Op::Call, 0, 0, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    );
    let run = |inside, steps, depth| {
        vm(
            vec![down.clone()],
            Limits {
                steps,
                depth,
                ..LIMITS
            },
            None,
        )
        .run(0, &[inside])
        .map(|results| results.len())
        .map_err(|failure| failure.bug)
    };
    assert_eq!(run(4, 100, 5), Ok(0));
    assert_eq!(run(5, 100, 5), Err(Bug::Depth));
    // The step comes before the depth.
    assert_eq!(run(5, 4, 5), Err(Bug::Time));
    assert_eq!(run(0, 100, 1), Ok(0));
    assert_eq!(run(0, 100, 0), Err(Bug::Depth));
}

#[test]
fn fib() {
    let code = [
        i(Op::JumpLtIK, 0, 0, 2, 6),
        i(Op::AddIK, 2, 0, 0, -1),
        i(Op::Call, 1, 0, 0, 0),
        i(Op::AddIK, 3, 0, 0, -2),
        i(Op::Call, 2, 0, 0, 0),
        i(Op::AddI, 0, 1, 2, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let mut vm = vm(vec![func(1, Some(INT), &[INT; 4], &code)], LIMITS, None);
    assert_eq!(first(&mut vm, 0, &[10]), Ok(55));
}

/// `load` joins these pairs. A jump to the second of them must not run the first.
#[test]
fn joined_steps() {
    // Function 1 gives back its input plus 5.
    let plus = [
        i(Op::Int, 1, 0, 0, 5),
        i(Op::AddI, 1, 0, 1, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    let run = |start: i32, steps, ints: [i64; 2]| {
        let code = [
            i(Op::IntK, 2, 0, 0, 0),
            i(Op::Jump, 0, 0, 0, start),
            i(Op::AddIK, 2, 2, 0, 100),
            i(Op::Call, 1, 0, 0, 1),
            i(Op::IntK, 3, 0, 0, 1),
            i(Op::Jump, 0, 0, 0, start + 4),
            i(Op::AddI, 1, 1, 3, 0),
            i(Op::Ret, 1, 0, 0, 0),
        ];
        let mut m = module(vec![
            func(0, Some(INT), &[INT; 4], &code),
            func(1, Some(INT), &[INT, INT], &plus),
        ]);
        m.ints = ints.to_vec();
        let limits = Limits { steps, ..LIMITS };
        first(&mut Vm::new(checked(m), limits), 0, &[])
    };
    assert_eq!(run(2, 1, [1, 1000]), Ok(1106));
    assert_eq!(run(3, 1, [1, 1000]), Ok(6));
    assert_eq!(run(2, 0, [1, 1000]), Err(Bug::Time));
    // Adding comes before the step of the call.
    assert_eq!(run(2, 0, [i64::MAX, 0]), Err(Bug::Overflow));
    assert_eq!(run(2, 1, [1, i64::MAX]), Err(Bug::Overflow));

    // An early return, also of another register than the one it looks at. And going on instead.
    let guard = [
        i(Op::Int, 1, 0, 0, 7),
        i(Op::JumpLtIK, 0, 0, 2, 4),
        i(Op::Int, 1, 0, 0, 8),
        i(Op::Ret, 0, 0, 0, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    let mut vm = plain_vm(vec![func(1, Some(INT), &[INT, INT], &guard)], LIMITS);
    assert_eq!(
        [-1i64, 1, 2].map(|x| first(&mut vm, 0, &[x.cast_unsigned()])),
        [Ok(7), Ok(7), Ok(2)]
    );

    // The item is still there after the loop, and the field is read once more.
    let sum = [
        i(Op::Int, 0, 0, 0, 0),
        i(Op::Int, 4, 0, 0, -1),
        i(Op::Jump, 0, 0, 0, 5),
        i(Op::GetF, 3, 2, 0, 0),
        i(Op::AddI, 0, 0, 3, 0),
        i(Op::Each, 2, 6, 4, 3),
        i(Op::GetF, 3, 2, 0, 0),
        i(Op::AddI, 0, 0, 3, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(pairs(5, &sum, INT).unwrap(), "14");

    // Each of these is really joined, and with nothing in between.
    let joined = |code: &[Ins], op: Do| {
        let mut vm = plain_vm(vec![func(1, Some(INT), &[INT; 4], code)], LIMITS);
        has_step(&mut vm, op)
    };
    let add = i(Op::AddI, 1, 0, 0, 0);
    assert!(joined(&[add, i(Op::Ret, 1, 0, 0, 0)], Do::AddRet));
    assert!(!joined(&[add, i(Op::Ret, 0, 0, 0, 0)], Do::AddRet));
    let more = i(Op::AddIK, 2, 0, 0, 1);
    let call = [more, i(Op::Call, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)];
    assert!(joined(&call, Do::AddCall));
    assert!(joined(&guard, Do::LtRet));
}

#[test]
fn texts() {
    let code = |last: Ins| {
        vec![
            i(Op::Text, 0, 0, 0, 0),
            i(Op::Text, 1, 0, 0, 2),
            i(Op::Join, 2, 0, 1, 0),
            last,
            i(Op::Ret, 3, 0, 0, 0),
        ]
    };
    let run = |last: Ins, result| one(&[TEXT, TEXT, TEXT, result], result, &code(last)).unwrap();
    assert_eq!(
        run(i(Op::Move, 3, 2, 0, 0), TEXT),
        "\"61626ec3a9e282acf09f9880\""
    );
    assert_eq!(run(i(Op::LenT, 3, 2, 0, 0), INT), "6");
    let none = [i(Op::LenT, 0, 1, 0, 0), i(Op::Ret, 0, 0, 0, 0)];
    assert_eq!(one(&[INT, TEXT], INT, &none).unwrap(), "0");
    // The empty text that was never set, and the one from the module.
    assert_eq!(run(i(Op::Join, 3, 3, 0, 0), TEXT), "\"6162\"");
    assert_eq!(run(i(Op::Join, 3, 0, 3, 0), TEXT), "\"6162\"");
    let same = |x, y| {
        let code = [
            i(Op::Text, 0, 0, 0, x),
            i(Op::Text, 1, 0, 0, y),
            i(Op::Join, 0, 0, 1, 0),
            i(Op::Text, 1, 0, 0, 0),
            i(Op::EqT, 2, 0, 1, 0),
            i(Op::Ret, 2, 0, 0, 0),
        ];
        one(&[TEXT, TEXT, BOOL], BOOL, &code).unwrap()
    };
    assert_eq!(same(0, 1), "true");
    assert_eq!(same(0, 0), "false");
    let empty = [
        i(Op::Text, 0, 0, 0, 1),
        i(Op::EqT, 2, 0, 1, 0),
        i(Op::Ret, 2, 0, 0, 0),
    ];
    assert_eq!(one(&[TEXT, TEXT, BOOL], BOOL, &empty).unwrap(), "true");
    let min = [
        i(Op::IntK, 0, 0, 0, 1),
        i(Op::IntT, 1, 0, 0, 0),
        i(Op::LenT, 0, 1, 0, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(one(&[INT, TEXT], INT, &min).unwrap(), "20");
    let short = [
        i(Op::Int, 0, 0, 0, -12),
        i(Op::IntT, 1, 0, 0, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    assert_eq!(one(&[INT, TEXT], TEXT, &short).unwrap(), "\"2d3132\"");
}

/// Puts [1 2 3] in register 0, with register 1 for the numbers.
fn one_two_three() -> Vec<Ins> {
    let mut code = vec![i(Op::NewL, 0, 0, 0, 0)];
    for n in 1..=3 {
        code.extend([i(Op::Int, 1, 0, 0, n), i(Op::Push, 0, 1, 0, 0)]);
    }
    code
}

fn after_123(regs: &[u16], result: u16, more: &[Ins]) -> Result<String, Bug> {
    let mut code = one_two_three();
    let start = code.len() as i32;
    for ins in more {
        code.push(Ins {
            k: if jumps(ins.op) { ins.k + start } else { ins.k },
            ..*ins
        });
    }
    let mut all = vec![INTS, INT];
    all.extend(regs);
    one(&all, result, &code)
}

#[test]
fn lists() {
    let run = |more: &[Ins]| after_123(&[INT, INT], INTS, more);
    assert_eq!(run(&[i(Op::Ret, 0, 0, 0, 0)]).unwrap(), "[1 2 3]");
    assert_eq!(
        run(&[
            i(Op::Int, 2, 0, 0, 1),
            i(Op::RemoveL, 0, 2, 0, 0),
            i(Op::Ret, 0, 0, 0, 0)
        ])
        .unwrap(),
        "[1 3]"
    );
    assert_eq!(
        run(&[
            i(Op::Int, 2, 0, 0, 2),
            i(Op::SetL, 0, 2, 2, 0),
            i(Op::Ret, 0, 0, 0, 0)
        ])
        .unwrap(),
        "[1 2 2]"
    );
    assert_eq!(
        run(&[i(Op::NewL, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)]).unwrap(),
        "[]"
    );
    let get = |at, op| {
        after_123(
            &[INT, INT],
            INT,
            &[
                i(Op::Int, 2, 0, 0, at),
                i(Op::Int, 3, 0, 0, 9),
                i(op, 3, 0, 2, 3),
                i(Op::Ret, 3, 0, 0, 0),
            ],
        )
    };
    assert_eq!(
        (get(0, Op::GetL).unwrap(), get(2, Op::TryL).unwrap()),
        ("1".into(), "3".into())
    );
    assert_eq!(
        (get(3, Op::TryL).unwrap(), get(-1, Op::TryL).unwrap()),
        ("9".into(), "9".into())
    );
    for at in [3, -1] {
        assert_eq!(get(at, Op::GetL), Err(Bug::Range));
        let set = [
            i(Op::Int, 2, 0, 0, at),
            i(Op::SetL, 0, 2, 2, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ];
        assert_eq!(run(&set), Err(Bug::Range));
        let remove = [
            i(Op::Int, 2, 0, 0, at),
            i(Op::RemoveL, 0, 2, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ];
        assert_eq!(run(&remove), Err(Bug::Range));
    }
    // A list that was never set is a good empty one, and nothing done to it stays in the empty list itself.
    for ins in [
        i(Op::GetL, 0, 1, 0, 0),
        i(Op::SetL, 1, 0, 0, 0),
        i(Op::RemoveL, 1, 0, 0, 0),
    ] {
        let code = [ins, i(Op::Ret, 0, 0, 0, 0)];
        assert_eq!(one(&[INT, INTS], INT, &code), Err(Bug::Range));
    }
    let never = [
        i(Op::Push, 0, 1, 0, 0),
        i(Op::LenL, 1, 2, 0, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    assert_eq!(one(&[INTS, INT, INTS], INT, &never).unwrap(), "0");
}

/// `change` runs with [1 2 3] in 0 and its copy in the register that `share` makes. Neither may see the other change.
#[test]
fn every_way_of_sharing_a_list() {
    // Registers: 0 list, 1 number, 2 list, 3 lists, 4 groups, 5 node, 6 maybe, 7 text, 8 another list, 9 more lists,
    // 10 more groups, 11 zero, 12 [0], 13 and 14 a call
    let regs = [
        INTS, LISTS, GROUPS, NODE, MAYBE_INTS, TEXT, INTS, LISTS, GROUPS, INT, INTS, INTS, INTS,
    ];
    let r = |op, a, b, c, k| i(op, a, b, c, k);
    let ways: [&[Ins]; 15] = [
        &[r(Op::Move, 2, 0, 0, 0)],
        // Into a list and out of it
        &[r(Op::Push, 3, 0, 0, 0), r(Op::GetL, 2, 3, 11, 0)],
        &[r(Op::Push, 3, 0, 0, 0), r(Op::TryL, 2, 3, 11, 9)],
        &[
            r(Op::Push, 3, 8, 0, 0),
            r(Op::SetL, 3, 11, 0, 0),
            r(Op::GetL, 2, 3, 11, 0),
        ],
        // Into a map and out of it
        &[r(Op::SetM, 4, 7, 0, 0), r(Op::TryM, 2, 4, 7, 9)],
        // Into a record and out of it
        &[
            r(Op::Move, 2, 0, 0, 0),
            r(Op::New, 5, 2, 0, 0),
            r(Op::GetF, 2, 5, 0, 0),
        ],
        &[
            r(Op::New, 5, 8, 0, 0),
            r(Op::SetF, 5, 0, 0, 0),
            r(Op::GetF, 2, 5, 0, 0),
        ],
        // Into an Opt and out of it
        &[r(Op::Some, 6, 0, 0, 0), r(Op::JumpNil, 2, 6, 0, 9)],
        // A copy of the list around it
        &[
            r(Op::Push, 3, 0, 0, 0),
            r(Op::Move, 9, 3, 0, 0),
            r(Op::Push, 9, 8, 0, 0),
            r(Op::GetL, 2, 9, 11, 0),
        ],
        &[
            r(Op::Push, 3, 0, 0, 0),
            r(Op::Move, 9, 3, 0, 0),
            r(Op::Push, 9, 8, 0, 0),
            r(Op::GetL, 0, 9, 11, 0),
            r(Op::GetL, 2, 3, 11, 0),
        ],
        // A copy of the map around it
        &[
            r(Op::SetM, 4, 7, 0, 0),
            r(Op::Move, 10, 4, 0, 0),
            r(Op::SetM, 10, 7, 8, 0),
            r(Op::TryM, 2, 4, 7, 9),
        ],
        // A call that gives back a copy of its input
        &[
            r(Op::Move, 14, 0, 0, 0),
            r(Op::Call, 13, 0, 0, 1),
            r(Op::Take, 2, 13, 0, 0),
        ],
        // The ways into a list that only version 2 has
        &[r(Op::Insert, 3, 11, 0, 0), r(Op::GetL, 2, 3, 11, 0)],
        &[
            r(Op::Push, 9, 0, 0, 0),
            r(Op::Append, 3, 9, 0, 0),
            r(Op::GetL, 2, 3, 11, 0),
        ],
        // A lent one that is stored
        &[r(Op::Lend, 8, 0, 0, 0), r(Op::Move, 2, 8, 0, 0)],
    ];
    let changes: [(&dyn Fn(u8) -> Ins, &str); 5] = [
        (&|x| r(Op::Push, x, 11, 0, 0), "[1 2 3 0]"),
        (&|x| r(Op::SetL, x, 11, 11, 0), "[0 2 3]"),
        (&|x| r(Op::RemoveL, x, 11, 0, 0), "[2 3]"),
        (&|x| r(Op::Insert, x, 11, 11, 0), "[0 1 2 3]"),
        (&|x| r(Op::Append, x, 12, 0, 0), "[1 2 3 0]"),
    ];
    let same = func(
        1,
        Some(INTS),
        &[INTS, INTS],
        &[i(Op::Move, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
    );
    for (n, way) in ways.iter().enumerate() {
        // Miri is slow, and one change is enough for it.
        for (change, changed) in &changes[..if cfg!(miri) { 1 } else { 5 }] {
            for (x, y) in [(0, 2), (2, 0)] {
                let mut code = one_two_three();
                // The jumps of `TryL`, `TryM` and `JumpNil` aren't taken here.
                code.extend(way.iter().map(|ins| match ins.op {
                    Op::TryL | Op::TryM | Op::JumpNil => Ins { k: 24, ..*ins },
                    _ => *ins,
                }));
                code.push(i(Op::Push, 12, 11, 0, 0));
                code.push(change(x));
                while code.len() < 24 {
                    code.push(i(Op::Int, 1, 0, 0, 0));
                }
                for (shown, right) in [(x, *changed), (y, "[1 2 3]")] {
                    let mut code = code.clone();
                    code.push(i(Op::Ret, shown, 0, 0, 0));
                    let mut all = vec![INTS, INT];
                    all.extend(regs);
                    // `New` takes three fields in a row, so way 5 and 6 need their own places for them.
                    if n == 5 || n == 6 {
                        let from = if n == 5 { 2 } else { 8 };
                        all[from + 1] = GROUPS;
                        all[from + 2] = MAYBE;
                    }
                    let funcs = vec![func(0, Some(INTS), &all, &code), same.clone()];
                    assert_eq!(
                        answer(funcs, LIMITS).unwrap(),
                        right,
                        "way {n}, change of {x}"
                    );
                }
            }
        }
    }
}

/// `Some` and `JumpNil` each have to mark the list, whatever the other did.
#[test]
fn an_opt_shares_its_list() {
    // Changes the list after `Some`, before anything takes it out again.
    let into = [
        i(Op::Some, 2, 0, 0, 0),
        i(Op::Push, 0, 1, 0, 0),
        i(Op::JumpNil, 0, 2, 0, 3),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(after_123(&[MAYBE_INTS], INTS, &into).unwrap(), "[1 2 3]");

    // The app gives a list that nothing marked yet as an Opt, so no `Some` ran.
    let mut make = one_two_three();
    make.push(i(Op::Ret, 0, 0, 0, 0));
    let out = [
        i(Op::JumpNil, 1, 0, 0, 4),
        i(Op::Push, 1, 3, 0, 0),
        i(Op::JumpNil, 2, 0, 0, 4),
        i(Op::Ret, 2, 0, 0, 0),
        i(Op::Stop, 0, 0, 0, 1),
    ];
    for always in [None, Some(ALL), Some(1)] {
        let funcs = vec![
            func(0, Some(INTS), &[INTS, INT], &make),
            func(1, Some(INTS), &[MAYBE_INTS, INTS, INTS, INT], &out),
        ];
        let mut vm = vm(funcs, LIMITS, always);
        let list = vm.run(0, &[]).unwrap()[0];
        let after = vm.run(1, &[list]).unwrap()[0];
        assert_eq!(vm.show(after, INTS), "[1 2 3]");
    }
}

#[test]
fn maps() {
    // Sets the numbers 0 to 29 with their text as key, removes some, then adds one again.
    let build = [
        i(Op::Int, 1, 0, 0, 30),
        i(Op::IntT, 2, 0, 0, 0),
        i(Op::SetM, 3, 2, 0, 0),
        i(Op::Loop, 0, 1, 0, 1),
        i(Op::Move, 4, 3, 0, 0),
        i(Op::Int, 0, 0, 0, 0),
        i(Op::Int, 1, 0, 0, 27),
        i(Op::IntT, 2, 0, 0, 0),
        i(Op::RemoveM, 3, 2, 0, 0),
        i(Op::Loop, 0, 1, 0, 7),
        i(Op::Int, 0, 0, 0, 5),
        i(Op::IntT, 2, 0, 0, 0),
        i(Op::SetM, 3, 2, 0, 0),
        i(Op::Int, 0, 0, 0, 28),
        i(Op::IntT, 2, 0, 0, 0),
        i(Op::SetM, 3, 2, 1, 0),
        i(Op::RemoveM, 3, 5, 0, 0),
    ];
    let run = |more: &[Ins], result| {
        let mut code = build.to_vec();
        code.extend(more.iter().map(|ins| {
            if jumps(ins.op) {
                Ins {
                    k: 17 + ins.k,
                    ..*ins
                }
            } else {
                *ins
            }
        }));
        one(&[INT, INT, TEXT, COUNTS, COUNTS, TEXT], result, &code)
    };
    assert_eq!(
        run(&[i(Op::Ret, 3, 0, 0, 0)], COUNTS).unwrap(),
        "{\"3237\":27 \"3238\":27 \"3239\":29 \"35\":5}"
    );
    let all: Vec<String> = (0..30)
        .map(|n: u32| {
            format!(
                "\"{}\":{n}",
                n.to_string()
                    .bytes()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )
        })
        .collect();
    assert_eq!(
        run(&[i(Op::Ret, 4, 0, 0, 0)], COUNTS).unwrap(),
        format!("{{{}}}", all.join(" "))
    );
    assert_eq!(
        run(&[i(Op::LenM, 0, 3, 0, 0), i(Op::Ret, 0, 0, 0, 0)], INT).unwrap(),
        "4"
    );
    assert_eq!(
        run(&[i(Op::TryM, 0, 3, 2, 1), i(Op::Ret, 0, 0, 0, 0)], INT).unwrap(),
        "27"
    );
    // The key that isn't there leaves the register alone.
    assert_eq!(
        run(&[i(Op::TryM, 0, 3, 5, 1), i(Op::Ret, 0, 0, 0, 0)], INT).unwrap(),
        "28"
    );
    let key = |at| {
        run(
            &[
                i(Op::Int, 0, 0, 0, at),
                i(Op::KeyM, 2, 3, 0, 0),
                i(Op::Ret, 2, 0, 0, 0),
            ],
            TEXT,
        )
    };
    assert_eq!(key(3).unwrap(), "\"35\"");
    assert_eq!((key(4), key(-1)), (Err(Bug::Range), Err(Bug::Range)));

    let flags = [
        i(Op::Bool, 0, 0, 0, 1),
        i(Op::Int, 1, 0, 0, 4),
        i(Op::SetM, 2, 0, 1, 0),
        i(Op::SetM, 2, 3, 1, 0),
        i(Op::SetM, 2, 0, 4, 0),
        i(Op::Ret, 2, 0, 0, 0),
    ];
    assert_eq!(
        one(&[BOOL, INT, FLAGS, BOOL, INT], FLAGS, &flags).unwrap(),
        "{true:0 false:4}"
    );
    let new = [
        i(Op::SetM, 0, 1, 2, 0),
        i(Op::NewM, 0, 0, 0, 0),
        i(Op::RemoveM, 0, 1, 0, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(one(&[COUNTS, TEXT, INT], COUNTS, &new).unwrap(), "{}");
}

#[test]
fn records() {
    // Registers: 0 and 1 are the fields, 2 and 3 pairs, 4 a second Int
    let regs = [INT, NUM, PAIR, PAIR, INT, BOOL];
    let start = [
        i(Op::Int, 0, 0, 0, 7),
        i(Op::Num, 1, 0, 0, 0),
        i(Op::New, 2, 0, 0, 0),
    ];
    let run = |more: &[Ins], result| one(&regs, result, &[&start[..], more].concat());
    assert_eq!(
        run(&[i(Op::Ret, 2, 0, 0, 0)], PAIR).unwrap(),
        "(7 0x3fe0000000000000)"
    );
    // Two names for one row, unlike a list.
    let two = [
        i(Op::Move, 3, 2, 0, 0),
        i(Op::SetF, 3, 4, 0, 0),
        i(Op::GetF, 0, 2, 0, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(run(&two, INT).unwrap(), "0");
    let eq = |second: Ins| {
        run(
            &[second, i(Op::EqR, 5, 2, 3, 0), i(Op::Ret, 5, 0, 0, 0)],
            BOOL,
        )
        .unwrap()
    };
    assert_eq!(
        (eq(i(Op::Move, 3, 2, 0, 0)), eq(i(Op::New, 3, 0, 0, 0))),
        ("true".into(), "false".into())
    );
    // The zero row can be read but not written.
    assert_eq!(
        run(&[i(Op::Ret, 3, 0, 0, 0)], PAIR).unwrap(),
        "(0 0x0000000000000000)"
    );
    assert_eq!(
        run(&[i(Op::GetF, 0, 3, 0, 0), i(Op::Ret, 0, 0, 0, 0)], INT).unwrap(),
        "0"
    );
    assert_eq!(
        run(&[i(Op::SetF, 3, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)], INT),
        Err(Bug::NoRecord)
    );
    // A node that holds itself.
    let node = [
        i(Op::New, 3, 0, 0, 0),
        i(Op::Some, 2, 3, 0, 0),
        i(Op::SetF, 3, 2, 0, 2),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    let shown = "([] {} ([] {} ([] {} ([] {} (..)))))";
    assert_eq!(
        one(&[INTS, GROUPS, MAYBE, NODE], NODE, &node).unwrap(),
        shown
    );
}

#[test]
fn nil() {
    // A zero value isn't nil once it's in an Opt.
    for (value, maybe, zero) in [
        (INTS, MAYBE_INTS, "[]"),
        (TEXT, MAYBE_TEXT, "\"\""),
        (NODE, MAYBE, "([] {} nil)"),
    ] {
        let some = [
            i(Op::Some, 0, 1, 0, 0),
            i(Op::JumpNil, 1, 0, 0, 3),
            i(Op::Ret, 0, 0, 0, 0),
            i(Op::Stop, 0, 0, 0, 1),
        ];
        assert_eq!(one(&[maybe, value], maybe, &some).unwrap(), zero);
        let back = [
            i(Op::Some, 0, 1, 0, 0),
            i(Op::JumpNil, 1, 0, 0, 3),
            i(Op::Ret, 1, 0, 0, 0),
            i(Op::Stop, 0, 0, 0, 1),
        ];
        assert_eq!(one(&[maybe, value], value, &back).unwrap(), zero);
        let nil = [
            i(Op::Some, 0, 1, 0, 0),
            i(Op::Nil, 0, 0, 0, 0),
            i(Op::JumpNil, 1, 0, 0, 4),
            i(Op::Stop, 0, 0, 0, 1),
            i(Op::Ret, 0, 0, 0, 0),
        ];
        assert_eq!(one(&[maybe, value], maybe, &nil).unwrap(), "nil");
    }
}

#[test]
fn a_long_chain_of_records() {
    // A chain of nodes, which cleanup has to follow to its end. The second number is the depth that comes back.
    let long = if cfg!(miri) { 100 } else { 200_000 };
    let code = [
        i(Op::New, 3, 0, 0, 0),
        i(Op::Some, 2, 3, 0, 0),
        i(Op::Loop, 4, 5, 0, 0),
        i(Op::Int, 4, 0, 0, 0),
        i(Op::JumpNil, 3, 2, 0, 8),
        i(Op::GetF, 2, 3, 0, 2),
        i(Op::AddIK, 4, 4, 0, 1),
        i(Op::Back, 0, 0, 0, 4),
        i(Op::Ret, 4, 0, 0, 0),
    ];
    let mut whole = code.to_vec();
    whole.insert(0, i(Op::Int, 5, 0, 0, long));
    for ins in &mut whole[1..] {
        if matches!(ins.op, Op::Loop | Op::JumpNil | Op::Back) {
            ins.k += 1;
        }
    }
    let limits = Limits {
        steps: 1 << 30,
        depth: 1,
        copies: u64::MAX,
        bytes: 1 << 30,
        event: EVENT,
    };
    let mut vm = vm(
        vec![func(
            0,
            Some(INT),
            &[INTS, GROUPS, MAYBE, NODE, INT, INT],
            &whole,
        )],
        limits,
        None,
    );
    vm.heap.clean_at(usize::from(!cfg!(miri)) << 20);
    assert_eq!(first(&mut vm, 0, &[]), Ok(long as u64));
}

#[test]
fn lists_deep_in_lists() {
    // A type of lists in lists in lists.
    let deep = if cfg!(miri) { 100 } else { 60_000u16 };
    let mut m = Module {
        types: vec![Type::Int],
        ..Module::default()
    };
    m.types.extend((0..deep).map(Type::List));
    // Each function puts its input into one more list, because one has too few registers for all types.
    for ty in 1..deep {
        let last = ty + 1 == deep;
        let code = [
            i(Op::Push, 1, 0, 0, 0),
            i(Op::Take, 3, 1, 0, 0),
            i(Op::Call, 2, 0, 0, i32::from(ty)),
            i(Op::Ret, 2, 0, 0, 0),
        ];
        let code = if last {
            vec![code[0], i(Op::Ret, 1, 0, 0, 0)]
        } else {
            code.to_vec()
        };
        m.funcs
            .push(func(1, Some(deep), &[ty, ty + 1, deep, ty + 1], &code));
    }
    let limits = Limits {
        steps: 1 << 30,
        depth: u32::from(deep),
        copies: u64::MAX,
        bytes: 1 << 30,
        // Each cleanup goes through all running functions, so this one has room for more than 16 lists.
        event: 256 << 10,
    };
    let mut vm = Vm::new(checked(m), limits);
    let value = vm.run(0, &[0]).unwrap()[0];
    let deep = usize::from(deep);
    let right = "[".repeat(deep) + &"]".repeat(deep);
    assert!(vm.show(value, deep as u16) == right);
    assert_eq!(vm.run(deep - 2, &[0]).map(|results| results.len()), Ok(1));
}

#[test]
fn memory_runs_out() {
    let limits = Limits {
        bytes: if cfg!(miri) { 1_500 } else { 20_000 },
        ..LIMITS
    };
    // Each of these makes more until there is no room, and the same VM still works after it.
    let grows: [(&[u16], Vec<Ins>); 5] = [
        (&[INTS, INT], vec![i(Op::Push, 0, 1, 0, 0)]),
        (
            &[TEXT, TEXT],
            vec![
                i(Op::Text, 1, 0, 0, 0),
                i(Op::Join, 0, 0, 1, 0),
                i(Op::Join, 0, 0, 0, 0),
            ],
        ),
        (
            &[COUNTS, INT, TEXT],
            vec![
                i(Op::AddIK, 1, 1, 0, 1),
                i(Op::IntT, 2, 1, 0, 0),
                i(Op::SetM, 0, 2, 1, 0),
            ],
        ),
        (
            &[INTS, GROUPS, MAYBE, NODE],
            vec![i(Op::New, 3, 0, 0, 0), i(Op::Some, 2, 3, 0, 0)],
        ),
        (
            &[LISTS, INTS, INT],
            vec![
                i(Op::NewL, 1, 0, 0, 0),
                i(Op::Push, 1, 2, 0, 0),
                i(Op::Push, 0, 1, 0, 0),
            ],
        ),
    ];
    for (regs, mut body) in grows {
        body.push(i(Op::Back, 0, 0, 0, 0));
        let few = one_two_three()
            .into_iter()
            .chain([i(Op::Ret, 0, 0, 0, 0)])
            .collect::<Vec<_>>();
        for &(always, event) in ways() {
            let funcs = vec![
                func(0, None, regs, &body),
                func(0, Some(INTS), &[INTS, INT], &few),
            ];
            let mut vm = vm(funcs, Limits { event, ..limits }, always);
            for _ in 0..2 {
                assert_eq!(first(&mut vm, 0, &[]), Err(Bug::Memory));
                // What the event had can come on top. Blocks that last are up to twice as large.
                assert!(vm.heap.count() <= limits.bytes + 2 * event);
            }
            vm.heap.clean_at(0);
            let value = vm.run(1, &[]).unwrap()[0];
            assert_eq!(vm.show(value, INTS), "[1 2 3]");
        }
    }
    let push = [i(Op::Push, 0, 1, 0, 0), i(Op::Ret, 0, 0, 0, 0)];
    let none = Limits {
        bytes: 0,
        event: 0,
        ..LIMITS
    };
    let mut vm = vm(vec![func(0, Some(INTS), &[INTS, INT], &push)], none, None);
    assert_eq!(first(&mut vm, 0, &[]), Err(Bug::Memory));
}

#[test]
fn garbage_does_not_count() {
    // Makes far more than the limit, but keeps almost nothing.
    let code = [
        i(Op::Int, 1, 0, 0, if cfg!(miri) { 300 } else { 50_000 }),
        i(Op::IntT, 2, 0, 0, 0),
        i(Op::NewL, 3, 0, 0, 0),
        i(Op::Push, 3, 2, 0, 0),
        i(Op::SetM, 4, 0, 0, 0),
        i(Op::RemoveM, 4, 0, 0, 0),
        i(Op::Num, 6, 0, 0, 0),
        i(Op::Move, 5, 0, 0, 0),
        i(Op::New, 7, 5, 0, 0),
        i(Op::Loop, 0, 1, 0, 1),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    let regs = [INT, INT, TEXT, TEXTS, 18, INT, NUM, PAIR];
    let mut m = module(vec![func(0, Some(TEXTS), &regs, &code)]);
    m.types.push(Type::Map(INT, INT));
    let limits = Limits {
        bytes: if cfg!(miri) { 10_000 } else { 100_000 },
        ..LIMITS
    };
    let mut vm = Vm::new(checked(m), limits);
    let value = vm.run(0, &[]).unwrap()[0];
    let last = if cfg!(miri) { "323939" } else { "3439393939" };
    assert_eq!(vm.show(value, TEXTS), format!("[\"{last}\"]"));
    vm.heap.count();
}

#[test]
fn values_from_an_earlier_run() {
    let make = one_two_three()
        .into_iter()
        .chain([i(Op::Ret, 0, 0, 0, 0)])
        .collect::<Vec<_>>();
    let more = [
        i(Op::Move, 1, 0, 0, 0),
        i(Op::Push, 1, 2, 0, 0),
        i(Op::Move, 4, 1, 0, 0),
        i(Op::Call, 3, 0, 0, 2),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    // Calls to clean up, with the list of the caller still in use.
    let keep = [i(Op::Move, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)];
    let funcs = vec![
        func(0, Some(INTS), &[INTS, INT], &make),
        func(1, Some(INTS), &[INTS2, INTS, INT, INTS, INTS], &more),
        func(1, Some(INTS), &[INTS, INTS], &keep),
        func(1, None, &[TEXTS], &[i(Op::Ret, 0, 0, 0, 0)]),
    ];
    let mut vm = vm(funcs, LIMITS, Some(ALL));
    let first = vm.run(0, &[]).unwrap()[0];
    assert_eq!(vm.show(first, INTS), "[1 2 3]");
    let second = vm.run(1, &[first]).unwrap()[0];
    assert_eq!(vm.show(second, INTS), "[1 2 3 0]");
    let third = vm.run(1, &[second]).unwrap()[0];
    assert_eq!(vm.show(third, INTS), "[1 2 3 0 0]");
    // The event of the first one is over.
    assert_eq!(vm.show(first, INTS), "[]");
    let wrong = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.run(3, &[third])));
    assert!(wrong.is_err(), "a list of numbers isn't a list of texts");
}

/// The simplest way to run lists, maps and records: every copy is a real one.
mod plain {
    use super::*;

    #[derive(Clone, PartialEq)]
    pub enum Value {
        Int(i64),
        Text(String),
        List(Vec<Value>),
        Map(Vec<(Value, Value)>),
        Node(usize),
        Opt(Option<Box<Value>>),
    }

    pub fn zero(ty: u16) -> Value {
        match ty {
            INT => Value::Int(0),
            TEXT => Value::Text(String::new()),
            INTS | LISTS | NODES => Value::List(Vec::new()),
            GROUPS | NESTED => Value::Map(Vec::new()),
            NODE => Value::Node(0),
            MAYBE | MAYBE_INTS => Value::Opt(None),
            _ => unreachable!(),
        }
    }

    pub fn show(value: &Value, rows: &[[Value; 3]], depth: u32) -> String {
        let all = |values: &[Value], depth| {
            values
                .iter()
                .map(|v| show(v, rows, depth))
                .collect::<Vec<_>>()
                .join(" ")
        };
        match value {
            Value::Int(n) => n.to_string(),
            Value::Text(text) => format!(
                "\"{}\"",
                text.bytes().map(|b| format!("{b:02x}")).collect::<String>()
            ),
            Value::List(items) => format!("[{}]", all(items, depth)),
            Value::Map(items) => {
                let items = items
                    .iter()
                    .map(|(k, v)| format!("{}:{}", show(k, rows, depth), show(v, rows, depth)));
                format!("{{{}}}", items.collect::<Vec<_>>().join(" "))
            }
            Value::Node(_) if depth == 4 => "(..)".into(),
            Value::Node(row) => format!("({})", all(&rows[*row], depth + 1)),
            Value::Opt(None) => "nil".into(),
            Value::Opt(Some(value)) => show(value, rows, depth),
        }
    }

    pub fn run(code: &[Ins], regs: &mut [Value], rows: &mut Vec<[Value; 3]>) -> Result<(), Bug> {
        let mut skip = 0;
        for (at, ins) in code.iter().enumerate() {
            if at < skip {
                continue;
            }
            let (a, b, c) = (
                usize::from(ins.a),
                regs[usize::from(ins.b)].clone(),
                regs[usize::from(ins.c)].clone(),
            );
            let place = |v: &Value| {
                if let Value::Int(n) = v {
                    *n as usize
                } else {
                    unreachable!()
                }
            };
            match (ins.op, b) {
                (Op::Int, _) => regs[a] = Value::Int(i64::from(ins.k)),
                (Op::Move, b) => regs[a] = b,
                (Op::IntT, Value::Int(n)) => regs[a] = Value::Text(n.to_string()),
                (Op::NewL, _) => regs[a] = Value::List(Vec::new()),
                (Op::NewM, _) => regs[a] = Value::Map(Vec::new()),
                (Op::Some, b) => regs[a] = Value::Opt(Some(Box::new(b))),
                (Op::Nil, _) => regs[a] = Value::Opt(None),
                (Op::JumpNil, Value::Opt(b)) => match b {
                    Some(value) => regs[a] = *value,
                    None => skip = ins.k as usize,
                },
                (Op::TryL, Value::List(items)) => match items.get(place(&c)) {
                    Some(value) => regs[a] = value.clone(),
                    None => skip = ins.k as usize,
                },
                (Op::TryM, Value::Map(items)) => match items.iter().find(|(k, _)| *k == c) {
                    Some((_, value)) => regs[a] = value.clone(),
                    None => skip = ins.k as usize,
                },
                (Op::New, _) => {
                    let first = usize::from(ins.b);
                    rows.push([
                        regs[first].clone(),
                        regs[first + 1].clone(),
                        regs[first + 2].clone(),
                    ]);
                    regs[a] = Value::Node(rows.len() - 1);
                }
                (Op::GetF, Value::Node(row)) => regs[a] = rows[row][ins.k as usize].clone(),
                (op, b) => match (op, &mut regs[a]) {
                    (Op::SetF, Value::Node(0)) => return Err(Bug::NoRecord),
                    (Op::SetF, Value::Node(row)) => rows[*row][ins.k as usize] = b,
                    (Op::Push, Value::List(items)) => items.push(b),
                    (Op::Insert, Value::List(items)) => {
                        let at = place(&b);
                        if at > items.len() {
                            return Err(Bug::Range);
                        }
                        items.insert(at, c);
                    }
                    (Op::Append, Value::List(items)) => {
                        // A few turns of a loop may double a list again and again.
                        let Value::List(more) = b else { unreachable!() };
                        items.extend(more);
                    }
                    (Op::SetL, Value::List(items)) => {
                        *items.get_mut(place(&b)).ok_or(Bug::Range)? = c
                    }
                    (Op::RemoveL, Value::List(items)) if place(&b) < items.len() => {
                        drop(items.remove(place(&b)))
                    }
                    (Op::RemoveL, _) => return Err(Bug::Range),
                    (Op::SetM, Value::Map(items)) => {
                        match items.iter_mut().find(|(k, _)| *k == b) {
                            Some((_, value)) => *value = c,
                            None => items.push((b, c)),
                        }
                    }
                    (Op::RemoveM, Value::Map(items)) => items.retain(|(k, _)| *k != b),
                    _ => unreachable!(),
                },
            }
        }
        Ok(())
    }
}

/// Random programs that share and change lists, maps and records, against copies that are never shared.
#[test]
fn random_programs() {
    // Two registers of each type. The first three are the fields of a node.
    const REGS: [u16; 20] = [
        INTS, GROUPS, MAYBE, INTS, GROUPS, MAYBE, INT, INT, TEXT, TEXT, LISTS, LISTS, NODE, NODE,
        MAYBE_INTS, MAYBE_INTS, NESTED, NESTED, NODES, NODES,
    ];
    let mut seed = 99u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed >> 20) % n as u64) as usize
    };
    let mut good = 0;
    let programs = if cfg!(miri) { 12 } else { 5_000 };
    for _ in 0..programs {
        let mut code = Vec::new();
        let len = 10 + below(50);
        while code.len() < len {
            let mut reg = |tys: &[u16]| loop {
                let reg = below(REGS.len());
                if tys.contains(&REGS[reg]) {
                    return reg as u8;
                }
            };
            let lists = [INTS, LISTS, NODES];
            let item = |list: u8| match REGS[usize::from(list)] {
                INTS => [INT],
                LISTS => [INTS],
                _ => [NODE],
            };
            let maps = [GROUPS, NESTED];
            let entry = |map: u8| {
                if REGS[usize::from(map)] == GROUPS {
                    ([TEXT], [INTS])
                } else {
                    ([INT], [LISTS])
                }
            };
            let any = reg(&REGS);
            let same = reg(&[REGS[usize::from(any)]]);
            let (list, map, node) = (reg(&lists), reg(&maps), reg(&[NODE]));
            let (thing, number) = (reg(&item(list)), reg(&[INT]));
            let (key, value) = (reg(&entry(map).0), reg(&entry(map).1));
            let other = reg(&[REGS[usize::from(list)]]);
            let maybe = reg(&[MAYBE, MAYBE_INTS]);
            let inner = reg(if REGS[usize::from(maybe)] == MAYBE {
                &[NODE]
            } else {
                &[INTS]
            });
            let text = reg(&[TEXT]);
            let next = code.len() as i32 + 1;
            // A jump may skip a few, but never past the end.
            let to = (next + below(4) as i32).min(len as i32);
            let field = below(3);
            let mut reg = |ty: u16| loop {
                let reg = below(REGS.len());
                if REGS[reg] == ty {
                    return reg as u8;
                }
            };
            let part = reg([INTS, GROUPS, MAYBE][field]);
            code.push(match below(29) {
                0..3 => i(Op::Int, number, 0, 0, below(4) as i32),
                3..5 => i(Op::Move, any, same, 0, 0),
                5 => i(Op::IntT, text, number, 0, 0),
                6 => i(Op::NewL, list, 0, 0, 0),
                7 => i(Op::NewM, map, 0, 0, 0),
                8 => i(Op::Some, maybe, inner, 0, 0),
                9 => i(Op::Nil, maybe, 0, 0, 0),
                10 => i(Op::JumpNil, inner, maybe, 0, to),
                11..13 => i(Op::TryL, thing, list, number, to),
                13..15 => i(Op::TryM, value, map, key, to),
                15 => i(Op::New, node, 3 * below(2) as u8, 0, 0),
                16 => i(Op::GetF, part, node, 0, field as i32),
                17 => i(Op::SetF, node, part, 0, field as i32),
                18..22 => i(Op::Push, list, thing, 0, 0),
                22 if below(3) == 0 => i(Op::SetL, list, number, thing, 0),
                23 if below(3) == 0 => i(Op::RemoveL, list, number, 0, 0),
                24 => i(Op::RemoveM, map, key, 0, 0),
                25 if below(3) == 0 => i(Op::Insert, list, number, thing, 0),
                26 if other != list => i(Op::Append, list, other, 0, 0),
                _ => i(Op::SetM, map, key, value, 0),
            });
        }
        // Everything runs three times over, so that cleanup gets its chances.
        let mut regs: Vec<_> = REGS.iter().map(|&ty| plain::zero(ty)).collect();
        let mut rows = vec![[plain::zero(INTS), plain::zero(GROUPS), plain::zero(MAYBE)]];
        let right = (0..3).try_for_each(|_| plain::run(&code, &mut regs, &mut rows));
        good += u32::from(right.is_ok());
        let mut types = REGS.to_vec();
        types.extend([INT, INT]);
        let shown = below(REGS.len());
        code.push(i(Op::Int, 21, 0, 0, 3));
        code.push(i(Op::Loop, 20, 21, 0, 0));
        code.push(i(Op::Ret, shown as u8, 0, 0, 0));
        let ours = answer(vec![func(0, Some(REGS[shown]), &types, &code)], LIMITS);
        let right = right.map(|()| plain::show(&regs[shown], &rows, 0));
        assert_eq!(ours, right, "{code:#?}");
    }
    assert!(
        good * 5 > programs,
        "only {good} of {programs} programs had no bug"
    );
}

/// Random modules, which all have to do the same however cleanup runs. In parts, because each test runs by itself.
#[test]
fn random_modules_1() {
    random_modules(0);
}

#[test]
fn random_modules_2() {
    random_modules(1);
}

#[test]
fn random_modules_3() {
    random_modules(2);
}

#[test]
fn random_modules_4() {
    random_modules(3);
}

fn random_modules(part: u64) {
    let limits = Limits {
        steps: 10_000,
        bytes: 64 << 20,
        ..LIMITS
    };
    let mut ended = 0;
    let modules = if cfg!(miri) { 3 } else { 750 };
    for seed in part * modules..(part + 1) * modules {
        let module = check(drip_fuzz::random_module(seed)).expect("a good module");
        let result = run_way(&module, limits, WAYS[0]);
        for way in &ways()[1..] {
            let other = run_way(&module, limits, *way);
            assert_eq!(other, result, "seed {seed}, {way:?}");
        }
        ended += u64::from(result.is_ok());
    }
    assert!(ended * 2 > modules, "only {ended} ended without a bug");
}

#[test]
fn slots_keep_values_between_runs() {
    // Makes ["1" .. "n"], and a node that holds a map with a list. Much more than one event may take.
    let texts = [
        i(Op::AddIK, 1, 1, 0, 1),
        i(Op::IntT, 2, 1, 0, 0),
        i(Op::Push, 3, 2, 0, 0),
        i(Op::Loop, 4, 0, 0, 0),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    let mut node = one_two_three();
    node.extend([
        i(Op::Text, 2, 0, 0, 0),
        i(Op::SetM, 4, 2, 0, 0),
        i(Op::New, 6, 3, 0, 0),
        i(Op::Ret, 6, 0, 0, 0),
    ]);
    let change = [
        i(Op::Move, 1, 0, 0, 0),
        i(Op::IntT, 2, 3, 0, 0),
        i(Op::Push, 1, 2, 0, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    let funcs = vec![
        func(1, Some(TEXTS), &[INT, INT, TEXT, TEXTS, INT], &texts),
        func(
            0,
            Some(NODE),
            &[INTS, INT, TEXT, INTS, GROUPS, MAYBE, NODE],
            &node,
        ),
        func(1, Some(TEXTS), &[TEXTS, TEXTS, TEXT, INT], &change),
    ];
    let module = checked(module(funcs));
    for &(always, event) in ways() {
        let mut vm = Vm::new(module.clone(), Limits { event, ..LIMITS });
        vm.always_clean(always);
        let (a, b, c) = (
            vm.add_slot(TEXTS),
            vm.add_slot(NODE),
            vm.add_slot(MAYBE_TEXT),
        );
        assert_eq!((vm.show(vm.slot(a), TEXTS), vm.slot(c)), ("[]".into(), 0));
        let value = vm.run(0, &[3]).unwrap()[0];
        vm.set_slot(a, value).unwrap();
        let value = vm.run(1, &[]).unwrap()[0];
        vm.set_slot(b, value).unwrap();
        // Many runs whose results nobody keeps.
        for n in 0..if cfg!(miri) { 2 } else { 200 } {
            vm.run(0, &[n]).unwrap();
            vm.run(1, &[]).unwrap();
            vm.heap.count();
        }
        assert_eq!(
            vm.show(vm.slot(b), NODE),
            "([1 2 3] {\"6162\":[1 2 3]} nil)".replace("[1 2 3] {", "[] {")
        );
        // What was in the slot doesn't change with a list made from it.
        let value = vm.run(2, &[vm.slot(a)]).unwrap()[0];
        assert_eq!(vm.show(value, TEXTS), "[\"31\" \"32\" \"33\" \"30\"]");
        assert_eq!(vm.show(vm.slot(a), TEXTS), "[\"31\" \"32\" \"33\"]");
        vm.set_slot(a, value).unwrap();
        vm.run(1, &[]).unwrap();
        assert_eq!(vm.show(vm.slot(a), TEXTS), "[\"31\" \"32\" \"33\" \"30\"]");
        vm.set_slot(a, 0).unwrap();
        assert_eq!(vm.show(vm.slot(a), TEXTS), "[]");
        let text = vm.slot(b);
        let wrong =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.set_slot(a, text + 1000)));
        assert!(wrong.is_err());
    }
}

/// Copying out stops at the limit, and then the slot keeps its value.
#[test]
fn a_slot_without_memory() {
    let mut code = one_two_three();
    code.extend([
        i(Op::Push, 2, 0, 0, 0),
        i(Op::Push, 2, 0, 0, 0),
        i(Op::Ret, 2, 0, 0, 0),
    ]);
    let other = [
        i(Op::Int, 0, 0, 0, 9),
        i(Op::Push, 1, 0, 0, 0),
        i(Op::Push, 2, 1, 0, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let funcs = vec![
        func(0, Some(LISTS), &[INTS, INT, LISTS], &code),
        func(0, None, &[INT, INTS, LISTS], &other),
    ];
    let module = checked(module(funcs));
    // Each limit ends the copying at another place. With another number of places for the event, the tables grow at another moment.
    let small = if cfg!(miri) { EVENT } else { 8 << 10 };
    let events = (small..=EVENT).step_by(1 << 10);
    let limits = events.flat_map(|event| {
        let all = (0..1000).step_by(if cfg!(miri) { 100 } else { 8 });
        all.map(move |bytes| (event, bytes))
    });
    for (event, bytes) in limits {
        let limits = Limits {
            bytes,
            event,
            ..LIMITS
        };
        let mut vm = Vm::new(module.clone(), limits);
        let slot = vm.add_slot(LISTS);
        let mut right = "[]";
        for _ in 0..3 {
            let value = vm.run(0, &[]).unwrap()[0];
            assert_eq!(vm.show(value, LISTS), "[[1 2 3] [1 2 3]]");
            if vm.set_slot(slot, value).is_ok() {
                right = "[[1 2 3] [1 2 3]]";
            }
            assert_eq!(vm.show(vm.slot(slot), LISTS), right);
            assert!(vm.heap.count() <= bytes);
        }
        let kept = vm.show(vm.slot(slot), LISTS);
        // What comes next takes the places of the event, and cleans up.
        vm.heap.clean_at(0);
        let again = vm.run(0, &[]).unwrap()[0];
        assert_eq!(vm.show(again, LISTS), "[[1 2 3] [1 2 3]]");
        vm.run(1, &[]).unwrap();
        assert_eq!(vm.show(vm.slot(slot), LISTS), kept);
        assert!(vm.heap.count() <= bytes);
    }
}

/// A list of the same list twice, in a list twice, and so on. Copied out one by one it would never end.
#[test]
fn what_is_shared_is_copied_out_once() {
    let deep: u16 = 40;
    let mut m = Module {
        types: vec![Type::Int],
        ..Module::default()
    };
    m.types.extend((0..deep).map(Type::List));
    let regs: Vec<u16> = (0..=deep).collect();
    let mut code = vec![i(Op::Push, 1, 0, 0, 0)];
    for reg in 2..=deep as u8 {
        code.extend([i(Op::Push, reg, reg - 1, 0, 0); 2]);
    }
    code.push(i(Op::Ret, deep as u8, 0, 0, 0));
    m.funcs = vec![func(0, Some(deep), &regs, &code)];
    let limits = Limits {
        event: 1 << 20,
        ..LIMITS
    };
    let mut vm = Vm::new(checked(m), limits);
    let slot = vm.add_slot(deep);
    let value = vm.run(0, &[]).unwrap()[0];
    vm.set_slot(slot, value).unwrap();
    assert!(vm.heap.count() < 20_000);

    // A list of one text of 20 characters, 200 times.
    let code = [
        i(Op::Int, 1, 0, 0, 200),
        i(Op::IntK, 2, 0, 0, 1),
        i(Op::IntT, 3, 2, 0, 0),
        i(Op::Push, 4, 3, 0, 0),
        i(Op::Loop, 0, 1, 0, 3),
        i(Op::Ret, 4, 0, 0, 0),
    ];
    let funcs = vec![func(0, Some(TEXTS), &[INT, INT, INT, TEXT, TEXTS], &code)];
    let mut vm = Vm::new(checked(module(funcs)), limits);
    let slot = vm.add_slot(TEXTS);
    let value = vm.run(0, &[]).unwrap()[0];
    vm.set_slot(slot, value).unwrap();
    assert!(vm.heap.count() < 3_000);
}

/// The functions of `random_changes`. Each takes a list and a number, and all but the last give back the changed list.
fn changes() -> Vec<Func> {
    // An input can't be changed, so each moves it to a register of its own first.
    // Takes items out and puts them back at the end, while cleanup may have read only a part of the list.
    let turn = |list, item| {
        let code = [
            i(Op::Move, 6, 0, 0, 0),
            i(Op::LenL, 4, 6, 0, 0),
            i(Op::MulIK, 3, 5, 0, 7),
            i(Op::RemI, 3, 3, 4, 0),
            i(Op::GetL, 2, 6, 3, 0),
            i(Op::RemoveL, 6, 3, 0, 0),
            i(Op::Push, 6, 2, 0, 0),
            i(Op::Loop, 5, 1, 0, 1),
            i(Op::Ret, 6, 0, 0, 0),
        ];
        func(
            2,
            Some(list),
            &[list, INT, item, INT, INT, INT, list],
            &code,
        )
    };
    let remove = |list| {
        let code = [
            i(Op::Move, 3, 0, 0, 0),
            i(Op::LenL, 2, 3, 0, 0),
            i(Op::RemI, 2, 1, 2, 0),
            i(Op::RemoveL, 3, 2, 0, 0),
            i(Op::Ret, 3, 0, 0, 0),
        ];
        func(2, Some(list), &[list, INT, INT, list], &code)
    };
    let add_text = [
        i(Op::Move, 3, 0, 0, 0),
        i(Op::IntT, 2, 1, 0, 0),
        i(Op::Push, 3, 2, 0, 0),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    // A new node, that leads to one of the others.
    let add_node = [
        i(Op::Move, 7, 0, 0, 0),
        i(Op::Push, 2, 1, 0, 0),
        i(Op::LenL, 6, 7, 0, 0),
        i(Op::JumpLtIK, 6, 0, 1, 7),
        i(Op::RemI, 6, 1, 6, 0),
        i(Op::GetL, 5, 7, 6, 0),
        i(Op::Some, 4, 5, 0, 0),
        i(Op::New, 5, 2, 0, 0),
        i(Op::Push, 7, 5, 0, 0),
        i(Op::Ret, 7, 0, 0, 0),
    ];
    // What one node leads to is what another one leads to from now on. So something can move from where cleanup hasn't
    // been to where it has.
    let link = [
        i(Op::LenL, 2, 0, 0, 0),
        i(Op::MulIK, 3, 9, 0, 7),
        i(Op::AddI, 3, 3, 1, 0),
        i(Op::RemI, 3, 3, 2, 0),
        i(Op::MulIK, 4, 9, 0, 13),
        i(Op::RemI, 4, 4, 2, 0),
        i(Op::GetL, 5, 0, 3, 0),
        i(Op::GetL, 6, 0, 4, 0),
        i(Op::GetF, 7, 5, 0, 2),
        i(Op::SetF, 5, 8, 0, 2),
        i(Op::SetF, 6, 7, 0, 2),
        i(Op::GetF, 10, 5, 0, 0),
        i(Op::SetF, 6, 10, 0, 0),
        i(Op::Loop, 9, 1, 0, 0),
        i(Op::Move, 11, 0, 0, 0),
        i(Op::Ret, 11, 0, 0, 0),
    ];
    let link_regs = [
        NODES, INT, INT, INT, INT, NODE, NODE, MAYBE, MAYBE, INT, INTS, NODES,
    ];
    // What a node leads to goes into the list, or into a new node, and only there. It may be in no list any more.
    let take = |code: [Ins; 3]| {
        let [first, second, third] = code;
        let code = [
            i(Op::Move, 8, 0, 0, 0),
            i(Op::LenL, 2, 8, 0, 0),
            i(Op::MulIK, 3, 7, 0, 7),
            i(Op::RemI, 3, 3, 2, 0),
            i(Op::GetL, 4, 8, 3, 0),
            i(Op::GetF, 5, 4, 0, 2),
            i(Op::SetF, 4, 6, 0, 2),
            i(Op::JumpNil, 4, 5, 0, 11),
            first,
            second,
            third,
            i(Op::Nil, 5, 0, 0, 0),
            i(Op::Move, 4, 9, 0, 0),
            i(Op::Loop, 7, 1, 0, 1),
            i(Op::Ret, 8, 0, 0, 0),
        ];
        // 10 to 12 are the fields of a new node.
        let regs = [
            NODES, INT, INT, INT, NODE, MAYBE, MAYBE, INT, NODES, NODE, INTS, GROUPS, MAYBE,
        ];
        func(2, Some(NODES), &regs, &code)
    };
    let nothing = i(Op::Int, 2, 0, 0, 0);
    // The numbers of each node and of up to 4 that it leads to. They can go in a circle.
    let walk = [
        i(Op::TryL, 2, 0, 3, 9),
        i(Op::Int, 4, 0, 0, 0),
        i(Op::GetF, 5, 2, 0, 0),
        i(Op::Push, 6, 5, 0, 0),
        i(Op::GetF, 7, 2, 0, 2),
        i(Op::JumpNil, 2, 7, 0, 7),
        i(Op::Loop, 4, 1, 0, 2),
        i(Op::AddIK, 3, 3, 0, 1),
        i(Op::Back, 0, 0, 0, 0),
        i(Op::Ret, 6, 0, 0, 0),
    ];
    let walk_regs = [NODES, INT, NODE, INT, INT, INTS, LISTS, MAYBE];
    vec![
        func(2, Some(TEXTS), &[TEXTS, INT, TEXT, TEXTS], &add_text),
        turn(TEXTS, TEXT),
        remove(TEXTS),
        func(
            2,
            Some(NODES),
            &[NODES, INT, INTS, GROUPS, MAYBE, NODE, INT, NODES],
            &add_node,
        ),
        turn(NODES, NODE),
        remove(NODES),
        func(2, Some(NODES), &link_regs, &link),
        take([i(Op::Push, 8, 4, 0, 0), nothing, nothing]),
        take([i(Op::SetL, 8, 3, 4, 0), nothing, nothing]),
        take([
            i(Op::Some, 12, 4, 0, 0),
            i(Op::New, 4, 10, 0, 0),
            i(Op::SetL, 8, 3, 4, 0),
        ]),
        func(2, Some(LISTS), &walk_regs, &walk),
    ]
}

/// What an app keeps is changed by many events, with pieces of cleanup between and inside them. It has to stay the same as
/// without any cleanup.
#[test]
fn random_changes() {
    let module = checked(module(changes()));
    let mut seed = 5u64;
    let mut below = |n: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as i64 % n
    };
    // How much work at every chance, the room of an event, and how long a list gets.
    let ways = [
        (Some(1), 0, 8),
        (None, 9 << 10, 20),
        (Some(1), 0, 30),
        (Some(2), 0, 4),
        (Some(3), 9 << 10, 150),
        (Some(4), 0, 50),
        (None, 0, 150),
        (Some(40), EVENT, 100),
    ];
    let limits = Limits {
        bytes: 64 << 20,
        ..LIMITS
    };
    for (always, event, longest) in &ways[..if cfg!(miri) { 2 } else { 8 }] {
        let mut vms =
            [*event, EVENT].map(|event| Vm::new(module.clone(), Limits { event, ..limits }));
        vms[0].always_clean(*always);
        vms[1].heap.clean_at(ALL);
        let slots = [TEXTS, NODES].map(|ty| {
            let [a, b] = &mut vms;
            assert_eq!(a.add_slot(ty), b.add_slot(ty));
            a.world.slots.len() - 1
        });
        let mut counts = [0; 2];
        for round in 0..if cfg!(miri) { 25 } else { 3_000 } {
            let which = below(2) as usize;
            // Mostly adds something. The others need something in the list.
            let func = match below(20) {
                1 if counts[which] > 0 => 1,
                2..=5 if counts[which] > 0 => 2,
                n @ 6..=13 if counts[1] > 0 && which == 1 => n as usize / 2,
                _ if counts[which] >= *longest => 2,
                _ => 0,
            };
            let n = 1 + below(30) as u64;
            for vm in &mut vms {
                let list = vm.slot(slots[which]);
                let list = vm.run(which * 3 + func, &[list, n]).unwrap()[0];
                vm.set_slot(slots[which], list).unwrap();
                counts[which] = vm.heap.lists[vm.slot(slots[which]) as usize].items.len();
            }
            if always.is_none() {
                // Starts one if none runs.
                vms[0].heap.clean_at(0);
            }
            for _ in 0..below(4) {
                vms[0].clean(1 + below(60) as usize);
            }
            if round % 8 == 0 {
                vms[0].heap.count();
                let shown = vms.each_mut().map(|vm| {
                    let texts = vm.show(vm.slot(slots[0]), TEXTS);
                    let nodes = vm.run(10, &[vm.slot(slots[1]), 4]).unwrap()[0];
                    texts + &vm.show(nodes, LISTS)
                });
                assert_eq!(shown[0], shown[1], "round {round}, {always:?} {event}");
            }
        }
    }
}

/// A result that nobody kept may be freed by any piece of cleanup. After that it's no input any more, and before that it's as
/// good as ever.
#[test]
fn a_value_that_cleanup_is_about_to_free() {
    let make = [
        i(Op::Text, 4, 0, 0, 0),
        i(Op::SetM, 1, 4, 0, 0),
        i(Op::New, 3, 0, 0, 0),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    let wait = [
        i(Op::Int, 2, 0, 0, 50),
        i(Op::Loop, 1, 2, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let funcs = vec![
        func(0, Some(NODE), &[INTS, GROUPS, MAYBE, NODE, TEXT], &make),
        func(1, Some(NODE), &[NODE, INT, INT], &wait),
    ];
    let module = checked(module(funcs));
    let (mut good, mut gone) = (0, 0);
    for pieces in (0..40).step_by(if cfg!(miri) { 3 } else { 1 }) {
        let mut vm = Vm::new(module.clone(), LIMITS);
        vm.always_clean(Some(1));
        let node = vm.run(0, &[]).unwrap()[0];
        for _ in 0..pieces {
            vm.clean(1);
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.run(1, &[node]))) {
            Ok(node) => {
                let node = node.unwrap()[0];
                assert_eq!(vm.show(node, NODE), "([] {\"6162\":[]} nil)");
                good += 1;
            }
            Err(why) => {
                let why = why.downcast::<&str>().expect("a plain message");
                assert_eq!(*why, "an input isn't a value of its type");
                gone += 1;
            }
        }
    }
    assert!(good > 0 && gone > 0, "{good} good, {gone} gone");
}

/// One large text after the other, each of them nearly half of all memory. Only one is in use at a time, so cleanup has to
/// make room at once, in the middle of an event and also while it runs in pieces.
#[test]
fn makes_room_at_once() {
    let size = if cfg!(miri) { 10 } else { 16 };
    let code = [
        i(Op::Int, 4, 0, 0, if cfg!(miri) { 6 } else { 20 }),
        i(Op::Int, 2, 0, 0, size),
        i(Op::Int, 1, 0, 0, 0),
        i(Op::Text, 0, 0, 0, 0),
        i(Op::Join, 0, 0, 0, 0),
        i(Op::Loop, 1, 2, 0, 4),
        i(Op::Loop, 3, 4, 0, 1),
        i(Op::LenT, 1, 0, 0, 0),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    let funcs = vec![func(0, Some(INT), &[TEXT, INT, INT, INT, INT], &code)];
    let module = checked(module(funcs));
    for &(always, event) in ways() {
        let limits = Limits {
            bytes: (4 << size) + (8 << 10),
            event,
            ..LIMITS
        };
        let mut vm = Vm::new(module.clone(), limits);
        vm.always_clean(always);
        for _ in 0..3 {
            assert_eq!(first(&mut vm, 0, &[]), Ok(2 << size), "{always:?} {event}");
        }
    }
}

/// Nothing tells cleanup about a change of what is kept, so it has to look at it again before it frees anything.
#[test]
fn what_is_kept_changes_during_cleanup() {
    // Gives back what a node leads to, which nothing leads to after that.
    let take = [
        i(Op::GetF, 1, 0, 0, 2),
        i(Op::SetF, 0, 2, 0, 2),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    let make = [
        i(Op::New, 3, 0, 0, 0),
        i(Op::Some, 2, 3, 0, 0),
        i(Op::New, 3, 0, 0, 0),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    let funcs = vec![
        func(0, Some(NODE), &[INTS, GROUPS, MAYBE, NODE], &make),
        func(1, Some(MAYBE), &[NODE, MAYBE, MAYBE], &take),
    ];
    let mut vm = Vm::new(checked(module(funcs)), LIMITS);
    let first = vm.run(0, &[]).unwrap()[0];
    vm.heap.clean_at(0);
    // One piece finds the first node, but doesn't read it.
    let kept = |found: &mut dyn FnMut(Kind, u64)| found(Kind::Row(0), first);
    let more = vm.heap.clean_between(&kept, 0);
    assert!(more && vm.heap.is_marking());
    vm.heap.clean_at(ALL);
    let second = vm.run(1, &[first]).unwrap()[0];
    let kept = |found: &mut dyn FnMut(Kind, u64)| {
        found(Kind::Row(0), first);
        found(Kind::Row(0), second);
    };
    while vm.heap.clean_between(&kept, 1) {}
    assert!(vm.heap.has(second, MAYBE));
    assert_eq!(vm.show(second, MAYBE), "([] {} nil)");
}

/// Cleanup reads 64 records at a time. What a record that it hasn't read leads to moves to one that it has, at every moment
/// of a cleanup and in both directions.
#[test]
fn a_record_moves_behind_cleanup() {
    let make = [
        i(Op::New, 5, 2, 0, 0),
        i(Op::Some, 4, 5, 0, 0),
        i(Op::New, 5, 2, 0, 0),
        i(Op::Nil, 4, 0, 0, 0),
        i(Op::Push, 7, 5, 0, 0),
        i(Op::Loop, 1, 0, 0, 0),
        i(Op::Ret, 7, 0, 0, 0),
    ];
    // Waits, and then moves it from the node at 2 to the one at 3.
    let shift = [
        i(Op::Loop, 4, 1, 0, 0),
        i(Op::GetL, 5, 0, 2, 0),
        i(Op::GetL, 6, 0, 3, 0),
        i(Op::GetF, 7, 5, 0, 2),
        i(Op::SetF, 5, 8, 0, 2),
        i(Op::SetF, 6, 7, 0, 2),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let funcs = vec![
        func(
            1,
            Some(NODES),
            &[INT, INT, INTS, GROUPS, MAYBE, NODE, INT, NODES],
            &make,
        ),
        func(
            4,
            None,
            &[NODES, INT, INT, INT, INT, NODE, NODE, MAYBE, MAYBE],
            &shift,
        ),
    ];
    let module = checked(module(funcs));
    for wait in (0..60).step_by(if cfg!(miri) { 20 } else { 1 }) {
        for (from, to) in [(0, 69), (69, 0)] {
            let mut vm = Vm::new(module.clone(), LIMITS);
            let slot = vm.add_slot(NODES);
            let list = vm.run(0, &[70]).unwrap()[0];
            vm.set_slot(slot, list).unwrap();
            vm.always_clean(Some(20));
            vm.run(1, &[vm.slot(slot), wait, from, to]).unwrap();
            while vm.clean(20) {}
            vm.heap.count();
            let list = vm.show(vm.slot(slot), NODES);
            assert_eq!(list.matches("([] {} nil)").count(), 70, "{wait} {from}");
        }
    }
}

/// Nothing leads to the new records, and no register could, while cleanup reads a list.
#[test]
fn a_new_record_that_nobody_wants() {
    let main = [
        i(Op::Int, 1, 0, 0, 50),
        i(Op::Push, 2, 3, 0, 0),
        i(Op::Loop, 0, 1, 0, 1),
        i(Op::Int, 0, 0, 0, 0),
        i(Op::Call, 4, 0, 0, 1),
        i(Op::Loop, 0, 1, 0, 4),
        i(Op::LenL, 0, 2, 0, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let make = [i(Op::New, 3, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)];
    let funcs = vec![
        func(0, Some(INT), &[INT, INT, LISTS, INTS, INT], &main),
        func(0, None, &[INTS, GROUPS, MAYBE, NODE], &make),
    ];
    assert_eq!(answer(funcs, LIMITS), Ok("50".into()));
}

/// Runs code that isn't given registers with zeros, so that its places are the ones in `code`.
fn plain_vm(funcs: Vec<Func>, limits: Limits) -> Vm {
    Vm::new(check(module(funcs)).unwrap(), limits)
}

#[test]
fn a_bug_has_its_place_and_its_callers() {
    // Function 1 divides by its input, and calls itself with one less until that is 0.
    let main = [
        i(Op::Int, 1, 0, 0, 2),
        i(Op::Call, 0, 0, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let divide = [
        i(Op::DivI, 1, 0, 0, 0),
        i(Op::AddIK, 2, 0, 0, -1),
        i(Op::Call, 1, 0, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let funcs = vec![
        func(0, Some(INT), &[INT, INT], &main),
        func(1, Some(INT), &[INT, INT, INT], &divide),
    ];
    let place = |func, at| Place { func, at };
    let mut vm = plain_vm(funcs.clone(), LIMITS);
    let right = Failure {
        bug: Bug::DivZero,
        places: vec![place(1, 0), place(1, 2), place(1, 2), place(0, 1)],
    };
    assert_eq!(vm.run(0, &[]), Err(right));
    // Too many are left out, and those are the ones that are furthest away.
    let failure = vm.run(1, &[100]).unwrap_err();
    assert_eq!(failure.places.len(), Failure::MOST);
    assert_eq!(failure.places[..2], [place(1, 0), place(1, 2)]);
    // The call itself had no step left, or was too deep.
    let steps = Limits { steps: 1, ..LIMITS };
    let depth = Limits { depth: 2, ..LIMITS };
    for (limits, bug) in [(steps, Bug::Time), (depth, Bug::Depth)] {
        let failure = plain_vm(funcs.clone(), limits).run(0, &[]).unwrap_err();
        let places = vec![place(1, 2), place(0, 1)];
        assert_eq!(failure, Failure { bug, places });
    }
    let none = Limits { depth: 0, ..LIMITS };
    let failure = plain_vm(funcs, none).run(0, &[]).unwrap_err();
    assert_eq!((failure.bug, failure.places), (Bug::Depth, vec![]));
    // Memory is a bug only after a cleanup, and stays at the same place.
    let grows = [
        i(Op::NewL, 0, 0, 0, 0),
        i(Op::Int, 1, 0, 0, 0),
        i(Op::Push, 0, 1, 0, 0),
        i(Op::Back, 0, 0, 0, 2),
    ];
    let small = Limits {
        bytes: 2_000,
        event: 0,
        ..LIMITS
    };
    let failure = plain_vm(vec![func(0, None, &[INTS, INT], &grows)], small)
        .run(0, &[])
        .unwrap_err();
    assert_eq!(
        (failure.bug, failure.places),
        (Bug::Memory, vec![place(0, 2)])
    );
}

/// A function that calls itself with a list and its row after the first 256 registers, with cleanup at every chance.
#[test]
fn far_registers_and_rows() {
    let wide = Ins::wide;
    let far_call = |k| i(Op::Call, 302u16.to_le_bytes()[0], 1, 0, k);
    let mut regs = vec![INT; 304];
    for at in [2, 4, 300, 302] {
        regs[at] = INTS;
    }
    let down = func(
        1,
        Some(INTS),
        &regs,
        &[
            i(Op::NewL, 2, 0, 0, 0),
            i(Op::Push, 2, 0, 0, 0),
            wide(Op::TakeW, 300, 2),
            i(Op::JumpLtIK, 0, 0, 1, 11),
            i(Op::AddIK, 1, 0, 0, -1),
            wide(Op::MoveW, 303, 1),
            far_call(1),
            wide(Op::TakeW, 2, 302),
            wide(Op::LendW, 4, 300),
            i(Op::Append, 2, 4, 0, 0),
            i(Op::Ret, 2, 0, 0, 0),
            wide(Op::TakeW, 2, 300),
            i(Op::Ret, 2, 0, 0, 0),
        ],
    );
    // The copy gets a 7, and the list that stays far doesn't.
    let main = func(
        0,
        Some(INTS),
        &regs,
        &[
            i(Op::Int, 0, 0, 0, 5),
            wide(Op::MoveW, 303, 0),
            far_call(1),
            wide(Op::TakeW, 300, 302),
            wide(Op::MoveW, 2, 300),
            i(Op::Push, 2, 0, 0, 0),
            wide(Op::MoveW, 303, 0),
            far_call(1),
            wide(Op::TakeW, 4, 300),
            i(Op::Ret, 4, 0, 0, 0),
        ],
    );
    let module = check(module(vec![main, down])).expect("a good module");
    for depth in [7, 200] {
        for &way in ways() {
            let limits = Limits { depth, ..LIMITS };
            let result = run_way(&module, limits, way);
            assert_eq!(result.unwrap(), "[0 1 2 3 4 5]", "{way:?}");
        }
    }
}

/// With no copies allowed, everything that has one owner still changes in place.
#[test]
fn lending_and_taking_copy_nothing() {
    let start = |more: &[Ins]| {
        let mut code = one_two_three();
        code.extend(more);
        // Registers: 0 the list, 1 a number, 2 the result of the call and 3 its input, or 2 the list and 3 its input
        code
    };
    let reads = Func {
        lent: vec![true],
        ..func(
            1,
            Some(INT),
            &[INTS, INT],
            &[i(Op::LenL, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
        )
    };
    let pushes = func(
        1,
        Some(INTS),
        &[INTS, INT],
        &[
            i(Op::Int, 1, 0, 0, 9),
            i(Op::Push, 0, 1, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ],
    );
    let run = |more: &[Ins], regs: &[u16], copies| {
        let funcs = vec![
            func(0, Some(INTS), regs, &start(more)),
            reads.clone(),
            pushes.clone(),
        ];
        answer(funcs, Limits { copies, ..LIMITS })
    };
    let count = [INTS, INT, INT, INTS];
    let change = [INTS, INT, INTS, INTS];
    let after_reading = |op| {
        [
            i(op, 3, 0, 0, 0),
            i(Op::Call, 2, 0, 0, 1),
            i(Op::Push, 0, 2, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ]
    };
    assert_eq!(
        run(&after_reading(Op::Lend), &count, 0).unwrap(),
        "[1 2 3 3]"
    );
    assert_eq!(run(&after_reading(Op::Move), &count, 2), Err(Bug::Copies));
    assert_eq!(
        run(&after_reading(Op::Move), &count, 3).unwrap(),
        "[1 2 3 3]"
    );
    let through = |op| {
        [
            i(op, 3, 0, 0, 0),
            i(Op::Call, 2, 0, 0, 2),
            i(Op::Take, 3, 2, 0, 0),
            i(Op::Call, 2, 0, 0, 2),
            i(Op::Ret, 2, 0, 0, 0),
        ]
    };
    assert_eq!(run(&through(Op::Take), &change, 0).unwrap(), "[1 2 3 9 9]");
    assert_eq!(run(&through(Op::Move), &change, 2), Err(Bug::Copies));
    assert_eq!(run(&through(Op::Move), &change, 3).unwrap(), "[1 2 3 9 9]");
}

/// The app may still have what it gave, also when the function owns its input.
#[test]
fn an_input_of_the_app_never_changes() {
    let mut make = one_two_three();
    make.push(i(Op::Ret, 0, 0, 0, 0));
    let both = [
        i(Op::Push, 0, 2, 0, 0),
        i(Op::RemoveL, 1, 2, 0, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let funcs = vec![
        func(0, Some(INTS), &[INTS, INT], &make),
        Func {
            results: vec![INTS, INTS],
            ..func(2, None, &[INTS, INTS, INT], &both)
        },
    ];
    for &(always, event) in ways() {
        let mut vm = vm(funcs.clone(), Limits { event, ..LIMITS }, always);
        let slot = vm.add_slot(INTS);
        let list = vm.run(0, &[]).unwrap()[0];
        vm.set_slot(slot, list).unwrap();
        for _ in 0..2 {
            let results = vm.run(1, &[vm.slot(slot); 2]).unwrap();
            let [a, b] = [0, 1].map(|n| vm.show(results[n], INTS));
            assert_eq!((&a[..], &b[..]), ("[1 2 3 0]", "[2 3]"));
            assert_eq!(vm.show(vm.slot(slot), INTS), "[1 2 3]");
        }
        // The same without a slot.
        let list = vm.run(0, &[]).unwrap()[0];
        let results = vm.run(1, &[list; 2]).unwrap();
        assert_eq!(vm.show(results[0], INTS), "[1 2 3 0]");
        assert_eq!(vm.show(results[1], INTS), "[2 3]");
    }
}

#[test]
fn the_rest_of_decimals() {
    let is = |x, y| f64::from_bits(nums(Op::RemN, x, y, NUM).unwrap());
    let inf = f64::INFINITY;
    for (x, y, right) in [
        (7.5, 2.0, 1.5),
        (-7.5, 2.0, 0.5),
        (7.5, -2.0, -0.5),
        (-7.5, -2.0, -1.5),
        (6.0, 2.0, 0.0),
        (-6.0, 2.0, 0.0),
        (6.0, -2.0, -0.0),
        (-0.0, 2.0, 0.0),
        (0.0, -2.0, -0.0),
        (1.0, inf, 1.0),
        (-1.0, inf, inf),
        (1.0, -inf, -inf),
        // Rounded once at the end: the exact rest is just below 1.
        (-1e-20, 1.0, 1.0),
        (1e300, 3.0, 1e300 % 3.0),
    ] {
        assert_eq!(is(x, y).to_bits(), right.to_bits(), "{x} {y}");
    }
    for (x, y) in [(1.0, 0.0), (inf, 1.0), (f64::NAN, 1.0), (1.0, f64::NAN)] {
        assert!(is(x, y).is_nan(), "{x} {y}");
    }
}

#[test]
fn decimals_as_text() {
    let mut code = Vec::new();
    let all = [
        (12.0, "12"),
        (-0.5, "-0.5"),
        (0.0, "0"),
        (-0.0, "-0"),
        (0.1 + 0.2, "0.30000000000000004"),
        (1e21, "1000000000000000000000"),
        (1e-7, "0.0000001"),
        (f64::NAN, "NaN"),
        (f64::INFINITY, "inf"),
        (-f64::INFINITY, "-inf"),
    ];
    code.extend((0..all.len() as i32).flat_map(|k| {
        [
            i(Op::Num, 0, 0, 0, k),
            i(Op::NumT, 1, 0, 0, 0),
            i(Op::Push, 2, 1, 0, 0),
        ]
    }));
    // The longest one there is.
    code.extend([
        i(Op::Num, 0, 0, 0, all.len() as i32),
        i(Op::NumT, 1, 0, 0, 0),
        i(Op::LenT, 3, 1, 0, 0),
        i(Op::Ret, 2, 0, 0, 0),
    ]);
    let mut m = module(vec![Func {
        results: vec![TEXTS, INT],
        ..func(0, None, &[NUM, TEXT, TEXTS, INT], &code)
    }]);
    m.nums = all.iter().map(|(value, _)| *value).collect();
    m.nums.push(-5e-324);
    let module = checked(m);
    let hex = |text: &str| text.bytes().map(|b| format!("{b:02x}")).collect::<String>();
    let right: Vec<_> = all
        .iter()
        .map(|(_, text)| format!("\"{}\"", hex(text)))
        .collect();
    for &way in ways() {
        let got = run_way(&module, LIMITS, way).unwrap();
        assert_eq!(got, format!("[{}] 327", right.join(" ")));
    }
}

/// Runs an instruction with three texts of the module, and shows what it gives. Registers: 0 the result, 1 and 2 texts, 3 and
/// 4 numbers, 5 a list with the texts of `list`
fn with_texts(
    texts: [&str; 2],
    numbers: [i64; 2],
    list: &[&str],
    op: Op,
    result: u16,
) -> Result<String, Bug> {
    let mut code = Vec::new();
    for (at, _) in list.iter().enumerate() {
        code.extend([i(Op::Text, 1, 0, 0, 3 + at as i32), i(Op::Push, 5, 1, 0, 0)]);
    }
    code.extend([
        i(Op::Text, 1, 0, 0, 1),
        i(Op::Text, 2, 0, 0, 2),
        i(Op::IntK, 3, 0, 0, 0),
        i(Op::IntK, 4, 0, 0, 1),
        match op {
            Op::CutT => i(op, 0, 1, 3, 0),
            Op::CharT => i(op, 0, 3, 0, 0),
            Op::JoinL => i(op, 0, 5, 1, 0),
            _ => i(op, 0, 1, 2, 0),
        },
        i(Op::Ret, 0, 0, 0, 0),
    ]);
    let regs = [result, TEXT, TEXT, INT, INT, TEXTS];
    let mut m = module(vec![func(0, Some(result), &regs, &code)]);
    m.texts = vec![String::new(), texts[0].into(), texts[1].into()];
    m.texts.extend(list.iter().map(|text| text.to_string()));
    m.ints = numbers.to_vec();
    let module = checked(m);
    let mut results = ways().iter().map(|&way| run_way(&module, LIMITS, way));
    let result = results.next().unwrap();
    assert!(results.all(|other| other == result), "{result:?}");
    result.map_err(|failure| failure.bug)
}

fn quoted(text: &str) -> String {
    let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
    format!("\"{hex}\"")
}

#[test]
fn finds_a_text() {
    let find = |text, part| with_texts([text, part], [0; 2], &[], Op::FindT, INT).unwrap();
    assert_eq!(find("né€😀né", "€"), "2");
    assert_eq!(find("né€😀né", "né"), "0");
    assert_eq!(find("né€😀né", "😀n"), "3");
    assert_eq!(find("aab", "ab"), "1");
    assert_eq!(
        (find("ab", "b!"), find("", "a")),
        ("-1".into(), "-1".into())
    );
    assert_eq!((find("ab", ""), find("", "")), ("0".into(), "0".into()));
}

#[test]
fn cuts_a_text() {
    let text = "né€😀";
    let cut = |from, to| with_texts([text, ""], [from, to], &[], Op::CutT, TEXT);
    let chars: Vec<char> = text.chars().collect();
    for from in 0..=4 {
        for to in from..=4 {
            let right: String = chars[from..to].iter().collect();
            assert_eq!(cut(from as i64, to as i64), Ok(quoted(&right)));
        }
    }
    for (from, to) in [
        (-1, 0),
        (0, -1),
        (-2, -1),
        (2, 1),
        (0, 5),
        (5, 5),
        (i64::MIN, i64::MAX),
    ] {
        assert_eq!(cut(from, to), Err(Bug::Range), "{from} {to}");
    }
}

#[test]
fn splits_a_text() {
    let text = "né€😀";
    let split = |text, by| with_texts([text, by], [0; 2], &[], Op::SplitT, TEXTS).unwrap();
    let list = |parts: &[&str]| {
        let parts: Vec<_> = parts.iter().map(|part| quoted(part)).collect();
        format!("[{}]", parts.join(" "))
    };
    assert_eq!(split("a, b,, c", ","), list(&["a", " b", "", " c"]));
    assert_eq!(split(",", ","), list(&["", ""]));
    assert_eq!(split("aaa", "aa"), list(&["", "a"]));
    assert_eq!(split("ab", "x"), list(&["ab"]));
    assert_eq!(split("", "x"), list(&[""]));
    assert_eq!(split(text, ""), list(&["n", "é", "€", "😀"]));
    assert_eq!(split("", ""), "[]");
}

#[test]
fn makes_a_text_of_a_number() {
    let character = |code| with_texts([""; 2], [code, 0], &[], Op::CharT, TEXT);
    for c in [
        '\0',
        '\r',
        'a',
        '\x7f',
        '\u{80}',
        'é',
        '\u{7ff}',
        '\u{800}',
        'क',
        '\u{d7ff}',
        '\u{e000}',
        '\u{ffff}',
        '😀',
        '\u{10ffff}',
    ] {
        assert_eq!(character(c as i64), Ok(quoted(&c.to_string())));
    }
    for code in [
        -1,
        0xD800,
        0xDFFF,
        0x11_0000,
        1 << 32,
        (1 << 32) + 97,
        i64::MIN,
        i64::MAX,
    ] {
        assert_eq!(character(code), Err(Bug::Range), "{code}");
    }
}

#[test]
fn numbers_of_a_text() {
    let text = "né€😀";
    let codes = |text| with_texts([text, ""], [0; 2], &[], Op::CodesT, INTS).unwrap();
    assert_eq!(codes("a\r~"), "[97 13 126]");
    assert_eq!(codes(text), "[110 233 8364 128512]");
    assert_eq!(codes(""), "[]");
}

#[test]
fn reads_a_number_in_a_text() {
    let read = |text| with_texts([text, ""], [0; 2], &[], Op::ReadN, NUM).unwrap();
    for (text, want) in [
        ("0", 0.0),
        ("-0", -0.0),
        ("12.50", 12.5),
        ("+7", 7.0),
        (".5", 0.5),
        ("5.", 5.0),
        ("-12e2", -1200.0),
        ("3E+2", 300.0),
        ("25e-1", 2.5),
        ("0.1", 0.1),
        ("9007199254740993", 9_007_199_254_740_992.0),
        (
            "9007199254740993.0000000000000000000000001",
            9_007_199_254_740_994.0,
        ),
        ("9007199254740995", 9_007_199_254_740_996.0),
        ("1.7976931348623158e308", f64::MAX),
        ("1.7976931348623159e308", f64::INFINITY),
        ("-1e999999999999999999999", -f64::INFINITY),
        ("1e-999999999999999999999", 0.0),
        ("0e999999999999999999999", 0.0),
        ("2.4703282292062327e-324", 0.0),
        ("-2.4703282292062328e-324", -f64::from_bits(1)),
        ("2.2250738585072011e-308", f64::from_bits((1 << 52) - 1)),
        ("2.2250738585072012e-308", f64::MIN_POSITIVE),
    ] {
        assert_eq!(read(text), format!("0x{:016x}", want.to_bits()), "{text}");
    }
}

#[test]
fn reads_no_number_in_other_texts() {
    let read = |text| with_texts([text, ""], [0; 2], &[], Op::ReadN, NUM).unwrap();
    for text in [
        "", " ", "-", "+", ".", "e5", "1e", "1e+", "1 ", " 1", "1,5", "--1", "1.2.3", "1e2.5",
        "0x10", "१", "inf", "-INF", "Infinity", "nan", "NaN", "1_000", "1f",
    ] {
        assert_eq!(read(text), "nan", "{text}");
    }
}

#[test]
fn joins_texts() {
    let join = |list: &[&str], by| with_texts([by, ""], [0; 2], list, Op::JoinL, TEXT).unwrap();
    assert_eq!(join(&[], ", "), quoted(""));
    assert_eq!(join(&["a"], ", "), quoted("a"));
    assert_eq!(join(&["a", "", "é"], ", "), quoted("a, , é"));
    assert_eq!(join(&["a", "b"], ""), quoted("ab"));
    assert_eq!(join(&["", ""], ""), quoted(""));
}

#[test]
fn which_text_comes_first() {
    let before = |a, b| with_texts([a, b], [0; 2], &[], Op::LtT, BOOL).unwrap() == "true";
    // In UTF-16 the last one would come before the one ahead of it.
    let sorted = ["", "a", "ab", "b", "é", "\u{ffff}", "😀"];
    for (x, a) in sorted.iter().enumerate() {
        for (y, b) in sorted.iter().enumerate() {
            assert_eq!(before(a, b), x < y, "{a} {b}");
        }
    }
}

/// Makes the list of pairs (0, 0.5), (1, 0.5) .. in register 6, with `count` of them. Registers: 0 and 1 the fields, 2 a pair,
/// 3 the count, 4 an Int, 5 a Num, 6 the list, 7 a Num
fn pairs(count: i32, more: &[Ins], result: u16) -> Result<String, Bug> {
    let mut m = module(vec![]);
    m.types.push(Type::List(PAIR));
    let list = m.types.len() as u16 - 1;
    let mut code = vec![
        i(Op::Int, 3, 0, 0, count),
        i(Op::Num, 1, 0, 0, 0),
        i(Op::JumpLeI, 3, 0, 0, 6),
        i(Op::New, 2, 0, 0, 0),
        i(Op::Push, 6, 2, 0, 0),
        i(Op::Loop, 0, 3, 0, 3),
    ];
    code.extend(more.iter().map(|&ins| Ins {
        k: if jumps(ins.op) { ins.k + 6 } else { ins.k },
        ..ins
    }));
    m.funcs = vec![func(
        0,
        Some(result),
        &[INT, NUM, PAIR, INT, INT, NUM, list, NUM],
        &code,
    )];
    let module = checked(m);
    let mut results = ways().iter().map(|&way| run_way(&module, LIMITS, way));
    let result = results.next().unwrap();
    assert!(results.all(|other| other == result), "{result:?}");
    result.map_err(|failure| failure.bug)
}

#[test]
fn fields_of_a_list_of_records() {
    for (at, right) in [
        (0, Ok("0")),
        (4, Ok("4")),
        (5, Err(Bug::Range)),
        (-1, Err(Bug::Range)),
    ] {
        let get = [
            i(Op::Int, 4, 0, 0, at),
            i(Op::GetLF, 4, 6, 4, 0),
            i(Op::Ret, 4, 0, 0, 0),
        ];
        assert_eq!(pairs(5, &get, INT), right.map(String::from));
    }
    let sum = [i(Op::SumF, 4, 6, 0, 0), i(Op::Ret, 4, 0, 0, 0)];
    let counts = [0, 7, 1, 63, 64, 65, 1000];
    for &count in &counts[..if cfg!(miri) { 2 } else { counts.len() }] {
        let right = i64::from(count) * (i64::from(count) - 1) / 2;
        assert_eq!(pairs(count, &sum, INT).unwrap(), right.to_string());
        let sum = [i(Op::SumF, 5, 6, 0, 1), i(Op::Ret, 5, 0, 0, 0)];
        let right = f64::from(count) * 0.5;
        assert_eq!(
            pairs(count, &sum, NUM).unwrap(),
            format!("0x{:016x}", right.to_bits())
        );
    }

    // A sum on the way that is too large, though the whole one isn't. And only the order of the list counts.
    let with = |numbers: &[i32]| {
        let mut code = Vec::new();
        for &k in numbers {
            code.extend([
                i(Op::IntK, 0, 0, 0, k),
                i(Op::New, 2, 0, 0, 0),
                i(Op::Push, 6, 2, 0, 0),
            ]);
        }
        code.extend(sum);
        pairs(0, &code, INT)
    };
    // 0 is the largest Int, 1 the smallest and 2 is 1 << 40.
    assert_eq!(with(&[0, 1, 2]).unwrap(), ((1i64 << 40) - 1).to_string());
    assert_eq!(with(&[2, 0, 1]), Err(Bug::Overflow));
    assert_eq!(with(&[1, 1, 0, 0]), Err(Bug::Overflow));
    assert_eq!(with(&[1, 0, 1, 0]), Err(Bug::Overflow));
    assert_eq!(with(&[0, 1, 0, 1]).unwrap(), "-2");

    // A sum starts with 0.0, so -0.0 alone gives that.
    let zero = [
        i(Op::Num, 1, 0, 0, 3),
        i(Op::New, 2, 0, 0, 0),
        i(Op::Push, 6, 2, 0, 0),
        i(Op::SumF, 5, 6, 0, 1),
        i(Op::Ret, 5, 0, 0, 0),
    ];
    assert_eq!(pairs(0, &zero, NUM).unwrap(), "0x0000000000000000");
}

/// Goes over a list, and over one that changes on the way.
#[test]
fn each_item() {
    // Registers: 0 the list, 1 the item, 2 its place, 3 what was seen
    let over = |body: &[Ins], start| {
        let mut code = vec![i(Op::Int, 2, 0, 0, start), i(Op::Jump, 0, 0, 0, 0)];
        code.extend(body);
        code[1].k = code.len() as i32;
        code.push(i(Op::Each, 1, 0, 2, 2));
        code.push(i(Op::Push, 3, 2, 0, 0));
        code.push(i(Op::Push, 3, 1, 0, 0));
        code.push(i(Op::Ret, 3, 0, 0, 0));
        after_123(&[INT, INTS], INTS, &code)
    };
    let see = i(Op::Push, 3, 1, 0, 0);
    // The place ends after the list, and the item stays the last one.
    assert_eq!(over(&[see], -1).unwrap(), "[1 2 3 3 3]");
    assert_eq!(over(&[see], 1).unwrap(), "[3 3 3]");
    // The item was 3 from before, and no place below 0 or after the end is in the list.
    assert_eq!(over(&[see], -5).unwrap(), "[-4 3]");
    assert_eq!(over(&[see], 7).unwrap(), "[8 3]");
    // Removes the item that it's at, so it skips one.
    let remove = [see, i(Op::RemoveL, 0, 2, 0, 0)];
    assert_eq!(over(&remove, -1).unwrap(), "[1 3 2 3]");

    // One register for the place and the item: 1, then the item after place 1, and then none.
    let same = [
        i(Op::Int, 2, 0, 0, -1),
        i(Op::Jump, 0, 0, 0, 3),
        i(Op::Push, 3, 2, 0, 0),
        i(Op::Each, 2, 0, 2, 2),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    assert_eq!(after_123(&[INT, INTS], INTS, &same).unwrap(), "[1 3]");

    let large = |steps| {
        let code = [
            i(Op::IntK, 1, 0, 0, 0),
            i(Op::Each, 1, 0, 1, 1),
            i(Op::Ret, 1, 0, 0, 0),
        ];
        answer(
            vec![func(0, Some(INT), &[INTS, INT], &code)],
            Limits { steps, ..LIMITS },
        )
    };
    assert_eq!((large(1), large(0)), (Err(Bug::Overflow), Err(Bug::Time)));
}

#[test]
fn putting_into_lists() {
    // Registers: 0 [1 2 3], 1 a number, 2 a place, 3 another list
    let run = |more: &[Ins]| after_123(&[INT, INTS], INTS, more);
    for (at, right) in [
        (0, Ok("[3 1 2 3]")),
        (2, Ok("[1 2 3 3]")),
        (3, Ok("[1 2 3 3]")),
        (4, Err(Bug::Range)),
        (-1, Err(Bug::Range)),
    ] {
        let code = [
            i(Op::Int, 2, 0, 0, at),
            i(Op::Insert, 0, 2, 1, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ];
        assert_eq!(run(&code), right.map(String::from));
    }
    let code = |to, from| {
        [
            i(Op::Append, 3, 0, 0, 0),
            i(Op::Append, to, from, 0, 0),
            i(Op::Ret, to, 0, 0, 0),
        ]
    };
    assert_eq!(run(&code(0, 3)).unwrap(), "[1 2 3 1 2 3]");
    assert_eq!(run(&code(3, 0)).unwrap(), "[1 2 3 1 2 3]");
    // The same list in both registers, but shared.
    let same = [
        i(Op::Move, 3, 0, 0, 0),
        i(Op::Append, 0, 3, 0, 0),
        i(Op::Append, 3, 0, 0, 0),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    assert_eq!(run(&same).unwrap(), "[1 2 3 1 2 3 1 2 3]");
    let empty = [
        i(Op::NewL, 0, 0, 0, 0),
        i(Op::Append, 0, 3, 0, 0),
        i(Op::Insert, 0, 2, 1, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    assert_eq!(run(&empty).unwrap(), "[3]");
}

/// Loops over so many rows that they run many at a time: one that fills a list, and one over it that leaves some rows out.
#[test]
fn loops_over_many_rows() {
    let [list, item, place, sum, number, end, last] = [0, 1, 2, 3, 4, 5, 6];
    for (count, gives) in [(5, 0), (30, 390 + 29), (300, 44_805 + 299)] {
        let code = [
            i(Op::NewL, list, 0, 0, 0),
            i(Op::Int, number, 0, 0, 0),
            i(Op::Int, end, 0, 0, count),
            i(Op::Push, list, number, 0, 0),
            i(Op::Loop, number, end, 0, 3),
            i(Op::Int, place, 0, 0, -1),
            i(Op::Int, sum, 0, 0, 0),
            i(Op::Int, last, 0, 0, 0),
            i(Op::Jump, 0, 0, 0, 12),
            i(Op::JumpLtIK, item, 0, 10, 12),
            i(Op::AddI, sum, sum, item, 0),
            i(Op::Move, last, item, 0, 0),
            i(Op::Each, item, list, place, 9),
            i(Op::AddI, sum, sum, last, 0),
            i(Op::Ret, sum, 0, 0, 0),
        ];
        let funcs = vec![func(
            0,
            Some(INT),
            &[INTS, INT, INT, INT, INT, INT, INT],
            &code,
        )];
        let mut vm = plain_vm(funcs.clone(), LIMITS);
        let mut is = |op: Do| has_step(&mut vm, op);
        assert!(is(Do::EachMany) && is(Do::LoopMany));
        let module = checked(module(funcs));
        for &way in ways() {
            assert_eq!(run_way(&module, LIMITS, way), Ok(gives.to_string()));
        }
    }
}

/// Next to a sort that keeps equal ones, of whole numbers and of texts. Decimals are in the model's tests, and the kinds of keys in
/// `heap/order.rs`.
#[test]
fn a_sorted_list_keeps_equal_ones() {
    let text = |at: usize| {
        [
            "",
            "b",
            "ab",
            "éclair au café",
            "éclair au chocolat",
            "a\0",
            "a",
        ][at % 7]
    };
    for count in [0, 1, 2, 40] {
        let texts: Vec<&str> = (0..count).map(|at| text(at * at / 3)).collect();
        let mut right: Vec<usize> = (0..count).collect();
        right.sort_by_key(|&at| texts[at]);
        let mut code: Vec<Ins> = vec![];
        for at in 0..count {
            code.push(i(Op::Text, 1, 0, 0, at as i32));
            code.push(i(Op::Push, 2, 1, 0, 0));
            code.push(i(Op::Int, 3, 0, 0, (at * at / 3 % 7) as i32 - 3));
            code.push(i(Op::Push, 4, 3, 0, 0));
        }
        // The places of the places are where each one went, so a wrong type or a list in use would show.
        code.extend([
            i(Op::SortL, 0, 2, 0, 0),
            i(Op::SortL, 0, 0, 0, 0),
            i(Op::SortL, 0, 0, 0, 0),
            i(Op::SortL, 5, 4, 0, 0),
            i(Op::Append, 0, 5, 0, 0),
            i(Op::Ret, 0, 0, 0, 0),
        ]);
        let regs = [INTS, TEXT, TEXTS, INT, INTS, INTS];
        let mut m = module(vec![func(0, Some(INTS), &regs, &code)]);
        m.texts = texts.iter().map(|it| it.to_string()).collect();
        m.texts.push(String::new());
        let module = checked(m);
        let mut ints: Vec<usize> = (0..count).collect();
        ints.sort_by_key(|&at| at * at / 3 % 7);
        let all: Vec<String> = right.iter().chain(&ints).map(usize::to_string).collect();
        for &way in ways() {
            assert_eq!(
                run_way(&module, LIMITS, way),
                Ok(format!("[{}]", all.join(" ")))
            );
        }
    }
}

/// Every instruction that takes steps for the size of what it works on, just below and at a border.
#[test]
fn large_ones_take_steps() {
    const LIST: u8 = 0;
    const COUNT: u8 = 1;
    const PLACE: u8 = 2;
    const TEXT1: u8 = 3;
    const TEXT2: u8 = 4;
    const ITEMS: u8 = 5;
    const OUT: u8 = 6;
    const FLAG: u8 = 7;
    const NUMBERS: u8 = 8;
    const OTHER: u8 = 9;
    // Gives the steps that `last` needs, after a list and a map with `items` things and a text with `bytes`.
    let needs = |items: i32, bytes: usize, last: Ins| {
        let mut code = vec![
            i(Op::Int, COUNT, 0, 0, items),
            i(Op::Push, LIST, PLACE, 0, 0),
            i(Op::SetM, NUMBERS, PLACE, PLACE, 0),
            i(Op::Push, ITEMS, TEXT2, 0, 0),
            i(Op::Loop, PLACE, COUNT, 0, 1),
            i(Op::Int, PLACE, 0, 0, 0),
            i(Op::Text, TEXT1, 0, 0, 1),
        ];
        code.push(last);
        code.push(i(Op::Ret, 0, 0, 0, 0));
        let regs = [INTS, INT, INT, TEXT, TEXT, TEXTS, INT, BOOL, 18, INTS];
        let mut m = module(vec![func(0, None, &regs, &code)]);
        m.types.push(Type::Map(INT, INT));
        m.texts = vec![String::new(), "a".repeat(bytes)];
        let module = checked(m);
        let run = |steps| {
            let limits = Limits {
                steps: items as u64 + steps,
                ..LIMITS
            };
            let result = run_way(&module, limits, (None, EVENT));
            // Miri is slow, and other tests show it these instructions with cleanup at every chance.
            if !cfg!(miri) {
                assert_eq!(run_way(&module, limits, WAYS[0]), result);
            }
            result.map_err(|failure| failure.bug)
        };
        let steps = (0..10).find(|&steps| run(steps) != Err(Bug::Time)).unwrap();
        // One that has a bug has it only after its steps.
        assert!(steps == 0 || run(steps - 1) == Err(Bug::Time));
        steps
    };
    let lists = [
        i(Op::Append, OTHER, LIST, 0, 0),
        i(Op::JoinL, TEXT2, ITEMS, TEXT1, 0),
        i(Op::Insert, LIST, PLACE, PLACE, 0),
        // Outside
        i(Op::Insert, LIST, OUT, COUNT, 0),
        i(Op::RemoveL, LIST, PLACE, 0, 0),
        i(Op::RemoveL, LIST, COUNT, 0, 0),
        i(Op::RemoveM, NUMBERS, PLACE, 0, 0),
        // Not there
        i(Op::RemoveM, NUMBERS, COUNT, 0, 0),
    ];
    for ins in lists {
        let sizes = [(64, 1), (63, 0), (127, 1), (128, 2)];
        for &(items, steps) in &sizes[..if cfg!(miri) { 1 } else { 4 }] {
            assert_eq!(needs(items, 1, ins), steps, "{ins:?} {items}");
        }
    }
    let texts = [
        i(Op::SplitT, ITEMS, TEXT1, TEXT2, 0),
        i(Op::CodesT, LIST, TEXT1, 0, 0),
        i(Op::FindT, OUT, TEXT1, TEXT2, 0),
        i(Op::CutT, TEXT2, TEXT1, COUNT, 0),
        i(Op::LtT, FLAG, TEXT1, TEXT1, 0),
    ];
    for ins in texts {
        let sizes = [(512, 1), (511, 0), (1023, 1), (1024, 2)];
        for &(bytes, steps) in &sizes[..if cfg!(miri) { 1 } else { 4 }] {
            assert_eq!(needs(1, bytes, ins), steps, "{ins:?} {bytes}");
        }
    }
    // 64 items take 6 turns. These texts are empty.
    let sort = i(Op::SortL, LIST, ITEMS, 0, 0);
    if !cfg!(miri) {
        let sizes = [(1, 0), (16, 1), (15, 0), (64, 6), (65, 6), (96, 9)];
        for (items, steps) in sizes {
            assert_eq!(needs(items, 1, sort), steps, "{items}");
        }
        let numbers = i(Op::SortL, OTHER, LIST, 0, 0);
        assert_eq!((needs(16, 1, numbers), needs(15, 1, numbers)), (1, 0));
    }
    let shorter = i(Op::LtT, FLAG, TEXT1, TEXT2, 0);
    assert_eq!(needs(1, 600, shorter), 0);
}

/// Cleanup reads a long list from its end, in pieces. An insert moves what it hasn't read to where it has been.
#[test]
fn an_insert_while_cleanup_reads_a_list() {
    let make = [
        i(Op::AddIK, 1, 1, 0, 1),
        i(Op::IntT, 2, 1, 0, 0),
        i(Op::Push, 3, 2, 0, 0),
        i(Op::Loop, 4, 0, 0, 0),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    // Changes a list that lasts and that no one else has: the one inside the loop is of this run.
    let main = [
        i(Op::Move, 2, 0, 0, 0),
        i(Op::Insert, 2, 3, 4, 0),
        i(Op::Loop, 5, 1, 0, 1),
        i(Op::Ret, 2, 0, 0, 0),
    ];
    let funcs = vec![
        func(1, Some(TEXTS), &[INT, INT, TEXT, TEXTS, INT], &make),
        func(2, Some(TEXTS), &[TEXTS, INT, TEXTS, INT, TEXT, INT], &main),
    ];
    let module = checked(module(funcs));
    let (length, inserts) = if cfg!(miri) { (10, 10) } else { (100, 300) };
    let all: Vec<_> = (1..=length).map(|n| quoted(&n.to_string())).collect();
    let right = "\"\" ".repeat(inserts) + &all.join(" ");
    for work in if cfg!(miri) { 2..4 } else { 1..40 } {
        let mut vm = Vm::new(module.clone(), Limits { event: 0, ..LIMITS });
        vm.always_clean(Some(work));
        let list = vm.run(0, &[length]).unwrap()[0];
        let list = vm.run(1, &[list, inserts as u64]).unwrap()[0];
        assert_eq!(vm.show(list, TEXTS), format!("[{right}]"), "{work}");
        vm.heap.count();
    }
}

/// On 32-bit targets a script's 64-bit index must never wrap modulo 2^32 and hit item 0.
#[test]
fn indices_past_32_bits_do_not_wrap() {
    const PAIRS: u16 = 18;
    let mut m = module(vec![
        // 0: GetL(list, idx) -> int
        func(
            2,
            Some(INT),
            &[INTS, INT, INT],
            &[i(Op::GetL, 2, 0, 1, 0), i(Op::Ret, 2, 0, 0, 0)],
        ),
        // 1: TryL(list, idx) -> int (returns 99 when missing)
        func(
            2,
            Some(INT),
            &[INTS, INT, INT],
            &[
                i(Op::TryL, 2, 0, 1, 2),
                i(Op::Ret, 2, 0, 0, 0),
                i(Op::Int, 2, 0, 0, 99),
                i(Op::Ret, 2, 0, 0, 0),
            ],
        ),
        // 2: SetL(list, idx, 7) -> list
        func(
            2,
            Some(INTS),
            &[INTS, INT, INT],
            &[
                i(Op::Int, 2, 0, 0, 7),
                i(Op::SetL, 0, 1, 2, 0),
                i(Op::Ret, 0, 0, 0, 0),
            ],
        ),
        // 3: Insert(list, idx, 7) -> list
        func(
            2,
            Some(INTS),
            &[INTS, INT, INT],
            &[
                i(Op::Int, 2, 0, 0, 7),
                i(Op::Insert, 0, 1, 2, 0),
                i(Op::Ret, 0, 0, 0, 0),
            ],
        ),
        // 4: RemoveL(list, idx) -> list
        func(
            2,
            Some(INTS),
            &[INTS, INT],
            &[i(Op::RemoveL, 0, 1, 0, 0), i(Op::Ret, 0, 0, 0, 0)],
        ),
        // 5: KeyM(map, idx) -> text
        func(
            2,
            Some(TEXT),
            &[COUNTS, INT, TEXT],
            &[i(Op::KeyM, 2, 0, 1, 0), i(Op::Ret, 2, 0, 0, 0)],
        ),
        // 6: GetLF(pairs, idx) -> int
        func(
            2,
            Some(INT),
            &[PAIRS, INT, INT],
            &[i(Op::GetLF, 2, 0, 1, 0), i(Op::Ret, 2, 0, 0, 0)],
        ),
        // 7: Each starting at `idx` (loops while next item exists, returns count)
        func(
            2,
            Some(INT),
            &[INTS, INT, INT, INT],
            &[
                i(Op::Jump, 0, 0, 0, 2),
                i(Op::AddIK, 3, 3, 0, 1),
                i(Op::Each, 2, 0, 1, 1),
                i(Op::Ret, 3, 0, 0, 0),
            ],
        ),
        // 8: EachF (fused Each + GetF) starting at `idx`, returns sum of field 0
        func(
            2,
            Some(INT),
            &[PAIRS, INT, PAIR, INT, INT],
            &[
                i(Op::Jump, 0, 0, 0, 3),
                i(Op::GetF, 3, 2, 0, 0),
                i(Op::AddI, 4, 4, 3, 0),
                i(Op::Each, 2, 0, 1, 1),
                i(Op::Ret, 4, 0, 0, 0),
            ],
        ),
        // 9: CutT(text, from, to) -> text
        func(
            3,
            Some(TEXT),
            &[TEXT, INT, INT, TEXT],
            &[i(Op::CutT, 3, 0, 1, 0), i(Op::Ret, 3, 0, 0, 0)],
        ),
        // 10: builds [42], ["k": 42], [Pair { 42, 0.0 }]
        Func {
            inputs: 0,
            lent: vec![],
            results: vec![INTS, COUNTS, PAIRS],
            regs: vec![INT, NUM, TEXT, PAIR, INTS, COUNTS, PAIRS],
            code: vec![
                i(Op::Int, 0, 0, 0, 42),
                i(Op::Text, 2, 0, 0, 3),
                i(Op::New, 3, 0, 0, 0),
                i(Op::Push, 4, 0, 0, 0),
                i(Op::SetM, 5, 2, 0, 0),
                i(Op::Push, 6, 3, 0, 0),
                i(Op::Ret, 4, 0, 0, 0),
            ],
            pauses: false,
            sets: true,
            inside: false,
        },
    ]);
    m.types.push(Type::List(PAIR));
    let mut vm = Vm::new(checked(m), LIMITS);
    let fixtures = vm.run(10, &[]).unwrap();
    let (s_list, s_map, s_pairs) = (vm.add_slot(INTS), vm.add_slot(COUNTS), vm.add_slot(PAIRS));
    vm.set_slot(s_list, fixtures[0]).unwrap();
    vm.set_slot(s_map, fixtures[1]).unwrap();
    vm.set_slot(s_pairs, fixtures[2]).unwrap();
    let text = vm.world.versions[0].texts[0];

    let bad = [1i64 << 32, (1i64 << 32) + 1, -1, i64::MAX, i64::MIN];
    for idx in bad {
        let u = idx.cast_unsigned();
        for f in [0, 2, 3, 4] {
            let list = vm.slot(s_list);
            assert_eq!(
                vm.run(f, &[list, u]).unwrap_err().bug,
                Bug::Range,
                "{f} {idx}"
            );
        }
        let list = vm.slot(s_list);
        assert_eq!(vm.run(1, &[list, u]).unwrap()[0], 99, "TryL {idx}");
        let map = vm.slot(s_map);
        assert_eq!(
            vm.run(5, &[map, u]).unwrap_err().bug,
            Bug::Range,
            "KeyM {idx}"
        );
        let pairs = vm.slot(s_pairs);
        assert_eq!(
            vm.run(6, &[pairs, u]).unwrap_err().bug,
            Bug::Range,
            "GetLF {idx}"
        );
        assert_eq!(
            vm.run(9, &[text, u, u]).unwrap_err().bug,
            Bug::Range,
            "CutT {idx}"
        );
        assert_eq!(
            vm.run(9, &[text, 0, u]).unwrap_err().bug,
            Bug::Range,
            "CutT 0..{idx}"
        );
    }
    // Each / EachF add 1 to `c`: starting at 2^32 - 1 produces 2^32, which must end the loop, not read item 0.
    for start in [(1i64 << 32) - 1, 1i64 << 32, -2, i64::MIN] {
        let u = start.cast_unsigned();
        let list = vm.slot(s_list);
        assert_eq!(vm.run(7, &[list, u]).unwrap()[0], 0, "Each {start}");
        let pairs = vm.slot(s_pairs);
        assert_eq!(vm.run(8, &[pairs, u]).unwrap()[0], 0, "EachF {start}");
    }
}

/// The same for a loop that takes many rows at a time: where it starts in its list, and the places that its body reads.
#[test]
fn many_rows_do_not_wrap() {
    let [list, from, item, sum] = [0, 1, 2, 3];
    let each = [
        i(Op::Jump, 0, 0, 0, 2),
        i(Op::AddI, sum, sum, item, 0),
        i(Op::Each, item, list, from, 1),
        i(Op::Ret, sum, 0, 0, 0),
    ];
    // The first round goes one by one, so only a later one may read too far.
    let [number, end, at] = [4, 5, 6];
    let reads = [
        i(Op::Int, end, 0, 0, 64),
        i(Op::MulI, at, number, from, 0),
        i(Op::GetL, item, list, at, 0),
        i(Op::AddI, sum, sum, item, 0),
        i(Op::Loop, number, end, 0, 1),
        i(Op::Ret, sum, 0, 0, 0),
    ];
    let fills = [
        i(Op::Int, 2, 0, 0, 64),
        i(Op::Push, 0, 1, 0, 0),
        i(Op::Loop, 1, 2, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let module = module(vec![
        func(2, Some(INT), &[INTS, INT, INT, INT], &each),
        func(2, Some(INT), &[INTS, INT, INT, INT, INT, INT, INT], &reads),
        func(0, Some(INTS), &[INTS, INT, INT], &fills),
    ]);
    for least in [None, Some(1)] {
        // A new one each time, because a loop also decides by how the last ones went whether it takes many.
        let run = |func, from: i64| {
            let mut vm = Vm::new(checked(module.clone()), LIMITS);
            let mut is = |op: Do| has_step(&mut vm, op);
            assert!(is(Do::EachMany) && is(Do::LoopMany));
            let slot = vm.add_slot(INTS);
            let filled = vm.run(2, &[]).unwrap()[0];
            vm.set_slot(slot, filled).unwrap();
            vm.many_from(least);
            // What the loop that filled the list left there.
            vm.heap.wait = 0;
            let ran = vm.run(func, &[vm.slot(slot), from.cast_unsigned()]);
            ran.map(|it| it[0]).map_err(|it| it.bug)
        };
        // An `Each` begins with the place after this one.
        assert_eq!((run(0, -1), run(1, 1)), (Ok(2016), Ok(2016)));
        assert_eq!(run(0, i64::MAX), Err(Bug::Overflow));
        for far in [1 << 32, 1 << 40] {
            assert_eq!(run(0, far - 1), Ok(0), "{far}");
            assert_eq!(run(1, far), Err(Bug::Range), "{far}");
        }
    }
}

/// `num` operations (`%`, `floor`, `NumT`, `ReadN`, `ToNum`, `ScaleN`, `MulAddN`) and conversions near 2^63 must give the
/// exact same bits and text on 32-bit and 64-bit targets.
#[test]
fn num_operations_match_across_word_sizes() {
    let m = module(vec![
        // 0: RemN(a, b) -> num
        func(
            2,
            Some(NUM),
            &[NUM, NUM, NUM],
            &[i(Op::RemN, 2, 0, 1, 0), i(Op::Ret, 2, 0, 0, 0)],
        ),
        // 1: Floor(a) -> int
        func(
            1,
            Some(INT),
            &[NUM, INT],
            &[i(Op::Floor, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
        ),
        // 2: NumT(a) -> text
        func(
            1,
            Some(TEXT),
            &[NUM, TEXT],
            &[i(Op::NumT, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
        ),
        // 3: ToNum(a) -> num
        func(
            1,
            Some(NUM),
            &[INT, NUM],
            &[i(Op::ToNum, 1, 0, 0, 0), i(Op::Ret, 1, 0, 0, 0)],
        ),
        // 4: ScaleN(i, n) -> num
        func(
            2,
            Some(NUM),
            &[INT, NUM, NUM],
            &[i(Op::ScaleN, 2, 0, 1, 0), i(Op::Ret, 2, 0, 0, 0)],
        ),
        // 5: MulAddN(a, b, c) -> num
        func(
            3,
            Some(NUM),
            &[NUM, NUM, NUM],
            &[i(Op::MulAddN, 0, 1, 2, 0), i(Op::Ret, 0, 0, 0, 0)],
        ),
        // 6: ReadN(NumT(a)) -> num
        func(
            1,
            Some(NUM),
            &[NUM, TEXT, NUM],
            &[
                i(Op::NumT, 1, 0, 0, 0),
                i(Op::ReadN, 2, 1, 0, 0),
                i(Op::Ret, 2, 0, 0, 0),
            ],
        ),
    ]);
    let mut vm = Vm::new(checked(m), LIMITS);
    for (a, b, want) in [
        (-7.5_f64, 2.0_f64, 0.5_f64),
        (7.5, -2.0, -0.5),
        (-4.0, 2.0, 0.0),
        (4.0, -2.0, -0.0),
        (1e20, 3.0, 1.0),
    ] {
        let got = vm.run(0, &[a.to_bits(), b.to_bits()]).unwrap()[0];
        assert_eq!(got, want.to_bits(), "RemN({a}, {b})");
    }
    // Conversions near ±2^63: -2^63 and next-down from +2^63 succeed; +2^63, next-down from -2^63, inf and NaN overflow.
    let min_f = i64::MIN as f64; // exactly -2^63
    let max_ok = f64::from_bits(0x43df_ffff_ffff_ffff); // 2^63 - 1024, largest f64 < 2^63
    let max_over = 9_223_372_036_854_775_808.0_f64; // +2^63
    let min_over = f64::from_bits(min_f.to_bits() + 1); // -2^63 - 2048
    for (x, want) in [
        (min_f, Ok(i64::MIN)),
        (max_ok, Ok(max_ok as i64)),
        (-0.5, Ok(-1)),
        (0.5, Ok(0)),
        (max_over, Err(Bug::Overflow)),
        (min_over, Err(Bug::Overflow)),
        (f64::INFINITY, Err(Bug::Overflow)),
        (f64::NEG_INFINITY, Err(Bug::Overflow)),
        (f64::NAN, Err(Bug::Overflow)),
    ] {
        let got = vm
            .run(1, &[x.to_bits()])
            .map(|r| r[0].cast_signed())
            .map_err(|f| f.bug);
        assert_eq!(got, want, "Floor({x:?})");
    }
    for (x, want) in [
        (0.0_f64, "0"),
        (-0.0, "-0"),
        (0.1, "0.1"),
        (max_over, "9223372036854776000"),
        (min_f, "-9223372036854776000"),
        (
            f64::from_bits(1),
            "0.000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000005",
        ),
    ] {
        let got = vm.run(2, &[x.to_bits()]).unwrap()[0];
        assert_eq!(vm.heap.str(got), want, "NumT({x:?})");
        let back = vm.run(6, &[x.to_bits()]).unwrap()[0];
        assert_eq!(back, x.to_bits(), "ReadN(NumT({x:?}))");
    }
    for (n, want) in [
        (i64::MIN, min_f.to_bits()),
        (i64::MAX, max_over.to_bits()),
        ((1i64 << 53) + 1, 9_007_199_254_740_992.0_f64.to_bits()),
        ((1i64 << 53) + 3, 9_007_199_254_740_996.0_f64.to_bits()),
    ] {
        assert_eq!(
            vm.run(3, &[n.cast_unsigned()]).unwrap()[0],
            want,
            "ToNum({n})"
        );
    }
    assert_eq!(
        vm.run(4, &[(i64::MAX).cast_unsigned(), 0.5_f64.to_bits()])
            .unwrap()[0],
        4_611_686_018_427_387_904.0_f64.to_bits()
    );
    assert_eq!(
        vm.run(
            5,
            &[1.5_f64.to_bits(), 2.5_f64.to_bits(), (-0.25_f64).to_bits()]
        )
        .unwrap()[0],
        3.5_f64.to_bits()
    );
}

/// A shared list is copied for each push, and then there may be no memory to make the copy longer. Cleanup frees that copy, and the same
/// push would fail again and again, without a step that counts. In Miri it would take many minutes, and it uses memory as other tests do.
#[test]
#[cfg_attr(miri, ignore)]
fn a_copy_that_cannot_grow_ends_the_run() {
    let (say, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let [list, held, number, end] = [0, 1, 2, 3];
        let code = [
            i(Op::NewL, list, 0, 0, 0),
            i(Op::Int, number, 0, 0, 0),
            i(Op::Int, end, 0, 0, 50_000),
            i(Op::Push, list, number, 0, 0),
            i(Op::Move, held, list, 0, 0),
            i(Op::Loop, number, end, 0, 3),
            i(Op::Ret, held, 0, 0, 0),
        ];
        let funcs = vec![func(0, Some(INTS), &[INTS, INTS, INT, INT], &code)];
        let module = checked(module(funcs));
        for bytes in (20_000..60_000).step_by(500) {
            for event in [1 << 10, 1 << 14] {
                let limits = Limits {
                    bytes,
                    event,
                    ..LIMITS
                };
                let end = Vm::new(module.clone(), limits).run(0, &[]).map(|_| ());
                say.send((bytes, event, end.unwrap_err().bug)).unwrap();
            }
        }
    });
    let mut last = None;
    loop {
        match hear.recv_timeout(std::time::Duration::from_secs(60)) {
            Ok((bytes, event, bug)) => {
                assert_eq!(bug, Bug::Memory, "{bytes} bytes, {event} for an event");
                last = Some((bytes, event));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => panic!("it doesn't end after {last:?}"),
        }
    }
    assert!(last.is_some());
}

#[test]
fn the_limit_can_change_between_events() {
    let mut vm = Vm::empty(LIMITS);
    assert_eq!(vm.used(), 0);
    vm.heap.text_from("a lasting value").unwrap();
    let before = vm.used();
    assert!(before >= 15);
    assert_eq!(vm.set_limit(1), before);
    assert_eq!(vm.heap.text_from("one more"), Err(Bug::Memory));
    vm.start_clean();
    while vm.clean(1) {}
    assert_eq!(vm.used(), 0);
    assert_eq!(vm.set_limit(1024), 1024);
    vm.heap.text_from("one more").unwrap();
}
