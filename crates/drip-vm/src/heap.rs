//! Everything that a register can point to. A value is the number of its place in a table, never an address.
//! Place 0 of each table is the empty text, list or map, or the zero row, and never changes.

use drip_code::{Bug, Module, Type};
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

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

impl Kind {
    /// What [`Heap::share`] has to mark when such a value gets a second place.
    pub fn share(self) -> u8 {
        match self {
            Kind::List => LIST,
            Kind::Map => MAP,
            _ => 0,
        }
    }
}

pub struct List {
    pub items: Vec<u64>,
    ty: u16,
    /// `Kind::share` of the items.
    pub share: u8,
    /// It may be in a second place, so it has to be copied before a change.
    pub shared: bool,
}

pub struct Map {
    pub keys: Vec<u64>,
    pub values: Vec<u64>,
    /// Empty while there are few keys. Else a hash table with places in `keys` plus 1, 0 where nothing ever was, and
    /// `GONE`. At most half of it is used.
    index: Vec<u32>,
    /// Places in `index` that aren't 0.
    used: usize,
    ty: u16,
    text_keys: bool,
    pub share: u8,
    pub shared: bool,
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
    pub texts: Vec<Vec<u8>>,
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
    /// Clean up at every chance.
    #[cfg(test)]
    always: bool,
    /// Bytes that were there from the start.
    #[cfg(test)]
    fixed: usize,
}

/// Counts the bytes of every block here.
struct Budget {
    held: usize,
    limit: usize,
    /// Clean up once this much is held.
    next: usize,
}

/// Cleaning up less memory than this isn't worth it.
const PAUSE: usize = 256 * 1024;

impl Budget {
    fn left(&self) -> usize {
        self.limit.saturating_sub(self.held)
    }

    /// Makes room for exactly `more` items.
    fn fit<T>(&mut self, list: &mut Vec<T>, more: usize) -> Result<(), Bug> {
        let before = list.capacity();
        let needed = list.len().saturating_add(more).saturating_sub(before);
        if needed.saturating_mul(size_of::<T>()) > self.left() {
            return Err(Bug::Memory);
        }
        list.try_reserve_exact(more).map_err(|_| Bug::Memory)?;
        self.held += (list.capacity() - before) * size_of::<T>();
        Ok(())
    }

    /// Makes room for one more item, and for later ones too. Close to the limit it takes half of what is left, so
    /// that it neither fails early nor copies the list for each new item.
    fn grow<T>(&mut self, list: &mut Vec<T>) -> Result<(), Bug> {
        if list.len() < list.capacity() {
            return Ok(());
        }
        let half = self.left() / size_of::<T>() / 2;
        self.fit(list, list.len().max(4).min(half).max(1))
    }

    fn free<T>(&mut self, list: Vec<T>) {
        self.held -= list.capacity() * size_of::<T>();
    }

    /// Cuts off the end of a table, and gives memory back when most of it is empty.
    fn cut<T>(&mut self, table: &mut Vec<T>, len: usize) {
        table.truncate(len);
        let before = table.capacity();
        if before > 64 && before / 4 > len {
            table.shrink_to(len * 2);
            self.held -= (before - table.capacity()) * size_of::<T>();
        }
    }

    fn plan_next(&mut self) {
        let pause = self.held.max(PAUSE).min(self.left() / 2);
        // With little left, cleaning up all the time would cost more than it finds.
        self.next = self.held.saturating_add(pause.max(self.held / 16));
    }
}

/// Which places of a table are in use. While marking, those that were found but not yet read form a chain, so
/// marking needs no memory of its own and no recursion.
struct Places {
    /// `FREE`, `LIVE`, or already found: the next one in the chain, or 0 at its end.
    link: Vec<u32>,
    chain: u32,
    /// The places before this one stay for ever.
    first: usize,
    free: usize,
    /// No place before this one is free.
    from: usize,
}

const FREE: u32 = u32::MAX;
const LIVE: u32 = u32::MAX - 1;

impl Places {
    fn new(first: usize) -> Self {
        Self {
            link: vec![0; first],
            chain: 0,
            first,
            free: 0,
            from: first,
        }
    }

    fn reuse(&mut self) -> Option<usize> {
        if self.free == 0 {
            return None;
        }
        while self.link[self.from] != FREE {
            self.from += 1;
        }
        self.free -= 1;
        self.link[self.from] = LIVE;
        Some(self.from)
    }

    fn add(&mut self, budget: &mut Budget) -> Result<(), Bug> {
        if self.link.len() >= LIVE as usize {
            return Err(Bug::Memory);
        }
        budget.grow(&mut self.link)?;
        self.link.push(LIVE);
        Ok(())
    }

