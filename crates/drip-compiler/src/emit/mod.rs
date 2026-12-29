//! Makes the module from the IR.

mod far;
mod live;
mod order;
mod registers;
mod select;
mod shapes;
mod slots;

use crate::improve::{Improvement, is_on};
use crate::ir::{self, FuncId, Place};
use crate::lower::types::{BOOL, INT, Types};
use crate::lower::{Said, Tables, Whom};
use crate::ssa::{self, B, Texts, V};
use drip_code::{Given, Input, Ins, Module, Of, Op, Tell, To, Turn, Type as Raw, Was, told};
use far::{Apart, FAR};
use live::{Inputs, Live, can_lend};
use registers::Registers;
use select::{K, Selected};
use std::collections::{BTreeSet, HashMap, HashSet};

/// A way to tell something: to whom, and each input with its number and type.
type Way = (To, Vec<(u16, u16, Says)>);

/// Where an input of a `Tell` comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Says {
    Row,
    Known(ssa::Const),
    Start(u32),
}

/// The tables of constants, each in there once.
#[derive(Default)]
pub struct Consts {
    ints: Vec<i64>,
    nums: Vec<f64>,
    texts: Vec<String>,
    int_at: HashMap<i64, i32>,
    num_at: HashMap<u64, i32>,
    text_at: HashMap<String, i32>,
    /// Each names effects and starts by their places in [`Tables`], until [`used_entries`].
    tells: Vec<Tell>,
    tell_at: HashMap<Way, i32>,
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

