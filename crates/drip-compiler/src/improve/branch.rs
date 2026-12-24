//! A small function gives a `bool`, and the `if` around it asks what it gave. Once the function is built in, most ways to that `if` know
//! the answer already.

use crate::ir::*;
use drip_code::Op;

pub fn branch(func: &mut Func) {
    // Each round can only bring a test closer to where its answer comes from, except in a loop that never ends.
    for _ in 0..func.blocks.len() {
        let reads = reads(func);
        let mut again = false;
        for at in 0..func.blocks.len() {
            again |= asks_here(func, at) | turn(&mut func.blocks[at], &reads) | knows(func, at);
        }
        if !again {
            break;
        }
    }
}

/// How often each slot is read, in the blocks that something goes to.
fn reads(func: &mut Func) -> Vec<u32> {
    let mut reads = vec![0; func.slots.len()];
    let mut seen = vec![false; func.blocks.len()];
    let mut left = vec![0];
    while let Some(at) = left.pop() {
        if std::mem::replace(&mut seen[at], true) {
            continue;
        }
        let block = &mut func.blocks[at];
        let steps = block.steps.iter().flat_map(|step| &step.from);
        steps.for_each(|&slot| reads[slot] += 1);
        let slots = block.end.slots().into_iter();
        slots.for_each(|slot| reads[*slot] += 1);
        left.extend(block.end.next().into_iter().map(|next| *next));
    }
    reads
}

/// A block that goes on to nothing but a test asks for itself.
fn asks_here(func: &mut Func, at: BlockId) -> bool {
    let End::Jump(next) = func.blocks[at].end else {
        return false;
    };
    let next = &func.blocks[next];
    let is_test = matches!(next.end, End::If { .. }) && next.steps.is_empty() && !next.again;
    if is_test {
        let (end, place) = (next.end.clone(), next.place);
        (func.blocks[at].end, func.blocks[at].place) = (end, place);
    }
    is_test
}

/// `if !a { b } else { c }` is `if a { c } else { b }`, and a copy is what it's a copy of.
fn turn(block: &mut Block, reads: &[u32]) -> bool {
    let End::If { test, yes, no } = block.end else {
        return false;
    };
    let Some(at) = block.steps.iter().rposition(|it| it.out.contains(&test)) else {
        return false;
    };
    let (yes, no) = match block.steps[at].what {
        What::Do(Op::Not) => (no, yes),
        What::Copy => (yes, no),
        _ => return false,
    };
    let of = block.steps[at].from[0];
    if block.steps[at..].iter().any(|it| it.out.contains(&of)) {
        return false;
    }
    if reads[test] == 1 {
        // Or a way to this block couldn't leave it out.
        block.steps.remove(at);
    }
    block.end = End::If { test: of, yes, no };
    true
}

/// A test of what this block has just set isn't one.
fn knows(func: &mut Func, at: BlockId) -> bool {
    let block = &mut func.blocks[at];
    let End::If { test, yes, no } = block.end else {
        return false;
    };
    let set = block.steps.iter().rfind(|step| step.out.contains(&test));
    let Some(What::Bool(is)) = set.map(|step| &step.what) else {
        return false;
    };
    block.end = End::Jump(if *is { yes } else { no });
    true
}
