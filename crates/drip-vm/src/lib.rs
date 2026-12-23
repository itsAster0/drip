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
use heap::Heap;

// Item numbers and places in memory are used as `usize` without a check that they fit.
const _: () = assert!(size_of::<usize>() == 8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// For one run.
    pub steps: u64,
    /// Calls inside each other. The function that `run` starts is the first one.
    pub depth: u32,
    /// Texts, lists, maps and records that last, together. The registers and the module don't count. A run that
    /// ends with `Bug::Memory` may leave more than this until the next one, but at most what the event had.
    pub bytes: usize,
    /// What one event makes, besides `bytes`. When it's full, what the event still uses moves to where it lasts, so
    /// this is no limit for a script. With 1 MB an event has room for 2,048 texts, 512 lists and 128 maps at a time.
    pub event: usize,
}

/// One module and everything its functions made.
pub struct Vm {
    module: Checked,
    limits: Limits,
    /// The code of all functions, one after the other, as `load` rewrote it.
    code: Vec<load::Step>,
    funcs: Vec<load::Func>,
    heap: Heap,
    /// Registers of all running functions, and before those of each one the place of its `Call`. Holds `limits.depth` of the largest one.
    stack: Vec<u64>,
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

    /// Runs a function. Each run is one event. Its result is good until the next run, and can be an input of that one or
    /// go into a slot before it.
    ///
    /// # Panics
    /// When there is no such function, or the inputs aren't what it takes.
    pub fn run(&mut self, func: usize, inputs: &[u64]) -> Result<Option<u64>, Bug> {
        let types = &self.module.funcs[func].regs[..usize::from(self.funcs[func].inputs)];
        assert_eq!(inputs.len(), types.len(), "wrong number of inputs");
        for (&value, &ty) in inputs.iter().zip(types) {
            assert!(
                self.heap.has(value, ty),
                "an input isn't a value of its type"
            );
        }
        if self.limits.depth == 0 {
            return Err(Bug::Depth);
        }
        let regs = &mut self.stack[1..][..self.funcs[func].regs];
        regs.fill(0);
        regs[..inputs.len()].copy_from_slice(inputs);
        // SAFETY: the module is checked and `load` made the rest from it. The inputs were tested above, and the
        // other registers are zero, which is good for every type.
        unsafe { self.go(func) }
    }

    /// Makes a place for a value that stays between runs, and gives its number. It starts as the zero of the type, which
    /// is an index in `Module::types`.
    ///
    /// # Panics
    /// When there is no such type.
    pub fn add_slot(&mut self, ty: u16) -> usize {
        assert!(self.heap.has(0, ty), "zero is a value of every type");
        self.heap.slots.push((ty, 0));
        self.heap.slots.len() - 1
    }

    /// What is in a slot. Good until the next run, like a result.
    pub fn slot(&self, slot: usize) -> u64 {
        self.heap.slots[slot].1
    }

    /// Puts a value in a slot. When there is no memory for it, the slot keeps the old one.
    ///
    /// # Panics
    /// When the value isn't one of the slot's type.
    pub fn set_slot(&mut self, slot: usize, value: u64) -> Result<(), Bug> {
        let ty = self.heap.slots[slot].0;
        assert!(self.heap.has(value, ty), "not a value of the slot's type");
        let code = self.heap.kinds[usize::from(ty)].code();
        self.heap.slots[slot].1 = self.heap.store(code, value)?;
        Ok(())
    }
}
