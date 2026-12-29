//! The instructions of Drip and the module that holds them. The compiler writes it, `check` accepts or
//! refuses it, and the interpreter runs what was accepted. The model in `model/` says the same in Lean. What the interpreter and
//! the engine ask of each other is in [`border`].
//!
//! # Values
//!
//! A register is a raw 64-bit slot with one type for the whole function. Every type has a value whose bits are all zero:
//! `0`, `0.0`, `false`, an empty text, list or map, `nil`, no function, and for a record the row that nobody may write. That row's
//! fields read as zero, and setting one is [`Bug::NoRecord`].
//!
//! Two types are the same when their entries in [`Module::types`] are equal. Types of two versions of a module are the same when
//! they look the same all the way down, with the names of records, and for scopes with their names, keys and the kinds
//! around them. The interpreter works that out.
//!
//! Every instruction reads its registers before it sets one, so they may be the same register unless it says otherwise.
//! What it doesn't name of `a`, `b`, `c` and `k` is ignored.
//!
//! A function has at most [`REGISTERS`]. An instruction names the first 256 of them, with one byte for each. Three things reach the
//! others, which are for values that are needed much later or rarely:
//!
//! - [`Op::MoveW`], [`Op::TakeW`] and [`Op::LendW`] do the same as `Move`, `Take` and `Lend`, with both numbers in `k`.
//! - The row of an instruction that is laid out like a `Call` starts at `a + 256 b`. So it can come after all that is needed later.
//! - The row of `New` and `NewF` starts at `b + 256 c`.
//!
//! [`Ins::row`] and [`Ins::moves`] say it for each instruction.
//!
//! # Shared lists and maps
//!
//! Lists and maps are values. One that is in a second place has a mark: it's shared. An instruction that changes a shared
//! one copies it first and puts the copy in its register. Copying a list or map puts all that it holds in a second place,
//! so the lists and maps in it get the mark too. The mark never goes away, and a script can't see it.
//!
//! "Shares" below means that a list or map, also one in an `Opt`, gets the mark. Only [`Op::Take`], [`Op::Lend`],
//! [`Op::Call`], [`Op::CallF`] and [`Op::Ret`] pass one on without it.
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
//!   condition, and going on after everything except `Jump`, `Back`, `Ret`, `Stop` and
//!   `Quit`.
//!
//! # Frames
//!
//! The registers of a function lie on those of its caller. In `Call a, k`, let r be the number of results, or 1 when there
//! are none, and `a` stands for `a + 256 b`. The results come to `a`, `a + 1`, .., and the inputs are in `a + r`, `a + r + 1`, .. Register `a + r` of the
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
//! | `Back`, `Loop`, `Each`, `Call`, `CallF`, `Ask`, `Tell`, `Single`, `Together`, `Open`, `Forget`, `Now` | 1, also when a `Loop` or `Each` doesn't jump |
//! | `SumF`, `Append`, `JoinL` | The length of the list `b` / 64, rounded down |
//! | `SortL` | With n items: n · log₂(n), rounded down before and after that, / 64, rounded down. For texts, their bytes · log₂(n) / 512 more, the same way |
//! | `Insert`, `RemoveL`, `RemoveM` | The length of `a` before it / 64, rounded down |
//! | `SplitT`, `FindT`, `CutT`, `CodesT`, `ReadN` | The bytes of `b` / 512, rounded down |
//! | `LtT` | The bytes of the shorter one of `b` and `c` / 512, rounded down |
//!
//! All others use none. An instruction uses its steps before it does anything else. When fewer are left than it needs, it is
//! [`Bug::Time`], before any other bug it would have.
//!
//! The interpreter also counts the items it copies because a list or map is shared. Too many are [`Bug::Copies`]. The
//! model has no copies, so the two are compared without this limit.
//!
//! # Scopes and states
//!
//! A scope is something that is opened and closed while the app runs, such as an account. Its kinds are in
//! [`Module::scopes`]. The app itself is kind 0. It's always open, isn't in that table, and is never a value.
//!
//! - A register of the type [`Type::Scope`] holds the number of a scope of that kind. Numbers start at 1 and are never used
//!   again. 0 is no scope. Only the engine makes such a number, so it is always of the right kind.
//! - A state belongs to a kind of scope, and is there once for each open scope of it. It holds several values at once, those
//!   that [`ScopeState::first`] gives. An instruction names the state by `k` and the scope by the register b. For a state of
//!   the app b is ignored.
//! - An instruction that uses a scope whose states are gone ends the task, without a bug. What it changed stays.
//! - Every list or map in a state, a field, an item or a note for `Undo` has the mark. So none is ever changed in place.
//! - A function with [`Func::inside`] runs in the scope of its first input: when that closes, the task that waits in it is
//!   stopped. Nothing may set, take or give away register 0 there, so that the interpreter can always read it.
//!
//! # Saved values
//!
//! What a `saved` holds has a [`Shape`]: its type as the language has it, with the names of fields and cases, and where each part
//! is in its slots. The engine writes that next to the value, so that a release with another shape can still read it. A field that
//! the old one didn't have gets its [`Field::default`]. The interpreter never looks at a shape.
//!
//! # What a function may do
//!
//! [`Func::pauses`] and [`Func::sets`] say what it may do, also through others. `Call`, `Single` and `Together` of a function
//! that may do more are refused. What draws, and what gives a state its first value, may do neither.
//!
//! A `CallF` doesn't count, because nobody knows which function it calls. So a run that may do nothing, such as one for a first value, looks
//! at each function that it calls this way. One that may pause or set is [`Bug::NoRecord`] there.
//!
//! | Needs | Instructions |
//! |---|---|
//! | `pauses` | `Ask`, `Single`, `Together` |
//! | `sets` | `SetF`, `SetS`, `AddF`, `AddS`, `Open` of a kind without [`Scope::many`], `Close`, `Forget`, `Undo`, `Quit` |
//!
//! # Functions that are values
//!
//! A register of the type [`Type::Func`] holds one of the cases in its [`Values`], and what that takes along. `NewF` puts that into a
//! record of its own, which nothing can change later or look into. A case that takes nothing makes none, so it needs no memory.
//!
//! `CallF` finds the function by the case. Its first inputs are what the value took along, and the ones in the row come after them. So its
//! frame starts at the register that holds the value, as in a `Call`, and the inputs in the row move to where the function wants them.
//! What was taken along has the mark, like everything in a record.
//!
//! # Asking the engine
//!
//! `Ask`, `Tell`, `Single`, `Together`, `Open` and `Forget` have their results and inputs in a row like `Call`, by [`Module::row`], and leave the
//! same registers set. An input can also be lent. While such an instruction waits, the task stands at it with its inputs in their
//! row, so [`Checked::states`] there tells what cleanup starts from. [`Checked::waiting`] is only for the functions that called
//! this one. A list that another task gets from here, as an input or as a result of `Single`, has the mark from then on.
//!
//! What an `Ask` gives to the outside is copied, also what is shared here. Each item and each record counts as a copy, and so do 8 bytes
//! of a text. More lists, maps and records inside each other than [`border::Value::DEEPEST`] are [`Bug::Depth`].
//!
//! A `Tell` is for an effect that [tells](Effect::tells). It goes on right away, and its inputs stay in the interpreter: see
//! [`views::Hears::tells`]. What is the same each time isn't in a register but in [`Module::tells`], so most of them only have a few inputs
//! or none.
//!
//! # Reading the phone
//!
//! `Now` reads the clock or a random number. It's no pause, so nothing else runs before the task goes on, and it changes nothing that others
//! see. The clock stands still until the task pauses. See [`host::Host`], which the engine lends to each run.
//! What draws doesn't use it, because no screen would know when to draw again. The compiler looks at that.

