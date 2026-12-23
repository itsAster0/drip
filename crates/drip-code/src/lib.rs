//! The instructions of Drip and the module that holds them. The compiler writes it, `check` accepts or
//! refuses it, and the interpreter runs what was accepted. The model in `model/` says the same in Lean.
//!
//! # Values
//!
//! A register is a raw 64-bit slot with one type for the whole function. Every type has a value whose bits are all zero:
//! `0`, `0.0`, `false`, an empty text, list or map, `nil`, and for a record the row that nobody may write. That row's
//! fields read as zero, and setting one is [`Bug::NoRecord`].
//!
//! Two types are the same when their entries in [`Module::types`] are equal.
//!
//! Every instruction reads its registers before it sets one, so they may be the same register unless it says otherwise.
//! What it doesn't name of `a`, `b`, `c` and `k` is ignored.
//!
//! # Shared lists and maps
//!
//! Lists and maps are values. One that is in a second place has a mark: it's shared. An instruction that changes a shared
//! one copies it first and puts the copy in its register. Copying a list or map puts all that it holds in a second place,
//! so the lists and maps in it get the mark too. The mark never goes away, and a script can't see it.
//!
//! "Shares" below means that a list or map, also one in an `Opt`, gets the mark. Only [`Op::Take`], [`Op::Lend`],
//! [`Op::Call`] and [`Op::Ret`] pass one on without it.
//!
//! # States of registers
//!
//! At each instruction, a register has one [`State`]. `check` follows them through the code:
//!
//! - At the start, an input is `LentInput` or `Owned`, by [`Func::lent`]. All other registers are `Unset`.
//! - Reading a register needs it to be set, which is every state but `Unset`.
//! - Changing a list or map, taking it, giving it back, and giving it to an input that isn't lent need it to be `Owned`.
//! - Only a list, a map or an `Opt` of one can be lent. Everything else that is set is `Owned`.
//! - Setting a register makes it `Owned`, except by [`Op::Lend`].
//! - When register s is set, changed or taken, every register that is `Lent(s)` becomes `Unset`. So s is always `Owned`
//!   while something is lent from it.
//! - Where two ways through the code meet, a register whose states differ is `Unset`.
//! - An instruction that no way leads to is only checked for its types, constants and jumps. A way is every jump, whatever its
//!   condition, and going on after everything except `Jump`, `Back`, `Ret` and `Stop`.
//!
//! # Frames
//!
//! The registers of a function lie on those of its caller. In `Call a, k`, let r be the number of results, or 1 when there
//! are none. The results come to `a`, `a + 1`, .., and the inputs are in `a + r`, `a + r + 1`, .. Register `a + r` of the
//! caller is register 0 of the new function, so nothing is copied.
//!
//! - From the call on, `a` and all after it belong to the new function. The r registers before its first one are free for the
//!   interpreter, which keeps the way back there.
//! - `a` has to be a register of the caller, also when there are no inputs and no results.
//! - After the call, `a` and all after it are `Unset`, and then the results are `Owned`. What was lent from one of these
//!   registers is `Unset` too, from the start of the call.
//! - An input that the function lends has to be `Owned`, `LentInput`, or `Lent(s)` with s before `a`. Otherwise the function
//!   could get one list twice, and change one of them.
//!
//! # Cleanup
//!
//! The bits of an `Unset` register mean nothing, and cleanup must not look at them. It starts from every register that is
//! set, also the lent ones, because an input can be lent without anyone else holding it. In the function that runs these are
//! [`Checked::states`] at the instruction that comes next, or that is to run again. In one that waits for a call they are
//! [`Checked::waiting`]. An instruction that has to run again after a cleanup must not have changed anything before.
//! One list or map without the mark can be in several registers, so a cleanup that moves it has to change all of them.
//!
//! # Steps
//!
//! Jumps go forward, except [`Op::Back`], [`Op::Loop`] and [`Op::Each`]. These use steps:
//!
//! | Instruction | Steps |
//! |---|---|
//! | `Back`, `Loop`, `Each`, `Call` | 1, also when a `Loop` or `Each` doesn't jump |
//! | `SumF`, `Append`, `JoinL` | The length of the list `b` / 64, rounded down |
//! | `Insert`, `RemoveL`, `RemoveM` | The length of `a` before it / 64, rounded down |
//! | `SplitT`, `FindT`, `CutT` | The bytes of `b` / 512, rounded down |
//! | `LtT` | The bytes of the shorter one of `b` and `c` / 512, rounded down |
//!
//! All others use none. An instruction uses its steps before it does anything else. When fewer are left than it needs, it is
//! [`Bug::Time`], before any other bug it would have.
//!
//! The interpreter also counts the items it copies because a list or map is shared. Too many are [`Bug::Time`] as well. The
//! model has no copies, so the two are compared without this limit.

mod bytes;
mod check;
#[cfg(test)]
mod ghost;
mod states;

