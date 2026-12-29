//! Chooses the instructions for each step. They still work on slots, not on registers.

use super::Consts;
use crate::ir::*;
use crate::lower::types::Types;
use crate::lower::{State, Tables};
use drip_code::{Op, Type as Raw};
use std::collections::{HashMap, HashSet};

/// An instruction before it has registers.
pub struct Low {
    pub op: Op,
    pub a: Option<Slot>,
    pub b: Option<Slot>,
    pub c: Option<Slot>,
    /// `c` when it is a number itself.
    pub small: u8,
    pub k: K,
    /// The values in a row that it takes, such as a call, a new record or the end of a function.
    pub row: Vec<Slot>,
    /// What it gives in a row, such as a call.
    pub outs: Vec<Slot>,
    pub place: Place,
}

#[derive(Clone, Copy)]
pub enum K {
    Number(i32),
    Block(BlockId),
    /// What it calls.
    Func(FuncId),
    /// What it makes a value of.
    Made(FuncId),
    /// The type of the value that it calls, by its place in `Types::functions`.
    Values(usize),
}

pub struct Selected {
    /// For each block in order its number, and where its instructions start.
    pub starts: Vec<(BlockId, usize)>,
    pub lows: Vec<Low>,
}

impl Low {
    fn new(op: Op, place: Place) -> Self {
        Low {
            op,
            a: None,
            b: None,
            c: None,
            small: 0,
            k: K::Number(0),
            row: vec![],
            outs: vec![],
            place,
        }
    }

    /// It has its results and inputs in a row like a call, and takes all registers after that.
    pub fn is_call(&self) -> bool {
        matches!(
            self.op,
            Op::Call | Op::CallF | Op::Ask | Op::Single | Op::Together | Op::Open | Op::Forget
        )
    }

    /// How many registers at the start of its row are for what it gives.
    pub fn results(&self) -> usize {
        self.outs.len().max(usize::from(self.is_call()))
    }

    pub fn reads(&self) -> impl Iterator<Item = Slot> {
        let a = self.a.filter(|_| self.reads_a());
        let own = [a, self.b, self.c].into_iter().flatten();
        own.chain(self.row.iter().copied())
    }

    pub fn writes(&self) -> impl Iterator<Item = Slot> {
        let a = self.a.filter(|_| {
            !matches!(
                self.op,
                Op::JumpIf
                    | Op::JumpNot
                    | Op::JumpLtI
                    | Op::JumpLeI
                    | Op::JumpLtIK
                    | Op::SetF
                    | Op::AddF
                    | Op::AddS
                    | Op::Close
            )
        });
        let c = self.c.filter(|_| self.op == Op::Each);
        a.into_iter().chain(c).chain(self.outs.iter().copied())
    }

    fn reads_a(&self) -> bool {
        matches!(
            self.op,
            Op::JumpIf
                | Op::JumpNot
                | Op::JumpLtI
                | Op::JumpLeI
                | Op::JumpLtIK
                | Op::Loop
                | Op::SetF
                | Op::AddF
                | Op::AddS
                | Op::Close
                | Op::SetL
                | Op::Push
                | Op::Insert
                | Op::Append
                | Op::RemoveL
                | Op::SetM
                | Op::RemoveM
                | Op::MulAddN
        )
    }
}

struct Select<'f> {
    func: &'f mut Func,
    raw: &'f [Raw],
    records: &'f [Vec<u16>],
    states: &'f [State],
    consts: &'f mut Consts,
    /// How often each slot is read and set.
    reads: Vec<u32>,
    sets: Vec<u32>,
    /// The number in a slot that never holds another one.
    ints: HashMap<Slot, i64>,
    /// Slots that are zero for ever.
    zeros: HashSet<Slot>,
    zero_of: HashMap<u16, Slot>,
    lows: Vec<Low>,
}