    /// The way to do this `Tell` with these values, and those that need a register. What is known goes into the table, and what says no more
    /// than nothing is left out.
    fn tell(
        &mut self,
        tables: &Tables,
        at: usize,
        func: &ssa::Func,
        from: &[V],
        texts: &Texts,
    ) -> (i32, Vec<V>) {
        let tell = &tables.tells[at];
        let (to, thing) = match tell.to {
            Whom::Effect(at) => (To::Effect(at as u32), told::thing(&tables.effects[at].name)),
            Whom::Start(at) => (To::Start(at as u32), None),
        };
        let (mut from, mut row, mut inputs) = (from.iter(), vec![], vec![]);
        let mut before = None;
        for &(at, said) in &tell.inputs {
            let (ty, says) = match said {
                Said::Start(start) => (INT, Says::Start(start as u32)),
                Said::Value(ty) => {
                    let v = *from.next().expect("each has a value");
                    match func.as_const(v) {
                        Some(of) => (ty, Says::Known(of)),
                        None => {
                            row.push(v);
                            (ty, Says::Row)
                        }
                    }
                }
            };
            let nothing = match says {
                Says::Known(ssa::Const::Text(text)) => texts.get(text).is_empty(),
                Says::Known(of) => of.is_zero(),
                Says::Row | Says::Start(_) => false,
            };
            if nothing && thing.is_some_and(|it| it.may_leave_out(at, before)) {
                continue;
            }
            before = Some(at);
            inputs.push((at, ty, says));
        }
        let key = (to, inputs);
        if let Some(&at) = self.tell_at.get(&key) {
            return (at, row);
        }
        let inputs = key.1.iter().map(|&(at, ty, says)| Input {
            at,
            ty,
            given: match says {
                Says::Row => None,
                Says::Start(at) => Some(Given::Start(at)),
                Says::Known(of) => Some(match of {
                    ssa::Const::Zero => Given::Zero,
                    ssa::Const::Int(value) => Given::Int(value),
                    ssa::Const::Num(bits) => Given::Num(f64::from_bits(bits)),
                    ssa::Const::Bool(is) => Given::Bool(is),
                    ssa::Const::Text(at) => Given::Text(self.text(texts.get(at)) as u32),
                }),
            },
        });
        let inputs = inputs.collect();
        self.tells.push(Tell { to, inputs });
        let at = self.tells.len() as i32 - 1;
        self.tell_at.insert(key, at);
        (at, row)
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
    tables: &Tables,
    lent: &Lent,
    consts: Consts,
) -> Module {
    let mut module = Module {
        settings: Default::default(),
        needs: Default::default(),
        exports: vec![],
        types: vec![],
        records: vec![],
        values: vec![],
        scopes: vec![],
        states: vec![],
        shapes: vec![],
        effects: vec![],
        tells: consts.tells,
        starts: vec![],
        sources: vec![],
        groups: vec![],
        was: vec![],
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
    let cases = used_cases(&mut module, types);
    used_entries(&mut module, at, types, tables, &cases);
    used_types(&mut module, at, types, &cases, lent);
    module
}

/// The cases of each type of functions that something makes a value of, by their places in `Types::functions`.
fn used_cases(module: &mut Module, types: &Types) -> Vec<Vec<usize>> {
    let mut used = vec![BTreeSet::new(); types.functions.len()];
    let known: Vec<HashMap<FuncId, usize>> = (types.functions.iter())
        .map(|of| {
            let cases = of.cases.iter().enumerate();
            cases.map(|(at, case)| (case.func, at)).collect()
        })
        .collect();
    let mut made = vec![];
    for func in &mut module.funcs {
        for ins in func.code.iter_mut().filter(|ins| ins.op == Op::NewF) {
            let Raw::Func(of) = types.raw[usize::from(func.regs[usize::from(ins.a)])] else {
                unreachable!("only a function is made here");
            };
            let of = usize::from(of);
            let case = known[of][&(ins.k as usize)];
            used[of].insert(case);
            made.push((ins, of, case));
        }
    }
    let used: Vec<Vec<usize>> = used
        .into_iter()
        .map(|of| of.into_iter().collect())
        .collect();
    for (ins, of, case) in made {
        let place = used[of].binary_search(&case);
        ins.k = place.expect("it was just put in") as i32;
    }
    used
}

/// A function with its instructions chosen, but without registers.
pub struct Chosen {
    func: ssa::Func,
    /// The type of each slot. The first ones are the inputs.
    slots: Vec<u16>,
    code: Selected,
    live: Live,
}

pub fn choose(
    mut func: ssa::Func,
    types: &Types,
    tables: &Tables,
    consts: &mut Consts,
    texts: &Texts,
) -> Chosen {
    order::straighten(&mut func, INT);
    order::split(&mut func, INT, BOOL);
    debug_assert_eq!(ssa::check(&func), Ok(()));
    let order = order::order(&func);
    let mut code = select::select(&mut func, &order, types, tables, consts, texts);
    let inputs = Inputs {
        count: func.inputs,
        inside: func.inside,
    };
    let of = func.values.iter().map(|value| value.ty).collect();
    let slots = slots::slots(inputs, of, &types.raw, &mut code);
    let live = live::live(inputs, &slots, &types.raw, &code);
    Chosen {
        func,
        slots,
        code,
        live,
    }
}

impl Chosen {
    pub fn place(&self) -> Place {
        self.func.place
    }

    pub fn owner(&self) -> Option<crate::typed::Id> {
        self.func.owner
    }

    pub fn looks(&self) -> &[(u16, Place)] {
        &self.func.looks
    }

    pub fn whens(&self) -> &[(u8, Place)] {
        &self.func.whens
    }

    /// The functions of the IR that it needs: those that it calls, and those of its states and of what it starts.
    pub fn needs(&self, tables: &Tables) -> impl Iterator<Item = FuncId> {
        self.code.lows.iter().flat_map(|low| match low.k {
            K::Func(id) | K::Made(id) => vec![id],
            K::Number(at) => tables.funcs(low.op, at as usize),
            K::Tell { of, .. } => tables.funcs(low.op, of),
            // It calls none that nothing makes a value of.
            K::Values(_) | K::Block(_) => vec![],
        })
    }

    fn inputs(&self) -> Inputs {
        Inputs {
            count: self.func.inputs,
            inside: self.func.inside,
        }
    }
}

/// How few registers there are without [`Improvement::Near`]. A function with many inputs has some more.
const FEW: usize = 24;

/// Gives registers to a function. Nothing when it needs too many, which only one can that has hundreds of types or thousands of values at once.
pub fn finish(it: &Chosen, types: &Types, lent: &Lent, own: FuncId) -> Option<Code> {
    let few = (!is_on(Improvement::Near)).then_some(FEW + it.func.inputs);
    for near in few.into_iter().chain([FAR]) {
        let all = |slots: &[u16], code: &Selected, live: &Live, far: &[bool]| {
            let registers = registers::registers(it.func.inputs, slots, code, live, far, near)?;
            let body = Body {
                func: &it.func,
                slots,
                code,
                live,
                registers,
            };
            body.write(types, lent, own)
        };
        if let Some(code) = all(&it.slots, &it.code, &it.live, &[]) {
            return Some(code);
        }
        // Each type has registers of its own, and rows need some next to each other. So it isn't sure how many are enough.
        for room in [near - near / 6, near / 2, near / 4, 0] {
            let Apart {
                slots,
                code,
                live,
                far,
            } = far::apart(it.inputs(), &it.slots, &it.code, &it.live, &types.raw, room);
            if let Some(code) = all(&slots, &code, &live, &far) {
                return Some(code);
            }
        }
    }
    None
}

/// What the instructions of a function are written from.
struct Body<'f> {
    func: &'f ssa::Func,
    slots: &'f [u16],
    code: &'f Selected,
    live: &'f Live,
    registers: Registers,
}

/// One value from register to register.
fn copy(op: Op, to: u16, from: u16) -> Ins {
    if let (Ok(a), Ok(b)) = (u8::try_from(to), u8::try_from(from)) {
        let (c, k) = (0, 0);
        return Ins { op, a, b, c, k };
    }
    let op = match op {
        Op::Take => Op::TakeW,
        Op::Lend => Op::LendW,
        _ => Op::MoveW,
    };
    Ins::wide(op, to, from)
}

impl Body<'_> {
    /// Whether nobody needs this list or map after the instruction, and it is there once. `row` are all that go with it.
    fn is_last(&self, at: usize, slot: V, row: &[V]) -> bool {
        self.live.last.contains(&(at, slot)) && row.iter().filter(|it| **it == slot).count() < 2
    }

