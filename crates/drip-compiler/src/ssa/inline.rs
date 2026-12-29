//! Builds small functions into the ones that call them, because a call is the slowest thing that a script does.
//!
//! What a program does stays the same. Each step keeps its own place in the source, so a bug still shows the line in the small
//! function, and which calls led there.
//!
//! `all.filter(e => !e.paid)` calls a value. Once `filter` is built into its caller, the value is made right there, so the call can go to the
//! small function itself. Then that one can be built in too.

use super::*;
use crate::improve::{Improvement, is_on};
use std::collections::VecDeque;

/// A function with at most about this many steps, and this many inputs, is small. With twice as many nothing measured got
/// faster, and the module of the attendance example got a quarter larger.
const SMALL: usize = 16;
/// The same for one that calls a value it gets, such as `max`, where that value is made. Then the call of the value goes away too, and that is
/// the slowest thing in it.
const LARGE: usize = 40;
/// How many steps may come into one function in all.
const MOST: usize = 800;

/// A function that can be built in.
struct Small {
    func: Func,
    /// The blocks that can be reached, from the first one on.
    blocks: Vec<B>,
    size: usize,
    /// The inputs that are functions which it calls.
    values: Vec<usize>,
}

/// Puts small functions in the place of their calls, and says how many calls are gone. `ids` are the functions to look at, in order. The
/// ones that they call are among them.
pub fn inline(funcs: &mut HashMap<FuncId, Func>, ids: &[FuncId], texts: &mut Texts) -> usize {
    let (order, circle) = order(funcs, ids);
    let mut small: HashMap<FuncId, Small> = HashMap::new();
    let mut count = 0;
    for (at, id) in order.iter().enumerate() {
        let func = funcs.get_mut(id).expect("each one is there");
        super::simplify::simplify(func, texts);
        let mut room = MOST;
        loop {
            let direct = is_on(Improvement::Known) && direct(func);
            let more = take_in(func, &small, &mut room);
            count += more;
            if !direct && more == 0 {
                break;
            }
            super::simplify::simplify(func, texts);
        }
        debug_assert_eq!(check(func), Ok(()));
        // One that calls itself, also through others, would never be finished.
        if !circle.contains(&at)
            && is_on(Improvement::Inline)
            && let Some(one) = Small::of(func)
        {
            small.insert(*id, one);
        }
    }
    count
}

/// Lets calls of a value go to the function, where the value is made here. Says whether there was one.
fn direct(func: &mut Func) -> bool {
    let mut found = false;
    for block in 0..func.blocks.len() {
        for at in 0..func.blocks[block].steps.len() {
            let id = func.blocks[block].steps[at];
            let What::CallValue(_) = func.steps[id.at()].what else {
                continue;
            };
            let from = func.from(id);
            let Some(made) = func.made(from[0]) else {
                continue;
            };
            let What::Value(to) = made.what else {
                continue;
            };
            let all = [func.list(made.from), &from[1..]].concat();
            let from = func.add_list(&all);
            let step = &mut func.steps[id.at()];
            (step.what, step.from) = (What::Call(to), from);
            found = true;
        }
    }
    found
}

