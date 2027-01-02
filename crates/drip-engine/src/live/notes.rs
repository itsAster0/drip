//! What each cell held before a task changed it. A cell holds what it would hold if the writes that were taken back had never been.
//!
//! So a note also says what a `+=` added. When an older note is taken back, that is added again to what is there without it. A `=` says what is
//! there now, whatever was before. `docs/live.md` has the reasons.
//!
//! A note is in two lists: those of its cell, and those of its task. So a task that ends touches only its own notes and
//! older ones for the same cells, however many others there are.

use drip_code::border::{Cell, More};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasherDefault, Hash, Hasher};

const NONE: u32 = u32::MAX;
/// The task of an addition that is final, above an older note that isn't. No task has 0.
const NOBODY: u64 = 0;

/// What a write did.
#[derive(Clone, Copy, PartialEq)]
pub enum Did {
    Set,
    AddInt,
    AddNum,
}

#[derive(Clone, Copy)]
struct Note {
    /// Nothing goes back to it any more. It only stands here until its task ends, or until its place is used again.
    gone: bool,
    did: Did,
    /// The cell, as in [`Key`]. A `Cell` with its case would take more room.
    is_field: bool,
    place: u32,
    of: u64,
    task: u64,
    part: u32,
    old: u64,
    /// The bits of what was added.
    more: u64,
    /// The next ones for the same cell.
    older: u32,
    newer: u32,
    /// The one that the same task made before.
    before: u32,
}

// Every event makes one for each cell that it changes, also when it never takes anything back.
const _: () = assert!(size_of::<Note>() == 56);

impl Note {
    fn cell(&self) -> Cell {
        match (self.is_field, self.of, self.place) {
            (true, row, column) => Cell::Field {
                column,
                row: row as u32,
            },
            (false, scope, value) => Cell::State { scope, value },
        }
    }

    fn key(&self) -> Key {
        Key {
            is_field: self.is_field,
            place: self.place,
            of: self.of,
        }
    }

    fn more(&self) -> Option<More> {
        whole(self.did, self.more)
    }

    /// Another write comes right after this one, and both are one from now on.
    fn then(&mut self, did: Did, more: u64) {
        if did == Did::Set {
            self.did = Did::Set;
        } else if let (Some(first), Some(then)) = (self.more(), whole(did, more)) {
            self.more = parts(Some(first.and(then))).1;
        }
    }
}

/// How a note keeps it.
pub fn parts(more: Option<More>) -> (Did, u64) {
    match more {
        None => (Did::Set, 0),
        Some(More::Int(n)) => (Did::AddInt, n.cast_unsigned()),
        Some(More::Num(x)) => (Did::AddNum, x.to_bits()),
    }
}

fn whole(did: Did, more: u64) -> Option<More> {
    match did {
        Did::Set => None,
        Did::AddInt => Some(More::Int(more.cast_signed())),
        Did::AddNum => Some(More::Num(f64::from_bits(more))),
    }
}

/// The newest note of a task.
#[derive(Clone, Copy)]
pub struct Last(u32);

impl Last {
    pub const NONE: Last = Last(NONE);

    pub fn is_none(self) -> bool {
        self.0 == NONE
    }
}

pub struct Notes {
    all: Vec<Note>,
    /// The first free place in `all`. Each one names the next in `before`.
    free: u32,
    newest: HashMap<Key, u32, BuildHasherDefault<Quick>>,
}

impl Notes {
    pub fn new() -> Self {
        Notes {
            all: Vec::new(),
            free: NONE,
            newest: HashMap::default(),
        }
    }

