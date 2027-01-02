//! Everything that a register can point to. A value is the number of its place in a table, never an address.
//! Place 0 of each table is the empty text, list or map, or the zero row, and never changes.
//!
//! The next places of the texts, lists and maps are for what an event makes. Its blocks are in the arena, and all of it
//! is gone when the event ends. The places after those last until cleanup. Records always last. Two rules hold:
//! - Nothing that lasts holds something of the event. [`Heap::store`] copies it out first.
//! - Only registers, and what the event made, lead to something of the event. So when the arena is full, moving what
//!   the registers lead to is enough, and the arena can start again.
//!
//! Cleanup marks what is still used and frees the rest, in pieces between which the script goes on:
//! - It starts from what the app keeps, and reads what it found until nothing new turns up.
//! - Meanwhile [`Heap::store`] marks what is put into something that lasts, and what is made is marked from the start. So
//!   something already read never leads to something that wasn't found.
//! - Nothing keeps track of registers and of what the app keeps. Once there is nothing left to read, it looks at all of
//!   them at once. If that finds something new, it goes on reading. Else nothing that isn't marked can be reached any more.
//! - Then it frees that, also in pieces.

mod order;
#[cfg(test)]
mod tests;
#[allow(unsafe_code)]
mod trusted;

use crate::Arena;
use crate::bytes::{byte_of, count_chars, find};
use crate::load::Do;
use crate::many::{LEAST, Scratch};
use crate::place;
use crate::space::{Block, Pool, Space, block_size};
use crate::workers::Shared;
use drip_code::border::Cell;
use drip_code::fits;
use drip_code::{Bug, Type};
use std::alloc::Allocator;
use std::hash::{BuildHasher, RandomState};
use std::io::Write;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub use order::{of_int, of_num};

pub use drip_code::pack::SOME_ZERO;

/// What a value points to. The same for `T` and `Opt(T)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Plain,
    Text,
    List,
    Map,
    Row(u16),
    /// See [`func_value`].
    Func,
}

pub const ROW: u8 = 1;
// An event can make those that follow. They can't go into something that lasts as they are.
pub const LIST: u8 = 2;
pub const MAP: u8 = 3;
const TEXT: u8 = 4;

impl Kind {
    /// What an instruction has to know about a value: 0 when it points to nothing.
    pub fn code(self) -> u8 {
        match self {
            Kind::Plain => 0,
            // It leads to a row, or to nothing.
            Kind::Row(_) | Kind::Func => ROW,
            Kind::List => LIST,
            Kind::Map => MAP,
            Kind::Text => TEXT,
        }
    }
}

/// A function that is a value: its case, by a number that it has in every version, and the row with what it takes along. That is 0 when it
/// takes nothing. All fits in 64 bits on every phone, because a row has 32. No function is 0, so the case counts from 1 in here.
pub fn func_value(case: usize, row: u64) -> u64 {
    (case as u64 + 1) << 32 | row
}

/// The case and the row again. Of `SOME_ZERO` it's a case that nothing has.
#[inline]
pub fn func_parts(value: u64) -> Option<(usize, u64)> {
    let case = (value >> 32).checked_sub(1)?;
    Some((fits!(case, usize), value & u64::from(u32::MAX)))
}

/// Who owns a list or map. Only `Reg` (one register) or `Cell(cell)` (one state or record field,
/// when nobody wants the old value back) may change it in place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Reg,
    Cell(Cell),
    Shared,
}

pub struct List {
    pub items: Block<u64>,
    ty: u16,
    /// Of the items.
    kind: Kind,
    /// `Kind::code` of the items. The interpreter looks at it and `owner` before each store.
    pub code: u8,
    /// Who owns this list. Everything inside a list, map or record is marked `Shared` when it's
    /// put there, so taking it out or copying what is around it needs no mark.
    pub owner: Owner,
}

pub struct Map {
    pub keys: Block<u64>,
    pub values: Block<u64>,
    /// Empty while there are few keys. Else a hash table with places in `keys` plus 1, 0 where nothing ever was, and
    /// `GONE`. At most half of it is used.
    index: Block<u32>,
    /// Places in `index` that aren't 0.
    used: usize,
    ty: u16,
    key_kind: Kind,
    /// Of the values.
    kind: Kind,
    pub owner: Owner,
}

const GONE: u32 = u32::MAX;
/// A map with more keys than this has an index.
const FEW: usize = 8;

pub struct Table {
    /// The first column of this record in `Heap::columns`.
    pub first: usize,
    pub width: usize,
    /// The fields that point to memory.
    refs: Vec<(usize, Kind)>,
}

/// Calls the function it's given with each value that something besides the running task keeps. All of these last, and cleanup doesn't change them.
pub type Kept<'a> = &'a dyn Fn(&mut dyn FnMut(Kind, u64));

/// The values that something uses right now. Cleanup starts from these and what is kept, and frees all that neither leads to. So
/// something that is missing here ends what `go` relies on.
pub trait Roots {
    /// Goes through all of them, until there is an error. What moves gets its new number right there.
    fn each(&mut self, root: impl FnMut(Kind, &mut u64) -> Result<(), Bug>) -> Result<(), Bug>;
}

/// Some values with their kinds.
pub struct Values<'a, K>(pub K, pub &'a mut [u64]);

impl<K: Iterator<Item = Kind> + Clone> Roots for Values<'_, K> {
    fn each(&mut self, mut root: impl FnMut(Kind, &mut u64) -> Result<(), Bug>) -> Result<(), Bug> {
        let mut both = self.0.clone().zip(&mut *self.1);
        both.try_for_each(|(kind, value)| root(kind, value))
    }
}

/// Nothing runs.
pub fn no_roots() -> Values<'static, std::iter::Empty<Kind>> {
    Values(std::iter::empty(), &mut [])
}

pub struct Heap {
    /// A bounded worker can fail the call and discard the heap if an input does not fit.
    pub(crate) bounded: bool,
    pub texts: Vec<Block<u8>>,
    pub lists: Vec<List>,
    pub maps: Vec<Map>,
    /// One for each field of each record.
    pub columns: Vec<Vec<u64>>,
    /// The kind of each column.
    fields: Vec<Kind>,
    /// The type of each column, and its record.
    pub field_types: Vec<u16>,
    pub record_of: Vec<u16>,
    pub tables: Vec<Table>,
    /// The types of all versions, each only once.
    pub types: Vec<Type>,
    pub kinds: Vec<Kind>,
    /// The cases of each type of functions.
    pub cases: Vec<Range<u32>>,
    /// Stands for the running task since its last pause. Records made in it need no notes. No task has 0.
    pub epoch: u32,
    marks: Marks,
    pub phase: Phase,
    /// Items that this run may still copy because a list or map is shared.
    pub copies: u64,
    /// So many rows of a loop go one by one before it tries many at a time.
    pub wait: usize,
    /// How many rows there have to be for that.
    pub least: usize,
    pub many: Option<Box<Scratch>>,
    budget: Budget,
    hasher: RandomState,
    /// Bytes that were there from the start.
    #[cfg(test)]
    fixed: usize,
}

/// Counts the bytes that last, and gives out blocks.
struct Budget {
    held: usize,
    limit: usize,
    /// What of both is for the texts of modules.
    modules: usize,
    /// Clean up, or do the next piece of it, once this much is held.
    next: usize,
    /// Cleanup should have ended by the time that this much is held.
    goal: usize,
    /// While it runs: how many bytes are made between two pieces, and the work of one.
    step: usize,
    piece: usize,
    /// Do a piece with this much work at every chance.
    always: Option<usize>,
    /// What was still in use after a cleanup that nothing interrupted, or 0 if the last one was in pieces.
    in_use: usize,
    /// A scope closed while cleanup was running, so another cycle begins right after this one.
    again: bool,
    event: Rc<Space>,
    lasts: Rc<Space>,
    /// The arena or the places for an event ran out. What didn't fit was made to last.
    full: bool,
    /// What all workers may hold together. Only a worker has it.
    shared: Option<Arc<Shared>>,
}

impl Drop for Budget {
    fn drop(&mut self) {
        self.gives(self.held);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Idle,
    /// Finding what is used.
    Mark,
    /// Freeing the rest, in this table: texts, lists, maps, and then the records.
    Sweep(usize),
}

/// Cleaning up less memory than this isn't worth it.
const PAUSE: usize = 256 * 1024;

impl Budget {
    fn left(&self) -> usize {
        let own = self.limit.saturating_sub(self.held);
        match &self.shared {
            // Not for `Heap::unlimited`.
            Some(shared) if self.limit != usize::MAX => own.min(shared.left()),
            _ => own,
        }
    }

    fn is_over(&self) -> bool {
        self.held > self.limit || self.shared.as_ref().is_some_and(|it| it.is_over())
    }

    fn takes(&mut self, bytes: usize) {
        self.held += bytes;
        if let Some(shared) = &self.shared {
            shared.add(bytes);
        }
    }

    fn gives(&mut self, bytes: usize) {
        self.held -= bytes;
        if let Some(shared) = &self.shared {
            shared.give(bytes);
        }
    }

    /// Makes room for `more` items in a table, or in a block that lasts. It takes all that the block really has.
    fn fit<T, A: Allocator>(&mut self, list: &mut Vec<T, A>, more: usize) -> Result<(), Bug> {
        let before = list.capacity();
        let needed = list.len().saturating_add(more);
        if needed <= before {
            return Ok(());
        }
        let size = block_size(needed.saturating_mul(size_of::<T>()));
        let old = block_size(before * size_of::<T>());
        if size - old > self.left() {
            return Err(Bug::Memory);
        }
        list.try_reserve_exact(size / size_of::<T>() - list.len())
            .map_err(|_| Bug::Memory)?;
        self.takes(block_size(list.capacity() * size_of::<T>()) - old);
        Ok(())
    }

    /// Makes room for one more item, and for later ones too. Close to the limit it takes half of what is left, so
    /// that it neither fails early nor copies the list for each new item.
    fn grow<T, A: Allocator>(&mut self, list: &mut Vec<T, A>) -> Result<(), Bug> {
        self.grow_by(list, 1, list.len())
    }

    /// Makes room for `least` more items when there is none, and then for `more` of them if there is enough memory.
    fn grow_by<T, A: Allocator>(
        &mut self,
        list: &mut Vec<T, A>,
        least: usize,
        more: usize,
    ) -> Result<(), Bug> {
        if list.capacity() - list.len() >= least {
            return Ok(());
        }
        let half = self.left() / size_of::<T>() / 2;
        self.fit(list, more.max(4).min(half).max(least))
    }

    /// The same for a block that may be in the arena. When that is full, the block moves to where it lasts.
    fn grow_block<T: Copy>(&mut self, list: &mut Block<T>, least: usize) -> Result<(), Bug> {
        if list.capacity() - list.len() >= least {
            return Ok(());
        }
        if matches!(**list.allocator(), Space::Event(_)) {
            if list.try_reserve_exact(list.len().max(4).max(least)).is_ok() {
                return Ok(());
            }
            self.full = true;
            let mut moved = Vec::new_in(self.lasts.clone());
            self.fit(&mut moved, list.len() + least)?;
            moved.extend_from_slice(list);
            *list = moved;
        }
        self.grow_by(list, least, list.len())
    }

    /// An empty block with room for `len` items. In the arena if it's for the event and still fits.
    fn block<T>(&mut self, event: bool, len: usize) -> Result<Block<T>, Bug> {
        if event {
            let mut block = Vec::new_in(self.event.clone());
            if block.try_reserve_exact(len).is_ok() {
                return Ok(block);
            }
            self.full = true;
        }
        let mut block = Vec::new_in(self.lasts.clone());
        self.fit(&mut block, len)?;
        Ok(block)
    }

    /// Gives back a block and leaves an empty one.
    fn free<T>(&mut self, block: &mut Block<T>) {
        if matches!(**block.allocator(), Space::Lasts(_)) {
            self.gives(block_size(block.capacity() * size_of::<T>()));
        }
        *block = Vec::new_in(self.lasts.clone());
    }

