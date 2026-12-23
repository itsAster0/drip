use crate::heap::{Heap, Kind};
use crate::run::{INPUTS, ZEROS};
use crate::{Limits, Vm};
use drip_code::{Checked, Ins, Op, Type};

/// `run` reads and writes a few registers more than it needs, because a fixed number is faster. This many
/// follow the last frame.
pub const SPARE: usize = 16;

pub struct Func {
    /// Place of the first instruction in `Vm::code`.
    pub start: u32,
    pub inputs: u8,
    /// 1 to 256.
    pub regs: usize,
    /// The registers that point to memory.
    pub refs: Vec<(u8, Kind)>,
}

pub fn load(module: Checked, limits: Limits) -> Vm {
    let heap = Heap::new(&module, limits.bytes);
    let mut code = Vec::new();
    let mut funcs = Vec::new();
    for func in &module.funcs {
        let kinds = func.regs.iter().map(|&ty| heap.kinds[usize::from(ty)]);
        let regs = func.regs.len().max(1);
        let inputs = usize::from(func.inputs);
        // What `Call` has to know about a function is in the instruction before its first. It never runs.
        code.push(Ins {
            op: Op::Stop,
            a: func.inputs,
            b: (regs - 1) as u8,
            c: u8::from(inputs > INPUTS || regs - inputs > ZEROS),
            k: 0,
        });
        funcs.push(Func {
            start: code.len() as u32,
            inputs: func.inputs,
            regs,
            refs: (0..=255)
                .zip(kinds)
                .filter(|(_, kind)| *kind != Kind::Plain)
                .collect(),
        });
        let rewrite = |(at, ins)| rewrite(ins, at, &func.regs, &module.types, &heap);
        code.extend((0..).zip(func.code.iter().copied()).map(rewrite));
    }
    for at in 0..code.len() {
        if code[at].op == Op::Call {
            code[at].k = funcs[code[at].k as usize].start as i32 - at as i32;
        }
    }
    let largest = funcs.iter().map(|f| f.regs).max().unwrap_or(0);
    let depth = limits.depth as usize;
    Vm {
        code,
        funcs,
        heap,
        stack: vec![0; depth.saturating_mul(largest + 1).saturating_add(SPARE)],
        module,
        limits,
    }
}

/// Puts what the types say into the parts that an instruction doesn't use, so that `run` needs no types.
fn rewrite(mut ins: Ins, at: i32, regs: &[u16], types: &[Type], heap: &Heap) -> Ins {
    let ty = |reg: u8| usize::from(regs[usize::from(reg)]);
    let share = |reg: u8| heap.kinds[ty(reg)].share();
    let record = |reg: u8| match types[ty(reg)] {
        Type::Record(record) => usize::from(record),
        _ => unreachable!("the check wants a record here"),
    };
    match ins.op {
        Op::Move | Op::Some => ins.c = share(ins.b),
        Op::JumpNil => {
            ins.c = share(ins.a);
            ins.k -= at;
        }
        // Jumps count from where they are.
        Op::Jump
        | Op::Back
        | Op::JumpIf
        | Op::JumpNot
        | Op::JumpLtI
        | Op::JumpLeI
        | Op::JumpLtIK
        | Op::Loop
        | Op::TryL
        | Op::TryM => ins.k -= at,
        // The new frame starts after the registers of this one.
        Op::Call => ins.c = (regs.len().max(1) - 1) as u8,
        Op::New => ins.k = record(ins.a) as i32,
        // The number of the column among those of all records.
        Op::GetF => {
            ins.c = share(ins.a);
            ins.k += heap.tables[record(ins.b)].first as i32;
        }
        Op::SetF => {
            ins.c = share(ins.b);
            ins.k += heap.tables[record(ins.a)].first as i32;
        }
        // The empty list and map have no type of their own, and these two make a new one from it.
        Op::Push | Op::SetM => ins.k = ty(ins.a) as i32,
        _ => {}
    }
    ins
}
