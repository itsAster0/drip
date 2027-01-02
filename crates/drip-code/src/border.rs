//! What the interpreter and the engine ask of each other. Neither crate knows the other one, so that each can be built and tested
//! alone. `docs/events.md` says in which order the calls come.
//!
//! The interpreter owns every value. The engine decides what runs, and sees a value only as a `u64` that it gives back as it is. The one
//! exception is a number that something was added to: [`More`].
//! Tasks, scopes and versions get their numbers from the engine, starting at 1 and never twice. Names, kinds of scopes and states
//! get theirs from the interpreter, and equal ones have the same number in every version.

pub use crate::more::More;
use crate::pack::Packed;
use crate::views::{Hears, Held};
use crate::{Bug, Checked};

/// The scope of the whole app. Its kind is 0.
pub const APP: u64 = 1;

/// One value that `Undo` and bugs can put back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cell {
    /// A state has a `value` for each of its values, by [`State::first`].
    State { scope: u64, value: u32 },
    /// Each field of each record type has a column of its own.
    Field { column: u32, row: u32 },
}

/// What the engine has to know about a version.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Code {
    /// All kinds of scopes but the app.
    pub kinds: Vec<Kind>,
    /// In the order of the module, which says more about each `saved`.
    pub states: Vec<State>,
    pub starts: Vec<Start>,
    pub sources: Vec<Source>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kind {
    pub kind: u32,
    /// What the script calls it.
    pub name: u32,
    /// The kind around it. 0 is the app.
    pub parent: u32,
    /// [`Rest::Open`] of one closes no other. See [`Scope::many`](crate::Scope::many).
    pub many: bool,
}

/// Two versions fit when a state with the same kind and name has the same `first` in both. That number stands for the name, the
/// types and [`ScopeState::means`](crate::ScopeState::means) together. So a cell never holds a value of another type, whatever the
/// engine does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub kind: u32,
    pub name: u32,
    /// Its values are `first`, `first + 1`, .., as many as `count`.
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Start {
    pub name: u32,
    /// The kind of scope that it runs in. 0 is the app.
    pub kind: u32,
    /// Equal for equal types of all inputs, without the scope that it runs in.
    pub inputs: u32,
    pub after: bool,
    pub every: bool,
}

/// A `source`: the name of its fetch, and each of its states by [`State::first`]. See [`crate::Source`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Source {
    /// The kind of scope that it's in. 0 is the app.
    pub kind: u32,
    pub fetch: u32,
    pub value: u32,
    pub updated: u32,
    pub old: u32,
    pub loading: u32,
    pub error: u32,
    pub fresh: Option<u32>,
    pub keep: Option<u32>,
    /// Quiet copies of `updated` and `loading` for `source.state`, which don't make a view show a source.
    pub seen_updated: Option<u32>,
    pub seen_loading: Option<u32>,
    /// The names of what runs after an answer that was different.
    pub changed: Vec<u32>,
}

/// A value outside of the interpreter, for plugins, the app and tests. The value of an `Opt` is `Nil` or what is in it.
/// `Nil` is also the record that nobody may write, so that a result that doesn't count needs no made-up fields, and a function that
/// isn't there. Another function is a `Record` without fields, because nobody outside can call it.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Nil,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(String),
    List(Vec<Value>),
    /// In its order. No key is there twice.
    Map(Vec<(Value, Value)>),
    /// Its fields.
    Record(Vec<Value>),
    Scope(u64),
    /// A record that stays where it is. Only [`Interpreter::state_values`] and [`Interpreter::row_values`] give it.
    Row(Row),
    /// The record at this place in [`Kept::rows`], and only there.
    Kept(u32),
}

/// A record in the interpreter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Row {
    pub record: u32,
    pub row: u32,
}

/// What the phone kept for a `saved`. A record can be in it several times, and lead to itself.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Kept {
    pub values: Vec<Value>,
    /// The fields of each record.
    pub rows: Vec<Vec<Value>>,
}

impl Value {
    /// How many lists, maps and records can be inside each other. A record can lead to itself, and a value has an end. So one that is
    /// deeper is [`Bug::Depth`](crate::Bug::Depth) at its `Ask`, and doesn't fit when it comes from outside.
    pub const DEEPEST: usize = 100;
}

