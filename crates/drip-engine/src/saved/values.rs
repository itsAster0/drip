//! The values in memory. The engine's thread has them and so does the writing thread, and both share the bytes.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::Arc;

use super::format::size_of;

pub type Bytes = Arc<[u8]>;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Value {
    pub bytes: Bytes,
    /// It can be fetched again, as the answer of a `saved source`. `clear_fetched` removes only these.
    pub fetched: bool,
}

/// What one event changed. `None` removes the key.
pub type Changes = BTreeMap<Bytes, Option<Value>>;

/// The values of one file.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Side {
    pub map: BTreeMap<Bytes, Bytes>,
    /// How many bytes they take in a file that holds nothing else.
    pub size: usize,
}

impl Side {
    pub fn set(&mut self, key: Bytes, value: Bytes) {
        self.size += size_of(&key, &value);
        if let Some(old) = self.map.insert(key.clone(), value) {
            self.size -= size_of(&key, &old);
        }
    }

    pub fn remove(&mut self, key: &[u8]) {
        if let Some(old) = self.map.remove(key) {
            self.size -= size_of(key, &old);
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
                Some(value) => side.set(key.clone(), value.bytes.clone()),
                None => side.remove(key),
            }
        }
    }

    pub fn without_prefix(&self, prefix: &[u8]) -> Changes {
        let from = (Bound::Included(prefix), Bound::Unbounded);
        let sides = [&self.kept, &self.fetched].into_iter();
        let keys = sides.flat_map(|side| {
            let keys = side.map.range::<[u8], _>(from).map(|(key, _)| key);
            keys.take_while(|key| key.starts_with(prefix))
        });
        keys.map(|key| (key.clone(), None)).collect()
    }

    pub fn without_fetched(&self) -> Changes {
        let keys = self.fetched.map.keys();
        keys.map(|key| (key.clone(), None)).collect()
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
