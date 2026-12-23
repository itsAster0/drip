//! Gives each slot a register for as long as somebody still needs its value.
//!
//! A call takes all registers from its row on, so what is needed after it has to be before the row. `Call` in the contract says how
//! the row looks.

use super::live::{Live, Span};
use super::select::{Low, Selected};
use crate::ir::*;
use drip_code::Op;
use std::collections::HashMap;

const MOST: usize = 256;

pub struct Registers {
    /// The type of each register.
    pub types: Vec<u16>,
    /// The register of each slot that has one.
    pub of: Vec<u8>,
    /// For each instruction with a row where it starts, and which of its values have to be moved there first.
    pub rows: HashMap<usize, (u8, Vec<bool>)>,
}

enum Unit {
    Slot(Slot),
    Row(usize),
}

/// How the row of an instruction is laid out.
struct Row {
    /// How many results come before the inputs.
    results: usize,
    /// The type of each register, where that matters.
    types: Vec<Option<u16>>,
    /// Which values aren't made in their place.
    moved: Vec<bool>,
}

struct Use {
    span: Span,
    slot: Option<Slot>,
}

struct Give<'c> {
    code: &'c Selected,
    spans: &'c [Span],
    slots: &'c [u16],
    types: Vec<u16>,
    /// What still needs each register.
    uses: Vec<Vec<Use>>,
    of: Vec<Option<usize>>,
    rows: HashMap<usize, Row>,
    /// Where each row with a place starts.
    starts: HashMap<usize, usize>,
    /// For a slot that is made in its place of a row, which row and which place.
    in_row: HashMap<Slot, (usize, usize)>,
    /// The calls that give this slot, with the place among their results.
    given: HashMap<Slot, Vec<(usize, usize)>>,
    sets: Vec<u32>,
}

/// Nothing when it takes too many.
pub fn registers(func: &Func, code: &Selected, live: &Live) -> Option<Registers> {
    let lows = &code.lows;
    let (mut reads, mut sets) = (vec![0u32; func.slots.len()], vec![0u32; func.slots.len()]);
    let mut made = vec![0; func.slots.len()];
    let mut given: HashMap<Slot, Vec<(usize, usize)>> = HashMap::new();
    for (at, low) in lows.iter().enumerate() {
        low.reads().for_each(|slot| reads[slot] += 1);
        for slot in low.writes() {
            sets[slot] += 1;
            made[slot] = at;
        }
        for (place, slot) in low.outs.iter().enumerate() {
            given.entry(*slot).or_default().push((at, place));
        }
    }
    let mut give = Give {
        code,
        spans: &live.spans,
        slots: &func.slots,
        types: func.slots[..func.inputs].to_vec(),
        uses: (0..func.inputs)
            .map(|slot| {
                let (span, slot) = (live.spans[slot], Some(slot));
                vec![Use { span, slot }]
            })
            .collect(),
        of: (0..func.slots.len())
            .map(|slot| (slot < func.inputs).then_some(slot))
            .collect(),
        rows: HashMap::new(),
        starts: HashMap::new(),
        in_row: HashMap::new(),
        given,
        sets,
    };

    let mut units: Vec<(usize, Unit)> = vec![];
    for block in 0..code.starts.len() {
        let block = code.block(block);
        for at in block.clone() {
            let low = &lows[at];
            if low.op != Op::Call && low.row.len() < 2 {
                continue;
            }
            // Something that is needed after a call has to be there before the row, so that the row can start after it.
            let after = if low.op == Op::Call {
                let crosses = |span: &Span| span.from <= 2 * at && span.to > 2 * at;
                let slots = live.spans.iter().enumerate();
                slots
                    .filter(|(slot, span)| crosses(span) && !low.outs.contains(slot))
                    .map(|(_, span)| span.from)
                    .max()
            } else {
                None
            };
            let mut from = 2 * at;
            let mut moved = vec![];
            let results = match low.op {
                Op::Call => low.outs.len().max(1),
                _ => 0,
            };
            for (place, &slot) in low.row.iter().enumerate() {
                let start = 2 * made[slot] + 1;
                let own = slot >= func.inputs
                    && reads[slot] == 1
                    && give.sets[slot] == 1
                    && (block.start..at).contains(&made[slot])
                    && after.is_none_or(|after| start > after);
                if own {
                    from = from.min(start);
                    give.in_row.insert(slot, (at, results + place));
                }
                moved.push(!own);
            }
            let mut types: Vec<Option<u16>> =
                low.outs.iter().map(|&it| Some(func.slots[it])).collect();
            types.resize(results, None);
            types.extend(low.row.iter().map(|&it| Some(func.slots[it])));
            let row = Row {
                results,
                types,
                moved,
            };
            give.rows.insert(at, row);
            units.push((from, Unit::Row(at)));
        }
    }
    for (slot, span) in live.spans.iter().enumerate().skip(func.inputs) {
        if span.from != usize::MAX && !give.in_row.contains_key(&slot) {
            units.push((span.from, Unit::Slot(slot)));
        }
    }
    // At the same moment a row comes last, because a value from before the call can start there: the item of a loop, where the
    // loop begins with the call.
    units.sort_by_key(|(from, unit)| match unit {
        Unit::Slot(slot) => (*from, 0, *slot),
        Unit::Row(at) => (*from, 1, *at),
    });
    for (from, unit) in units {
        for uses in &mut give.uses {
            uses.retain(|it| it.span.to >= from);
        }
        match unit {
            Unit::Slot(slot) if give.of[slot].is_none() => give.slot(slot),
            Unit::Slot(_) => {}
            Unit::Row(at) => give.row(at),
        }
        if give.types.len() > MOST {
            return None;
        }
    }
    let Give {
        types,
        of,
        mut rows,
        starts,
        ..
    } = give;
    let rows = starts.into_iter().filter_map(|(at, start)| {
        let row = rows.remove(&at)?;
        Some((at, (start as u8, row.moved)))
    });
    Some(Registers {
        types,
        of: of.into_iter().map(|at| at.unwrap_or(0) as u8).collect(),
        rows: rows.collect(),
    })
}

