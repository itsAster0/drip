//! Four small programs in the interpreter, with cleanup and limits on, next to the same in Rust.

use drip_code::{Func, Ins, Module, Op, Type, check};
use drip_vm::{Limits, Vm};
use std::hint::black_box;
use std::time::{Duration, Instant};

const INT: u16 = 0;
const NUM: u16 = 1;
const INTS: u16 = 2;

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(result: u16, regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs: 1,
        lent: vec![false],
        results: vec![result],
        regs: regs.to_vec(),
        code: code.to_vec(),
        pauses: false,
        sets: true,
        inside: false,
    }
}

fn funcs() -> Vec<Func> {
    let fib = [
        i(Op::JumpLtIK, 0, 0, 2, 6),
        i(Op::AddIK, 2, 0, 0, -1),
        i(Op::Call, 1, 0, 0, 0),
        i(Op::AddIK, 3, 0, 0, -2),
        i(Op::Call, 2, 0, 0, 0),
        i(Op::AddI, 0, 1, 2, 0),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    let whole = [
        i(Op::Int, 1, 0, 0, 0),
        i(Op::Int, 3, 0, 0, 0),
        i(Op::RemIK, 2, 1, 0, 7),
        i(Op::AddI, 3, 3, 2, 0),
        i(Op::Loop, 1, 0, 0, 2),
        i(Op::Ret, 3, 0, 0, 0),
    ];
    // Registers: 0 how many, 1 the list, 2 a number, 3 i, 4 j, 5 the one to move, 6 its neighbour
    let sort = [
        i(Op::NewL, 1, 0, 0, 0),
        i(Op::Int, 2, 0, 0, 0),
        i(Op::Int, 3, 0, 0, 0),
        i(Op::MulIK, 2, 2, 0, 1_103),
        i(Op::AddIK, 2, 2, 0, 12_345),
        i(Op::RemIK, 2, 2, 0, 65_537),
        i(Op::Push, 1, 2, 0, 0),
        i(Op::Loop, 3, 0, 0, 3),
        i(Op::Int, 3, 0, 0, 1),
        i(Op::GetL, 5, 1, 3, 0),
        i(Op::Move, 4, 3, 0, 0),
        // Moves larger ones up by one place.
        i(Op::AddIK, 7, 4, 0, -1),
        i(Op::TryL, 6, 1, 7, 17),
        i(Op::JumpLeI, 6, 5, 0, 17),
        i(Op::SetL, 1, 4, 6, 0),
        i(Op::Move, 4, 7, 0, 0),
        i(Op::Back, 0, 0, 0, 11),
        i(Op::SetL, 1, 4, 5, 0),
        i(Op::Loop, 3, 0, 0, 9),
        i(Op::Int, 4, 0, 0, 200),
        i(Op::GetL, 5, 1, 4, 0),
        i(Op::Ret, 5, 0, 0, 0),
    ];
    let decimals = [
        i(Op::Int, 1, 0, 0, 0),
        i(Op::Num, 4, 0, 0, 2),
        i(Op::Num, 2, 0, 0, 0),
        i(Op::Num, 3, 0, 0, 1),
        i(Op::ScaleN, 5, 1, 3, 0),
        i(Op::MulAddN, 4, 2, 5, 0),
        i(Op::Loop, 1, 0, 0, 4),
        i(Op::Ret, 4, 0, 0, 0),
    ];
    vec![
        func(INT, &[INT; 4], &fib),
        func(INT, &[INT; 4], &whole),
        func(INT, &[INT, INTS, INT, INT, INT, INT, INT, INT], &sort),
        func(NUM, &[INT, INT, NUM, NUM, NUM, NUM], &decimals),
    ]
}

fn fib(n: i64) -> i64 {
    if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
}

fn whole(n: i64) -> i64 {
    let mut t = 0;
    for i in 0..n {
        t += i % 7;
    }
    t
}

fn sort(n: i64) -> i64 {
    let (mut list, mut x) = (Vec::new(), 0);
    for _ in 0..n {
        x = (x * 1_103 + 12_345) % 65_537;
        list.push(x);
    }
    for i in 1..list.len() {
        let (moved, mut j) = (list[i], i);
        while j > 0 && list[j - 1] > moved {
            list[j] = list[j - 1];
            j -= 1;
        }
        list[j] = moved;
    }
    list[200]
}

fn decimals(n: i64) -> f64 {
    let mut t = 0.0;
    for i in 0..n {
        t = t * 0.999 + i as f64 * 0.5;
    }
    t
}

fn best(mut run: impl FnMut() -> u64) -> (Duration, u64) {
    let rounds = (0..15).map(|_| {
        let start = Instant::now();
        let value = run();
        (start.elapsed(), value)
    });
    rounds.min().expect("there are rounds")
}

type Rust = fn(i64) -> u64;

fn main() {
    let module = Module {
        types: vec![Type::Int, Type::Num, Type::List(INT)],
        nums: vec![0.999, 0.5, 0.0],
        funcs: funcs(),
        ..Module::default()
    };
    let limits = Limits {
        steps: 100_000_000,
        depth: 200,
        copies: u64::MAX,
        bytes: 64 << 20,
        event: 1 << 20,
    };
    let mut vm = Vm::new(check(module).expect("a good module"), limits);
    let programs: [(&str, u64, Rust); 4] = [
        ("calls, fib(27)", 27, |n| fib(n) as u64),
        ("t += i % 7, 1,000,000 steps", 1_000_000, |n| {
            whole(n) as u64
        }),
        ("sorting 400 numbers", 400, |n| sort(n) as u64),
        ("t = t*0.999 + i*0.5, 1,000,000 steps", 1_000_000, |n| {
            decimals(n).to_bits()
        }),
    ];
    println!("| Work | Interpreter | Rust | Times slower |\n|---|---|---|---|");
    for (at, (name, n, rust)) in programs.into_iter().enumerate() {
        let (ours, value) = best(|| vm.run(at, &[n]).unwrap()[0]);
        let (theirs, right) = best(|| black_box(rust)(black_box(n as i64)));
        assert_eq!(value, right, "{name}");
        let times = ours.as_secs_f64() / theirs.as_secs_f64();
        println!("| {name} | {ours:.1?} | {theirs:.1?} | {times:.1} |");
    }
}
