//! Runs checked Drip instructions, and keeps the memory they use.

#![cfg_attr(not(test), deny(clippy::cast_possible_truncation))]

mod arena;
mod bytes;
#[cfg(test)]
mod dangers;
mod find;
#[cfg(test)]
mod functions;
mod heap;
mod load;
mod many;
mod pack;
#[cfg(feature = "profile")]
pub mod profile;
mod run;
mod show;
#[cfg(feature = "slow")]
pub mod slow;
mod space;
mod task;
#[cfg(test)]
mod tests;
mod value;
mod views;
pub mod workers;
mod world;

pub use arena::Arena;

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row};
use drip_code::{Bug, Checked, fits};
use heap::{Heap, Kind};
use std::iter;
use std::ops::Deref;
use std::sync::Arc;

// Every place in a table fits in 32 bits.
const _: () = assert!(size_of::<usize>() >= 4);

/// Where a text, a list, a map or a row is in its table. `check` and `Heap::has` make sure that it's one of these. A number that a script worked out
/// can be anything, so that one goes through `usize::try_from`.
#[inline(always)]
fn place(handle: u64) -> usize {
    fits!(handle, usize)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// For one task until it pauses, and for its whole event until that waits for something from outside.
    pub steps: u64,
    /// Calls inside each other. The function that `run` starts is the first one.
    pub depth: u32,
    /// Items that a task copies until it pauses, because a list or map is shared or goes outside. More are `Bug::Copies`, or `Bug::Time` when what goes
    /// outside is too large.
    pub copies: u64,
    /// Texts, lists, maps and records that last, together. The registers and the code don't count. A run that
    /// ends with `Bug::Memory` may leave more than this until the next one, but at most what the event had.
    pub bytes: usize,
    /// What one event makes, besides `bytes`. When it's full, what the event still uses moves to where it lasts, so
    /// this is no limit for a script. With 1 MB an event has room for 2,048 texts, 512 lists and 128 maps at a time.
    pub event: usize,
}

impl Limits {
    pub fn for_app(self, settings: drip_code::settings::Settings) -> Self {
        Self {
            steps: settings.steps.into(),
            bytes: settings.memory as usize,
            ..self
        }
    }
}

/// What a function gave back, as a slice of at most 8.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Results {
    values: [u64; task::FIRST],
    len: usize,
}

impl Deref for Results {
    type Target = [u64];
    fn deref(&self) -> &[u64] {
        &self.values[..self.len]
    }
}

/// An instruction of a function in the module.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    pub func: usize,
    pub at: usize,
}

/// A bug and where it was.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Failure {
    pub bug: Bug,
    /// The instruction that had it, and then the `Call` of each caller, from the last one on. At most `MOST`. None when
    /// `Limits::depth` is 0, because then nothing ran.
    pub places: Vec<Place>,
}

impl Failure {
    pub const MOST: usize = 32;
}

/// What the phone tells the developer, such as `Range 12:34 7:5`. No value of the app is in it. `drip bug` shows the lines.
impl std::fmt::Display for Failure {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(to, "{:?}", self.bug)?;
        let mut places = self.places.iter();
        places.try_for_each(|it| write!(to, " {}:{}", it.func, it.at))
    }
}

/// A value that stays between runs, and its type.
#[derive(Clone, Copy)]
struct Slot {
    ty: u16,
    kind: Kind,
    value: u64,
}

/// For what asks no engine.
struct Nobody;

impl drip_code::views::Hears for Nobody {}