/// Each function after the ones that it calls. In between, at the places in the range, are the ones that call themselves, and
/// the few that lie on a way from one of those to another.
fn order(funcs: &HashMap<FuncId, Func>, ids: &[FuncId]) -> (Vec<FuncId>, std::ops::Range<usize>) {
    let calls = |id: &FuncId| {
        let mut all: Vec<FuncId> = funcs[id].uses().collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let to: HashMap<FuncId, Vec<FuncId>> = ids.iter().map(|id| (*id, calls(id))).collect();
    let mut from: HashMap<FuncId, Vec<FuncId>> = HashMap::new();
    for id in ids {
        for called in &to[id] {
            from.entry(*called).or_default().push(*id);
        }
    }
    // Takes the ones that wait for nobody, then the ones that waited only for those, and so on.
    let peel = |left: &[FuncId], waits_for: &HashMap<FuncId, Vec<FuncId>>, next: &HashMap<_, _>| {
        let mut waits: HashMap<FuncId, usize> = left.iter().map(|id| (*id, 0)).collect();
        for id in left {
            let all = waits_for.get(id).map_or(&[][..], Vec::as_slice);
            let count = all.iter().filter(|other| waits.contains_key(other)).count();
            waits.insert(*id, count);
        }
        let mut ready: VecDeque<FuncId> =
            left.iter().copied().filter(|id| waits[id] == 0).collect();
        let mut done = vec![];
        while let Some(id) = ready.pop_front() {
            done.push(id);
            waits.remove(&id);
            let next: &Vec<FuncId> = match next.get(&id) {
                Some(next) => next,
                None => continue,
            };
            for other in next {
                if let Some(count) = waits.get_mut(other) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(*other);
                    }
                }
            }
        }
        let left: Vec<FuncId> = left
            .iter()
            .copied()
            .filter(|id| waits.contains_key(id))
            .collect();
        (done, left)
    };
    let (mut all, left) = peel(ids, &to, &from);
    let (mut last, circle) = peel(&left, &from, &to);
    let start = all.len();
    all.extend(circle);
    let end = all.len();
    last.reverse();
    all.extend(last);
    (all, start..end)
}

fn take_in(func: &mut Func, small: &HashMap<FuncId, Small>, room: &mut usize) -> usize {
    let mut count = 0;
    let mut same = Same::new(func);
    for id in 0..func.blocks.len() {
        let mut now = B(id as u32);
        let mut left = VecDeque::from(std::mem::take(&mut func.blocks[id].steps));
        let (end, place) = (func.blocks[id].end, func.blocks[id].place);
        while let Some(step) = left.pop_front() {
            let one = match func.steps[step.at()].what {
                What::Call(to) => small.get(&(to as FuncId)),
                _ => None,
            };
            let from = func.from(step);
            let is_made = |at: &usize| {
                let made = func.made(same_of(&same, from[*at]));
                made.is_some_and(|made| matches!(made.what, What::Value(_)))
            };
            if let Some(one) = one
                && one.size <= *room
                && (one.size <= SMALL || one.values.iter().any(is_made))
                // While it waits, the task has to be seen in its scope. What it tells belongs to that one too.
                && (!(one.func.inside && (one.func.pauses || one.func.tells))
                    || func.inside && from.first() == Some(&V(0)))
            {
                *room -= one.size;
                count += 1;
                now = one.put(func, now, step, &mut same);
            } else {
                func.blocks[now.at()].steps.push(step);
            }
        }
        let block = &mut func.blocks[now.at()];
        (block.end, block.place) = (end, place);
    }
    if count > 0 {
        func.rename(&mut same);
    }
    count
}

fn same_of(same: &Same, v: V) -> V {
    let mut v = v;
    while let Some(&next) = same.0.get(v.at())
        && next != v
    {
        v = next;
    }
    v
}

impl Small {
    fn of(func: &Func) -> Option<Small> {
        let blocks = Flow::new(func).order;
        let mut size = 0;
        let mut values = vec![];
        for &id in &blocks {
            let block = &func.blocks[id.at()];
            for &step in &block.steps {
                let from = func.from(step);
                let what = func.steps[step.at()].what;
                let row = matches!(
                    what,
                    What::Call(_)
                        | What::Value(_)
                        | What::CallValue(_)
                        | What::Open(_)
                        | What::Place(_)
                        | What::Forget(_)
                        | What::New
                ) || what.pauses();
                size += 1 + if row { from.len() } else { 0 };
                if let (What::CallValue(_), Some(at)) = (what, from.first())
                    && at.at() < func.inputs
                {
                    values.push(at.at());
                }
            }
            size += usize::from(!matches!(block.end, End::Give(_) | End::Jump(_)));
        }
        let most = if values.is_empty() { SMALL } else { LARGE };
        (size <= most && func.inputs <= SMALL).then(|| Small {
            func: func.clone(),
            blocks,
            size,
            values,
        })
    }

