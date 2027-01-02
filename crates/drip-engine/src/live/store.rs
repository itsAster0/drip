//! Joins the states marked `saved` to their files. It notices what changed, and gives all of it to the writer together.
//!
//! A state has an entry in the file for itself, and one for each record in it. So a change of one field writes one record.

use super::notes::Quick;
use super::room::{Parts, Room, key_of, scopes_in, time_of_use, unsure, value_of};
pub(super) use super::shape::put;
use super::shape::{Defaults, Entries, Fetched, Reader, Shapes, Writer, put_number};
use crate::saved::{self, Bytes, Changes, Saved};
use drip_code::border::{Cell, Code, Interpreter, Kept, Row, Source, State, Value};
use drip_code::{Place, Turn};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::rc::Rc;

/// The entry of the state itself. Its records have the numbers from 1.
const ITSELF: u32 = 0;

type Numbers<T> = HashMap<u64, T, BuildHasherDefault<Quick>>;

/// What the module says about a `saved`
pub struct Keeps {
    pub shape: u16,
    /// Something in it is private.
    pub private: bool,
    pub place: Place,
    /// The places of the states that its first values come from.
    pub from: Vec<usize>,
    /// Its names in older releases, the last one first, each with what makes the value of now when it had another type.
    pub was: Vec<(String, Option<Turn>)>,
}

/// What the module says of all that is saved.
pub struct AllKeeps {
    /// In the order of the states. Nothing for one that isn't saved.
    pub states: Vec<Option<Keeps>>,
    /// The names in older releases of each kind of scope.
    pub scopes: Vec<Vec<String>>,
}

/// A kind of scope.
struct Kind {
    name: Bytes,
    parent: u32,
    /// Its names in older releases, the last one first
    was: Vec<Bytes>,
}

struct Known {
    /// Of the version that says this. A newer one says it anew.
    version: u64,
    state: State,
    name: Bytes,
    shapes: Rc<Shapes>,
    shape: u16,
    private: bool,
    /// Where the app wants it. For a source, `Place::Device` or `Place::Cache`; user edits move `Open::place` to `Place::Files`.
    place: Place,
    /// `Shapes::describe`
    described: Vec<u8>,
    /// The `first` of each `saved` that its first values come from.
    from: Vec<u32>,
    /// As in [`Keeps`]
    was: Vec<(Bytes, Option<Turn>)>,
    /// For a state of a source: the name of its value, and how many places after that one it is.
    source: Option<(Bytes, u32)>,
}

/// Where the files have a state.
struct Found {
    path: Vec<u8>,
    name: Bytes,
    /// This is a name from before, of the state or of a scope around it.
    older: bool,
    /// It had another type there.
    turn: Option<Turn>,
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
    kinds: BTreeMap<u32, Kind>,
    /// Each `saved` by its `first`
    states: BTreeMap<u32, Rc<Known>>,
    /// The kind of each scope, and what the keys of its values start with
    scopes: BTreeMap<u64, (u32, Vec<u8>)>,
    /// By scope and `first`
    open: BTreeMap<(u64, u32), Open>,
    /// What waits for the interpreter to ask for it
    fetched: BTreeMap<(u64, u32), Fetched>,
    /// What was fetched with another type, and made into the one of now. So all of it is written anew.
    turned: BTreeSet<(u64, u32)>,
    /// What changed since the last write
    touched: Vec<Touch>,
    /// What got its first value from the view that draws now, by scope and `first`
    begun: Vec<(u64, u32)>,
    /// The events that set something in the answer of a source, each with the start of its key. Those that are over leave at `write`.
    unsure: BTreeSet<(Vec<u8>, u64)>,
    /// The answers of sources that moved to `Files` because of an event that isn't over, by the start of their key. Each with its scope
    /// and value, and all who set something in it since. When all of that is taken back, it goes back to the source's own place.
    left_source: BTreeMap<Vec<u8>, (u64, u32, Vec<By>)>,
    pub(super) changes: Changes,
    /// The starts of keys whose values another release kept elsewhere, or not sealed though they are private now. With the place.
    moved: BTreeMap<Vec<u8>, (Option<Place>, bool)>,
    /// The keys that were forgotten since the last write start with these.
    forgotten: Vec<Vec<u8>>,
    too_deep: bool,
    pub(super) room: Room,
}

