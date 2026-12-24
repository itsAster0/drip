//! The values in memory. The engine's thread has them and so does the writing thread, and both share the bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use super::format::{Read, size_of};
use super::vault::Vault;

pub type Bytes = Arc<[u8]>;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Value {
    pub bytes: Bytes,
    /// It can be fetched again, as the answer of a `saved source`. `clear_fetched` removes only these.
    pub fetched: bool,
    /// It's sealed in the files.
    pub private: bool,
}

/// What one event changed. `None` removes the key.
pub type Changes = BTreeMap<Bytes, Option<Value>>;

/// The values of one file.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Side {
    pub map: BTreeMap<Bytes, Bytes>,
    /// The keys of private values. The writer's thread has these values as they are in the files, the engine's thread as they are.
    pub private: BTreeSet<Bytes>,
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
        if let Some(old) = self.map.insert(key.clone(), value) {
            self.size -= size_of(&key, &old);
        }
    }

    pub fn remove(&mut self, key: &[u8]) {
        if let Some(old) = self.map.remove(key) {
            self.size -= size_of(key, &old);
            self.private.remove(key);
        }
    }
}

/// A key is only ever in one of the two.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Values {
    pub kept: Side,
    pub fetched: Side,
}

impl Values {
    pub fn size(&self) -> usize {
        self.kept.size + self.fetched.size
    }

    pub fn get(&self, key: &[u8]) -> Option<&Bytes> {
        self.kept.map.get(key).or_else(|| self.fetched.map.get(key))
    }

    /// Also says whether it can be fetched again.
    pub fn find(&self, key: &[u8]) -> Option<(&Bytes, bool)> {
        let kept = self.kept.map.get(key).map(|it| (it, false));
        kept.or_else(|| self.fetched.map.get(key).map(|it| (it, true)))
    }

    pub fn is_private(&self, key: &[u8]) -> bool {
        self.kept.private.contains(key) || self.fetched.private.contains(key)
    }

    /// Whether this change would leave everything as it is.
    pub fn has(&self, key: &[u8], change: Option<&Value>) -> bool {
        let there = self.find(key);
        there.map(|(bytes, fetched)| (bytes, fetched, self.is_private(key)))
            == change.map(|it| (&it.bytes, it.fetched, it.private))
    }

    /// Opens every private value. One that the store can't open counts as never saved.
    pub fn open_private(&mut self, vault: &mut impl Vault) {
        for side in [&mut self.kept, &mut self.fetched] {
            for key in side.private.clone() {
                match vault.open(&side.map[&key]) {
                    Some(value) => side.set(key, value.into(), true),
                    None => side.remove(&key),
                }
            }
        }
    }

    pub fn size_after(&self, changes: &Changes) -> usize {
        let mut size = self.size();
        for (key, change) in changes {
            size += change.as_ref().map_or(0, |v| size_of(key, &v.bytes));
            size -= self.get(key).map_or(0, |old| size_of(key, old));
        }
        size
    }

    pub fn apply(&mut self, changes: &Changes) {
        for (key, change) in changes {
            let (side, other) = match change {
                Some(Value { fetched: true, .. }) => (&mut self.fetched, &mut self.kept),
                _ => (&mut self.kept, &mut self.fetched),
            };
            other.remove(key);
            match change {
                Some(value) => side.set(key.clone(), value.bytes.clone(), value.private),
                None => side.remove(key),
            }
        }
    }

    pub fn under(&self, prefix: &[u8]) -> impl Iterator<Item = (&Bytes, &Bytes)> {
        let from = (Bound::Included(prefix), Bound::Unbounded);
        let sides = [&self.kept, &self.fetched].into_iter();
        sides.flat_map(move |side| {
            let all = side.map.range::<[u8], _>(from);
            all.take_while(move |(key, _)| key.starts_with(prefix))
        })
    }

    pub fn without_fetched(&self) -> Changes {
        let keys = self.fetched.map.keys();
        keys.map(|key| (key.clone(), None)).collect()
    }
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
        let private = [&values.kept, &values.fetched].into_iter();
        let private = private.flat_map(|side| &side.private);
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

/// Everything that waits to be written: one or more whole events. A value that a later event replaced isn't in it any more,
/// so it can't grow without end while the disk is slow.
#[derive(Default)]
pub struct Batch {
    pub changes: Changes,
    /// Something was forgotten, so nothing old may stay in the files.
    pub forget: bool,
    pub clear_fetched: bool,
}

impl Batch {
    pub fn add(&mut self, later: Batch) {
        if self.changes.is_empty() {
            self.changes = later.changes;
        } else {
            self.changes.extend(later.changes);
        }
        self.forget |= later.forget;
        self.clear_fetched |= later.clear_fetched;
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && !self.forget && !self.clear_fetched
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
