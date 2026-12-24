//! Builds small functions into the ones that call them, because a call is the slowest thing that a script does.
//!
//! What a program does stays the same. Each step keeps its own place in the source, so a bug still shows the line in the small
//! function, and which calls led there. A slot that was an input is the slot of the caller itself: while a small function runs,
//! nobody else sets one.

use crate::ir::*;
use crate::lower::types::Types;
use drip_code::Type as Raw;
use std::collections::{HashMap, VecDeque};

/// A function with at most about this many instructions, and this many inputs, is small. With twice as many nothing measured got
/// faster, and the module of the attendance example got a quarter larger.
const SMALL: usize = 16;
/// How many instructions may come into one function in all.
const MOST: usize = 800;

pub struct Inlined {
    /// The functions that took in others, as they were before that.
    pub before: HashMap<FuncId, Func>,
    /// How many calls are gone.
    pub calls: usize,
}

/// A function that can be built in.
struct Small {
    func: Func,
    /// The blocks that can be reached, from the first one on.
    blocks: Vec<BlockId>,
    size: usize,
}

/// `ids` are the functions to look at, in order. The ones that they call are among them.
pub fn inline(funcs: &mut HashMap<FuncId, Func>, ids: &[FuncId], types: &Types) -> Inlined {
    let (order, circle) = order(funcs, ids);
    let mut small: HashMap<FuncId, Small> = HashMap::new();
    let mut done = Inlined {
        before: HashMap::new(),
        calls: 0,
    };
    for (at, id) in order.iter().enumerate() {
        let func = funcs.get_mut(id).expect("each one is there");
        if calls(func).iter().any(|called| small.contains_key(called)) {
            let before = func.clone();
            let calls = take_in(func, &small);
            if calls > 0 {
                done.calls += calls;
                done.before.insert(*id, before);
            }
        }
        // One that calls itself, also through others, would never be finished.
        if !circle.contains(&at)
            && let Some(one) = Small::of(func, types)
        {
            small.insert(*id, one);
        }
    }
    done
}

