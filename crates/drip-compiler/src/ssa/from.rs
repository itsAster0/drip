//! From slots that are set again and again to values that are made once.
//!
//! A slot that is set in one place is that value. For the others, a block that is reached on several ways takes the value of the slot,
//! and only when somebody reads it there.

use super::*;
use crate::ir::{self, Slot};
use crate::lower::types::Types;
use drip_code::Type as Raw;

const NONE: V = V(u32::MAX);
const NO: u32 = u32::MAX;

/// A block of the new function, before it has steps.
#[derive(Default)]
struct Plan {
    /// The block that it comes from. The others only hand something on.
    of: Option<ir::BlockId>,
    /// The slots that the end of the block before sets.
    front: Vec<Slot>,
    /// The slots that it takes after that, by their number.
    takes: Vec<u32>,
    before: Vec<usize>,
}

struct Make<'a, 't> {
    func: Func,
    types: &'a Types<'t>,
    texts: &'a mut Texts,
    slots: Vec<u16>,
    plans: Vec<Plan>,
    /// The value of each slot that is set in one place.
    one: Vec<V>,
    /// The number of each slot that is set in several.
    many: Vec<u32>,
    /// The slot of each number.
    slot_of: Vec<Slot>,
    /// What the slots with a number are at the start and at the end of each block, as far as that was asked.
    starts: Vec<V>,
    ends: Vec<V>,
    /// All that blocks take: the block, the number of the slot.
    taken: Vec<(usize, u32)>,
}

pub fn from(draft: ir::Func, types: &Types, texts: &mut Texts) -> Func {
    let ir::Func {
        place,
        owner,
        sites,
        inputs,
        inside,
        pauses,
        sets,
        tells,
        results,
        slots,
        looks,
        whens,
        with: _,
        mut blocks,
    } = draft;
    let (plans, to) = plan(&mut blocks);
    let how_often = how_often(&blocks, &plans, inputs, slots.len());
    let mut slot_of = vec![];
    let many: Vec<u32> = (0..slots.len())
        .map(|slot| {
            if how_often[slot] < 2 {
                return NO;
            }
            slot_of.push(slot);
            slot_of.len() as u32 - 1
        })
        .collect();
    let mut func = Func {
        place,
        owner,
        sites,
        inputs,
        inside,
        pauses,
        sets,
        tells,
        results,
        looks,
        whens,
        values: vec![],
        steps: vec![],
        blocks: vec![],
        pool: vec![],
        consts: HashMap::new(),
    };
    for plan in &plans {
        let of = plan.of.unwrap_or(plan.before.first().copied().unwrap_or(0));
        let place = plans[of.min(plans.len() - 1)]
            .of
            .map_or(place, |of| blocks[of].place);
        func.block(plan.of.map_or(place, |of| blocks[of].place));
    }
    let room = plans.len() * slot_of.len();
    let mut make = Make {
        func,
        types,
        texts,
        one: vec![NONE; slots.len()],
        slots,
        plans,
        many,
        slot_of,
        starts: vec![NONE; room],
        ends: vec![NONE; room],
        taken: vec![],
    };
    for slot in 0..inputs {
        let v = make.func.value(make.slots[slot], Def::Input);
        make.set(0, slot, v);
    }
    let mut done = vec![];
    for at in 0..make.plans.len() {
        done.push(make.block(at, &mut blocks));
    }
    // What a block takes, the ones before it have to give. That can need more of what those take.
    let mut next = 0;
    while let Some(&(at, slot)) = make.taken.get(next) {
        next += 1;
        for before in make.plans[at].before.clone() {
            make.at_end(before, slot);
        }
    }
    for (at, end) in done.into_iter().enumerate() {
        make.edges(at, end, &to);
    }
    let mut func = make.func;
    super::simplify::drop_params(&mut func);
    func
}

/// The new blocks, in an order where each comes after one that goes to it. Also the number of the new block for each edge: by the old block and
/// the place among its edges.
type To = HashMap<(ir::BlockId, usize), usize>;

