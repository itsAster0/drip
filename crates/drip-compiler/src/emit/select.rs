//! Chooses the instructions for each step. They still work on values, not on registers.

use super::Consts;
use crate::ir::{FuncId, Place};
use crate::lower::Tables;
use crate::lower::types::Types;
use crate::ssa::*;
use drip_code::{Op, Type as Raw};
use std::collections::HashMap;

/// An instruction before it has registers.
#[derive(Clone)]
pub struct Low {
    pub op: Op,
    pub a: Option<V>,
    pub b: Option<V>,
    pub c: Option<V>,
    /// `c` when it is a number itself.
    pub small: u8,
    pub k: K,
    /// The values in a row that it takes, such as a call, a new record or the end of a function.
    pub row: Vec<V>,
    /// What it gives in a row, such as a call.
    pub outs: Vec<V>,
    /// What `a` and `c` hold after it, when it reads and changes them.
    pub then: [Option<V>; 2],
    pub place: Place,
}

#[derive(Clone, Copy)]
pub enum K {
    Number(i32),
    Block(B),
    /// What it calls.
    Func(FuncId),
    /// What it makes a value of.
    Made(FuncId),
    /// The type of the value that it calls, by its place in `Types::functions`.
    Values(usize),
    /// The way to tell something, by its place in `Consts`, for this one of the `Tables`.
    Tell {
        at: i32,
        of: usize,
    },
}

pub struct Selected {
    /// For each block in order its number, and where its instructions start.
    pub starts: Vec<(B, usize)>,
    pub lows: Vec<Low>,
}

impl Low {
    pub fn new(op: Op, place: Place) -> Self {
        Low {
            op,
            a: None,
            b: None,
            c: None,
            small: 0,
            k: K::Number(0),
            row: vec![],
            outs: vec![],
            then: [None; 2],
            place,
        }
    }

    pub fn copy(to: V, from: V, place: Place) -> Self {
        Low {
            a: Some(to),
            b: Some(from),
            ..Low::new(Op::Move, place)
        }
    }

    /// Several copies at once: each reads what was there before all of them. They become single ones when the values have their slots.
    pub fn is_copies(&self) -> bool {
        self.op == Op::Move && self.a.is_none()
    }

    /// It has its results and inputs in a row like a call, and takes all registers after that.
    pub fn is_call(&self) -> bool {
        matches!(
            self.op,
            Op::Call
                | Op::CallF
                | Op::Ask
                | Op::Tell
                | Op::Single
                | Op::Together
                | Op::Open
                | Op::Forget
        )
    }

    /// How many registers at the start of its row are for what it gives.
    pub fn results(&self) -> usize {
        self.outs.len().max(usize::from(self.is_call()))
    }

    pub fn reads(&self) -> impl Iterator<Item = V> {
        let a = self.a.filter(|_| self.reads_a());
        let own = [a, self.b, self.c].into_iter().flatten();
        own.chain(self.row.iter().copied())
    }

    pub fn writes(&self) -> impl Iterator<Item = V> {
        let a = self.a.filter(|_| !self.reads_a());
        let then = self.then.into_iter().flatten();
        a.into_iter().chain(then).chain(self.outs.iter().copied())
    }

    /// All the values that it names.
    pub fn values(&mut self) -> impl Iterator<Item = &mut V> {
        let own = [&mut self.a, &mut self.b, &mut self.c]
            .into_iter()
            .flatten();
        let own = own.chain(self.then.iter_mut().flatten());
        own.chain(&mut self.row).chain(&mut self.outs)
    }

    /// Whether nothing follows it.
    pub fn is_last(&self) -> bool {
        matches!(self.op, Op::Jump | Op::Ret | Op::Stop | Op::Quit)
    }