#![cfg_attr(not(test), deny(clippy::cast_possible_truncation))]

/// `$value as $to` for a number that is known to fit. Builds with `debug_assertions`, such as the tests, look whether it does.
#[macro_export]
macro_rules! fits {
    ($value:expr, $to:ty) => {{
        let value = $value;
        debug_assert!(<$to>::try_from(value).is_ok(), "{value} is cut");
        #[allow(clippy::cast_possible_truncation)]
        let value = value as $to;
        value
    }};
}

pub mod border;
mod bytes;
pub mod caps;
mod check;
pub mod exports;
#[cfg(test)]
mod ghost;
pub mod host;
mod more;
pub mod needs;
pub mod pack;
pub mod settings;
mod states;
pub mod told;
pub mod views;

pub use bytes::{FORMAT, OPS, decode, encode, is_older};
pub use check::{Checked, Refused, check};
pub use states::State;

use std::collections::BTreeSet;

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
    /// `nil` or a value. Only of `Text`, `List`, `Map`, `Record` or `Func`; the others use a second register.
    Opt(u16),
    /// An open scope of this kind, or one that has closed since. Never of the app, which is kind 0.
    Scope(u16),
    /// A function that is a value. Index in [`Module::values`].
    Func(u16),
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

impl Ins {
    /// `MoveW`, `TakeW` or `LendW`.
    pub fn wide(op: Op, to: u16, from: u16) -> Ins {
        let k = u32::from(to) << 16 | u32::from(from);
        Ins {
            op,
            a: 0,
            b: 0,
            c: 0,
            k: k.cast_signed(),
        }
    }

