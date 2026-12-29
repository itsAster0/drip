//! Small typed steps in blocks, between the tree with types and the instructions. `docs/ir.md` says more.
//!
//! A slot holds one value of one type of the module, and there can be as many as needed. Most are set once. The ones of a `var`,
//! of a loop and of what a choice gives are set again. Nothing here says which register a slot gets.

use crate::error::Span;
use crate::typed::Id;
use drip_code::Op;
use drip_code::host::Now;
use std::rc::Rc;

/// Index in [`Func::slots`].
pub type Slot = usize;
/// Index in [`Func::blocks`].
pub type BlockId = usize;
pub type FuncId = usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Place {
    pub file: usize,
    pub span: Span,
    /// 0, or 1 more than the place in [`Func::sites`] of the call that was replaced by this.
    pub site: u32,
}

/// A call that isn't there any more, because the function was built in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Site {
    /// The function that was called.
    pub owner: Option<Id>,
    /// Where the call was. It can be in a function that was built in too.
    pub call: Place,
}

#[derive(Clone)]
pub struct Func {
    /// Where it is in the source.
    pub place: Place,
    /// The declaration that it's in. Nobody wrote the ones without.
    pub owner: Option<Id>,
    pub sites: Vec<Site>,
    /// The first slots are the inputs. They are never set.
    pub inputs: usize,
    /// The first input is the scope that it runs in.
    pub inside: bool,
    /// What it may do, also through others. Known once everything is made.
    pub pauses: bool,
    pub sets: bool,
    /// It may tell a plugin something.
    pub tells: bool,
    /// The types of what it gives, at most 8.
    pub results: Vec<u16>,
    /// The type of each slot, as an index in the types of the module.
    pub slots: Vec<u16>,
    /// Permanent `Look` IDs emitted by this function, with the first source place.
    pub looks: Vec<(u16, Place)>,
    /// `Whens` bits emitted by this function, with the first source place.
    pub whens: Vec<(u8, Place)>,
    /// It can't run when one of these can't, though no step names them.
    pub with: Vec<FuncId>,
    /// It starts with the first one.
    pub blocks: Vec<Block>,
}

#[derive(Clone)]
pub struct Block {
    pub steps: Vec<Step>,
    pub end: End,
    /// Where its end is in the source.
    pub place: Place,
    /// A loop goes back to it.
    pub again: bool,
}

#[derive(Clone)]
pub struct Step {
    pub what: What,
    /// Only a call sets more than one.
    pub out: Vec<Slot>,
    pub from: Vec<Slot>,
    pub place: Place,
}

#[derive(Clone)]
pub enum What {
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(Rc<str>),
    /// The zero of a type, such as an empty list. Its slot is never set.
    Zero,
    /// The same value once more. Shares a list or map.
    Copy,
    /// A plain instruction: `out` is `a`, and `from` are `b` and `c`.
    Do(Op),
    /// An instruction that changes the list or map in the first slot of `from`, which is also `out`.
    Change(Op),
    Call(FuncId),
    /// A value for this function, which takes these slots along. They are its first inputs.
    Value(FuncId),
    /// Calls the value in the first slot, of the type with this place in `Types::functions`, with the others.
    CallValue(usize),
    /// A record with these fields. The others are zero.
    New(Vec<u16>),
    Get(u16),
    /// The sum of this field over the records in a list.
    Sum(u16),
    /// The record, and what goes into its field.
    Set(u16),
    /// Adds the second slot to this field of the record in the first one, or takes it away when `less`.
    AddField {
        at: u16,
        less: bool,
    },