fn plan(blocks: &mut [ir::Block]) -> (Vec<Plan>, To) {
    let mut before = vec![0; blocks.len()];
    let mut order = vec![];
    let mut seen = vec![false; blocks.len()];
    seen[0] = true;
    // The first round only looks which blocks can be reached, and from where.
    let mut open = vec![(0, next_of(&mut blocks[0].end), 0)];
    while let Some((block, next, at)) = open.last_mut() {
        if let Some(&to) = next.get(*at) {
            *at += 1;
            before[to] += 1;
            if !std::mem::replace(&mut seen[to], true) {
                open.push((to, next_of(&mut blocks[to].end), 0));
            }
        } else {
            order.push(*block);
            open.pop();
        }
    }
    order.reverse();

    // Nothing may go back to the first one.
    let mut plans: Vec<Plan> = vec![];
    let mut place = vec![usize::MAX; blocks.len()];
    let extra = usize::from(before[0] > 0);
    if extra > 0 {
        plans.push(Plan::default());
    }
    for &block in &order {
        place[block] = plans.len();
        plans.push(Plan {
            of: Some(block),
            ..Plan::default()
        });
    }
    if extra > 0 {
        plans[1].before.push(0);
    }
    let mut to = To::new();
    if extra > 0 {
        to.insert((usize::MAX, 0), 1);
    }
    for &block in &order {
        for (at, next) in next_of(&mut blocks[block].end).into_iter().enumerate() {
            let gives = gives(&blocks[block].end, at);
            let mut from = place[block];
            let mut target = place[next];
            let counts = matches!(blocks[block].end, ir::End::Loop { .. });
            if !gives.is_empty() && !counts && before[next] > 1 {
                // Others go there too, and know nothing of this value.
                plans.push(Plan {
                    front: gives,
                    before: vec![from],
                    ..Plan::default()
                });
                to.insert((block, at), plans.len() - 1);
                from = plans.len() - 1;
                target = place[next];
                to.insert((usize::MAX, from), target);
            } else {
                if !gives.is_empty() {
                    plans[target].front = gives;
                }
                to.insert((block, at), target);
            }
            plans[target].before.push(from);
        }
    }
    (plans, to)
}

/// Where the end of a block goes, as [`End::edges`] has them.
fn next_of(end: &mut ir::End) -> Vec<ir::BlockId> {
    match *end {
        ir::End::Jump(to) => vec![to],
        ir::End::If { yes, no, .. } => vec![no, yes],
        ir::End::Nil { there, missing, .. } | ir::End::Find { there, missing, .. } => {
            vec![missing, there]
        }
        ir::End::Each { again, done, .. } | ir::End::Loop { again, done, .. } => vec![again, done],
        ir::End::Give(_) | ir::End::Stop(_) | ir::End::Quit => vec![],
    }
}

/// The slots that the end sets on this way.
fn gives(end: &ir::End, at: usize) -> Vec<Slot> {
    match (end, at) {
        (ir::End::Nil { value, .. } | ir::End::Find { value, .. }, 1) => vec![*value],
        (ir::End::Each { at, value, .. }, 0) => vec![*value, *at],
        (ir::End::Loop { at, .. }, 0) => vec![*at],
        _ => vec![],
    }
}

/// In how many places each slot is set.
fn how_often(blocks: &[ir::Block], plans: &[Plan], inputs: usize, slots: usize) -> Vec<u32> {
    let mut often = vec![0; slots];
    often[..inputs].fill(1);
    for plan in plans {
        plan.front.iter().for_each(|&slot| often[slot] += 1);
        let steps = plan.of.iter().flat_map(|&of| &blocks[of].steps);
        let outs = steps.flat_map(|step| &step.out);
        outs.for_each(|&slot| often[slot] += 1);
    }
    often
}

impl Make<'_, '_> {
    fn place(&self, block: usize, number: u32) -> usize {
        block * self.slot_of.len() + number as usize
    }

    fn set(&mut self, block: usize, slot: Slot, v: V) {
        match self.many[slot] {
            NO => self.one[slot] = v,
            number => {
                let at = self.place(block, number);
                self.ends[at] = v;
            }
        }
    }

