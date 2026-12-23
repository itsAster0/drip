//! Everything that a register can point to. A value is the number of its place in a table, never an address.
//! Place 0 of each table is the empty text, list or map, or the zero row, and never changes.
//!
//! The next places of the texts, lists and maps are for what an event makes. Its blocks are in the arena, and all of it
//! is gone when the event ends. The places after those last until cleanup. Records always last. Two rules hold:
//! - Nothing that lasts holds something of the event. [`Heap::store`] copies it out first.
//! - Only registers, and what the event made, lead to something of the event. So when the arena is full, moving what
//!   the registers lead to is enough, and the arena can start again.

use crate::Arena;
use crate::space::{Block, Pool, Space, block_size};
use drip_code::{Bug, Module, Type};
use std::alloc::Allocator;
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::io::Write;
use std::rc::Rc;

/// `Some` of a value that is zero, because zero is `nil`.
pub const SOME_ZERO: u64 = u64::MAX;

/// What a value points to. The same for `T` and `Opt(T)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Plain,
    Text,
    List,
    Map,
    Row(u16),
}

const LIST: u8 = 1;
const MAP: u8 = 2;
const TEXT: u8 = 3;

impl Kind {
    /// What [`Heap::share`] and [`Heap::store`] have to know: 0 when there is nothing to do for such a value.
    pub fn code(self) -> u8 {
        match self {
            Kind::List => LIST,
            Kind::Map => MAP,
            Kind::Text => TEXT,
            Kind::Plain | Kind::Row(_) => 0,
        }
    }
}

pub struct List {
    pub items: Block<u64>,
    ty: u16,
    /// `Kind::code` of the items.
    pub code: u8,
    /// It may be in a second place, so it has to be copied before a change. Everything inside a list, map or record is
    /// marked when it's put there, so taking it out or copying what is around it needs no mark.
    pub shared: bool,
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
    /// `Kind::code` of the keys and of the values.
    key_code: u8,
    code: u8,
    shared: bool,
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

pub struct Heap {
    pub texts: Vec<Block<u8>>,
    pub lists: Vec<List>,
    pub maps: Vec<Map>,
    /// One for each field of each record.
    pub columns: Vec<Vec<u64>>,
    pub tables: Vec<Table>,
    /// The module's types, where equal ones have the number of the first.
    types: Vec<Type>,
    same: Vec<u16>,
    pub kinds: Vec<Kind>,
    marks: Marks,
    budget: Budget,
    hasher: RandomState,
    /// What the app keeps between runs, with the number of its type.
    pub slots: Vec<(u16, u64)>,
    /// Clean up at every chance.
    #[cfg(test)]
    always: bool,
    /// Bytes that were there from the start.
    #[cfg(test)]
    fixed: usize,
}

/// Counts the bytes that last, and gives out blocks.
struct Budget {
    held: usize,
    limit: usize,
    /// Clean up once this much is held.
    next: usize,
    event: Rc<Space>,
    lasts: Rc<Space>,
    /// The arena or the places for an event ran out. What didn't fit was made to last.
    full: bool,
}

/// Cleaning up less memory than this isn't worth it.
const PAUSE: usize = 256 * 1024;

impl Budget {
    fn left(&self) -> usize {
        self.limit.saturating_sub(self.held)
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
        self.held += block_size(list.capacity() * size_of::<T>()) - old;
        Ok(())
    }

    /// Makes room for one more item, and for later ones too. Close to the limit it takes half of what is left, so
    /// that it neither fails early nor copies the list for each new item.
    fn grow<T, A: Allocator>(&mut self, list: &mut Vec<T, A>) -> Result<(), Bug> {
        if list.len() < list.capacity() {
            return Ok(());
        }
        self.grow_by(list, list.len())
    }

    fn grow_by<T, A: Allocator>(&mut self, list: &mut Vec<T, A>, more: usize) -> Result<(), Bug> {
        let half = self.left() / size_of::<T>() / 2;
        self.fit(list, more.max(4).min(half).max(1))
    }

