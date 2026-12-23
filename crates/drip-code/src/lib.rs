//! The instructions of Drip and the module that holds them. The compiler writes it, `check` accepts or
//! refuses it, and the interpreter runs what was accepted. The model in `model/` says the same in Lean.
//!
//! # Values
//!
//! A register is a raw 64-bit slot with one type for the whole function. Every register starts as zero, and
//! zero is a good value of every type: `0`, `0.0`, `false`, an empty text, list or map, and `nil`. A record that is
//! zero is the row that nobody may write: its fields read as zero, and setting one is [`Bug::NoRecord`]. So a
//! register that was never set can't break memory. The compiler is what finds that mistake.
//!
//! Lists and maps are values. An instruction that puts one in a second place marks it as shared, and one that
//! changes a shared one copies it first. Nobody can see this from the outside. Only the inputs of a [`Op::Call`] aren't
//! marked, which is why a function can't change or give back a list or map in an input.
//!
//! Two types are the same when their entries in [`Module::types`] are equal.
//!
//! # Limits
//!
//! Jumps go forward, except [`Op::Back`] and [`Op::Loop`]. Those two and [`Op::Call`] each use up one step, also
//! when a `Loop` doesn't jump. When no step is left, the next one that needs one is [`Bug::Time`].

mod bytes;
mod check;

pub use bytes::{OPS, decode, encode};
pub use check::{Checked, Refused, check};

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
    /// a = b, of the same type. Shares a list or map
    Move,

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
    /// b and c are the same Record type. The same row
    EqR,
    /// a = !b
    Not,

    // Going on somewhere else. Forward only, except `Back` and `Loop`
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
    /// b: Opt(T). at k when it is nil, or else a: T = its value, which shares a list or map
    JumpNil,

    // Functions
    /// a = funcs[k](b, b + 1, ..). Each input is copied into the first registers of the new function, without sharing
    /// lists and maps. When the function has no result, a is 0 and isn't touched. Uses a step
    Call,
    /// Ends with a. A list or map in an input can't be given back like this; it needs a `Move` first
    Ret,
    /// Ends without a result
    RetNone,
    /// Ends with `Bug::Stop(k)`
    Stop,

    // Records
    /// a: Record = a new one, with its fields from b, b + 1, .. Shares lists and maps
    New,
    /// a = b.field k. Shares a list or map
    GetF,
    /// a.field k = b. Shares a list or map
    SetF,

    // Lists. A list in an input can't be changed; it needs a `Move` first
    /// a: List = []
    NewL,
    /// a: Int = b.len
    LenL,
    /// a = b[c]. Outside the list is `Bug::Range`
    GetL,
    /// a = b[c], or at k when it's outside the list
    TryL,
    /// a[b] = c. Outside the list is `Bug::Range`
    SetL,
    /// a.push(b)
    Push,
    /// Removes a[b], and the rest moves up. Outside the list is `Bug::Range`
    RemoveL,

    // Maps. A map in an input can't be changed; it needs a `Move` first
    /// a: Map = [:]
    NewM,
    /// a: Int = b.len
    LenM,
    /// a = b[key c], or at k when it isn't there
    TryM,
    /// a[key b] = c. A new key goes to the end
    SetM,
    /// Removes key b from a, if it's there
    RemoveM,
    /// a = the key at place c of b. Outside the map is `Bug::Range`
    KeyM,

    // Text
    /// a = b then c
    Join,
    /// a: Int = the number of Unicode characters in b
    LenT,
    /// a: Text = b: Int, such as `-12`
    IntT,
}

impl Op {
    pub const COUNT: u8 = Op::IntT as u8 + 1;
}

/// At most 256 registers. The first `inputs` ones are the inputs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Func {
    pub inputs: u8,
    /// Index in [`Module::types`].
    pub result: Option<u16>,
    /// The type of each register, as an index in [`Module::types`].
    pub regs: Vec<u16>,
    /// The last one is `Ret`, `RetNone`, `Stop`, `Back` or `Jump`, so that nothing runs past the end.
    pub code: Vec<Ins>,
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

/// A mistake in the script. It ends the event, never the app.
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
