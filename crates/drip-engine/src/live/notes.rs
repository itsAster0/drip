//! What each cell held before a task changed it. A cell holds what the newest write left that wasn't taken back.
//!
//! A note is in two lists: those of its cell, and those of its task. So a task that ends touches only its own notes and
//! older ones for the same cells, however many others there are.

use drip_code::border::Cell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasherDefault, Hash, Hasher};

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Note {
    part: u32,
    /// Nothing goes back to it any more. It only stands here until its task ends, or until its place is used again.
    gone: bool,
    task: u64,
    cell: Cell,
    old: u64,
    /// The next ones for the same cell.
    older: u32,
    newer: u32,
    /// The one that the same task made before.
    before: u32,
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

    /// The task is about to change this cell, which holds `old`. Says whether that is the first time in this part.
    pub fn add(&mut self, last: &mut Last, task: u64, part: u32, cell: Cell, old: u64) -> bool {
        let at = if self.free == NONE {
            self.all.len() as u32
        } else {
            self.free
        };
        let older = match self.newest.entry(Key(cell)) {
            Entry::Occupied(mut newest) => {
                let note = &self.all[*newest.get() as usize];
                if note.task == task && note.part == part {
                    return false;
                }
                newest.insert(at)
            }
            Entry::Vacant(place) => {
                place.insert(at);
                NONE
            }
        };
        if older != NONE {
            self.all[older as usize].newer = at;
        }
        let note = Note {
            part,
            gone: false,
            task,
            cell,
            old,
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

    /// Whether the task changed something in this part, which is its newest.
    pub fn has(&self, last: Last, part: u32) -> bool {
        !last.is_none() && self.all[last.0 as usize].part == part
    }

    /// Takes back what the task changed from this part on. `took` hears the part of each note, and `set` puts a value back.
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
                if note.newer == NONE {
                    set(note.cell, note.old);
                } else {
                    self.all[note.newer as usize].old = note.old;
                }
                self.unlink(at);
            }
            self.release(at);
            last.0 = note.before;
        }
    }

    /// The task's changes are final. Older notes for the same cells go too, because nothing can go back below them.
    pub fn settle(&mut self, last: Last) {
        let mut at = last.0;
        while at != NONE {
            let note = self.all[at as usize];
            if !note.gone {
                self.drop_from(note.older);
                self.all[at as usize].older = NONE;
                self.unlink(at);
            }
            self.release(at);
            at = note.before;
        }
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
        if let Some(newest) = self.newest.remove(&Key(cell)) {
            self.drop_from(newest);
        }
    }

    /// Each note that something can still go back to.
    pub fn each(&self, each: &mut dyn FnMut(Cell, u64)) {
        for note in self.all.iter().filter(|n| !n.gone) {
            each(note.cell, note.old);
        }
    }

    /// This note and the older ones for its cell. Their tasks still have them in their lists.
    fn drop_from(&mut self, mut at: u32) {
        while at != NONE {
            let note = &mut self.all[at as usize];
            note.gone = true;
            at = note.older;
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
            self.newest.insert(Key(note.cell), note.older);
        } else {
            self.newest.remove(&Key(note.cell));
        }
    }

    fn release(&mut self, at: u32) {
        let note = &mut self.all[at as usize];
        note.gone = true;
        note.before = self.free;
        self.free = at;
    }
}

#[derive(PartialEq, Eq)]
struct Key(Cell);

impl Hash for Key {
    fn hash<H: Hasher>(&self, to: &mut H) {
        match self.0 {
            Cell::State { scope, value } => to.write_u64(!(scope ^ u64::from(value) << 32)),
            Cell::Field { column, row } => {
                to.write_u64(u64::from(column) << 32 | u64::from(row));
            }
        }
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