    /// Gives memory back when a large table is mostly empty. A small one would only grow again until the next cleanup, so it
    /// stays as it is unless little memory is left. Over the limit no run would start any more, so then only what is used stays.
    fn cut<T>(&mut self, table: &mut Vec<T>) {
        let len = table.len();
        let before = table.capacity() * size_of::<T>();
        let small = if before > self.left() { 0 } else { PAUSE };
        if self.is_over() {
            table.shrink_to(len);
        } else if before > small && table.capacity() / 4 > len {
            table.shrink_to((len * 2).max(small / size_of::<T>()));
        }
        self.gives(block_size(before) - block_size(table.capacity() * size_of::<T>()));
    }

    /// Cleanup ended.
    fn plan_next(&mut self) {
        let pause = self.held.max(PAUSE).min(self.left() / 2);
        // With little left, cleaning up all the time would cost more than it finds.
        self.next = self.held.saturating_add(pause.max(self.held / 16));
        self.at_every_chance();
    }

    /// Cleanup starts. Reading 8 bytes is a unit of work, so all of it is hardly ever more than `held / 8`. The pieces are
    /// large enough to do that while a quarter more is made.
    fn plan_pieces(&mut self) {
        let room = (self.held / 4).max(PAUSE / 4).min(self.left() / 2);
        self.goal = self.held + room;
        self.step = (room / 16).min(16 * 1024);
        self.piece = (self.held / 8 / (room / self.step.max(1)).max(1)).max(1024);
    }

    /// The work of the next piece. More when the script makes things faster than was planned, and soon all of it.
    fn work(&self) -> usize {
        let late = self.held.saturating_sub(self.goal) / self.step.max(1);
        let shift = late.min(usize::BITS as usize - 1);
        let work = self.piece.saturating_mul(1usize << shift);
        self.always.unwrap_or(work)
    }

    /// Cleanup goes on after a while.
    fn plan_piece(&mut self) {
        self.next = self.held + self.step;
        self.at_every_chance();
    }

    fn at_every_chance(&mut self) {
        if self.always.is_some() {
            self.next = 0;
        }
    }
}

/// 64 places of a table, with one bit for each. A place that was found and not yet read holds something that cleanup
/// still has to look at.
#[derive(Clone, Copy, Default)]
struct Word {
    used: u64,
    found: u64,
    read: u64,
    /// The next word with something to read.
    next: u32,
    /// Which records were made in this epoch.
    epoch: u32,
    fresh: u64,
}

/// The places of the bits that are set.
fn bits(mut word: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let bit = word.trailing_zeros();
        word &= word.wrapping_sub(1);
        (bit < 64).then_some(bit as usize)
    })
}

/// The same from the last to the first.
fn bits_back(mut word: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let bit = word.checked_ilog2()?;
        word &= !(1 << bit);
        Some(bit as usize)
    })
}

/// Which places of a table are in use, and which of them cleanup found.
///
/// The words with something to read form a queue, so this needs no memory of its own and no recursion. A word is in it
/// once at most, and by its turn it often has more places to read. So those that lie together are read together.
struct Places {
    /// For the places from `first`.
    words: Vec<Word>,
    /// How many places there are from `first`, used or free.
    len: usize,
    head: u32,
    tail: u32,
    /// Whether anything in this table can lead to something else.
    leads: bool,
    /// What is found goes into the queue: it leads to something, and cleanup is marking.
    reads: bool,
    /// Cleanup still has to free what it didn't find in the words before this one, so what is made there has to be marked.
    /// All of them while it's marking, and none when there is no cleanup.
    unswept: usize,
    /// Where each thing of the event was copied to, or 0. For the places from `start` to `first`.
    copied: Vec<u32>,
    /// The places before this one stay for ever.
    start: usize,
    /// How many of the places from `start` to `first` the event took so far.
    taken: usize,
    /// The first place that lasts.
    first: usize,
    free: usize,
    /// No word before this one has a free place.
    from: usize,
}

/// The end of the queue.
const NONE: u32 = u32::MAX;

impl Places {
    fn new(start: usize, event: usize, leads: bool) -> Self {
        Self {
            words: Vec::new(),
            len: 0,
            head: NONE,
            tail: NONE,
            leads,
            reads: false,
            unswept: 0,
            copied: vec![0; event],
            start,
            taken: 0,
            first: start + event,
            free: 0,
            from: 0,
        }
    }

    /// Whether the event made this. `SOME_ZERO` and 0 are neither.
    fn is_event(&self, value: u64) -> bool {
        usize::try_from(value).is_ok_and(|at| at.wrapping_sub(self.start) < self.first - self.start)
    }

    fn has_room(&self) -> bool {
        self.taken < self.first - self.start
    }

    /// The next place for the event, when `has_room`.
    fn take(&mut self) -> usize {
        self.taken += 1;
        self.start + self.taken - 1
    }

    /// The event ends.
    fn end(&mut self) -> std::ops::Range<usize> {
        let taken = std::mem::take(&mut self.taken);
        self.copied[..taken].fill(0);
        self.start..self.start + taken
    }

    fn reuse(&mut self) -> Option<usize> {
        if self.free == 0 {
            return None;
        }
        while self.words[self.from].used == u64::MAX {
            self.from += 1;
        }
        self.free -= 1;
        // The last word may have bits without a place. But the first free one has a place, because there is one.
        let bit = self.words[self.from].used.trailing_ones() as usize;
        self.words[self.from].used |= 1 << bit;
        let place = self.first + self.from * 64 + bit;
        self.made(self.from, place);
        Some(place)
    }

    /// Marks bits in `start..end` as used (epoch 0) and protects them from any active GC cycle.
    fn mark_used(&mut self, start: usize, end: usize) {
        let mut at = start;
        while at < end {
            let w = at / 64;
            let bit = at % 64;
            let take = (64 - bit).min(end - at);
            let mask = if take == 64 {
                u64::MAX
            } else {
                ((1u64 << take) - 1) << bit
            };
            let word = &mut self.words[w];
            word.used |= mask;
            word.fresh &= !mask;
            if w < self.unswept {
                let waits = word.found != word.read;
                word.found |= mask;
                if self.reads && !waits && word.found != word.read {
                    word.next = NONE;
                    let idx = fits!(w, u32);
                    if self.head == NONE {
                        self.head = idx;
                    } else {
                        self.words[self.tail as usize].next = idx;
                    }
                    self.tail = idx;
                }
            }
            at += take;
        }
    }

    /// Finds a contiguous run of `count` free places starting at the first free slot, without mutating.
    fn find_contiguous_free(&mut self, count: usize) -> Option<usize> {
        if count == 0 || self.free < count {
            return None;
        }
        while self.from < self.words.len() && self.words[self.from].used == u64::MAX {
            self.from += 1;
        }
        let w0 = self.from;
        let word0 = *self.words.get(w0)?;
        let b0 = word0.used.trailing_ones() as usize;
        let start = w0 * 64 + b0;
        let end = start.checked_add(count)?;
        if end > self.len {
            return None;
        }
        let mut at = start;
        while at < end {
            let w = at / 64;
            let bit = at % 64;
            let take = (64 - bit).min(end - at);
            let mask = if take == 64 {
                u64::MAX
            } else {
                ((1u64 << take) - 1) << bit
            };
            if self.words[w].used & mask != 0 {
                return None;
            }
            at += take;
        }
        Some(start)
    }

    /// Claims `count` contiguous free places previously verified by [`Self::find_contiguous_free`].
    fn claim_contiguous(&mut self, start: usize, count: usize) -> usize {
        self.mark_used(start, start + count);
        self.free -= count;
        self.first + start
    }

    /// Reserves `count` new contiguous places at the end of the table (used when `self.free == 0`).
    /// Marks every new place as used, clears `fresh` (epoch 0), and protects them from any active GC cycle.
    fn add_many(&mut self, count: usize, budget: &mut Budget) -> Result<usize, Bug> {
        if count == 0 {
            return Ok(self.first + self.len);
        }
        let end = self
            .first
            .checked_add(self.len)
            .and_then(|it| it.checked_add(count))
            .filter(|&end| end <= u32::MAX as usize)
            .ok_or(Bug::Memory)?;
        let _ = end;
        let start = self.len;
        let new_len = start + count;
        let need_words = new_len.div_ceil(64);
        if need_words > self.words.len() {
            let more = need_words - self.words.len();
            budget.fit(&mut self.words, more)?;
            self.words.resize(need_words, Word::default());
        }
        self.mark_used(start, new_len);
        self.len = new_len;
        Ok(self.first + start)
    }

    fn add(&mut self, budget: &mut Budget) -> Result<(), Bug> {
        // `copied` and the index of a map hold places in 32 bits.
        if self.first + self.len >= u32::MAX as usize {
            return Err(Bug::Memory);
        }
        let (word, bit) = (self.len / 64, self.len % 64);
        if word == self.words.len() {
            budget.grow(&mut self.words)?;
            self.words.push(Word::default());
        }
        self.words[word].used |= 1 << bit;
        self.len += 1;
        self.made(word, self.first + self.len - 1);
        Ok(())
    }

    #[inline]
    fn made(&mut self, word: usize, place: usize) {
        if word < self.unswept {
            self.find(place as u64);
        }
    }

    /// This record was made just now. In epoch 0 it belongs to no task, so what others know of their own stays.
    #[inline]
    fn made_in(&mut self, row: usize, epoch: u32) {
        let at = row - self.first;
        let word = &mut self.words[at / 64];
        if epoch == 0 {
            word.fresh &= !(1 << (at % 64));
            return;
        }
        if word.epoch != epoch {
            word.epoch = epoch;
            word.fresh = 0;
        }
        word.fresh |= 1 << (at % 64);
    }

    /// Whether `made_in` was called for this record in the same epoch. `row` isn't 0.
    #[inline]
    fn is_from(&self, row: u64, epoch: u32) -> bool {
        let at = place(row) - self.first;
        let word = &self.words[at / 64];
        word.epoch == epoch && word.fresh >> (at % 64) & 1 == 1
    }

    /// Whether this place is in use. While `sweeping`, those that cleanup is about to free aren't any more.
    fn has(&self, value: u64, sweeping: bool) -> bool {
        let Ok(at) = usize::try_from(value) else {
            return false;
        };
        if at < self.first {
            return at < self.start + self.taken;
        }
        let at = at - self.first;
        let Some(word) = self.words.get(at / 64) else {
            return false;
        };
        let goes = if sweeping && at / 64 < self.unswept {
            !word.found
        } else {
            0
        };
        (word.used & !goes) >> (at % 64) & 1 == 1
    }

    /// Cleanup found this value. It does nothing for one of the event, 0 and `SOME_ZERO`.
    #[inline]
    fn find(&mut self, value: u64) {
        let Ok(at) = usize::try_from(value) else {
            return;
        };
        let at = at.wrapping_sub(self.first);
        if at >= self.len {
            return;
        }
        let word = &mut self.words[at / 64];
        let bit = 1 << (at % 64);
        if word.found & bit != 0 {
            return;
        }
        let waits = word.found != word.read;
        word.found |= bit;
        if self.reads && !waits {
            word.next = NONE;
            let at = fits!(at / 64, u32);
            if self.head == NONE {
                self.head = at;
            } else {
                self.words[self.tail as usize].next = at;
            }
            self.tail = at;
        }
    }

    /// The next word with something to read: its first place, and which ones to read.
    fn next_word(&mut self) -> Option<(usize, u64)> {
        let at = self.head as usize;
        // `NONE` is outside of every table.
        let word = self.words.get_mut(at)?;
        self.head = word.next;
        let read = word.found & !word.read;
        word.read = word.found;
        Some((self.first + at * 64, read))
    }

    /// The next place to read.
    fn next(&mut self) -> Option<usize> {
        let at = self.head as usize;
        let word = self.words.get_mut(at)?;
        let bit = (word.found & !word.read).trailing_zeros();
        word.read |= 1 << bit;
        if word.read == word.found {
            self.head = word.next;
        }
        Some(self.first + at * 64 + bit as usize)
    }