    fn has(&self, value: u64) -> bool {
        self.link.get(value as usize).is_some_and(|&l| l != FREE)
    }

    /// `SOME_ZERO` is outside of every table.
    fn mark(&mut self, value: u64) {
        if let Some(link) = self.link.get_mut(value as usize)
            && *link == LIVE
        {
            *link = self.chain;
            self.chain = value as u32;
        }
    }

    fn next(&mut self) -> Option<usize> {
        let place = self.chain as usize;
        if place == 0 {
            return None;
        }
        self.chain = self.link[place];
        Some(place)
    }

    /// Frees every place that wasn't found. The table can be cut to the length that this returns.
    fn sweep(&mut self, budget: &mut Budget, mut free: impl FnMut(&mut Budget, usize)) -> usize {
        self.chain = 0;
        self.free = 0;
        let mut end = self.first;
        for place in self.first..self.link.len() {
            match self.link[place] {
                FREE => self.free += 1,
                LIVE => {
                    free(budget, place);
                    self.link[place] = FREE;
                    self.free += 1;
                }
                _ => {
                    self.link[place] = LIVE;
                    end = place + 1;
                }
            }
        }
        self.free -= self.link.len() - end;
        self.from = self.first;
        budget.cut(&mut self.link, end);
        end
    }
}

struct Marks {
    texts: Places,
    lists: Places,
    maps: Places,
    rows: Vec<Places>,
    /// The tables with a chain. Each is in here once at most, so it never grows.
    waiting: Vec<u16>,
    waits: Vec<bool>,
}

impl Marks {
    fn mark(&mut self, kind: Kind, value: u64) {
        match kind {
            Kind::Plain => {}
            Kind::Text => self.texts.mark(value),
            Kind::List => self.lists.mark(value),
            Kind::Map => self.maps.mark(value),
            Kind::Row(record) => {
                let at = usize::from(record);
                self.rows[at].mark(value);
                if self.rows[at].chain != 0 && !self.waits[at] {
                    self.waits[at] = true;
                    self.waiting.push(record);
                }
            }
        }
    }
}

/// Puts something in a free place of its table, or in a new one.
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
    budget.grow(table)?;
    places.add(budget)?;
    table.push(value);
    Ok(table.len() - 1)
}