    pub fn reads_a(&self) -> bool {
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
    tables: &'f Tables,
    consts: &'f mut Consts,
    texts: &'f Texts,
    /// How often each value is read.
    reads: Vec<u32>,
    lows: Vec<Low>,
    block_start: usize,
}

pub fn select(
    func: &mut Func,
    order: &[B],
    types: &Types,
    tables: &Tables,
    consts: &mut Consts,
    texts: &Texts,
) -> Selected {
    let mut reads = vec![0; func.values.len()];
    for &block in order {
        func.each_read(block, |v| reads[v.at()] += 1);
    }
    let mut select = Select {
        func,
        raw: &types.raw,
        tables,
        consts,
        texts,
        reads,
        lows: vec![],
        block_start: 0,
    };
    let mut starts = vec![];
    for (at, &block) in order.iter().enumerate() {
        select.block_start = select.lows.len();
        starts.push((block, select.block_start));
        select.block(block, order.get(at + 1).copied());
    }
    Selected {
        starts,
        lows: select.lows,
    }
}

impl Selected {
    /// Where the instructions of the block at this place of the order are.
    pub fn block(&self, at: usize) -> std::ops::Range<usize> {
        let end = self.starts.get(at + 1).map_or(self.lows.len(), |it| it.1);
        self.starts[at].1..end
    }
}

/// `x * b + c` and the like, for which one instruction is enough.
#[derive(Clone, Copy)]
enum Joined {
    /// The whole number and the other one.
    Scale(V, V),
    /// The number that it changes, and the two others.
    MulAdd(V, V, V),
    /// One field of an item of a list, which is needed for nothing else: the list, the place and where it says so.
    Field(V, V, Place),
}

impl Select<'_> {
    fn push(&mut self, low: Low) {
        self.lows.push(low);
    }

    /// The value as something that an instruction can read. What is known has no register, so it gets one right here.
    fn read(&mut self, v: V, place: Place) -> V {
        let Some(of) = self.func.as_const(v) else {
            return v;
        };
        let ty = self.func.ty(v);
        let own = self.func.fresh(ty);
        self.known(own, of, place);
        own
    }

    fn row(&mut self, all: List, place: Place) -> Vec<V> {
        let all = self.func.list(all).to_vec();
        all.into_iter().map(|v| self.read(v, place)).collect()
    }

    /// Puts something known into a value.
    fn known(&mut self, out: V, of: Const, place: Place) {
        let (op, k) = match of {
            Const::Int(value) => match i32::try_from(value) {
                Ok(value) => (Op::Int, value),
                Err(_) => (Op::IntK, self.consts.int(value)),
            },
            Const::Num(bits) => (Op::Num, self.consts.num(f64::from_bits(bits))),
            Const::Bool(is) => (Op::Bool, i32::from(is)),
            Const::Text(at) => (Op::Text, self.consts.text(self.texts.get(at))),
            Const::Zero => match self.raw[usize::from(self.func.ty(out))] {
                Raw::Int => (Op::Int, 0),
                Raw::Bool => (Op::Bool, 0),
                Raw::Num => (Op::Num, self.consts.num(0.0)),
                Raw::Text => (Op::Text, self.consts.text("")),
                Raw::List(_) => (Op::NewL, 0),
                Raw::Map(..) => (Op::NewM, 0),
                Raw::Opt(_) => (Op::Nil, 0),
                Raw::Record(_) | Raw::Scope(_) | Raw::Func(_) => (Op::NoRow, 0),
            },
        };
        self.push(Low {
            a: Some(out),
            k: K::Number(k),
            ..Low::new(op, place)
        });
    }

    fn int(&self, v: V) -> Option<i64> {
        match self.func.as_const(v) {
            Some(Const::Int(value)) => Some(value),
            _ => None,
        }
    }

    /// A number that fits into an instruction.
    fn small(&self, v: V) -> Option<i32> {
        self.int(v).and_then(|value| i32::try_from(value).ok())
    }

    /// The place in this block of the step that made the value only for one other step or the end.
    fn made_for(&self, steps: &[S], v: V) -> Option<usize> {
        let Def::Step(made) = self.func.def(v) else {
            return None;
        };
        (self.reads[v.at()] == 1)
            .then(|| steps.iter().position(|&step| step == made))
            .flatten()
    }

