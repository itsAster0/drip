use crate::heap::{Heap, Kind};
use crate::run::{END, FIRST, Known};
use crate::{Limits, Vm};
use drip_code::{Checked, Func as Code, Ins, Op, Type};

macro_rules! steps {
    ($($op:ident)*) => {
        /// What to do in one step of the interpreter: every instruction, and faster forms of some.
        #[repr(u8)]
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Do {
            $($op,)*
            /// `SumF` of Int and of Num.
            SumI,
            SumN,
            /// `Ret` with one result.
            Ret1,
            /// `AddI`, and then `Ret1` of its sum.
            AddRet,
            /// `JumpLtIK` to a `Ret1`.
            LtRet,
            /// `Each`, and then the `GetF` of its item that it jumps to.
            EachF,
            /// `AddIK`, and then the `Call` after it.
            AddCall,
            /// After the first function.
            End,
        }

        impl From<Op> for Do {
            fn from(op: Op) -> Self {
                match op {
                    $(Op::$op => Do::$op,)*
                    Op::SumF => Do::SumI,
                }
            }
        }
    };
}

// An instruction that is missing here doesn't compile.
steps! {
    Int IntK Num Bool Text Move Take Lend AddI SubI MulI DivI RemI AddIK MulIK RemIK AddN SubN MulN DivN
    RemN ToNum Floor ScaleN MulAddN EqI LtI LeI EqN LtN LeN EqT LtT EqR Not Jump Back JumpIf JumpNot
    JumpLtI JumpLeI JumpLtIK Loop Some Nil JumpNil Call Ret Stop New NoRow GetF SetF NewL LenL GetL TryL
    GetLF Each SetL Push Insert Append RemoveL NewM LenM TryM SetM RemoveM KeyM Join JoinL LenT IntT NumT
    FindT CutT SplitT GetS SetS KeyS Outer Current Open Close Ask Single Together Undo Quit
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
}

pub fn load(module: Checked, limits: Limits) -> Vm {
    let heap = Heap::new(&module, limits.bytes, limits.event);
    let mut code = END.to_vec();
    let mut funcs = Vec::new();
    for func in &module.funcs {
        funcs.push(Func {
            start: code.len() as u32,
        });
        let rewrite = |(at, ins)| rewrite(ins, at, func, &module, &heap);
        code.extend((0..).zip(func.code.iter().copied()).map(rewrite));
    }
    for (at, step) in code.iter_mut().enumerate() {
        if step.op == Do::Call {
            step.k = funcs[step.k as usize].start as i32 - at as i32 - 1;
        }
    }
    // Two in one. The second one stays where it is, because something else may lead to it.
    for at in 0..code.len() - 1 {
        let (step, next) = (code[at], code[at + 1]);
        let target = || code[(at as i32 + step.k + 1) as usize];
        code[at].op = match step.op {
            Do::AddI if next.op == Do::Ret1 && next.a == step.a => Do::AddRet,
            Do::AddIK if next.op == Do::Call => Do::AddCall,
            Do::JumpLtIK if target().op == Do::Ret1 => Do::LtRet,
            Do::Each if target().op == Do::GetF && target().b == step.a => Do::EachF,
            op => op,
        };
    }
    // The way back of a call holds a place in bytes in 32 bits.
    assert!(
        u32::try_from(code.len() * size_of::<Step>()).is_ok(),
        "the module is too large"
    );
    // "Frames" in the contract: a new one starts at most as many registers after that of its caller as the caller has.
    let largest = module.funcs.iter().map(|f| f.regs.len()).max().unwrap_or(0);
    let depth = limits.depth as usize;
    Vm {
        code,
        funcs,
        heap,
        slots: Vec::new(),
        stack: vec![0; depth.saturating_mul(largest).saturating_add(FIRST)],
        known: Known::default(),
        later: 0,
        module,
        limits,
    }
}

/// Puts what the types say into the parts that an instruction doesn't use, so that `run` needs no types.
fn rewrite(mut ins: Ins, at: i32, func: &Code, module: &Checked, heap: &Heap) -> Step {
    let mut op = Do::from(ins.op);
    let types = &module.types;
    let ty = |reg: u8| usize::from(func.regs[usize::from(reg)]);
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
    let item_record = |reg: u8| match types[ty(reg)] {
        Type::List(item) => match types[usize::from(item)] {
            Type::Record(record) => usize::from(record),
            _ => unreachable!("the check wants a list of records here"),
        },
        _ => unreachable!("the check wants a list here"),
    };
    match ins.op {
        Op::Move | Op::Some => ins.c = share(ins.b),
        Op::JumpNil => {
            ins.c = share(ins.a);
            ins.k -= at + 1;
        }
        // Jumps go to the one before, because `run` goes on with the next one from there.
        Op::Jump
        | Op::Back
        | Op::JumpIf
        | Op::JumpNot
        | Op::JumpLtI
        | Op::JumpLeI
        | Op::JumpLtIK
        | Op::Loop
        | Op::TryL
        | Op::Each
        | Op::TryM => ins.k -= at + 1,
        // How far the new frame is after this one, less 1. The check wants it to be at most 256.
        Op::Call => {
            let before = module.funcs[ins.k as usize].before_inputs();
            ins.c = (usize::from(ins.a) + before - 1) as u8;
        }
        Op::Ret if func.results.len() == 1 => op = Do::Ret1,
        Op::Ret => ins.b = func.results.len() as u8,
        Op::New => ins.k = record(ins.a) as i32,
        // The number of the column among those of all records.
        Op::GetF => ins.k += heap.tables[record(ins.b)].first as i32,
        Op::GetLF => ins.k += heap.tables[item_record(ins.b)].first as i32,
        Op::SumF => {
            ins.k += heap.tables[item_record(ins.b)].first as i32;
            if types[ty(ins.a)] == Type::Num {
                op = Do::SumN;
            }
        }
        Op::SetF => {
            ins.c = code(ins.b);
            ins.k += heap.tables[record(ins.a)].first as i32;
        }
        // The empty list and map have no type of their own, and these make a new one from it.
        Op::Push | Op::Insert | Op::Append | Op::SetM | Op::SplitT => ins.k = ty(ins.a) as i32,
        _ => {}
    }
    Step {
        op,
        a: ins.a,
        b: ins.b,
        c: ins.c,
        k: ins.k,
    }
}