    /// Goes on in block `now` of the caller, and says in which block the caller goes on after it.
    fn put(&self, into: &mut Func, now: B, call: S, same: &mut Same) -> B {
        let place = into.steps[call.at()].place;
        let outs = into.steps[call.at()].outs();
        // Where the calls that were built into this one before are now.
        let own = into.sites.len() as u32 + 1;
        into.sites.push(Site {
            owner: self.func.owner,
            call: place,
        });
        let moved = |place: Place| Place {
            site: own + place.site,
            ..place
        };
        into.sites.extend(self.func.sites.iter().map(|site| Site {
            call: moved(site.call),
            ..*site
        }));
        for &(id, place) in &self.func.looks {
            if !into.looks.iter().any(|&(k, _)| k == id) {
                into.looks.push((id, place));
            }
        }
        for &(bit, place) in &self.func.whens {
            if !into.whens.iter().any(|&(b, _)| b == bit) {
                into.whens.push((bit, place));
            }
        }

        let mut values = vec![V(u32::MAX); self.func.values.len()];
        for (at, v) in values.iter_mut().take(self.func.inputs).enumerate() {
            *v = into.from(call)[at];
        }
        for (at, value) in self.func.values.iter().enumerate() {
            if let Def::Const(of) = value.def {
                values[at] = into.constant(value.ty, of);
            }
        }
        // First what each block takes and makes, because a loop can read something that comes later in the list.
        let mut blocks = vec![now; self.func.blocks.len()];
        for &id in &self.blocks[1..] {
            let block = &self.func.blocks[id.at()];
            let new = into.block(moved(block.place));
            blocks[id.at()] = new;
            for &param in &block.params {
                values[param.at()] = into.param(new, self.func.ty(param));
            }
        }
        let after = match self.func.blocks[0].end {
            End::Give(_) => now,
            _ => into.block(place),
        };
        let mut steps = vec![];
        for id in &self.blocks {
            for &step in &self.func.blocks[id.at()].steps {
                let step = &self.func.steps[step.at()];
                let types: Vec<u16> = step.outs().map(|v| self.func.ty(v)).collect();
                let new = into.step(step.what, &[], &types, moved(step.place));
                for (old, new) in step.outs().zip(into.steps[new.at()].outs()) {
                    values[old.at()] = new;
                }
                into.blocks[blocks[id.at()].at()].steps.push(new);
                steps.push((new, step.from));
            }
        }
        let read = |into: &mut Func, list: List| {
            let list = self.func.list(list).iter();
            let list: Vec<V> = list.map(|v| values[v.at()]).collect();
            into.add_list(&list)
        };
        for (new, from) in steps {
            into.steps[new.at()].from = read(into, from);
        }
        for &id in &self.blocks {
            let block = &self.func.blocks[id.at()];
            let mut end = block.end;
            if let End::Give(all) = end {
                let with = read(into, all);
                if after == now {
                    for (out, &v) in outs.clone().zip(into.list(with)) {
                        same.set(out, v);
                    }
                    return now;
                }
                end = End::Jump(Edge { to: after, with });
            } else {
                end.reads().for_each(|v| *v = values[v.at()]);
                for edge in end.edges_mut() {
                    *edge = Edge {
                        to: blocks[edge.to.at()],
                        with: read(into, edge.with),
                    };
                }
            }
            let to = &mut into.blocks[blocks[id.at()].at()];
            (to.end, to.place) = (end, moved(block.place));
        }
        for out in outs {
            let param = into.param(after, into.ty(out));
            same.set(out, param);
        }
        after
    }
}