    fn block(&mut self, id: B, after: Option<B>) {
        let steps = std::mem::take(&mut self.func.blocks[id.at()].steps);
        let (end, place) = (
            self.func.blocks[id.at()].end,
            self.func.blocks[id.at()].place,
        );
        // Steps that became a part of a later one.
        let mut gone = vec![false; steps.len()];
        let mut joined: HashMap<usize, Joined> = HashMap::new();
        for (at, &step) in steps.iter().enumerate() {
            let what = |at: usize| self.func.steps[steps[at].at()].what;
            let from = |at: usize| self.func.from(steps[at]);
            match (self.func.steps[step.at()].what, from(at)) {
                (What::Do(Op::MulN), &[a, b]) => {
                    for (number, other) in [(a, b), (b, a)] {
                        if let Some(made) = self.made_for(&steps, number)
                            && what(made) == What::Do(Op::ToNum)
                            && !gone[made]
                        {
                            joined.insert(at, Joined::Scale(from(made)[0], other));
                            gone[made] = true;
                            break;
                        }
                    }
                }
                // Nothing is in between, so a place that isn't there is still found at the same time.
                (What::Get(_), &[record]) => {
                    if let Some(made) = self.made_for(&steps, record)
                        && made + 1 == at
                        && what(made) == What::Do(Op::GetL)
                    {
                        let place = self.func.steps[steps[made].at()].place;
                        joined.insert(at, Joined::Field(from(made)[0], from(made)[1], place));
                        gone[made] = true;
                    }
                }
                (What::Do(Op::AddN), &[product, add]) => {
                    if let Some(made) = self.made_for(&steps, product)
                        && what(made) == What::Do(Op::MulN)
                        && !joined.contains_key(&made)
                        && !gone[made]
                    {
                        // The instruction changes its first number, so nobody else may need that.
                        let (a, b) = (from(made)[0], from(made)[1]);
                        let own = |v: V| self.reads[v.at()] == 1 && self.func.as_const(v).is_none();
                        if let Some((x, other)) = [(a, b), (b, a)].into_iter().find(|it| own(it.0))
                        {
                            joined.insert(at, Joined::MulAdd(x, other, add));
                            gone[made] = true;
                        }
                    }
                }
                _ => {}
            }
        }
        // `if a < b` needs no `bool` in between.
        let mut compare = None;
        if let End::If { test, .. } = end
            && let Some(made) = self.made_for(&steps, test)
        {
            let step = &self.func.steps[steps[made].at()];
            if let What::Do(op @ (Op::LtI | Op::LeI)) = step.what {
                let from = self.func.list(step.from);
                compare = Some((op == Op::LtI, from[0], from[1]));
                gone[made] = true;
            }
        }

        for (at, &step) in steps.iter().enumerate() {
            if gone[at] {
                continue;
            }
            let step = self.func.steps[step.at()];
            let (out, place) = (step.out(), step.place);
            match joined.get(&at) {
                Some(&Joined::Scale(b, c)) => {
                    let (b, c) = (self.read(b, place), self.read(c, place));
                    self.push(Low {
                        a: out,
                        b: Some(b),
                        c: Some(c),
                        ..Low::new(Op::ScaleN, place)
                    });
                }
                Some(&Joined::MulAdd(a, b, c)) => {
                    let (b, c) = (self.read(b, place), self.read(c, place));
                    self.push(Low {
                        a: Some(a),
                        b: Some(b),
                        c: Some(c),
                        then: [out, None],
                        ..Low::new(Op::MulAddN, place)
                    });
                }
                Some(&Joined::Field(list, item, place)) => {
                    let What::Get(field) = step.what else {
                        unreachable!("only a field is joined with an item");
                    };
                    let (list, item) = (self.read(list, place), self.read(item, place));
                    self.push(Low {
                        a: out,
                        b: Some(list),
                        c: Some(item),
                        k: K::Number(i32::from(field)),
                        ..Low::new(Op::GetLF, place)
                    });
                }
                None => self.step(&step),
            }
        }
        self.end(end, place, compare, after);
    }

