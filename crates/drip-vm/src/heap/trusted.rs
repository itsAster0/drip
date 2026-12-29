//! What only the heap as a whole can promise. All `unsafe` code of the heap is here.

use super::{Heap, place};
use crate::space::Space;

// SAFETY: the only parts that can't go to another thread by themselves are the `Rc`s of the two spaces and the blocks that they
// made. They all belong to this one heap, and the rest of the crate only reads and changes what is in a block, so they go together.
unsafe impl Send for Heap {}

impl Heap {
    pub fn str(&self, text: u64) -> &str {
        let text = &self.texts[place(text)];
        debug_assert!(str::from_utf8(text).is_ok(), "half a character");
        // SAFETY: a text holds whole Unicode characters, as `Op::LenT` counts them: those of the module and of
        // a plugin are a `String`, those of an answer that comes packed were looked at in `pack`, and every new one is made of
        // others that are joined, or cut between two characters, or is written by Rust. Every test looks that it's so.
        unsafe { str::from_utf8_unchecked(text) }
    }

    /// Empties all places of the event, and starts its arena again. Nothing may lead to these places any more.
    pub(super) fn end_event(&mut self) {
        let (marks, budget) = (&mut self.marks, &mut self.budget);
        for text in &mut self.texts[marks.texts.end()] {
            budget.free(text);
        }
        for list in &mut self.lists[marks.lists.end()] {
            budget.free(&mut list.items);
        }
        for map in &mut self.maps[marks.maps.end()] {
            budget.free(&mut map.keys);
            budget.free(&mut map.values);
            budget.free(&mut map.index);
        }
        if let Space::Event(arena) = &*budget.event {
            // SAFETY: only places of the event have blocks from here, and all of those were just emptied.
            unsafe { arena.clear() };
        }
        budget.full = false;
    }
}
