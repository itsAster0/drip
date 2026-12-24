//! `all.filter(e => !e.paid)` calls a value: a function looks up which one it is and calls that. Once `filter` is built into its caller,
//! the value is made right there, so the call can go to the small function itself. Then that one can be built in too.

use crate::ir::*;
use std::collections::HashMap;

/// For each function that calls a value: the functions that it can be. A value has its place in here as its first field, and in the
/// others what it takes along.
pub type Cases<'a> = HashMap<FuncId, &'a [(FuncId, Vec<u16>)]>;

/// Which inputs a function calls.
pub fn called_inputs(func: &Func, cases: &Cases) -> Vec<Slot> {
    let steps = func.blocks.iter().flat_map(|block| &block.steps);
    let calls = steps.filter(|it| matches!(it.what, What::Call(id) if cases.contains_key(&id)));
    let mut all: Vec<Slot> = calls.map(|step| step.from[0]).collect();
    all.retain(|&slot| slot < func.inputs);
    all.sort_unstable();
    all.dedup();
    all
}

/// The slots that are set once, by a record that is made there. A function that is a value is one of these.
pub fn made_here(func: &Func) -> Vec<bool> {
    let sets = sets(func);
    let mut made = vec![false; func.slots.len()];
    for step in func.blocks.iter().flat_map(|block| &block.steps) {
        if matches!(step.what, What::New(_)) && sets[step.out[0]] == 1 {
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
pub fn known(func: &mut Func, cases: &Cases) -> bool {
    let steps = func.blocks.iter().flat_map(|block| &block.steps);
    let calls = |step: &Step| matches!(step.what, What::Call(id) if cases.contains_key(&id));
    if !steps.clone().any(calls) {
        return false;
    }
    // A slot that is set once holds the same at each place where it can be read, until the step that sets it runs again. And then what is
    // made from it is made again too, because each slot is set on every way to where it's read.
    let sets = sets(func);
    let mut values = HashMap::new();
    let mut numbers = HashMap::new();
    for step in steps {
        match &step.what {
            What::New(places) => {
                drop(values.insert(step.out[0], (places.clone(), step.from.clone())))
            }
            What::Int(number) => drop(numbers.insert(step.out[0], *number)),
            _ => {}
        }
    }

    let mut found = false;
    for step in func.blocks.iter_mut().flat_map(|block| &mut block.steps) {
        let What::Call(id) = step.what else { continue };
        let Some(cases) = cases.get(&id) else {
            continue;
        };
        let value = step.from[0];
        let Some((places, made)) = values.get(&value).filter(|_| sets[value] == 1) else {
            continue;
        };
        let takes = &made[1..];
        let number = numbers.get(&made[0]).filter(|_| sets[made[0]] == 1);
        let case = number.and_then(|&number| cases.get(usize::try_from(number).ok()?));
        // What it takes along could have been set again since it was made.
        if let Some((to, own)) = case
            && places[1..] == **own
            && takes.iter().all(|&slot| sets[slot] <= 1)
        {
            step.what = What::Call(*to);
            step.from.splice(..1, takes.iter().copied());
            found = true;
        }
    }
    found
}
