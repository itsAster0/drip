//! `all.filter(e => !e.paid)` calls a value. Once `filter` is built into its caller, the value is made right there, so the call can go to the
//! small function itself. Then that one can be built in too.

use crate::ir::*;
use std::collections::HashMap;

/// Which inputs a function calls.
pub fn called_inputs(func: &Func) -> Vec<Slot> {
    let steps = func.blocks.iter().flat_map(|block| &block.steps);
    let calls = steps.filter(|it| matches!(it.what, What::CallValue(_)));
    let mut all: Vec<Slot> = calls.map(|step| step.from[0]).collect();
    all.retain(|&slot| slot < func.inputs);
    all.sort_unstable();
    all.dedup();
    all
}

/// The slots that are set once, by a function that is made a value there.
pub fn made_here(func: &Func) -> Vec<bool> {
    let sets = sets(func);
    let mut made = vec![false; func.slots.len()];
    for step in func.blocks.iter().flat_map(|block| &block.steps) {
        if matches!(step.what, What::Value(_)) && sets[step.out[0]] == 1 {
            made[step.out[0]] = true;
        }
    }
    made
}

/// How often each slot is set. An input comes with a value.
fn sets(func: &Func) -> Vec<u32> {
    let mut sets = vec![0; func.slots.len()];
    sets[..func.inputs].fill(1);
    for block in &func.blocks {
        let steps = block.steps.iter().flat_map(|step| &step.out);
        steps.for_each(|&out| sets[out] += 1);
        let set = match block.end {
            End::Nil { value, .. } | End::Find { value, .. } => vec![value],
            End::Each { at, value, .. } => vec![at, value],
            End::Loop { at, .. } => vec![at],
            _ => vec![],
        };
        set.into_iter().for_each(|slot| sets[slot] += 1);
    }
    sets
}

/// Whether any call is another one now.
pub fn known(func: &mut Func) -> bool {
    let steps = func.blocks.iter().flat_map(|block| &block.steps);
    let calls = |step: &Step| matches!(step.what, What::CallValue(_));
    if !steps.clone().any(calls) {
        return false;
    }
    // A slot that is set once holds the same at each place where it can be read, until the step that sets it runs again. And then what is
    // made from it is made again too, because each slot is set on every way to where it's read.
    let sets = sets(func);
    let mut values = HashMap::new();
    for step in steps {
        if let What::Value(id) = step.what {
            values.insert(step.out[0], (id, step.from.clone()));
        }
    }

    let mut found = false;
    for step in func.blocks.iter_mut().flat_map(|block| &mut block.steps) {
        let What::CallValue(_) = step.what else {
            continue;
        };
        let value = step.from[0];
        let Some((id, takes)) = values.get(&value).filter(|_| sets[value] == 1) else {
            continue;
        };
        // What it takes along could have been set again since it was made.
        if takes.iter().all(|&slot| sets[slot] <= 1) {
            step.what = What::Call(*id);
            step.from.splice(..1, takes.iter().copied());
            found = true;
        }
    }
    found
}