    /// Goes on with the last word that isn't swept yet. Gives its first place, and which ones to free. Then the table can
    /// be cut to `first + len`: starting from the end, what isn't used there goes at once.
    fn sweep(&mut self) -> Option<(usize, u64)> {
        self.unswept = self.unswept.min(self.words.len());
        let at = self.unswept.checked_sub(1)?;
        self.unswept = at;
        let word = &mut self.words[at];
        let gone = word.used & !word.found;
        *word = Word {
            used: word.used & word.found,
            epoch: word.epoch,
            fresh: word.fresh,
            ..Word::default()
        };
        self.free += gone.count_ones() as usize;
        self.from = self.from.min(at);
        let used = word.used;
        if at + 1 == self.words.len() {
            if used == 0 {
                self.words.pop();
            }
            // Up to the last place in use, so that `Budget::cut` can give back the rest.
            let len = at * 64 + (64 - used.leading_zeros() as usize);
            self.free -= self.len - len;
            self.len = len;
        }
        Some((self.first + at * 64, gone))
    }
}

struct Marks {
    /// By the numbers of all cases: the record with what one takes along.
    takes: Vec<Option<u16>>,
    texts: Places,
    lists: Places,
    maps: Places,
    rows: Vec<Places>,
    /// The tables of records with something to read. Each is in here once at most, so it never grows.
    waiting: Vec<u16>,
    waits: Vec<bool>,
    /// Copies that last, and may still hold something of the event. Each thing of the event is copied once, and
    /// `copy_list` or `copy_map` can add one more. That is how much room it has, so it never grows.
    copies: Vec<(Kind, usize)>,
    /// A list or map that is partly read, and how many items from its start are left.
    rest: Option<(Kind, usize, usize)>,
}

impl Marks {
    /// Cleanup found these values, all of one kind.
    #[inline]
    fn find(&mut self, kind: Kind, values: impl Iterator<Item = u64>) {
        let places = match kind {
            Kind::Plain => return,
            Kind::Text => &mut self.texts,
            Kind::List => &mut self.lists,
            Kind::Map => &mut self.maps,
            Kind::Row(record) => &mut self.rows[usize::from(record)],
            Kind::Func => {
                for (case, row) in values.filter_map(func_parts) {
                    if let Some(&Some(record)) = self.takes.get(case) {
                        self.rows[usize::from(record)].find(row);
                        self.wait(record);
                    }
                }
                return;
            }
        };
        values.for_each(|value| places.find(value));
        if let Kind::Row(record) = kind {
            self.wait(record);
        }
    }

    /// Something in this table of records may have been found.
    #[inline]
    fn wait(&mut self, record: u16) {
        let at = usize::from(record);
        if self.rows[at].head != NONE && !std::mem::replace(&mut self.waits[at], true) {
            self.waiting.push(record);
        }
    }

    /// Whether all that was found is read.
    fn all_read(&self) -> bool {
        self.rest.is_none()
            && self.lists.head == NONE
            && self.maps.head == NONE
            && self.waiting.is_empty()
    }

    /// The texts, lists and maps, and then the records.
    fn tables(&mut self) -> impl Iterator<Item = &mut Places> {
        [&mut self.texts, &mut self.lists, &mut self.maps]
            .into_iter()
            .chain(&mut self.rows)
    }
}

/// Puts something in a free place that lasts, or in a new one.
fn new_place<T>(
    budget: &mut Budget,
    places: &mut Places,
    table: &mut Vec<T>,
    value: T,
) -> Result<usize, Bug> {
    if let Some(at) = places.reuse() {
        table[at] = value;
        return Ok(at);
    }
    if table.len() == table.capacity() {
        // The places before `first` are no reason to take more.
        budget.grow_by(table, 1, table.len() - places.first)?;
    }
    places.add(budget)?;
    table.push(value);
    Ok(table.len() - 1)
}

impl Heap {
    /// The event may take `event` bytes, and has places for things of about the size that is usual.
    pub fn new(limit: usize, event: usize, shared: Option<Arc<Shared>>) -> Self {
        let mut budget = Budget {
            held: 0,
            limit,
            modules: 0,
            next: 0,
            goal: 0,
            step: 0,
            piece: 0,
            always: None,
            in_use: 0,
            again: false,
            event: Rc::new(Space::Event(Arena::new(event))),
            lasts: Rc::new(Space::Lasts(Pool::new())),
            full: false,
            shared,
        };
        let marks = Marks {
            takes: Vec::new(),
            texts: Places::new(1, event / 512, false),
            lists: Places::new(1, event / 2048, true),
            maps: Places::new(1, event / 8192, true),
            rows: Vec::new(),
            waiting: Vec::new(),
            waits: Vec::new(),
            copies: Vec::with_capacity(event / 2048 + event / 8192 + 1),
            rest: None,
        };
        // Exactly as large as these, because nobody counts them. With more room than that, `Budget::cut` would give back what it never took.
        let mut texts = Vec::with_capacity(marks.texts.first);
        texts.resize_with(marks.texts.first, || Vec::new_in(budget.lasts.clone()));
        let mut lists = Vec::with_capacity(marks.lists.first);
        lists.resize_with(marks.lists.first, || List::new(&budget));
        lists[0].owner = Owner::Shared;
        let mut maps = Vec::with_capacity(marks.maps.first);
        maps.resize_with(marks.maps.first, || Map::new(&budget));
        maps[0].owner = Owner::Shared;
        budget.plan_next();
        let mut heap = Self {
            bounded: false,
            lists,
            maps,
            marks,
            texts,
            columns: Vec::new(),
            fields: Vec::new(),
            field_types: Vec::new(),
            record_of: Vec::new(),
            tables: Vec::new(),
            types: Vec::new(),
            kinds: Vec::new(),
            cases: Vec::new(),
            epoch: 0,
            phase: Phase::Idle,
            copies: 0,
            wait: 0,
            least: LEAST,
            many: None,
            budget,
            hasher: RandomState::new(),
            #[cfg(test)]
            fixed: 0,
        };
        heap.loaded();
        heap
    }

    /// A type that isn't there yet, by the numbers that types have here.
    pub fn add_type(&mut self, ty: Type) -> u16 {
        let at = u16::try_from(self.types.len()).expect("too many types since the app started");
        self.kinds.push(match ty {
            Type::Int | Type::Num | Type::Bool | Type::Scope(_) => Kind::Plain,
            Type::Text => Kind::Text,
            Type::List(_) => Kind::List,
            Type::Map(..) => Kind::Map,
            Type::Record(record) => Kind::Row(record),
            Type::Func(_) => Kind::Func,
            Type::Opt(value) => self.kinds[usize::from(value)],
        });
        self.types.push(ty);
        at
    }

    /// The next type of functions, with the record that each case takes along.
    pub fn add_values(&mut self, takes: impl Iterator<Item = Option<u16>>) {
        let all = &mut self.marks.takes;
        let first = fits!(all.len(), u32);
        all.extend(takes);
        // One less than the number that `SOME_ZERO` would have.
        let end = u32::try_from(all.len()).ok().filter(|&end| end < u32::MAX);
        let end = end.expect("too many functions since the app started");
        self.cases.push(first..end);
    }

    /// The record with what this case takes along.
    #[inline]
    pub fn takes(&self, case: usize) -> Option<u16> {
        self.marks.takes[case]
    }

    /// What a function that is a value takes along: the record and the row.
    pub fn taken(&self, value: u64) -> Option<(u16, usize)> {
        let (case, row) = func_parts(value)?;
        let record = self.marks.takes.get(case).copied().flatten()?;
        Some((record, place(row)))
    }

    /// The next record, with the types of its fields.
    pub fn add_record(&mut self, fields: &[u16]) {
        let kinds = fields.iter().map(|&ty| self.kinds[usize::from(ty)]);
        let table = Table {
            first: self.columns.len(),
            width: fields.len(),
            refs: (kinds.clone().enumerate())
                .filter(|(_, kind)| *kind != Kind::Plain)
                .collect(),
        };
        self.fields.extend(kinds);
        self.field_types.extend(fields);
        let record = fits!(self.tables.len(), u16);
        self.record_of.extend(fields.iter().map(|_| record));
        self.columns.extend(fields.iter().map(|_| vec![0]));
        let marks = &mut self.marks;
        let mut places = Places::new(1, 0, !table.refs.is_empty());
        // A cleanup that runs comes to this table too.
        if self.phase != Phase::Idle {
            places.unswept = usize::MAX;
            places.reads = places.leads && self.phase == Phase::Mark;
        }
        marks.rows.push(places);
        marks.waits.push(false);
        self.tables.push(table);
        // `Marks::wait` never makes it longer than this.
        marks
            .waiting
            .reserve(marks.waits.len() - marks.waiting.len());
    }

    /// The texts of a module, and how many bytes they take. They don't count for the limit, so it's higher until `unloaded`.
    pub fn module_texts(&mut self, texts: &[String]) -> (Vec<u64>, usize) {
        let before = self.budget.held;
        let places = self.unlimited(|heap| {
            let texts = texts.iter().map(|text| heap.text_from(text));
            texts.collect::<Result<_, _>>()
        });
        let bytes = self.budget.held - before;
        self.budget.limit = self.budget.limit.saturating_add(bytes);
        self.budget.modules += bytes;
        if self.phase == Phase::Idle {
            self.budget.plan_next();
        }
        (places.expect("no memory for a module"), bytes)
    }

    pub fn unloaded(&mut self, bytes: usize) {
        self.budget.limit -= bytes;
        self.budget.modules -= bytes;
    }

    /// What `load` added besides texts is nowhere counted.
    pub fn loaded(&mut self) {
        #[cfg(test)]
        {
            self.fixed = self.bytes() - self.budget.held;
        }
    }

    /// Does something that has to work also when more than the limit is held after it. The next run cleans up then.
    pub fn unlimited<T>(&mut self, what: impl FnOnce(&mut Self) -> T) -> T {
        let limit = std::mem::replace(&mut self.budget.limit, usize::MAX);
        let result = what(self);
        self.budget.limit = limit;
        result
    }

    pub fn is_over(&self) -> bool {
        self.budget.is_over()
    }

    /// The bytes that last.
    pub fn held(&self) -> usize {
        self.budget.held
    }

    pub fn used(&self) -> usize {
        self.budget.held.saturating_sub(self.budget.modules)
    }

    pub fn set_limit(&mut self, bytes: usize) {
        self.budget.limit = bytes.saturating_add(self.budget.modules);
    }

    /// The phone can go over its limit until the next cleanup. A bounded worker must stop here.
    pub(crate) fn incoming<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> T {
        if self.bounded {
            make(self)
        } else {
            self.unlimited(make)
        }
    }

    // From outside. All of these last

    pub fn text_from(&mut self, from: &str) -> Result<u64, Bug> {
        if from.is_empty() {
            return Ok(0);
        }
        let to = self.place_text(false)?;
        let mut text = self.budget.block(false, from.len())?;
        text.extend_from_slice(from.as_bytes());
        self.texts[to] = text;
        Ok(to as u64)
    }

    pub fn list_from(&mut self, ty: u16, items: &[u64]) -> Result<u64, Bug> {
        if items.is_empty() {
            return Ok(0);
        }
        let to = self.place_list(false)?;
        self.lists[to].items = self.budget.block(false, items.len())?;
        self.set_type(to, ty);
        for &item in items {
            let item = self.put_in(true, self.lists[to].kind, item)?;
            self.lists[to].items.push(item);
        }
        Ok(to as u64)
    }

    pub fn map_from(&mut self, ty: u16, items: &[(u64, u64)]) -> Result<u64, Bug> {
        if items.is_empty() {
            return Ok(0);
        }
        let empty = Map::new(&self.budget);
        let to = new_place(
            &mut self.budget,
            &mut self.marks.maps,
            &mut self.maps,
            empty,
        )?;
        self.set_map_type(to, ty);
        for &(key, value) in items {
            self.set_key(to as u64, key, value, ty)?;
        }
        Ok(to as u64)
    }