impl Engine for Nobody {
    fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

/// The interpreter. As an [`Interpreter`] it runs the tasks of an engine. [`Vm::new`] and [`Vm::run`] are a short way for
/// functions of one module that need no engine.
pub struct Vm {
    limits: Limits,
    names: load::Names,
    heap: Heap,
    world: world::World,
    /// Tasks that are over. Their stacks are used again.
    spare: Vec<task::Task>,
    /// The last number for `Heap::epoch`.
    epoch: u32,
    failures: Vec<(u64, Failure)>,
    /// The types of what a new task gets, only for its room.
    types: Vec<u16>,
    /// See `in_pieces`.
    piece: u64,
    #[cfg(feature = "slow")]
    slow: slow::Slow,
}

// SAFETY: the only parts that can't go to another thread by themselves are the `Rc`s in the heap and the blocks that they
// made. They all belong to this one heap and are never given out, so they go together.
unsafe impl Send for Vm {}

impl Vm {
    /// What the newest version says about the state with this value, and which of its values it is.
    pub fn state_of(&self, value: u32) -> Option<(&drip_code::ScopeState, usize)> {
        let version = self.world.versions.last()?;
        let mut states = version.states.iter().zip(&version.module.states);
        states.find_map(|(it, state)| {
            let at = value.checked_sub(it.first)?;
            (at < u32::from(it.count)).then_some((state, at as usize))
        })
    }

    /// What a module calls the record of this column, and which of its fields it is.
    pub fn field_of(&self, column: u32) -> (&str, usize) {
        let record = self.heap.record_of[column as usize];
        let first = self.heap.tables[usize::from(record)].first;
        (self.names.record(record), column as usize - first)
    }

    /// Without any version yet, for an engine.
    pub fn empty(limits: Limits) -> Self {
        Self::sharing(limits, None)
    }

    /// The same for a worker, which also stays in what all of them share.
    fn sharing(limits: Limits, shared: Option<Arc<workers::Shared>>) -> Self {
        Self {
            limits,
            names: load::Names::default(),
            heap: Heap::new(limits.bytes, limits.event, shared),
            world: world::World::default(),
            spare: Vec::new(),
            epoch: 0,
            failures: Vec::new(),
            types: Vec::new(),
            piece: u64::MAX,
            #[cfg(feature = "slow")]
            slow: slow::Slow::default(),
        }
    }

    /// With one module, for [`Vm::run`]. Its version is number 1.
    pub fn new(module: Checked, limits: Limits) -> Self {
        let mut vm = Self::empty(limits);
        vm.load(1, module);
        vm
    }

    /// The number of a type of the first version.
    fn ty(&self, ty: u16) -> u16 {
        self.world.versions[0].types[usize::from(ty)]
    }

    /// Runs a function without an engine. Each run is one event. Its results are good until the next `run`, `set_slot` or `clean`,
    /// and can be inputs of the first two. Before the first one, the states of the app get their first values.
    ///
    /// # Panics
    /// When there is no such function, the inputs aren't what it takes, or it asks the engine for something.
    pub fn run(&mut self, func: usize, inputs: &[u64]) -> Result<Results, Failure> {
        if !self.world.is_open(APP) && !Interpreter::open(self, APP, 0, 0, 0, &mut Nobody) {
            Interpreter::close(self, APP);
            self.world.scopes.remove(&APP);
            return Err(self.failures.pop().expect("a first value had a bug").1);
        }
        let mut task = self.new_task(0, 0, func);
        let code = &self.world.versions[0].module.funcs[func];
        let types = &code.regs[..usize::from(code.inputs)];
        assert_eq!(inputs.len(), types.len(), "wrong number of inputs");
        for ((&value, &ty), lent) in inputs.iter().zip(types).zip(&code.lent) {
            let ty = self.ty(ty);
            assert!(
                self.world.has(&self.heap, value, ty),
                "an input isn't a value of its type"
            );
            // The app may keep this one or give it twice, so a function that owns it can't change it in place.
            if !lent {
                let kind = self.heap.kinds[usize::from(ty)];
                self.heap.share(kind.code(), value);
            }
        }
        let len = code.results.len();
        task.stack[task::FIRST..][..inputs.len()].copy_from_slice(inputs);
        let rest = self.resume(&mut task, &mut 0, &mut Nobody);
        let mut values = [0; task::FIRST];
        values[..len].copy_from_slice(task.results(len));
        self.recycle(task);
        match rest {
            Rest::Done => Ok(Results { values, len }),
            Rest::Bug => Err(self.failures.pop().expect("it was just kept").1),
            _ => panic!("the function needs an engine"),
        }
    }

