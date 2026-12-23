//! How long each slot is needed.
//!
//! An instruction reads at twice its number and writes right after that, so what it reads for the last time can leave its register
//! to what it writes.

use super::select::{Low, Selected};
use crate::ir::*;
use crate::lower::types::Types;
use drip_code::{Op, Type as Raw};
use std::collections::{HashMap, HashSet};

/// From where to where a slot is needed.
#[derive(Clone, Copy)]
pub struct Span {
    pub from: usize,
    pub to: usize,
}

impl Span {
    pub const NONE: Span = Span {
        from: usize::MAX,
        to: 0,
    };

    pub fn add(&mut self, at: usize) {
        self.from = self.from.min(at);
        self.to = self.to.max(at);
    }
}

pub struct Live {
    pub spans: Vec<Span>,
    /// Which instruction is the last to read a list or map. It isn't read again before it is set.
    pub last: HashSet<(usize, Slot)>,
}

/// Whether this is a list, a map or an `Opt` of one, which can be lent and taken.
pub fn can_lend(raw: &[Raw], ty: u16) -> bool {
    let ty = match raw[usize::from(ty)] {
        Raw::Opt(of) => raw[usize::from(of)],
        ty => ty,
    };
    matches!(ty, Raw::List(_) | Raw::Map(..))
}

/// Uses the first slot also where a copy of it is read, as long as neither changes. So a list that is only looked at isn't
/// shared.
pub fn join_copies(func: &mut Func, code: &mut Selected, types: &Types) {
    if code.lows.iter().all(|low| low.op != Op::Move) {
        return;
    }
    let spans = live(func, code, types).spans;
    let mut writes: Vec<Vec<usize>> = vec![vec![]; func.slots.len()];
    for (at, low) in code.lows.iter().enumerate() {
        // What is put at the end of a list has to be another one, so that one is already needed after the change.
        let at = if low.op == Op::Append {
            2 * at
        } else {
            2 * at + 1
        };
        low.writes().for_each(|slot| writes[slot].push(at));
    }
    let mut same: Vec<Slot> = (0..func.slots.len()).collect();
    let mut keep = vec![true; code.lows.len()];
    for (at, low) in code.lows.iter().enumerate() {
        let (Op::Move, Some(to), Some(from)) = (low.op, low.a, low.b) else {
            continue;
        };
        let (from, span) = (same[from], spans[to]);
        let quiet = writes[from]
            .iter()
            .all(|&write| write <= span.from || write > span.to);
        if to != from && writes[to].len() == 1 && quiet {
            same[to] = from;
            keep[at] = false;
        }
    }
    for low in &mut code.lows {
        let own = [&mut low.a, &mut low.b, &mut low.c].into_iter().flatten();
        for slot in own.chain(&mut low.row) {
            *slot = same[*slot];
        }
    }
    code.retain(&keep);
}

/// A value that goes around in a loop is needed in all of it.
pub fn live(func: &mut Func, code: &Selected, types: &Types) -> Live {
    let count = func.slots.len();
    let mut spans = vec![Span::NONE; count];
    // An input is there from the start, also when nobody reads it.
    spans[..func.inputs].iter_mut().for_each(|span| span.add(0));
    // The interpreter looks at the scope whenever the task waits.
    if func.inside {
        spans[0].add(2 * code.lows.len() + 1);
    }

    // Only what a block reads before it sets it comes from another one. Those get a number.
    let mut number: HashMap<Slot, usize> = HashMap::new();
    let mut set_in = vec![usize::MAX; count];
    let mut needs: Vec<Vec<Slot>> = vec![];
    for at in 0..code.starts.len() {
        let mut from_outside = vec![];
        for place in code.block(at) {
            let low = &code.lows[place];
            for slot in low.reads() {
                spans[slot].add(2 * place);
                if set_in[slot] != at {
                    let next = number.len();
                    number.entry(slot).or_insert(next);
                    from_outside.push(slot);
                }
            }
            for slot in low.writes() {
                spans[slot].add(2 * place + 1);
                set_in[slot] = at;
            }
        }
        needs.push(from_outside);
    }
    let words = number.len().div_ceil(64);
    let mut sets = vec![vec![0u64; words]; needs.len()];
    let mut live: Vec<Vec<u64>> = vec![vec![0; words]; needs.len()];
    let bit = |slot: &Slot| number.get(slot).map(|at| (at / 64, 1u64 << (at % 64)));
    for at in 0..needs.len() {
        for slot in code.lows[code.block(at)].iter().flat_map(Low::writes) {
            if let Some((word, bit)) = bit(&slot) {
                sets[at][word] |= bit;
            }
        }
        for (word, bit) in needs[at].iter().filter_map(bit) {
            live[at][word] |= bit;
        }
    }
    let place: HashMap<BlockId, usize> = code
        .starts
        .iter()
        .enumerate()
        .map(|(at, (block, _))| (*block, at))
        .collect();
    let next: Vec<Vec<usize>> = code
        .starts
        .iter()
        .map(|(id, _)| match &mut func.blocks[*id].end {
            // It doesn't really go to the start of the loop.
            End::Enter { next, .. } => vec![place[next]],
            end => end.next().into_iter().map(|to| place[to]).collect(),
        })
        .collect();
    let mut after = vec![vec![0u64; words]; needs.len()];
    let mut again = true;
    while again {
        again = false;
        for at in (0..needs.len()).rev() {
            for word in 0..words {
                let out = next[at].iter().fold(0, |all, &to| all | live[to][word]);
                after[at][word] = out;
                let new = live[at][word] | out & !sets[at][word];
                again |= new != live[at][word];
                live[at][word] = new;
            }
        }
    }
    let mut lists: Vec<(Slot, usize)> = vec![];
    for (&slot, &at) in &number {
        let (word, bit) = (at / 64, 1u64 << (at % 64));
        for block in 0..needs.len() {
            let lows = code.block(block);
            if live[block][word] & bit != 0 {
                spans[slot].add(2 * lows.start);
            }
            if after[block][word] & bit != 0 {
                spans[slot].add((2 * lows.end).max(1) - 1);
            }
        }
        if can_lend(&types.raw, func.slots[slot]) {
            lists.push((slot, at));
        }
    }

    let mut last = HashSet::new();
    let mut needed = vec![false; count];
    for block in 0..needs.len() {
        for &(slot, at) in &lists {
            needed[slot] = after[block][at / 64] & (1u64 << (at % 64)) != 0;
        }
        for at in code.block(block).rev() {
            let low = &code.lows[at];
            low.writes().for_each(|slot| needed[slot] = false);
            for slot in low.reads() {
                if !needed[slot] && can_lend(&types.raw, func.slots[slot]) {
                    last.insert((at, slot));
                }
            }
            low.reads().for_each(|slot| needed[slot] = true);
        }
        // What only this block has isn't needed in the next one.
        for slot in code.lows[code.block(block)].iter().flat_map(Low::reads) {
            needed[slot] = false;
        }
    }
    Live { spans, last }
}