    /// Maps 1-based packed handles (`1..=count`) into heap handles.
    /// Contiguous when there were no free slots to reuse, saving a lookup table.
    /// Every packed text in `ends` must be non-empty (`ends[i] < ends[i + 1]`).
    pub(crate) fn alloc_texts(&mut self, texts: &[u8], ends: &[u32]) -> Result<HandleMap, Bug> {
        let count = ends.len().saturating_sub(1);
        if count == 0 {
            return Ok(HandleMap::Contiguous(0));
        }
        if self.marks.texts.free == 0 {
            self.budget.fit(&mut self.texts, count)?;
            let before = self.texts.len();
            for w in ends.windows(2) {
                let slice = &texts[w[0] as usize..w[1] as usize];
                let mut block = match self.budget.block(false, slice.len()) {
                    Ok(block) => block,
                    Err(bug) => {
                        for mut old in self.texts.drain(before..) {
                            self.budget.free(&mut old);
                        }
                        return Err(bug);
                    }
                };
                block.extend_from_slice(slice);
                self.texts.push(block);
            }
            let base = match self.marks.texts.add_many(count, &mut self.budget) {
                Ok(base) => base,
                Err(bug) => {
                    for mut old in self.texts.drain(before..) {
                        self.budget.free(&mut old);
                    }
                    return Err(bug);
                }
            };
            debug_assert_eq!(base, before);
            return Ok(HandleMap::Contiguous(base as u64));
        }
        if let Some(start) = self.marks.texts.find_contiguous_free(count) {
            let base = self.marks.texts.first + start;
            for (i, w) in ends.windows(2).enumerate() {
                let slice = &texts[w[0] as usize..w[1] as usize];
                let mut block = match self.budget.block(false, slice.len()) {
                    Ok(block) => block,
                    Err(bug) => {
                        for j in 0..i {
                            self.budget.free(&mut self.texts[base + j]);
                        }
                        return Err(bug);
                    }
                };
                block.extend_from_slice(slice);
                self.texts[base + i] = block;
            }
            let claimed = self.marks.texts.claim_contiguous(start, count);
            debug_assert_eq!(claimed, base);
            return Ok(HandleMap::Contiguous(base as u64));
        }
        let mut out = Vec::with_capacity(count);
        let need_new = count.saturating_sub(self.marks.texts.free);
        if need_new > 0 {
            self.budget.fit(&mut self.texts, need_new)?;
        }
        for w in ends.windows(2) {
            let slice = &texts[w[0] as usize..w[1] as usize];
            let to = self.place_text(false)?;
            let mut block = self.budget.block(false, slice.len())?;
            block.extend_from_slice(slice);
            self.texts[to] = block;
            out.push(to as u64);
        }
        Ok(HandleMap::Scatter(out))
    }

    /// Reserves `count` lasting rows for `record` (epoch 0) and returns where they live.
    /// When `HandleMap::Contiguous(base)` is returned, each column of `record` has room reserved
    /// for `count` more items so the caller can append whole columns directly; otherwise existing
    /// reused slots are already in place and any tail slots have been pushed as zeros.
    pub(crate) fn alloc_rows(&mut self, record: usize, count: usize) -> Result<HandleMap, Bug> {
        if count == 0 {
            return Ok(HandleMap::Contiguous(0));
        }
        let table = &self.tables[record];
        let (first, width) = (table.first, table.width);
        let places = &mut self.marks.rows[record];
        if places.free == 0 {
            for col in &mut self.columns[first..][..width] {
                self.budget.fit(col, count)?;
            }
            let base = places.add_many(count, &mut self.budget)?;
            return Ok(HandleMap::Contiguous(base as u64));
        }
        if let Some(start) = places.find_contiguous_free(count) {
            let base = places.claim_contiguous(start, count);
            return Ok(HandleMap::Contiguous(base as u64));
        }
        let mut out = Vec::with_capacity(count);
        let reuse = count.min(places.free);
        for _ in 0..reuse {
            let row = places.reuse().expect("free > 0");
            places.made_in(row, 0);
            out.push(row as u64);
        }
        let more = count - reuse;
        if more > 0 {
            for col in &mut self.columns[first..][..width] {
                self.budget.fit(col, more)?;
            }
            let base = places.add_many(more, &mut self.budget)?;
            for col in &mut self.columns[first..][..width] {
                col.resize(col.len() + more, 0);
            }
            for i in 0..more {
                out.push((base + i) as u64);
            }
        }
        Ok(HandleMap::Scatter(out))
    }

    /// Call after all columns of `record` have been filled following [`Heap::alloc_rows`].
    pub(crate) fn finish_rows(&mut self, record: usize) {
        self.marks.wait(fits!(record, u16));
    }

    /// Allocates a lasting list whose items are already lasting heap handles of the right type.
    pub(crate) fn alloc_list_raw(
        &mut self,
        ty: u16,
        items: &[u64],
        shared: bool,
    ) -> Result<u64, Bug> {
        if items.is_empty() {
            return Ok(0);
        }
        let to = self.place_list(false)?;
        let mut block = self.budget.block(false, items.len())?;
        block.extend_from_slice(items);
        self.lists[to].items = block;
        self.set_type(to, ty);
        self.lists[to].owner = if shared { Owner::Shared } else { Owner::Reg };
        Ok(to as u64)
    }

    /// Allocates a lasting map whose keys and values are already lasting, validated unique handles.
    pub(crate) fn alloc_map_raw(
        &mut self,
        ty: u16,
        keys: &[u64],
        values: &[u64],
        shared: bool,
    ) -> Result<u64, Bug> {
        if keys.is_empty() {
            return Ok(0);
        }
        let empty = Map::new(&self.budget);
        let to = new_place(
            &mut self.budget,
            &mut self.marks.maps,
            &mut self.maps,
            empty,
        )?;
        self.set_map_type(to, ty);
        let len = keys.len();
        let mut kblock = self.budget.block(false, len)?;
        kblock.extend_from_slice(keys);
        let mut vblock = self.budget.block(false, len)?;
        vblock.extend_from_slice(values);
        self.maps[to].keys = kblock;
        self.maps[to].values = vblock;
        self.maps[to].owner = if shared { Owner::Shared } else { Owner::Reg };
        if len > FEW {
            if len >= GONE as usize - 1 {
                return Err(Bug::Memory);
            }
            let size = (len * 4).next_power_of_two();
            let mut index = self.budget.block(false, size)?;
            index.resize(size, 0);
            self.maps[to].index = index;
            self.maps[to].used = 0;
            for entry in 0..len {
                self.index_key(to as u64, entry);
            }
        }
        Ok(to as u64)
    }

    /// Whether this is a value of the type, so that instructions can rely on it.
    pub fn has(&self, value: u64, ty: u16) -> bool {
        let at = || place(value);
        let has = |places: &Places| places.has(value, matches!(self.phase, Phase::Sweep(_)));
        match self.types[usize::from(ty)] {
            Type::Int | Type::Num => true,
            Type::Bool => value <= 1,
            // `World::has` knows the scopes.
            Type::Scope(_) => value == 0,
            Type::Text => has(&self.marks.texts),
            Type::List(_) => value == 0 || has(&self.marks.lists) && self.lists[at()].ty == ty,
            Type::Map(..) => value == 0 || has(&self.marks.maps) && self.maps[at()].ty == ty,
            Type::Record(record) => self.has_row(record.into(), value),
            Type::Func(of) => func_parts(value).map_or(value == 0, |(case, row)| {
                let known = self.cases[usize::from(of)].contains(&fits!(case, u32));
                known
                    && match self.takes(case) {
                        Some(record) => row != 0 && self.has_row(record.into(), row),
                        None => row == 0,
                    }
            }),
            Type::Opt(inner) => value == SOME_ZERO || self.has(value, inner),
        }
    }

    pub fn has_row(&self, record: usize, row: u64) -> bool {
        self.marks.rows[record].has(row, matches!(self.phase, Phase::Sweep(_)))
    }

    /// Marks a list or map that gets a second place. `code` is `Kind::code` of its type.
    #[inline]
    pub fn share(&mut self, code: u8, value: u64) {
        if code == LIST || code == MAP {
            self.mark_shared(code, value);
        }
    }

    /// Marks a list or map read from or overwritten in a record column.
    #[inline]
    pub fn share_field(&mut self, column: usize, value: u64) {
        self.share(self.fields[column].code(), value);
    }

    /// Whether this list or map belongs exclusively to `cell` (never place 0).
    #[inline]
    pub fn is_owned_by(&self, is_map: bool, handle: u64, cell: Cell) -> bool {
        if handle == 0 {
            return false;
        }
        if is_map {
            self.maps[place(handle)].owner == Owner::Cell(cell)
        } else {
            self.lists[place(handle)].owner == Owner::Cell(cell)
        }
    }

    fn mark_shared(&mut self, code: u8, value: u64) {
        let Ok(at) = usize::try_from(value) else {
            return;
        };
        // `SOME_ZERO` isn't in the table.
        match code {
            LIST => {
                if let Some(list) = self.lists.get_mut(at) {
                    list.owner = Owner::Shared;
                }
            }
            MAP => {
                if let Some(map) = self.maps.get_mut(at) {
                    map.owner = Owner::Shared;
                }
            }
            _ => {}
        }
    }

    // Copying out

    /// Whether cleanup has to know about records that are put into something that lasts. [`Heap::store`] tells it.
    #[inline]
    pub fn is_marking(&self) -> bool {
        self.phase == Phase::Mark
    }

    /// Gives what to put into something that lasts, instead of this value. Only for a record, `is_marking` can say that
    /// this isn't needed.
    #[inline(never)]
    pub fn store(&mut self, kind: Kind, mut value: u64) -> Result<u64, Bug> {
        self.mark_shared(kind.code(), value);
        let stored = self.copy_out(kind, value);
        if !self.marks.copies.is_empty() || stored.is_err() {
            let settled = self.settle();
            value = self.or_forget(stored.and_then(|value| settled.map(|()| value)))?;
        } else {
            value = stored?;
        }
        if self.is_marking() {
            self.marks.find(kind, std::iter::once(value));
        }
        Ok(value)
    }

    /// The same for a column.
    #[inline]
    pub fn store_field(&mut self, column: usize, value: u64) -> Result<u64, Bug> {
        self.store(self.fields[column], value)
    }

    /// The copy that lasts of something the event made. Each is copied only once, however often it's stored. What a new
    /// copy holds is still of the event until `settle`.
    fn copy_out(&mut self, kind: Kind, value: u64) -> Result<u64, Bug> {
        let places = match kind {
            Kind::Text => &self.marks.texts,
            Kind::List => &self.marks.lists,
            Kind::Map => &self.marks.maps,
            Kind::Plain | Kind::Row(_) | Kind::Func => return Ok(value),
        };
        if !places.is_event(value) {
            return Ok(value);
        }
        let from = place(value);
        let at = from - places.start;
        if places.copied[at] != 0 {
            return Ok(u64::from(places.copied[at]));
        }
        // The first one stays as it is for the rest of the event: it can't change, or `store` marked it as shared, or
        // the event's things are about to go.
        let to = match kind {
            Kind::Text => {
                let to = self.place_text(false)?;
                let mut text = self.budget.block(false, self.texts[from].len())?;
                text.extend_from_slice(&self.texts[from]);
                self.texts[to] = text;
                self.marks.texts.copied[at] = fits!(to, u32);
                to
            }
            Kind::List => {
                let to = self.list_like(from, false)?;
                self.lists[to].owner = self.lists[from].owner;
                self.marks.lists.copied[at] = fits!(to, u32);
                to
            }
            _ => {
                let to = self.map_like(from, false)?;
                self.maps[to].owner = self.maps[from].owner;
                self.marks.maps.copied[at] = fits!(to, u32);
                to
            }
        };
        Ok(to as u64)
    }