pub use bytes::{OPS, decode, encode};
pub use check::{Checked, Refused, check};
pub use states::State;

/// What a register, field, item or key holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Type {
    Int,
    Num,
    Bool,
    Text,
    /// Index of the item's type in [`Module::types`].
    List(u16),
    /// The key is `Int`, `Bool` or `Text`. Keeps the order in which keys were first added.
    Map(u16, u16),
    /// Index in [`Module::records`].
    Record(u16),
    /// `nil` or a value. Only of `Text`, `List`, `Map` or `Record`; the others use a second register.
    Opt(u16),
}

/// An instruction is 8 bytes.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ins {
    pub op: Op,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub k: i32,
}

/// Lower case `a`, `b`, `c` are registers and `k` is the constant. `at k` is an instruction of the same function.
/// Whole numbers that get too large are [`Bug::Overflow`].
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Op {
    // Constants
    /// a: Int = k
    Int,
    /// a: Int = ints[k]
    IntK,
    /// a: Num = nums[k]
    Num,
    /// a: Bool = k, which is 0 or 1
    Bool,
    /// a: Text = texts[k]
    Text,

    // From one register to another of the same type
    /// a = b. Shares a list or map. b stays as it is
    Move,
    /// a = b, without sharing. b has to be `Owned` and is `Unset` after it. a isn't b
    Take,
    /// a = b, without sharing. Only of a list, a map or an `Opt` of one. When b is `Owned`, a is `Lent(b)`. Otherwise a gets
    /// the state of b. a can't be lent from itself: it isn't b when b is `Owned`, and b isn't `Lent(a)`
    Lend,

    // Whole numbers. All registers are Int
    /// a = b + c
    AddI,
    /// a = b - c
    SubI,
    /// a = b * c
    MulI,
    /// a = b / c, rounded down. c = 0 is `Bug::DivZero`
    DivI,
    /// a = b - c * (b / c rounded down), so it has the sign of c. c = 0 is `Bug::DivZero`
    RemI,
    /// a = b + k
    AddIK,
    /// a = b * k
    MulIK,
    /// a = b % k, with k > 0
    RemIK,

    // Decimals, by IEEE 754. All registers are Num unless it says otherwise
    AddN,
    SubN,
    MulN,
    DivN,
    /// a = the exact rest of b / c, with the sign of b. If that isn't zero and its sign isn't the one of c, then + c, rounded
    /// once. If it is zero, a is zero with the sign of c. Not a number when b is infinite, c is zero or one isn't a number
    RemN,
    /// a: Num = b: Int
    ToNum,
    /// a: Int = b: Num rounded down. Not a number, or too large for an Int, is `Bug::Overflow`
    Floor,
    /// a: Num = b: Int * c: Num
    ScaleN,
    /// a = a * b + c, rounded twice as the two steps would
    MulAddN,

    // Comparing. a: Bool
    /// b and c are Int or Bool, of the same type
    EqI,
    LtI,
    LeI,
    EqN,
    LtN,
    LeN,
    /// b and c are Text. The same characters
    EqT,
    /// b and c are Text. b comes before c by the numbers of their Unicode characters, which is also the order of their bytes.
    /// The start of a longer text comes before it
    LtT,
    /// b and c are the same Record type. The same row
    EqR,
    /// a = !b
    Not,

    // Going on somewhere else. Forward only, except `Back`, `Loop` and `Each`
    /// at k
    Jump,
    /// at k, which isn't after this one. Uses a step
    Back,
    /// a: Bool. at k when it is true
    JumpIf,
    /// a: Bool. at k when it is false
    JumpNot,
    /// a, b: Int. at k when a < b
    JumpLtI,
    /// a, b: Int. at k when a <= b
    JumpLeI,
    /// a: Int. at k when a < c, where c is the number itself, 0 to 255
    JumpLtIK,
    /// a, b: Int. a = a + 1, then at k when a < b. k isn't after this one. Uses a step
    Loop,

    // nil
    /// a: Opt(T) = b: T. Shares a list or map
    Some,
    /// a: Opt(T) = nil
    Nil,
    /// b: Opt(T). at k when it is nil, and a stays as it is. Or else a: T = its value, which shares a list or map
    JumpNil,

    // Functions
    /// a, a + 1, .. = funcs[k](a + r, a + r + 1, ..), where r is the number of results, but at least 1. See "Frames" above.
    /// No step left is `Bug::Time`, and then too many calls inside each other are `Bug::Depth`
    Call,
    /// Ends with the results a, a + 1, .., without sharing. Each has to be `Owned`. Without results, a is ignored
    Ret,
    /// Ends with `Bug::Stop(k)`
    Stop,

    // Records
    /// a: Record = a new one, with its fields from b, b + 1, .. Shares lists and maps
    New,
    /// a: Record = the row that nobody may write
    NoRow,
    /// a = b.field k. Shares a list or map
    GetF,
    /// a.field k = b. Shares a list or map
    SetF,

    // Lists. Changing one needs it to be `Owned`. What is put in a list or read from one is shared
    /// a: List = []
    NewL,
    /// a: Int = b.len
    LenL,
    /// a = b[c]. Outside the list is `Bug::Range`
    GetL,
    /// a = b[c], or at k when it's outside the list, and a stays as it is
    TryL,
    /// a = b[c].field k. b: List of a Record. Outside the list is `Bug::Range`
    GetLF,
    /// c: Int = c + 1. Then, when that is a place in b: a = b[c], and at k. Or else a stays as it is. k isn't after this one.
    /// Uses a step. To start, c is -1. When a is c, it ends up with the item
    Each,
    /// a = the sum of field k, which is Int or Num like a, over the records in the list b.
    /// Int: `Bug::Overflow` only when the whole sum is too large, whatever the order.
    /// Num: four sums start as 0.0. Item n is added to sum n % 4, in order. a = (sum 0 + sum 1) + (sum 2 + sum 3)
    SumF,
    /// a[b] = c. Outside the list is `Bug::Range`
    SetL,
    /// a.push(b)
    Push,
    /// Puts c before a[b], and the rest moves down. b may be the length. Any other place outside the list is `Bug::Range`
    Insert,
    /// Puts all items of b at the end of a, which is a list of the same type. b isn't a and isn't `Lent(a)`
    Append,
    /// Removes a[b], and the rest moves up. Outside the list is `Bug::Range`
    RemoveL,

    // Maps. Changing one needs it to be `Owned`. What is put in a map or read from one is shared
    /// a: Map = [:]
    NewM,
    /// a: Int = b.len
    LenM,
    /// a = b[key c], or at k when it isn't there, and a stays as it is
    TryM,
    /// a[key b] = c. A new key goes to the end
    SetM,
    /// Removes key b from a, if it's there
    RemoveM,
    /// a = the key at place c of b. Outside the map is `Bug::Range`
    KeyM,

    // Text. Places count Unicode characters from 0
    /// a = b then c
    Join,
    /// a: Text = the texts in b: List(Text), with c: Text between each two of them
    JoinL,
    /// a: Int = the number of Unicode characters in b
    LenT,
    /// a: Text = b: Int, such as `-12`
    IntT,
    /// a: Text = b: Num, with the fewest digits that read back as the same number, and of those the closest to it. Never with an
    /// exponent. No point in a whole number, and a digit before every point: `12`, `-0.5`, `-0`. Also `NaN`, `inf` and `-inf`
    NumT,
    /// a: Int = the place where c: Text first starts in b: Text, or -1. An empty c is at 0
    FindT,
    /// a: Text = the characters of b: Text from place c up to, but not with, place c + 1. Those are two registers, both Int.
    /// `Bug::Range` unless 0 <= the first <= the second <= the number of characters in b
    CutT,
    /// a: List(Text) = the parts of b: Text between each c: Text, found from the start and never overlapping. Without any c in
    /// b, that is b alone. An empty c gives each character of b, so nothing for an empty b
    SplitT,
}

