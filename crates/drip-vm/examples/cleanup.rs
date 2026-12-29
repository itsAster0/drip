//! How long cleanup stops the script, with everything still in use: records of 8 fields, three of them texts, in a list in
//! a slot. And two chains of records that only lead to one another.
//! `cargo run --release -p drip-vm --example cleanup`

use drip_code::{Func, Ins, Module, Op, Record, Type, check};
use drip_vm::{Limits, Vm};
use std::time::Instant;

const INT: u16 = 0;
const NUM: u16 = 1;
const TEXT: u16 = 2;
const ITEM: u16 = 3;
const ITEMS: u16 = 4;
const NODE: u16 = 5;
const MAYBE: u16 = 6;
const NODES: u16 = 7;

/// The work of a piece. An engine can choose any.
const PIECE: usize = 40_000;
const ALL: usize = usize::MAX;

const LIMITS: Limits = Limits {
    steps: 1 << 40,
    depth: 10,
    copies: u64::MAX,
    bytes: 1 << 30,
    event: 1 << 20,
};

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: u8, result: Option<u16>, regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs,
        lent: regs[..inputs.into()]
            .iter()
            .map(|&ty| ty == ITEMS)
            .collect(),
        results: result.into_iter().collect(),
        regs: regs.to_vec(),
        code: code.to_vec(),
        pauses: false,
        sets: true,
        inside: false,
    }
}