    /// Copies out what the new copies hold, until nothing that lasts holds something of the event.
    fn settle(&mut self) -> Result<(), Bug> {
        while let Some((kind, at)) = self.marks.copies.pop() {
            if kind == Kind::List {
                let kind = self.lists[at].kind;
                for n in 0..self.lists[at].items.len() {
                    self.lists[at].items[n] = self.copy_out(kind, self.lists[at].items[n])?;
                }
            } else {
                let (key, value) = (self.maps[at].key_kind, self.maps[at].kind);
                for n in 0..self.maps[at].keys.len() {
                    self.maps[at].keys[n] = self.copy_out(key, self.maps[at].keys[n])?;
                    self.maps[at].values[n] = self.copy_out(value, self.maps[at].values[n])?;
                }
            }
        }
        Ok(())
    }

    /// After a failure, copies that aren't settled must not be found again. Nothing leads to them.
    fn or_forget<T>(&mut self, result: Result<T, Bug>) -> Result<T, Bug> {
        if result.is_err() {
            let marks = &mut self.marks;
            marks.copies.clear();
            for places in [&mut marks.texts, &mut marks.lists, &mut marks.maps] {
                places.copied.fill(0);
            }
        }
        result
    }

    /// The kinds of the keys and values of a map. A list only has the second.
    fn item_kinds(&self, ty: u16) -> (Kind, Kind) {
        let kind = |ty: u16| self.kinds[usize::from(ty)];
        match self.types[usize::from(ty)] {
            Type::List(item) => (Kind::Plain, kind(item)),
            Type::Map(key, value) => (kind(key), kind(value)),
            _ => unreachable!("only lists and maps have items"),
        }
    }

    // Text

    /// A place for a new text. It holds an empty one.
    fn place_text(&mut self, event: bool) -> Result<usize, Bug> {
        if event {
            return Ok(self.marks.texts.take());
        }
        let empty = Vec::new_in(self.budget.lasts.clone());
        new_place(
            &mut self.budget,
            &mut self.marks.texts,
            &mut self.texts,
            empty,
        )
    }

    /// Whether the next thing is made for the event. If there is no place, it lasts.
    fn for_event(budget: &mut Budget, places: &Places) -> bool {
        let room = places.has_room();
        // Without any places there is nothing to start again.
        budget.full |= !room && places.first > places.start;
        room
    }

    /// A new text of this many bytes, which `write` puts there.
    fn new_text(
        &mut self,
        len: usize,
        write: impl FnOnce(&Self, &mut Block<u8>),
    ) -> Result<u64, Bug> {
        let event = Self::for_event(&mut self.budget, &self.marks.texts);
        let to = self.place_text(event)?;
        let mut text = self.budget.block(event, len)?;
        write(self, &mut text);
        self.texts[to] = text;
        Ok(to as u64)
    }

    #[inline(never)]
    pub fn join(&mut self, a: u64, b: u64) -> Result<u64, Bug> {
        let [left, right] = [a, b].map(|text| self.texts[place(text)].len());
        if left == 0 {
            return Ok(b);
        }
        if right == 0 {
            return Ok(a);
        }
        self.new_text(left + right, |heap, text| {
            text.extend_from_slice(&heap.texts[place(a)]);
            text.extend_from_slice(&heap.texts[place(b)]);
        })
    }

    /// The texts in a list, with `between` between each two of them.
    #[inline(never)]
    pub fn join_all(&mut self, list: u64, between: u64) -> Result<u64, Bug> {
        let items = &self.lists[place(list)].items;
        let [first, rest @ ..] = &items[..] else {
            return Ok(0);
        };
        if rest.is_empty() {
            return Ok(*first);
        }
        let len = |text: u64| self.texts[place(text)].len();
        let gaps = len(between).checked_mul(rest.len());
        let all = items
            .iter()
            .try_fold(0usize, |sum, &text| sum.checked_add(len(text)));
        let all = gaps.zip(all).and_then(|(gaps, all)| gaps.checked_add(all));
        match all.ok_or(Bug::Memory)? {
            0 => Ok(0),
            all => self.new_text(all, |heap, text| {
                for (at, &item) in heap.lists[place(list)].items.iter().enumerate() {
                    if at > 0 {
                        text.extend_from_slice(&heap.texts[place(between)]);
                    }
                    text.extend_from_slice(&heap.texts[place(item)]);
                }
            }),
        }
    }

    #[inline(never)]
    pub fn int_text(&mut self, value: i64) -> Result<u64, Bug> {
        self.written(format_args!("{value}"))
    }

    /// Rust writes a decimal just as `Op::NumT` wants it.
    #[inline(never)]
    pub fn num_text(&mut self, value: f64) -> Result<u64, Bug> {
        self.written(format_args!("{value}"))
    }

    fn written(&mut self, number: std::fmt::Arguments) -> Result<u64, Bug> {
        // The longest is the smallest number above zero with a sign: 327 characters.
        let mut digits = [0; 328];
        let mut rest = &mut digits[..];
        rest.write_fmt(number)
            .expect("there is room for every number");
        let len = 328 - rest.len();
        self.new_text(len, |_, text| text.extend_from_slice(&digits[..len]))
    }

    /// The place of the first `part` in `text`, or -1.
    #[inline(never)]
    pub fn find_text(&self, text: u64, part: u64) -> i64 {
        let text = self.str(text);
        match find(text, self.str(part)) {
            Some(at) => count_chars(&text.as_bytes()[..at]) as i64,
            None => -1,
        }
    }

    /// The characters from place `from` up to place `to`.
    #[inline(never)]
    pub fn cut(&mut self, text: u64, from: u64, to: u64) -> Result<u64, Bug> {
        // A place below 0 is a very large one here.
        if from > to {
            return Err(Bug::Range);
        }
        let all = self.str(text);
        let start = byte_of(all, from).ok_or(Bug::Range)?;
        let end = start + byte_of(&all[start..], to - from).ok_or(Bug::Range)?;
        self.part(text, start, end)
    }

    /// These bytes of a text, which start and end between two characters.
    fn part(&mut self, text: u64, start: usize, end: usize) -> Result<u64, Bug> {
        if start == end {
            return Ok(0);
        }
        if end - start == self.texts[place(text)].len() {
            return Ok(text);
        }
        self.new_text(end - start, |heap, part| {
            part.extend_from_slice(&heap.texts[place(text)][start..end]);
        })
    }

    /// A list with the parts of `text` between each `by`, or with each character when that is empty.
    #[inline(never)]
    pub fn split(&mut self, text: u64, by: u64, ty: u16) -> Result<u64, Bug> {
        let step = self.str(by).len();
        let count = if step == 0 {
            count_chars(&self.texts[place(text)])
        } else {
            self.str(text).matches(self.str(by)).count() + 1
        };
        if count == 0 {
            return Ok(0);
        }
        let event = Self::for_event(&mut self.budget, &self.marks.lists);
        let to = self.place_list(event)?;
        self.lists[to].items = self.budget.block(event, count)?;
        self.set_type(to, ty);
        let mut start = 0;
        for _ in 0..count {
            let rest = &self.str(text)[start..];
            let len = if step == 0 {
                rest.chars().next().map_or(0, char::len_utf8)
            } else {
                find(rest, self.str(by)).unwrap_or(rest.len())
            };
            let mut part = self.part(text, start, start + len)?;
            if !event {
                part = self.store(Kind::Text, part)?;
            }
            // There is room for `count` of them.
            self.lists[to].items.push(part);
            start += len + step;
        }
        Ok(to as u64)
    }

    /// The character with this number.
    #[inline(never)]
    pub fn char_text(&mut self, code: u64) -> Result<u64, Bug> {
        // A number below 0 is a very large one here.
        let code = u32::try_from(code).ok().and_then(char::from_u32);
        let mut bytes = [0; 4];
        let bytes = code.ok_or(Bug::Range)?.encode_utf8(&mut bytes).as_bytes();
        self.new_text(bytes.len(), |_, text| text.extend_from_slice(bytes))
    }

    /// A list with the number of each character of `text`.
    #[inline(never)]
    pub fn codes(&mut self, text: u64, ty: u16) -> Result<u64, Bug> {
        let count = self.text_len(text);
        if count == 0 {
            return Ok(0);
        }
        let event = Self::for_event(&mut self.budget, &self.marks.lists);
        let to = self.place_list(event)?;
        let mut items = self.budget.block(event, count)?;
        // There is room for `count` of them. Without any longer character, the bytes are the numbers.
        let bytes = &self.texts[place(text)][..];
        if count == bytes.len() {
            items.extend(bytes.iter().map(|&byte| u64::from(byte)));
        } else {
            items.extend(self.str(text).chars().map(|c| u64::from(u32::from(c))));
        }
        self.lists[to].items = items;
        self.set_type(to, ty);
        Ok(to as u64)
    }

    /// Rust reads the same texts as `Op::ReadN` and rounds in the same way. Only it also knows `inf`, `infinity` and `nan`.
    #[inline(never)]
    pub fn read_num(&self, text: u64) -> f64 {
        let text = self.str(text);
        let named = text.contains(['n', 'N']);
        let number = if named { None } else { text.parse().ok() };
        number.unwrap_or(f64::NAN)
    }

    /// Whether `a` comes before `b`. The order of the bytes in UTF-8 is that of the characters.
    #[inline(never)]
    pub fn text_before(&self, a: u64, b: u64) -> bool {
        self.texts[place(a)][..] < self.texts[place(b)][..]
    }

    #[inline(never)]
    pub fn same_text(&self, a: u64, b: u64) -> bool {
        a == b || self.texts[place(a)] == self.texts[place(b)]
    }

    #[inline(never)]
    pub fn text_len(&self, text: u64) -> usize {
        count_chars(&self.texts[place(text)])
    }

    // Records

    #[inline(never)]
    pub fn new_row(&mut self, record: usize, fields: &[u64]) -> Result<u64, Bug> {
        let table = &self.tables[record];
        let places = &mut self.marks.rows[record];
        let columns = &mut self.columns[table.first..][..table.width];
        let row = if let Some(row) = places.reuse() {
            for (column, &field) in columns.iter_mut().zip(fields) {
                column[row] = field;
            }
            row
        } else {
            // First room in all of them, so that a failure leaves them equally long.
            for column in &mut *columns {
                self.budget.grow(column)?;
            }
            places.add(&mut self.budget)?;
            for (column, &field) in columns.iter_mut().zip(fields) {
                column.push(field);
            }
            places.first + places.len - 1
        };
        places.made_in(row, self.epoch);
        self.marks.wait(fits!(record, u16));
        for at in 0..self.tables[record].refs.len() {
            let (field, kind) = self.tables[record].refs[at];
            // Cleanup reads the new row later, so it finds the records in it.
            if kind.code() > ROW {
                let value = self.store(kind, fields[field])?;
                self.columns[self.tables[record].first + field][row] = value;
            }
        }
        Ok(row as u64)
    }

    /// Whether the running task made the record in this row since its last pause.
    #[inline]
    pub fn is_fresh(&self, column: usize, row: u64) -> bool {
        let record = usize::from(self.record_of[column]);
        self.marks.rows[record].is_from(row, self.epoch)
    }

    // Lists

    /// A place for a new list. It holds an empty one.
    fn place_list(&mut self, event: bool) -> Result<usize, Bug> {
        if event {
            return Ok(self.marks.lists.take());
        }
        let empty = List::new(&self.budget);
        new_place(
            &mut self.budget,
            &mut self.marks.lists,
            &mut self.lists,
            empty,
        )
    }

    fn set_type(&mut self, list: usize, ty: u16) {
        self.lists[list].ty = ty;
        self.lists[list].kind = self.item_kinds(ty).1;
        self.lists[list].code = self.lists[list].kind.code();
    }

