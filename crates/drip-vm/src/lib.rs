//! Runs checked Drip instructions, and keeps the memory they use.

mod arena;
mod heap;
mod load;
mod run;
mod show;
mod space;
#[cfg(test)]
mod tests;

pub use arena::Arena;

use drip_code::{Bug, Checked};
use heap::{Heap, Kind};
use std::iter;
use std::ops::Deref;

// Item numbers and places in memory are used as `usize` without a check that they fit.
const _: () = assert!(size_of::<usize>() == 8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// For one run.
    pub steps: u64,
    /// Calls inside each other. The function that `run` starts is the first one.
    pub depth: u32,
    /// Items that one run copies because a list or map is shared. More are `Bug::Time`.
    pub copies: u64,
    /// Texts, lists, maps and records that last, together. The registers and the module don't count. A run that
    /// ends with `Bug::Memory` may leave more than this until the next one, but at most what the event had.
    pub bytes: usize,
    /// What one event makes, besides `bytes`. When it's full, what the event still uses moves to where it lasts, so
    /// this is no limit for a script. With 1 MB an event has room for 2,048 texts, 512 lists and 128 maps at a time.
    pub event: usize,
}

/// What a function gave back, as a slice of at most 8.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Results {
    values: [u64; run::FIRST],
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

/// A value that stays between runs, and its type.
#[derive(Clone, Copy)]
struct Slot {
    ty: u16,
    kind: Kind,
    value: u64,
}

/// Gives the heap all that lasts longer than a run. Whatever else keeps values has to come in here.
fn kept(slots: &[Slot]) -> impl Fn(&mut dyn FnMut(Kind, u64)) {
    move |found| {
        for slot in slots {
            found(slot.kind, slot.value);
        }
    }
}

/// One module and everything its functions made.
pub struct Vm {
    module: Checked,
    limits: Limits,
    /// The code of all functions, one after the other, as `load` rewrote it.
    code: Vec<load::Step>,
    funcs: Vec<load::Func>,
    heap: Heap,
    slots: Vec<Slot>,
    /// Registers of all running functions, which lie on each other. The one before those of each function has the place of its
    /// `Call`. Holds `limits.depth` of the largest one.
    stack: Vec<u64>,
    known: run::Known,
    /// Steps of this run that `go` has not taken yet.
    later: u64,
}

// SAFETY: the only parts that can't go to another thread by themselves are the `Rc`s in the heap and the blocks that they
// made. They all belong to this one heap and are never given out, so they go together.
unsafe impl Send for Vm {}

impl Vm {
    /// Takes the address space for `limits.depth` calls at once.
    pub fn new(module: Checked, limits: Limits) -> Self {
        load::load(module, limits)
    }

    /// Runs a function. Each run is one event. Its results are good until the next `run`, `set_slot` or `clean`, and can be
    /// inputs of the first two.
    ///
    /// # Panics
    /// When there is no such function, or the inputs aren't what it takes.
    pub fn run(&mut self, func: usize, inputs: &[u64]) -> Result<Results, Failure> {
        let code = &self.module.funcs[func];
        let types = &code.regs[..usize::from(code.inputs)];
        assert_eq!(inputs.len(), types.len(), "wrong number of inputs");
        for (&value, &ty) in inputs.iter().zip(types) {
            assert!(
                self.heap.has(value, ty),
                "an input isn't a value of its type"
            );
        }
        if self.limits.depth == 0 {
            return Err(Failure {
                bug: Bug::Depth,
                places: Vec::new(),
            });
        }
        for ((&value, &ty), lent) in inputs.iter().zip(types).zip(&code.lent) {
            // The app may keep this one or give it twice, so a function that owns it can't change it in place.
            if !lent {
                let kind = self.heap.kinds[usize::from(ty)];
                self.heap.share(kind.code(), value);
            }
        }
        self.heap.copies = self.limits.copies;
        let len = code.results.len();
        self.stack[run::FIRST..][..inputs.len()].copy_from_slice(inputs);
        // SAFETY: the inputs were tested above, and by the rules of the check all other registers start as `Unset`.
        unsafe { self.go(func)? };
        let mut values = [0; run::FIRST];
        values[..len].copy_from_slice(&self.stack[run::FIRST - len..run::FIRST]);
        Ok(Results { values, len })
    }

    /// Makes a place for a value that stays between runs, and gives its number. It starts as the zero of the type, which
    /// is an index in `Module::types`.
    ///
    /// # Panics
    /// When there is no such type.
    pub fn add_slot(&mut self, ty: u16) -> usize {
        assert!(self.heap.has(0, ty), "zero is a value of every type");
        self.slots.push(Slot {
            ty,
            kind: self.heap.kinds[usize::from(ty)],
            value: 0,
        });
        self.slots.len() - 1
    }

    /// What is in a slot. Good as long as a result.
    pub fn slot(&self, slot: usize) -> u64 {
        self.slots[slot].value
    }

    /// Puts a value in a slot. When there is no memory for it, the slot keeps the old one.
    ///
    /// # Panics
    /// When the value isn't one of the slot's type.
    pub fn set_slot(&mut self, slot: usize, mut value: u64) -> Result<(), Bug> {
        let Slot { ty, kind, .. } = self.slots[slot];
        assert!(self.heap.has(value, ty), "not a value of the slot's type");
        self.heap.try_again();
        let stored = loop {
            if let Ok(stored) = self.heap.store(kind, value) {
                break stored;
            }
            // SAFETY: the value is good, and besides it only the slots are still in use.
            let room = unsafe {
                self.heap
                    .make_room(iter::once((kind, &raw mut value)), &kept(&self.slots))
            };
            if let Err(bug) = room {
                // The value may have moved out of the arena by now, and nothing needs it any more.
                self.heap.try_again();
                // SAFETY: only the slots are still in use.
                let _ = unsafe { self.heap.make_room(iter::empty(), &kept(&self.slots)) };
                return Err(bug);
            }
        };
        self.slots[slot].value = stored;
        Ok(())
    }

    /// Ends the last event, and does some cleanup if enough was made since the last time. Call it between two events, when
    /// there is time. It says whether there is more to do. Without it, the runs do all of the cleanup themselves.
    ///
    /// One unit of `work` is about one field that is read or one text that is freed.
    pub fn clean(&mut self, work: usize) -> bool {
        // SAFETY: only the slots are still in use.
        unsafe { self.heap.clean_between(&kept(&self.slots), work) }
    }

    /// For tests: cleans up all the time, with a piece of this much work at every chance. With `None` only when it's due.
    #[doc(hidden)]
    pub fn always_clean(&mut self, work: Option<usize>) {
        self.heap.always(work);
    }
}
