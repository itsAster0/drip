//! A function as small steps in blocks, where each value is made once. `docs/ir.md` says more.
//!
//! What lowering makes ([`crate::ir`]) sets a slot as often as it likes. Here a value has one place where it's made, so whoever reads it
//! knows what it is without looking at the rest. A block says which values it takes, as a function does, and whoever goes there gives them.
//!
//! Everything lies in flat lists, and a small number names it.

mod check;
mod flow;
mod from;
pub(crate) mod inline;
mod known;
pub(crate) mod simplify;
mod twice;

use crate::ir::{FuncId, Place, Site};
use crate::typed::Id;
use drip_code::Op;
use drip_code::host::Now;
use std::collections::HashMap;
use std::rc::Rc;

pub use check::check;
pub use flow::Flow;
pub use from::from;

/// A value, by its place in [`Func::values`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct V(pub u32);

/// A block, by its place in [`Func::blocks`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct B(pub u32);

/// A step, by its place in [`Func::steps`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct S(pub u32);

impl V {
    pub fn at(self) -> usize {
        self.0 as usize
    }
}

impl B {
    pub fn at(self) -> usize {
        self.0 as usize
    }
}

impl S {
    pub fn at(self) -> usize {
        self.0 as usize
    }
}

/// Some values in a row in [`Func::pool`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct List {
    at: u32,
    len: u32,
}

impl List {
    pub const NONE: List = List { at: 0, len: 0 };

    pub fn len(self) -> usize {
        self.len as usize
    }

    fn range(self) -> std::ops::Range<usize> {
        self.at as usize..(self.at + self.len) as usize
    }
}

/// A value that is known now. It isn't made by a step, so it's as good at any place.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Const {
    /// The zero of its type, such as an empty list. For a number, a `bool` and a text it's one of the others.
    Zero,
    Int(i64),
    /// The bits of the number.
    Num(u64),
    Bool(bool),
    /// By its place in [`Texts`].
    Text(u32),
}

impl Const {
    /// Whether all of its bits are zero. An empty [`Text`](Self::Text) is too, but only [`Texts`] knows.
    pub fn is_zero(self) -> bool {
        matches!(
            self,
            Const::Zero | Const::Int(0) | Const::Num(0) | Const::Bool(false)
        )
    }
}

/// Where a value comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Def {
    Input,
    Const(Const),
    /// The block takes it.
    Param(B),
    Step(S),
}

#[derive(Clone, Copy, Debug)]
pub struct Value {
    /// Index in the types of the module.
    pub ty: u16,
    pub def: Def,
}

#[derive(Clone)]
pub struct Func {
    /// Where it is in the source.
    pub place: Place,
    /// The declaration that it's in. Nobody wrote the ones without.
    pub owner: Option<Id>,
    pub sites: Vec<Site>,
    /// The first values are the inputs.
    pub inputs: usize,
    /// The first input is the scope that it runs in.
    pub inside: bool,
    /// What it may do, also through others.
    pub pauses: bool,
    pub sets: bool,
    pub tells: bool,
    /// The types of what it gives, at most 8.
    pub results: Vec<u16>,
    /// Permanent `Look` IDs emitted by this function, with the first source place.
    pub looks: Vec<(u16, Place)>,
    /// `Whens` bits emitted by this function, with the first source place.
    pub whens: Vec<(u8, Place)>,

    pub values: Vec<Value>,
    /// Those that no block has any more stay here.
    pub steps: Vec<Step>,
    /// It starts with the first one, and nothing goes back there.
    pub blocks: Vec<Block>,
    pool: Vec<V>,
    consts: HashMap<(u16, Const), V>,
}

#[derive(Clone)]
pub struct Block {
    pub params: Vec<V>,
    pub steps: Vec<S>,
    pub end: End,
    /// Where its end is in the source.
    pub place: Place,
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub what: What,
    pub from: List,
    /// The first value that it makes. The others come right after it.
    out: V,
    outs: u32,
    pub place: Place,
}