    /// The same for a block that may be in the arena. When that is full, the block moves to where it lasts.
    fn grow_block<T: Copy>(&mut self, list: &mut Block<T>) -> Result<(), Bug> {
        if list.len() < list.capacity() {
            return Ok(());
        }
        if matches!(**list.allocator(), Space::Event(_)) {
            if list.try_reserve_exact(list.len().max(4)).is_ok() {
                return Ok(());
            }
            self.full = true;
            let mut moved = Vec::new_in(self.lasts.clone());
            self.fit(&mut moved, list.len() + 1)?;
            moved.extend_from_slice(list);
            *list = moved;
        }
        self.grow(list)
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
            self.held -= block_size(block.capacity() * size_of::<T>());
        }
        *block = Vec::new_in(self.lasts.clone());
    }

    /// Cuts off the end of a table, and gives memory back when a large one is mostly empty. A small one would only grow
    /// again until the next cleanup, so it stays as it is unless little memory is left.
    fn cut<T>(&mut self, table: &mut Vec<T>, len: usize) {
        table.truncate(len);
        let before = table.capacity() * size_of::<T>();
        let small = if before > self.left() { 0 } else { PAUSE };
        if before > small && table.capacity() / 4 > len {
            table.shrink_to((len * 2).max(small / size_of::<T>()));
            self.held -= block_size(before) - block_size(table.capacity() * size_of::<T>());
        }
    }

    fn plan_next(&mut self) {
        let pause = self.held.max(PAUSE).min(self.left() / 2);
        // With little left, cleaning up all the time would cost more than it finds.
        self.next = self.held.saturating_add(pause.max(self.held / 16));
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
}

/// The places of the bits that are set.
fn bits(mut word: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let bit = word.trailing_zeros();
        word &= word.wrapping_sub(1);
        (bit < 64).then_some(bit as usize)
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
        (value as usize).wrapping_sub(self.start) < self.first - self.start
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
        Some(self.first + self.from * 64 + bit)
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
        Ok(())
    }

    fn has(&self, value: u64) -> bool {
        let at = value as usize;
        if at < self.first {
            return at < self.start + self.taken;
        }
        let at = at - self.first;
        at < self.len && self.words[at / 64].used >> (at % 64) & 1 == 1
    }

    /// Cleanup found this value. It does nothing for one of the event, 0 and `SOME_ZERO`.
    #[inline]
    fn find(&mut self, value: u64) {
        let at = (value as usize).wrapping_sub(self.first);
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
        if self.leads && !waits {
            word.next = NONE;
            let at = (at / 64) as u32;
            if self.head == NONE {
                self.head = at;
            } else {
                self.words[self.tail as usize].next = at;
            }
            self.tail = at;
        }
    }

    /// The next word with something to read, and which of its places to read.
    fn next_word(&mut self) -> Option<(usize, u64)> {
        let at = self.head as usize;
        // `NONE` is outside of every table.
        let word = self.words.get_mut(at)?;
        self.head = word.next;
        let read = word.found & !word.read;
        word.read = word.found;
        Some((at, read))
    }

    /// Frees every place that wasn't found. The table can be cut to the length that this returns.
    fn sweep(&mut self, budget: &mut Budget, mut free: impl FnMut(&mut Budget, usize)) -> usize {
        self.free = 0;
        let mut len = 0;
        for (at, word) in self.words.iter_mut().enumerate() {
            for bit in bits(word.used & !word.found) {
                free(budget, self.first + at * 64 + bit);
            }
            *word = Word {
                used: word.found,
                ..Word::default()
            };
            if word.used != 0 {
                let end = at * 64 + 64 - word.used.leading_zeros() as usize;
                // Those between the last end and this one that aren't used.
                self.free += end - len - word.used.count_ones() as usize;
                len = end;
            }
        }
        self.len = len;
        self.from = 0;
        budget.cut(&mut self.words, len.div_ceil(64));
        self.first + len
    }
}

struct Marks {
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
        };
        values.for_each(|value| places.find(value));
        if let Kind::Row(record) = kind
            && places.head != NONE
            && !std::mem::replace(&mut self.waits[usize::from(record)], true)
        {
            self.waiting.push(record);
        }
    }
}

/// Puts something in a free place that lasts, or in a new one.
fn place<T>(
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
        budget.grow_by(table, table.len() - places.first)?;
    }
    places.add(budget)?;
    table.push(value);
    Ok(table.len() - 1)
}