pub fn select(
    func: &mut Func,
    order: &[BlockId],
    types: &Types,
    tables: &Tables,
    consts: &mut Consts,
) -> Selected {
    let (mut reads, mut sets) = (vec![0; func.slots.len()], vec![0; func.slots.len()]);
    let (mut ints, mut zeros) = (HashMap::new(), HashSet::new());
    for &block in order {
        let block = &func.blocks[block];
        for step in &block.steps {
            step.from.iter().for_each(|&slot| reads[slot] += 1);
            for &out in &step.out {
                sets[out] += 1;
                match step.what {
                    What::Int(value) => drop(ints.insert(out, value)),
                    What::Zero => drop(zeros.insert(out)),
                    _ => {}
                }
            }
        }
        let mut end = block.end.clone();
        let set = match end {
            End::Nil { value, .. } | End::Find { value, .. } => vec![value],
            End::Loop { at, .. } => vec![at],
            End::Each { at, value, .. } => vec![at, value],
            _ => vec![],
        };
        end.slots().iter().for_each(|slot| reads[**slot] += 1);
        set.into_iter().for_each(|slot| sets[slot] += 1);
    }
    ints.retain(|&slot, _| sets[slot] == 1);
    let mut select = Select {
        func,
        raw: &types.raw,
        records: &types.records,
        states: &tables.states,
        consts,
        reads,
        sets,
        ints,
        zeros,
        zero_of: HashMap::new(),
        lows: vec![],
    };
    let mut starts = vec![];
    for (at, &block) in order.iter().enumerate() {
        starts.push((block, select.lows.len()));
        select.block(block, order.get(at + 1).copied());
    }
    let mut code = Selected {
        starts,
        lows: std::mem::take(&mut select.lows),
    };
    select.drop_unused(&mut code);
    code
}

impl Selected {
    /// Leaves out the instructions that aren't kept.
    pub fn retain(&mut self, keep: &[bool]) {
        let mut left = 0;
        let mut starts = self.starts.iter_mut().peekable();
        for (at, keep) in keep.iter().enumerate() {
            while let Some((_, start)) = starts.next_if(|(_, start)| *start == at) {
                *start = left;
            }
            left += usize::from(*keep);
        }
        starts.for_each(|(_, start)| *start = left);
        let mut keep = keep.iter();
        self.lows.retain(|_| keep.next() == Some(&true));
    }

    /// Where the instructions of the block at this place of the order are.
    pub fn block(&self, at: usize) -> std::ops::Range<usize> {
        let end = self.starts.get(at + 1).map_or(self.lows.len(), |it| it.1);
        self.starts[at].1..end
    }
}

/// It does nothing but give a value: it is never a bug and changes nothing.
fn is_pure(op: Op) -> bool {
    matches!(
        op,
        Op::Int
            | Op::IntK
            | Op::Num
            | Op::Bool
            | Op::Text
            | Op::Move
            | Op::AddN
            | Op::SubN
            | Op::MulN
            | Op::DivN
            | Op::ToNum
            | Op::ScaleN
            | Op::EqI
            | Op::LtI
            | Op::LeI
            | Op::EqN
            | Op::LtN
            | Op::LeN
            | Op::EqT
            | Op::EqR
            | Op::Not
            | Op::Some
            | Op::Nil
            | Op::New
            | Op::NewF
            | Op::NoRow
            | Op::GetF
            | Op::NewL
            | Op::LenL
            | Op::NewM
            | Op::LenM
            | Op::Join
            | Op::LenT
            | Op::IntT
    )
}

