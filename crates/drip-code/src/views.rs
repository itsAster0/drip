//! What the interpreter and the engine ask of each other for screens, besides [`border`](crate::border). `docs/views.md` says what
//! it is for.

use crate::border::{Cell, Value};

/// A value that the engine keeps, and gives back as it is. `ty` is the number of its type in every version.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Held {
    pub ty: u16,
    pub value: u64,
}

/// An input of an effect that [tells](crate::Effect::tells).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Told<'a> {
    /// An `Opt` without a value.
    Nil,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(&'a str),
    /// Anything else. When a start has the name of the effect, all inputs come like this, because they are for that start.
    Held(Held),
}

/// Stands for which scope of this kind is open right inside `parent`. No state has such a number.
pub fn open_in(parent: u64, kind: u32) -> Cell {
    Cell::State {
        scope: parent,
        value: u32::MAX - kind,
    }
}

/// What an engine hears in the middle of a run. One without screens leaves all of it out.
pub trait Hears {
    /// Whether it wants [`reads`](Self::reads). Without it, a run does nothing for them.
    const READS: bool = false;
    /// Comes before a read of a cell. Row 0 of a column, which is no record, stands for all of its rows.
    fn reads(&mut self, _: Cell) {}
    /// The task asks for an effect that tells. The run goes on right after it.
    fn tells(&mut self, _effect: u32, _inputs: &mut dyn Iterator<Item = Told<'_>>) {}
    /// Every value that it still keeps. Cleanup starts from these too.
    fn held(&self, _each: &mut dyn FnMut(Held)) {}
}

/// What an engine with screens needs of the interpreter.
pub trait Draws {
    /// As [`Interpreter::begin`](crate::border::Interpreter::begin), with values that the engine kept before the others.
    fn begin_held(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        held: &[Held],
        inputs: Vec<Value>,
    ) -> bool;
    /// Whether a view that gets one instead of the other shows the same. A record that a script can change is only like itself.
    fn alike(&self, one: Held, other: Held) -> bool;
    /// The items of a list, each with a number that finds it again in another list.
    fn items(&self, list: Held, each: &mut dyn FnMut(Held, u64));
}