/// Why [`Interpreter::run`] came back. After the first three the task waits, and that is a pause.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rest {
    /// The name of an effect. Goes on after [`Interpreter::answer`].
    Ask { effect: u32 },
    /// The name of a `single fn` and the scope that it runs in. Goes on after [`Interpreter::pass`].
    Single { start: u32, scope: u64 },
    /// How many functions start at once. Goes on after [`Interpreter::join`].
    Together { parts: u32 },

    /// Opens a scope. No pause. Goes on after [`Interpreter::opened`].
    Open { parent: u64, kind: u32, key: u64 },
    /// Closes a scope. No pause. The next `run` goes on.
    Close { scope: u64 },
    /// Forgets what is saved for this key, which may be open or not. No pause. The next `run` goes on.
    Forget { parent: u64, kind: u32, key: u64 },
    /// Takes back all that this task changed. No pause. The next `run` goes on.
    Undo,

    /// It's over, and its results are there until [`Interpreter::free`].
    Done,
    /// It's over without results: `Quit`, or its scope is gone.
    Stopped,
    /// It's over. The interpreter keeps the bug and its place until the next `run`, for whoever owns it to show.
    Bug,
}

/// What a run asks of the engine in the middle of it. `Live` does this too between runs, for cleanup.
pub trait Engine: Hears {
    /// Comes before a change of a cell, with what it holds, which has the mark, and what is added to that when it's an `AddF` or `AddS`.
    /// Not for a record that this task made since its last pause.
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>);
    /// Whether the engine already has a note for this cell since the last pause (or keeps no notes), so `changes` won't keep `old`.
    fn noted(&self, cell: Cell) -> bool;
    /// The open scope of this kind right inside `parent`.
    fn current(&self, parent: u64, kind: u32) -> Option<u64>;
    /// What the phone kept for this `saved`. `open` and `fill` ask before they run the function for its first values, and only run it
    /// when nothing is there or it doesn't have the types.
    fn saved(&self, scope: u64, first: u32) -> Option<&Kept>;
    /// Every record that the engine knows as part of a `saved`. Cleanup starts from them too, so that no other record gets the row of
    /// one before the engine heard that it's gone.
    fn rows(&self, each: &mut dyn FnMut(Row));
    /// Every note that something can still go back to. Cleanup starts from the row in the cell, and from the old value.
    fn notes(&self, each: &mut dyn FnMut(Cell, u64));
}

/// All that the engine needs to run scripts.
pub trait Interpreter {
    // Names and versions
    fn name(&mut self, text: &str) -> u32;
    fn text(&self, name: u32) -> &str;
    /// Changes no state and runs nothing.
    fn load(&mut self, version: u64, module: Checked) -> Code;
    /// No task needs this version any more.
    fn unload(&mut self, version: u64);

    // Scopes and states
    /// A new scope. Its states get their first values, those of the newest version first. One that isn't there yet reads as zero.
    /// A bug gives `false`, and so does a first value that uses a closed scope or opens one. For the app itself, `parent`, `kind` and `key` are 0.
    /// So is the `key` of a view, whose kind has none.
    fn open(
        &mut self,
        scope: u64,
        parent: u64,
        kind: u32,
        key: u64,
        engine: &mut impl Engine,
    ) -> bool;
    /// After a new version: the same for all states that aren't there yet, in all scopes. A state whose first value has a bug,
    /// or uses a closed scope or opens one, stays zero. Gives how many of those there are.
    fn fill(&mut self, engine: &mut impl Engine) -> usize;
    /// The scope goes, with its states. Its number stays known to be closed.
    fn close(&mut self, scope: u64);
    /// Puts back an old value from a note, or sets what the engine keeps of a source. That is no change, so there is no note of it. Does
    /// nothing for a scope that is closed.
    fn set(&mut self, cell: Cell, old: u64);
    /// All values of this state go from this scope, because no loaded version has it any more or because nobody needs them. Until something
    /// sets it, it reads as zero.
    fn forget(&mut self, scope: u64, first: u32);

