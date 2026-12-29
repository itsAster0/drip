//! From values that are made once to slots that are set again.
//!
//! A block takes values, and an instruction such as `Push` makes a new list from an old one. Best is when both have the same slot, because then
//! nothing has to be done. That works when the old one isn't needed any more. Otherwise there is a copy.

use super::live::{Inputs, Span, Spans, live};
use super::select::{K, Low, Selected};
use crate::ir::Place;
use crate::ssa::V;
use drip_code::{Op, Type as Raw};

/// Which values share a slot.
struct Classes {
    of: Vec<V>,
    spans: Vec<Spans>,
}

impl Classes {
    fn find(&mut self, v: V) -> V {
        let mut of = v;
        while self.of[of.at()] != of {
            of = self.of[of.at()];
        }
        self.of[v.at()] = of;
        of
    }

    fn can_share(&mut self, a: V, b: V) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        a == b || !self.spans[a.at()].differ(&self.spans[b.at()])
    }

    fn share(&mut self, a: V, b: V) {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        // The smaller number stays, so an input keeps its own.
        let (a, b) = (a.min(b), a.max(b));
        self.of[b.at()] = a;
        let spans = std::mem::take(&mut self.spans[b.at()]);
        self.spans[a.at()].take(spans);
    }
}

/// Gives the types of the slots. In the code each value is its slot now, and the first ones are the inputs.
pub fn slots(inputs: Inputs, mut types: Vec<u16>, raw: &[Raw], code: &mut Selected) -> Vec<u16> {
    let mut classes = Classes {
        spans: live(inputs, &types, raw, code).spans,
        of: (0..types.len() as u32).map(V).collect(),
    };
    // What an instruction changes has to be in the slot of what it makes.
    let mut copies: Vec<(usize, V, V)> = vec![];
    for (at, low) in code.lows.iter_mut().enumerate() {
        let olds = [&mut low.a, &mut low.c];
        for (old, new) in olds.into_iter().zip(low.then) {
            let (Some(old), Some(new)) = (old, new) else {
                continue;
            };
            if !classes.can_share(*old, new) {
                // It gets a copy, which is needed only here.
                types.push(types[old.at()]);
                let own = V(types.len() as u32 - 1);
                classes.of.push(own);
                let mut spans = Spans::default();
                let now = 2 * at as u32;
                spans.add(Span {
                    from: now,
                    to: now,
                    what: own.0,
                });
                classes.spans.push(spans);
                copies.push((at, own, *old));
                *old = own;
            }
            classes.share(*old, new);
        }
    }
    // The ones that go back come first, because a copy there is one for each round.
    let place = code.places();
    let mut gives = vec![];
    for (at, &(_, start)) in code.starts.iter().enumerate() {
        let block = code.block(at);
        let next = code.lows[start..block.end]
            .iter()
            .filter_map(|low| match low.k {
                K::Block(to) => Some(place[&to]),
                _ => None,
            });
        let is_back = next.min().is_some_and(|to| to <= at);
        gives.extend(
            block
                .filter(|&at| code.lows[at].is_copies())
                .map(|at| (!is_back, at)),
        );
    }
    gives.sort_unstable();
    for (_, at) in gives {
        let low = &code.lows[at];
        for (&to, &from) in low.outs.iter().zip(&low.row) {
            if classes.can_share(to, from) {
                classes.share(to, from);
            }
        }
    }

    // Slots have small numbers again, in the order in which the code names them.
    let mut number = vec![None; types.len()];
    let mut slots: Vec<u16> = types[..inputs.count].to_vec();
    for (at, number) in number.iter_mut().take(inputs.count).enumerate() {
        *number = Some(V(at as u32));
    }
    let mut slot = |classes: &mut Classes, v: V| {
        let of = classes.find(v);
        *number[of.at()].get_or_insert_with(|| {
            slots.push(types[of.at()]);
            V(slots.len() as u32 - 1)
        })
    };
    for low in &mut code.lows {
        for v in low.values() {
            *v = slot(&mut classes, *v);
        }
    }
    let copies: Vec<(usize, V, V)> = copies
        .into_iter()
        .map(|(at, to, from)| (at, slot(&mut classes, to), slot(&mut classes, from)))
        .collect();
    apart(code, copies, &mut slots);
    code.tidy();
    slots
}

/// Puts the copies in, and makes single ones of those that happen at once.
fn apart(code: &mut Selected, copies: Vec<(usize, V, V)>, slots: &mut Vec<u16>) {
    let lows = std::mem::take(&mut code.lows);
    let mut copies = copies.into_iter().peekable();
    let mut starts = code.starts.iter_mut().peekable();
    for (at, low) in lows.into_iter().enumerate() {
        while let Some((_, start)) = starts.next_if(|(_, start)| *start == at) {
            *start = code.lows.len();
        }
        while let Some((_, to, from)) = copies.next_if(|it| it.0 == at) {
            code.lows.push(Low::copy(to, from, low.place));
        }
        if low.is_copies() {
            let all = low.outs.into_iter().zip(low.row);
            one_by_one(&mut code.lows, all.collect(), slots, low.place);
        } else {
            code.lows.push(low);
        }
    }
    starts.for_each(|(_, start)| *start = code.lows.len());
}

