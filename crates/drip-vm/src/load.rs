use crate::heap::{Heap, Kind};
use crate::run::{END, ZEROS};
use crate::{Limits, Vm};
use drip_code::{Checked, Ins, Op, Type};

/// `run` reads and writes a few registers more than it needs, because a fixed number is faster. This many
/// follow the last frame.
pub const SPARE: usize = 16;

macro_rules! steps {
    ($($op:ident)*) => {
        /// What to do in one step of the interpreter: every instruction, and faster forms of some.
        #[repr(u8)]
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Do {
            $($op,)*
            /// A `Call` of a small function, by its number of inputs. `Call` itself is for the others.
            Call0,
            Call1,
            Call2,
            /// `AddIK` and the `Call1` after it that has only this input.
            AddCall1,
            /// `AddI` and the `Ret` of its result after it.
            AddRet,
            /// After the first function.
            End,
        }

        impl From<Op> for Do {
            fn from(op: Op) -> Self {
                match op {
                    $(Op::$op => Do::$op,)*
                }
            }
        }
    };
}

// An instruction that is missing here doesn't compile.
steps! {
    Int IntK Num Bool Text Move AddI SubI MulI DivI RemI AddIK MulIK RemIK AddN SubN MulN DivN ToNum
    Floor ScaleN MulAddN EqI LtI LeI EqN LtN LeN EqT EqR Not Jump Back JumpIf JumpNot JumpLtI
    JumpLeI JumpLtIK Loop Some Nil JumpNil Call Ret RetNone Stop New GetF SetF NewL LenL GetL TryL
    SetL Push RemoveL NewM LenM TryM SetM RemoveM KeyM Join LenT IntT
}

/// An instruction, with what `run` would have to look up in the types.
#[derive(Clone, Copy)]
pub struct Step {
    pub op: Do,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub k: i32,
}

const _: () = assert!(size_of::<Step>() == 8);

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
    let heap = Heap::new(&module, limits.bytes, limits.event);
    let mut code = END.to_vec();
    let mut funcs = Vec::new();
    for func in &module.funcs {
        let kinds = func.regs.iter().map(|&ty| heap.kinds[usize::from(ty)]);
        let regs = func.regs.len().max(1);
        // What `Call` has to know about a function is in the instruction before its first. It never runs.
        code.push(Step {
            op: Do::Stop,
            a: func.inputs,
            b: (regs - 1) as u8,
            c: 0,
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
        if code[at].op == Do::Call {
            let func = &funcs[code[at].k as usize];
            code[at].k = func.start as i32 - at as i32;
            if func.regs - usize::from(func.inputs) <= ZEROS {
                code[at].op = match func.inputs {
                    0 => Do::Call0,
                    1 => Do::Call1,
                    2 => Do::Call2,
                    _ => Do::Call,
                };
            }
        }
    }
    // The second one of a pair stays where it is, because a jump may lead to it.
    for at in 1..code.len() {
        let next = code[at];
        let step = &mut code[at - 1];
        match (step.op, next.op) {
            (Do::AddIK, Do::Call1) if next.b == step.a => step.op = Do::AddCall1,
            (Do::AddI, Do::Ret) if next.a == step.a => step.op = Do::AddRet,
            _ => {}
        }
    }
    let largest = funcs.iter().map(|f| f.regs).max().unwrap_or(0);
    let depth = limits.depth as usize;
    Vm {
        code,
        funcs,
        heap,
        slots: Vec::new(),
        stack: vec![0; depth.saturating_mul(largest + 1).saturating_add(SPARE)],
        later: 0,
        module,
        limits,
    }
}

/// Puts what the types say into the parts that an instruction doesn't use, so that `run` needs no types.
fn rewrite(mut ins: Ins, at: i32, regs: &[u16], types: &[Type], heap: &Heap) -> Step {
    let ty = |reg: u8| usize::from(regs[usize::from(reg)]);
    let code = |reg: u8| heap.kinds[ty(reg)].code();
    // A text never changes, and a record isn't copied, so they need no mark.
    let share = |reg: u8| match heap.kinds[ty(reg)] {
        Kind::Text | Kind::Row(_) => 0,
        kind => kind.code(),
    };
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
        Op::GetF => ins.k += heap.tables[record(ins.b)].first as i32,
        Op::SetF => {
            ins.c = code(ins.b);
            ins.k += heap.tables[record(ins.a)].first as i32;
        }
        // The empty list and map have no type of their own, and these two make a new one from it.
        Op::Push | Op::SetM => ins.k = ty(ins.a) as i32,
        _ => {}
    }
    Step {
        op: ins.op.into(),
        a: ins.a,
        b: ins.b,
        c: ins.c,
        k: ins.k,
    }
}
