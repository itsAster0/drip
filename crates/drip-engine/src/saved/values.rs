//! The values in memory. The engine's thread has them and so does the writing thread, and both share the bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::format::{Read, size_of};
use super::vault::{Opened, Vault};
use drip_code::Place;

pub type Bytes = Arc<[u8]>;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Value {
    pub bytes: Bytes,
    pub place: Place,
    /// It's sealed in the files.
    pub private: bool,
}

/// What one event changed. `None` removes the key.
pub type Changes = BTreeMap<Bytes, Option<Value>>;

/// How long to wait before each new try when the secure store can't open something now. The first screen waits too, so this is for the
/// whole start and not for each value.
const WAITS: [Duration; 3] = [
    Duration::from_millis(20),
    Duration::from_millis(80),
    Duration::from_millis(200),
];
const LONGEST_WAIT: Duration = Duration::from_millis(300);

/// The values of one file.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Side {
    pub map: BTreeMap<Bytes, Bytes>,
    /// The keys of private values. The writer's thread has these values as they are in the files, the engine's thread as they are.
    pub private: BTreeSet<Bytes>,
    /// The keys of private values that couldn't be opened in this start. `map` has them sealed, because they still take their space and
    /// can still be removed. Nobody can read them until the next start.
    pub locked: BTreeSet<Bytes>,
    /// How many bytes they take in a file that holds nothing else.
    pub size: usize,
}

impl Side {
    /// What is there after these changes, which came in this order.
    pub fn after(mut changes: Vec<Read>) -> Self {
        // Changes of the same key stay in their order. Building the map at once is much faster than one key at a time.
        changes.sort_by_key(|change| change.0);
        let mut side = Side::default();
        let mut all = Vec::new();
        for same in changes.chunk_by(|a, b| a.0 == b.0) {
            if let Some(&(key, Some((value, private)))) = same.last() {
                side.size += size_of(key, value);
                let key = Bytes::from(key);
                if private {
                    side.private.insert(key.clone());
                }
                all.push((key, value.into()));
            }
        }
        side.map = all.into_iter().collect();
        side
    }

    pub fn set(&mut self, key: Bytes, value: Bytes, private: bool) {
        self.size += size_of(&key, &value);
        if private {
            self.private.insert(key.clone());
        } else {
            self.private.remove(&key);
        }
        self.locked.remove(&key);
        if let Some(old) = self.map.insert(key.clone(), value) {
            self.size -= size_of(&key, &old);
        }
    }

    pub fn remove(&mut self, key: &[u8]) {
        if let Some(old) = self.map.remove(key) {
            self.size -= size_of(key, &old);
            self.private.remove(key);
            self.locked.remove(key);
        }
    }

    fn under(&self, prefix: &[u8]) -> impl Iterator<Item = (&Bytes, &Bytes)> {
        let from = (Bound::Included(prefix), Bound::Unbounded);
        let all = self.map.range::<[u8], _>(from);
        all.take_while(move |(key, _)| key.starts_with(prefix))
    }

    fn get(&self, key: &[u8]) -> Option<&Bytes> {
        self.map.get(key).filter(|_| !self.locked.contains(key))
    }
}

/// All values, by their place. A key is only ever in one of them.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Values(pub(super) [Side; 3]);

impl Values {
    /// What is in one place, in the order of the keys. Private values are as they were given: a store has them sealed.
    pub fn in_place(&self, place: Place) -> impl Iterator<Item = (&Bytes, Value)> {
        let side = self.side(place);
        side.map.iter().map(move |(key, bytes)| {
            let value = Value {
                bytes: bytes.clone(),
                place,
                private: side.private.contains(key),
            };
            (key, value)
        })
    }

    pub fn size(&self) -> usize {
        self.0.iter().map(|side| side.size).sum()
    }

    pub(super) fn side(&self, place: Place) -> &Side {
        &self.0[place as usize]
    }

    pub fn get(&self, key: &[u8]) -> Option<&Bytes> {
        self.find(key).map(|it| it.0)
    }

    /// Also says where it is.
    pub fn find(&self, key: &[u8]) -> Option<(&Bytes, Place)> {
        let mut places = Place::ALL.into_iter();
        places.find_map(|place| Some((self.side(place).get(key)?, place)))
    }

    pub fn is_private(&self, key: &[u8]) -> bool {
        self.0.iter().any(|side| side.private.contains(key))
    }

    /// Whether this change would leave everything as it is.
    pub fn has(&self, key: &[u8], change: Option<&Value>) -> bool {
        let there = self.find(key);
        there.map(|(bytes, place)| (bytes, place, self.is_private(key)))
            == change.map(|it| (&it.bytes, it.place, it.private))
    }

    /// Opens every private value, or none when the store can't do it now: half of a list would look like all of it. One whose key is gone
    /// counts as never saved.
    pub(super) fn open_private(&mut self, vault: &mut impl Vault) {
        let mut open = opener(vault);
        let mut opened = Vec::new();
        for (at, side) in self.0.iter().enumerate() {
            for key in &side.private {
                let Some(value) = open(&side.map[key]) else {
                    for side in &mut self.0 {
                        side.locked = side.private.clone();
                    }
                    return;
                };
                opened.push((at, key.clone(), value));
            }
        }
        for (at, key, value) in opened {
            match value {
                Some(value) => self.0[at].set(key, value, true),
                None => self.0[at].remove(&key),
            }
        }
    }

    pub fn size_after(&self, changes: &Changes) -> [usize; 3] {
        let mut sizes = Place::ALL.map(|place| self.side(place).size);
        for (key, change) in changes {
            if let Some(new) = change {
                sizes[new.place as usize] += size_of(key, &new.bytes);
            }
            for (side, size) in self.0.iter().zip(&mut sizes) {
                *size -= side.map.get(key).map_or(0, |old| size_of(key, old));
            }
        }
        sizes
    }

