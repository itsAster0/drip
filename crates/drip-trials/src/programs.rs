//! The five trials as instructions, written by hand. Function 0 is the start and has one input.

use drip_code::{Func, Ins, Module, Op, Record, Type};

/// Every module here has the same types. These are their places in `Module::types`.
const TYPES: [Type; 5] = [
    Type::Int,
    Type::Num,
    Type::List(INT),
    Type::Record(0),
    Type::List(CARD),
];
const INT: u16 = 0;
const NUM: u16 = 1;
const INTS: u16 = 2;
const CARD: u16 = 3;
const CARDS: u16 = 4;

/// The code of one function while it is written.
#[derive(Default)]
struct Body {
    regs: Vec<u16>,
    code: Vec<Ins>,
}

impl Body {
    fn reg(&mut self, of: u16) -> u8 {
        self.regs.push(of);
        (self.regs.len() - 1) as u8
    }

    /// Adds `op a b c`. What an instruction doesn't use is 0. Gives its own place, for `land`.
    fn put(&mut self, op: Op, a: u8, b: u8, c: u8) -> usize {
        self.put_k(op, a, b, c, 0)
    }

    /// The same with a constant or a place to jump to.
    fn put_k(&mut self, op: Op, a: u8, b: u8, c: u8, k: i32) -> usize {
        self.code.push(Ins { op, a, b, c, k });
        self.code.len() - 1
    }

    /// The place of the next instruction.
    fn here(&self) -> i32 {
        self.code.len() as i32
    }

    /// Makes an earlier jump go to the next instruction.
    fn land(&mut self, jump: usize) {
        self.code[jump].k = self.here();
    }

    fn module(self, result: u16, nums: &[f64]) -> Module {
        Module {
            types: TYPES.to_vec(),
            records: vec![Record {
                name: String::new(),
                fields: vec![INT; 3],
            }],
            nums: nums.to_vec(),
            funcs: vec![Func {
                inputs: 1,
                lent: vec![false],
                results: vec![result],
                regs: self.regs,
                code: self.code,
                pauses: false,
                sets: false,
                inside: false,
            }],
            ..Module::default()
        }
    }
}

/// `fib(n)`, which calls itself twice.
pub fn calls() -> Module {
    let mut f = Body::default();
    // The input of a call is right after its result.
    let [n, x, y, input] = [INT; 4].map(|t| f.reg(t));
    let small = f.put_k(Op::JumpLtIK, n, 0, 2, 0);
    f.put_k(Op::AddIK, y, n, 0, -1);
    f.put_k(Op::Call, x, 0, 0, 0);
    f.put_k(Op::AddIK, input, n, 0, -2);
    f.put_k(Op::Call, y, 0, 0, 0);
    f.put(Op::AddI, n, x, y);
    f.land(small);
    f.put(Op::Ret, n, 0, 0);
    f.module(INT, &[])
}

/// `t += i % 7`, n times.
pub fn whole() -> Module {
    let mut f = Body::default();
    let [n, i, x, t] = [INT; 4].map(|t| f.reg(t));
    f.put(Op::Int, i, 0, 0);
    f.put(Op::Int, t, 0, 0);
    let none = f.put_k(Op::JumpLeI, n, i, 0, 0);
    let top = f.here();
    f.put_k(Op::RemIK, x, i, 0, 7);
    f.put(Op::AddI, t, t, x);
    f.put_k(Op::Loop, i, n, 0, top);
    f.land(none);
    f.put(Op::Ret, t, 0, 0);
    f.module(INT, &[])
}

/// `t = t * 0.999 + i * 0.5`, n times. Joined to two instructions and the loop.
pub fn decimals() -> Module {
    let mut f = Body::default();
    let [n, i] = [INT; 2].map(|t| f.reg(t));
    let [x, t, shrink, half] = [NUM; 4].map(|t| f.reg(t));
    f.put_k(Op::Num, shrink, 0, 0, 0);
    f.put_k(Op::Num, half, 0, 0, 1);
    f.put(Op::Int, i, 0, 0);
    f.put_k(Op::Num, t, 0, 0, 2);
    let none = f.put_k(Op::JumpLeI, n, i, 0, 0);
    let top = f.here();
    f.put(Op::ScaleN, x, i, half);
    f.put(Op::MulAddN, t, shrink, x);
    f.put_k(Op::Loop, i, n, 0, top);
    f.land(none);
    f.put(Op::Ret, t, 0, 0);
    f.module(NUM, &[0.999, 0.5, 0.0])
}

