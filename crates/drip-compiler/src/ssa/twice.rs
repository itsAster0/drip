//! Takes the answer that is there already, when a step does the same again with the same values.
//!
//! Values never change, so the second answer is the first one, and it can't be a bug when that wasn't one. What reads a field or a state isn't
//! looked at here, because that can be another one by then. Neither is what makes a list or a map: two places with the same one would have to
//! copy it when they change it.

use super::*;
use crate::improve::{Improvement, is_on};

/// A step and what it reads.
type Asked = (Op, V, Option<V>);

/// Says whether there was one.
pub fn twice(func: &mut Func) -> bool {
    if !is_on(Improvement::Fold) {
        return false;
    }
    let flow = Flow::new(func);
    let mut same = Same::new(func);
    let mut any = false;
    // Where each answer is made.
    let mut known: HashMap<Asked, Vec<(B, V)>> = HashMap::new();
    for &block in &flow.order {
        for at in 0..func.blocks[block.at()].steps.len() {
            let id = func.blocks[block.at()].steps[at];
            let list = func.steps[id.at()].from;
            func.rename_list(list, &mut same);
            let (What::Do(op), Some(out)) = (func.steps[id.at()].what, func.steps[id.at()].out())
            else {
                continue;
            };
            let from = match *func.from(id) {
                [a] => (a, None),
                [a, b] => (a, Some(b)),
                _ => continue,
            };
            if !gives_the_same(op) {
                continue;
            }
            let made = known.entry((op, from.0, from.1)).or_default();
            let before = made.iter().find(|(of, v)| {
                // An empty `Opt` or item can be of any type.
                flow.is_after(block, *of) && func.values[v.at()].ty == func.values[out.at()].ty
            });
            if let Some(&(_, v)) = before {
                same.set(out, v);
                any = true;
            } else {
                made.push((block, out));
            }
        }
    }
    if any {
        func.rename(&mut same);
        // Some of these could be a bug, so nothing else would take them out.
        for block in &mut func.blocks {
            let steps = &func.steps;
            block.steps.retain(|step| {
                let out = steps[step.at()].out();
                out.is_none_or(|out| same.find(out) == out)
            });
        }
    }
    any
}

fn gives_the_same(op: Op) -> bool {
    matches!(
        op,
        Op::AddI
            | Op::SubI
            | Op::MulI
            | Op::DivI
            | Op::RemI
            | Op::AddN
            | Op::SubN
            | Op::MulN
            | Op::DivN
            | Op::RemN
            | Op::ToNum
            | Op::Floor
            | Op::EqI
            | Op::LtI
            | Op::LeI
            | Op::EqN
            | Op::LtN
            | Op::LeN
            | Op::EqT
            | Op::LtT
            | Op::EqR
            | Op::Not
            | Op::LenL
            | Op::LenM
            | Op::LenT
            | Op::Join
            | Op::JoinL
            | Op::IntT
            | Op::NumT
            | Op::CharT
            | Op::FindT
            | Op::ReadN
    )
}