impl Op {
    pub const COUNT: u8 = Op::SplitT as u8 + 1;
}

/// At most 256 registers. The first `inputs` ones are the inputs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Func {
    pub inputs: u8,
    /// One for each input: whether the function only reads it, so that a caller may lend it. Only a list, a map or an `Opt`
    /// of one can be lent.
    pub lent: Vec<bool>,
    /// The types of the results, as indexes in [`Module::types`]. At most 8.
    pub results: Vec<u16>,
    /// The type of each register, as an index in [`Module::types`].
    pub regs: Vec<u16>,
    /// The last one is `Ret`, `Stop`, `Back` or `Jump`, so that nothing runs past the end.
    pub code: Vec<Ins>,
}

impl Func {
    /// How far the first input is after `a` of a [`Op::Call`]: the number of results, but at least 1.
    pub fn before_inputs(&self) -> usize {
        self.results.len().max(1)
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Module {
    /// A type only names ones before it, except through a record.
    pub types: Vec<Type>,
    /// The types of the fields of each record. At most 256.
    pub records: Vec<Vec<u16>>,
    pub ints: Vec<i64>,
    pub nums: Vec<f64>,
    pub texts: Vec<String>,
    pub funcs: Vec<Func>,
}

impl Module {
    /// Whether this type is a list, a map or an `Opt` of one. A type names known ones.
    fn can_lend(&self, t: Type) -> bool {
        let t = match t {
            Type::Opt(t) => self.types[usize::from(t)],
            t => t,
        };
        matches!(t, Type::List(_) | Type::Map(..))
    }
}

/// A mistake in the script. It ends the event, never the app. The interpreter gives it with its place: the function and
/// instruction that had it, and the function and `Call` of each caller.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bug {
    Overflow,
    DivZero,
    Range,
    NoRecord,
    Time,
    Memory,
    Depth,
    Stop(i32),
}
