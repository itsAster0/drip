//! What each cell held before a task changed it. A cell holds what the newest write left that wasn't taken back.
//!
//! A note is in two lists: those of its cell, and those of its task. So a task that ends touches only its own notes and
//! older ones for the same cells, however many others there are.

use super::Cell;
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
}

pub struct Notes {
    all: Vec<Note>,
    /// The first free place in `all`. Each one names the next in `before`.
    free: u32,
    newest: HashMap<Cell, u32, BuildHasherDefault<Quick>>,
}

impl Notes {
    pub fn new() -> Self {
        Notes {
            all: Vec::new(),
            free: NONE,
            newest: HashMap::default(),
        }
    }

    /// The task is about to change this cell, which holds `old`.
    pub fn add(&mut self, last: &mut Last, task: u64, part: u32, cell: Cell, old: u64) {
        let at = if self.free == NONE {
            self.all.len() as u32
        } else {
            self.free
        };
        let older = match self.newest.entry(cell) {
            Entry::Occupied(mut newest) => {
                let note = &self.all[*newest.get() as usize];
                if note.task == task && note.part == part {
                    return;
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
    }

    /// Takes back what the task changed from this part on.
    pub fn back(&mut self, last: &mut Last, part: u32, mut set: impl FnMut(Cell, u64)) {
        while last.0 != NONE {
            let at = last.0;
            let note = self.all[at as usize];
            if note.part < part {
                break;
            }
            if !note.gone {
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
        if let Some(newest) = self.newest.remove(&cell) {
            self.drop_from(newest);
        }
    }

    /// Cells and old values, for cleanup. It may change the rows in them.
    pub fn each(&mut self, mut each: impl FnMut(&mut Cell, &mut u64)) {
        if self.newest.is_empty() {
            return;
        }
        self.newest.clear();
        for (at, note) in self.all.iter_mut().enumerate().filter(|(_, n)| !n.gone) {
            each(&mut note.cell, &mut note.old);
            if note.newer == NONE {
                self.newest.insert(note.cell, at as u32);
            }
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
            self.newest.insert(note.cell, note.older);
        } else {
            self.newest.remove(&note.cell);
        }
    }

    fn release(&mut self, at: u32) {
        let note = &mut self.all[at as usize];
        note.gone = true;
        note.before = self.free;
        self.free = at;
    }
}

impl Hash for Cell {
    fn hash<H: Hasher>(&self, to: &mut H) {
        match *self {
            Cell::State { scope, name } => to.write_u64(!(scope ^ u64::from(name) << 32)),
            Cell::Field { column, row } => {
                to.write_u64(u64::from(column) << 32 | u64::from(row));
            }
        }
    }
}

/// Every change of a field looks here, and the numbers come from the engine. So it's quick, not safe against keys that
/// somebody chose to be slow.
#[derive(Default)]
struct Quick(u64);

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