impl Step {
    pub fn outs(&self) -> impl DoubleEndedIterator<Item = V> + ExactSizeIterator + Clone + use<> {
        (self.out.0..self.out.0 + self.outs).map(V)
    }

    /// The only value that it makes.
    pub fn out(&self) -> Option<V> {
        (self.outs == 1).then_some(self.out)
    }
}

/// What a step does with the values in [`Step::from`]. See [`crate::ir::What`] for more about each of them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum What {
    /// A plain instruction with `from` as `b` and `c`.
    Do(Op),
    /// The same value once more, for a loop that needs the old one and the new one.
    Copy,
    /// The first value is a list or a map. Gives what it is after this change. When nobody needs the one from before any more, it's changed in
    /// its place.
    Change(Op),
    Call(u32),
    /// A value for this function, which takes these values along.
    Value(u32),
    /// Calls the first value, of the type with this place in `Types::functions`, with the others.
    CallValue(u32),
    /// A record with all of these fields.
    New,
    Get(u16),
    Sum(u16),
    /// Puts the second value into this field of the first one, which is a record that others can have too.
    Set(u16),
    AddField {
        at: u16,
        less: bool,
    },
    State(u32),
    SetState(u32),
    AddState {
        at: u32,
        less: bool,
    },
    Key(u16),
    Current(u16),
    Open(u16),
    Forget(u16),
    Place(u16),
    Close,
    Now(Now),
    Ask(u32),
    Tell(u32),
    Single(u32),
    Together(u32),
    Undo,
}

impl What {
    /// Whether others can run before it's done.
    pub fn pauses(self) -> bool {
        matches!(self, What::Ask(_) | What::Single(_) | What::Together(_))
    }

    /// Whether it changes something that others can see.
    pub fn sets(self) -> bool {
        matches!(
            self,
            What::Set(_)
                | What::SetState(_)
                | What::AddField { .. }
                | What::AddState { .. }
                | What::Open(_)
                | What::Forget(_)
                | What::Close
                | What::Undo
        )
    }

    /// It does nothing but give a value: it is never a bug and changes nothing.
    pub fn is_pure(self) -> bool {
        match self {
            What::Do(op) => is_pure(op),
            What::Copy | What::Value(_) | What::New | What::Get(_) => true,
            _ => false,
        }
    }
}

fn is_pure(op: Op) -> bool {
    matches!(
        op,
        Op::AddN
            | Op::SubN
            | Op::MulN
            | Op::DivN
            | Op::ToNum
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
            | Op::LenL
            | Op::LenM
            | Op::Join
            | Op::LenT
            | Op::IntT
    )
}

/// A way to a block, with what it takes. The first of these can come from the end of the block before ([`End::edges`]). They aren't in `with`.
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub to: B,
    pub with: List,
}

/// How a block ends that nobody comes to, or that has no end yet.
const GONE: End = End::Stop(-1);

/// How a block ends.
#[derive(Clone, Copy, Debug)]
pub enum End {
    Jump(Edge),
    If {
        test: V,
        yes: Edge,
        no: Edge,
    },
    /// Gives `there` what is in `of`, when it isn't `nil`.
    Nil {
        of: V,
        there: Edge,
        missing: Edge,
    },
    /// Gives `there` the item of a list at a place, or of a map at a key, when it's there.
    Find {
        op: Op,
        of: V,
        at: V,
        there: Edge,
        missing: Edge,
    },
    /// The next place in a list is `at + 1`. When there is an item, `again` gets that item and its place.
    Each {
        of: V,
        at: V,
        again: Edge,
        done: Edge,
    },
    /// Gives `again` the number `at + 1` when it's less than `to`.
    Loop {
        at: V,
        to: V,
        again: Edge,
        done: Edge,
    },
    Give(List),
    Stop(i32),
    /// Ends the whole event.
    Quit,
}

