//! Makes the module from the IR.

mod live;
mod order;
mod registers;
mod select;

use crate::ir::{self, FuncId, Place, Slot};
use crate::lower::types::Types;
use drip_code::{Ins, Module, Op, Type as Raw};
use live::{Live, can_lend};
use select::{K, Selected};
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
    pub sites: Vec<ir::Site>,
}

/// Puts these functions into a module, with the types that they name.
pub fn module(
    funcs: Vec<drip_code::Func>,
    at: &HashMap<FuncId, usize>,
    types: &Types,
    consts: Consts,
) -> Module {
    let mut module = Module {
        types: vec![],
        records: vec![],
        scopes: vec![],
        states: vec![],
        shapes: vec![],
        effects: vec![],
        starts: vec![],
        groups: vec![],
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

/// A function with its instructions chosen, but without registers.
pub struct Chosen {
    func: ir::Func,
    code: Selected,
    live: Live,
}

pub fn choose(mut func: ir::Func, types: &Types, consts: &mut Consts) -> Chosen {
    order::thread(&mut func);
    order::straighten(&mut func);
    let order = order::order(&mut func);
    let mut code = select::select(&mut func, &order, types, consts);
    live::join_copies(&mut func, &mut code, types);
    let live = live::live(&mut func, &code, types);
    Chosen { func, code, live }
}

impl Chosen {
    pub fn place(&self) -> Place {
        self.func.place
    }

    pub fn owner(&self) -> Option<crate::typed::Id> {
        self.func.owner
    }

    /// The functions of the IR that it calls.
    pub fn calls(&self) -> impl Iterator<Item = FuncId> {
        self.code.lows.iter().filter_map(|low| match low.k {
            K::Func(id) => Some(id),
            _ => None,
        })
    }

    /// Whether nobody needs this list or map after the instruction, and it is there once. `row` are all that go with it.
    fn is_last(&self, at: usize, slot: Slot, row: &[Slot]) -> bool {
        self.live.last.contains(&(at, slot)) && row.iter().filter(|it| **it == slot).count() < 2
    }

    /// Puts a value into another register.
    fn moved(&self, types: &Types, lent: &[bool], at: usize, slot: Slot, row: &[Slot]) -> Op {
        let list = can_lend(&types.raw, self.func.slots[slot]);
        let own = !lent.get(slot).is_some_and(|lent| *lent);
        if list && own && self.is_last(at, slot, row) {
            Op::Take
        } else {
            Op::Move
        }
    }
}

/// Which inputs each function only reads, so that a caller can lend them.
///
/// An input that isn't needed any more when it's copied, given back or given to a function that wants its own isn't lent: then
/// nothing is shared when the caller doesn't need it any more either.
pub fn lent(funcs: &HashMap<FuncId, Chosen>, types: &Types) -> HashMap<FuncId, Vec<bool>> {
    let mut lent: HashMap<FuncId, Vec<bool>> = HashMap::new();
    // Which inputs go to which input of another function.
    let mut goes: HashMap<(FuncId, usize), Vec<(FuncId, usize)>> = HashMap::new();
    let mut left = vec![];
    for (&id, it) in funcs {
        let inputs = &it.func.slots[..it.func.inputs];
        let own = inputs.iter().map(|&ty| can_lend(&types.raw, ty)).collect();
        lent.insert(id, own);
        for &(at, slot) in &it.live.last {
            let low = &it.code.lows[at];
            if slot >= it.func.inputs {
                continue;
            }
            match low.k {
                K::Func(to) => {
                    let places = low.row.iter().enumerate();
                    for (place, _) in places.filter(|(_, it)| **it == slot) {
                        goes.entry((to, place)).or_default().push((id, slot));
                    }
                }
                _ if matches!(low.op, Op::Move | Op::Ret) => left.push((id, slot)),
                _ => {}
            }
        }
    }
    while let Some((id, input)) = left.pop() {
        if std::mem::replace(&mut lent.get_mut(&id).expect("it is there")[input], false) {
            left.extend(goes.get(&(id, input)).into_iter().flatten());
        }
    }
    lent
}

/// Gives registers to a function. Nothing when it needs too many.
pub fn finish(
    it: &Chosen,
    types: &Types,
    lent: &HashMap<FuncId, Vec<bool>>,
    own: FuncId,
) -> Option<Code> {
    let registers = registers::registers(&it.func, &it.code, &it.live)?;
    let of = &registers.of;
    let own = &lent[&own];
    let mut code: Vec<Ins> = vec![];
    let mut places = vec![];
    let mut starts = it.code.starts.iter().peekable();
    let mut start = HashMap::new();
    // Where a jump still has to learn its place.
    let mut jumps = vec![];
    for (number, low) in it.code.lows.iter().enumerate() {
        while let Some((block, _)) = starts.next_if(|(_, at)| *at == number) {
            start.insert(*block, code.len());
        }
        if !registers::stays(low, of) {
            continue;
        }
        let register = |slot: Option<Slot>| slot.map_or(0, |slot| of[slot]);
        let mut ins = Ins {
            op: low.op,
            a: register(low.a),
            b: register(low.b),
            c: register(low.c) + low.small,
            k: 0,
        };
        if let (Op::Move, Some(from)) = (low.op, low.b) {
            ins.op = it.moved(types, own, number, from, &[]);
        }
        let copy = |op, a, b| Ins {
            op,
            a,
            b,
            c: 0,
            k: 0,
        };
        // The register that the row starts at.
        let row = match (registers.rows.get(&number), &*low.row) {
            (Some((first, moved)), row) => {
                let results = if low.op == Op::Call {
                    low.outs.len().max(1)
                } else {
                    0
                };
                for (place, &slot) in row.iter().enumerate() {
                    if !moved[place] {
                        continue;
                    }
                    let mut op = it.moved(types, own, number, slot, row);
                    if let K::Func(called) = low.k
                        && lent[&called][place]
                        && op != Op::Take
                        && (own.get(slot) == Some(&true) || of[slot] < *first)
                    {
                        op = Op::Lend;
                    }
                    code.push(copy(op, first + (results + place) as u8, of[slot]));
                    places.push(low.place);
                }
                *first
            }
            (None, [one]) => of[*one],
            _ => 0,
        };
        match low.op {
            Op::New => ins.b = row,
            Op::Call | Op::Ret => ins.a = row,
            _ => {}
        }
        match low.k {
            K::Number(k) => ins.k = k,
            K::Func(id) => ins.k = i32::try_from(id).ok()?,
            K::Block(block) => jumps.push((code.len(), block)),
        }
        code.push(ins);
        places.push(low.place);
        for (place, &out) in low.outs.iter().enumerate() {
            let from = row + place as u8;
            if of[out] != from {
                let list = can_lend(&types.raw, it.func.slots[out]);
                code.push(copy(if list { Op::Take } else { Op::Move }, of[out], from));
                places.push(low.place);
            }
        }
    }
    for (at, block) in jumps {
        let to = start[&block];
        code[at].k = i32::try_from(to).ok()?;
        if code[at].op == Op::Jump && to <= at {
            code[at].op = Op::Back;
        }
    }
    let func = drip_code::Func {
        inputs: u8::try_from(it.func.inputs).ok()?,
        lent: own.clone(),
        results: it.func.results.clone(),
        regs: registers.types,
        code,
        pauses: false,
        sets: true,
        inside: false,
    };
    let sites = it.func.sites.clone();
    Some(Code {
        func,
        places,
        sites,
    })
}

/// Puts in only the types that the code names. They keep their order, so each comes after the ones that it names.
fn used_types(module: &mut Module, types: &Types) {
    let mut used = vec![false; types.raw.len()];
    let mut records = vec![false; types.records.len()];
    let mut left: Vec<u16> = module
        .funcs
        .iter()
        .flat_map(|func| func.regs.iter().chain(&func.results).copied())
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
        .map(|(fields, _)| drip_code::Record {
            name: String::new(),
            fields: fields.iter().map(|&of| ty(of)).collect(),
        })
        .collect();
    for func in &mut module.funcs {
        for of in func.regs.iter_mut().chain(&mut func.results) {
            *of = ty(*of);
        }
    }
}
