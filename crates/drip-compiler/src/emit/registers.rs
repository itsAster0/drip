//! Gives each slot a register for as long as somebody still needs its value.
//!
//! An instruction reads at twice its number and writes right after that, so what it reads for the last time can leave its register
//! to what it writes.

use super::select::{Low, Selected};
use crate::ir::*;
use drip_code::{Op, Type as Raw};
use std::collections::HashMap;

const MOST: usize = 256;

pub struct Registers {
    /// The type of each register.
    pub types: Vec<u16>,
    /// The register of each slot that has one.
    pub of: Vec<u8>,
    /// For an instruction with a row: where the row starts, and which of its values have to be moved there first.
    pub rows: HashMap<usize, (u8, Vec<bool>)>,
}

/// From where to where a slot is needed.
#[derive(Clone, Copy)]
struct Span {
    from: usize,
    to: usize,
}

impl Span {
    const NONE: Span = Span {
        from: usize::MAX,
        to: 0,
    };

    fn add(&mut self, at: usize) {
        self.from = self.from.min(at);
        self.to = self.to.max(at);
    }
}

enum Unit {
    Slot(Slot),
    Row(usize),
}

/// Nothing when it takes too many.
pub fn registers(func: &mut Func, code: &Selected, raw: &[Raw]) -> Option<Registers> {
    let spans = spans(func, code);
    let lows = &code.lows;
    // A value that is made only for a row can be made right in its place there.
    let (mut reads, mut sets) = (vec![0; func.slots.len()], vec![0; func.slots.len()]);
    let mut made = vec![0; func.slots.len()];
    let mut start_of = vec![0; lows.len()];
    for (at, (_, start)) in code.starts.iter().enumerate() {
        let end = code.starts.get(at + 1).map_or(lows.len(), |next| next.1);
        start_of[*start..end].fill(*start);
    }
    for (at, low) in lows.iter().enumerate() {
        for slot in low.reads().chain(low.row.iter().copied()) {
            reads[slot] += 1;
        }
        if let Some(slot) = low.writes() {
            sets[slot] += 1;
            made[slot] = at;
        }
    }
    let mut in_row = vec![false; func.slots.len()];
    let mut units: Vec<(Span, Unit)> = vec![];
    let mut rows = HashMap::new();
    for (at, low) in lows.iter().enumerate() {
        if low.row.len() < 2 {
            continue;
        }
        let mut span = Span::NONE;
        span.add(2 * at);
        let moved: Vec<bool> = low
            .row
            .iter()
            .map(|&slot| {
                let own = slot >= func.inputs
                    && reads[slot] == 1
                    && sets[slot] == 1
                    && (start_of[at]..at).contains(&made[slot]);
                if own {
                    span.add(2 * made[slot] + 1);
                    in_row[slot] = true;
                }
                !own
            })
            .collect();
        rows.insert(at, (0, moved));
        units.push((span, Unit::Row(at)));
    }
    for (slot, span) in spans.iter().enumerate().skip(func.inputs) {
        if span.from != usize::MAX && !in_row[slot] {
            units.push((*span, Unit::Slot(slot)));
        }
    }
    units.sort_by_key(|(span, unit)| {
        let last = match unit {
            Unit::Slot(slot) => *slot,
            Unit::Row(at) => *at,
        };
        (span.from, matches!(unit, Unit::Slot(_)), last)
    });

    let mut types: Vec<u16> = func.slots[..func.inputs].to_vec();
    // The first moment at which each register is free again.
    let mut free: Vec<usize> = spans[..func.inputs]
        .iter()
        .zip(&types)
        .map(|(span, ty)| match raw[usize::from(*ty)] {
            // Nothing can change a list or map in there.
            Raw::List(_) | Raw::Map(..) => usize::MAX,
            _ => span.to + 1,
        })
        .collect();
    let mut of: Vec<usize> = (0..func.slots.len()).collect();
    for (span, unit) in units {
        let (wants, first) = match unit {
            Unit::Slot(slot) => {
                // A copy is free when both sides have the same register.
                let from = span.from.checked_sub(1).and_then(|at| lows.get(at / 2));
                let near = from.filter(|low| low.op == Op::Move && low.a == Some(slot));
                (vec![func.slots[slot]], near.and_then(|low| low.b))
            }
            Unit::Row(at) => (
                lows[at].row.iter().map(|&slot| func.slots[slot]).collect(),
                None,
            ),
        };
        let fits = |start: usize| {
            wants.iter().enumerate().all(|(at, ty)| {
                let at = start + at;
                at >= types.len() || types[at] == *ty && free[at] <= span.from
            })
        };
        let near = first
            .map(|slot| of[slot])
            .filter(|&at| at < types.len() && fits(at));
        let start = near.or_else(|| (0..=types.len()).find(|&start| fits(start)))?;
        if start + wants.len() > MOST {
            return None;
        }
        for (at, ty) in wants.iter().enumerate() {
            let at = start + at;
            if at == types.len() {
                types.push(*ty);
                free.push(0);
            }
            free[at] = span.to + 1;
        }
        match unit {
            Unit::Slot(slot) => of[slot] = start,
            Unit::Row(at) => {
                if let Some((first, moved)) = rows.get_mut(&at) {
                    *first = start as u8;
                    for (place, (&slot, moved)) in lows[at].row.iter().zip(moved).enumerate() {
                        if !*moved {
                            of[slot] = start + place;
                        }
                    }
                }
            }
        }
    }
    (types.len() <= MOST).then(|| Registers {
        types,
        of: of.into_iter().map(|at| at as u8).collect(),
        rows,
    })
}