fn main() {
    // How many of them, or a list of them, always comes in register 0.
    let make = [
        i(Op::Int, 4, 0, 0, 0),
        i(Op::Int, 5, 0, 0, 0),
        i(Op::Num, 6, 0, 0, 0),
        i(Op::Num, 7, 0, 0, 0),
        i(Op::Int, 8, 0, 0, 0),
        i(Op::NewL, 10, 0, 0, 0),
        i(Op::Int, 11, 0, 0, 0),
        i(Op::IntT, 1, 11, 0, 0),
        i(Op::IntT, 2, 11, 0, 0),
        i(Op::IntT, 3, 11, 0, 0),
        i(Op::New, 9, 1, 0, 0),
        i(Op::Push, 10, 9, 0, 0),
        i(Op::Loop, 11, 0, 0, 7),
        i(Op::Ret, 10, 0, 0, 0),
    ];
    let make_regs = [
        INT, TEXT, TEXT, TEXT, INT, INT, NUM, NUM, INT, ITEM, ITEMS, INT,
    ];
    // The same records in a mixed order, because those of a real app don't lie next to each other either.
    let mix = [
        i(Op::NewL, 1, 0, 0, 0),
        i(Op::Int, 2, 0, 0, 0),
        i(Op::LenL, 3, 0, 0, 0),
        i(Op::MulIK, 4, 2, 0, 61_803),
        i(Op::RemI, 4, 4, 3, 0),
        i(Op::GetL, 5, 0, 4, 0),
        i(Op::Push, 1, 5, 0, 0),
        i(Op::Loop, 2, 3, 0, 3),
        i(Op::Ret, 1, 0, 0, 0),
    ];
    // Gives each record a new text, so that an old one is left over.
    let change = [
        i(Op::Int, 3, 0, 0, 0),
        i(Op::TryL, 1, 0, 3, 6),
        i(Op::IntT, 2, 3, 0, 0),
        i(Op::SetF, 1, 2, 0, 1),
        i(Op::AddIK, 3, 3, 0, 1),
        i(Op::Back, 0, 0, 0, 1),
        i(Op::Ret, 0, 0, 0, 0),
    ];
    // Each record leads to the one before it in the table.
    let back = [
        i(Op::Nil, 1, 0, 0, 0),
        i(Op::Int, 3, 0, 0, 0),
        i(Op::New, 2, 1, 0, 0),
        i(Op::Some, 1, 2, 0, 0),
        i(Op::Loop, 3, 0, 0, 2),
        i(Op::Ret, 2, 0, 0, 0),
    ];
    // The records of a list, in a mixed order.
    let mixed = [
        i(Op::Nil, 1, 0, 0, 0),
        i(Op::Int, 3, 0, 0, 0),
        i(Op::NewL, 4, 0, 0, 0),
        i(Op::Int, 5, 0, 0, 0),
        i(Op::New, 2, 1, 0, 0),
        i(Op::Push, 4, 2, 0, 0),
        i(Op::Loop, 3, 0, 0, 4),
        i(Op::Int, 3, 0, 0, 0),
        i(Op::GetL, 2, 4, 5, 0),
        i(Op::SetF, 2, 1, 0, 0),
        i(Op::Some, 1, 2, 0, 0),
        i(Op::AddIK, 5, 5, 0, 61_803),
        i(Op::RemI, 5, 5, 0, 0),
        i(Op::Loop, 3, 0, 0, 8),
        i(Op::Ret, 2, 0, 0, 0),
    ];
    let module = Module {
        types: vec![
            Type::Int,
            Type::Num,
            Type::Text,
            Type::Record(0),
            Type::List(ITEM),
            Type::Record(1),
            Type::Opt(NODE),
            Type::List(NODE),
        ],
        records: [vec![TEXT, TEXT, TEXT, INT, INT, NUM, NUM, INT], vec![MAYBE]]
            .map(|fields| Record {
                name: String::new(),
                fields,
            })
            .into(),
        ints: vec![],
        nums: vec![0.0],
        texts: vec![],
        funcs: vec![
            func(1, Some(ITEMS), &make_regs, &make),
            func(1, Some(ITEMS), &[ITEMS, ITEMS, INT, INT, INT, ITEM], &mix),
            func(1, None, &[ITEMS, ITEM, TEXT, INT], &change),
            func(1, Some(NODE), &[INT, MAYBE, NODE, INT], &back),
            func(1, Some(NODE), &[INT, MAYBE, NODE, INT, NODES, INT], &mixed),
        ],
        ..Module::default()
    };
    let checked = check(module).unwrap();
    let new = || Vm::new(checked.clone(), LIMITS);
    println!(
        "Median and longest in µs of      a whole cleanup |       all its pieces |            one piece"
    );
    for count in [1_000, 10_000, 100_000] {
        let mut vm = new();
        let slot = vm.add_slot(ITEMS);
        let list = vm.run(0, &[count]).unwrap()[0];
        let list = vm.run(1, &[list]).unwrap()[0];
        vm.set_slot(slot, list).unwrap();
        time(&mut vm, &format!("{count} records"), |_| {});
        time(&mut vm, &format!("and {count} texts to free"), |vm| {
            vm.run(2, &[vm.slot(slot)]).unwrap();
        });
    }
    for (name, func) in [("chain of 100000", 3), ("in a mixed order", 4)] {
        let mut vm = new();
        let slot = vm.add_slot(NODE);
        let last = vm.run(func, &[100_000]).unwrap()[0];
        vm.set_slot(slot, last).unwrap();
        time(&mut vm, name, |_| {});
    }
}

fn time(vm: &mut Vm, name: &str, before: impl Fn(&mut Vm)) {
    let mut times = [const { Vec::new() }; 3];
    for round in 0..100 {
        // The texts change places with those they replace, so each of the two has to come first half of the time.
        for turn in 0..2 {
            let (work, all) = [(ALL, 0), (PIECE, 1)][(turn + round) % 2];
            vm.always_clean(Some(ALL));
            vm.clean(ALL);
            vm.always_clean(None);
            before(vm);
            vm.always_clean(Some(ALL));
            let start = Instant::now();
            let mut last = 0;
            loop {
                let more = vm.clean(work);
                let now = start.elapsed().as_nanos();
                if work == PIECE {
                    times[2].push(now - last);
                }
                last = now;
                if !more {
                    break;
                }
            }
            times[all].push(last);
        }
    }
    let shown = times.map(|mut times| {
        times.sort_unstable();
        let show = |at: usize| times[at] as f64 / 1e3;
        format!(
            "{:>10.1} {:>10.1}",
            show(times.len() / 2),
            show(times.len() - 1)
        )
    });
    println!("{name:>26} {}", shown.join(" |"));
}
