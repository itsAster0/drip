//! Makes the module from the IR.

mod order;
mod registers;
mod select;

use crate::ir::{self, Place};
use crate::lower::types::Types;
use drip_code::{Ins, Module, Op, Type as Raw};
use select::K;
use std::collections::HashMap;

/// The tables of constants, each in there once.
#[derive(Default)]
pub struct Consts {
    ints: Vec<i64>,
    nums: Vec<f64>,
    texts: Vec<String>,
    int_at: HashMap<i64, i32>,
    num_at: HashMap<u64, i32>,
    text_at: HashMap<String, i32>,
}

impl Consts {
    fn int(&mut self, value: i64) -> i32 {
        *self.int_at.entry(value).or_insert_with(|| {
            self.ints.push(value);
            self.ints.len() as i32 - 1
        })
    }

    fn num(&mut self, value: f64) -> i32 {
        *self.num_at.entry(value.to_bits()).or_insert_with(|| {
            self.nums.push(value);
            self.nums.len() as i32 - 1
        })
    }

    fn text(&mut self, text: &str) -> i32 {
        if let Some(&at) = self.text_at.get(text) {
            return at;
        }
        self.texts.push(text.to_string());
        let at = self.texts.len() as i32 - 1;
        self.text_at.insert(text.to_string(), at);
        at
    }
}

/// The code of one function. A call still has the number of the function in the IR.
pub struct Code {
    pub func: drip_code::Func,
    /// Where each instruction comes from.
    pub places: Vec<Place>,
}

impl Code {
    /// The functions of the IR that it calls.
    pub fn calls(&self) -> impl Iterator<Item = ir::FuncId> {
        let calls = self.func.code.iter().filter(|ins| ins.op == Op::Call);
        calls.map(|ins| ins.k as usize)
    }
}

/// Puts these functions into a module, with the types that they name.
pub fn module(
    funcs: Vec<drip_code::Func>,
    at: &HashMap<ir::FuncId, usize>,
    types: &Types,
    consts: Consts,
) -> Module {
    let mut module = Module {
        types: vec![],
        records: vec![],
        ints: consts.ints,
        nums: consts.nums,
        texts: consts.texts,
        funcs,
    };
    for ins in module.funcs.iter_mut().flat_map(|func| &mut func.code) {
        if ins.op == Op::Call {
            ins.k = at[&(ins.k as usize)] as i32;
        }
    }
    used_types(&mut module, types);
    module
}

/// Nothing when it needs too many registers.
pub fn function(mut func: ir::Func, types: &Types, consts: &mut Consts) -> Option<Code> {
    order::thread(&mut func);
    let order = order::order(&mut func);
    let chosen = select::select(&mut func, &order, types, consts);
    let registers = registers::registers(&mut func, &chosen, &types.raw)?;
    let of = &registers.of;
    let mut code: Vec<Ins> = vec![];
    let mut places = vec![];
    let mut starts = chosen.starts.iter().peekable();
    let mut start = HashMap::new();
    // Where a jump still has to learn its place.
    let mut jumps = vec![];
    for (number, low) in chosen.lows.iter().enumerate() {
        while let Some((block, _)) = starts.next_if(|(_, at)| *at == number) {
            start.insert(*block, code.len());
        }
        if !registers::stays(low, of) {
            continue;
        }
        let register = |slot: Option<ir::Slot>| slot.map_or(0, |slot| of[slot]);
        let mut ins = Ins {
            op: low.op,
            a: register(low.a),
            b: register(low.b),
            c: register(low.c) + low.small,
            k: 0,
        };
        match (registers.rows.get(&number), &*low.row) {
            (Some((first, moved)), row) => {
                for (place, (&slot, moved)) in row.iter().zip(moved).enumerate() {
                    if *moved {
                        code.push(Ins {
                            op: Op::Move,
                            a: first + place as u8,
                            b: of[slot],
                            c: 0,
                            k: 0,
                        });
                        places.push(low.place);
                    }
                }
                ins.b = *first;
            }
            (None, [one]) => ins.b = of[*one],
            _ => {}
        }
        match low.k {
            K::Number(k) => ins.k = k,
            K::Func(id) => ins.k = i32::try_from(id).ok()?,
            K::Block(block) => jumps.push((code.len(), block)),
        }
        code.push(ins);
        places.push(low.place);
    }
    for (at, block) in jumps {
        let to = start[&block];
        code[at].k = i32::try_from(to).ok()?;
        if code[at].op == Op::Jump && to <= at {
            code[at].op = Op::Back;
        }
    }
    let func = drip_code::Func {
        inputs: u8::try_from(func.inputs).ok()?,
        result: func.result,
        regs: registers.types,
        code,
    };
    Some(Code { func, places })
}

/// Puts in only the types that the code names. They keep their order, so each comes after the ones that it names.
fn used_types(module: &mut Module, types: &Types) {
    let mut used = vec![false; types.raw.len()];
    let mut records = vec![false; types.records.len()];
    let mut left: Vec<u16> = module
        .funcs
        .iter()
        .flat_map(|func| func.regs.iter().chain(&func.result).copied())
        .collect();
    while let Some(ty) = left.pop() {
        if std::mem::replace(&mut used[usize::from(ty)], true) {
            continue;
        }
        match types.raw[usize::from(ty)] {
            Raw::List(of) | Raw::Opt(of) => left.push(of),
            Raw::Map(key, of) => left.extend([key, of]),
            Raw::Record(record) => {
                records[usize::from(record)] = true;
                left.extend(&types.records[usize::from(record)]);
            }
            _ => {}
        }
    }
    let new = |used: &[bool]| -> Vec<u16> {
        let mut count = 0;
        used.iter()
            .map(|&used| {
                count += u16::from(used);
                count.wrapping_sub(1)
            })
            .collect()
    };
    let (ty_at, record_at) = (new(&used), new(&records));
    let ty = |old: u16| ty_at[usize::from(old)];
    module.types = types
        .raw
        .iter()
        .zip(&used)
        .filter(|(_, used)| **used)
        .map(|(raw, _)| match *raw {
            Raw::List(of) => Raw::List(ty(of)),
            Raw::Opt(of) => Raw::Opt(ty(of)),
            Raw::Map(key, of) => Raw::Map(ty(key), ty(of)),
            Raw::Record(record) => Raw::Record(record_at[usize::from(record)]),
            same => same,
        })
        .collect();
    module.records = types
        .records
        .iter()
        .zip(&records)
        .filter(|(_, used)| **used)
        .map(|(fields, _)| fields.iter().map(|&of| ty(of)).collect())
        .collect();
    for func in &mut module.funcs {
        for of in func.regs.iter_mut().chain(&mut func.result) {
            *of = ty(*of);
        }
    }
}