    fn step(&mut self, step: &Step) {
        let (place, out) = (step.place, step.out());
        let one = |op, k| Low {
            a: out,
            k: K::Number(k),
            ..Low::new(op, place)
        };
        let from = self.func.list(step.from).to_vec();
        let outs = || step.outs().collect::<Vec<V>>();
        let low = match step.what {
            // Its two places are in a row.
            What::Do(Op::CutT) => Low {
                b: Some(self.read(from[0], place)),
                row: from[1..].iter().map(|&it| self.read(it, place)).collect(),
                ..one(Op::CutT, 0)
            },
            What::Do(op) => {
                if let Some(low) = self.with_number(op, &from, out, place) {
                    low
                } else {
                    let read: Vec<V> = from.iter().map(|&it| self.read(it, place)).collect();
                    Low {
                        b: read.first().copied(),
                        c: read.get(1).copied(),
                        ..one(op, 0)
                    }
                }
            }
            What::Copy => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::Move, 0)
            },
            What::Change(op) => {
                // Keep `GetS`/`GetF` right before a list or map change so the interpreter can join them.
                let get = (self.lows.len() > self.block_start
                    && self.lows.last().is_some_and(|prev| {
                        matches!(prev.op, Op::GetS | Op::GetF) && prev.a == Some(from[0])
                    }))
                .then(|| self.lows.pop().expect("checked non-empty"));
                let read: Vec<V> = from.iter().map(|&it| self.read(it, place)).collect();
                if let Some(get) = get {
                    self.push(get);
                }
                Low {
                    a: Some(read[0]),
                    b: read.get(1).copied(),
                    c: read.get(2).copied(),
                    then: [out, None],
                    ..Low::new(op, place)
                }
            }
            What::Call(id) => Low {
                k: K::Func(id as FuncId),
                row: self.row(step.from, place),
                outs: outs(),
                ..Low::new(Op::Call, place)
            },
            What::Value(id) => Low {
                k: K::Made(id as FuncId),
                row: self.row(step.from, place),
                ..one(Op::NewF, 0)
            },
            What::CallValue(at) => Low {
                k: K::Values(at as usize),
                row: self.row(step.from, place),
                outs: outs(),
                ..Low::new(Op::CallF, place)
            },
            What::New => Low {
                row: self.row(step.from, place),
                ..one(Op::New, 0)
            },
            What::Get(at) => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::GetF, i32::from(at))
            },
            What::Sum(at) => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::SumF, i32::from(at))
            },
            What::Set(at) => Low {
                a: Some(self.read(from[0], place)),
                b: Some(self.read(from[1], place)),
                ..one(Op::SetF, i32::from(at))
            },
            What::AddField { at, less } => Low {
                a: Some(self.read(from[0], place)),
                b: Some(self.read(from[1], place)),
                small: u8::from(less),
                ..one(Op::AddF, i32::from(at))
            },
            What::AddState { at, less } => Low {
                a: Some(self.read(from[0], place)),
                b: from.get(1).map(|&scope| self.read(scope, place)),
                small: u8::from(less),
                k: K::Number(at as i32),
                ..Low::new(Op::AddS, place)
            },
            What::State(at) => Low {
                // One value needs no row.
                a: out,
                b: from.first().map(|&scope| self.read(scope, place)),
                k: K::Number(at as i32),
                outs: if out.is_some() { vec![] } else { outs() },
                ..Low::new(Op::GetS, place)
            },
            What::SetState(at) => {
                let scoped = usize::from(self.tables.states[at as usize].scope.is_some());
                let (values, scope) = from.split_at(from.len() - scoped);
                Low {
                    b: scope.first().map(|&scope| self.read(scope, place)),
                    k: K::Number(at as i32),
                    row: values.iter().map(|&it| self.read(it, place)).collect(),
                    ..Low::new(Op::SetS, place)
                }
            }
            What::Key(at) => Low {
                b: Some(self.read(from[0], place)),
                ..one(Op::KeyS, i32::from(at))
            },
            What::Current(kind) => Low {
                b: from.first().map(|&scope| self.read(scope, place)),
                k: K::Number(i32::from(kind)),
                outs: outs(),
                ..Low::new(Op::Current, place)
            },
            What::Now(now) => Low {
                b: from.first().map(|&it| self.read(it, place)),
                c: from.get(1).map(|&it| self.read(it, place)),
                ..one(Op::Now, now as i32)
            },
            What::Close => Low {
                a: Some(self.read(from[0], place)),
                ..Low::new(Op::Close, place)
            },
            What::Undo => Low::new(Op::Undo, place),
            What::Tell(of) => {
                let of = of as usize;
                let (at, row) = (self.consts).tell(self.tables, of, self.func, &from, self.texts);
                Low {
                    k: K::Tell { at, of },
                    row,
                    ..Low::new(Op::Tell, place)
                }
            }
            What::Open(_)
            | What::Place(_)
            | What::Forget(_)
            | What::Ask(_)
            | What::Single(_)
            | What::Together(_) => {
                let (op, k) = match step.what {
                    What::Open(kind) | What::Place(kind) => (Op::Open, i32::from(kind)),
                    What::Forget(kind) => (Op::Forget, i32::from(kind)),
                    What::Ask(at) => (Op::Ask, at as i32),
                    What::Single(at) => (Op::Single, at as i32),
                    What::Together(at) => (Op::Together, at as i32),
                    _ => unreachable!("only these are here"),
                };
                Low {
                    k: K::Number(k),
                    row: self.row(step.from, place),
                    outs: outs(),
                    ..Low::new(op, place)
                }
            }
        };
        self.push(low);
    }

    /// `x + 1` and the like, where the number is a part of the instruction.
    fn with_number(&mut self, op: Op, from: &[V], out: Option<V>, place: Place) -> Option<Low> {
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

    /// Puts the values that go along an edge where the block takes them.
    fn give(&mut self, edge: Edge, own: usize, place: Place) {
        let params = self.func.blocks[edge.to.at()].params[own..].to_vec();
        let with = self.func.with(edge).to_vec();
        let mut low = Low::new(Op::Move, place);
        let mut known = vec![];
        for (param, v) in params.into_iter().zip(with) {
            match self.func.as_const(v) {
                Some(of) => known.push((param, of)),
                None => {
                    low.outs.push(param);
                    low.row.push(v);
                }
            }
        }
        if !low.row.is_empty() {
            self.push(low);
        }
        // What is known reads nothing, so these come last.
        for (param, of) in known {
            self.known(param, of, place);
        }
    }

    fn end(&mut self, end: End, place: Place, compare: Option<(bool, V, V)>, after: Option<B>) {
        let to = |op, block| Low {
            k: K::Block(block),
            ..Low::new(op, place)
        };
        let param = |func: &Func, edge: Edge, at: usize| func.blocks[edge.to.at()].params[at];
        // Where it goes on without a jump, if that is right after this.
        let near = match end {
            End::Jump(edge) => {
                self.give(edge, 0, place);
                edge.to
            }
            End::If { yes, no, .. } if yes.to == no.to => yes.to,
            End::If { test, yes, no } => {
                let (yes, no) = (yes.to, no.to);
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
                            .int(b)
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
                near
            }
            End::Nil { of, there, missing } => {
                let of = self.read(of, place);
                self.push(Low {
                    a: Some(param(self.func, there, 0)),
                    b: Some(of),
                    ..to(Op::JumpNil, missing.to)
                });
                there.to
            }
            End::Find {
                op,
                of,
                at,
                there,
                missing,
            } => {
                let (of, at) = (self.read(of, place), self.read(at, place));
                self.push(Low {
                    a: Some(param(self.func, there, 0)),
                    b: Some(of),
                    c: Some(at),
                    ..to(op, missing.to)
                });
                there.to
            }
            End::Each {
                of,
                at,
                again,
                done,
            } => {
                let (of, at) = (self.read(of, place), self.read(at, place));
                self.push(Low {
                    a: Some(param(self.func, again, 0)),
                    b: Some(of),
                    c: Some(at),
                    then: [None, Some(param(self.func, again, 1))],
                    ..to(Op::Each, again.to)
                });
                done.to
            }
            End::Loop {
                at,
                to: limit,
                again,
                done,
            } => {
                let (at, limit) = (self.read(at, place), self.read(limit, place));
                self.give(again, 1, place);
                self.push(Low {
                    a: Some(at),
                    b: Some(limit),
                    then: [Some(param(self.func, again, 0)), None],
                    ..to(Op::Loop, again.to)
                });
                done.to
            }
            End::Give(values) => {
                let row = self.row(values, place);
                return self.push(Low {
                    row,
                    ..Low::new(Op::Ret, place)
                });
            }
            End::Stop(why) => {
                return self.push(Low {
                    k: K::Number(why),
                    ..Low::new(Op::Stop, place)
                });
            }
            End::Quit => return self.push(Low::new(Op::Quit, place)),
        };
        if after != Some(near) {
            self.push(to(Op::Jump, near));
        }
    }
}