    /// Where something goes and where it comes from, when that is all that the instruction does.
    pub fn moves(self) -> Option<(usize, usize)> {
        match self.op {
            Op::Move | Op::Take | Op::Lend => Some((self.a.into(), self.b.into())),
            Op::MoveW | Op::TakeW | Op::LendW => {
                let [a, b, c, d] = self.k.to_le_bytes();
                let one = |low, high| usize::from(u16::from_le_bytes([low, high]));
                Some((one(c, d), one(a, b)))
            }
            _ => None,
        }
    }

    /// The first register of its row, for one that has a row like a `Call`, a `New` or a `NewF`.
    pub fn row(self) -> Option<usize> {
        let (low, high) = match self.op {
            Op::Call
            | Op::CallF
            | Op::Ask
            | Op::Tell
            | Op::Single
            | Op::Together
            | Op::Open
            | Op::Forget => (self.a, self.b),
            Op::New | Op::NewF => (self.b, self.c),
            _ => return None,
        };
        Some(u16::from_le_bytes([low, high]).into())
    }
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
    /// b and c are Int, Bool or Scope, of the same type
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
    /// a: Record = the row that nobody may write. Or a: Scope = 0, which is no scope. Or a: Func = no function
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
    /// a = the sum of field k, which is Int or Num like a, over the records in the list b. The same as adding them one by one from
    /// the first, starting with 0 or 0.0. So an Int is `Bug::Overflow` when one of the sums on the way is too large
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
    /// a: List(Int) = the places of the items of b, which are Int, Num or Text, from the first in their order to the last. Equal ones stay
    /// in the order of their places. A Num that isn't a number comes after all others, and is equal to each other one
    SortL,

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
    /// a: Text = b: Num, with the fewest digits that read back as the same number, and of those the closest to it. When two are
    /// equally close, the one further from 0. Never with an exponent. No point in a whole number, and a digit before every
    /// point: `12`, `-0.5`, `-0`. Also `NaN`, `inf` and `-inf`
    NumT,
    /// a: Int = the place where c: Text first starts in b: Text, or -1. An empty c is at 0
    FindT,
    /// a: Text = the characters of b: Text from place c up to, but not with, place c + 1. Those are two registers, both Int.
    /// `Bug::Range` unless 0 <= the first <= the second <= the number of characters in b
    CutT,
    /// a: List(Text) = the parts of b: Text between each c: Text, found from the start and never overlapping. Without any c in
    /// b, that is b alone. An empty c gives each character of b, so nothing for an empty b
    SplitT,
    /// a: Text = the Unicode character with the number b: Int. `Bug::Range` when none has it: below 0, above 0x10FFFF, and from
    /// 0xD800 to 0xDFFF
    CharT,
    /// a: List(Int) = the numbers of the characters in b: Text
    CodesT,
    /// a: Num = the number that b: Text is, and not-a-number when it's none. It has digits, maybe a point before, between or after
    /// them, maybe a `-` or `+` in front, and maybe `e` or `E` with a whole number at the end. Of all numbers it's the closest, and
    /// of two that are equally close the one with an even last bit. So a large one can be infinite
    ReadN,