impl Select<'_> {
    /// Takes out instructions whose value nobody reads.
    fn drop_unused(&self, code: &mut Selected) {
        let mut reads = vec![0; self.func.slots.len()];
        for slot in code.lows.iter().flat_map(Low::reads) {
            reads[slot] += 1;
        }
        let mut keep = vec![true; code.lows.len()];
        for (at, low) in code.lows.iter().enumerate().rev() {
            if is_pure(low.op) && low.writes().all(|slot| reads[slot] == 0) {
                keep[at] = false;
                low.reads().for_each(|slot| reads[slot] -= 1);
            }
        }
        code.retain(&keep);
    }

    fn push(&mut self, low: Low) {
        self.lows.push(low);
    }

    /// A slot of its own for a zero.
    fn read(&mut self, slot: Slot, place: Place) -> Slot {
        if !self.zeros.contains(&slot) {
            return slot;
        }
        let ty = self.func.slots[slot];
        self.func.slots.push(ty);
        let own = self.func.slots.len() - 1;
        self.zero(own, place);
        own
    }

    fn zero(&mut self, out: Slot, place: Place) {
        let (op, k) = match self.raw[usize::from(self.func.slots[out])] {
            Raw::Int => (Op::Int, 0),
            Raw::Bool => (Op::Bool, 0),
            Raw::Num => (Op::Num, self.consts.num(0.0)),
            Raw::Text => (Op::Text, self.consts.text("")),
            Raw::List(_) => (Op::NewL, 0),
            Raw::Map(..) => (Op::NewM, 0),
            Raw::Opt(_) => (Op::Nil, 0),
            Raw::Record(_) | Raw::Scope(_) | Raw::Func(_) => (Op::NoRow, 0),
        };
        self.push(Low {
            a: Some(out),
            k: K::Number(k),
            ..Low::new(op, place)
        });
    }

    /// A number that fits into an instruction.
    fn small(&self, slot: Slot) -> Option<i32> {
        self.ints
            .get(&slot)
            .and_then(|&value| i32::try_from(value).ok())
    }

    /// The step that made this slot only for the step or end at `at` of the block, and nothing changed what it read since.
    fn made_for(&self, steps: &[Step], at: usize, slot: Slot) -> Option<usize> {
        if self.reads[slot] != 1 || self.sets[slot] != 1 {
            return None;
        }
        let made = steps[..at]
            .iter()
            .rposition(|step| step.out.contains(&slot))?;
        let same = steps[made + 1..at]
            .iter()
            .all(|step| step.out.iter().all(|out| !steps[made].from.contains(out)));
        same.then_some(made)
    }

    fn block(&mut self, id: BlockId, after: Option<BlockId>) {
        let steps = std::mem::take(&mut self.func.blocks[id].steps);
        let (end, place) = (self.func.blocks[id].end.clone(), self.func.blocks[id].place);
        // Steps that became a part of a later one.
        let mut gone = vec![false; steps.len()];
        // For a joined step, what it reads instead.
        let mut joined: HashMap<usize, (Op, [Slot; 3])> = HashMap::new();
        // One field of an item of a list, which is needed for nothing else: the list, the place and where it says so.
        let mut fields: HashMap<usize, (Slot, Slot, Place)> = HashMap::new();
        for (at, step) in steps.iter().enumerate() {
            match (&step.what, &*step.from, step.out.first().copied()) {
                (What::Do(Op::MulN), &[a, b], Some(out)) => {
                    for (number, other) in [(a, b), (b, a)] {
                        if let Some(made) = self.made_for(&steps, at, number)
                            && matches!(steps[made].what, What::Do(Op::ToNum))
                            && !gone[made]
                        {
                            gone[made] = true;
                            joined.insert(at, (Op::ScaleN, [out, steps[made].from[0], other]));
                            break;
                        }
                    }
                }
                // Nothing is in between, so a place that isn't there is still found at the same time.
                (What::Get(_), &[record], _) => {
                    if let Some(made) = self.made_for(&steps, at, record)
                        && made + 1 == at
                        && matches!(steps[made].what, What::Do(Op::GetL))
                    {
                        gone[made] = true;
                        let from = &steps[made].from;
                        fields.insert(at, (from[0], from[1], steps[made].place));
                    }
                }
                (What::Do(Op::AddN), &[product, add], Some(out)) => {
                    if let Some(made) = self.made_for(&steps, at, product)
                        && matches!(steps[made].what, What::Do(Op::MulN))
                        && !joined.contains_key(&made)
                        && !gone[made]
                    {
                        // The instruction changes its first number, so only `x = x * b + c` fits.
                        let (a, b) = (steps[made].from[0], steps[made].from[1]);
                        let other = if a == out {
                            Some(b)
                        } else {
                            (b == out).then_some(a)
                        };
                        if let Some(other) = other {
                            gone[made] = true;
                            joined.insert(at, (Op::MulAddN, [out, other, add]));
                        }
                    }
                }
                _ => {}
            }
        }
        // `if a < b` needs no `bool` in between.
        let mut compare = None;
        if let End::If { test, .. } = end
            && let Some(made) = self.made_for(&steps, steps.len(), test)
            && let What::Do(op @ (Op::LtI | Op::LeI)) = steps[made].what
        {
            gone[made] = true;
            compare = Some((op == Op::LtI, steps[made].from[0], steps[made].from[1]));
        }

        // A number that is only read by instructions that have it inside needs no slot.
        for (at, step) in steps.iter().enumerate() {
            if gone[at] {
                continue;
            }
            if let (Some(&(list, item, place)), What::Get(field)) = (fields.get(&at), &step.what) {
                let (list, item) = (self.read(list, place), self.read(item, place));
                self.push(Low {
                    a: step.out.first().copied(),
                    b: Some(list),
                    c: Some(item),
                    k: K::Number(i32::from(*field)),
                    ..Low::new(Op::GetLF, place)
                });
                continue;
            }
            match joined.get(&at) {
                Some(&(op, [a, b, c])) => {
                    let (b, c) = (self.read(b, step.place), self.read(c, step.place));
                    self.push(Low {
                        a: Some(a),
                        b: Some(b),
                        c: Some(c),
                        ..Low::new(op, step.place)
                    });
                }
                None => self.step(step),
            }
        }
        self.end(end, place, compare, after);
    }

    fn step(&mut self, step: &Step) {
        let (place, out) = (step.place, step.out.first().copied());
        let one = |op, k| Low {
            a: out,
            k: K::Number(k),
            ..Low::new(op, place)
        };
        let from = &step.from;
        let low = match &step.what {
            What::Zero => return,
            What::Int(value) => match i32::try_from(*value) {
                Ok(value) => one(Op::Int, value),
                Err(_) => one(Op::IntK, self.consts.int(*value)),
            },
            What::Num(value) => one(Op::Num, self.consts.num(*value)),
            What::Bool(value) => one(Op::Bool, i32::from(*value)),
            What::Text(text) => one(Op::Text, self.consts.text(text)),
            What::Copy => {
                if let (true, Some(out)) = (self.zeros.contains(&from[0]), out) {
                    return self.zero(out, place);
                }
                Low {
                    b: Some(from[0]),
                    ..one(Op::Move, 0)
                }
            }
            // Its two places are in a row.
            What::Do(Op::CutT) => Low {
                b: Some(self.read(from[0], place)),
                row: from[1..].iter().map(|&it| self.read(it, place)).collect(),
                ..one(Op::CutT, 0)
            },
            What::Do(op) => {
                if let Some(low) = self.with_number(*op, from, out, place) {
                    low
                } else {
                    let read: Vec<Slot> = from.iter().map(|&it| self.read(it, place)).collect();
                    Low {
                        b: read.first().copied(),
                        c: read.get(1).copied(),
                        ..one(*op, 0)
                    }
                }
            }
            What::Change(op) => {
                let read: Vec<Slot> = from[1..].iter().map(|&it| self.read(it, place)).collect();
                Low {
                    a: Some(from[0]),
                    b: read.first().copied(),
                    c: read.get(1).copied(),
                    ..Low::new(*op, place)
                }
            }
            What::Call(id) => Low {
                k: K::Func(*id),
                row: from.iter().map(|&it| self.read(it, place)).collect(),
                outs: step.out.clone(),
                ..Low::new(Op::Call, place)
            },
            What::Value(id) => Low {
                k: K::Made(*id),
                row: from.iter().map(|&it| self.read(it, place)).collect(),
                ..one(Op::NewF, 0)
            },
            What::CallValue(at) => Low {
                k: K::Values(*at),
                row: from.iter().map(|&it| self.read(it, place)).collect(),
                outs: step.out.clone(),
                ..Low::new(Op::CallF, place)
            },
            What::New(places) => Low {
                row: self.whole_row(places, from, out, place),
                ..one(Op::New, 0)
            },
            What::Get(at) => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::GetF, i32::from(*at))
            },
            What::Sum(at) => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::SumF, i32::from(*at))
            },
            What::Set(at) => Low {
                a: Some(self.read(from[0], place)),
                b: Some(self.read(from[1], place)),
                ..one(Op::SetF, i32::from(*at))
            },
            What::AddField { at, less } => Low {
                a: Some(self.read(from[0], place)),
                b: Some(self.read(from[1], place)),
                small: u8::from(*less),
                ..one(Op::AddF, i32::from(*at))
            },
            What::AddState { at, less } => Low {
                a: Some(self.read(from[0], place)),
                b: from.get(1).map(|&scope| self.read(scope, place)),
                small: u8::from(*less),
                k: K::Number(*at as i32),
                ..Low::new(Op::AddS, place)
            },
            What::State(at) => {
                // One value needs no row.
                let single = step.out.len() == 1;
                Low {
                    a: out.filter(|_| single),
                    b: from.first().map(|&scope| self.read(scope, place)),
                    k: K::Number(*at as i32),
                    outs: if single { vec![] } else { step.out.clone() },
                    ..Low::new(Op::GetS, place)
                }
            }
            What::SetState(at) => {
                let scoped = usize::from(self.states[*at].scope.is_some());
                let (values, scope) = from.split_at(from.len() - scoped);
                Low {
                    b: scope.first().map(|&scope| self.read(scope, place)),
                    k: K::Number(*at as i32),
                    row: values.iter().map(|&it| self.read(it, place)).collect(),
                    ..Low::new(Op::SetS, place)
                }
            }
            What::Key(at) => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::KeyS, i32::from(*at))
            },
            What::Current(kind) => Low {
                b: from.first().map(|&scope| self.read(scope, place)),
                k: K::Number(i32::from(*kind)),
                outs: step.out.clone(),
                ..Low::new(Op::Current, place)
            },
            What::Now(now) => Low {
                b: from.first().map(|&it| self.read(it, place)),
                c: from.get(1).map(|&it| self.read(it, place)),
                ..one(Op::Now, *now as i32)
            },
            What::Close => Low {
                a: Some(self.read(from[0], place)),
                ..Low::new(Op::Close, place)
            },
            What::Undo => Low::new(Op::Undo, place),
            What::Open(_)
            | What::Place(_)
            | What::Forget(_)
            | What::Ask(_)
            | What::Tell(_)
            | What::Single(_)
            | What::Together(_) => {
                let (op, k) = match (step.what.table(), &step.what) {
                    (Some((op, at)), _) => (op, at as i32),
                    (None, What::Open(kind) | What::Place(kind)) => (Op::Open, i32::from(*kind)),
                    (None, What::Forget(kind)) => (Op::Forget, i32::from(*kind)),
                    _ => unreachable!("only these are here"),
                };
                Low {
                    k: K::Number(k),
                    row: from.iter().map(|&it| self.read(it, place)).collect(),
                    outs: step.out.clone(),
                    ..Low::new(op, place)
                }
            }
        };
        self.push(low);
    }

    /// All fields of a new record. The ones that aren't given are zero.
    fn whole_row(
        &mut self,
        places: &[u16],
        from: &[Slot],
        out: Option<Slot>,
        place: Place,
    ) -> Vec<Slot> {
        let Some(Raw::Record(record)) = out.map(|out| self.raw[usize::from(self.func.slots[out])])
        else {
            unreachable!("only a record is made from fields");
        };
        let types = &self.records[usize::from(record)];
        let mut row = vec![None; types.len()];
        for (&at, &slot) in places.iter().zip(from) {
            row[usize::from(at)] = Some(slot);
        }
        row.into_iter()
            .zip(types)
            .map(|(slot, &ty)| {
                let slot = slot.unwrap_or_else(|| self.zero_of(ty));
                self.read(slot, place)
            })
            .collect()
    }

    fn zero_of(&mut self, ty: u16) -> Slot {
        if let Some(&slot) = self.zero_of.get(&ty) {
            return slot;
        }
        self.func.slots.push(ty);
        let slot = self.func.slots.len() - 1;
        self.zeros.insert(slot);
        self.zero_of.insert(ty, slot);
        slot
    }

    /// `x + 1` and the like, where the number is a part of the instruction.
    fn with_number(
        &mut self,
        op: Op,
        from: &[Slot],
        out: Option<Slot>,
        place: Place,
    ) -> Option<Low> {
        let &[a, b] = from else {
            return None;
        };
        let (x, op, k) = match (op, self.small(a), self.small(b)) {
            (Op::AddI, _, Some(k)) => (a, Op::AddIK, k),
            (Op::AddI, Some(k), _) => (b, Op::AddIK, k),
            (Op::SubI, _, Some(k)) => (a, Op::AddIK, k.checked_neg()?),
            (Op::MulI, _, Some(k)) => (a, Op::MulIK, k),
            (Op::MulI, Some(k), _) => (b, Op::MulIK, k),
            (Op::RemI, _, Some(k)) if k > 0 => (a, Op::RemIK, k),
            _ => return None,
        };
        Some(Low {
            a: out,
            b: Some(self.read(x, place)),
            k: K::Number(k),
            ..Low::new(op, place)
        })
    }

    fn end(
        &mut self,
        end: End,
        place: Place,
        compare: Option<(bool, Slot, Slot)>,
        after: Option<BlockId>,
    ) {
        let low = |op| Low::new(op, place);
        let to = |op, block| Low {
            k: K::Block(block),
            ..Low::new(op, place)
        };
        match end {
            End::Jump(next) => {
                if after != Some(next) {
                    self.push(to(Op::Jump, next));
                }
            }
            End::If { yes, no, .. } if yes == no => {
                if after != Some(yes) {
                    self.push(to(Op::Jump, yes));
                }
            }
            End::If { test, yes, no } => {
                // What follows directly is where it goes on without a jump.
                let (when, far, near) = if after == Some(yes) {
                    (false, no, yes)
                } else {
                    (true, yes, no)
                };
                match compare {
                    Some((less, a, b)) => {
                        // Without the jump it's the other way around: not `a < b` is `b <= a`.
                        let (less, a, b) = if when { (less, a, b) } else { (!less, b, a) };
                        let limit = self
                            .ints
                            .get(&b)
                            .and_then(|b| b.checked_add(i64::from(!less)))
                            .and_then(|b| u8::try_from(b).ok());
                        let a = self.read(a, place);
                        if let Some(small) = limit {
                            self.push(Low {
                                a: Some(a),
                                small,
                                ..to(Op::JumpLtIK, far)
                            });
                        } else {
                            let b = self.read(b, place);
                            let op = if less { Op::JumpLtI } else { Op::JumpLeI };
                            self.push(Low {
                                a: Some(a),
                                b: Some(b),
                                ..to(op, far)
                            });
                        }
                    }
                    None => {
                        let a = self.read(test, place);
                        let op = if when { Op::JumpIf } else { Op::JumpNot };
                        self.push(Low {
                            a: Some(a),
                            ..to(op, far)
                        });
                    }
                }
                if after != Some(near) {
                    self.push(to(Op::Jump, near));
                }
            }
            End::Nil {
                of,
                value,
                there,
                missing,
            } => {
                let of = self.read(of, place);
                self.push(Low {
                    a: Some(value),
                    b: Some(of),
                    ..to(Op::JumpNil, missing)
                });
                if after != Some(there) {
                    self.push(to(Op::Jump, there));
                }
            }
            End::Find {
                op,
                of,
                at,
                value,
                there,
                missing,
            } => {
                let (of, at) = (self.read(of, place), self.read(at, place));
                self.push(Low {
                    a: Some(value),
                    b: Some(of),
                    c: Some(at),
                    ..to(op, missing)
                });
                if after != Some(there) {
                    self.push(to(Op::Jump, there));
                }
            }
            End::Enter { next, .. } => {
                if after != Some(next) {
                    self.push(to(Op::Jump, next));
                }
            }
            End::Each {
                of,
                at,
                value,
                again,
                done,
            } => {
                let of = self.read(of, place);
                self.push(Low {
                    a: Some(value),
                    b: Some(of),
                    c: Some(at),
                    ..to(Op::Each, again)
                });
                if after != Some(done) {
                    self.push(to(Op::Jump, done));
                }
            }
            End::Loop {
                at,
                to: limit,
                again,
                done,
            } => {
                let limit = self.read(limit, place);
                self.push(Low {
                    a: Some(at),
                    b: Some(limit),
                    ..to(Op::Loop, again)
                });
                if after != Some(done) {
                    self.push(to(Op::Jump, done));
                }
            }
            End::Give(values) => {
                let row = values.iter().map(|&it| self.read(it, place)).collect();
                self.push(Low {
                    row,
                    ..low(Op::Ret)
                });
            }
            End::Stop(why) => self.push(Low {
                k: K::Number(why),
                ..low(Op::Stop)
            }),
            End::Quit => self.push(low(Op::Quit)),
        }
    }
}