    fn read(&mut self, block: usize, slot: Slot) -> V {
        match self.many[slot] {
            NO if self.one[slot] == NONE => self.nothing(slot),
            NO => self.one[slot],
            number => self.at_end(block, number),
        }
    }

    /// Lowering sets each slot before it reads it.
    fn nothing(&mut self, slot: Slot) -> V {
        debug_assert!(false, "slot {slot} is read before it is set");
        self.zero(self.slots[slot])
    }

    fn zero(&mut self, ty: u16) -> V {
        let of = match self.types.raw[usize::from(ty)] {
            Raw::Int => Const::Int(0),
            Raw::Num => Const::Num(0),
            Raw::Bool => Const::Bool(false),
            Raw::Text => Const::Text(self.texts.add("")),
            _ => Const::Zero,
        };
        self.func.constant(ty, of)
    }

    /// What the slot with this number is at the end of a block, or after what the block did up to now.
    fn at_end(&mut self, block: usize, number: u32) -> V {
        let at = self.place(block, number);
        if self.ends[at] == NONE {
            self.ends[at] = self.at_start(block, number);
        }
        self.ends[at]
    }

    fn at_start(&mut self, block: usize, number: u32) -> V {
        let mut way = vec![];
        let mut now = block;
        let v = loop {
            let at = self.place(now, number);
            if self.starts[at] != NONE {
                break self.starts[at];
            }
            way.push(at);
            match *self.plans[now].before {
                [] => break self.nothing(self.slot_of[number as usize]),
                [before] => {
                    let end = self.ends[self.place(before, number)];
                    if end != NONE {
                        break end;
                    }
                    now = before;
                }
                _ => {
                    let ty = self.slots[self.slot_of[number as usize]];
                    self.plans[now].takes.push(number);
                    self.taken.push((now, number));
                    break self.func.param(B(now as u32), ty);
                }
            }
        };
        way.into_iter().for_each(|at| self.starts[at] = v);
        v
    }

    /// Makes the steps of a block, and gives its end with the values that it reads.
    fn block(&mut self, at: usize, blocks: &mut [ir::Block]) -> Option<(ir::BlockId, End)> {
        for slot in self.plans[at].front.clone() {
            let v = self.func.param(B(at as u32), self.slots[slot]);
            match self.many[slot] {
                NO => self.one[slot] = v,
                number => {
                    let place = self.place(at, number);
                    self.starts[place] = v;
                }
            }
        }
        let of = self.plans[at].of?;
        for step in std::mem::take(&mut blocks[of].steps) {
            self.step(at, step);
        }
        let edge = Edge {
            to: B(0),
            with: List::NONE,
        };
        let end = match &blocks[of].end {
            ir::End::Jump(_) => End::Jump(edge),
            ir::End::If { test, .. } => End::If {
                test: self.read(at, *test),
                yes: edge,
                no: edge,
            },
            ir::End::Nil { of, .. } => End::Nil {
                of: self.read(at, *of),
                there: edge,
                missing: edge,
            },
            ir::End::Find {
                op, of, at: place, ..
            } => End::Find {
                op: *op,
                of: self.read(at, *of),
                at: self.read(at, *place),
                there: edge,
                missing: edge,
            },
            ir::End::Each { of, at: place, .. } => End::Each {
                of: self.read(at, *of),
                at: self.read(at, *place),
                again: edge,
                done: edge,
            },
            ir::End::Loop { at: place, to, .. } => End::Loop {
                at: self.read(at, *place),
                to: self.read(at, *to),
                again: edge,
                done: edge,
            },
            ir::End::Give(values) => {
                let values: Vec<V> = values.iter().map(|&slot| self.read(at, slot)).collect();
                End::Give(self.func.add_list(&values))
            }
            ir::End::Stop(why) => End::Stop(*why),
            ir::End::Quit => End::Quit,
        };
        Some((of, end))
    }