    // Scopes and states. See "Scopes and states" above
    /// a, a + 1, .. = the values of state k of the scope in b. Shares lists and maps
    GetS,
    /// The values of state k of the scope in b = a, a + 1, .. Shares lists and maps
    SetS,
    /// a = part k of the key of the scope in b
    KeyS,
    /// a: Scope = the one around the scope in b. Not when that is the app
    Outer,
    /// a: Bool = whether a scope of kind k is open right inside the scope in b, and a + 1: Scope(k) = that one, or 0. When kind k
    /// is right inside the app, b is ignored
    Current,
    /// a: Scope(k) = a scope of kind k that is open now. The inputs are the scope around it, unless that is the app, and then
    /// its key. When one with this key is open there, that is it. Otherwise the one that was open there closes, unless there can be
    /// [many](Scope::many), and all states of the new one get their first values
    Open,
    /// Closes the scope in a and all inside it. This task still has their states until it waits or ends
    Close,

    // Asking the engine. See "Asking the engine" above
    /// Effect k, which gives an answer. The task goes on with its results
    Ask,
    /// The `single fn` starts[k], as a task of its own. The task goes on with its results
    Single,
    /// All functions of groups[k] at once, as parts of this task. The results of all are in a row, and so are the inputs. It
    /// goes on when each has ended, or when one gave `true` as its first result. The rest are stopped, and give zeros
    Together,
    /// Everything that the task changed since it started goes back. It goes on with its registers as they are
    Undo,
    /// Ends the task, in any function, without results and without a bug. Tasks that wait for its results are stopped
    Quit,
    /// Removes everything saved in scopes of kind k with this key, and in those inside them. The inputs are those of `Open`, and
    /// there are no results. One that is open closes first. `Undo` doesn't bring any of it back
    Forget,

    // Functions that are values. See "Functions that are values" above
    /// a: Func = case k of its type, with what that takes along from b, b + 1, .. Shares lists and maps
    NewF,
    /// Calls the function in a + r, whose type is values[k], with its inputs from a + r + 1 on. The results come to a, a + 1, .., and r
    /// is their number, but at least 1. No function is `Bug::NoRecord`, and after that it's like a `Call`
    CallF,

    // Adding to what others can see. `Undo` takes back just what was added: see [`border::More`]. `SetF` and `SetS` say what is there now
    /// a.field k = a.field k + b, or - b when c is 1. c is 0 or 1. Both are Int or both Num
    AddF,
    /// The value of state k of the scope in b = itself + a, or - a when c is 1. c is 0 or 1. The state has one value, an Int or a Num
    AddS,

    // Registers from 256 on
    /// Like `Move`, `Take` and `Lend`, from register k % 65536 to register k / 65536. k counts as 32 bits without a sign
    MoveW,
    TakeW,
    LendW,

    /// Tells an effect something: tells[k], with the inputs that this doesn't have from a + 1 on. See "Asking the engine" above
    Tell,
    // Reading the phone. See "Reading the phone" above
    /// a = what [`host::Now`] number k is now. Of a random Int, b and c are its range. Uses a step
    Now,
}

impl Op {
    pub const COUNT: u8 = Op::Now as u8 + 1;
}

/// A function has at most this many registers. The stack of a task has room for the largest one.
pub const REGISTERS: usize = 4096;

/// The first `inputs` registers are the inputs.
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
    /// The last one is `Ret`, `Stop`, `Quit`, `Back` or `Jump`, so that nothing runs past the end.
    pub code: Vec<Ins>,
    /// It may wait for the engine.
    pub pauses: bool,
    /// It may change states and fields, and open and close scopes.
    pub sets: bool,
    /// It runs in the scope of its first input.
    pub inside: bool,
}

impl Func {
    /// Whether it may do something that others notice.
    pub fn does(&self) -> bool {
        self.pauses || self.sets
    }