impl End {
    /// Where it can go on, and how many of the values that go there it gives itself. The last one is best placed right after this block.
    pub fn edges(&self) -> impl DoubleEndedIterator<Item = (Edge, usize)> + use<> {
        let edges = match *self {
            End::Jump(to) => [Some((to, 0)), None],
            End::If { yes, no, .. } => [Some((no, 0)), Some((yes, 0))],
            End::Nil { there, missing, .. } | End::Find { there, missing, .. } => {
                [Some((missing, 0)), Some((there, 1))]
            }
            End::Each { again, done, .. } => [Some((again, 2)), Some((done, 0))],
            End::Loop { again, done, .. } => [Some((again, 1)), Some((done, 0))],
            End::Give(_) | End::Stop(_) | End::Quit => [None, None],
        };
        edges.into_iter().flatten()
    }

    /// The same edges in the same order.
    pub fn edges_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Edge> {
        let edges = match self {
            End::Jump(to) => [Some(to), None],
            End::If { yes, no, .. } => [Some(no), Some(yes)],
            End::Nil { there, missing, .. } | End::Find { there, missing, .. } => {
                [Some(missing), Some(there)]
            }
            End::Each { again, done, .. } | End::Loop { again, done, .. } => {
                [Some(again), Some(done)]
            }
            End::Give(_) | End::Stop(_) | End::Quit => [None, None],
        };
        edges.into_iter().flatten()
    }

    /// What it reads itself. What goes along an edge isn't here, and neither is what `Give` gives.
    pub fn reads(&mut self) -> impl Iterator<Item = &mut V> {
        let reads = match self {
            End::If { test, .. } => [Some(test), None],
            End::Nil { of, .. } => [Some(of), None],
            End::Find { of, at, .. } | End::Each { of, at, .. } => [Some(of), Some(at)],
            End::Loop { at, to, .. } => [Some(at), Some(to)],
            End::Jump(_) | End::Give(_) | End::Stop(_) | End::Quit => [None, None],
        };
        reads.into_iter().flatten()
    }
}

/// The texts of all functions, each once.
#[derive(Default)]
pub struct Texts {
    all: Vec<Rc<str>>,
    at: HashMap<Rc<str>, u32>,
}

impl Texts {
    pub fn add(&mut self, text: &str) -> u32 {
        if let Some(&at) = self.at.get(text) {
            return at;
        }
        let (text, at): (Rc<str>, _) = (text.into(), self.all.len() as u32);
        self.all.push(text.clone());
        self.at.insert(text, at);
        at
    }

    pub fn get(&self, at: u32) -> &str {
        &self.all[at as usize]
    }
}

/// Which value to read instead of another one.
pub struct Same(Vec<V>);

impl Same {
    pub fn new(func: &Func) -> Self {
        Same((0..func.values.len() as u32).map(V).collect())
    }

    pub fn find(&mut self, v: V) -> V {
        let mut of = v;
        while let Some(&next) = self.0.get(of.at())
            && next != of
        {
            of = next;
        }
        if let Some(to) = self.0.get_mut(v.at()) {
            *to = of;
        }
        of
    }

    /// From now on `v` is read as `of`.
    pub fn set(&mut self, v: V, of: V) {
        let (v, of) = (self.find(v), self.find(of));
        while self.0.len() <= v.at() {
            self.0.push(V(self.0.len() as u32));
        }
        self.0[v.at()] = of;
    }
}

impl Func {
    pub fn list(&self, list: List) -> &[V] {
        &self.pool[list.range()]
    }

    pub fn list_mut(&mut self, list: List) -> &mut [V] {
        &mut self.pool[list.range()]
    }

    pub fn add_list(&mut self, all: &[V]) -> List {
        let at = self.pool.len() as u32;
        self.pool.extend_from_slice(all);
        List {
            at,
            len: all.len() as u32,
        }
    }

    pub fn ty(&self, v: V) -> u16 {
        self.values[v.at()].ty
    }

    pub fn def(&self, v: V) -> Def {
        self.values[v.at()].def
    }

    pub fn as_const(&self, v: V) -> Option<Const> {
        match self.def(v) {
            Def::Const(of) => Some(of),
            _ => None,
        }
    }