fn one_by_one(lows: &mut Vec<Low>, mut left: Vec<(V, V)>, slots: &mut Vec<u16>, place: Place) {
    left.retain(|(to, from)| to != from);
    while !left.is_empty() {
        // One that nobody still has to read can be set.
        let free = left
            .iter()
            .position(|(to, _)| left.iter().all(|(_, from)| from != to));
        if let Some(at) = free {
            let (to, from) = left.remove(at);
            lows.push(Low::copy(to, from, place));
            continue;
        }
        // They go around in a circle, such as in `(a, b) = (b, a)`.
        let old = left[0].0;
        slots.push(slots[old.at()]);
        let own = V(slots.len() as u32 - 1);
        lows.push(Low::copy(own, old, place));
        for (_, from) in &mut left {
            if *from == old {
                *from = own;
            }
        }
    }
}

impl Selected {
    /// The place in the order of each block.
    pub fn places(&self) -> std::collections::HashMap<crate::ssa::B, usize> {
        let starts = self.starts.iter().enumerate();
        starts.map(|(at, (block, _))| (*block, at)).collect()
    }

    /// Where each block can go on, by the places in the order.
    pub fn next(&self) -> Vec<Vec<usize>> {
        let place = self.places();
        (0..self.starts.len())
            .map(|at| {
                let lows = &self.lows[self.block(at)];
                let mut next: Vec<usize> = lows
                    .iter()
                    .filter_map(|low| match low.k {
                        K::Block(to) => Some(place[&to]),
                        _ => None,
                    })
                    .collect();
                if !lows.last().is_some_and(Low::is_last) {
                    next.push(at + 1);
                }
                next
            })
            .collect()
    }

    /// Lets nothing go to a block where only a jump is left, and takes out what nobody comes to any more.
    fn tidy(&mut self) {
        let place = self.places();
        let to: Vec<usize> = (0..self.starts.len())
            .map(|start| {
                let mut at = start;
                for _ in 0..self.starts.len() {
                    match &self.lows[self.block(at)] {
                        [
                            Low {
                                op: Op::Jump,
                                k: K::Block(to),
                                ..
                            },
                        ] if place[to] > at => at = place[to],
                        [] if at + 1 < self.starts.len() => at += 1,
                        _ => break,
                    }
                }
                at
            })
            .collect();
        for at in 0..self.starts.len() {
            for low in self.block(at) {
                let low = &mut self.lows[low];
                // These two only go back.
                let back = matches!(low.op, Op::Loop | Op::Each);
                if let K::Block(block) = &mut low.k
                    && (!back || to[place[block]] <= at)
                {
                    *block = self.starts[to[place[block]]].0;
                }
            }
        }
        self.turn(&place);
        // Nobody comes to a block that follows a jump, unless another one names it.
        let mut comes = vec![false; self.starts.len()];
        let mut left = vec![0];
        let next = self.next();
        while let Some(at) = left.pop() {
            if !std::mem::replace(&mut comes[at], true) {
                left.extend(&next[at]);
            }
        }
        let mut keep = vec![true; self.lows.len()];
        // The next block that still has something in it, from the last one on.
        let mut follows = self.starts.len();
        for at in (0..self.starts.len()).rev() {
            let block = self.block(at);
            if !comes[at] {
                keep[block].fill(false);
                continue;
            }
            // A jump to what follows anyway. In between there is nothing.
            if let Some(last) = block.clone().last()
                && self.lows[last].op == Op::Jump
                && let K::Block(to) = self.lows[last].k
                && (at + 1..=follows).contains(&place[&to])
            {
                keep[last] = false;
            }
            if keep[block].contains(&true) {
                follows = at;
            }
        }
        self.retain(&keep);
        let mut comes = comes.into_iter();
        self.starts.retain(|_| comes.next() == Some(true));
    }
    /// `if a, go to 1. Go to 2. 1:` is `if not a, go to 2. 1:`.
    fn turn(&mut self, place: &std::collections::HashMap<crate::ssa::B, usize>) {
        for at in 0..self.starts.len() {
            // What comes right after this block, or after the one with nothing but a jump that follows it.
            let own = self.block(at);
            let (test, jump, mut next) = match &self.lows[own.clone()] {
                [.., _, last] if last.op == Op::Jump => (own.end - 2, own.end - 1, at + 1),
                [.., _] if at + 1 < self.starts.len() && self.block(at + 1).len() == 1 => {
                    (own.end - 1, own.end, at + 2)
                }
                _ => continue,
            };
            let (K::Block(near), K::Block(far)) = (self.lows[test].k, self.lows[jump].k) else {
                continue;
            };
            let (near_at, far_at) = (place[&near], place[&far]);
            while next < near_at && self.block(next).is_empty() {
                next += 1;
            }
            if self.lows[jump].op != Op::Jump || near_at != next || far_at <= at {
                continue;
            }
            let low = &mut self.lows[test];
            low.op = match low.op {
                Op::JumpIf => Op::JumpNot,
                Op::JumpNot => Op::JumpIf,
                Op::JumpLtI => Op::JumpLeI,
                Op::JumpLeI => Op::JumpLtI,
                _ => continue,
            };
            if matches!(low.op, Op::JumpLtI | Op::JumpLeI) {
                std::mem::swap(&mut low.a, &mut low.b);
            }
            low.k = K::Block(far);
            self.lows[jump].k = K::Block(near);
        }
    }

    /// Leaves out the instructions that aren't kept.
    fn retain(&mut self, keep: &[bool]) {
        let mut left = 0;
        let mut starts = self.starts.iter_mut().peekable();
        for (at, keep) in keep.iter().enumerate() {
            while let Some((_, start)) = starts.next_if(|(_, start)| *start == at) {
                *start = left;
            }
            left += usize::from(*keep);
        }
        starts.for_each(|(_, start)| *start = left);
        let mut keep = keep.iter();
        self.lows.retain(|_| keep.next() == Some(&true));
    }
}