    /// How far the first input is after `a` of a [`Op::Call`]: the number of results, but at least 1.
    pub fn before_inputs(&self) -> usize {
        self.results.len().max(1)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    /// All that makes two records of different versions the same besides the types below: what the language calls it, and the
    /// name and type of each field, with the cases of an `enum`. No instruction looks at it.
    pub name: String,
    /// The type of each field. At most 256.
    pub fields: Vec<u16>,
}

/// The functions of one type that something makes a value of.
///
/// A value of it is one of `cases` and what it takes along. Two are the same when both are. The one whose bits are all zero is no function,
/// and calling it is [`Bug::NoRecord`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Values {
    /// All that makes two of different versions the same besides the types below, as for a [`Record`]: what the language calls the type,
    /// and what tells each case apart.
    pub name: String,
    /// The types of what a [`Op::CallF`] gives it. What it takes along isn't in here.
    pub inputs: Vec<u16>,
    /// Whether every case only reads this input, so that a caller may lend it.
    pub lent: Vec<bool>,
    pub results: Vec<u16>,
    pub cases: Vec<FuncCase>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FuncCase {
    /// Its first inputs are what it takes along, and the others those of the type.
    pub func: u32,
    /// The record whose fields are what it takes along, at least one. One that takes nothing has none.
    pub takes: Option<u16>,
}

impl Values {
    /// The case that `k` of a [`Op::NewF`] names.
    pub fn case(&self, k: i32) -> Option<FuncCase> {
        self.cases.get(usize::try_from(k).ok()?).copied()
    }

    /// How far the function is after `a` of a [`Op::CallF`]. Its inputs come right after it.
    pub fn before_inputs(&self) -> usize {
        self.results.len().max(1)
    }
}

/// A kind of scope. Its number is its place in [`Module::scopes`] plus 1.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Scope {
    /// No other kind right inside the same one has it.
    pub name: String,
    /// The kind it's inside of, which has a lower number. 0 is the app.
    pub parent: u16,
    /// Each is `Int`, `Bool` or `Text`.
    pub key: Vec<u16>,
    /// Many of this kind can be open at once inside the same one, and `Open` of one closes no other. For a source with inputs, whose
    /// key they are.
    pub many: bool,
}

/// A `state` or `saved`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScopeState {
    /// The kind of scope it belongs to. 0 is the app.
    pub scope: u16,
    /// No other state of this kind has it.
    pub name: String,
    /// The type as the language has it, with the cases of an `enum`. A state goes on in a new version only when this and the types
    /// are the same.
    pub means: String,
    /// For a `saved`, which stays on the phone after the app closes: its shape, as an index in [`Module::shapes`].
    pub saved: Option<u16>,
    /// Where the phone keeps it. Another release can have it in another place, and means the same one.
    pub place: Place,
    /// Something in it is private. What the phone keeps of it is sealed by its secure store before it goes into a file.
    pub private: bool,
    /// The function that gives its first values, and so says which types it holds. At least one. It takes the scope, or nothing
    /// for the app. Those of one scope run in the order of the table. One that opens a scope ends there like after a bug.
    pub first: u32,
}

/// A name that a `saved`, or a scope with some in it, had in an older release. When the phone has nothing under the new one, the engine
/// takes what is there under this one. Of two for the same, the one that comes first counts.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Was {
    pub of: Of,
    /// Nothing right inside the same scope has it now.
    pub name: String,
    /// For a `saved` that had another type under this name. Without it, what is there has to fit as it is.
    pub turn: Option<Turn>,
}

/// Makes a value of now from one that had another type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Turn {
    /// What the old value was, as an index in [`Module::shapes`]. The names of its records and enums don't count, because a release can't
    /// have two types with one name.
    pub shape: u16,
    /// Takes the old value and gives the new one. It's in no scope, pauses nowhere and sets nothing.
    pub func: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Of {
    /// A kind of scope.
    Scope(u16),
    /// A `saved`, as an index in [`Module::states`].
    State(u32),
}

/// Where a `saved` is kept. For a `saved source`, `Device` keeps its answer in `noBackupFilesDir` and `Cache` (the default) keeps it in `cacheDir`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub enum Place {
    /// With the app's own files. Never cleared, and in a backup.
    #[default]
    Files,
    /// Never cleared, and in no backup.
    Device,
    /// The phone may clear it when it's short of space. In no backup.
    Cache,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Files, Place::Device, Place::Cache];
}

