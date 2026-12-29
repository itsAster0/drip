//! Finds the values of a very large function that stay out of the first 256 registers.
//!
//! An instruction names a register with one byte. When more values than that are needed at once, the ones that are needed long and read
//! rarely go to registers after those. An instruction that needs one gets it in a near register right before, and what it makes goes back
//! right after.

use super::live::{Inputs, Live, can_lend, live};
use super::select::{K, Low, Selected};
use crate::ir::Slot;
use crate::ssa::V;
use drip_code::{Op, Type as Raw};
use std::collections::HashMap;

/// The first register that an instruction can't name in one byte.
pub const FAR: usize = 256;

/// The code of a function where some slots are far.
pub struct Apart {
    pub slots: Vec<u16>,
    pub code: Selected,
    pub live: Live,
    pub far: Vec<bool>,
}

/// Leaves at most about `room` slots near, where that is possible.
pub fn apart(
    inputs: Inputs,
    slots: &[u16],
    code: &Selected,
    live_before: &Live,
    raw: &[Raw],
    room: usize,
) -> Apart {
    let mut far = choose(inputs.count, slots, code, live_before, room);
    let mut slots = slots.to_vec();
    let code = rewrite(code, &far, &mut slots, raw);
    far.resize(slots.len(), false);
    let live = live(inputs, &slots, raw, &code);
    Apart {
        slots,
        code,
        live,
        far,
    }
}

/// Goes through the function from its start and counts how many registers of each type are needed at once. When that gets too many, one that
/// is in the way for long and does little goes away.
fn choose(inputs: usize, slots: &[u16], code: &Selected, live: &Live, room: usize) -> Vec<bool> {
    let mut far = vec![false; slots.len()];
    // Something that a jump sets is there on only one of its ways, so nothing could take it away from there.
    let mut stays: Vec<bool> = (0..slots.len()).map(|slot| slot < inputs).collect();
    for low in code.lows.iter().filter(|low| matches!(low.k, K::Block(_))) {
        low.writes().for_each(|v| stays[v.at()] = true);
    }
    let mut work = vec![0u64; slots.len()];
    for (low, depth) in code.lows.iter().zip(depths(code)) {
        let one = 8u64.pow(depth.min(6));
        let all = low.reads().chain(low.writes());
        all.for_each(|v| work[v.at()] += one);
    }
    let mut order: Vec<Slot> = (0..slots.len())
        .filter(|&slot| !live.spans[slot].is_empty())
        .collect();
    order.sort_by_key(|&slot| (live.spans[slot].from(), slot));
    // For each type the slots that are there now, and how many there were at once.
    let mut there: HashMap<u16, (Vec<Slot>, usize)> = HashMap::new();
    let mut need = 0;
    for slot in order {
        let from = live.spans[slot].from();
        let (now, most) = there.entry(slots[slot]).or_default();
        now.retain(|&it| live.spans[it].to() >= from);
        now.push(slot);
        if now.len() <= *most {
            continue;
        }
        let length = |it: Slot| u64::from(live.spans[it].to() - live.spans[it].from());
        // Something that is only needed by the next few instructions would be in the way just as much again.
        let can = |it: &Slot| !stays[*it] && length(*it) > 8;
        let best = now.iter().copied().filter(can);
        // The least work for each moment that it's in the way.
        let best = best.min_by(|&a, &b| {
            let (a, b) = ((work[a], length(a)), (work[b], length(b)));
            (a.0 * b.1).cmp(&(b.0 * a.1))
        });
        if need >= room
            && let Some(best) = best
        {
            far[best] = true;
            now.retain(|&it| it != best);
        } else {
            *most += 1;
            need += 1;
        }
    }
    far
}

/// In how many loops each instruction is.
fn depths(code: &Selected) -> Vec<u32> {
    let place = code.places();
    let mut change = vec![0i32; code.lows.len() + 1];
    for (at, low) in code.lows.iter().enumerate() {
        if let K::Block(to) = low.k {
            let start = code.starts[place[&to]].1;
            if start <= at {
                change[start] += 1;
                change[at + 1] -= 1;
            }
        }
    }
    let mut now = 0;
    let depths = change.into_iter().map(|change| {
        now += change;
        now.unsigned_abs()
    });
    depths.take(code.lows.len()).collect()
}

fn rewrite(code: &Selected, far: &[bool], slots: &mut Vec<u16>, raw: &[Raw]) -> Selected {
    let mut lows: Vec<Low> = vec![];
    let mut starts = code.starts.clone();
    let mut next = starts.iter_mut().peekable();
    for (at, low) in code.lows.iter().enumerate() {
        while let Some((_, start)) = next.next_if(|(_, start)| *start == at) {
            *start = lows.len();
        }
        let mut low = low.clone();
        // A plain copy reaches every register, and so does what puts a row together.
        if low.op == Op::Move {
            lows.push(low);
            continue;
        }
        let is_far = |v: &V| far.get(v.at()).is_some_and(|far| *far);
        let mut near = |v: V| {
            let ty = slots[v.at()];
            slots.push(ty);
            (V(slots.len() as u32 - 1), can_lend(raw, ty))
        };
        let place = low.place;
        let mut after = vec![];
        // What it changes comes near as its own, and goes back.
        for (old, then) in [(&mut low.a, 0), (&mut low.c, 1)] {
            if let (Some(v), Some(new)) = (old.as_mut(), low.then[then].as_mut())
                && is_far(v)
            {
                let (own, _) = near(*v);
                lows.push(Low::copy(own, *v, place));
                after.push(Low::copy(*new, own, place));
                (*v, *new) = (own, own);
            }
        }
        let reads_a = low.reads_a();
        if let Some(v) = low.a.as_mut().filter(|v| !reads_a && is_far(v)) {
            let (own, _) = near(*v);
            after.push(Low::copy(*v, own, place));
            *v = own;
        }
        let one = low.row.len() == 1 && !low.is_call();
        // The end of a function gives lists away. All others only read them.
        let gives = low.op == Op::Ret;
        let row = low.row.iter_mut().filter(|_| one);
        let reads = [&mut low.a, &mut low.b, &mut low.c].into_iter().flatten();
        let mut got: Vec<(V, V)> = vec![];
        for v in reads.chain(row).filter(|v| is_far(v)) {
            if let Some((_, own)) = got.iter().find(|(from, _)| *from == *v) {
                *v = *own;
                continue;
            }
            let (own, lends) = near(*v);
            let lends = lends && !gives;
            lows.push(Low {
                op: if lends { Op::Lend } else { Op::Move },
                ..Low::copy(own, *v, place)
            });
            got.push((*v, own));
            *v = own;
        }
        lows.push(low);
        lows.extend(after);
    }
    next.for_each(|(_, start)| *start = lows.len());
    Selected { starts, lows }
}