/// What a function calls, each once.
fn calls(func: &Func) -> Vec<FuncId> {
    let mut all = vec![];
    for &block in &reached(func) {
        for step in &func.blocks[block].steps {
            if let What::Call(id) = step.what {
                all.push(id);
            }
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}

/// The blocks that can be reached, with the first one first.
fn reached(func: &Func) -> Vec<BlockId> {
    let mut seen = vec![false; func.blocks.len()];
    seen[0] = true;
    let mut all = vec![0];
    let mut at = 0;
    while let Some(&block) = all.get(at) {
        at += 1;
        for next in func.blocks[block].end.clone().next() {
            if !std::mem::replace(&mut seen[*next], true) {
                all.push(*next);
            }
        }
    }
    all
}

/// Each function after the ones that it calls. In between, at the places in the range, are the ones that call themselves, and
/// the few that lie on a way from one of those to another.
fn order(funcs: &HashMap<FuncId, Func>, ids: &[FuncId]) -> (Vec<FuncId>, std::ops::Range<usize>) {
    let to: HashMap<FuncId, Vec<FuncId>> = ids.iter().map(|id| (*id, calls(&funcs[id]))).collect();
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

/// Puts small functions in the place of their calls, and says how many.
fn take_in(func: &mut Func, small: &HashMap<FuncId, Small>) -> usize {
    let (mut count, mut room) = (0, MOST);
    for id in 0..func.blocks.len() {
        let steps = std::mem::take(&mut func.blocks[id].steps);
        let (end, place) = (func.blocks[id].end.clone(), func.blocks[id].place);
        let mut now = id;
        for step in steps {
            if let What::Call(called) = step.what
                && let Some(one) = small.get(&called)
                && one.size <= room
                // While it waits, the task has to be seen in its scope. What it tells belongs to that one too.
                && (!(one.func.inside && (one.func.pauses || one.func.tells))
                    || func.inside && step.from.first() == Some(&0))
            {
                room -= one.size;
                count += 1;
                now = one.put(func, now, &step);
            } else {
                func.blocks[now].steps.push(step);
            }
        }
        (func.blocks[now].end, func.blocks[now].place) = (end, place);
    }
    count
}

impl Small {
    fn of(func: &Func, types: &Types) -> Option<Small> {
        let blocks = reached(func);
        let mut size = 0;
        for &id in &blocks {
            let block = &func.blocks[id];
            for step in &block.steps {
                size += match &step.what {
                    What::Zero => 0,
                    What::Call(_) | What::Open(_) | What::Place(_) | What::Forget(_) => {
                        1 + step.from.len()
                    }
                    what if what.pauses() => 1 + step.from.len(),
                    // Fields that aren't given take a register too.
                    What::New(_) => 1 + fields(func.slots[step.out[0]], types),
                    _ => 1,
                };
            }
            size += usize::from(!matches!(block.end, End::Give(_) | End::Jump(_)));
        }
        // Something that goes back to the start would go back into the middle of the caller's block.
        let small = size <= SMALL && func.inputs <= SMALL && !func.blocks[0].again;
        small.then(|| Small {
            func: func.clone(),
            blocks,
            size,
        })
    }

    /// Goes on in block `now` of the caller, and says in which block the caller goes on after it.
    fn put(&self, into: &mut Func, now: BlockId, call: &Step) -> BlockId {
        let slots: Vec<Slot> = (0..self.func.slots.len())
            .map(|slot| {
                if slot < self.func.inputs {
                    return call.from[slot];
                }
                into.slots.push(self.func.slots[slot]);
                into.slots.len() - 1
            })
            .collect();
        // With several results, one could be set before another one is read. So these go through slots of their own.
        let mut outs = call.out.clone();
        let through = outs.len() > 1 && outs.iter().any(|out| call.from.contains(out));
        if through {
            for out in &mut outs {
                into.slots.push(into.slots[*out]);
                *out = into.slots.len() - 1;
            }
        }
        // Where the calls that were built into this one before are now.
        let before = into.sites.len() as u32;
        let own = before + 1;
        into.sites.push(Site {
            owner: self.func.owner,
            call: call.place,
        });
        let moved = |place: Place| Place {
            site: own + place.site,
            ..place
        };
        into.sites.extend(self.func.sites.iter().map(|site| Site {
            call: moved(site.call),
            ..*site
        }));

        let mut new_block = |place, again| {
            into.blocks.push(Block {
                steps: vec![],
                end: End::Stop(-1),
                place,
                again,
            });
            into.blocks.len() - 1
        };
        let mut blocks = HashMap::from([(0, now)]);
        for &id in &self.blocks[1..] {
            let block = &self.func.blocks[id];
            blocks.insert(id, new_block(moved(block.place), block.again));
        }
        let after = match self.func.blocks[0].end {
            End::Give(_) => now,
            _ => new_block(call.place, false),
        };
        for id in &self.blocks {
            let block = &self.func.blocks[*id];
            let to = &mut into.blocks[blocks[id]];
            to.steps.extend(block.steps.iter().map(|step| Step {
                what: step.what.clone(),
                out: step.out.iter().map(|&slot| slots[slot]).collect(),
                from: step.from.iter().map(|&slot| slots[slot]).collect(),
                place: moved(step.place),
            }));
            let mut end = block.end.clone();
            if let End::Give(values) = &end {
                self.give(to, block, values, &slots, &outs, moved(block.place));
                end = End::Jump(after);
            } else {
                end.slots()
                    .into_iter()
                    .for_each(|slot| *slot = slots[*slot]);
                end.next().into_iter().for_each(|next| *next = blocks[next]);
            }
            // The caller's block goes on, and gets its own end back.
            if blocks[id] != after {
                (to.end, to.place) = (end, moved(block.place));
            }
        }
        if through {
            let copies = outs.iter().zip(&call.out).map(|(&from, &out)| Step {
                what: What::Copy,
                out: vec![out],
                from: vec![from],
                place: call.place,
            });
            into.blocks[after].steps.extend(copies);
        }
        after
    }

    /// Puts what a block gives into the slots of the caller, at the end of the block that it became.
    fn give(
        &self,
        to: &mut Block,
        block: &Block,
        values: &[Slot],
        slots: &[Slot],
        outs: &[Slot],
        place: Place,
    ) {
        // What the last step makes only for this can go right into the caller's slot.
        let last = block
            .steps
            .last()
            .filter(|step| !matches!(step.what, What::Zero | What::Change(_)));
        let at_last = to.steps.len().wrapping_sub(1);
        let mut copies = vec![];
        for (&value, &out) in values.iter().zip(outs) {
            let made = last.and_then(|last| last.out.iter().position(|&it| it == value));
            let once = values.iter().filter(|&&it| it == value).count() == 1;
            match made {
                Some(at) if once && value >= self.func.inputs => {
                    to.steps[at_last].out[at] = out;
                }
                _ => copies.push(Step {
                    what: What::Copy,
                    out: vec![out],
                    from: vec![slots[value]],
                    place,
                }),
            }
        }
        to.steps.extend(copies);
    }
}

/// How many fields a record of this type has.
fn fields(ty: u16, types: &Types) -> usize {
    match types.raw[usize::from(ty)] {
        Raw::Record(record) => types.records[usize::from(record)].len(),
        _ => 0,
    }
}