/// A type as the language has it, for what is saved.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shape {
    /// The types of the registers that hold a value of it.
    pub slots: Vec<u16>,
    pub is: Is,
}

/// Other shapes are indexes in [`Module::shapes`]. An item of a list or a map takes one slot. When its shape has several, they are
/// the fields of a record that nobody sees.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Is {
    /// `Int`, `Num`, `Bool` or `Text`, with what the language calls it, such as `date` or `CourseId`. Another name is another type.
    Plain(String),
    List(u16),
    /// The key and the value.
    Map(u16, u16),
    /// `T?`: an `Opt`, or a `Bool` and then the slots of T.
    Maybe(u16),
    /// Its slots are one `Record`, which has the slots of all fields in their order. Two types can share it, such as `Box<date>` and
    /// `Box<int>`. One record that is written only ever has one of them.
    Record {
        name: String,
        fields: Vec<Field>,
    },
    /// First an `Int`, the place of its case in `cases`. For an `error` then an `Opt` of `Text`, what `fail` said. After that values,
    /// for which cases share slots. When its only slot is a `Record`, all of this is in there.
    Enum {
        name: String,
        error: bool,
        cases: Vec<Case>,
    },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Field {
    pub name: String,
    pub shape: u16,
    /// The function that gives its value when it's left out. It takes nothing, and neither pauses nor sets state.
    pub default: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Case {
    pub name: String,
    pub values: Vec<Part>,
}

/// One value of a case.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Part {
    pub shape: u16,
    /// Where it is in the slots of the enum. No other value of this case has one of these.
    pub slots: Vec<u8>,
}

/// Something that a plugin or the engine does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Effect {
    /// With the web addresses that it may reach, when it has to do with those: see [`needs`].
    pub name: String,
    /// Somebody only hears of it, in the middle of a run: a part of a screen, or `go`. Telling it is no pause. It has no results, and what
    /// it gets is in each [`Tell`].
    pub tells: bool,
    pub inputs: Vec<u16>,
    /// At most 8. A `T!` is whether it failed, then the error, then the value.
    pub results: Vec<u16>,
}

/// One way to tell something. The inputs that are the same each time are in here, and the others in registers.
#[derive(Clone, PartialEq, Debug)]
pub struct Tell {
    pub to: To,
    /// In the order of their numbers, each at most once.
    pub inputs: Vec<Input>,
}

/// Who a [`Tell`] is for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum To {
    /// Index in [`Module::effects`]. It [tells](Effect::tells). For the engine, [`told`] says which inputs there are. A plugin has the first
    /// one at 0.
    Effect(u32),
    /// Index in [`Module::starts`]: the engine begins it, now or later, such as for a view of the app. The inputs of its function are at 1
    /// and after it, all of them. At 0 there can be an `Int` that is for the engine alone.
    Start(u32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Input {
    /// Its number, by which it's known.
    pub at: u16,
    pub ty: u16,
    /// What it is each time. Without it, it's in the next register.
    pub given: Option<Given>,
}

/// An input that is the same each time.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Given {
    /// All bits are zero, which is a value of any type.
    Zero,
    Int(i64),
    Num(f64),
    Bool(bool),
    /// Index in [`Module::texts`].
    Text(u32),
    /// Index in [`Module::starts`], where an `Int` is. Whoever hears it gets the name.
    Start(u32),
}

/// A function that the engine can start as a task: an event, a fetch or a `single fn`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Start {
    /// The same in every version, with the types of the inputs as the language has them. No other one has it.
    pub name: String,
    pub func: u32,
    /// It runs after each event that changed something, once for each open scope of its kind. Then it takes only the scope, or
    /// nothing for the app, and has no results.
    pub after: bool,
    /// It runs for as long as its scope is open: when that opens, and again each time it's over. It has to wait for something first,
    /// or it stays over. It takes and gives the same as with `after`, and is never both.
    pub every: bool,
}