struct Touch {
    cell: Cell,
    /// Who set it, but not a fetch or the engine
    by: Option<By>,
}

/// What a script does up to its next pause.
#[derive(Clone, Copy, PartialEq)]
pub struct By {
    pub event: u64,
    pub task: u64,
    pub part: u32,
}

/// What the entry of [`unsure`] holds.
fn is_not_sure() -> saved::Value {
    saved::Value {
        bytes: [].into(),
        place: Place::Files,
        private: false,
    }
}

fn number_of(row: Row) -> u64 {
    u64::from(row.record) << 32 | u64::from(row.row)
}

impl Found {
    /// What the keys of all its entries start with.
    fn key(&self) -> Vec<u8> {
        key_of(&self.path, &self.name)
    }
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
            turned: BTreeSet::new(),
            touched: Vec::new(),
            begun: Vec::new(),
            unsure: BTreeSet::new(),
            left_source: BTreeMap::new(),
            changes: Changes::new(),
            moved: BTreeMap::new(),
            forgotten: Vec::new(),
            too_deep: false,
            room: Room::default(),
        }
    }

    pub fn learn(
        &mut self,
        version: u64,
        code: &Code,
        saved: &AllKeeps,
        shapes: Shapes,
        vm: &impl Interpreter,
    ) {
        let bytes = |name| Bytes::from(vm.text(name).as_bytes());
        let shapes = Rc::new(shapes);
        for (kind, was) in code.kinds.iter().zip(&saved.scopes) {
            let new = Kind {
                name: bytes(kind.name),
                parent: kind.parent,
                was: was.iter().map(|it| it.as_bytes().into()).collect(),
            };
            self.kinds.insert(kind.kind, new);
        }
        for (&state, keeps) in code.states.iter().zip(&saved.states) {
            let same = |old: &State| (old.kind, old.name) == (state.kind, state.name);
            self.states.retain(|_, old| !same(&old.state));
            let Some(keeps) = keeps else {
                self.open.retain(|_, open| !same(&open.known.state));
                continue;
            };
            let (shape, private, place) = (keeps.shape, keeps.private, keeps.place);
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
                from: keeps.from.iter().map(|&at| code.states[at].first).collect(),
                was: (keeps.was.iter())
                    .map(|(name, turn)| (name.as_bytes().into(), *turn))
                    .collect(),
                source,
                private,
                place,
            };
            self.states.insert(state.first, Rc::new(known));
        }
        if self.states.values().any(|known| known.private) {
            self.room.look_for_plain();
        }
        let has_device_source = self
            .states
            .values()
            .any(|k| k.source.is_some() && k.source_place() == Place::Device);
        let has_cache_source = self
            .states
            .values()
            .any(|k| k.source.is_some() && k.source_place() == Place::Cache);
        if (has_device_source && self.saved.cache_size() > 0)
            || (has_cache_source && self.saved.device_size() > 0)
        {
            self.room.look_for_moves();
        }
        if self.saved.device_size() > 0 {
            self.room.look_for_orphans();
        }
    }

    pub fn unload(&mut self, version: u64) {
        self.states.retain(|_, known| known.version != version);
    }

    /// What the keys of a scope with this key start with.
    fn path(&self, parent: u64, kind: u32, key: &[Value]) -> Vec<u8> {
        let mut path = Vec::new();
        if let Some(Kind { name, .. }) = self.kinds.get(&kind) {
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
        self.left_source.retain(|_, it| it.0 != scope);
        self.open.retain(|at, _| at.0 != scope);
        self.fetched.retain(|at, _| at.0 != scope);
        self.turned.retain(|at| at.0 != scope);
    }

    /// No version has this state any more.
    pub fn leave(&mut self, scope: u64, first: u32) {
        self.open.remove(&(scope, first));
    }

    fn key(&self, scope: u64, known: &Known) -> Vec<u8> {
        key_of(&self.scopes[&scope].1, &known.name)
    }

    /// The same under each name that a scope around it had.
    fn older(&self, kind: u32, path: &[u8]) -> Vec<Vec<u8>> {
        let mut around = self.around(kind);
        if around.iter().all(|kind| kind.was.is_empty()) {
            return vec![];
        }
        around.reverse();
        let (scopes, _) = scopes_in(path).expect("it was made from them");
        let mut all = vec![vec![]];
        for (kind, scope) in around.iter().zip(scopes) {
            let mut next = vec![];
            for before in &all {
                for name in std::iter::once(&kind.name).chain(&kind.was) {
                    let mut path: Vec<u8> = before.clone();
                    path.push(1);
                    put(&mut path, name);
                    path.extend(scope.key);
                    next.push(path);
                }
            }
            all = next;
        }
        // As it's now.
        all.remove(0);
        all
    }

    /// This kind of scope and those around it.
    fn around(&self, mut kind: u32) -> Vec<&Kind> {
        let mut all = vec![];
        while let Some(it) = self.kinds.get(&kind) {
            kind = it.parent;
            all.push(it);
        }
        all
    }

    /// Whether the files have this one, with what changes just now.
    fn there(&self, key: &[u8]) -> bool {
        match self.changes.get(key) {
            Some(change) => change.is_some(),
            None => self.saved.get(key).is_some(),
        }
    }

    /// Where the files have a state. Under the names from before only when they have nothing under the new ones, and all states of a source
    /// together, by where its value is.
    fn found(&self, scope: u64, known: &Known) -> Found {
        let (kind, path) = &self.scopes[&scope];
        let now = || Found {
            path: path.clone(),
            name: known.name.clone(),
            older: false,
            turn: None,
        };
        let has = |path: &[u8], name: &[u8]| self.there(&key_of(path, value_of(name)));
        if has(path, &known.name) || self.there(&key_of(path, &known.name)) {
            return now();
        }
        let older = self.older(*kind, path);
        let names = || known.was.iter().map(|(name, turn)| (name, *turn));
        for path in std::iter::once(path).chain(&older) {
            for (name, turn) in std::iter::once((&known.name, None)).chain(names()) {
                if has(path, name) {
                    return Found {
                        path: path.clone(),
                        name: name.clone(),
                        older: true,
                        turn,
                    };
                }
            }
        }
        now()
    }

    /// For the key of a value under a name from before: that of the same value now. Nothing when no `was` has that name.
    pub(super) fn now(&self, old: &Parts) -> Option<Vec<u8>> {
        let known = self.states.values().find(|known| {
            let mut names = known.was.iter().map(|(name, _)| name).chain([&known.name]);
            names.any(|name| value_of(old.name) == value_of(name)) && self.fits(known, old)
        })?;
        let mut path = vec![];
        let around = self.around(known.state.kind);
        for (kind, scope) in around.iter().rev().zip(&old.scopes) {
            path.push(1);
            put(&mut path, &kind.name);
            path.extend(scope.key);
        }
        Some(key_of(&path, value_of(&known.name)))
    }

    /// The scopes around a key are those of this state, also under names from before.
    fn fits(&self, known: &Known, key: &Parts) -> bool {
        let around = self.around(known.state.kind);
        let is = |kind: &Kind, name: &[u8]| {
            *kind.name == *name || kind.was.iter().any(|it| **it == *name)
        };
        let mut scopes = around.iter().zip(key.scopes.iter().rev());
        around.len() == key.scopes.len() && scopes.all(|(kind, scope)| is(kind, scope.name))
    }

    /// The scopes around a key match this state's CURRENT scope names (not `was` names).
    fn fits_current(&self, known: &Known, key: &Parts) -> bool {
        let around = self.around(known.state.kind);
        let mut scopes = around.iter().zip(key.scopes.iter().rev());
        around.len() == key.scopes.len() && scopes.all(|(kind, scope)| *kind.name == *scope.name)
    }

    /// The known source state (value slot) whose CURRENT name and CURRENT scopes match `key`.
    pub(super) fn current_source(&self, key: &Parts) -> Option<(Place, bool)> {
        let base = value_of(key.name);
        let known = self.states.values().find(|known| {
            known.source.as_ref().is_some_and(|it| it.1 == 0)
                && &*known.name == base
                && self.fits_current(known, key)
        })?;
        Some((known.source_place(), known.private))
    }

    /// The known state (current name or any `was` name, including scope `was` names) whose base name matches `key`.
    /// Returns `Some(true)` for a source state, `Some(false)` for a plain `saved` state, `None` for no known state.
    pub(super) fn state_kind_for(&self, key: &Parts) -> Option<bool> {
        let base = value_of(key.name);
        let known = self.states.values().find(|known| {
            let mut names = known.was.iter().map(|(name, _)| name).chain([&known.name]);
            names.any(|name| value_of(name) == base) && self.fits(known, key)
        })?;
        Some(known.source.is_some())
    }

    /// Whether `value` (the first slot of a source's value state) belongs in `.device` or `.cache`.
    fn source_place_of(&self, value: u32) -> Place {
        self.states
            .get(&value)
            .map_or(Place::Cache, |known| known.source_place())
    }

    /// Whether `key` in `Place::Device` belongs to a fetched source answer (and may be trimmed) rather than a plain `saved(in: .device)`.
    pub(super) fn is_device_answer_key(&self, key: &[u8], pending: Option<&Changes>) -> bool {
        let Some(parts) = super::room::parts_of(key) else {
            return false;
        };
        let base = value_of(parts.name);
        if let Some(is_source) = self.state_kind_for(&parts) {
            return is_source || super::room::is_source_meta(parts.name);
        }
        let answer = key_of(&key[..parts.before], base);
        self.has_device_source_sibling(&answer, pending)
    }

    pub(super) fn has_device_source_sibling(
        &self,
        answer: &[u8],
        pending: Option<&Changes>,
    ) -> bool {
        for suffix in [" updated", " old", " used"] {
            let sibling = super::room::state_of(answer, suffix);
            if let Some(changes) = pending
                && let Some(change) = changes.get(&sibling)
            {
                if change.as_ref().is_some_and(|v| v.place == Place::Device) {
                    return true;
                }
                continue;
            }
            if matches!(self.saved.find(&sibling), Some((_, Place::Device))) {
                return true;
            }
        }
        false
    }

    /// Whether the value with this key is private now, also under a name from before.
    pub(super) fn hides(&self, key: &Parts) -> bool {
        let is = |known: &Known| {
            let mut names = known.was.iter().map(|(name, _)| name).chain([&known.name]);
            names.any(|name| **name == *key.name) && self.fits(known, key)
        };
        let mut all = self.states.values().filter(|known| known.private);
        all.any(|known| is(known))
    }

    /// Adds all that starts with this and is elsewhere or not sealed, as the bytes it has.
    pub(super) fn as_it_is(
        &self,
        start: &[u8],
        place: Option<Place>,
        private: bool,
        changes: &mut Changes,
    ) {
        for (key, bytes) in self.saved.under(start) {
            let was = self.saved.find(key).map_or(Place::Files, |it| it.1);
            let value = saved::Value {
                bytes: bytes.clone(),
                place: place.unwrap_or(was),
                private: private || self.saved.is_private(key),
            };
            if value.place != was || value.private != self.saved.is_private(key) {
                changes.insert(key.clone(), Some(value));
            }
        }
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
        let found = self.found(scope, known);
        let key = found.key();
        let itself = match self.changes.get(&*key) {
            Some(change) => &change.as_ref()?.bytes,
            None => self.saved.get(&key)?,
        };
        let reader = known.reader(&found, itself)?;
        Some((known.version, reader.missing()))
    }

    /// Reads a state for `fetched`. When the files have it with another type, gives the version and the function that makes the value of
    /// now, for [`turned`](Self::turned). When it doesn't fit, gives its name.
    pub fn fetch(
        &mut self,
        scope: u64,
        first: u32,
        defaults: &Defaults,
    ) -> Result<Option<(u64, u32)>, u32> {
        let known = &self.states[&first];
        let found = self.found(scope, known);
        let entries = self.entries(&found.key());
        let Some((ITSELF, itself)) = entries.first() else {
            return Ok(None);
        };
        let reader = known.reader(&found, itself);
        let fetched = reader.and_then(|reader| reader.read(&entries, defaults));
        let fetched = fetched.ok_or(known.state.name)?;
        let turn = found.turn.map(|turn| (known.version, turn.func));
        self.fetched.insert((scope, first), fetched);
        Ok(turn)
    }

    /// In a replay: what the recording says was read, in place of what the files have. Says whether it says anything.
    pub fn give(&mut self, scope: u64, first: u32, vm: &impl Interpreter) -> bool {
        let Some(reads) = &mut self.saved.reads else {
            return false;
        };
        let name = vm.text(self.states[&first].state.name);
        let Some(at) = reads.given.iter().position(|it| it.0 == name) else {
            return false;
        };
        let kept = reads.given.remove(at).1;
        reads.read.push((first, kept.clone()));
        if let Some(kept) = kept {
            let order = vec![];
            self.fetched.insert((scope, first), Fetched { kept, order });
        }
        true
    }

    /// What was made from the value that `fetch` read, or nothing after a bug. Then the old one stays, for the next start or a release
    /// without the bug. Gives the name of the state then.
    pub fn turned(&mut self, scope: u64, first: u32, new: Option<Kept>) -> Result<(), u32> {
        let at = (scope, first);
        let Some(new) = new else {
            self.fetched.remove(&at);
            return Err(self.states[&first].state.name);
        };
        let fetched = self.fetched.get_mut(&at).expect("it was just read");
        fetched.kept = new;
        self.turned.insert(at);
        Ok(())
    }

    pub fn fetched(&self, scope: u64, first: u32) -> Option<&Kept> {
        self.fetched.get(&(scope, first)).map(|it| &it.kept)
    }

    /// Whether the phone has a value of this state, in the scope whose keys start with `path` or in one around it.
    fn has(&self, path: &[u8], first: u32) -> bool {
        let Some(known) = self.states.get(&first) else {
            return false;
        };
        let mut scopes = self.scopes.iter();
        let around =
            scopes.find(|(_, (kind, keys))| *kind == known.state.kind && path.starts_with(keys));
        around.is_some_and(|(&scope, _)| self.there(&self.found(scope, known).key()))
    }

    /// The scope has its values. From here on this knows which records are in them.
    pub fn opened(&mut self, scope: u64, vm: &impl Interpreter) {
        for first in self.wanted(scope) {
            let known = self.states[&first].clone();
            let order = self.fetched.remove(&(scope, first)).map(|it| it.order);
            let order = order.unwrap_or_default();
            let there = !order.is_empty();
            // Its records are others than those in the file.
            let turned = self.turned.remove(&(scope, first));
            let highest = order.iter().map(|entry| entry.0).max();
            let order = if turned || highest == Some(u32::MAX) {
                vec![]
            } else {
                order
            };
            let highest = (!order.is_empty()).then_some(highest).flatten();
            // What the user set is still theirs after a restart, and the file says which that is.
            let Found { path, name, .. } = self.found(scope, &known);
            let found = key_of(&path, &name);
            let place = match known.source {
                None => known.place,
                Some(_) => match self.saved.find(&key_of(&path, value_of(&name))) {
                    Some((_, Place::Files)) => Place::Files,
                    _ => known.source_place(),
                },
            };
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
            // It gets its new name at once, and the old one stays: a release from before can come back.
            if found != open.key && there {
                open.apart = Some(BTreeMap::new());
                open.changed.push(ITSELF);
                open.set = true;
                let is_value = open.known.source.as_ref().is_some_and(|it| it.1 == 0);
                if is_value && self.saved.get(&unsure(&found)).is_some() {
                    self.changes.insert(unsure(&open.key), Some(is_not_sure()));
                }
            }
            // What the user set under another name belongs to this one from now on. So the old one can go in a later release.
            let path = &self.scopes[&scope].1;
            let new = !self.has(path, first);
            if new && open.known.from.iter().any(|&old| self.has(path, old)) {
                open.changed.push(ITSELF);
                open.set = true;
            }
            // Another release may have written it another way, or to another place. The bytes stay the same, so that it can still read them.
            // Under an older name it stays where it is, because only a release that has that name reads it there.
            let to = (found == open.key).then_some(open.place);
            for (key, _) in self.saved.under(&found) {
                let was = self.saved.find(key).map_or(open.place, |it| it.1);
                let moves = to.is_some_and(|to| to != was);
                if moves && was == Place::Cache && open.known.source.is_none() {
                    self.changes.insert(time_of_use(&open.key), None);
                }
                if moves || open.known.private && !self.saved.is_private(key) {
                    self.moved.insert(found.clone(), (to, open.known.private));
                }
            }
            if open.known.source.as_ref().is_some_and(|it| it.1 == 0)
                && let Some(to) = to
            {
                let used_key = time_of_use(&open.key);
                if let Some((_, was)) = self.saved.find(&used_key)
                    && was != to
                {
                    if to == Place::Files {
                        self.changes.insert(used_key, None);
                    } else {
                        self.moved.insert(used_key.to_vec(), (Some(to), false));
                    }
                }
            }
            self.open.insert((scope, first), open);
        }
    }

    /// A cell changed, for the first time in this part of a task.
    pub fn touch(&mut self, cell: Cell, by: Option<By>) {
        self.touched.push(Touch { cell, by });
    }

    /// Whether a `saved` state with this name is open in this scope.
    pub fn has_saved(&self, scope: u64, name: &str) -> bool {
        let bytes = name.as_bytes();
        self.open
            .iter()
            .any(|(&(s, _), open)| s == scope && &*open.known.name == bytes)
    }

    /// Whether drawing left a reset or adoption of `saved .. for` to write.
    pub fn has_touched(&self) -> bool {
        !self.touched.is_empty()
    }

    /// What these set was taken back.
    pub fn take_back(&mut self, which: impl Fn(&By) -> bool) {
        for touch in &mut self.touched {
            touch.by = touch.by.filter(|by| !which(by));
        }
        let mut back = vec![];
        self.left_source.retain(|_, (scope, value, by)| {
            let had = by.len();
            by.retain(|by| !which(by));
            if by.is_empty() && had > 0 {
                back.push((*scope, *value));
            }
            !by.is_empty()
        });
        for (scope, value) in back {
            let place = self.source_place_of(value);
            self.own(scope, value, place);
        }
    }

    /// The same while drawing. A view only gives what is `saved` in it a first value, and that isn't written: a later release can begin
    /// with something else. When `saved .. for` resets or adopts one that was already saved, that change stays.
    pub fn begins(&mut self, cell: Cell) {
        let keep = matches!(
            cell,
            Cell::State { scope, value }
                if self
                    .open
                    .get(&(scope, value))
                    .is_some_and(|open| open.set || self.saved.get(&open.key).is_some())
        );
        if !keep {
            if self.touched.last().is_some_and(|it| it.cell == cell) {
                self.touched.pop();
            }
            if let Cell::State { scope, value } = cell
                && self.open.contains_key(&(scope, value))
            {
                self.begun.push((scope, value));
            }
        }
    }

    /// Takes over the values that began in this drawing.
    pub fn begin(&mut self, vm: &impl Interpreter) {
        for (scope, first) in std::mem::take(&mut self.begun) {
            if self.open.remove(&(scope, first)).is_some() {
                self.opened(scope, vm);
            }
        }
    }

    /// The app ended while an event that had set something in this source wasn't over, so nobody knows what the server has. Says so
    /// once.
    pub fn is_unsure(&mut self, scope: u64, value: u32) -> bool {
        let Some(answer) = self.answer(scope, value) else {
            return false;
        };
        let key = unsure(&answer);
        // It comes from under an older name, and isn't in the files yet.
        if let Some(Some(_)) = self.changes.get(&key) {
            self.changes.remove(&key);
            return true;
        }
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
        // Once one of them is over, what it set stays.
        self.left_source
            .retain(|_, (_, _, all)| all.iter().all(|by| waits(by.event)));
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
                self.changes.insert(key, Some(is_not_sure()));
            }
        }
    }

    /// The engine emptied the value of a source, so nothing in it belongs to the user any more.
    pub fn emptied(&mut self, scope: u64, value: u32) {
        let place = self.source_place_of(value);
        self.own(scope, value, place);
    }

    /// All states of a source are in this place from now on.
    fn own(&mut self, scope: u64, value: u32, place: Place) {
        let Some(name) = self.states.get(&value).map(|it| it.name.clone()) else {
            return;
        };
        let mut clear_used = None;
        for (_, open) in self.open.range_mut((scope, 0)..=(scope, u32::MAX)) {
            let of = open.known.source.as_ref();
            if open.place != place && of.is_some_and(|it| it.0 == name) {
                open.place = place;
                // All of it goes to the other file.
                open.changed
                    .extend(open.entries.keys().map(|&entry| entry as u32));
                if place == Place::Files && of.is_some_and(|it| it.1 == 0) {
                    clear_used = Some(time_of_use(&open.key));
                }
            }
        }
        if let Some(used_key) = clear_used
            && self.saved.get(&used_key).is_some()
        {
            self.changes.insert(used_key, None);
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
        let mut own = vec![];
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
                        own.push((scope, open.known.state.first, by(open), open.place));
                        open.changed.push(ITSELF);
                        open.set = true;
                    }
                }
                Cell::Field { column, row } => {
                    let record = vm.record(column);
                    let row = number_of(Row { record, row });
                    for (&(scope, first), open) in &mut self.open {
                        if let Some(&entry) = open.rows.get(&row) {
                            own.push((scope, first, by(open), open.place));
                            open.changed.push(entry);
                        }
                    }
                }
            }
        }
        for (scope, value, by, was) in own {
            let (Some(by), Some(answer)) = (by, self.answer(scope, value)) else {
                continue;
            };
            self.own(scope, value, Place::Files);
            if was != Place::Files {
                let new = || (scope, value, vec![]);
                self.left_source.entry(answer.clone()).or_insert_with(new);
            }
            if let Some((_, _, all)) = self.left_source.get_mut(&answer)
                && !all.contains(&by)
            {
                all.push(by);
            }
            self.unsure.insert((answer, by.event));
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
        let older = self.older(kind, &path);
        for path in std::iter::once(path).chain(older) {
            self.open.retain(|_, open| !open.key.starts_with(&path));
            self.unsure.retain(|it| !it.0.starts_with(&path));
            self.left_source.retain(|it, _| !it.starts_with(&path));
            self.changes.retain(|key, _| !key.starts_with(&path));
            remove(&self.saved, &path, &mut self.changes);
            self.forgotten.push(path);
        }
    }

    /// Removes a closed `saved source` answer whose `keep for` window has elapsed while its scope stayed closed.
    pub fn expire_closed(&mut self, answer_key: &[u8]) {
        if self.open.values().any(|open| open.key == answer_key) {
            return;
        }
        let keys: [Vec<u8>; 5] = [
            answer_key.to_vec(),
            super::room::state_of(answer_key, " updated").to_vec(),
            super::room::state_of(answer_key, " old").to_vec(),
            time_of_use(answer_key).to_vec(),
            unsure(answer_key).to_vec(),
        ];
        self.unsure.retain(|it| it.0.as_slice() != answer_key);
        self.left_source.remove(answer_key);
        for key in keys {
            self.changes.retain(|k, _| !k.starts_with(&key));
            remove(&self.saved, &key, &mut self.changes);
        }
    }

    /// What another release kept elsewhere or not sealed is written by itself. So it's done whatever happens to the event.
    fn move_all(&mut self) {
        let mut changes = Changes::new();
        for (start, (place, private)) in std::mem::take(&mut self.moved) {
            self.as_it_is(&start, place, private, &mut changes);
        }
        self.saved.move_as_it_is(changes);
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
            self.used_now(&key, Place::Cache, now);
        }
        self.touched.clear();
        self.note_unsure(waits);
        self.move_all();
        let forgotten = std::mem::take(&mut self.forgotten);
        let mut changes = std::mem::take(&mut self.changes);
        if self.over(&changes) > 0 {
            let shown = shown(self);
            self.fit(&mut changes, &shown);
        }
        // New files, so that the old value doesn't stay in them.
        let result = if std::mem::take(&mut self.too_deep) {
            Err(saved::Error::TooDeep)
        } else if changes.is_empty() && forgotten.is_empty() {
            Ok(())
        } else {
            let dev = self.device_evictable_if_needed(&changes);
            self.saved
                .write_with_evictable(changes, !forgotten.is_empty(), dev)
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

impl Known {
    /// For a `saved source`: `Place::Device` if requested, otherwise `Place::Cache`.
    pub(super) fn source_place(&self) -> Place {
        match self.place {
            Place::Device => Place::Device,
            _ => Place::Cache,
        }
    }

    /// Reads what the files have. Nothing when it doesn't fit.
    fn reader<'a>(&'a self, found: &Found, itself: &'a [u8]) -> Option<Reader<'a>> {
        let shape = found.turn.map_or(self.shape, |turn| turn.shape);
        Reader::new(&self.shapes, shape, itself, !found.older)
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
    changes.extend(files.keys(prefix).map(|key| (key.clone(), None)));
}
