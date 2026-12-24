//! Joins the states marked `saved` to their files. It notices what changed, and gives all of it to the writer together.
//!
//! A state has an entry in the file for itself, and one for each record in it. So a change of one field writes one record.

use super::notes::Quick;
use super::room::{Room, time_of_use, unsure};
pub(super) use super::shape::put;
use super::shape::{Defaults, Entries, Fetched, Reader, Shapes, Writer, put_number};
use crate::saved::{self, Bytes, Changes, Saved};
use drip_code::Place;
use drip_code::border::{Cell, Code, Interpreter, Kept, Row, Source, State, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::rc::Rc;

/// What the module says about a `saved`
#[derive(Clone, Copy)]
pub struct Keeps {
    pub shape: u16,
    /// Something in it is private.
    pub private: bool,
    pub place: Place,
}

/// The entry of the state itself. Its records have the numbers from 1.
const ITSELF: u32 = 0;

type Numbers<T> = HashMap<u64, T, BuildHasherDefault<Quick>>;

struct Known {
    /// Of the version that says this. A newer one says it anew.
    version: u64,
    state: State,
    name: Bytes,
    shapes: Rc<Shapes>,
    shape: u16,
    private: bool,
    /// Where the app wants it. For a source that is `Open::place` alone.
    place: Place,
    /// `Shapes::describe`
    described: Vec<u8>,
    /// For a state of a source: the name of its value, and how many places after that one it is.
    source: Option<(Bytes, u32)>,
}

struct Entry {
    /// Nothing for the state itself
    record: Option<(Row, u16)>,
    /// The entries that this one leads to
    leads: Vec<u32>,
}

/// One `saved` in an open scope.
struct Open {
    known: Rc<Known>,
    /// What the keys of all its entries start with
    key: Vec<u8>,
    entries: Numbers<Entry>,
    /// The entry of each record, by `number_of`
    rows: Numbers<u32>,
    next: u32,
    /// Entries to write. Until the end of the event also those that are new, because a change of a new record needs no note.
    changed: Vec<u32>,
    /// The answer of a source is in the cache. That ends for all of its states when something else than its fetch sets its value: nothing
    /// would bring that back.
    place: Place,
    /// The script set it in this event.
    set: bool,
    /// Something of it is in `Store::changes`.
    given: bool,
    /// The files don't have it like this: it has its first value, or they have it in the shapes of another release. Then the
    /// first change writes all of it, and this is what it was before that.
    apart: Option<BTreeMap<u32, Vec<u8>>>,
}

pub struct Store {
    pub saved: Saved,
    /// The name of each kind of scope
    kinds: BTreeMap<u32, Bytes>,
    /// Each `saved` by its `first`
    states: BTreeMap<u32, Rc<Known>>,
    /// The kind of each scope, and what the keys of its values start with
    scopes: BTreeMap<u64, (u32, Vec<u8>)>,
    /// By scope and `first`
    open: BTreeMap<(u64, u32), Open>,
    /// What waits for the interpreter to ask for it
    fetched: BTreeMap<(u64, u32), Fetched>,
    /// What changed since the last write
    touched: Vec<Touch>,
    /// The events that set something in the answer of a source, each with the start of its key. Those that are over leave at `write`.
    unsure: BTreeSet<(Vec<u8>, u64)>,
    pub(super) changes: Changes,
    /// The files have something private that isn't sealed, from a release where it wasn't private yet.
    unsealed: bool,
    /// The keys that were forgotten since the last write start with these.
    forgotten: Vec<Vec<u8>>,
    too_deep: bool,
    pub(super) room: Room,
}

struct Touch {
    cell: Cell,
    /// The event that set it, but not a fetch or the engine
    by: Option<u64>,
}

fn number_of(row: Row) -> u64 {
    u64::from(row.record) << 32 | u64::from(row.row)
}

impl Store {
    pub fn new(saved: Saved) -> Self {
        Store {
            saved,
            kinds: BTreeMap::new(),
            states: BTreeMap::new(),
            scopes: BTreeMap::new(),
            open: BTreeMap::new(),
            fetched: BTreeMap::new(),
            touched: Vec::new(),
            unsure: BTreeSet::new(),
            changes: Changes::new(),
            unsealed: false,
            forgotten: Vec::new(),
            too_deep: false,
            room: Room::default(),
        }
    }

    /// `saved` is for each state.
    pub fn learn(
        &mut self,
        version: u64,
        code: &Code,
        saved: &[Option<Keeps>],
        shapes: Shapes,
        vm: &impl Interpreter,
    ) {
        let bytes = |name| Bytes::from(vm.text(name).as_bytes());
        let shapes = Rc::new(shapes);
        for kind in &code.kinds {
            self.kinds.insert(kind.kind, bytes(kind.name));
        }
        for (&state, &keeps) in code.states.iter().zip(saved) {
            let same = |old: &State| (old.kind, old.name) == (state.kind, state.name);
            self.states.retain(|_, old| !same(&old.state));
            let Some(Keeps {
                shape,
                private,
                place,
            }) = keeps
            else {
                self.open.retain(|_, open| !same(&open.known.state));
                continue;
            };
            let described = shapes.describe(shape);
            let of = |source: &Source| {
                let states = [source.value, source.updated, source.old];
                let at = states.iter().position(|&it| it == state.first)?;
                let value = code.states.iter().find(|it| it.first == source.value)?;
                Some((bytes(value.name), at as u32))
            };
            let source = code.sources.iter().find_map(of);
            self.open.retain(|_, open| {
                let known = &open.known;
                known.state.first != state.first
                    || ((known.private, known.place) == (private, place)
                        && known.source == source
                        && known.described == described)
            });
            let known = Known {
                version,
                state,
                name: bytes(state.name),
                described,
                shapes: shapes.clone(),
                shape,
                source,
                private,
                place,
            };
            self.states.insert(state.first, Rc::new(known));
        }
    }

    pub fn unload(&mut self, version: u64) {
        self.states.retain(|_, known| known.version != version);
    }

    /// What the keys of a scope with this key start with.
    fn path(&self, parent: u64, kind: u32, key: &[Value]) -> Vec<u8> {
        let mut path = Vec::new();
        if let Some(name) = self.kinds.get(&kind) {
            path.clone_from(&self.scopes[&parent].1);
            path.push(1);
            put(&mut path, name);
            put_number(&mut path, key.len());
            for part in key {
                match part {
                    Value::Int(n) => {
                        path.push(0);
                        path.extend(n.to_le_bytes());
                    }
                    Value::Bool(yes) => path.extend([1, u8::from(*yes)]),
                    Value::Text(text) => {
                        path.push(2);
                        put(&mut path, text.as_bytes());
                    }
                    _ => unreachable!("a key is numbers, Bools and texts"),
                }
            }
        }
        path
    }

    /// Call this before the scope gets its first values. When one with the same key closed just now and a task still has it, only the
    /// new one counts.
    pub fn open(&mut self, scope: u64, parent: u64, kind: u32, key: &[Value]) {
        let path = self.path(parent, kind, key);
        let scopes = &self.scopes;
        self.open.retain(|at, _| scopes[&at.0].1 != path);
        self.scopes.insert(scope, (kind, path));
    }

    pub fn close(&mut self, scope: u64) {
        self.scopes.remove(&scope);
        self.open.retain(|at, _| at.0 != scope);
        self.fetched.retain(|at, _| at.0 != scope);
    }

    /// No version has this state any more.
    pub fn leave(&mut self, scope: u64, first: u32) {
        self.open.remove(&(scope, first));
    }

    fn key(&self, scope: u64, known: &Known) -> Vec<u8> {
        self.key_with(scope, &known.name)
    }

    fn key_with(&self, scope: u64, name: &[u8]) -> Vec<u8> {
        let mut key = self.scopes[&scope].1.clone();
        key.push(0);
        put(&mut key, name);
        key
    }

    /// Whether there is any plain `saved` in the cache.
    pub fn has_cached(&self) -> bool {
        let mut all = self.states.values();
        all.any(|it| it.place == Place::Cache && it.source.is_none())
    }

    /// The scope and `first` of a plain `saved` in the cache that this cell belongs to.
    pub fn cached(&self, cell: Cell) -> Option<(u64, u32)> {
        let Cell::State { scope, value } = cell else {
            return None;
        };
        let (&first, known) = self.states.range(..=value).next_back()?;
        let is_in = value - first < known.state.count;
        let is = is_in && known.place == Place::Cache && known.source.is_none();
        is.then_some((scope, first))
    }

    /// What the keys of a value start with, when it's saved.
    pub fn answer(&self, scope: u64, value: u32) -> Option<Vec<u8>> {
        let known = self.states.get(&value)?;
        self.scopes
            .contains_key(&scope)
            .then(|| self.key(scope, known))
    }

    /// The states of this scope that aren't open yet.
    pub fn wanted(&self, scope: u64) -> Vec<u32> {
        let kind = self.scopes[&scope].0;
        let states = self.states.iter().filter(|(_, s)| s.state.kind == kind);
        let new = states.filter(|(first, _)| !self.open.contains_key(&(scope, **first)));
        new.map(|(&first, _)| first).collect()
    }

    fn entries(&self, key: &[u8]) -> Entries {
        let number = |whole: &[u8]| match whole[key.len()..].try_into() {
            Ok(number) => u32::from_be_bytes(number),
            Err(_) => ITSELF,
        };
        let files = self.saved.under(key);
        let mut all: Entries = files.map(|(k, v)| (number(k), v.clone())).collect();
        all.sort_by_key(|entry| entry.0);
        for (key, change) in under(&self.changes, key) {
            let place = all.binary_search_by_key(&number(key), |entry| entry.0);
            match (place, change) {
                (Ok(at), Some(new)) => all[at].1 = new.bytes.clone(),
                (Ok(at), None) => drop(all.remove(at)),
                (Err(at), Some(new)) => all.insert(at, (number(key), new.bytes.clone())),
                (Err(_), None) => {}
            }
        }
        all
    }

    /// The functions for fields that the files may not have, and their version.
    pub fn missing(&self, scope: u64, first: u32) -> Option<(u64, HashSet<u32>)> {
        let known = &self.states[&first];
        let key = self.key(scope, known);
        let itself = match self.changes.get(&*key) {
            Some(change) => &change.as_ref()?.bytes,
            None => self.saved.get(&key)?,
        };
        let reader = Reader::new(&known.shapes, known.shape, itself)?;
        Some((known.version, reader.missing()))
    }

    /// Reads a state for `fetched`. When the files have it and it doesn't fit, gives its name.
    pub fn fetch(&mut self, scope: u64, first: u32, defaults: &Defaults) -> Result<(), u32> {
        let known = &self.states[&first];
        let entries = self.entries(&self.key(scope, known));
        let Some((ITSELF, itself)) = entries.first() else {
            return Ok(());
        };
        let reader = Reader::new(&known.shapes, known.shape, itself);
        let fetched = reader.and_then(|reader| reader.read(&entries, defaults));
        let fetched = fetched.ok_or(known.state.name)?;
        self.fetched.insert((scope, first), fetched);
        Ok(())
    }

    pub fn fetched(&self, scope: u64, first: u32) -> Option<&Kept> {
        self.fetched.get(&(scope, first)).map(|it| &it.kept)
    }

    /// The scope has its values. From here on this knows which records are in them.
    pub fn opened(&mut self, scope: u64, vm: &impl Interpreter) {
        for first in self.wanted(scope) {
            let known = self.states[&first].clone();
            let order = self.fetched.remove(&(scope, first)).map(|it| it.order);
            let order = order.unwrap_or_default();
            let highest = order.iter().map(|entry| entry.0).max();
            // What the user set is still theirs after a restart, and the file says which that is.
            let place = known.source.as_ref().map_or(known.place, |(value, _)| {
                match self.saved.find(&self.key_with(scope, value)) {
                    None | Some((_, Place::Cache)) => Place::Cache,
                    Some(_) => Place::Files,
                }
            });
            let mut open = Open {
                key: self.key(scope, &known),
                known,
                place,
                entries: Numbers::default(),
                rows: Numbers::default(),
                next: highest.unwrap_or(ITSELF) + 1,
                changed: Vec::new(),
                set: false,
                given: false,
                apart: None,
            };
            // The records come in the same order as they were read, so each gets its number back. If the interpreter took something
            // else, or the shapes are others, the bytes differ.
            let mut numbers = order.iter().skip(1).map(|entry| entry.0);
            let mut wanted = order.iter();
            let mut same = !order.is_empty();
            let written = open.write_all(
                scope,
                vm,
                |_| numbers.next(),
                |entry, bytes| {
                    let wanted = wanted.next();
                    same &= wanted.is_some_and(|it| it.0 == entry && *it.1 == *bytes);
                },
            );
            if written.is_none() || !same || wanted.next().is_some() {
                open.apart = Some(open.image(scope, vm).unwrap_or_default());
            }
            open.changed.clear();
            // Another release may have written it another way, or to another place. The bytes stay the same, so that it can still read them.
            for (key, bytes) in self.saved.under(&open.key) {
                let unsealed = open.known.private && !self.saved.is_private(key);
                let was = self.saved.find(key).map(|it| it.1);
                if was == Some(Place::Cache) && open.place != Place::Cache {
                    self.changes.insert(time_of_use(&open.key), None);
                }
                if unsealed || was != Some(open.place) {
                    let change = self.changes.entry(key.clone());
                    change.or_insert_with(|| Some(open.value(bytes.clone())));
                    self.unsealed |= unsealed;
                }
            }
            self.open.insert((scope, first), open);
        }
    }

    /// A cell changed, for the first time in this part of a task. `by` is the event, unless it was a fetch or the engine.
    pub fn touch(&mut self, cell: Cell, by: Option<u64>) {
        self.touched.push(Touch { cell, by });
    }

    /// The app ended while an event that had set something in this source wasn't over, so nobody knows what the server has. Says so
    /// once.
    pub fn is_unsure(&mut self, scope: u64, value: u32) -> bool {
        let Some(answer) = self.answer(scope, value) else {
            return false;
        };
        let key = unsure(&answer);
        // One that still waits can finish it.
        let waits = self.unsure.iter().any(|it| it.0 == answer);
        if waits || self.changes.contains_key(&key) || self.saved.get(&key).is_none() {
            return false;
        }
        self.changes.insert(key, None);
        true
    }

    /// Keeps an entry for each source in which an event set something that isn't over yet.
    fn note_unsure(&mut self, waits: impl Fn(u64) -> bool) {
        let all = std::mem::take(&mut self.unsure);
        let (wait, over): (BTreeSet<_>, _) = all.into_iter().partition(|it| waits(it.1));
        self.unsure = wait;
        let is_there = |key: &Bytes| self.saved.get(key).is_some();
        for (answer, _) in over {
            let key = unsure(&answer);
            if is_there(&key) {
                self.changes.insert(key, None);
            }
        }
        for (answer, _) in &self.unsure {
            let key = unsure(answer);
            if is_there(&key) {
                self.changes.remove(&key);
            } else {
                let value = saved::Value {
                    bytes: [].into(),
                    place: Place::Files,
                    private: false,
                };
                self.changes.insert(key, Some(value));
            }
        }
    }

    /// The engine emptied the value of a source, so nothing in it belongs to the user any more.
    pub fn emptied(&mut self, scope: u64, value: u32) {
        self.own(scope, value, Place::Cache);
    }

    /// All states of a source are in this place from now on.
    fn own(&mut self, scope: u64, value: u32, place: Place) {
        let Some(name) = self.states.get(&value).map(|it| it.name.clone()) else {
            return;
        };
        for (_, open) in self.open.range_mut((scope, 0)..=(scope, u32::MAX)) {
            let of = open.known.source.as_ref();
            if open.place != place && of.is_some_and(|it| it.0 == name) {
                open.place = place;
                // All of it goes to the other file.
                open.changed
                    .extend(open.entries.keys().map(|&entry| entry as u32));
            }
        }
    }

    /// The files don't have what starts with this any more, but the app still has it.
    pub(super) fn lose(&mut self, key: &[u8]) {
        for open in self.open.values_mut().filter(|open| open.key == key) {
            open.apart = Some(BTreeMap::new());
        }
    }

    /// The phone needs the space.
    pub fn clear_cache(&mut self) {
        self.saved.clear_cache();
        let cached = |open: &&mut Open| open.place == Place::Cache;
        for open in self.open.values_mut().filter(cached) {
            open.apart = Some(BTreeMap::new());
        }
    }

    pub fn rows(&self, each: &mut dyn FnMut(Row)) {
        for open in self.open.values() {
            for &row in open.rows.keys() {
                each(Row {
                    record: (row >> 32) as u32,
                    row: row as u32,
                });
            }
        }
    }

    /// Takes what changed since the last write out of the interpreter.
    pub fn collect(&mut self, vm: &impl Interpreter) {
        let mut own = BTreeSet::new();
        for &Touch { cell, by } in &self.touched {
            // Its value, and not when it came
            let is_value = |open: &Open| open.known.source.as_ref().is_some_and(|it| it.1 == 0);
            let by = |open: &Open| by.filter(|_| is_value(open));
            match cell {
                Cell::State { scope, value } => {
                    let before = self.open.range_mut((scope, 0)..=(scope, value));
                    if let Some((_, open)) = before.last()
                        && value - open.known.state.first < open.known.state.count
                    {
                        own.extend(by(open).map(|event| (scope, open.known.state.first, event)));
                        open.changed.push(ITSELF);
                        open.set = true;
                    }
                }
                Cell::Field { column, row } => {
                    let record = vm.record(column);
                    let row = number_of(Row { record, row });
                    for (&(scope, first), open) in &mut self.open {
                        if let Some(&entry) = open.rows.get(&row) {
                            own.extend(by(open).map(|event| (scope, first, event)));
                            open.changed.push(entry);
                        }
                    }
                }
            }
        }
        for (scope, value, event) in own {
            self.own(scope, value, Place::Files);
            self.unsure
                .extend(self.answer(scope, value).map(|it| (it, event)));
        }
        for (&(scope, _), open) in &mut self.open {
            if !open.changed.is_empty() {
                let files = &self.saved;
                let good = open.collect(scope, vm, files, &mut self.changes);
                self.too_deep |= good.is_none();
            }
        }
    }

    /// Removes all that is saved for this key. What the event does after this is saved again.
    pub fn forget(&mut self, parent: u64, kind: u32, key: &[Value]) {
        let path = self.path(parent, kind, key);
        self.open.retain(|_, open| !open.key.starts_with(&path));
        self.unsure.retain(|it| !it.0.starts_with(&path));
        self.changes.retain(|key, _| !key.starts_with(&path));
        remove(&self.saved, &path, &mut self.changes);
        self.forgotten.push(path);
    }

    /// Everything since the last time is saved together, or nothing but what was forgotten. `shown` gives the [`answer`](Self::answer)s
    /// on a screen, and `waits` says whether an event isn't over. `now` is as in `Live::tick`.
    pub fn write(
        &mut self,
        vm: &impl Interpreter,
        shown: impl FnOnce(&Self) -> Vec<Vec<u8>>,
        waits: impl Fn(u64) -> bool,
        now: i64,
    ) -> Result<(), saved::Error> {
        self.collect(vm);
        let plain = |open: &&Open| open.known.source.is_none() && open.known.place == Place::Cache;
        let set = self.open.values().filter(plain).filter(|open| open.given);
        let set: Vec<Vec<u8>> = set.map(|open| open.key.clone()).collect();
        for key in set {
            self.used_now(&key, now);
        }
        self.touched.clear();
        self.note_unsure(waits);
        let forgotten = std::mem::take(&mut self.forgotten);
        let mut changes = std::mem::take(&mut self.changes);
        if self.saved.over(&changes) > 0 {
            let shown = shown(self);
            self.fit(&mut changes, &shown);
        }
        // New files, so that the old value doesn't stay in them.
        let anew = std::mem::take(&mut self.unsealed) || !forgotten.is_empty();
        let result = if std::mem::take(&mut self.too_deep) {
            Err(saved::Error::TooDeep)
        } else if changes.is_empty() && forgotten.is_empty() {
            Ok(())
        } else {
            self.saved.write(changes, anew)
        };
        if result.is_err() && !forgotten.is_empty() {
            let mut changes = Changes::new();
            for path in &forgotten {
                remove(&self.saved, path, &mut changes);
            }
            self.saved.write(changes, true)?;
        }
        for open in self.open.values_mut() {
            open.changed.clear();
            open.set = false;
            if std::mem::take(&mut open.given) && result.is_err() {
                open.apart = Some(BTreeMap::new());
            }
        }
        result
    }
}

impl Open {
    /// The key of an entry. That of a record sorts by its number.
    fn key(&self, entry: u32) -> Bytes {
        let mut key = self.key.clone();
        if entry != ITSELF {
            key.extend(entry.to_be_bytes());
        }
        key.into()
    }

    /// The bytes of one entry. Records that are new in it get a number and an entry in `changed`. The number comes from `number` as
    /// long as that has one.
    fn write(
        &mut self,
        scope: u64,
        vm: &impl Interpreter,
        entry: u32,
        mut number: impl FnMut(u64) -> Option<u32>,
        out: &mut Vec<u8>,
    ) -> Option<Vec<u32>> {
        let known = self.known.clone();
        let mut leads = Vec::new();
        let record = self.entries.get(&entry.into()).and_then(|it| it.record);
        let mut writer = Writer {
            shapes: &known.shapes,
            vm,
            number: |row: Row, shape| {
                let at = number_of(row);
                let number = *self.rows.entry(at).or_insert_with(|| {
                    let number = number(at).unwrap_or_else(|| {
                        self.next += 1;
                        self.next - 1
                    });
                    let new = Entry {
                        record: Some((row, shape)),
                        leads: Vec::new(),
                    };
                    self.entries.insert(number.into(), new);
                    self.changed.push(number);
                    number
                });
                leads.push(number);
                number
            },
            out,
        };
        if let Some((row, shape)) = record {
            writer.fields(shape, row)?;
        } else {
            put(writer.out, &known.described);
            let values = vm.state_values(scope, known.state.first)?;
            writer.value(known.shape, &values, 0)?;
        }
        Some(leads)
    }

    /// Gives the bytes of all entries to `each`. They are found anew.
    fn write_all(
        &mut self,
        scope: u64,
        vm: &impl Interpreter,
        mut number: impl FnMut(u64) -> Option<u32>,
        mut each: impl FnMut(u32, &[u8]),
    ) -> Option<()> {
        self.rows.clear();
        self.entries.clear();
        let itself = Entry {
            record: None,
            leads: Vec::new(),
        };
        self.entries.insert(ITSELF.into(), itself);
        self.changed = vec![ITSELF];
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(&entry) = self.changed.get(at) {
            at += 1;
            out.clear();
            let leads = self.write(scope, vm, entry, &mut number, &mut out)?;
            self.entries.get_mut(&entry.into())?.leads = leads;
            each(entry, &out);
        }
        Some(())
    }

    /// The bytes of all entries. Records that were in it keep their numbers.
    fn image(&mut self, scope: u64, vm: &impl Interpreter) -> Option<BTreeMap<u32, Vec<u8>>> {
        let old = std::mem::take(&mut self.rows);
        let mut all = BTreeMap::new();
        let number = |row| old.get(&row).copied();
        self.write_all(scope, vm, number, |entry, bytes| {
            all.insert(entry, bytes.to_vec());
        })?;
        Some(all)
    }

    /// Puts what differs from the files into `changes`. Nothing when too much is inside each other.
    fn collect(
        &mut self,
        scope: u64,
        vm: &impl Interpreter,
        files: &Saved,
        changes: &mut Changes,
    ) -> Option<()> {
        if let Some(before) = self.apart.take() {
            let Some(all) = self.image(scope, vm) else {
                self.given = true;
                return None;
            };
            if !self.set && before == all {
                self.apart = Some(before);
                return Some(());
            }
            remove(files, &self.key, changes);
            for (_, change) in under_mut(changes, &self.key) {
                *change = None;
            }
            for (entry, bytes) in all {
                self.give(entry, &bytes, files, changes);
            }
            return Some(());
        }
        self.changed.sort_unstable();
        self.changed.dedup();
        let mut lost = false;
        let mut bytes = Vec::new();
        let mut at = 0;
        while let Some(&entry) = self.changed.get(at) {
            at += 1;
            if !self.entries.contains_key(&entry.into()) {
                continue;
            }
            bytes.clear();
            let Some(leads) = self.write(scope, vm, entry, |_| None, &mut bytes) else {
                self.given = true;
                return None;
            };
            let it = self.entries.get_mut(&entry.into())?;
            lost |= leaves_out(&it.leads, &leads);
            it.leads = leads;
            self.give(entry, &bytes, files, changes);
        }
        if lost {
            self.sweep(changes);
        }
        Some(())
    }

    fn value(&self, bytes: Bytes) -> saved::Value {
        saved::Value {
            bytes,
            place: self.place,
            private: self.known.private,
        }
    }

    fn give(&mut self, entry: u32, bytes: &[u8], files: &Saved, changes: &mut Changes) {
        let key = self.key(entry);
        let there = match changes.get(&key) {
            Some(change) => change.as_ref().map(|value| (&*value.bytes, value.place)),
            None => files.find(&key),
        };
        if there != Some((bytes, self.place)) {
            let bytes = bytes.into();
            changes.insert(key, Some(self.value(bytes)));
            self.given = true;
        }
    }

    /// Removes the entries that nothing leads to any more. Records can lead to each other, so counting wouldn't find all of them.
    fn sweep(&mut self, changes: &mut Changes) {
        let mut found = Numbers::<()>::default();
        found.insert(ITSELF.into(), ());
        let mut left = vec![ITSELF];
        while let Some(entry) = left.pop() {
            for &to in &self.entries[&entry.into()].leads {
                if found.insert(to.into(), ()).is_none() {
                    left.push(to);
                }
            }
        }
        let all = self.entries.keys();
        let gone = all.filter(|&entry| !found.contains_key(entry));
        for entry in gone.copied().collect::<Vec<_>>() {
            let it = self.entries.remove(&entry);
            if let Some((row, _)) = it.and_then(|it| it.record) {
                self.rows.remove(&number_of(row));
            }
            changes.insert(self.key(entry as u32), None);
            self.given = true;
        }
    }
}

/// Whether something in `old` isn't in `new`. Most changes of a list are in one place, so it looks at both ends first.
fn leaves_out(old: &[u32], new: &[u32]) -> bool {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[same..], &new[same..]);
    let ends = old.iter().rev().zip(new.iter().rev());
    let same = ends.take_while(|(a, b)| a == b).count();
    let old = &old[..old.len() - same];
    let new: HashSet<&u32> = new[..new.len() - same].iter().collect();
    old.iter().any(|entry| !new.contains(entry))
}

/// Every change whose key starts with this.
pub(super) fn under<'a>(
    changes: &'a Changes,
    prefix: &'a [u8],
) -> impl Iterator<Item = (&'a Bytes, &'a Option<saved::Value>)> {
    let from = (
        std::ops::Bound::Included(prefix),
        std::ops::Bound::Unbounded,
    );
    let all = changes.range::<[u8], _>(from);
    all.take_while(move |(key, _)| key.starts_with(prefix))
}

fn under_mut<'a>(
    changes: &'a mut Changes,
    prefix: &'a [u8],
) -> impl Iterator<Item = (&'a Bytes, &'a mut Option<saved::Value>)> {
    let from = (
        std::ops::Bound::Included(prefix),
        std::ops::Bound::Unbounded,
    );
    let all = changes.range_mut::<[u8], _>(from);
    all.take_while(move |(key, _)| key.starts_with(prefix))
}

/// Removes every key that starts with this.
fn remove(files: &Saved, prefix: &[u8], changes: &mut Changes) {
    let keys = files.under(prefix).map(|(key, _)| key.clone());
    changes.extend(keys.map(|key| (key, None)));
}