/// Which parts of a module are a `source`. All of them but `changed` belong to one kind of scope. `docs/sources.md` says
/// what the engine does with each. A number is a place in [`Module::starts`] or [`Module::states`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Source {
    /// The start that fetches. It takes only the scope, and its first result is a `Bool` that says whether it failed. No other source
    /// has it.
    pub fetch: u32,
    /// The last good answer.
    pub value: u32,
    /// `Bool`, `Int`: whether an answer came, and when.
    pub updated: u32,
    /// `Bool`
    pub old: u32,
    /// `Bool`
    pub loading: u32,
    /// Why the last fetch failed, of any type. The engine only wants to know when a screen shows it.
    pub error: u32,
    /// `Int`: how many milliseconds an answer counts as fresh.
    pub fresh: Option<u32>,
    /// `Int`: after how many milliseconds an answer goes.
    pub keep: Option<u32>,
    /// Starts that run after an answer that was different, each in all open scopes of its kind. That can be another kind than the
    /// one of the source. They take only the scope, or nothing for the app, and have no results.
    pub changed: Vec<u32>,
}

/// Engine capabilities that a module uses, carried in a tagged trailing section of the module bytes.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ModuleNeeds {
    /// Bitmask of `Whens` bits referenced by the module.
    pub whens: u64,
    /// Sorted, deduplicated permanent `Look` IDs referenced by the module.
    pub looks: Vec<u16>,
    /// Sorted, deduplicated `(capability_name, shape_digest)` pairs for engine capabilities, looks, whens, and settings.
    pub caps: Vec<(String, u64)>,
}

impl ModuleNeeds {
    pub fn is_empty(&self) -> bool {
        self.whens == 0 && self.looks.is_empty() && self.caps.is_empty()
    }
}

/// A pure `pub fn` exported for calling from outside Drip (such as a Rust server).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Exported {
    /// Path such as `marks.read_marks`. Sorted and unique.
    pub name: String,
    /// Index in [`Module::starts`]. Its function runs the body and passes results to `worker.gave`.
    pub start: u32,
    /// Parameter names and their shapes in [`Module::shapes`], in declaration order.
    pub inputs: Vec<(String, u16)>,
    /// Shape of the return value in [`Module::shapes`], or `None` for `nil`.
    pub result: Option<u16>,
    /// Shape of the error enum in [`Module::shapes`] when the function returns `T!`.
    pub error: Option<u16>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Module {
    pub settings: settings::Settings,
    pub needs: ModuleNeeds,
    /// Exported pure functions for external callers; empty for normal phone apps.
    pub exports: Vec<Exported>,
    /// A type only names ones before it, except through a record.
    pub types: Vec<Type>,
    pub records: Vec<Record>,
    /// The types of functions that are values.
    pub values: Vec<Values>,
    pub scopes: Vec<Scope>,
    pub states: Vec<ScopeState>,
    pub shapes: Vec<Shape>,
    pub effects: Vec<Effect>,
    pub tells: Vec<Tell>,
    pub starts: Vec<Start>,
    pub sources: Vec<Source>,
    /// The functions of each `Together`. At least one, and the first result of each is a `Bool` that says whether it failed.
    pub groups: Vec<Vec<u32>>,
    pub was: Vec<Was>,
    pub ints: Vec<i64>,
    pub nums: Vec<f64>,
    pub texts: Vec<String>,
    pub funcs: Vec<Func>,
}

/// The registers of a `Call`, `CallF`, `Ask`, `Tell`, `Single`, `Together`, `Open` or `Forget`, from its `a` on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Row {
    pub results: Vec<Type>,
    pub inputs: Vec<Type>,
}

impl Row {
    /// How far the first input is after `a`.
    pub fn before_inputs(&self) -> usize {
        self.results.len().max(1)
    }
}