    /// The task is about to change this cell, which holds `old`, or to add `more` to it. Says whether that is the first time in this part.
    #[expect(
        clippy::too_many_arguments,
        reason = "each fits into a register, and every change comes here"
    )]
    pub fn add(
        &mut self,
        last: &mut Last,
        task: u64,
        part: u32,
        cell: Cell,
        old: u64,
        did: Did,
        more: u64,
    ) -> bool {
        let at = |all: &[Note], free: u32| match free {
            NONE => all.len() as u32,
            free => free,
        };
        let key = Key::of(cell);
        // A loop that writes the same cell again and again is answered by the task's own newest note.
        if last.0 != NONE {
            let note = &mut self.all[last.0 as usize];
            if note.key() == key && note.part == part && note.newer == NONE && !note.gone {
                debug_assert_eq!(note.task, task);
                note.then(did, more);
                return false;
            }
        }
        let older = match self.newest.entry(key) {
            Entry::Occupied(mut newest) => {
                let note = &mut self.all[*newest.get() as usize];
                if note.task == task && note.part == part {
                    note.then(did, more);
                    return false;
                }
                newest.insert(at(&self.all, self.free))
            }
            Entry::Vacant(place) => {
                place.insert(at(&self.all, self.free));
                NONE
            }
        };
        let at = at(&self.all, self.free);
        if older != NONE {
            self.all[older as usize].newer = at;
        }
        let note = Note {
            gone: false,
            did,
            is_field: key.is_field,
            place: key.place,
            of: key.of,
            task,
            part,
            old,
            more,
            older,
            newer: NONE,
            before: last.0,
        };
        if at == self.free {
            self.free = self.all[at as usize].before;
            self.all[at as usize] = note;
        } else {
            self.all.push(note);
        }
        last.0 = at;
        true
    }

    /// Whether the task already has the newest note for this cell in this part, so [`Self::add`] won't keep `old`.
    #[inline]
    pub fn is_noted(&self, last: Last, task: u64, part: u32, cell: Cell) -> bool {
        let key = Key::of(cell);
        if last.0 != NONE {
            let note = &self.all[last.0 as usize];
            if note.key() == key && note.part == part && note.newer == NONE && !note.gone {
                debug_assert_eq!(note.task, task);
                return true;
            }
        }
        self.newest.get(&key).is_some_and(|&at| {
            let note = &self.all[at as usize];
            note.task == task && note.part == part
        })
    }

    /// Whether the task changed something in this part, which is its newest.
    pub fn has(&self, last: Last, part: u32) -> bool {
        !last.is_none() && self.all[last.0 as usize].part == part
    }

    /// Takes back what the task changed from this part on. `took` hears the part of each note, and `set` gets what a cell holds without it.
    pub fn back(
        &mut self,
        last: &mut Last,
        part: u32,
        mut took: impl FnMut(u32),
        mut set: impl FnMut(Cell, u64),
    ) {
        while last.0 != NONE {
            let at = last.0;
            let note = self.all[at as usize];
            if note.part < part {
                break;
            }
            if !note.gone {
                took(note.part);
                let (mut value, mut next) = (note.old, note.newer);
                loop {
                    if next == NONE {
                        set(note.cell(), value);
                        break;
                    }
                    let newer = &mut self.all[next as usize];
                    newer.old = value;
                    let Some(more) = newer.more() else { break };
                    value = more.on(value);
                    next = newer.newer;
                }
                self.unlink(at);
                self.join(note.newer);
            }
            self.release(at);
            last.0 = note.before;
        }
    }

    /// The task's changes are final. Below a `=`, older notes for the same cell go too, because nothing can go back below it. An addition
    /// has to be added again when an older note goes back.
    pub fn settle(&mut self, last: Last) {
        let mut at = last.0;
        while at != NONE {
            let note = &self.all[at as usize];
            let before = note.before;
            if note.gone {
                self.release(at);
            } else if note.older == NONE && note.newer == NONE {
                // Nearly always. Nobody else has changed the cell.
                self.newest.remove(&note.key());
                self.release(at);
            } else {
                self.settle_among(at);
            }
            at = before;
        }
    }

    /// The same for one note that has others for its cell.
    #[inline(never)]
    fn settle_among(&mut self, at: u32) {
        let note = self.all[at as usize];
        if note.did == Did::Set || note.older == NONE {
            self.drop_from(note.older);
            self.all[at as usize].older = NONE;
            self.unlink(at);
            self.release(at);
            self.join(note.newer);
        } else {
            self.all[at as usize].task = NOBODY;
            self.join(at);
            self.join(note.newer);
        }
    }

    /// When this is a note of nobody, it goes with the last older one, and is one with an older one of nobody. So there are never more of these
    /// for a cell than others.
    fn join(&mut self, at: u32) {
        if at == NONE || self.all[at as usize].task != NOBODY {
            return;
        }
        let note = self.all[at as usize];
        if note.older != NONE {
            let older = &mut self.all[note.older as usize];
            if older.task != NOBODY {
                return;
            }
            older.then(note.did, note.more);
        }
        self.unlink(at);
        self.release(at);
    }

    /// What one task changed belongs to that part of another one from now on.
    pub fn give(&mut self, from: Last, to: &mut Last, task: u64, part: u32) {
        let mut at = from.0;
        while at != NONE {
            let note = &mut self.all[at as usize];
            (note.task, note.part) = (task, part);
            if note.before == NONE {
                note.before = to.0;
                to.0 = from.0;
                return;
            }
            at = note.before;
        }
    }

    /// Nothing goes back to what this cell held up to now.
    pub fn forget(&mut self, cell: Cell) {
        if let Some(newest) = self.newest.remove(&Key::of(cell)) {
            self.drop_from(newest);
        }
    }

    /// Each note that something can still go back to, or that is added again then.
    pub fn each(&self, each: &mut dyn FnMut(Cell, u64)) {
        for note in self.all.iter().filter(|n| !n.gone) {
            each(note.cell(), note.old);
        }
    }

    /// How many notes a task can still take back.
    pub fn held(&self) -> usize {
        let held = |note: &&Note| !note.gone && note.task != NOBODY;
        self.all.iter().filter(held).count()
    }

    /// This note and the older ones for its cell. Their tasks still have them in their lists.
    fn drop_from(&mut self, mut at: u32) {
        while at != NONE {
            let note = &mut self.all[at as usize];
            note.gone = true;
            let (task, older) = (note.task, note.older);
            if task == NOBODY {
                self.release(at);
            }
            at = older;
        }
    }

    /// Takes a note out of the list of its cell.
    fn unlink(&mut self, at: u32) {
        let note = self.all[at as usize];
        if note.older != NONE {
            self.all[note.older as usize].newer = note.newer;
        }
        if note.newer != NONE {
            self.all[note.newer as usize].older = note.older;
        } else if note.older != NONE {
            self.newest.insert(note.key(), note.older);
        } else {
            self.newest.remove(&note.key());
        }
    }

    fn release(&mut self, at: u32) {
        let note = &mut self.all[at as usize];
        note.gone = true;
        note.before = self.free;
        self.free = at;
    }
}

