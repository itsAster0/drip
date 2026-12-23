//! The order of the blocks of a function.

use crate::ir::*;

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

/// The blocks that can be reached. Each comes after all that go to it, except for the end of a loop.
pub fn order(func: &mut Func) -> Vec<BlockId> {
    let mut seen = vec![false; func.blocks.len()];
    let mut done = vec![];
    let mut open: Vec<(BlockId, usize)> = vec![(0, 0)];
    seen[0] = true;
    while let Some((block, at)) = open.last_mut() {
        let next = func.blocks[*block].end.next();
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