    /// A new list with the same items. If it lasts, `settle` has to come after this.
    fn list_like(&mut self, list: usize, event: bool) -> Result<usize, Bug> {
        let to = self.place_list(event)?;
        let mut items = self.budget.block(event, self.lists[list].items.len())?;
        items.extend_from_slice(&self.lists[list].items);
        let (ty, kind) = (self.lists[list].ty, self.lists[list].kind);
        self.lists[to] = List {
            items,
            ty,
            kind,
            code: kind.code(),
            owner: Owner::Reg,
        };
        if !event && kind.code() > ROW {
            self.marks.copies.push((Kind::List, to));
        }
        Ok(to)
    }

    /// A list with the same items that is in no second place. Only the empty one needs to be told its type.
    #[inline(never)]
    fn copy_list(&mut self, list: u64, ty: Option<u16>) -> Result<u64, Bug> {
        self.count_copies(self.lists[place(list)].items.len())?;
        let event = Self::for_event(&mut self.budget, &self.marks.lists);
        let to = self.list_like(place(list), event);
        let settled = self.settle();
        let to = self.or_forget(to.and_then(|to| settled.map(|()| to)))?;
        if let Some(ty) = ty {
            self.set_type(to, ty);
        }
        Ok(to as u64)
    }

    fn count_copies(&mut self, items: usize) -> Result<(), Bug> {
        self.copies = self.copies.checked_sub(items as u64).ok_or(Bug::Copies)?;
        Ok(())
    }

    /// What to put into this list or map instead of `value`.
    fn put_in(&mut self, lasts: bool, kind: Kind, value: u64) -> Result<u64, Bug> {
        let code = kind.code();
        if lasts && (code > ROW || code == ROW && self.is_marking()) {
            return self.store(kind, value);
        }
        self.share(code, value);
        Ok(value)
    }

    /// Gives back the list to use from now on.
    #[inline(never)]
    pub fn push(&mut self, mut list: u64, item: u64, ty: u16) -> Result<u64, Bug> {
        if self.lists[place(list)].owner != Owner::Reg {
            list = self.copy_list(list, Some(ty))?;
        }
        let lasts = !self.marks.lists.is_event(list);
        let item = self.put_in(lasts, self.lists[place(list)].kind, item)?;
        let to = &mut self.lists[place(list)];
        self.budget.grow_block(&mut to.items, 1)?;
        to.items.push(item);
        Ok(list)
    }

    /// How many items go into the list as they are, without a copy, a mark or a larger block. None when an item always needs one of these.
    pub fn room(&self, list: u64) -> Option<usize> {
        let list = &self.lists[place(list)];
        let free = list.code == 0 || list.code == ROW && self.phase != Phase::Mark;
        (free && list.owner == Owner::Reg).then(|| list.items.capacity() - list.items.len())
    }

    /// Gives back the list to use from now on.
    #[inline(never)]
    pub fn set_item(&mut self, mut list: u64, at: usize, item: u64) -> Result<u64, Bug> {
        if at >= self.lists[place(list)].items.len() {
            return Err(Bug::Range);
        }
        if self.lists[place(list)].owner != Owner::Reg {
            list = self.copy_list(list, None)?;
        }
        let lasts = !self.marks.lists.is_event(list);
        let item = self.put_in(lasts, self.lists[place(list)].kind, item)?;
        self.lists[place(list)].items[at] = item;
        Ok(list)
    }

    /// Gives back the list to use from now on.
    #[inline(never)]
    pub fn insert(&mut self, mut list: u64, at: usize, item: u64, ty: u16) -> Result<u64, Bug> {
        if at > self.lists[place(list)].items.len() {
            return Err(Bug::Range);
        }
        if self.lists[place(list)].owner != Owner::Reg {
            list = self.copy_list(list, Some(ty))?;
        }
        let lasts = !self.marks.lists.is_event(list);
        let item = self.put_in(lasts, self.lists[place(list)].kind, item)?;
        let to = &mut self.lists[place(list)];
        self.budget.grow_block(&mut to.items, 1)?;
        to.items.insert(at, item);
        // Cleanup may have read the end of this list. One that it hasn't read moves there, so it has to read one more.
        if let Some((Kind::List, of, left)) = &mut self.marks.rest
            && *of == place(list)
            && at < *left
        {
            *left += 1;
        }
        Ok(list)
    }

    /// Puts the items of `from` at the end. Gives back the list to use from now on.
    #[inline(never)]
    pub fn append(&mut self, mut list: u64, from: u64, ty: u16) -> Result<u64, Bug> {
        let more = self.lists[place(from)].items.len();
        if more == 0 {
            return Ok(list);
        }
        if self.lists[place(list)].owner != Owner::Reg {
            list = self.copy_list(list, Some(ty))?;
        }
        let lasts = !self.marks.lists.is_event(list);
        // One list in both registers has the mark, or else one is lent from the other, which the check refuses.
        let [to, from] = self
            .lists
            .get_disjoint_mut([place(list), place(from)])
            .expect("a list isn't put at the end of itself");
        self.budget.grow_block(&mut to.items, more)?;
        let (len, kind) = (to.items.len(), to.kind);
        // What is in a list has the mark already.
        to.items.extend_from_slice(&from.items);
        if lasts && (kind.code() > ROW || kind.code() == ROW && self.is_marking()) {
            for at in len..len + more {
                match self.store(kind, self.lists[place(list)].items[at]) {
                    Ok(item) => self.lists[place(list)].items[at] = item,
                    Err(bug) => {
                        // This may run again, so the list has to be as it was.
                        self.lists[place(list)].items.truncate(len);
                        return Err(bug);
                    }
                }
            }
        }
        Ok(list)
    }

    /// The sum of a column over the records in a list. None when one of the sums on the way is too large.
    #[inline(never)]
    pub fn sum_ints(&self, list: u64, column: usize) -> Option<i64> {
        let column = &self.columns[column];
        let mut rows = self.lists[place(list)].items.iter();
        rows.try_fold(0i64, |sum, &row| {
            sum.checked_add(column[place(row)].cast_signed())
        })
    }

    #[inline(never)]
    pub fn sum_nums(&self, list: u64, column: usize) -> f64 {
        let column = &self.columns[column];
        let rows = self.lists[place(list)].items.iter();
        rows.fold(0.0, |sum, &row| sum + f64::from_bits(column[place(row)]))
    }

    #[inline(never)]
    pub fn remove_item(&mut self, mut list: u64, at: usize) -> Result<u64, Bug> {
        let from = &self.lists[place(list)];
        if at >= from.items.len() {
            return Err(Bug::Range);
        }
        if from.owner != Owner::Reg {
            list = self.copy_list(list, None)?;
        }
        self.lists[place(list)].items.remove(at);
        Ok(list)
    }

    // Maps