/// Makes a list of n numbers, which has to be more than 1, and sorts it by swapping neighbours n times over.
/// Gives the sum of each number times its place, which is largest when they are in order.
pub fn sort() -> Module {
    let mut f = Body::default();
    let [n, round, i, next, x, y, last, t] = [INT; 8].map(|t| f.reg(t));
    let list = f.reg(INTS);

    f.put(Op::NewL, list, 0, 0);
    f.put(Op::Int, i, 0, 0);
    let fill = f.here();
    f.put_k(Op::MulIK, x, i, 0, 7919);
    f.put_k(Op::RemIK, x, x, 0, 1009);
    f.put(Op::Push, list, x, 0);
    f.put_k(Op::Loop, i, n, 0, fill);

    f.put_k(Op::AddIK, last, n, 0, -1);
    f.put(Op::Int, round, 0, 0);
    let again = f.here();
    f.put_k(Op::Int, i, 0, 0, 0);
    let step = f.here();
    f.put_k(Op::AddIK, next, i, 0, 1);
    f.put(Op::GetL, x, list, i);
    f.put(Op::GetL, y, list, next);
    let fine = f.put_k(Op::JumpLeI, x, y, 0, 0);
    f.put(Op::SetL, list, i, y);
    f.put(Op::SetL, list, next, x);
    f.land(fine);
    f.put_k(Op::Loop, i, last, 0, step);
    f.put_k(Op::Loop, round, n, 0, again);

    f.put(Op::Int, t, 0, 0);
    f.put_k(Op::Int, i, 0, 0, -1);
    let start = f.put(Op::Jump, 0, 0, 0);
    let sum = f.here();
    f.put(Op::MulI, x, x, i);
    f.put(Op::AddI, t, t, x);
    f.land(start);
    f.put_k(Op::Each, x, list, i, sum);
    f.put(Op::Ret, t, 0, 0);
    f.module(INT, &[])
}

/// How a sum over the records goes.
#[derive(Clone, Copy)]
pub enum Sum {
    /// `list.sum(x => x.likes)`, which is one instruction.
    Whole,
    /// `for x in list` with `t += x.likes`.
    Each,
    /// The same with `list[i].likes`.
    Place,
}

/// Makes 10,000 records and adds up one field of all of them, n times over. Gives the last sum.
/// The records are made in the same run, so the time of one sum is what a larger n adds.
pub fn fields(how: Sum) -> Module {
    let mut f = Body::default();
    // `New` takes its fields from neighbours: title, body, likes.
    let [n, round, i, count, x, t, title, body, likes] = [INT; 9].map(|t| f.reg(t));
    f.put(Op::Int, round, 0, 0);
    f.put(Op::Int, likes, 0, 0);
    let card = f.reg(CARD);
    let cards = f.reg(CARDS);

    f.put_k(Op::Int, count, 0, 0, 10_000);
    f.put_k(Op::Int, title, 0, 0, 1);
    f.put_k(Op::Int, body, 0, 0, 2);
    f.put(Op::NewL, cards, 0, 0);
    let fill = f.here();
    f.put(Op::New, card, title, 0);
    f.put(Op::Push, cards, card, 0);
    f.put_k(Op::Loop, likes, count, 0, fill);

    let again = f.here();
    match how {
        Sum::Whole => {
            f.put_k(Op::SumF, t, cards, 0, 2);
        }
        Sum::Each => {
            f.put(Op::Int, t, 0, 0);
            f.put_k(Op::Int, i, 0, 0, -1);
            let start = f.put(Op::Jump, 0, 0, 0);
            let step = f.here();
            f.put_k(Op::GetF, x, card, 0, 2);
            f.put(Op::AddI, t, t, x);
            f.land(start);
            f.put_k(Op::Each, card, cards, i, step);
        }
        Sum::Place => {
            f.put(Op::Int, t, 0, 0);
            f.put(Op::Int, i, 0, 0);
            let step = f.here();
            f.put_k(Op::GetLF, x, cards, i, 2);
            f.put(Op::AddI, t, t, x);
            f.put_k(Op::Loop, i, count, 0, step);
        }
    }
    f.put_k(Op::Loop, round, n, 0, again);
    f.put(Op::Ret, t, 0, 0);
    f.module(INT, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_and_ends_are_in_place() {
        let sums = [Sum::Whole, Sum::Each, Sum::Place].map(fields);
        let others = [calls(), whole(), decimals(), sort()];
        for module in others.into_iter().chain(sums) {
            for func in &module.funcs {
                let end = func.code.last().unwrap();
                assert!(matches!(end.op, Op::Ret | Op::Stop));
                for (at, ins) in func.code.iter().enumerate() {
                    let to = ins.k as usize;
                    match ins.op {
                        Op::Loop | Op::Back | Op::Each => assert!(to <= at),
                        Op::Jump | Op::JumpLtIK | Op::JumpLtI | Op::JumpLeI => {
                            assert!(to > at && to < func.code.len());
                        }
                        Op::Num => assert!(to < module.nums.len()),
                        Op::Call => assert!(to < module.funcs.len()),
                        _ => {}
                    }
                }
            }
            drip_code::check(module).unwrap();
        }
    }
}