/// A cell without its case, so that comparing two of them asks nothing first.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    /// Whether it's a field, with its row and column, or a state, with its scope and value
    is_field: bool,
    place: u32,
    of: u64,
}

impl Key {
    fn of(cell: Cell) -> Self {
        let (is_field, of, place) = match cell {
            Cell::Field { column, row } => (true, row.into(), column),
            Cell::State { scope, value } => (false, scope, value),
        };
        Key {
            is_field,
            place,
            of,
        }
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, to: &mut H) {
        let both = self.of ^ u64::from(self.place) << 32;
        to.write_u64(if self.is_field { both } else { !both });
    }
}

/// For numbers. Every change of a field looks here, and they come from the engine. So it's quick, not safe against keys that
/// somebody chose to be slow.
#[derive(Default)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn write_u64(&mut self, n: u64) {
        self.0 = n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("a cell is one number");
    }

    fn finish(&self) -> u64 {
        // The table uses the bits at both ends, and the low ones of a product say little.
        self.0 ^ self.0 >> 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_fuzz::Rng;

    #[derive(Clone, Copy, Debug)]
    enum What {
        Set(u64),
        Add(More),
    }

    /// One that nobody took back. Its task and part are there until it's final.
    #[derive(Clone, Copy)]
    struct Write {
        by: Option<(u64, u32)>,
        cell: usize,
        what: What,
    }

    /// The first two hold an Int, the others a Num.
    const CELLS: [Cell; 4] = [
        Cell::State { scope: 1, value: 0 },
        Cell::Field { column: 7, row: 3 },
        Cell::State { scope: 1, value: 1 },
        Cell::Field { column: 1, row: 3 },
    ];

    struct Both {
        notes: Notes,
        cells: [u64; 4],
        /// The newest note and the part of each task. The place is its number, less 1.
        tasks: Vec<(Last, u32)>,
        log: Vec<Write>,
        said: Vec<String>,
    }

    impl Both {
        /// What is right: all that wasn't taken back, one after the other from the start.
        fn right(&self, cell: usize) -> u64 {
            let own = self.log.iter().filter(|it| it.cell == cell);
            own.fold(0, |value, write| match write.what {
                What::Set(new) => new,
                What::Add(more) => more.on(value),
            })
        }

        fn write(&mut self, task: usize, cell: usize, what: What) {
            let (last, part) = &mut self.tasks[task];
            let (number, old) = (task as u64 + 1, self.cells[cell]);
            let (new, more) = match what {
                What::Set(new) => (new, None),
                What::Add(more) => (more.on(old), Some(more)),
            };
            let (did, more) = parts(more);
            (self.notes).add(last, number, *part, CELLS[cell], old, did, more);
            self.cells[cell] = new;
            self.log.push(Write {
                by: Some((number, *part)),
                cell,
                what,
            });
        }

        fn back(&mut self, task: usize, from: u32) {
            let cells = &mut self.cells;
            let last = &mut self.tasks[task].0;
            self.notes.back(
                last,
                from,
                |_| {},
                |cell, value| {
                    cells[CELLS.iter().position(|it| *it == cell).unwrap()] = value;
                },
            );
            let number = task as u64 + 1;
            self.log
                .retain(|it| it.by.is_none_or(|(by, part)| by != number || part < from));
        }

        fn ends(&mut self, task: usize) {
            self.notes.settle(self.tasks[task].0);
            self.tasks[task].0 = Last::NONE;
            let own = self.log.iter_mut();
            own.filter(|it| it.by.is_some_and(|by| by.0 == task as u64 + 1))
                .for_each(|it| it.by = None);
        }

        fn gives(&mut self, from: usize, to: usize) {
            let part = self.tasks[to].1;
            let last = std::mem::replace(&mut self.tasks[from].0, Last::NONE);
            let number = to as u64 + 1;
            (self.notes).give(last, &mut self.tasks[to].0, number, part);
            // It waits for the other one, so it goes on in a new part.
            self.tasks[to].1 += 1;
            let own = self.log.iter_mut();
            own.filter(|it| it.by.is_some_and(|by| by.0 == from as u64 + 1))
                .for_each(|it| it.by = Some((number, part)));
        }

        fn step(&mut self, rng: &mut Rng) {
            let (task, cell) = (rng.below(self.tasks.len()), rng.below(CELLS.len()));
            let n = rng.below(9) as i64 - 4;
            // These are exact, so that the order of a sum says nothing.
            let (bits, more) = if cell < 2 {
                (n.cast_unsigned(), More::Int(n))
            } else {
                let x = n as f64 / 4.0;
                (x.to_bits(), More::Num(x))
            };
            let part = self.tasks[task].1;
            match rng.below(20) {
                0..=2 => self.write(task, cell, What::Set(bits)),
                3..=11 => self.write(task, cell, What::Add(more)),
                12..=14 => self.tasks[task].1 += 1,
                15 => self.back(task, 0),
                16 => self.back(task, part),
                17 => self.ends(task),
                18 => {
                    let to = rng.below(self.tasks.len());
                    if to != task {
                        self.gives(task, to);
                    }
                }
                // The server says what it is.
                _ if rng.percent(30) => {
                    self.notes.forget(CELLS[cell]);
                    self.cells[cell] = bits;
                    self.log.retain(|it| it.cell != cell);
                    self.log.push(Write {
                        by: None,
                        cell,
                        what: What::Set(bits),
                    });
                }
                _ => {}
            }
            self.said.push(format!("{task} {cell} {more:?}"));
        }

        fn check(&self) {
            for cell in 0..CELLS.len() {
                let (is, right) = (self.cells[cell], self.right(cell));
                // Both zeros of a Num are the same here.
                let same = if cell < 2 {
                    is == right
                } else {
                    f64::from_bits(is) == f64::from_bits(right)
                };
                assert!(same, "{cell} is {is:x}, not {right:x}: {:?}", self.said);
            }
            let mut all = 0;
            self.notes.each(&mut |_, _| all += 1);
            assert!(all <= 2 * self.notes.held(), "{:?}", self.said);
        }
    }

    #[test]
    fn it_is_as_if_what_was_taken_back_had_never_been() {
        for seed in 0..20_000 {
            let rng = &mut Rng::new(seed);
            let mut both = Both {
                notes: Notes::new(),
                cells: [0; 4],
                tasks: vec![(Last::NONE, 0); 1 + rng.below(5)],
                log: Vec::new(),
                said: Vec::new(),
            };
            for _ in 0..rng.below(60) {
                both.step(rng);
                both.check();
            }
            for task in 0..both.tasks.len() {
                if rng.percent(50) {
                    both.back(task, 0);
                }
                both.ends(task);
                both.check();
            }
            // Nothing is left, and every place can be used again.
            assert_eq!(both.notes.held(), 0);
            assert!(both.notes.newest.is_empty());
            let (mut free, mut at) = (0, both.notes.free);
            while at != NONE {
                (free, at) = (free + 1, both.notes.all[at as usize].before);
            }
            assert_eq!(free, both.notes.all.len());
        }
    }

    const COUNT: Cell = CELLS[0];

    /// Each adds this in a task of its own, one after the other, from this. Gives what is there after these were taken back, in this order.
    fn without(from: u64, adds: &[More], back: &[usize]) -> u64 {
        let (mut notes, mut value) = (Notes::new(), from);
        let mut tasks = vec![Last::NONE; adds.len()];
        for (at, add) in adds.iter().enumerate() {
            let task = at as u64 + 1;
            let (did, more) = parts(Some(*add));
            notes.add(&mut tasks[at], task, 0, COUNT, value, did, more);
            value = add.on(value);
        }
        for &at in back {
            notes.back(&mut tasks[at], 0, |_| {}, |_, now| value = now);
        }
        value
    }

    #[test]
    fn a_sum_that_is_too_large_stops_at_the_end() {
        let (end, more) = (i64::MAX.cast_unsigned(), [More::Int(-5), More::Int(5)]);
        assert_eq!(without(end - 1, &more, &[0]), end);
        // Nothing of that stays.
        assert_eq!(without(end - 1, &more, &[0, 1]), end - 1);
    }

    #[test]
    fn a_decimal_is_as_it_was() {
        let (tenth, more) = (0.1_f64, [More::Num(0.2), More::Num(0.3)]);
        assert_ne!(tenth + 0.2 - 0.2, tenth);
        assert_eq!(without(tenth.to_bits(), &more, &[1, 0]), tenth.to_bits());
        let other = (tenth + 0.3).to_bits();
        assert_eq!(without(tenth.to_bits(), &more, &[0]), other);
    }

    /// One waits, and a thousand others come and go.
    #[test]
    fn many_that_ended_are_one_note() {
        let mut notes = Notes::new();
        let mut waits = Last::NONE;
        let (did, more) = parts(Some(More::Int(1)));
        notes.add(&mut waits, 1, 0, COUNT, 10, did, more);
        for n in 0..1000 {
            let mut last = Last::NONE;
            notes.add(&mut last, 2 + n, 0, COUNT, 11 + n, did, more);
            notes.settle(last);
        }
        assert_eq!(notes.all.len(), 3);
        let mut value = 0;
        notes.back(&mut waits, 0, |_| {}, |_, now| value = now);
        assert_eq!(value, 1010);
        assert!(notes.newest.is_empty());
    }
}