    /// Makes a place for a value that stays between runs, and gives its number. It starts as the zero of the type, which
    /// is an index in `Module::types`.
    ///
    /// # Panics
    /// When there is no such type.
    pub fn add_slot(&mut self, ty: u16) -> usize {
        let ty = self.ty(ty);
        self.world.slots.push(Slot {
            ty,
            kind: self.heap.kinds[usize::from(ty)],
            value: 0,
        });
        self.world.slots.len() - 1
    }

    /// What is in a slot. Good as long as a result.
    pub fn slot(&self, slot: usize) -> u64 {
        self.world.slots[slot].value
    }

    /// Puts a value in a slot. When there is no memory for it, the slot keeps the old one.
    ///
    /// # Panics
    /// When the value isn't one of the slot's type.
    pub fn set_slot(&mut self, slot: usize, mut value: u64) -> Result<(), Bug> {
        let Slot { ty, kind, .. } = self.world.slots[slot];
        assert!(
            self.world.has(&self.heap, value, ty),
            "not a value of the slot's type"
        );
        self.heap.try_again();
        let stored = loop {
            if let Ok(stored) = self.heap.store(kind, value) {
                break stored;
            }
            // SAFETY: the value is good, and besides it nothing runs, so `World::kept` gives all that is in use.
            let room = unsafe {
                self.heap.make_room(
                    iter::once((kind, &raw mut value)),
                    &self.world.kept(&Nobody),
                )
            };
            if let Err(bug) = room {
                // The value may have moved out of the arena by now, and nothing needs it any more.
                self.heap.try_again();
                // SAFETY: nothing runs, so `World::kept` gives all that is in use.
                let _ = unsafe {
                    self.heap
                        .make_room(iter::empty(), &self.world.kept(&Nobody))
                };
                return Err(bug);
            }
        };
        self.world.slots[slot].value = stored;
        Ok(())
    }

    /// Bytes of lasting values charged to the app, without module text.
    pub fn used(&self) -> usize {
        self.heap.used()
    }

    /// Request a full pass. The engine supplies the roots as usual between events.
    pub fn start_clean(&mut self) {
        self.heap.start_clean();
    }

    /// Between events. Always leave room for the values that are there.
    pub fn set_limit(&mut self, bytes: usize) -> usize {
        self.limits.bytes = bytes.max(self.used());
        self.heap.set_limit(self.limits.bytes);
        self.limits.bytes
    }

    /// Ends the last event, and does some cleanup if enough was made since the last time. Call it between two events, when
    /// there is time. It says whether there is more to do. Without it, the runs do all of the cleanup themselves.
    ///
    /// One unit of `work` is about one field that is read or one text that is freed.
    pub fn clean(&mut self, work: usize) -> bool {
        // SAFETY: nothing runs, so `World::kept` gives all that is in use.
        unsafe { self.heap.clean_between(&self.world.kept(&Nobody), work) }
    }

    /// For tests: cleans up all the time, with a piece of this much work at every chance. With `None` only when it's due.
    #[doc(hidden)]
    pub fn always_clean(&mut self, work: Option<usize>) {
        self.heap.always(work);
    }

    /// For tests: a run rests after about so many steps, as that of a worker does, and then goes on.
    #[doc(hidden)]
    pub fn in_pieces(&mut self, steps: u64) {
        self.piece = steps;
    }

    /// For tests: a loop takes many rows at a time from so many on, and with `None` always one by one.
    #[doc(hidden)]
    pub fn many_from(&mut self, least: Option<usize>) {
        self.heap.least = least.unwrap_or(usize::MAX);
    }
}