    #[expect(
        clippy::cast_possible_truncation,
        reason = "all bits of a hash are as good"
    )]
    fn hash(&self, kind: Kind, key: u64) -> usize {
        let hash = if kind == Kind::Text {
            self.hasher.hash_one(&self.texts[place(key)][..])
        } else {
            self.hasher.hash_one(key)
        };
        hash as usize
    }

    /// The place of a key.
    #[inline(never)]
    pub fn find(&self, map: u64, key: u64) -> Option<usize> {
        let map = &self.maps[place(map)];
        let same = |other: u64| {
            if map.key_kind == Kind::Text {
                self.same_text(other, key)
            } else {
                other == key
            }
        };
        if map.index.is_empty() {
            return map.keys.iter().position(|&other| same(other));
        }
        let mask = map.index.len() - 1;
        let mut at = self.hash(map.key_kind, key) & mask;
        loop {
            match map.index[at] {
                0 => return None,
                GONE => {}
                place if same(map.keys[place as usize - 1]) => return Some(place as usize - 1),
                _ => {}
            }
            at = (at + 1) & mask;
        }
    }

    /// A new map with the same items. If it lasts, `settle` has to come after this.
    fn map_like(&mut self, map: usize, event: bool) -> Result<usize, Bug> {
        let to = if event {
            self.marks.maps.take()
        } else {
            let empty = Map::new(&self.budget);
            new_place(
                &mut self.budget,
                &mut self.marks.maps,
                &mut self.maps,
                empty,
            )?
        };
        // Each block is in its place at once, so that nothing is lost when the next one fails.
        let len = self.maps[map].keys.len();
        self.maps[to].keys = self.budget.block(event, len)?;
        self.maps[to].values = self.budget.block(event, len)?;
        self.maps[to].index = self.budget.block(event, self.maps[map].index.len())?;
        let [old, new] = self
            .maps
            .get_disjoint_mut([map, to])
            .expect("the new place was free");
        new.keys.extend_from_slice(&old.keys);
        new.values.extend_from_slice(&old.values);
        new.index.extend_from_slice(&old.index);
        new.used = old.used;
        new.ty = old.ty;
        new.key_kind = old.key_kind;
        new.kind = old.kind;
        new.owner = Owner::Reg;
        if !event && old.key_kind.code().max(old.kind.code()) > ROW {
            self.marks.copies.push((Kind::Map, to));
        }
        Ok(to)
    }

    /// A map with the same items that is in no second place. Only the empty one needs to be told its type.
    fn copy_map(&mut self, map: u64, ty: Option<u16>) -> Result<u64, Bug> {
        self.count_copies(self.maps[place(map)].keys.len())?;
        let event = Self::for_event(&mut self.budget, &self.marks.maps);
        let to = self.map_like(place(map), event);
        let settled = self.settle();
        let to = self.or_forget(to.and_then(|to| settled.map(|()| to)))?;
        if let Some(ty) = ty {
            self.set_map_type(to, ty);
        }
        Ok(to as u64)
    }

    fn set_map_type(&mut self, map: usize, ty: u16) {
        let (key, value) = self.item_kinds(ty);
        let map = &mut self.maps[map];
        (map.ty, map.key_kind, map.kind) = (ty, key, value);
    }

    /// Gives back the map to use from now on.
    #[inline(never)]
    pub fn set_key(&mut self, mut map: u64, key: u64, value: u64, ty: u16) -> Result<u64, Bug> {
        let found = self.find(map, key);
        if self.maps[place(map)].owner != Owner::Reg {
            map = self.copy_map(map, Some(ty))?;
        }
        let lasts = !self.marks.maps.is_event(map);
        let value = self.put_in(lasts, self.maps[place(map)].kind, value)?;
        if let Some(at) = found {
            self.maps[place(map)].values[at] = value;
            return Ok(map);
        }
        let key = self.put_in(lasts, self.maps[place(map)].key_kind, key)?;
        let to = &mut self.maps[place(map)];
        self.budget.grow_block(&mut to.keys, 1)?;
        self.budget.grow_block(&mut to.values, 1)?;
        self.index_room(map)?;
        let to = &mut self.maps[place(map)];
        to.keys.push(key);
        to.values.push(value);
        if !to.index.is_empty() {
            self.index_key(map, self.maps[place(map)].keys.len() - 1);
        }
        Ok(map)
    }

    /// Makes the index ready for one more key.
    fn index_room(&mut self, map: u64) -> Result<(), Bug> {
        let to = &mut self.maps[place(map)];
        let len = to.keys.len();
        if len < FEW && to.index.is_empty() || (to.used + 1) * 2 <= to.index.len() {
            return Ok(());
        }
        let size = ((len + 1) * 4).next_power_of_two();
        if len >= GONE as usize - 1 {
            return Err(Bug::Memory);
        }
        let event = self.marks.maps.is_event(map);
        let mut index = self.budget.block(event, size)?;
        index.resize(size, 0);
        self.budget.free(&mut to.index);
        to.index = index;
        to.used = 0;
        for place in 0..len {
            self.index_key(map, place);
        }
        Ok(())
    }

    fn index_key(&mut self, map: u64, entry: usize) {
        let from = &self.maps[place(map)];
        let hash = self.hash(from.key_kind, from.keys[entry]);
        let to = &mut self.maps[place(map)];
        let mask = to.index.len() - 1;
        let mut at = hash & mask;
        while to.index[at] != 0 {
            at = (at + 1) & mask;
        }
        to.index[at] = fits!(entry, u32) + 1;
        to.used += 1;
    }

    #[inline(never)]
    pub fn remove_key(&mut self, mut map: u64, key: u64) -> Result<u64, Bug> {
        let Some(at) = self.find(map, key) else {
            return Ok(map);
        };
        let from = &self.maps[place(map)];
        if from.owner != Owner::Reg {
            map = self.copy_map(map, None)?;
        }
        let to = &mut self.maps[place(map)];
        to.keys.remove(at);
        to.values.remove(at);
        let gone = fits!(at, u32) + 1;
        for place in &mut to.index {
            if *place == gone {
                *place = GONE;
            } else if *place > gone && *place != GONE {
                *place -= 1;
            }
        }
        Ok(map)
    }

    // In-place changes of a list or map owned by a state or record field.

    /// A lasting copy of `list` owned exclusively by `cell`.
    #[inline(never)]
    fn copy_list_for_cell(&mut self, list: u64, ty: Option<u16>, cell: Cell) -> Result<u64, Bug> {
        self.count_copies(self.lists[place(list)].items.len())?;
        let to = self.list_like(place(list), false);
        let settled = self.settle();
        let to = self.or_forget(to.and_then(|to| settled.map(|()| to)))?;
        if let Some(ty) = ty {
            self.set_type(to, ty);
        }
        self.lists[to].owner = Owner::Cell(cell);
        Ok(to as u64)
    }

    /// A lasting copy of `map` owned exclusively by `cell`.
    #[inline(never)]
    fn copy_map_for_cell(&mut self, map: u64, ty: Option<u16>, cell: Cell) -> Result<u64, Bug> {
        self.count_copies(self.maps[place(map)].keys.len())?;
        let to = self.map_like(place(map), false);
        let settled = self.settle();
        let to = self.or_forget(to.and_then(|to| settled.map(|()| to)))?;
        if let Some(ty) = ty {
            self.set_map_type(to, ty);
        }
        self.maps[to].owner = Owner::Cell(cell);
        Ok(to as u64)
    }

    /// Applies a list or map mutation to the value held in `cell`.
    /// When `in_place` is true, `old` is owned exclusively by `cell` and nobody wants its previous
    /// value back, so it is modified directly. Otherwise `old` is copied into a fresh lasting
    /// value owned by `cell` and `old` is marked `Owner::Shared` on success.
    /// Returns `(new_handle, mutated)`. On any error, `old` is untouched so memory retries stay exact.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn mutate_cell(
        &mut self,
        op: Do,
        old: u64,
        cell: Cell,
        in_place: bool,
        b: u64,
        c: u64,
        ty: u16,
    ) -> Result<(u64, bool), Bug> {
        match op {
            Do::Push => {
                let target = if in_place {
                    old
                } else {
                    self.copy_list_for_cell(old, Some(ty), cell)?
                };
                let item = self.put_in(true, self.lists[place(target)].kind, b)?;
                let to = &mut self.lists[place(target)];
                self.budget.grow_block(&mut to.items, 1)?;
                to.items.push(item);
                if !in_place {
                    self.mark_shared(LIST, old);
                }
                Ok((target, true))
            }
            Do::SetL => {
                let at = usize::try_from(b).map_err(|_| Bug::Range)?;
                if at >= self.lists[place(old)].items.len() {
                    return Err(Bug::Range);
                }
                let target = if in_place {
                    old
                } else {
                    self.copy_list_for_cell(old, None, cell)?
                };
                let item = self.put_in(true, self.lists[place(target)].kind, c)?;
                self.lists[place(target)].items[at] = item;
                if !in_place {
                    self.mark_shared(LIST, old);
                }
                Ok((target, true))
            }
            Do::Insert => {
                let at = usize::try_from(b).map_err(|_| Bug::Range)?;
                if at > self.lists[place(old)].items.len() {
                    return Err(Bug::Range);
                }
                let target = if in_place {
                    old
                } else {
                    self.copy_list_for_cell(old, Some(ty), cell)?
                };
                let item = self.put_in(true, self.lists[place(target)].kind, c)?;
                let to = &mut self.lists[place(target)];
                self.budget.grow_block(&mut to.items, 1)?;
                to.items.insert(at, item);
                if let Some((Kind::List, of, left)) = &mut self.marks.rest
                    && *of == place(target)
                    && at < *left
                {
                    *left += 1;
                }
                if !in_place {
                    self.mark_shared(LIST, old);
                }
                Ok((target, true))
            }
            Do::Append => {
                let more = self.lists[place(b)].items.len();
                if more == 0 {
                    if !in_place {
                        self.mark_shared(LIST, old);
                    }
                    return Ok((old, false));
                }
                let target = if in_place {
                    old
                } else {
                    self.copy_list_for_cell(old, Some(ty), cell)?
                };
                let [to, from] = self
                    .lists
                    .get_disjoint_mut([place(target), place(b)])
                    .expect("a cell-owned list cannot alias a register");
                self.budget.grow_block(&mut to.items, more)?;
                let (len, kind) = (to.items.len(), to.kind);
                to.items.extend_from_slice(&from.items);
                if kind.code() > ROW || kind.code() == ROW && self.is_marking() {
                    for at in len..len + more {
                        match self.store(kind, self.lists[place(target)].items[at]) {
                            Ok(item) => self.lists[place(target)].items[at] = item,
                            Err(bug) => {
                                self.lists[place(target)].items.truncate(len);
                                return Err(bug);
                            }
                        }
                    }
                }
                if !in_place {
                    self.mark_shared(LIST, old);
                }
                Ok((target, true))
            }
            Do::RemoveL => {
                let at = usize::try_from(b).map_err(|_| Bug::Range)?;
                if at >= self.lists[place(old)].items.len() {
                    return Err(Bug::Range);
                }
                let target = if in_place {
                    old
                } else {
                    self.copy_list_for_cell(old, None, cell)?
                };
                self.lists[place(target)].items.remove(at);
                if !in_place {
                    self.mark_shared(LIST, old);
                }
                Ok((target, true))
            }
            Do::SetM => {
                let found = self.find(old, b);
                let target = if in_place {
                    old
                } else {
                    self.copy_map_for_cell(old, Some(ty), cell)?
                };
                let value = self.put_in(true, self.maps[place(target)].kind, c)?;
                if let Some(at) = found {
                    self.maps[place(target)].values[at] = value;
                    if !in_place {
                        self.mark_shared(MAP, old);
                    }
                    return Ok((target, true));
                }
                let key = self.put_in(true, self.maps[place(target)].key_kind, b)?;
                let to = &mut self.maps[place(target)];
                self.budget.grow_block(&mut to.keys, 1)?;
                self.budget.grow_block(&mut to.values, 1)?;
                self.index_room(target)?;
                let to = &mut self.maps[place(target)];
                to.keys.push(key);
                to.values.push(value);
                if !to.index.is_empty() {
                    self.index_key(target, self.maps[place(target)].keys.len() - 1);
                }
                if !in_place {
                    self.mark_shared(MAP, old);
                }
                Ok((target, true))
            }
            Do::RemoveM => {
                let Some(at) = self.find(old, b) else {
                    if !in_place {
                        self.mark_shared(MAP, old);
                    }
                    return Ok((old, false));
                };
                let target = if in_place {
                    old
                } else {
                    self.copy_map_for_cell(old, None, cell)?
                };
                let to = &mut self.maps[place(target)];
                to.keys.remove(at);
                to.values.remove(at);
                let gone = fits!(at, u32) + 1;
                for place in &mut to.index {
                    if *place == gone {
                        *place = GONE;
                    } else if *place > gone && *place != GONE {
                        *place -= 1;
                    }
                }
                if !in_place {
                    self.mark_shared(MAP, old);
                }
                Ok((target, true))
            }
            _ => unreachable!("not a cell mutation"),
        }
    }

    // Cleanup

    #[inline]
    pub fn is_due(&self) -> bool {
        self.budget.held >= self.budget.next || self.budget.full
    }

    /// A scope that held memory just closed, so cleanup starts at once in pieces instead of waiting for more allocations.
    pub fn start_clean(&mut self) {
        if self.budget.held <= self.budget.modules {
            return;
        }
        if self.phase == Phase::Idle {
            self.budget.next = 0;
        } else {
            self.budget.again = true;
        }
    }

    /// Cleans up all the time, with a piece of this much work at every chance. Or, as usual, only when it's due.
    pub fn always(&mut self, work: Option<usize>) {
        self.budget.always = work;
        self.budget.plan_next();
    }

    #[cfg(test)]
    pub fn clean_at(&mut self, bytes: usize) {
        self.budget.next = bytes;
    }

    /// Counts all blocks again and compares that with what the budget says.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        let held = self.budget.held;
        assert_eq!(self.bytes(), held + self.fixed, "the count is wrong");
        let marks = &self.marks;
        for places in [&marks.texts, &marks.lists, &marks.maps]
            .into_iter()
            .chain(&marks.rows)
        {
            let used = places.words.iter().map(|word| word.used.count_ones());
            assert_eq!(used.sum::<u32>() as usize + places.free, places.len);
            let clean = |word: &Word| word.found == 0 && word.read == 0;
            assert!(self.phase != Phase::Idle || places.words.iter().all(clean));
        }
        held.saturating_sub(self.budget.modules)
    }

    #[cfg(test)]
    pub fn live_rows(&self, record: usize) -> usize {
        self.marks.rows[record]
            .words
            .iter()
            .map(|w| w.used.count_ones() as usize)
            .sum()
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        fn bytes<T, A: Allocator>(list: &Vec<T, A>) -> usize {
            block_size(list.capacity() * size_of::<T>())
        }
        fn lasts<T>(list: &Block<T>) -> usize {
            match **list.allocator() {
                Space::Event(_) => 0,
                Space::Lasts(_) => bytes(list),
            }
        }
        let mut all = self.texts.iter().map(lasts).sum::<usize>();
        all += self.lists.iter().map(|l| lasts(&l.items)).sum::<usize>();
        let maps = self.maps.iter();
        all += maps
            .map(|m| lasts(&m.keys) + lasts(&m.values) + lasts(&m.index))
            .sum::<usize>();
        all += self.columns.iter().map(bytes).sum::<usize>();
        all += bytes(&self.texts) + bytes(&self.lists) + bytes(&self.maps);
        let marks = &self.marks;
        let places = [&marks.texts, &marks.lists, &marks.maps];
        all += places.iter().map(|p| bytes(&p.words)).sum::<usize>();
        all += marks.rows.iter().map(|p| bytes(&p.words)).sum::<usize>();
        all
    }

    /// Whether an event left something that has to go before the next one.
    pub fn has_event(&self) -> bool {
        let marks = &self.marks;
        marks.texts.taken + marks.lists.taken + marks.maps.taken > 0
    }

    /// Does what is due: moves what the event still uses out of the arena if that is full or the event `ends`, and goes on
    /// with cleanup.
    pub fn clean(&mut self, mut roots: impl Roots, kept: Kept, ends: bool) -> Result<(), Bug> {
        if ends || self.budget.full {
            self.empty_arena(&mut roots)?;
        }
        if self.budget.held >= self.budget.next {
            self.piece(&mut roots, kept, None)?;
        }
        if self.budget.is_over() {
            self.make_room(roots, kept)?;
        }
        Ok(())
    }

    /// A new event starts, so other things may be in use than when memory ran out.
    pub fn try_again(&mut self) {
        self.budget.in_use = 0;
    }

    /// There was no memory for something. Finishes the cleanup that runs, or else does a whole one. An error if the last one
    /// was whole too, and hardly anything was made since: then it's better to stop than to clean up all the time.
    pub fn make_room(&mut self, mut roots: impl Roots, kept: Kept) -> Result<(), Bug> {
        loop {
            let whole = self.phase == Phase::Idle;
            let in_use = self.budget.in_use;
            if whole && self.budget.held.saturating_sub(in_use) <= in_use / 16 {
                return Err(Bug::Memory);
            }
            self.piece(&mut roots, kept, Some(usize::MAX))?;
            if whole {
                self.budget.in_use = self.budget.held;
            }
            if !self.budget.is_over() {
                return Ok(());
            }
        }
    }

    /// Between two events: the last one is over, and only what is kept leads to anything. Does this much work if cleanup is
    /// due, and says whether there is more.
    pub fn clean_between(&mut self, kept: Kept, work: usize) -> bool {
        self.try_again();
        let mut restarted = false;
        let done = self.empty_arena(&mut no_roots()).and_then(|()| {
            if self.phase == Phase::Idle && self.budget.held < self.budget.next {
                return Ok(());
            }
            let again = self.budget.again;
            self.piece(&mut no_roots(), kept, Some(work))?;
            // A cycle ended while a closed scope waited for a follow-up cycle.
            restarted =
                self.phase == Phase::Idle && again && !self.budget.again && self.budget.next == 0;
            Ok(())
        });
        done.expect("nothing had to move");
        self.phase != Phase::Idle || restarted
    }

    /// Moves what the roots lead to out of the arena, and starts it again.
    pub fn empty_arena(&mut self, roots: &mut impl Roots) -> Result<(), Bug> {
        // This may go over the limit for a moment, because there may be a lot to free.
        let limit = std::mem::replace(&mut self.budget.limit, usize::MAX);
        let mut moved = roots.each(|kind, root| {
            *root = self.copy_out(kind, *root)?;
            Ok(())
        });
        moved = moved.and_then(|()| self.settle());
        self.budget.limit = limit;
        self.or_forget(moved)?;
        self.end_event();
        Ok(())
    }

    /// Starts cleanup if none runs, and does this much of it, or as much as is planned.
    fn piece(
        &mut self,
        roots: &mut impl Roots,
        kept: Kept,
        work: Option<usize>,
    ) -> Result<(), Bug> {
        if self.phase == Phase::Idle {
            self.phase = Phase::Mark;
            for places in self.marks.tables() {
                places.reads = places.leads;
                places.unswept = usize::MAX;
            }
            self.budget.plan_pieces();
            kept(&mut |kind, value| self.marks.find(kind, std::iter::once(value)));
        }
        let mut work = work.unwrap_or_else(|| self.budget.work());
        while self.phase == Phase::Mark {
            self.read(&mut work);
            if !self.marks.all_read() {
                self.budget.plan_piece();
                return Ok(());
            }
            // The last look. What the event made can lead to things too, so it moves out and is read like the rest.
            self.empty_arena(roots)?;
            roots.each(|kind, root| {
                self.marks.find(kind, std::iter::once(*root));
                Ok(())
            })?;
            kept(&mut |kind, value| self.marks.find(kind, std::iter::once(value)));
            if self.marks.all_read() {
                #[cfg(test)]
                self.compare(roots, kept);
                self.phase = Phase::Sweep(0);
                for places in self.marks.tables() {
                    places.reads = false;
                }
            }
        }
        self.sweep(&mut work);
        if self.phase == Phase::Idle {
            self.budget.in_use = 0;
            if std::mem::take(&mut self.budget.again) && self.budget.held > self.budget.modules {
                self.budget.next = 0;
            } else {
                self.budget.plan_next();
            }
        } else {
            self.budget.plan_piece();
        }
        Ok(())
    }

    /// Reads what was found, and finds what that leads to, until there is no more or `work` is used up. Each value it reads
    /// is one unit of work, and going to the next word of records takes as long as 4.
    fn read(&mut self, work: &mut usize) {
        let marks = &mut self.marks;
        while *work > 0 {
            let whole = |kind| move |at| (kind, at, usize::MAX);
            let next = (marks.rest.take())
                .or_else(|| marks.lists.next().map(whole(Kind::List)))
                .or_else(|| marks.maps.next().map(whole(Kind::Map)));
            if let Some((kind, at, left)) = next {
                // From the end to the start. If the script removes an item in between, those after it move towards the
                // start, so none can move from what is left to what was read.
                let some = |len: usize| left.min(len).saturating_sub(*work)..left.min(len);
                let read = if kind == Kind::List {
                    let list = &self.lists[at];
                    let read = some(if list.kind == Kind::Plain {
                        0
                    } else {
                        list.items.len()
                    });
                    marks.find(list.kind, list.items[read.clone()].iter().copied());
                    read
                } else {
                    let map = &self.maps[at];
                    let read = some(map.keys.len());
                    marks.find(map.key_kind, map.keys[read.clone()].iter().copied());
                    marks.find(map.kind, map.values[read.clone()].iter().copied());
                    read
                };
                *work = work.saturating_sub(read.len() + 1);
                if read.start > 0 {
                    marks.rest = Some((kind, at, read.start));
                }
            } else if let Some(record) = marks.waiting.pop() {
                let at = usize::from(record);
                let table = &self.tables[at];
                while *work > 0
                    && let Some((first, read)) = marks.rows[at].next_word()
                {
                    *work = work.saturating_sub(4 + read.count_ones() as usize * table.refs.len());
                    if read.is_power_of_two() {
                        let row = first + read.trailing_zeros() as usize;
                        for &(field, kind) in &table.refs {
                            let value = self.columns[table.first + field][row];
                            if value != 0 {
                                marks.find(kind, std::iter::once(value));
                            }
                        }
                        continue;
                    }
                    for &(field, kind) in &table.refs {
                        let column = &self.columns[table.first + field];
                        if let (u64::MAX, Some(all)) = (read, column.get(first..first + 64)) {
                            marks.find(kind, all.iter().copied());
                        } else {
                            marks.find(kind, bits(read).map(|bit| column[first + bit]));
                        }
                    }
                }
                marks.waits[at] = false;
                marks.wait(record);
            } else {
                break;
            }
        }
    }

    /// Frees what wasn't found, until that is done or `work` is used up. Each word is one unit of work. So is each 4 KB that
    /// goes back, and freeing one thing takes as long as 4. It strictly goes from the end to the start, because the processor
    /// guesses then what comes next.
    fn sweep(&mut self, work: &mut usize) {
        let (marks, budget) = (&mut self.marks, &mut self.budget);
        while *work > 0
            && let Phase::Sweep(at) = self.phase
        {
            let held = budget.held;
            let places = match at {
                0 => &mut marks.texts,
                1 => &mut marks.lists,
                2 => &mut marks.maps,
                _ => &mut marks.rows[at - 3],
            };
            let word = places.sweep();
            let (first, gone) = word.unwrap_or_default();
            let len = places.first + places.len;
            match at {
                0 => {
                    for bit in bits_back(gone) {
                        budget.free(&mut self.texts[first + bit]);
                    }
                    self.texts.truncate(len);
                }
                1 => {
                    for bit in bits_back(gone) {
                        budget.free(&mut self.lists[first + bit].items);
                    }
                    self.lists.truncate(len);
                }
                2 => {
                    for bit in bits_back(gone) {
                        let map = &mut self.maps[first + bit];
                        budget.free(&mut map.keys);
                        budget.free(&mut map.values);
                        budget.free(&mut map.index);
                    }
                    self.maps.truncate(len);
                }
                _ => {
                    let table = &self.tables[at - 3];
                    for column in &mut self.columns[table.first..][..table.width] {
                        column.truncate(len);
                    }
                }
            }
            if word.is_none() {
                // The end of this table.
                budget.cut(&mut places.words);
                match at {
                    0 => budget.cut(&mut self.texts),
                    1 => budget.cut(&mut self.lists),
                    2 => budget.cut(&mut self.maps),
                    _ => {
                        let table = &self.tables[at - 3];
                        for column in &mut self.columns[table.first..][..table.width] {
                            budget.cut(column);
                        }
                    }
                }
                self.phase = if at + 1 < 3 + marks.rows.len() {
                    Phase::Sweep(at + 1)
                } else {
                    Phase::Idle
                };
            }
            let done = 1 + gone.count_ones() as usize * 4 + (held - budget.held) / 4096;
            *work = work.saturating_sub(done);
        }
    }

    /// Goes through everything that the roots and what is kept lead to a second time, in the simplest way, and wants all of it to be
    /// marked.
    #[cfg(test)]
    fn compare(&self, roots: &mut impl Roots, kept: Kept) {
        let marks = &self.marks;
        for places in [&marks.lists, &marks.maps].into_iter().chain(&marks.rows) {
            let read = |word: &Word| word.found == word.read || !places.leads;
            assert!(places.head == NONE && places.words.iter().all(read));
        }
        let mut left = Vec::new();
        let all = roots.each(|kind, root| {
            left.push((kind, *root));
            Ok(())
        });
        all.expect("nothing here fails");
        kept(&mut |kind, value| left.push((kind, value)));
        let mut seen: Vec<_> = (0..3 + self.tables.len()).map(|_| Vec::new()).collect();
        while let Some((kind, value)) = left.pop() {
            let marks = &self.marks;
            let (kind, value) = match kind {
                Kind::Func if value == SOME_ZERO => continue,
                Kind::Func => match self.taken(value) {
                    Some((record, row)) => (Kind::Row(record), row as u64),
                    None => continue,
                },
                kind => (kind, value),
            };
            let (table, places) = match kind {
                Kind::Plain => continue,
                Kind::Text => (0, &marks.texts),
                Kind::List => (1, &marks.lists),
                Kind::Map => (2, &marks.maps),
                Kind::Row(record) => {
                    let record = usize::from(record);
                    (3 + record, &marks.rows[record])
                }
                Kind::Func => unreachable!("it's a row by now"),
            };
            if value == SOME_ZERO || value < places.start as u64 {
                continue;
            }
            let at = place(value);
            let seen = &mut seen[table];
            seen.resize(seen.len().max(at + 1), false);
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            assert!(at >= places.first, "{kind:?} {at} is still of the event");
            let (word, bit) = ((at - places.first) / 64, (at - places.first) % 64);
            let word = places.words[word];
            assert!(word.used >> bit & 1 == 1, "{kind:?} {at} is free");
            assert!(word.found >> bit & 1 == 1, "{kind:?} {at} was not found");
            match kind {
                Kind::List => {
                    let list = &self.lists[at];
                    left.extend(list.items.iter().map(|&item| (list.kind, item)));
                }
                Kind::Map => {
                    let map = &self.maps[at];
                    left.extend(map.keys.iter().map(|&key| (map.key_kind, key)));
                    left.extend(map.values.iter().map(|&item| (map.kind, item)));
                }
                Kind::Row(record) => {
                    let table = &self.tables[usize::from(record)];
                    for (field, column) in self.columns[table.first..][..table.width]
                        .iter()
                        .enumerate()
                    {
                        left.push((self.fields[table.first + field], column[at]));
                    }
                }
                _ => {}
            }
        }
    }
}