impl Heap {
    /// The event may take `event` bytes, and has places for things of about the size that is usual.
    pub fn new(module: &Module, limit: usize, event: usize) -> Self {
        let mut seen = HashMap::new();
        let (mut types, mut same, mut kinds) = (Vec::new(), Vec::<u16>::new(), Vec::<Kind>::new());
        for (at, &ty) in (0u16..=u16::MAX).zip(&module.types) {
            let first = |t: u16| same[usize::from(t)];
            let ty = match ty {
                Type::List(item) => Type::List(first(item)),
                Type::Map(key, value) => Type::Map(first(key), first(value)),
                Type::Opt(value) => Type::Opt(first(value)),
                other => other,
            };
            kinds.push(match ty {
                Type::Int | Type::Num | Type::Bool => Kind::Plain,
                Type::Text => Kind::Text,
                Type::List(_) => Kind::List,
                Type::Map(..) => Kind::Map,
                Type::Record(record) => Kind::Row(record),
                Type::Opt(value) => kinds[usize::from(value)],
            });
            types.push(ty);
            same.push(*seen.entry(ty).or_insert(at));
        }
        let mut columns = Vec::new();
        let mut tables = Vec::new();
        for fields in &module.records {
            let kinds = fields.iter().map(|&ty| kinds[usize::from(ty)]);
            tables.push(Table {
                first: columns.len(),
                width: fields.len(),
                refs: kinds
                    .enumerate()
                    .filter(|(_, kind)| *kind != Kind::Plain)
                    .collect(),
            });
            columns.extend(fields.iter().map(|_| vec![0]));
        }
        let mut budget = Budget {
            held: 0,
            limit,
            next: 0,
            event: Rc::new(Space::Event(Arena::new(event))),
            lasts: Rc::new(Space::Lasts(Pool::new())),
            full: false,
        };
        let empty = || Vec::new_in(budget.lasts.clone());
        let mut texts = vec![empty()];
        for text in &module.texts {
            let mut block = empty();
            block.extend_from_slice(text.as_bytes());
            texts.push(block);
        }
        let marks = Marks {
            texts: Places::new(texts.len(), event / 512, false),
            lists: Places::new(1, event / 2048, true),
            maps: Places::new(1, event / 8192, true),
            rows: tables
                .iter()
                .map(|table: &Table| Places::new(1, 0, !table.refs.is_empty()))
                .collect(),
            waiting: Vec::with_capacity(tables.len()),
            waits: vec![false; tables.len()],
            copies: Vec::with_capacity(event / 2048 + event / 8192 + 1),
        };
        texts.resize_with(marks.texts.first, empty);
        let mut lists = Vec::new();
        lists.resize_with(marks.lists.first, || List::new(&budget));
        lists[0].shared = true;
        let mut maps = Vec::new();
        maps.resize_with(marks.maps.first, || Map::new(&budget));
        maps[0].shared = true;
        budget.plan_next();
        #[cfg_attr(not(test), expect(unused_mut))]
        let mut heap = Self {
            lists,
            maps,
            marks,
            texts,
            columns,
            tables,
            types,
            same,
            kinds,
            budget,
            hasher: RandomState::new(),
            slots: Vec::new(),
            #[cfg(test)]
            always: false,
            #[cfg(test)]
            fixed: 0,
        };
        #[cfg(test)]
        {
            heap.fixed = heap.bytes();
        }
        heap
    }

    /// Whether this is a value of the type, so that instructions can rely on it.
    pub fn has(&self, value: u64, ty: u16) -> bool {
        let ty = self.same[usize::from(ty)];
        let at = value as usize;
        match self.types[usize::from(ty)] {
            Type::Int | Type::Num => true,
            Type::Bool => value <= 1,
            Type::Text => self.marks.texts.has(value),
            Type::List(_) => value == 0 || self.marks.lists.has(value) && self.lists[at].ty == ty,
            Type::Map(..) => value == 0 || self.marks.maps.has(value) && self.maps[at].ty == ty,
            Type::Record(record) => self.marks.rows[usize::from(record)].has(value),
            Type::Opt(inner) => value == SOME_ZERO || self.has(value, inner),
        }
    }