    fn step(&mut self, at: usize, step: ir::Step) {
        use ir::What as Old;
        let mut from: Vec<V> = step.from.iter().map(|&slot| self.read(at, slot)).collect();
        let ty = step.out.first().map(|&out| self.slots[out]);
        let known = match &step.what {
            Old::Int(value) => Some(Const::Int(*value)),
            Old::Num(value) => Some(Const::Num(value.to_bits())),
            Old::Bool(value) => Some(Const::Bool(*value)),
            Old::Text(text) => Some(Const::Text(self.texts.add(text))),
            _ => None,
        };
        let v = match (&step.what, known, ty) {
            (_, Some(of), Some(ty)) => Some(self.func.constant(ty, of)),
            (Old::Zero, _, Some(ty)) => Some(self.zero(ty)),
            (Old::Copy, ..) => Some(from[0]),
            _ => None,
        };
        if let Some(v) = v {
            return self.set(at, step.out[0], v);
        }
        let what = match step.what {
            Old::Do(op) => What::Do(op),
            Old::Change(op) => What::Change(op),
            Old::Call(id) => What::Call(id as u32),
            Old::Value(id) => What::Value(id as u32),
            Old::CallValue(of) => What::CallValue(of as u32),
            Old::New(fields) => {
                let Some(Raw::Record(record)) = ty.map(|ty| self.types.raw[usize::from(ty)]) else {
                    unreachable!("only a record is made from fields");
                };
                let types = &self.types.records[usize::from(record)];
                let mut all: Vec<V> = types.iter().map(|&ty| self.zero(ty)).collect();
                for (at, v) in fields.iter().zip(from) {
                    all[usize::from(*at)] = v;
                }
                from = all;
                What::New
            }
            Old::Get(at) => What::Get(at),
            Old::Sum(at) => What::Sum(at),
            Old::Set(at) => What::Set(at),
            Old::AddField { at, less } => What::AddField { at, less },
            Old::State(at) => What::State(at as u32),
            Old::SetState(at) => What::SetState(at as u32),
            Old::AddState { at, less } => What::AddState {
                at: at as u32,
                less,
            },
            Old::Key(at) => What::Key(at),
            Old::Current(kind) => What::Current(kind),
            Old::Open(kind) => What::Open(kind),
            Old::Forget(kind) => What::Forget(kind),
            Old::Place(kind) => What::Place(kind),
            Old::Close => What::Close,
            Old::Now(now) => What::Now(now),
            Old::Ask(at) => What::Ask(at as u32),
            Old::Tell(at) => What::Tell(at as u32),
            Old::Single(at) => What::Single(at as u32),
            Old::Together(at) => What::Together(at as u32),
            Old::Undo => What::Undo,
            Old::Int(_) | Old::Num(_) | Old::Bool(_) | Old::Text(_) | Old::Zero | Old::Copy => {
                unreachable!("these make no step")
            }
        };
        let types: Vec<u16> = step.out.iter().map(|&out| self.slots[out]).collect();
        let made = self.func.step(what, &from, &types, step.place);
        self.func.blocks[at].steps.push(made);
        let outs = self.func.steps[made.at()].outs();
        for (&slot, v) in step.out.iter().zip(outs) {
            self.set(at, slot, v);
        }
    }

    /// Gives each edge its values.
    fn edges(&mut self, at: usize, end: Option<(ir::BlockId, End)>, to: &To) {
        let Some((of, mut end)) = end else {
            let (next, _) = self.go(at, to[&(usize::MAX, at)], 0);
            self.func.blocks[at].end = End::Jump(next);
            return;
        };
        let owns: Vec<usize> = end.edges().map(|(_, own)| own).collect();
        for (place, edge) in end.edges_mut().enumerate() {
            *edge = self.go(at, to[&(of, place)], owns[place]).0;
        }
        self.func.blocks[at].end = end;
    }

    fn go(&mut self, from: usize, to: usize, own: usize) -> (Edge, usize) {
        let front = self.plans[to].front.clone();
        let takes = self.plans[to].takes.clone();
        let mut with: Vec<V> = front[own..]
            .iter()
            .map(|&slot| self.read(from, slot))
            .collect();
        with.extend(takes.iter().map(|&number| self.at_end(from, number)));
        let with = self.func.add_list(&with);
        let to = B(to as u32);
        (Edge { to, with }, own)
    }
}