    /// Puts a value into another register.
    fn moved(&self, types: &Types, lent: &[bool], at: usize, slot: V, row: &[V]) -> Op {
        let list = can_lend(&types.raw, self.slots[slot.at()]);
        let own = !lent.get(slot.at()).is_some_and(|lent| *lent);
        if list && own && self.is_last(at, slot, row) {
            Op::Take
        } else {
            Op::Move
        }
    }

    fn write(&self, types: &Types, lent: &Lent, own: FuncId) -> Option<Code> {
        let it = self;
        let registers = &self.registers;
        let of = &registers.of;
        let own = &lent.funcs[&own];
        let mut code: Vec<Ins> = vec![];
        let mut places = vec![];
        let mut starts = it.code.starts.iter().peekable();
        let mut start: HashMap<B, usize> = HashMap::new();
        // Where a jump still has to learn its place.
        let mut jumps = vec![];
        for (number, low) in it.code.lows.iter().enumerate() {
            while let Some((block, _)) = starts.next_if(|(_, at)| *at == number) {
                start.insert(*block, code.len());
            }
            if !registers::stays(low, of) {
                continue;
            }
            let register = |slot: Option<V>| {
                let register = slot.map_or(0, |slot| of[slot.at()]);
                u8::try_from(register).unwrap_or(u8::MAX)
            };
            let mut ins = Ins {
                op: low.op,
                a: register(low.a),
                b: register(low.b),
                c: register(low.c) + low.small,
                k: 0,
            };
            if let (Op::Move | Op::Lend, Some(to), Some(from)) = (low.op, low.a, low.b) {
                // One that is only lent is taken all the same when nobody else needs it any more.
                let op = match it.moved(types, own, number, from, &[]) {
                    Op::Take => Op::Take,
                    _ => low.op,
                };
                ins = copy(op, of[to.at()], of[from.at()]);
            }
            // The register that the row starts at.
            let row = match (registers.rows.get(&number), &*low.row) {
                (Some((first, moved)), row) => {
                    let results = low.results();
                    for (place, &slot) in row.iter().enumerate() {
                        if !moved[place] {
                            continue;
                        }
                        let mut op = it.moved(types, own, number, slot, row);
                        let lends = match low.k {
                            K::Func(called) => lent.funcs[&called][place],
                            K::Values(of) => place > 0 && lent.values[of][place - 1],
                            // Others only read what they get.
                            _ => low.is_call() && can_lend(&types.raw, it.slots[slot.at()]),
                        };
                        if lends
                            && op != Op::Take
                            && (own.get(slot.at()) == Some(&true) || of[slot.at()] < *first)
                        {
                            op = Op::Lend;
                        }
                        code.push(copy(op, first + (results + place) as u16, of[slot.at()]));
                        places.push(low.place);
                    }
                    *first
                }
                (None, [one]) => of[one.at()],
                _ => 0,
            };
            let [first, high] = row.to_le_bytes();
            match low.op {
                Op::New | Op::NewF => [ins.b, ins.c] = [first, high],
                Op::CutT => ins.c = first,
                _ if low.is_call() => [ins.a, ins.b] = [first, high],
                _ if low.a.is_none() => ins.a = first,
                _ => {}
            }
            match low.k {
                K::Number(_) if ins.moves().is_some() => {}
                K::Number(k) | K::Tell { at: k, .. } => ins.k = k,
                K::Func(id) | K::Made(id) | K::Values(id) => ins.k = i32::try_from(id).ok()?,
                K::Block(block) => jumps.push((code.len(), block)),
            }
            code.push(ins);
            places.push(low.place);
            for (place, &out) in low.outs.iter().enumerate() {
                let from = row + place as u16;
                let out = out.at();
                if of[out] != from {
                    let list = can_lend(&types.raw, it.slots[out]);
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
            regs: registers.types.clone(),
            code,
            pauses: it.func.pauses,
            sets: it.func.sets,
            inside: it.func.inside,
        };
        let sites = it.func.sites.clone();
        Some(Code {
            func,
            places,
            sites,
        })
    }
}

/// Which inputs each function only reads, so that a caller can lend them.
///
/// An input that isn't needed any more when it's copied, given back or given to a function that wants its own isn't lent: then
/// nothing is shared when the caller doesn't need it any more either.
pub fn lent(funcs: &HashMap<FuncId, Chosen>, types: &Types) -> Lent {
    let mut lent: HashMap<FuncId, Vec<bool>> = HashMap::new();
    // Which inputs go to which input of another function.
    let mut goes: HashMap<(FuncId, usize), Vec<(FuncId, usize)>> = HashMap::new();
    let mut left = vec![];
    for (&id, it) in funcs {
        let inputs = &it.slots[..it.func.inputs];
        let own = inputs.iter().map(|&ty| can_lend(&types.raw, ty)).collect();
        lent.insert(id, own);
        // One that is set or changed again belongs to the function.
        let sets = it.code.lows.iter().flat_map(select::Low::writes);
        left.extend(
            sets.filter(|v| v.at() < it.func.inputs)
                .map(|v| (id, v.at())),
        );
        for &(at, slot) in &it.live.last {
            let low = &it.code.lows[at];
            if slot.at() >= it.func.inputs {
                continue;
            }
            let own = (id, slot.at());
            match low.k {
                K::Func(to) => {
                    let places = low.row.iter().enumerate();
                    for (place, _) in places.filter(|(_, it)| **it == slot) {
                        goes.entry((to, place)).or_default().push(own);
                    }
                }
                // Every case has to take it as its type says.
                K::Values(of) => {
                    let places = low.row.iter().enumerate().skip(1);
                    for (place, _) in places.filter(|(_, it)| **it == slot) {
                        for case in &types.functions[of].cases {
                            let place = types.taken(case) + place - 1;
                            goes.entry((case.func, place)).or_default().push(own);
                        }
                    }
                }
                _ if matches!(low.op, Op::Move | Op::Ret) => left.push(own),
                _ => {}
            }
        }
    }
    while let Some((id, input)) = left.pop() {
        if std::mem::replace(&mut lent.get_mut(&id).expect("it is there")[input], false) {
            left.extend(goes.get(&(id, input)).into_iter().flatten());
        }
    }
    let values = (types.functions.iter())
        .map(|of| {
            let cases = of.cases.iter();
            let cases: Vec<&[bool]> = cases
                .filter_map(|case| Some(&lent.get(&case.func)?[types.taken(case)..]))
                .collect();
            let inputs = of.takes.iter().enumerate();
            inputs
                .map(|(at, &ty)| can_lend(&types.raw, ty) && cases.iter().all(|case| case[at]))
                .collect()
        })
        .collect();
    Lent {
        funcs: lent,
        values,
    }
}

/// See [`lent`].
pub struct Lent {
    pub funcs: HashMap<FuncId, Vec<bool>>,
    /// The same for the types of functions: an input is lent when every case only reads it.
    pub values: Vec<Vec<bool>>,
}

/// Puts in only the states, effects, starts and groups that the code names, and says which of each it means.
fn used_entries(
    module: &mut Module,
    at: &HashMap<FuncId, usize>,
    types: &Types,
    tables: &Tables,
    cases: &[Vec<usize>],
) {
    let func = |id: FuncId| at[&id] as u32;
    // Which states each function reads itself, and what it calls.
    let own: Vec<(Vec<usize>, Vec<usize>)> = module
        .funcs
        .iter()
        .map(|func| {
            let all = |op| -> Vec<usize> {
                let same = func.code.iter().filter(move |ins| ins.op == op);
                same.map(|ins| ins.k as usize).collect()
            };
            let mut calls: Vec<usize> = all(Op::Call);
            // Nothing that is needed early calls one that does something.
            for of in all(Op::CallF) {
                let cases = cases[of].iter();
                let cases = cases.map(|&case| at[&types.functions[of].cases[case].func]);
                calls.extend(cases.filter(|&func| !module.funcs[func].does()));
            }
            (all(Op::GetS), calls)
        })
        .collect();
    let reads = |id: FuncId| {
        let (mut seen, mut left, mut states) = (HashSet::new(), vec![at[&id]], vec![]);
        while let Some(func) = left.pop() {
            if seen.insert(func) {
                states.extend(&own[func].0);
                left.extend(&own[func].1);
            }
        }
        states
    };

    let used = |ops: &[Op]| {
        let all = module.funcs.iter().flat_map(|func| &func.code);
        let all = all.filter(|ins| ops.contains(&ins.op));
        let mut all: Vec<usize> = all.map(|ins| ins.k as usize).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    // A first value comes after those that it reads.
    let mut states = used(&[Op::GetS, Op::SetS, Op::AddS]);
    // The engine needs all of a source.
    let mut sources: Vec<usize> = states
        .iter()
        .filter_map(|&at| tables.states[at].source)
        .collect();
    sources.sort_unstable();
    sources.dedup();
    states.extend(sources.iter().flat_map(|&at| tables.sources[at].states()));
    states.sort_unstable();
    states.dedup();
    let states = after_needs(&states, |at| reads(tables.states[at].first));
    let tells = used(&[Op::Tell]);
    let mut effects = used(&[Op::Ask]);
    effects.extend(tells.iter().filter_map(|&at| match module.tells[at].to {
        To::Effect(effect) => Some(effect as usize),
        To::Start(_) => None,
    }));
    effects.sort_unstable();
    effects.dedup();
    let groups = used(&[Op::Together]);
    // What starts a state again comes after that of the states that it reads. Everything else that runs after an event sees
    // all of them.
    let starts: Vec<usize> = (0..tables.starts.len())
        .filter(|&start| at.contains_key(&tables.starts[start].func))
        .collect();
    let again: Vec<usize> = states
        .iter()
        .filter_map(|&at| tables.states[at].after)
        .collect();
    let again = after_needs(&again, |start| {
        let states = reads(tables.starts[start].func).into_iter();
        states.filter_map(|at| tables.states[at].after).collect()
    });
    let mut starts: Vec<usize> = starts
        .into_iter()
        .filter(|start| !again.contains(start))
        .collect();
    let others = starts.iter().filter(|&&start| !tables.starts[start].after);
    let first = others.count();
    starts.sort_by_key(|&start| tables.starts[start].after);
    starts.splice(first..first, again);

    let olds = states.iter().enumerate();
    module.was = olds
        .flat_map(|(at, &state)| {
            let was = tables.states[state].was.iter();
            was.map(move |old| (at, old))
        })
        .map(|(at, old)| Was {
            of: Of::State(at as u32),
            name: old.name.clone(),
            turn: old.turn.map(|(shape, turn)| Turn {
                shape,
                func: func(turn),
            }),
        })
        .collect();
    module.states = states
        .iter()
        .map(|&at| &tables.states[at])
        .map(|state| drip_code::ScopeState {
            scope: state.scope.map_or(0, |scope| types.kind(scope)),
            name: state.name.clone(),
            means: state.means.clone(),
            saved: state.saved,
            private: state.private,
            place: state.place,
            first: func(state.first),
        })
        .collect();
    module.exports = tables
        .exports
        .iter()
        .filter_map(|exp| {
            let start = starts.iter().position(|&it| it == exp.start)? as u32;
            Some(drip_code::Exported {
                name: exp.name.clone(),
                start,
                inputs: exp.inputs.clone(),
                result: exp.result,
                error: exp.error,
            })
        })
        .collect();
    module.exports.sort_by(|a, b| a.name.cmp(&b.name));
    module.shapes = shapes::used(
        &tables.shapes,
        &mut module.states,
        &mut module.was,
        &mut module.exports,
        func,
    );
    module.effects = effects
        .iter()
        .map(|&at| &tables.effects[at])
        .map(|effect| drip_code::Effect {
            name: effect.name.clone(),
            tells: effect.tells,
            inputs: effect.inputs.clone(),
            results: effect.results.clone(),
        })
        .collect();
    module.tells = tells
        .iter()
        .map(|&at| {
            let mut tell = module.tells[at].clone();
            let place = |all: &[usize], at: u32| {
                let place = all.iter().position(|&it| it == at as usize);
                place.expect("whatever a `Tell` names is there") as u32
            };
            tell.to = match tell.to {
                To::Effect(at) => To::Effect(place(&effects, at)),
                To::Start(at) => To::Start(place(&starts, at)),
            };
            for input in &mut tell.inputs {
                if let Some(Given::Start(at)) = &mut input.given {
                    *at = place(&starts, *at);
                }
            }
            tell
        })
        .collect();
    module.starts = starts
        .iter()
        .map(|&at| &tables.starts[at])
        .map(|start| drip_code::Start {
            name: start.name.clone(),
            func: func(start.func),
            after: start.after,
            every: start.every,
        })
        .collect();
    let place = |all: &[usize], at: usize| {
        let place = all.iter().position(|&it| it == at);
        place.expect("a source goes along with all of its parts") as u32
    };
    module.sources = sources
        .iter()
        .map(|&at| &tables.sources[at])
        .map(|source| drip_code::Source {
            fetch: place(&starts, source.fetch),
            value: place(&states, source.value),
            updated: place(&states, source.updated),
            old: place(&states, source.old),
            loading: place(&states, source.loading),
            error: place(&states, source.error),
            fresh: source.fresh.map(|at| place(&states, at)),
            keep: source.keep.map(|at| place(&states, at)),
            changed: source
                .changed
                .iter()
                .map(|&at| place(&starts, at))
                .collect(),
        })
        .collect();
    module.groups = groups
        .iter()
        .map(|&at| tables.groups[at].iter().map(|&id| func(id)).collect())
        .collect();
    for ins in module.funcs.iter_mut().flat_map(|func| &mut func.code) {
        let all = match ins.op {
            Op::GetS | Op::SetS | Op::AddS => &states,
            Op::Ask => &effects,
            Op::Tell => &tells,
            Op::Single => &starts,
            Op::Together => &groups,
            _ => continue,
        };
        let new = all.iter().position(|&at| at == ins.k as usize);
        ins.k = new.expect("each that is used is there") as i32;
    }
}

/// The same ones, each after those that it needs. In a circle, which the checks refuse, one of them comes too early.
fn after_needs(all: &[usize], needs: impl Fn(usize) -> Vec<usize>) -> Vec<usize> {
    let (mut seen, mut done) = (HashSet::new(), vec![]);
    for &one in all {
        let mut open = vec![(one, false)];
        while let Some((at, ready)) = open.pop() {
            if ready {
                done.push(at);
            } else if all.contains(&at) && seen.insert(at) {
                open.push((at, true));
                open.extend(needs(at).into_iter().map(|at| (at, false)));
            }
        }
    }
    done
}

/// Puts in only the types and kinds of scopes that the code names. They keep their order, so each comes after the ones that it
/// names.
fn used_types(
    module: &mut Module,
    at: &HashMap<FuncId, usize>,
    types: &Types,
    cases: &[Vec<usize>],
    lent: &Lent,
) {
    let mut used = vec![false; types.raw.len()];
    let mut records = vec![false; types.records.len()];
    let mut values = vec![false; types.functions.len()];
    let mut scopes = vec![false; types.scopes.len() + 1];
    let mut left: Vec<u16> = module
        .funcs
        .iter()
        .flat_map(|func| func.regs.iter().chain(&func.results).copied())
        .collect();
    for effect in &module.effects {
        left.extend(effect.inputs.iter().chain(&effect.results));
    }
    let told = module.tells.iter().flat_map(|tell| &tell.inputs);
    left.extend(told.map(|input| input.ty));
    left.extend(module.shapes.iter().flat_map(|shape| &shape.slots));
    let mut kinds: Vec<u16> = module.states.iter().map(|state| state.scope).collect();
    // The others leave a scope in a register.
    let code = module.funcs.iter().flat_map(|func| &func.code);
    let forgets = code.filter(|ins| ins.op == Op::Forget);
    kinds.extend(forgets.map(|ins| ins.k as u16));
    loop {
        // The kind of a scope also needs the one around it and the types of its key.
        while let Some(kind) = kinds.pop() {
            if kind > 0 && !std::mem::replace(&mut scopes[usize::from(kind)], true) {
                let at = usize::from(kind) - 1;
                left.extend(&types.keys[at]);
                kinds.extend(types.outer(types.scopes[at]).map(|outer| types.kind(outer)));
            }
        }
        let Some(ty) = left.pop() else { break };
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
            Raw::Scope(kind) => kinds.push(kind),
            Raw::Func(of) => {
                let of = usize::from(of);
                values[of] = true;
                left.extend(&types.functions[of].takes);
                left.extend(&types.functions[of].gives);
                for &case in &cases[of] {
                    if let Some(record) = types.functions[of].cases[case].takes {
                        records[usize::from(record)] = true;
                        left.extend(&types.records[usize::from(record)]);
                    }
                }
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
    // The app keeps its number.
    scopes[0] = true;
    let (ty_at, record_at, scope_at) = (new(&used), new(&records), new(&scopes));
    let value_at = new(&values);
    let ty = |old: u16| ty_at[usize::from(old)];
    let kind = |old: u16| scope_at[usize::from(old)];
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
            Raw::Scope(of) => Raw::Scope(kind(of)),
            Raw::Func(of) => Raw::Func(value_at[usize::from(of)]),
            same => same,
        })
        .collect();
    module.records = types
        .records
        .iter()
        .zip(&types.names)
        .zip(&records)
        .filter(|(_, used)| **used)
        .map(|((fields, name), _)| drip_code::Record {
            name: name.clone(),
            fields: fields.iter().map(|&of| ty(of)).collect(),
        })
        .collect();
    module.values = (0..values.len())
        .filter(|&of| values[of])
        .map(|of| {
            let functions = &types.functions[of];
            let used = cases[of].iter().map(|&case| &functions.cases[case]);
            let called: Vec<&str> = used.clone().map(|case| &*case.called).collect();
            drip_code::Values {
                // The number of a function in an old value has to mean the same one.
                name: format!("{} {}", functions.name, called.join(", ")),
                inputs: functions.takes.iter().map(|&of| ty(of)).collect(),
                lent: lent.values[of].clone(),
                results: functions.gives.iter().map(|&of| ty(of)).collect(),
                cases: used
                    .map(|case| drip_code::FuncCase {
                        func: at[&case.func] as u32,
                        takes: case.takes.map(|record| record_at[usize::from(record)]),
                    })
                    .collect(),
            }
        })
        .collect();
    module.scopes = types
        .scopes
        .iter()
        .zip(&types.keys)
        .zip(&scopes[1..])
        .filter(|(_, used)| **used)
        .map(|((&scope, key), _)| drip_code::Scope {
            name: types.path(scope),
            parent: types
                .outer(scope)
                .map_or(0, |outer| kind(types.kind(outer))),
            key: key.iter().map(|&of| ty(of)).collect(),
            many: types.is_many(scope),
        })
        .collect();
    let kinds = types.scopes.iter().zip(&scopes[1..]);
    let kinds = kinds.filter(|(_, used)| **used).zip(1..);
    let olds = kinds.flat_map(|((&scope, _), kind)| {
        let was = types.app.decls[types.declared(scope).0].was.iter();
        was.map(move |old| Was {
            of: Of::Scope(kind),
            name: old.name.clone(),
            turn: None,
        })
    });
    module.was.extend(olds);
    for state in &mut module.states {
        state.scope = kind(state.scope);
    }
    for shape in &mut module.shapes {
        for of in &mut shape.slots {
            *of = ty(*of);
        }
    }
    for input in module.tells.iter_mut().flat_map(|tell| &mut tell.inputs) {
        input.ty = ty(input.ty);
    }
    for effect in &mut module.effects {
        for of in effect.inputs.iter_mut().chain(&mut effect.results) {
            *of = ty(*of);
        }
    }
    for func in &mut module.funcs {
        for of in func.regs.iter_mut().chain(&mut func.results) {
            *of = ty(*of);
        }
        for ins in &mut func.code {
            if matches!(ins.op, Op::Open | Op::Forget | Op::Current) {
                ins.k = i32::from(kind(ins.k as u16));
            }
            if ins.op == Op::CallF {
                ins.k = i32::from(value_at[ins.k as usize]);
            }
        }
    }
}
