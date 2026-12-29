//! Gives each slot a register for as long as somebody still needs its value.
//!
//! A call takes all registers from its row on, so what is needed after it has to be before the row. `Call` in the contract says how
//! the row looks.

use super::far::FAR;
use super::live::{Live, Span, Spans};
use super::select::{Low, Selected};
use crate::ir::Slot;
use crate::ssa::V;
use drip_code::{Op, REGISTERS};
use std::collections::HashMap;

pub struct Registers {
    /// The type of each register.
    pub types: Vec<u16>,
    /// The register of each slot that has one.
    pub of: Vec<u16>,
    /// For each instruction with a row where it starts, and which of its values have to be moved there first.
    pub rows: HashMap<usize, (u16, Vec<bool>)>,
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
    spans: Spans,
    slot: Option<Slot>,
}

struct Give<'c> {
    code: &'c Selected,
    spans: &'c [Spans],
    slots: &'c [u16],
    /// The slots that go after the near registers. Without any, everything has to be near.
    far: &'c [bool],
    /// How many registers are near.
    near: usize,
    /// The type of each register. One that was only skipped has none yet.
    types: Vec<Option<u16>>,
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

/// Nothing when it takes too many. `far` and `near` are as in [`Give`].
pub fn registers(
    inputs: usize,
    slots: &[u16],
    code: &Selected,
    live: &Live,
    far: &[bool],
    near: usize,
) -> Option<Registers> {
    let lows = &code.lows;
    let (mut reads, mut sets) = (vec![0u32; slots.len()], vec![0u32; slots.len()]);
    // The caller sets the inputs.
    sets[..inputs].fill(1);
    let mut made = vec![0; slots.len()];
    let mut given: HashMap<Slot, Vec<(usize, usize)>> = HashMap::new();
    for (at, low) in lows.iter().enumerate() {
        low.reads().for_each(|slot| reads[slot.at()] += 1);
        for slot in low.writes().map(V::at) {
            sets[slot] += 1;
            made[slot] = at;
        }
        for (place, slot) in low.outs.iter().enumerate() {
            given.entry(slot.at()).or_default().push((at, place));
        }
    }
    let mut give = Give {
        code,
        spans: &live.spans,
        slots,
        far,
        near,
        types: slots[..inputs].iter().copied().map(Some).collect(),
        uses: (0..inputs)
            .map(|slot| {
                let (spans, slot) = (live.spans[slot].clone(), Some(slot));
                vec![Use { spans, slot }]
            })
            .collect(),
        of: (0..slots.len())
            .map(|slot| (slot < inputs).then_some(slot))
            .collect(),
        rows: HashMap::new(),
        starts: HashMap::new(),
        in_row: HashMap::new(),
        given,
        sets,
    };

    let mut units: Vec<(u32, Unit)> = vec![];
    for block in 0..code.starts.len() {
        let block = code.block(block);
        for at in block.clone() {
            let low = &lows[at];
            if !low.is_call() && low.row.len() < 2 && low.outs.is_empty() {
                continue;
            }
            // Something that is needed after a call has to be there before the row, so that the row can start after it.
            let after = if low.is_call() {
                let slots = live.spans.iter().enumerate();
                slots
                    .filter(|(slot, spans)| {
                        spans.crosses(at) && !low.outs.contains(&V(*slot as u32))
                    })
                    .map(|(_, spans)| spans.from())
                    .max()
            } else {
                None
            };
            let mut from = 2 * at as u32;
            let mut moved = vec![];
            let results = low.results();
            for (place, slot) in low.row.iter().map(|v| v.at()).enumerate() {
                let start = 2 * made[slot] as u32 + 1;
                let own = far.is_empty()
                    && slot >= inputs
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
                low.outs.iter().map(|&it| Some(slots[it.at()])).collect();
            types.resize(results, None);
            types.extend(low.row.iter().map(|&it| Some(slots[it.at()])));
            let row = Row {
                results,
                types,
                moved,
            };
            give.rows.insert(at, row);
            units.push((from, Unit::Row(at)));
        }
    }
    for (slot, spans) in live.spans.iter().enumerate().skip(inputs) {
        if !spans.is_empty() && !give.in_row.contains_key(&slot) {
            units.push((spans.from(), Unit::Slot(slot)));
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
            uses.retain(|it| it.spans.to() >= from);
        }
        match unit {
            Unit::Slot(slot) if give.of[slot].is_none() => give.slot(slot)?,
            Unit::Slot(_) => {}
            Unit::Row(at) => give.row(at)?,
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
        Some((at, (start as u16, row.moved)))
    });
    Some(Registers {
        // The first type is `Int`.
        types: types.into_iter().map(|ty| ty.unwrap_or(0)).collect(),
        of: of.into_iter().map(|at| at.unwrap_or(0) as u16).collect(),
        rows: rows.collect(),
    })
}

impl Give<'_> {
    /// Whether nothing else needs the register in this time, and it has the right type or is new.
    fn fits(&self, register: usize, ty: Option<u16>, spans: &Spans, slot: Option<Slot>) -> bool {
        let Some(own) = self.types.get(register) else {
            return true;
        };
        ty.is_none_or(|ty| own.is_none_or(|own| ty == own))
            && self.uses[register]
                .iter()
                .all(|it| it.slot.is_some() && it.slot == slot || !it.spans.meet(spans))
    }

    fn take(&mut self, register: usize, ty: Option<u16>, spans: Spans, slot: Option<Slot>) {
        self.reach(register);
        self.types[register] = self.types[register].or(ty);
        self.uses[register].push(Use { spans, slot });
        if let Some(slot) = slot {
            self.of[slot] = Some(register);
        }
    }

    /// Makes registers up to this one.
    fn reach(&mut self, register: usize) {
        while self.types.len() <= register {
            self.types.push(None);
            self.uses.push(vec![]);
        }
    }

    fn is_far(&self, slot: Slot) -> bool {
        self.far.get(slot).is_some_and(|far| *far)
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

    fn slot(&mut self, slot: Slot) -> Option<()> {
        // The registers that it can have.
        let can = if self.is_far(slot) {
            FAR..REGISTERS
        } else {
            0..self.near
        };
        let (ty, spans) = (Some(self.slots[slot]), &self.spans[slot]);
        let good = |register: &usize| {
            self.fits(*register, ty, spans, Some(slot)) && self.apart(slot, *register)
        };
        // A copy is free when both sides have the same register.
        let copied = spans
            .from()
            .checked_sub(1)
            .map(|at| &self.code.lows[at as usize / 2])
            .filter(|low| low.op == Op::Move && low.a == Some(V(slot as u32)))
            .and_then(|low| self.of[low.b?.at()]);
        let given = self.given.get(&slot).into_iter().flatten();
        let given = given.filter_map(|(call, place)| Some(self.starts.get(call)? + place));
        let near = copied.into_iter().chain(given);
        let register = near
            .filter(|it| *it < self.types.len() && can.contains(it))
            .chain(can.clone())
            .find(good)?;
        self.take(register, ty, spans.clone(), Some(slot));
        Some(())
    }

    /// The first register that a call may take. Everything that is needed after it is before that.
    fn base(&self, at: usize) -> usize {
        let low = &self.code.lows[at];
        if !low.is_call() {
            return 0;
        }
        let crosses = |it: &Use| {
            it.spans.crosses(at)
                && it
                    .slot
                    .is_none_or(|slot| !low.outs.contains(&V(slot as u32)))
        };
        let last = self.uses.iter().rposition(|uses| uses.iter().any(crosses));
        last.map_or(0, |last| last + 1)
    }

    /// Where a row best starts, and the types of the registers right before that. When a call gives something for another row, it
    /// leaves room for what comes before it there.
    fn goal(&self, at: usize) -> (usize, Vec<Option<u16>>) {
        let own = self.base(at);
        let outs = self.code.lows[at].outs.iter().enumerate();
        let mut into = outs.filter_map(|(place, slot)| Some((place, self.in_row.get(&slot.at())?)));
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

    fn row(&mut self, at: usize) -> Option<()> {
        let low = &self.code.lows[at];
        let row = &self.rows[&at];
        let (base, (goal, before)) = (self.base(at), self.goal(at));
        let now = |at: usize| {
            let mut spans = Spans::default();
            let at = at as u32;
            spans.add(Span {
                from: at,
                to: at,
                what: 0,
            });
            spans
        };
        // For each register of the row, when it is needed and by whom.
        let mut wants: Vec<(Option<u16>, Option<Spans>, Option<Slot>)> = vec![];
        for out in low.outs.iter().map(|v| v.at()) {
            // Set only here, so it can stay where the call leaves it.
            let stays = self.can_stay(out);
            let span = if stays {
                self.spans[out].clone()
            } else {
                now(2 * at + 1)
            };
            wants.push((Some(self.slots[out]), Some(span), Some(out)));
        }
        wants.resize(row.results, (None, None, None));
        for (slot, moved) in low.row.iter().map(|v| v.at()).zip(&row.moved) {
            let ty = Some(self.slots[slot]);
            wants.push(if *moved {
                (ty, Some(now(2 * at)), None)
            } else {
                (ty, Some(self.spans[slot].clone()), Some(slot))
            });
        }
        let fits = |start: &usize| {
            let start = *start;
            // What stays where the call leaves it is there for long, and a far one may not be in the way of others for that.
            let far = (low.outs.iter().enumerate())
                .all(|(place, out)| start + place >= FAR || !self.is_far(out.at()));
            let free = wants.iter().enumerate().all(|(place, (ty, span, slot))| {
                let fits = |spans| self.fits(start + place, *ty, spans, *slot);
                span.as_ref().is_none_or(fits)
            });
            let outs = low.outs.iter().enumerate().all(|(place, out)| {
                self.of[out.at()].is_none_or(|register| {
                    !(start..start + row.results).contains(&register) || register == start + place
                })
            });
            let own = low.row.iter().zip(&row.moved).enumerate();
            let own = own
                .filter(|(_, (_, moved))| !**moved)
                .all(|(place, (slot, _))| self.apart(slot.at(), start + row.results + place));
            free && outs && own && far
        };
        // Best where its results have to go, or where its values already are.
        let outs = low.outs.iter().enumerate();
        let outs = outs.filter_map(|(place, out)| self.of[out.at()]?.checked_sub(place));
        let values = low.row.iter().enumerate().filter_map(|(place, slot)| {
            let (call, result) = *self.given.get(&slot.at())?.first()?;
            (self.starts.get(&call)? + result).checked_sub(row.results + place)
        });
        // The rows of these can start at any register, and all others name one with a byte.
        let wide = low.is_call() || matches!(low.op, Op::New | Op::NewF);
        let most = if wide && !self.far.is_empty() {
            REGISTERS
        } else {
            self.near
        };
        // At least the first one has to be there, also when a call takes and gives nothing.
        let most = (most + 1).checked_sub(wants.len().max(1))?;
        let near = outs
            .chain(values)
            .filter(|&start| start >= base && start < self.types.len());
        let start = near.chain(goal..most).filter(|it| *it < most).find(fits)?;
        let first = start - before.len().min(start);
        let types: Vec<Option<u16>> = wants.iter().map(|it| it.0).collect();
        self.reach(start + types.len().max(1) - 1);
        let types = before.into_iter().chain(types);
        for (own, ty) in self.types[first..].iter_mut().zip(types) {
            *own = own.or(ty);
        }
        let outs: Vec<Slot> = low.outs.iter().map(|v| v.at()).collect();
        for (place, (ty, span, slot)) in wants.into_iter().enumerate() {
            let Some(span) = span else { continue };
            // The others are moved to where they are needed.
            let stays = outs.get(place).is_none_or(|out| self.can_stay(*out));
            if stays {
                self.take(start + place, ty, span, slot);
            }
        }
        self.starts.insert(at, start);
        Some(())
    }

    /// Whether what a call gives can stay where the call leaves it. Only that sets it, and it isn't made for another row. With far registers, the
    /// row can be out of reach.
    fn can_stay(&self, out: Slot) -> bool {
        let reached = self.far.is_empty() || self.is_far(out);
        self.sets[out] == 1 && !self.in_row.contains_key(&out) && reached
    }
}

/// Whether an instruction has to be in the code at all, once it has its registers.
pub fn stays(low: &Low, of: &[u16]) -> bool {
    match (low.op, low.a, low.b) {
        (Op::Move, Some(a), Some(b)) => of[a.at()] != of[b.at()],
        _ => true,
    }
}