    /// Marks a list or map that gets a second place. `code` is `Kind::code` of its type.
    #[inline]
    pub fn share(&mut self, code: u8, value: u64) {
        if code != 0 {
            self.mark_shared(code, value);
        }
    }

    fn mark_shared(&mut self, code: u8, value: u64) {
        let at = value as usize;
        // `SOME_ZERO` isn't in the table.
        match code {
            LIST => {
                if let Some(list) = self.lists.get_mut(at) {
                    list.shared = true;
                }
            }
            MAP => {
                if let Some(map) = self.maps.get_mut(at) {
                    map.shared = true;
                }
            }
            _ => {}
        }
    }

    // Copying out

    /// Gives what to put into something that lasts, instead of this value.
    #[inline(never)]
    pub fn store(&mut self, code: u8, value: u64) -> Result<u64, Bug> {
        self.mark_shared(code, value);
        let kind = match code {
            LIST => Kind::List,
            MAP => Kind::Map,
            TEXT => Kind::Text,
            _ => return Ok(value),
        };
        let stored = self.copy_out(kind, value);
        let settled = self.settle();
        self.or_forget(stored.and_then(|value| settled.map(|()| value)))
    }

    /// The copy that lasts of something the event made. Each is copied only once, however often it's stored. What a new
    /// copy holds is still of the event until `settle`.
    fn copy_out(&mut self, kind: Kind, value: u64) -> Result<u64, Bug> {
        let places = match kind {
            Kind::Text => &self.marks.texts,
            Kind::List => &self.marks.lists,
            Kind::Map => &self.marks.maps,
            Kind::Plain | Kind::Row(_) => return Ok(value),
        };
        if !places.is_event(value) {
            return Ok(value);
        }
        let from = value as usize;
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
                self.marks.texts.copied[at] = to as u32;
                to
            }
            Kind::List => {
                let to = self.list_like(from, false)?;
                self.lists[to].shared = self.lists[from].shared;
                self.marks.lists.copied[at] = to as u32;
                to
            }
            _ => {
                let to = self.map_like(from, false)?;
                self.maps[to].shared = self.maps[from].shared;
                self.marks.maps.copied[at] = to as u32;
                to
            }
        };
        Ok(to as u64)
    }

    /// Copies out what the new copies hold, until nothing that lasts holds something of the event.
    fn settle(&mut self) -> Result<(), Bug> {
        while let Some((kind, at)) = self.marks.copies.pop() {
            if kind == Kind::List {
                let kind = self.item_kinds(self.lists[at].ty).1;
                for n in 0..self.lists[at].items.len() {
                    self.lists[at].items[n] = self.copy_out(kind, self.lists[at].items[n])?;
                }
            } else {
                let (key, value) = self.item_kinds(self.maps[at].ty);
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
        place(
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

    #[inline(never)]
    pub fn join(&mut self, a: u64, b: u64) -> Result<u64, Bug> {
        let (a, b) = (a as usize, b as usize);
        if self.texts[a].is_empty() {
            return Ok(b as u64);
        }
        if self.texts[b].is_empty() {
            return Ok(a as u64);
        }
        let event = Self::for_event(&mut self.budget, &self.marks.texts);
        let to = self.place_text(event)?;
        let len = self.texts[a].len() + self.texts[b].len();
        let mut text = self.budget.block(event, len)?;
        text.extend_from_slice(&self.texts[a]);
        text.extend_from_slice(&self.texts[b]);
        self.texts[to] = text;
        Ok(to as u64)
    }

    #[inline(never)]
    pub fn int_text(&mut self, value: i64) -> Result<u64, Bug> {
        // `i64::MIN` has 20 characters.
        let mut digits = [0; 20];
        let mut rest = &mut digits[..];
        write!(rest, "{value}").expect("there is room for every number");
        let len = 20 - rest.len();
        let event = Self::for_event(&mut self.budget, &self.marks.texts);
        let to = self.place_text(event)?;
        let mut text = self.budget.block(event, len)?;
        text.extend_from_slice(&digits[..len]);
        self.texts[to] = text;
        Ok(to as u64)
    }

    #[inline(never)]
    pub fn same_text(&self, a: u64, b: u64) -> bool {
        a == b || self.texts[a as usize] == self.texts[b as usize]
    }

    /// Unicode characters: every byte that doesn't go on with one.
    #[inline(never)]
    pub fn text_len(&self, text: u64) -> usize {
        let starts = |byte: &&u8| **byte & 0xC0 != 0x80;
        self.texts[text as usize].iter().filter(starts).count()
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
        for at in 0..self.tables[record].refs.len() {
            let (field, kind) = self.tables[record].refs[at];
            if kind.code() != 0 {
                let value = self.store(kind.code(), fields[field])?;
                self.columns[self.tables[record].first + field][row] = value;
            }
        }
        Ok(row as u64)
    }

    // Lists

    /// A new list with the same items. If it lasts, `settle` has to come after this.
    fn list_like(&mut self, list: usize, event: bool) -> Result<usize, Bug> {
        let to = if event {
            self.marks.lists.take()
        } else {
            let empty = List::new(&self.budget);
            place(
                &mut self.budget,
                &mut self.marks.lists,
                &mut self.lists,
                empty,
            )?
        };
        let mut items = self.budget.block(event, self.lists[list].items.len())?;
        items.extend_from_slice(&self.lists[list].items);
        let (ty, code) = (self.lists[list].ty, self.lists[list].code);
        self.lists[to] = List {
            items,
            ty,
            code,
            shared: false,
        };
        if !event && code != 0 {
            self.marks.copies.push((Kind::List, to));
        }
        Ok(to)
    }

    /// A list with the same items that is in no second place. Only the empty one needs to be told its type.
    #[inline(never)]
    pub fn copy_list(&mut self, list: u64, ty: Option<u16>) -> Result<u64, Bug> {
        let event = Self::for_event(&mut self.budget, &self.marks.lists);
        let to = self.list_like(list as usize, event);
        let settled = self.settle();
        let to = self.or_forget(to.and_then(|to| settled.map(|()| to)))?;
        if let Some(ty) = ty {
            let ty = self.same[usize::from(ty)];
            self.lists[to].ty = ty;
            self.lists[to].code = self.item_kinds(ty).1.code();
        }
        Ok(to as u64)
    }

    /// What to put into this list, map or record instead of `value`.
    fn put_in(&mut self, lasts: bool, code: u8, value: u64) -> Result<u64, Bug> {
        if code != 0 && lasts {
            return self.store(code, value);
        }
        self.share(code, value);
        Ok(value)
    }

    /// Gives back the list to use from now on.
    #[inline(never)]
    pub fn push(&mut self, mut list: u64, item: u64, ty: u16) -> Result<u64, Bug> {
        if self.lists[list as usize].shared {
            list = self.copy_list(list, Some(ty))?;
        }
        let lasts = !self.marks.lists.is_event(list);
        let item = self.put_in(lasts, self.lists[list as usize].code, item)?;
        let to = &mut self.lists[list as usize];
        self.budget.grow_block(&mut to.items)?;
        to.items.push(item);
        Ok(list)
    }

    /// Gives back the list to use from now on.
    #[inline(never)]
    pub fn set_item(&mut self, mut list: u64, at: usize, item: u64) -> Result<u64, Bug> {
        if at >= self.lists[list as usize].items.len() {
            return Err(Bug::Range);
        }
        if self.lists[list as usize].shared {
            list = self.copy_list(list, None)?;
        }
        let lasts = !self.marks.lists.is_event(list);
        let item = self.put_in(lasts, self.lists[list as usize].code, item)?;
        self.lists[list as usize].items[at] = item;
        Ok(list)
    }

    #[inline(never)]
    pub fn remove_item(&mut self, mut list: u64, at: usize) -> Result<u64, Bug> {
        let from = &self.lists[list as usize];
        if at >= from.items.len() {
            return Err(Bug::Range);
        }
        if from.shared {
            list = self.copy_list(list, None)?;
        }
        self.lists[list as usize].items.remove(at);
        Ok(list)
    }

    // Maps

    fn hash(&self, code: u8, key: u64) -> usize {
        let hash = if code == TEXT {
            self.hasher.hash_one(&self.texts[key as usize][..])
        } else {
            self.hasher.hash_one(key)
        };
        hash as usize
    }

    /// The place of a key.
    #[inline(never)]
    pub fn find(&self, map: u64, key: u64) -> Option<usize> {
        let map = &self.maps[map as usize];
        let same = |other: u64| {
            if map.key_code == TEXT {
                self.same_text(other, key)
            } else {
                other == key
            }
        };
        if map.index.is_empty() {
            return map.keys.iter().position(|&other| same(other));
        }
        let mask = map.index.len() - 1;
        let mut at = self.hash(map.key_code, key) & mask;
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
            place(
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
        new.key_code = old.key_code;
        new.code = old.code;
        new.shared = false;
        if !event && (old.key_code, old.code) != (0, 0) {
            self.marks.copies.push((Kind::Map, to));
        }
        Ok(to)
    }

    /// A map with the same items that is in no second place. Only the empty one needs to be told its type.
    fn copy_map(&mut self, map: u64, ty: Option<u16>) -> Result<u64, Bug> {
        let event = Self::for_event(&mut self.budget, &self.marks.maps);
        let to = self.map_like(map as usize, event);
        let settled = self.settle();
        let to = self.or_forget(to.and_then(|to| settled.map(|()| to)))?;
        if let Some(ty) = ty {
            let ty = self.same[usize::from(ty)];
            let (key, value) = self.item_kinds(ty);
            let new = &mut self.maps[to];
            (new.ty, new.key_code, new.code) = (ty, key.code(), value.code());
        }
        Ok(to as u64)
    }

    /// Gives back the map to use from now on.
    #[inline(never)]
    pub fn set_key(&mut self, mut map: u64, key: u64, value: u64, ty: u16) -> Result<u64, Bug> {
        let found = self.find(map, key);
        if self.maps[map as usize].shared {
            map = self.copy_map(map, Some(ty))?;
        }
        let lasts = !self.marks.maps.is_event(map);
        let value = self.put_in(lasts, self.maps[map as usize].code, value)?;
        if let Some(at) = found {
            self.maps[map as usize].values[at] = value;
            return Ok(map);
        }
        let key = self.put_in(lasts, self.maps[map as usize].key_code, key)?;
        let to = &mut self.maps[map as usize];
        self.budget.grow_block(&mut to.keys)?;
        self.budget.grow_block(&mut to.values)?;
        self.index_room(map)?;
        let to = &mut self.maps[map as usize];
        to.keys.push(key);
        to.values.push(value);
        if !to.index.is_empty() {
            self.index_key(map, self.maps[map as usize].keys.len() - 1);
        }
        Ok(map)
    }

    /// Makes the index ready for one more key.
    fn index_room(&mut self, map: u64) -> Result<(), Bug> {
        let to = &mut self.maps[map as usize];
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

    fn index_key(&mut self, map: u64, place: usize) {
        let from = &self.maps[map as usize];
        let hash = self.hash(from.key_code, from.keys[place]);
        let to = &mut self.maps[map as usize];
        let mask = to.index.len() - 1;
        let mut at = hash & mask;
        while to.index[at] != 0 {
            at = (at + 1) & mask;
        }
        to.index[at] = place as u32 + 1;
        to.used += 1;
    }

    #[inline(never)]
    pub fn remove_key(&mut self, mut map: u64, key: u64) -> Result<u64, Bug> {
        let Some(at) = self.find(map, key) else {
            return Ok(map);
        };
        let from = &self.maps[map as usize];
        if from.shared {
            map = self.copy_map(map, None)?;
        }
        let to = &mut self.maps[map as usize];
        to.keys.remove(at);
        to.values.remove(at);
        let gone = at as u32 + 1;
        for place in &mut to.index {
            if *place == gone {
                *place = GONE;
            } else if *place > gone && *place != GONE {
                *place -= 1;
            }
        }
        Ok(map)
    }

    // Cleanup

    #[inline]
    pub fn is_due(&self) -> bool {
        self.budget.held >= self.budget.next || self.budget.full
    }

    #[cfg(test)]
    pub fn always(&mut self) {
        self.always = true;
        self.budget.next = 0;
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
        held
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

    /// Moves what the roots lead to out of the arena, and starts it again. Then frees what nothing leads to, if enough
    /// was made since the last time.
    ///
    /// # Safety
    /// The roots are good values, and nothing else uses them.
    pub unsafe fn clean(
        &mut self,
        roots: impl Iterator<Item = (Kind, *mut u64)> + Clone,
    ) -> Result<(), Bug> {
        // What moves out may go over the limit for a moment, because there may be a lot to free.
        let limit = std::mem::replace(&mut self.budget.limit, usize::MAX);
        let mut moved = roots.clone().try_for_each(|(kind, root)| {
            // SAFETY: the caller promises that these are good, and only ours.
            unsafe { *root = self.copy_out(kind, *root)? };
            Ok(())
        });
        moved = moved.and_then(|()| self.settle());
        self.budget.limit = limit;
        self.or_forget(moved)?;
        self.end_event();
        if self.is_due() || self.budget.held > limit {
            // SAFETY: as above.
            self.mark(roots.map(|(kind, root)| (kind, unsafe { *root })));
            self.sweep();
        }
        if self.budget.held > limit {
            return Err(Bug::Memory);
        }
        Ok(())
    }

    fn end_event(&mut self) {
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

    /// Finds everything that the roots and the slots lead to.
    pub fn mark(&mut self, roots: impl Iterator<Item = (Kind, u64)>) {
        let marks = &mut self.marks;
        for (kind, value) in roots {
            marks.find(kind, std::iter::once(value));
        }
        for &(ty, value) in &self.slots {
            marks.find(self.kinds[usize::from(ty)], std::iter::once(value));
        }
        let kind = |ty: u16| self.kinds[usize::from(ty)];
        loop {
            if let Some((word, read)) = marks.lists.next_word() {
                for bit in bits(read) {
                    let list = &self.lists[marks.lists.first + word * 64 + bit];
                    if let Type::List(item) = self.types[usize::from(list.ty)] {
                        marks.find(kind(item), list.items.iter().copied());
                    }
                }
            } else if let Some((word, read)) = marks.maps.next_word() {
                for bit in bits(read) {
                    let map = &self.maps[marks.maps.first + word * 64 + bit];
                    if let Type::Map(key, item) = self.types[usize::from(map.ty)] {
                        marks.find(kind(key), map.keys.iter().copied());
                        marks.find(kind(item), map.values.iter().copied());
                    }
                }
            } else if let Some(record) = marks.waiting.pop() {
                let at = usize::from(record);
                let table = &self.tables[at];
                while let Some((word, read)) = marks.rows[at].next_word() {
                    let first = marks.rows[at].first + word * 64;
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
            } else {
                break;
            }
        }
    }

    /// Frees everything that `mark` didn't find.
    pub fn sweep(&mut self) {
        let (marks, budget) = (&mut self.marks, &mut self.budget);
        let texts = &mut self.texts;
        let end = marks.texts.sweep(budget, |budget, at| {
            budget.free(&mut texts[at]);
        });
        budget.cut(texts, end);
        let lists = &mut self.lists;
        let end = marks.lists.sweep(budget, |budget, at| {
            budget.free(&mut lists[at].items);
        });
        budget.cut(lists, end);
        let maps = &mut self.maps;
        let end = marks.maps.sweep(budget, |budget, at| {
            budget.free(&mut maps[at].keys);
            budget.free(&mut maps[at].values);
            budget.free(&mut maps[at].index);
        });
        budget.cut(maps, end);
        for (table, rows) in self.tables.iter().zip(&mut marks.rows) {
            let end = rows.sweep(budget, |_, _| {});
            for column in &mut self.columns[table.first..][..table.width] {
                budget.cut(column, end);
            }
        }
        budget.plan_next();
        #[cfg(test)]
        if self.always {
            budget.next = 0;
        }
    }
}

impl List {
    fn new(budget: &Budget) -> Self {
        Self {
            items: Vec::new_in(budget.lasts.clone()),
            ty: 0,
            code: 0,
            shared: false,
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
            key_code: 0,
            code: 0,
            shared: false,
        }
    }
}