    /// The step that makes it.
    pub fn made(&self, v: V) -> Option<&Step> {
        match self.def(v) {
            Def::Step(step) => Some(&self.steps[step.at()]),
            _ => None,
        }
    }

    pub fn from(&self, step: S) -> &[V] {
        self.list(self.steps[step.at()].from)
    }

    fn value(&mut self, ty: u16, def: Def) -> V {
        self.values.push(Value { ty, def });
        V(self.values.len() as u32 - 1)
    }

    pub fn constant(&mut self, ty: u16, of: Const) -> V {
        if let Some(&v) = self.consts.get(&(ty, of)) {
            return v;
        }
        let v = self.value(ty, Def::Const(of));
        self.consts.insert((ty, of), v);
        v
    }

    pub fn param(&mut self, block: B, ty: u16) -> V {
        let v = self.value(ty, Def::Param(block));
        self.blocks[block.at()].params.push(v);
        v
    }

    /// A value that a single instruction makes for itself, after the steps are gone.
    pub fn fresh(&mut self, ty: u16) -> V {
        self.value(ty, Def::Step(S(u32::MAX)))
    }

    pub fn block(&mut self, place: Place) -> B {
        self.blocks.push(Block {
            params: vec![],
            steps: vec![],
            end: GONE,
            place,
        });
        B(self.blocks.len() as u32 - 1)
    }

    /// Makes a step that isn't in a block yet.
    pub fn step(&mut self, what: What, from: &[V], outs: &[u16], place: Place) -> S {
        let (step, from) = (S(self.steps.len() as u32), self.add_list(from));
        let out = V(self.values.len() as u32);
        for &ty in outs {
            self.value(ty, Def::Step(step));
        }
        self.steps.push(Step {
            what,
            from,
            out,
            outs: outs.len() as u32,
            place,
        });
        step
    }

    /// The values that go along an edge, without the ones that the end of the block gives itself.
    pub fn with(&self, edge: Edge) -> &[V] {
        self.list(edge.with)
    }

    /// Calls this for each value that is read in a block, also along its edges.
    pub fn each_read(&self, block: B, mut read: impl FnMut(V)) {
        let block = &self.blocks[block.at()];
        for &step in &block.steps {
            self.from(step).iter().copied().for_each(&mut read);
        }
        let mut end = block.end;
        end.reads().for_each(|v| read(*v));
        if let End::Give(all) = end {
            self.list(all).iter().copied().for_each(&mut read);
        }
        for (edge, _) in end.edges() {
            self.with(edge).iter().copied().for_each(&mut read);
        }
    }

    /// Reads other values from now on.
    pub fn rename(&mut self, same: &mut Same) {
        for at in 0..self.blocks.len() as u32 {
            self.rename_in(B(at), same);
        }
    }

    /// The same for one block and the edges from it.
    fn rename_in(&mut self, block: B, same: &mut Same) {
        let at = block.at();
        for of in 0..self.blocks[at].steps.len() {
            let from = self.steps[self.blocks[at].steps[of].at()].from;
            self.rename_list(from, same);
        }
        let mut end = self.blocks[at].end;
        end.reads().for_each(|v| *v = same.find(*v));
        if let End::Give(all) = end {
            self.rename_list(all, same);
        }
        for (edge, _) in end.edges() {
            self.rename_list(edge.with, same);
        }
        self.blocks[at].end = end;
    }

    fn rename_list(&mut self, list: List, same: &mut Same) {
        for v in &mut self.pool[list.range()] {
            *v = same.find(*v);
        }
    }

    /// The functions that it calls or makes a value of.
    pub fn uses(&self) -> impl Iterator<Item = FuncId> {
        let steps = self.blocks.iter().flat_map(|block| &block.steps);
        steps.filter_map(|step| match self.steps[step.at()].what {
            What::Call(to) | What::Value(to) => Some(to as FuncId),
            _ => None,
        })
    }
}