/// Mapping from 1-based packed handles (`1..=n`) to heap handles.
pub(crate) enum HandleMap {
    /// Packed handle `h >= 1` maps to `base + (h - 1)`.
    Contiguous(u64),
    /// Packed handle `h >= 1` maps to `handles[h - 1]`.
    Scatter(Vec<u64>),
}

impl HandleMap {
    #[inline]
    pub(crate) fn map(&self, handle: u64) -> u64 {
        if handle == 0 || handle == SOME_ZERO {
            return handle;
        }
        match self {
            HandleMap::Contiguous(base) => base + (handle - 1),
            HandleMap::Scatter(all) => all[place(handle) - 1],
        }
    }
}

impl List {
    fn new(budget: &Budget) -> Self {
        Self {
            items: Vec::new_in(budget.lasts.clone()),
            ty: 0,
            kind: Kind::Plain,
            code: 0,
            owner: Owner::Reg,
        }
    }
}

impl Map {
    fn new(budget: &Budget) -> Self {
        Self {
            keys: Vec::new_in(budget.lasts.clone()),
            values: Vec::new_in(budget.lasts.clone()),
            index: Vec::new_in(budget.lasts.clone()),
            used: 0,
            ty: 0,
            key_kind: Kind::Plain,
            kind: Kind::Plain,
            owner: Owner::Reg,
        }
    }
}