    /// The values behind the key of a scope. Of one for `Forget` only until the next `run`.
    fn key_values(&self, key: u64) -> Vec<Value>;
    /// All values of a state. A record in them is a [`Value::Row`], or `Nil` for the one that nobody may write. Nothing when lists and
    /// maps are more than [`Value::DEEPEST`] inside each other.
    fn state_values(&self, scope: u64, first: u32) -> Option<Vec<Value>>;
    /// The same for the fields of a record.
    fn row_values(&self, row: Row) -> Option<Vec<Value>>;
    /// The record that a column belongs to.
    fn record(&self, column: u32) -> u32;
    /// Runs the function that gives a field its value when it's left out, a [`Field::default`](crate::Field::default) of this
    /// version. Nothing after a bug. Each record in it is a new one.
    fn default_value(
        &mut self,
        version: u64,
        func: u32,
        engine: &mut impl Engine,
    ) -> Option<Vec<Value>>;
    /// Runs the function of a [`Turn`](crate::Turn) of this version with what the phone kept. Nothing when that doesn't have the types, or
    /// after a bug.
    fn turn(
        &mut self,
        version: u64,
        func: u32,
        old: &Kept,
        engine: &mut impl Engine,
    ) -> Option<Kept>;

    // Tasks. Each has a stack of its own, until `free`
    /// A new task for a function that something outside starts. When the function is inside a scope, that is `scope`, and `inputs`
    /// are the others. Gives `false`, and makes no task, when they don't fit.
    fn begin(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        inputs: Vec<Value>,
    ) -> bool;
    /// A new task for the `Single` that `caller` waits at.
    fn begin_single(&mut self, task: u64, caller: u64);
    /// A new task for one of the functions of the `Together` that `caller` waits at, counted from 0.
    fn begin_part(&mut self, task: u64, caller: u64, part: u32);
    /// Runs the task until something of [`Rest`] comes up. `used` counts the steps of its whole event since something came from outside.
    /// This adds its own, and ends with `Bug::Time` when they are more than an event may take.
    fn run(&mut self, task: u64, used: &mut u64, engine: &mut impl Engine) -> Rest;
    /// The scopes that its functions are inside of right now.
    fn inside(&self, task: u64) -> Vec<u64>;
    fn free(&mut self, task: u64);

    // What a task waits for
    /// The inputs of the `Ask` that it waits at.
    fn asked(&self, task: u64) -> Vec<Value>;
    /// The inputs of a worker `Ask`, packed into column and text blocks.
    fn asked_packed(&self, task: u64, limit: usize) -> Result<Packed, Bug>;
    /// The results of that `Ask`. When they don't have its types, gives `false` and changes nothing.
    fn answer(&mut self, task: u64, results: Vec<Value>) -> bool;
    /// The packed results of a worker `Ask`. Gives `false` and changes nothing when damaged or wrong types.
    fn answer_packed(&mut self, task: u64, results: Packed) -> bool;
    /// The same for one result that the engine kept: what a screen answered.
    fn answer_held(&mut self, task: u64, held: Held) -> bool;
    /// The result of its `Open`, which is a scope of that kind.
    fn opened(&mut self, task: u64, scope: u64);
    /// Whether `caller` waits at a `Single` with the inputs that `run` began with. Only when all are Int, Num, Bool, Text or
    /// Scope, or there are none.
    fn same(&self, run: u64, caller: u64) -> bool;
    /// The results of `run`, which is done, are those of the `Single` that `caller` waits at.
    fn pass(&mut self, run: u64, caller: u64);
    /// Whether a part that is done gave `true` as its first result.
    fn failed(&self, part: u64) -> bool;
    /// The results of the parts, in their order, are those of the `Together` that `caller` waits at. `None` was stopped, and
    /// gives zeros.
    fn join(&mut self, parts: &[Option<u64>], caller: u64);

    // Memory
    /// Does some cleanup between runs, and says whether there is more to do.
    fn clean(&mut self, work: usize, engine: &impl Engine) -> bool;
}

#[cfg(test)]
mod tests {
    /// The calls in the document are the ones here, in the same order.
    #[test]
    fn the_document_has_every_call() {
        let calls = |text: &str| -> Vec<String> {
            let text: String = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            let calls = text.split("fn ").skip(1).map(|rest| {
                let call = rest.split(';').next().unwrap();
                let call: String = call.chars().filter(|c| !c.is_whitespace()).collect();
                call.replace(",)", ")")
            });
            calls.collect()
        };
        let (code, _) = include_str!("border.rs")
            .split_once("#[cfg(test)]")
            .unwrap();
        let doc = include_str!("../../../docs/events.md");
        let blocks: Vec<_> = doc.split("```").skip(1).step_by(2).collect();
        assert_eq!(calls(&blocks.concat()), calls(code));
    }
}
