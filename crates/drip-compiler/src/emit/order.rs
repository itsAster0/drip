//! Puts the blocks of a function in a row, so that each edge can become a jump.

use crate::ssa::*;
use drip_code::Op;

/// Gives each loop over a list that never gets to its end a second time, as in `for x in xs { return x }`, another end. An `Each` could only
/// go back there.
pub fn straighten(func: &mut Func, int: u16) {
    let flow = Flow::new(func);
    for &block in &flow.order {
        let End::Each {
            of,
            at,
            again,
            done,
        } = func.blocks[block.at()].end
        else {
            continue;
        };
        let mut before = flow.before[block.at()].iter();
        if before.any(|&it| flow.is_after(it, again.to)) {
            continue;
        }
        let place = func.blocks[block.at()].place;
        let next = add_one(func, block, at, int, place);
        let mut with = vec![next];
        with.extend(func.with(again));
        let there = Edge {
            to: again.to,
            with: func.add_list(&with),
        };
        func.blocks[block.at()].end = End::Find {
            op: Op::TryL,
            of,
            at: next,
            there,
            missing: done,
        };
    }
}

/// `at + 1` at the end of a block.
fn add_one(func: &mut Func, block: B, at: V, int: u16, place: crate::ir::Place) -> V {
    if let Some(Const::Int(at)) = func.as_const(at)
        && let Some(next) = at.checked_add(1)
    {
        return func.constant(int, Const::Int(next));
    }
    let one = func.constant(int, Const::Int(1));
    let step = func.step(What::Do(Op::AddI), &[at, one], &[int], place);
    func.blocks[block.at()].steps.push(step);
    let out = func.steps[step.at()].out();
    out.expect("it has one value")
}

/// Makes a block of its own for each edge that needs a place for something: for the values that go along it, or for the jump back that an `If`
/// can't do. When nothing is left to do there in the end, nobody goes through it.
pub fn split(func: &mut Func, int: u16, bool: u16) {
    let flow = Flow::new(func);
    for &block in &flow.order {
        let place = func.blocks[block.at()].place;
        let mut end = func.blocks[block.at()].end;
        if matches!(end, End::Jump(_)) {
            continue;
        }
        if let End::Loop {
            at,
            to,
            again,
            done,
        } = end
            && !can_give_early(func, block, [at, to], again, done)
        {
            let next = add_one(func, block, at, int, place);
            let step = func.step(What::Do(Op::LtI), &[next, to], &[bool], place);
            func.blocks[block.at()].steps.push(step);
            let mut with = vec![next];
            with.extend(func.with(again));
            end = End::If {
                test: func.steps[step.at()].out().expect("it has one value"),
                yes: Edge {
                    to: again.to,
                    with: func.add_list(&with),
                },
                no: done,
            };
        }
        let goes_back = matches!(end, End::Loop { .. } | End::Each { .. });
        let owns: Vec<usize> = end.edges().map(|(_, own)| own).collect();
        for (at, edge) in end.edges_mut().enumerate() {
            // These give their values before they go back.
            if goes_back && owns[at] > 0 {
                continue;
            }
            let is_back = flow.place[edge.to.at()] <= flow.place[block.at()];
            if edge.with.len() == 0 && !is_back {
                continue;
            }
            let new = func.block(place);
            // What the end of this block gives goes through it.
            let mut with = vec![];
            for param in 0..owns[at] {
                let ty = func.ty(func.blocks[edge.to.at()].params[param]);
                with.push(func.param(new, ty));
            }
            with.extend(func.with(*edge));
            let on = Edge {
                to: edge.to,
                with: func.add_list(&with),
            };
            func.blocks[new.at()].end = End::Jump(on);
            *edge = Edge {
                to: new,
                with: List::NONE,
            };
        }
        func.blocks[block.at()].end = end;
    }
}

/// Whether the values for the next round can be put in their places before the `Loop`, which may also not go back. What goes along to `done` and is
/// overwritten by that gets a copy.
fn can_give_early(func: &mut Func, block: B, reads: [V; 2], again: Edge, done: Edge) -> bool {
    let takes = func.blocks[again.to.at()].params.clone();
    if takes[1..].iter().any(|v| reads.contains(v)) {
        return false;
    }
    // Nobody may read the old ones after the loop.
    let mut seen = vec![false; func.blocks.len()];
    seen[again.to.at()] = true;
    let mut left = vec![done.to];
    while let Some(block) = left.pop() {
        if std::mem::replace(&mut seen[block.at()], true) {
            continue;
        }
        let mut old = false;
        func.each_read(block, |v| old |= takes.contains(&v));
        if old {
            return false;
        }
        left.extend(func.blocks[block.at()].end.edges().map(|(edge, _)| edge.to));
    }
    let place = func.blocks[block.at()].place;
    for take in takes {
        if !func.with(done).contains(&take) {
            continue;
        }
        let step = func.step(What::Copy, &[take], &[func.ty(take)], place);
        func.blocks[block.at()].steps.push(step);
        let copy = func.steps[step.at()].out().expect("it has one value");
        for edge in [again, done] {
            let with = func.list_mut(edge.with).iter_mut();
            with.filter(|v| **v == take).for_each(|v| *v = copy);
        }
    }
    true
}

/// Whether `if n < 2 { return n }` ends this block. It's best with the `return` out of the way: then the number is in the
/// instruction that compares, and the interpreter does it and the `return` in one step.
fn ends_far(func: &Func, block: B) -> bool {
    let End::If { test, yes, .. } = func.blocks[block.at()].end else {
        return false;
    };
    matches!(func.blocks[yes.to.at()].end, End::Give(_))
        && func.made(test).is_some_and(|step| {
            matches!(step.what, What::Do(Op::LtI | Op::LeI))
                && func.as_const(func.list(step.from)[1]).is_some()
        })
}

/// The blocks that can be reached. Each comes after all that go to it, except for the end of a loop.
pub fn order(func: &Func) -> Vec<B> {
    let next = |block: B| {
        let edges = func.blocks[block.at()].end.edges();
        let mut next: Vec<B> = edges.map(|(edge, _)| edge.to).collect();
        if ends_far(func, block) {
            next.reverse();
        }
        // The end of a loop over a list comes after its start.
        for at in (0..next.len()).rev() {
            if let End::Each { again, .. } = func.blocks[next[at].at()].end {
                next.insert(at, again.to);
            }
        }
        next
    };
    let mut seen = vec![false; func.blocks.len()];
    let mut done = vec![];
    let mut open = vec![(B(0), next(B(0)).into_iter())];
    seen[0] = true;
    while let Some((block, left)) = open.last_mut() {
        match left.next() {
            Some(to) => {
                if !std::mem::replace(&mut seen[to.at()], true) {
                    open.push((to, next(to).into_iter()));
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