impl Give<'_> {
    /// Whether nothing else needs the register in this time, and it has the right type or is new.
    fn fits(&self, register: usize, ty: Option<u16>, span: Span, slot: Option<Slot>) -> bool {
        let Some(own) = self.types.get(register) else {
            return true;
        };
        ty.is_none_or(|ty| ty == *own)
            && self.uses[register].iter().all(|it| {
                it.slot.is_some() && it.slot == slot
                    || it.span.to < span.from
                    || span.to < it.span.from
            })
    }

    fn take(&mut self, register: usize, ty: Option<u16>, span: Span, slot: Option<Slot>) {
        self.reach(register, |_| ty);
        self.uses[register].push(Use { span, slot });
        if let Some(slot) = slot {
            self.of[slot] = Some(register);
        }
    }

    /// Makes registers up to this one.
    fn reach(&mut self, register: usize, ty: impl Fn(usize) -> Option<u16>) {
        while self.types.len() <= register {
            // The first type is `Int`.
            self.types.push(ty(self.types.len()).unwrap_or(0));
            self.uses.push(vec![]);
        }
    }

    /// The results of a call are moved one after the other, so none may go where another one still is.
    fn apart(&self, slot: Slot, register: usize) -> bool {
        self.given.get(&slot).is_none_or(|calls| {
            calls.iter().all(|(call, place)| {
                let Some(start) = self.starts.get(call) else {
                    return true;
                };
                let results = *start..*start + self.rows[call].results;
                !results.contains(&register) || register == start + place
            })
        })
    }

    fn slot(&mut self, slot: Slot) {
        let (ty, span) = (Some(self.slots[slot]), self.spans[slot]);
        let good = |register: &usize| {
            self.fits(*register, ty, span, Some(slot)) && self.apart(slot, *register)
        };
        // A copy is free when both sides have the same register.
        let copied = span
            .from
            .checked_sub(1)
            .map(|at| &self.code.lows[at / 2])
            .filter(|low| low.op == Op::Move && low.a == Some(slot))
            .and_then(|low| self.of[low.b?]);
        let given = self.given.get(&slot).into_iter().flatten();
        let given = given.filter_map(|(call, place)| Some(self.starts.get(call)? + place));
        let near = copied.into_iter().chain(given);
        let register = near
            .filter(|&it| it < self.types.len())
            .chain(0..=self.types.len())
            .find(good);
        // More than one past the end is only needed when a call's results are there.
        let register = register.unwrap_or_else(|| {
            (self.types.len()..)
                .find(good)
                .expect("a new one always fits")
        });
        self.take(register, ty, span, Some(slot));
    }

    /// The first register that a call may take. Everything that is needed after it is before that.
    fn base(&self, at: usize) -> usize {
        let low = &self.code.lows[at];
        if low.op != Op::Call {
            return 0;
        }
        let crosses = |it: &Use| {
            it.span.from <= 2 * at
                && it.span.to > 2 * at
                && it.slot.is_none_or(|slot| !low.outs.contains(&slot))
        };
        let last = self.uses.iter().rposition(|uses| uses.iter().any(crosses));
        last.map_or(0, |last| last + 1)
    }

    /// Where a row best starts, and the types of the registers right before that. When a call gives something for another row, it
    /// leaves room for what comes before it there.
    fn goal(&self, at: usize) -> (usize, Vec<Option<u16>>) {
        let own = self.base(at);
        let outs = self.code.lows[at].outs.iter().enumerate();
        let mut into = outs.filter_map(|(place, slot)| Some((place, self.in_row.get(slot)?)));
        if let Some((place, &(row, there))) = into.next()
            && !self.starts.contains_key(&row)
            && there >= place
        {
            let (start, mut before) = self.goal(row);
            before.extend(&self.rows[&row].types[..there - place]);
            if start + there - place > own {
                return (start + there - place, before);
            }
        }
        (own, vec![])
    }

    fn row(&mut self, at: usize) {
        let low = &self.code.lows[at];
        let row = &self.rows[&at];
        let (base, (goal, before)) = (self.base(at), self.goal(at));
        let now = |at| Span { from: at, to: at };
        // For each register of the row, when it is needed and by whom.
        let mut wants: Vec<(Option<u16>, Option<Span>, Option<Slot>)> = vec![];
        for &out in &low.outs {
            // Set only here, so it can stay where the call leaves it.
            let stays = self.sets[out] == 1 && !self.in_row.contains_key(&out);
            let span = if stays {
                self.spans[out]
            } else {
                now(2 * at + 1)
            };
            wants.push((Some(self.slots[out]), Some(span), Some(out)));
        }
        wants.resize(row.results, (None, None, None));
        for (&slot, moved) in low.row.iter().zip(&row.moved) {
            let ty = Some(self.slots[slot]);
            wants.push(if *moved {
                (ty, Some(now(2 * at)), None)
            } else {
                (ty, Some(self.spans[slot]), Some(slot))
            });
        }
        let fits = |start: &usize| {
            let start = *start;
            let free = wants.iter().enumerate().all(|(place, (ty, span, slot))| {
                span.is_none_or(|span| self.fits(start + place, *ty, span, *slot))
            });
            let outs = low.outs.iter().enumerate().all(|(place, &out)| {
                self.of[out].is_none_or(|register| {
                    !(start..start + row.results).contains(&register) || register == start + place
                })
            });
            let own = low.row.iter().zip(&row.moved).enumerate();
            let own = own
                .filter(|(_, (_, moved))| !**moved)
                .all(|(place, (&slot, _))| self.apart(slot, start + row.results + place));
            free && outs && own
        };
        // Best where its results have to go, or where its values already are.
        let outs = low.outs.iter().enumerate();
        let outs = outs.filter_map(|(place, &out)| self.of[out]?.checked_sub(place));
        let values = low.row.iter().enumerate().filter_map(|(place, slot)| {
            let (call, result) = *self.given.get(slot)?.first()?;
            (self.starts.get(&call)? + result).checked_sub(row.results + place)
        });
        let near = outs
            .chain(values)
            .filter(|&start| start >= base && start < self.types.len());
        let start = near
            .chain(goal..=self.types.len().max(goal))
            .find(fits)
            .or_else(|| (self.types.len()..).find(fits))
            .expect("new registers always fit");
        let first = start - before.len().min(start);
        let types: Vec<Option<u16>> = wants.iter().map(|it| it.0).collect();
        self.reach(start, |register| {
            if register == start {
                return types[0];
            }
            before.get(register.checked_sub(first)?).copied().flatten()
        });
        let outs: Vec<Slot> = low.outs.clone();
        for (place, (ty, span, slot)) in wants.into_iter().enumerate() {
            self.reach(start + place, |_| ty);
            let Some(span) = span else { continue };
            // The others are moved to where they are needed.
            let stays = outs
                .get(place)
                .is_none_or(|out| self.sets[*out] == 1 && !self.in_row.contains_key(out));
            if stays {
                self.take(start + place, ty, span, slot);
            }
        }
        self.starts.insert(at, start);
    }
}

/// Whether an instruction has to be in the code at all, once it has its registers.
pub fn stays(low: &Low, of: &[u8]) -> bool {
    match (low.op, low.a, low.b) {
        (Op::Move, Some(a), Some(b)) => of[a] != of[b],
        _ => true,
    }
}
