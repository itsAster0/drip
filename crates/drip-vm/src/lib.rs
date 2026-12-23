//! Runs checked Drip instructions, and keeps the memory they use.

mod arena;
mod heap;
mod load;
mod run;
mod show;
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
    /// Texts, lists, maps and records together. The registers and the module don't count.
    pub bytes: usize,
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

impl Vm {
    /// Takes the address space for `limits.depth` calls at once.
    pub fn new(module: Checked, limits: Limits) -> Self {
        load::load(module, limits)
    }

    /// Runs a function. Its result is good until the next run, which may clean it up unless it is an input there.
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
}