/// How long each slot is needed. A value that goes around in a loop is needed in all of it.
fn spans(func: &mut Func, code: &Selected) -> Vec<Span> {
    let mut spans = vec![Span::NONE; func.slots.len()];
    // An input is there from the start, also when nobody reads it.
    spans[..func.inputs].iter_mut().for_each(|span| span.add(1));
    spans[..func.inputs].iter_mut().for_each(|span| span.add(0));
    let ends: Vec<usize> = (0..code.starts.len())
        .map(|at| code.starts.get(at + 1).map_or(code.lows.len(), |it| it.1))
        .collect();
    let block = |at: usize| code.starts[at].1..ends[at];

    // Only what a block reads before it sets it comes from another one. Those get a number.
    let mut number: HashMap<Slot, usize> = HashMap::new();
    let mut set_in = vec![usize::MAX; func.slots.len()];
    let mut needs: Vec<Vec<Slot>> = vec![];
    for at in 0..code.starts.len() {
        let mut from_outside = vec![];
        for place in block(at) {
            let low = &code.lows[place];
            for slot in low.reads().chain(low.row.iter().copied()) {
                spans[slot].add(2 * place);
                if set_in[slot] != at {
                    let next = number.len();
                    number.entry(slot).or_insert(next);
                    from_outside.push(slot);
                }
            }
            if let Some(slot) = low.writes() {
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
        for low in &code.lows[block(at)] {
            if let Some((word, bit)) = low.writes().as_ref().and_then(bit) {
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
        .map(|(id, _)| {
            let next = func.blocks[*id].end.next();
            next.into_iter().map(|to| place[to]).collect()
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
    for (slot, at) in &number {
        let (word, bit) = (at / 64, 1u64 << (at % 64));
        for (block, &(_, start)) in code.starts.iter().enumerate() {
            if live[block][word] & bit != 0 {
                spans[*slot].add(2 * start);
            }
            if after[block][word] & bit != 0 {
                spans[*slot].add((2 * ends[block]).max(1) - 1);
            }
        }
    }
    spans
}

/// Whether a low has to be in the code at all, once it has its registers.
pub fn stays(low: &Low, of: &[u8]) -> bool {
    match (low.op, low.a, low.b) {
        (Op::Move, Some(a), Some(b)) => of[a] != of[b],
        _ => true,
    }
}