    // These name a place in one of the lists of `lower::Tables`.
    /// The values of a state. `from` is its scope, or nothing for the app.
    State(usize),
    /// Sets a state. `from` are the values, and then its scope.
    SetState(usize),
    /// Adds to the one number of a state, or takes away when `less`. `from` is what, and then its scope.
    AddState {
        at: usize,
        less: bool,
    },
    /// This part of the key of a scope.
    Key(u16),
    /// Whether a scope of this kind is open in the one in `from`, and which.
    Current(u16),
    Open(u16),
    /// Removes what is saved for the scope with the key in `from`, which is as for `Open`.
    Forget(u16),
    /// The scope of this kind for one set of inputs of a source, which is made when it isn't there. Nobody sees that.
    Place(u16),
    Close,
    /// Reads the clock or a random number, whose range is in `from`. No pause. Two of them are never one.
    Now(Now),
    Ask(usize),
    /// The same for an effect that only tells: it gives nothing and is no pause.
    Tell(usize),
    Single(usize),
    /// Functions that run at once. Their results are in a row, and so are their inputs.
    Together(usize),
    /// Takes back all that the event changed.
    Undo,
}

impl What {
    /// Whether others can run before it's done.
    pub fn pauses(&self) -> bool {
        matches!(self, What::Ask(_) | What::Single(_) | What::Together(_))
    }

    /// The instruction for a place in one of the tables, and that place.
    pub fn table(&self) -> Option<(Op, usize)> {
        Some(match *self {
            What::State(at) => (Op::GetS, at),
            What::SetState(at) => (Op::SetS, at),
            What::AddState { at, .. } => (Op::AddS, at),
            What::Ask(at) | What::Tell(at) => (Op::Ask, at),
            What::Single(at) => (Op::Single, at),
            What::Together(at) => (Op::Together, at),
            _ => return None,
        })
    }

    /// Whether it changes something that others can see.
    pub fn sets(&self) -> bool {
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
}

/// How a block ends. Only `Jump`, `Loop` and `Each` go back.
#[derive(Clone)]
pub enum End {
    Jump(BlockId),
    If {
        test: Slot,
        yes: BlockId,
        no: BlockId,
    },
    /// `value` is what is in `of`, when it isn't `nil`.
    Nil {
        of: Slot,
        value: Slot,
        there: BlockId,
        missing: BlockId,
    },
    /// `value` is the item of a list at a place, or of a map at a key, when it's there.
    Find {
        op: Op,
        of: Slot,
        at: Slot,
        value: Slot,
        there: BlockId,
        missing: BlockId,
    },
    /// To the end of a loop over a list, which looks if there is a first item. `again` is the start of the loop, only so that it's
    /// known here.
    Enter {
        next: BlockId,
        again: BlockId,
    },
    /// Adds 1 to `at`. When the list has an item there, `value` is that item, and it goes on with `again`.
    Each {
        of: Slot,
        at: Slot,
        value: Slot,
        again: BlockId,
        done: BlockId,
    },
    /// Adds 1 to `at`, and goes on with `again` when it's less than `to`.
    Loop {
        at: Slot,
        to: Slot,
        again: BlockId,
        done: BlockId,
    },
    Give(Vec<Slot>),
    Stop(i32),
    /// Ends the whole event.
    Quit,
}

impl End {
    /// The blocks that can follow. The last one is best placed right after this one.
    pub fn next(&mut self) -> Vec<&mut BlockId> {
        match self {
            End::Jump(to) => vec![to],
            End::If { yes, no, .. } => vec![no, yes],
            End::Nil { there, missing, .. } | End::Find { there, missing, .. } => {
                vec![missing, there]
            }
            // The end of a loop comes after its start.
            End::Enter { next, again } => vec![again, next],
            End::Loop { again, done, .. } | End::Each { again, done, .. } => vec![again, done],
            End::Give(_) | End::Stop(_) | End::Quit => vec![],
        }
    }

    /// The slots that it reads or sets.
    pub fn slots(&mut self) -> Vec<&mut Slot> {
        match self {
            End::Jump(_) | End::Enter { .. } | End::Stop(_) | End::Quit => vec![],
            End::If { test, .. } => vec![test],
            End::Nil { of, value, .. } => vec![of, value],
            End::Find { of, at, value, .. } | End::Each { of, at, value, .. } => {
                vec![of, at, value]
            }
            End::Loop { at, to, .. } => vec![at, to],
            End::Give(values) => values.iter_mut().collect(),
        }
    }
}
