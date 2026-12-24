//! The order of the blocks of a function.

use crate::ir::*;
use drip_code::Op;

/// Lets nothing go to a block that only goes on to another one.
pub fn thread(func: &mut Func) {
    let to: Vec<BlockId> = (0..func.blocks.len())
        .map(|start| {
            let mut at = start;
            // An empty loop would never end here.
            for _ in 0..func.blocks.len() {
                let block = &func.blocks[at];
                match block.end {
                    // Only a jump of its own can go back to the start of a loop.
                    End::Jump(next)
                        if block.steps.is_empty() && !block.again && !func.blocks[next].again =>
                    {
                        at = next;
                    }
                    _ => break,
                }
            }
            at
        })
        .collect();
    for block in &mut func.blocks {
        for next in block.end.next() {
            *next = to[*next];
        }
    }
}

/// A loop over a list that never gets to its end a second time, as in `for x in xs { return x }`, isn't one. An `Each` could only go
/// back there. A loop around it comes to it again too, but only through its start.
pub fn straighten(func: &mut Func) {
    for block in 0..func.blocks.len() {
        let End::Enter { next, again } = func.blocks[block].end else {
            continue;
        };
        let End::Each {
            of,
            at,
            value,
            done,
            ..
        } = func.blocks[next].end
        else {
            continue;
        };
        if reaches(func, again, next, block) {
            continue;
        }
        func.slots.push(func.slots[at]);
        let one = func.slots.len() - 1;
        let to = &mut func.blocks[next];
        let place = to.place;
        let step = |what, out, from| Step {
            what,
            out: vec![out],
            from,
            place,
        };
        to.steps.push(step(What::Int(1), one, vec![]));
        to.steps.push(step(What::Do(Op::AddI), at, vec![at, one]));
        to.end = End::Find {
            op: Op::TryL,
            of,
            at,
            value,
            there: again,
            missing: done,
        };
        func.blocks[block].end = End::Jump(next);
    }
}

/// Whether there is a way to a block that doesn't go through `not`.
fn reaches(func: &mut Func, from: BlockId, to: BlockId, not: BlockId) -> bool {
    let mut seen = vec![false; func.blocks.len()];
    seen[not] = true;
    let mut left = vec![from];
    while let Some(block) = left.pop() {
        if block == to {
            return true;
        }
        if !std::mem::replace(&mut seen[block], true) {
            left.extend(func.blocks[block].end.next().into_iter().map(|next| *next));
        }
    }
    false
}

/// Whether `if n < 2 { return n }` ends this block. It's best with the `return` out of the way: then the number is in the
/// instruction that compares, and the interpreter does it and the `return` in one step.
fn ends_far(func: &Func, block: BlockId) -> bool {
    let block = &func.blocks[block];
    let End::If { test, yes, .. } = block.end else {
        return false;
    };
    let made = |slot| block.steps.iter().rfind(|step| step.out.contains(&slot));
    matches!(func.blocks[yes].end, End::Give(_))
        && made(test).is_some_and(|step| {
            matches!(step.what, What::Do(Op::LtI | Op::LeI))
                && made(step.from[1]).is_some_and(|it| matches!(it.what, What::Int(_)))
        })
}

/// The blocks that can be reached. Each comes after all that go to it, except for the end of a loop.
pub fn order(func: &mut Func) -> Vec<BlockId> {
    let mut seen = vec![false; func.blocks.len()];
    let mut done = vec![];
    let mut open: Vec<(BlockId, usize)> = vec![(0, 0)];
    seen[0] = true;
    while let Some((block, at)) = open.last_mut() {
        let far = ends_far(func, *block);
        let mut next = func.blocks[*block].end.next();
        if far {
            next.reverse();
        }
        match next.get(*at) {
            Some(next) => {
                *at += 1;
                let next = **next;
                if !seen[next] {
                    seen[next] = true;
                    open.push((next, 0));
                }
            }
            None => {
                done.push(*block);
                open.pop();
            }
        }
    }
    done.reverse();
    done
}