    /// A key that goes to another place leaves the one where it was.
    pub fn apply(&mut self, changes: &Changes) {
        for (key, change) in changes {
            let place = change.as_ref().map(|value| value.place);
            for other in Place::ALL.into_iter().filter(|it| Some(*it) != place) {
                self.0[other as usize].remove(key);
            }
            if let Some(value) = change {
                let side = &mut self.0[value.place as usize];
                side.set(key.clone(), value.bytes.clone(), value.private);
            }
        }
    }

    pub fn under(&self, prefix: &[u8]) -> impl Iterator<Item = (&Bytes, &Bytes)> {
        self.0.iter().flat_map(move |side| {
            let all = side.under(prefix);
            all.filter(|(key, _)| !side.locked.contains(*key))
        })
    }

    /// Also those that couldn't be opened.
    pub fn keys(&self, prefix: &[u8]) -> impl Iterator<Item = &Bytes> {
        let sides = self.0.iter();
        sides.flat_map(move |side| side.under(prefix).map(|(key, _)| key))
    }

    pub fn without_cache(&self) -> Changes {
        let keys = self.side(Place::Cache).map.keys();
        keys.map(|key| (key.clone(), None)).collect()
    }
}

/// Opens one value after another. Gives `None` when the store can't do it now, and nothing in it when the key is gone.
fn opener(vault: &mut impl Vault) -> impl FnMut(&[u8]) -> Option<Option<Bytes>> {
    let start = Instant::now();
    let mut waits = WAITS.into_iter();
    move |sealed: &[u8]| loop {
        match vault.open(sealed) {
            Opened::Value(value) => return Some(Some(Bytes::from(value))),
            Opened::Gone => return Some(None),
            Opened::NotNow => {}
        }
        // The tries take time too.
        let left = LONGEST_WAIT.saturating_sub(start.elapsed());
        thread::sleep(waits.next().filter(|_| !left.is_zero())?.min(left));
    }
}

/// These changes with their private values as they are, or `None` when the store can't open them now.
pub(super) fn opened(mut changes: Changes, vault: &mut impl Vault) -> Option<Changes> {
    let mut open = opener(vault);
    for change in changes.values_mut() {
        if let Some(value) = change.as_mut().filter(|it| it.private) {
            match open(&value.bytes)? {
                Some(bytes) => value.bytes = bytes,
                None => *change = None,
            }
        }
    }
    Some(changes)
}

/// Seals the changes before they go into the files.
pub struct Seal<V> {
    vault: V,
    /// Each private value as it is and as it was sealed last. The same value sealed again would have other bytes, and look like a change.
    last: BTreeMap<Bytes, (Bytes, Bytes)>,
}

impl<V: Vault> Seal<V> {
    /// `files` has the values as they are in the files, and `values` as they are.
    pub fn new(vault: V, files: &Values, values: &Values) -> Self {
        let private = values.0.iter().flat_map(|side| &side.private);
        let last = private.filter_map(|key| {
            let both = (values.get(key)?.clone(), files.get(key)?.clone());
            Some((key.clone(), both))
        });
        Seal {
            last: last.collect(),
            vault,
        }
    }

    /// `None` when the phone's secure store can't seal them now.
    pub fn sealed(&mut self, changes: &Changes) -> Option<Changes> {
        let mut sealed = changes.clone();
        for (key, change) in &mut sealed {
            let Some(value) = change.as_mut().filter(|it| it.private) else {
                self.last.remove(key);
                continue;
            };
            let last = self.last.get(key).filter(|it| it.0 == value.bytes);
            let bytes = match last {
                Some((_, bytes)) => bytes.clone(),
                None => self.vault.seal(&value.bytes)?.into(),
            };
            let plain = std::mem::replace(&mut value.bytes, bytes.clone());
            self.last.insert(key.clone(), (plain, bytes));
        }
        Some(sealed)
    }
}

/// What a store writes at once: one or more whole events. A value that a later event replaced isn't in it any more,
/// so it can't grow without end while the disk is slow.
#[derive(Default)]
pub struct Batch {
    pub changes: Changes,
    /// Something was forgotten, so nothing old may stay in the files.
    pub forget: bool,
    /// The phone is short of space. `changes` removes all of the cache, and that has to work on a full disk.
    pub clear_cache: bool,
}

impl Batch {
    pub(super) fn add(&mut self, later: Batch) {
        if self.changes.is_empty() {
            self.changes = later.changes;
        } else {
            self.changes.extend(later.changes);
        }
        self.forget |= later.forget;
        self.clear_cache |= later.clear_cache;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty() && !self.forget && !self.clear_cache
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_at_once_is_the_same_as_one_at_a_time() {
        let kinds: [Read; 6] = [
            (b"a", None),
            (b"a", Some((b"1", false))),
            (b"a", Some((b"long", true))),
            (b"b", None),
            (b"b", Some((b"2", false))),
            (b"b", Some((b"", true))),
        ];
        for number in 0..6_usize.pow(5) {
            let place = |digit| number / 6_usize.pow(digit) % 6;
            let changes: Vec<Read> = (0..5).map(|digit| kinds[place(digit)]).collect();
            let mut side = Side::default();
            for &(key, value) in &changes {
                match value {
                    Some((value, private)) => side.set(key.into(), value.into(), private),
                    None => side.remove(key),
                }
            }
            assert_eq!(Side::after(changes.clone()), side, "{changes:?}");
        }
    }
}
