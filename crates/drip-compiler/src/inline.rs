//! Builds small functions into the ones that call them, because a call is the slowest thing that a script does.
//!
//! What a program does stays the same. Each step keeps its own place in the source, so a bug still shows the line in the small
//! function. A slot that was an input is the slot of the caller itself: while a small function runs, nobody else sets one.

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
    /// Slots with a result, which can be the caller's slot for it as long as the function doesn't read what was in there.
    gives: Vec<Slot>,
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
            let calls = take_in(func, &small, types);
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
fn take_in(func: &mut Func, small: &HashMap<FuncId, Small>, types: &Types) -> usize {
    let (mut count, mut room) = (0, MOST);
    for id in 0..func.blocks.len() {
        let steps = std::mem::take(&mut func.blocks[id].steps);
        let (end, place) = (func.blocks[id].end.clone(), func.blocks[id].place);
        let mut now = id;
        for step in steps {
            if let What::Call(called) = step.what
                && let Some(one) = small.get(&called)
                && one.size <= room
                && one.fits(&step, types)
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
        let mut zeros = vec![];
        let mut gives = vec![];
        for &id in &blocks {
            let block = &func.blocks[id];
            for step in &block.steps {
                size += match &step.what {
                    What::Zero => {
                        zeros.extend(step.out);
                        0
                    }
                    What::Call(_) => 1 + step.from.len(),
                    // Fields that aren't given take a register too.
                    What::New(_) => 1 + step.out.map_or(0, |out| fields(func.slots[out], types)),
                    _ => 1,
                };
            }
            match block.end {
                End::Give(value) => gives.extend(value.map(|value| (value, id))),
                End::Jump(_) => {}
                _ => size += 1,
            }
        }
        // Something that goes back to the start would go back into the middle of the caller's block.
        if size > SMALL || func.inputs > SMALL || func.blocks[0].again {
            return None;
        }
        // The others are only given at the very end of a block, by a copy or by its last step.
        gives.retain(|&(slot, block)| {
            slot >= func.inputs && !zeros.contains(&slot) && !makes(func, &func.blocks[block], slot)
        });
        let mut slots: Vec<Slot> = gives.iter().map(|it| it.0).collect();
        slots.sort_unstable();
        slots.dedup();
        if slots.len() > 1 {
            // Several may not be needed at the same time, and that's sure when each is only set in the block that gives it.
            slots.retain(|&slot| {
                blocks.iter().all(|&id| {
                    let block = &func.blocks[id];
                    let own = matches!(block.end, End::Give(Some(value)) if value == slot);
                    let steps = block.steps.iter().all(|step| step.out != Some(slot));
                    own || steps && block.end.clone().slots().iter().all(|it| **it != slot)
                })
            });
        }
        Some(Small {
            func: func.clone(),
            blocks,
            size,
            gives: slots,
        })
    }

    /// The slots that are the caller's slot for the result here.
    fn given(&self, call: &Step) -> &[Slot] {
        match call.out {
            Some(out) if !call.from.contains(&out) => &self.gives,
            _ => &[],
        }
    }

    /// Not when the result would be a second copy of a list or map. A call hands it over, but a copy is shared, and then the
    /// next change has to copy all of it.
    fn fits(&self, call: &Step, types: &Types) -> bool {
        let shares = call.out.is_some()
            && self.func.result.is_some_and(|ty| {
                matches!(
                    types.raw[usize::from(ty)],
                    Raw::List(_) | Raw::Map(..) | Raw::Opt(_)
                )
            });
        let given = self.given(call);
        !shares
            || self.blocks.iter().all(|&id| {
                let block = &self.func.blocks[id];
                match block.end {
                    End::Give(Some(value)) => {
                        given.contains(&value)
                            || makes(&self.func, block, value)
                            || self.is_zero(value)
                    }
                    _ => true,
                }
            })
    }

    fn is_zero(&self, slot: Slot) -> bool {
        let steps = &self.func.blocks[0].steps;
        steps
            .iter()
            .any(|step| step.out == Some(slot) && matches!(step.what, What::Zero))
    }

    /// Goes on in block `now` of the caller, and says in which block the caller goes on after it.
    fn put(&self, into: &mut Func, now: BlockId, call: &Step) -> BlockId {
        let given = self.given(call);
        let slots: Vec<Slot> = (0..self.func.slots.len())
            .map(|slot| match call.out {
                _ if slot < self.func.inputs => call.from[slot],
                Some(out) if given.contains(&slot) => out,
                _ => {
                    into.slots.push(self.func.slots[slot]);
                    into.slots.len() - 1
                }
            })
            .collect();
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
            blocks.insert(id, new_block(block.place, block.again));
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
                out: step.out.map(|slot| slots[slot]),
                from: step.from.iter().map(|&slot| slots[slot]).collect(),
                place: step.place,
            }));
            let mut end = block.end.clone();
            if let End::Give(value) = end {
                if let (Some(out), Some(value)) = (call.out, value)
                    && !given.contains(&value)
                {
                    match to.steps.last_mut() {
                        Some(last) if makes(&self.func, block, value) => last.out = Some(out),
                        _ => to.steps.push(Step {
                            what: What::Copy,
                            out: Some(out),
                            from: vec![slots[value]],
                            place: block.place,
                        }),
                    }
                }
                end = End::Jump(after);
            } else {
                end.slots()
                    .into_iter()
                    .for_each(|slot| *slot = slots[*slot]);
                end.next().into_iter().for_each(|next| *next = blocks[next]);
            }
            // The caller's block goes on, and gets its own end back.
            if blocks[id] != after {
                (to.end, to.place) = (end, block.place);
            }
        }
        after
    }
}

/// Whether the last step makes what this block gives. It can make it right in the caller's slot, because nothing of the
/// function comes after it.
fn makes(func: &Func, block: &Block, value: Slot) -> bool {
    value >= func.inputs
        && block.steps.last().is_some_and(|step| {
            step.out == Some(value) && !matches!(step.what, What::Zero | What::Change(_))
        })
}

/// How many fields a record of this type has.
fn fields(ty: u16, types: &Types) -> usize {
    match types.raw[usize::from(ty)] {
        Raw::Record(record) => types.records[usize::from(record)].len(),
        _ => 0,
    }
}
