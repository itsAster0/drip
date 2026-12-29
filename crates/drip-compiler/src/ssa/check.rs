//! Looks whether a function keeps the rules of its form. It runs after each improvement in tests.

use super::*;

/// What is wrong with it.
pub fn check(func: &Func) -> Result<(), String> {
    let flow = Flow::new(func);
    if !flow.before[0].is_empty() {
        return Err("something goes back to the first block".into());
    }
    for (at, value) in func.values.iter().enumerate() {
        if (at < func.inputs) != (value.def == Def::Input) {
            return Err(format!("only the first values are inputs, but not {at}"));
        }
    }
    // Where each step is, and that it's there once.
    let mut home = vec![None; func.steps.len()];
    for &block in &flow.order {
        for (at, &step) in func.blocks[block.at()].steps.iter().enumerate() {
            if home[step.at()].replace((block, at)).is_some() {
                return Err(format!("{step:?} is in two places"));
            }
            for out in func.steps[step.at()].outs() {
                if func.def(out) != Def::Step(step) {
                    return Err(format!("{out:?} isn't made by {step:?}"));
                }
            }
        }
        for &param in &func.blocks[block.at()].params {
            if func.def(param) != Def::Param(block) {
                return Err(format!("{param:?} doesn't belong to {block:?}"));
            }
        }
    }
    // Whether a value is there before the step at this place of a block.
    let is_there = |v: V, block: B, place: usize| match func.values.get(v.at()).map(|v| v.def) {
        None => false,
        Some(Def::Input | Def::Const(_)) => true,
        Some(Def::Param(of)) => {
            flow.is_reached(of)
                && flow.is_after(block, of)
                && func.blocks[of.at()].params.contains(&v)
        }
        Some(Def::Step(step)) => home[step.at()].is_some_and(|(of, at)| {
            if of == block {
                at < place
            } else {
                flow.is_after(block, of)
            }
        }),
    };
    for &id in &flow.order {
        let block = &func.blocks[id.at()];
        for (at, &step) in block.steps.iter().enumerate() {
            if let Some(v) = func.from(step).iter().find(|&&v| !is_there(v, id, at)) {
                return Err(format!(
                    "{v:?} isn't there for {:?} in {id:?}",
                    func.steps[step.at()].what
                ));
            }
        }
        let last = block.steps.len();
        let mut end = block.end;
        let mut reads: Vec<V> = end.reads().map(|v| *v).collect();
        if let End::Give(all) = end {
            reads.extend(func.list(all));
            let types: Vec<u16> = func.list(all).iter().map(|&v| func.ty(v)).collect();
            if types != func.results {
                return Err(format!("{id:?} gives something else than the function"));
            }
        }
        for (edge, own) in end.edges() {
            let (to, with) = (&func.blocks[edge.to.at()], func.with(edge));
            reads.extend(with);
            if to.params.len() != own + with.len() {
                return Err(format!(
                    "{id:?} gives {} values to {:?}, which takes {}",
                    own + with.len(),
                    edge.to,
                    to.params.len()
                ));
            }
            for (&param, &v) in to.params[own..].iter().zip(with) {
                if func.ty(param) != func.ty(v) {
                    return Err(format!("{v:?} has another type than {param:?}"));
                }
            }
        }
        if let Some(v) = reads.iter().find(|&&v| !is_there(v, id, last)) {
            return Err(format!("{v:?} isn't there at the end of {id:?}"));
        }
    }
    Ok(())
}