impl Heap {
    pub fn new(module: &Module, limit: usize) -> Self {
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
        let mut texts = vec![Vec::new()];
        texts.extend(module.texts.iter().map(|text| text.as_bytes().to_vec()));
        let mut budget = Budget {
            held: 0,
            limit,
            next: 0,
        };
        budget.plan_next();
        #[cfg_attr(not(test), expect(unused_mut))]
        let mut heap = Self {
            lists: vec![List {
                items: Vec::new(),
                ty: 0,
                share: 0,
                shared: true,
            }],
            maps: vec![Map {
                shared: true,
                ..Map::new(0, false, 0)
            }],
            marks: Marks {
                texts: Places::new(texts.len()),
                lists: Places::new(1),
                maps: Places::new(1),
                rows: tables.iter().map(|_| Places::new(1)).collect(),
                waiting: Vec::with_capacity(tables.len()),
                waits: vec![false; tables.len()],
            },
            texts,
            columns,
            tables,
            types,
            same,
            kinds,
            budget,
            hasher: RandomState::new(),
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

    /// Marks a list or map that gets a second place. `how` is `Kind::share` of its type.
    #[inline]
    pub fn share(&mut self, how: u8, value: u64) {
        if how != 0 {
            self.mark_shared(how, value);
        }
    }

    fn mark_shared(&mut self, how: u8, value: u64) {
        let at = value as usize;
        // `SOME_ZERO` isn't in the table.
        match how {
            LIST => {
                if let Some(list) = self.lists.get_mut(at) {
                    list.shared = true;
                }
            }
            _ => {
                if let Some(map) = self.maps.get_mut(at) {
                    map.shared = true;
                }
            }
        }
    }

    // Text

    #[inline(never)]
    pub fn join(&mut self, a: u64, b: u64) -> Result<u64, Bug> {
        let (left, right) = (&self.texts[a as usize], &self.texts[b as usize]);
        if left.is_empty() {
            return Ok(b);
        }
        if right.is_empty() {
            return Ok(a);
        }
        let mut text = Vec::new();
        self.budget.fit(&mut text, left.len() + right.len())?;
        text.extend_from_slice(left);
        text.extend_from_slice(right);
        self.keep_text(text)
    }

    #[inline(never)]
    pub fn int_text(&mut self, value: i64) -> Result<u64, Bug> {
        let digits = value.to_string();
        let mut text = Vec::new();
        self.budget.fit(&mut text, digits.len())?;
        text.extend_from_slice(digits.as_bytes());
        self.keep_text(text)
    }

    /// The bytes of `text` are counted already.
    fn keep_text(&mut self, text: Vec<u8>) -> Result<u64, Bug> {
        let bytes = text.capacity();
        let at = place(
            &mut self.budget,
            &mut self.marks.texts,
            &mut self.texts,
            text,
        );
        if at.is_err() {
            self.budget.held -= bytes;
        }
        at.map(|at| at as u64)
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
            places.link.len() - 1
        };
        for at in 0..self.tables[record].refs.len() {
            let (field, kind) = self.tables[record].refs[at];
            self.share(kind.share(), fields[field]);
        }
        Ok(row as u64)
    }

    // Lists

    /// A list with the same items that is in no second place. Only the empty one needs to be told its type.
    #[inline(never)]
    pub fn copy_list(&mut self, list: u64, ty: Option<u16>) -> Result<u64, Bug> {
        let ty = ty.map_or(self.lists[list as usize].ty, |ty| {
            self.same[usize::from(ty)]
        });
        let Type::List(item) = self.types[usize::from(ty)] else {
            unreachable!("the check wants a list here")
        };
        let share = self.kinds[usize::from(item)].share();
        let empty = List {
            items: Vec::new(),
            ty,
            share,
            shared: false,
        };
        let at = place(
            &mut self.budget,
            &mut self.marks.lists,
            &mut self.lists,
            empty,
        )?;
        let mut items = Vec::new();
        let old = &self.lists[list as usize].items;
        self.budget.fit(&mut items, old.len())?;
        items.extend_from_slice(old);
        // What it holds is in two lists now.
        if share != 0 {
            for &item in &items {
                self.mark_shared(share, item);
            }
        }
        self.lists[at].items = items;
        Ok(at as u64)
    }

    /// Gives back the list to use from now on.
    #[inline(never)]
    pub fn push(&mut self, mut list: u64, item: u64, ty: u16) -> Result<u64, Bug> {
        if self.lists[list as usize].shared {
            list = self.copy_list(list, Some(ty))?;
        }
        let to = &mut self.lists[list as usize];
        self.budget.grow(&mut to.items)?;
        to.items.push(item);
        let share = to.share;
        self.share(share, item);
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

    fn hash(&self, text: bool, key: u64) -> usize {
        let hash = if text {
            self.hasher.hash_one(&self.texts[key as usize])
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
            if map.text_keys {
                self.same_text(other, key)
            } else {
                other == key
            }
        };
        if map.index.is_empty() {
            return map.keys.iter().position(|&other| same(other));
        }
        let mask = map.index.len() - 1;
        let mut at = self.hash(map.text_keys, key) & mask;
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

    fn copy_map(&mut self, map: u64, ty: u16) -> Result<u64, Bug> {
        let ty = self.same[usize::from(ty)];
        let Type::Map(key, value) = self.types[usize::from(ty)] else {
            unreachable!("the check wants a map here")
        };
        let text_keys = self.kinds[usize::from(key)] == Kind::Text;
        let share = self.kinds[usize::from(value)].share();
        let empty = Map::new(ty, text_keys, share);
        let at = place(
            &mut self.budget,
            &mut self.marks.maps,
            &mut self.maps,
            empty,
        )?;
        // In its place from the start, so that cleanup counts what a failure leaves behind.
        let [old, new] = self
            .maps
            .get_disjoint_mut([map as usize, at])
            .expect("the new place was free");
        self.budget.fit(&mut new.keys, old.keys.len())?;
        new.keys.extend_from_slice(&old.keys);
        self.budget.fit(&mut new.values, old.values.len())?;
        new.values.extend_from_slice(&old.values);
        self.budget.fit(&mut new.index, old.index.len())?;
        new.index.extend_from_slice(&old.index);
        new.used = old.used;
        if share != 0 {
            for item in 0..self.maps[at].values.len() {
                self.mark_shared(share, self.maps[at].values[item]);
            }
        }
        Ok(at as u64)
    }

    /// Gives back the map to use from now on.
    #[inline(never)]
    pub fn set_key(&mut self, mut map: u64, key: u64, value: u64, ty: u16) -> Result<u64, Bug> {
        let found = self.find(map, key);
        if self.maps[map as usize].shared {
            map = self.copy_map(map, ty)?;
        }
        if let Some(at) = found {
            self.maps[map as usize].values[at] = value;
        } else {
            let to = &mut self.maps[map as usize];
            self.budget.grow(&mut to.keys)?;
            self.budget.grow(&mut to.values)?;
            self.index_room(map)?;
            let to = &mut self.maps[map as usize];
            to.keys.push(key);
            to.values.push(value);
            if !to.index.is_empty() {
                self.index_last(map);
            }
        }
        let share = self.maps[map as usize].share;
        self.share(share, value);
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
        let mut index = Vec::new();
        self.budget.fit(&mut index, size)?;
        index.resize(size, 0);
        self.budget.free(std::mem::replace(&mut to.index, index));
        to.used = 0;
        for place in 0..len {
            self.index_key(map, place);
        }
        Ok(())
    }

    fn index_last(&mut self, map: u64) {
        self.index_key(map, self.maps[map as usize].keys.len() - 1);
    }

    fn index_key(&mut self, map: u64, place: usize) {
        let from = &self.maps[map as usize];
        let hash = self.hash(from.text_keys, from.keys[place]);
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
            map = self.copy_map(map, from.ty)?;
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
        self.budget.held >= self.budget.next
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
        fn bytes<T>(list: &Vec<T>) -> usize {
            list.capacity() * size_of::<T>()
        }
        // The text of the module is free.
        let texts = &self.texts[self.marks.texts.first..];
        let mut all = texts.iter().map(bytes).sum::<usize>();
        all += self.lists.iter().map(|l| bytes(&l.items)).sum::<usize>();
        let maps = self.maps.iter();
        all += maps
            .map(|m| bytes(&m.keys) + bytes(&m.values) + bytes(&m.index))
            .sum::<usize>();
        all += self.columns.iter().map(bytes).sum::<usize>();
        all += bytes(&self.texts) + bytes(&self.lists) + bytes(&self.maps);
        let marks = &self.marks;
        let places = [&marks.texts, &marks.lists, &marks.maps];
        all += places.iter().map(|p| bytes(&p.link)).sum::<usize>();
        all += marks.rows.iter().map(|p| bytes(&p.link)).sum::<usize>();
        all
    }

    /// Frees everything that the roots don't lead to.
    pub fn clean(&mut self, roots: impl Iterator<Item = (Kind, u64)>) {
        let marks = &mut self.marks;
        for (kind, value) in roots {
            marks.mark(kind, value);
        }
        let kind = |ty: u16| self.kinds[usize::from(ty)];
        loop {
            if let Some(at) = marks.lists.next() {
                let list = &self.lists[at];
                if let Type::List(item) = self.types[usize::from(list.ty)]
                    && kind(item) != Kind::Plain
                {
                    for &value in &list.items {
                        marks.mark(kind(item), value);
                    }
                }
            } else if let Some(at) = marks.maps.next() {
                let map = &self.maps[at];
                if let Type::Map(key, item) = self.types[usize::from(map.ty)] {
                    for (&k, &v) in map.keys.iter().zip(&map.values) {
                        marks.mark(kind(key), k);
                        marks.mark(kind(item), v);
                    }
                }
            } else if let Some(record) = marks.waiting.pop() {
                let table = &self.tables[usize::from(record)];
                while let Some(row) = marks.rows[usize::from(record)].next() {
                    for &(field, kind) in &table.refs {
                        marks.mark(kind, self.columns[table.first + field][row]);
                    }
                }
                marks.waits[usize::from(record)] = false;
            } else {
                break;
            }
        }
        let budget = &mut self.budget;
        let texts = &mut self.texts;
        let end = marks.texts.sweep(budget, |budget, at| {
            budget.free(std::mem::take(&mut texts[at]));
        });
        budget.cut(texts, end);
        let lists = &mut self.lists;
        let end = marks.lists.sweep(budget, |budget, at| {
            budget.free(std::mem::take(&mut lists[at].items));
        });
        budget.cut(lists, end);
        let maps = &mut self.maps;
        let end = marks.maps.sweep(budget, |budget, at| {
            budget.free(std::mem::take(&mut maps[at].keys));
            budget.free(std::mem::take(&mut maps[at].values));
            budget.free(std::mem::take(&mut maps[at].index));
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

impl Map {
    fn new(ty: u16, text_keys: bool, share: u8) -> Self {
        Self {
            keys: Vec::new(),
            values: Vec::new(),
            index: Vec::new(),
            used: 0,
            ty,
            text_keys,
            share,
            shared: false,
        }
    }
}