impl Module {
    /// Nothing for another instruction, or when `k` is outside its table.
    pub fn row(&self, ins: Ins) -> Option<Row> {
        let k = usize::try_from(ins.k).ok()?;
        let types = |of: &[u16]| of.iter().map(|&t| self.types[usize::from(t)]).collect();
        let of = |func: &Func| Row {
            results: types(&func.results),
            inputs: types(&func.regs[..usize::from(func.inputs)]),
        };
        Some(match ins.op {
            Op::Call => of(self.funcs.get(k)?),
            Op::CallF => {
                let of = self.values.get(k)?;
                let mut inputs = types(&of.inputs);
                inputs.insert(0, Type::Func(u16::try_from(k).ok()?));
                Row {
                    results: types(&of.results),
                    inputs,
                }
            }
            Op::Single => of(&self.funcs[self.starts.get(k)?.func as usize]),
            Op::Ask => {
                let effect = self.effects.get(k)?;
                Row {
                    results: types(&effect.results),
                    inputs: types(&effect.inputs),
                }
            }
            Op::Tell => {
                let inputs = self.tells.get(k)?.inputs.iter();
                let own = inputs.filter(|it| it.given.is_none());
                Row {
                    results: Vec::new(),
                    inputs: own.map(|it| self.types[usize::from(it.ty)]).collect(),
                }
            }
            Op::Together => {
                let parts = self.groups.get(k)?.iter();
                let parts: Vec<Row> = parts.map(|&f| of(&self.funcs[f as usize])).collect();
                Row {
                    results: parts.iter().flat_map(|row| row.results.clone()).collect(),
                    inputs: parts.iter().flat_map(|row| row.inputs.clone()).collect(),
                }
            }
            Op::Open | Op::Forget => {
                let kind = u16::try_from(k).ok()?;
                let scope = self.scope(kind)?;
                let mut inputs = types(&scope.key);
                if scope.parent != 0 {
                    inputs.insert(0, Type::Scope(scope.parent));
                }
                let results = match ins.op {
                    Op::Open => vec![Type::Scope(kind)],
                    _ => Vec::new(),
                };
                Row { results, inputs }
            }
            _ => return None,
        })
    }

    /// Which effect an `Ask` or a `Tell` is for. Nothing for another instruction, and for a `Tell` that is for a start.
    pub fn asks(&self, ins: Ins) -> Option<usize> {
        let k = usize::try_from(ins.k).ok()?;
        match ins.op {
            Op::Ask => Some(k),
            Op::Tell => match self.tells.get(k)?.to {
                To::Effect(effect) => Some(effect as usize),
                To::Start(_) => None,
            },
            _ => None,
        }
    }

    /// Nothing for the app, which is kind 0, and for a kind that isn't there.
    pub fn scope(&self, kind: u16) -> Option<&Scope> {
        self.scopes.get(usize::from(kind).checked_sub(1)?)
    }

    /// The types of the values of a state.
    pub fn holds(&self, state: &ScopeState) -> &[u16] {
        &self.funcs[state.first as usize].results
    }

    /// Every state marked `saved` that the first values of this one come from, also through others. That is how one gets another name:
    /// `saved compact = small_rows`.
    pub fn starts_with(&self, state: usize) -> BTreeSet<usize> {
        let mut funcs = vec![self.states[state].first as usize];
        let (mut seen, mut from) = (BTreeSet::from([funcs[0]]), BTreeSet::new());
        while let Some(func) = funcs.pop() {
            for ins in &self.funcs[func].code {
                let next = match ins.op {
                    Op::Call => ins.k as usize,
                    Op::CallF => {
                        // It never calls one that may do something.
                        let cases = self.values[ins.k as usize].cases.iter();
                        let cases = cases.map(|case| case.func as usize);
                        let cases = cases.filter(|&func| !self.funcs[func].does());
                        funcs.extend(cases.filter(|&func| seen.insert(func)));
                        continue;
                    }
                    Op::GetS => {
                        let other = ins.k as usize;
                        if self.states[other].saved.is_some() && other != state {
                            from.insert(other);
                        }
                        self.states[other].first as usize
                    }
                    _ => continue,
                };
                if seen.insert(next) {
                    funcs.push(next);
                }
            }
        }
        from
    }

    /// Whether this type can be in an `Opt`. Any other `T?` has a `Bool` before it.
    fn can_be_nil(&self, t: u16) -> bool {
        matches!(
            self.types.get(usize::from(t)),
            Some(Type::Text | Type::List(_) | Type::Map(..) | Type::Record(_) | Type::Func(_))
        )
    }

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
    /// No step was left.
    Time,
    /// It copied too many items of lists and maps, because something else could still have the old ones. See "Steps".
    Copies,
    Memory,
    Depth,
    Stop(i32),
}
