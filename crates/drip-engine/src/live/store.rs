//! Joins the states marked `saved` to their files. It notices what changed, and gives all of it to the writer together.

use crate::saved::{self, Bytes, Changes, Saved};
use drip_code::border::{Cell, Code, Interpreter, State, Value};
use std::collections::BTreeMap;

/// Values inside each other. The interpreter gives no more either.
const DEEP: usize = 1000;

struct Known {
    state: State,
    name: Bytes,
    means: Bytes,
}

pub struct Store {
    pub saved: Saved,
    /// The name of each kind of scope
    kinds: BTreeMap<u32, Bytes>,
    /// Each `saved` by its `first`
    states: BTreeMap<u32, Known>,
    /// The kind of each scope, and what the keys of its values start with
    scopes: BTreeMap<u64, (u32, Vec<u8>)>,
    /// First values, which aren't saved as long as they stay like this
    firsts: BTreeMap<(u64, u32), Vec<u8>>,
    /// Scope and value of what was set
    touched: Vec<(u64, u32)>,
    /// A field of some record changed. Nobody knows which states have it.
    fields: bool,
    changes: Changes,
}

impl Store {
    pub fn new(saved: Saved) -> Self {
        Store {
            saved,
            kinds: BTreeMap::new(),
            states: BTreeMap::new(),
            scopes: BTreeMap::new(),
            firsts: BTreeMap::new(),
            touched: Vec::new(),
            fields: false,
            changes: Changes::new(),
        }
    }

    pub fn learn(&mut self, code: &Code, vm: &impl Interpreter) {
        let bytes = |name| Bytes::from(vm.text(name).as_bytes());
        for kind in &code.kinds {
            self.kinds.insert(kind.kind, bytes(kind.name));
        }
        for &state in code.states.iter().filter(|s| s.saved) {
            let known = Known {
                state,
                name: bytes(state.name),
                means: bytes(state.means),
            };
            self.states.insert(state.first, known);
        }
    }

    /// Call this before the scope gets its first values.
    pub fn open(&mut self, scope: u64, parent: u64, kind: u32, key: &[Value]) {
        let mut path = Vec::new();
        if let Some(name) = self.kinds.get(&kind) {
            path.clone_from(&self.scopes[&parent].1);
            path.push(1);
            put(&mut path, name);
            // A key is numbers, Bools and texts.
            write_all(&mut path, key);
        }
        self.scopes.insert(scope, (kind, path));
    }

    /// Remembers first values that don't come from the files.
    pub fn opened(&mut self, scope: u64, vm: &impl Interpreter) {
        let kind = self.scopes[&scope].0;
        for (&first, known) in self.states.iter().filter(|s| s.1.state.kind == kind) {
            if !self.firsts.contains_key(&(scope, first))
                && self.read(scope, first).is_none()
                && let Some(values) = vm.values(scope, first)
            {
                self.firsts
                    .insert((scope, first), bytes_of(&known.means, &values));
            }
        }
    }

    pub fn close(&mut self, scope: u64) {
        self.scopes.remove(&scope);
        self.firsts.retain(|key, _| key.0 != scope);
    }

    pub fn touch(&mut self, cell: Cell) {
        match cell {
            Cell::State { scope, value } => {
                if !self.touched.contains(&(scope, value)) {
                    self.touched.push((scope, value));
                }
            }
            Cell::Field { .. } => self.fields = true,
        }
    }

    fn key(&self, scope: u64, first: u32) -> Option<Bytes> {
        let mut key = self.scopes.get(&scope)?.1.clone();
        key.push(0);
        key.extend_from_slice(&self.states.get(&first)?.name);
        Some(key.into())
    }

    fn bytes(&self, key: &[u8]) -> Option<&[u8]> {
        match self.changes.get(key) {
            Some(change) => change.as_ref().map(|value| &*value.bytes),
            None => self.saved.get(key),
        }
    }

    pub fn read(&self, scope: u64, first: u32) -> Option<Vec<Value>> {
        let mut bytes = self.bytes(&self.key(scope, first)?)?;
        let from = &mut bytes;
        if take(from)? != &*self.states[&first].means {
            return None;
        }
        let values = read_all(from, 0)?;
        from.is_empty().then_some(values)
    }

    /// Takes what changed since the last time out of the interpreter.
    pub fn collect(&mut self, vm: &impl Interpreter) {
        let mut found = Vec::new();
        for (scope, value) in std::mem::take(&mut self.touched) {
            if let Some((&first, known)) = self.states.range(..=value).next_back()
                && value < first + known.state.count
            {
                found.push((scope, first, true));
            }
        }
        if std::mem::take(&mut self.fields) {
            for (&scope, &(kind, _)) in &self.scopes {
                let states = self.states.iter().filter(|s| s.1.state.kind == kind);
                found.extend(states.map(|(&first, _)| (scope, first, false)));
            }
        }
        for (scope, first, set) in found {
            let Some(key) = self.key(scope, first) else {
                continue;
            };
            // It was closed and opened again. The new one counts.
            let path = &self.scopes[&scope].1;
            if (self.scopes.range(scope + 1..)).any(|(_, (_, newer))| newer == path) {
                continue;
            }
            let Some(values) = vm.values(scope, first) else {
                continue;
            };
            let bytes = bytes_of(&self.states[&first].means, &values);
            let is_first = !set && self.firsts.get(&(scope, first)) == Some(&bytes);
            if self.bytes(&key) == Some(&bytes) || is_first && self.read(scope, first).is_none() {
                continue;
            }
            let value = saved::Value {
                bytes: bytes.into(),
                fetched: false,
            };
            self.changes.insert(key, Some(value));
        }
    }

    /// Everything since the last time is saved together.
    pub fn write(&mut self) -> Result<(), saved::Error> {
        if self.changes.is_empty() {
            return Ok(());
        }
        self.saved.write(std::mem::take(&mut self.changes))
    }
}

fn bytes_of(means: &[u8], values: &[Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    put(&mut bytes, means);
    write_all(&mut bytes, values);
    bytes
}

fn size(to: &mut Vec<u8>, size: usize) {
    // More than this doesn't fit in the memory of a script.
    let size = u32::try_from(size).expect("less than 4 GB");
    to.extend_from_slice(&size.to_le_bytes());
}

fn put(to: &mut Vec<u8>, bytes: &[u8]) {
    size(to, bytes.len());
    to.extend_from_slice(bytes);
}

fn write_all(to: &mut Vec<u8>, values: &[Value]) {
    size(to, values.len());
    for value in values {
        write(to, value);
    }
}

/// The number of the case, then what is in it.
fn write(to: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Nil => to.push(0),
        Value::Int(n) => {
            to.push(1);
            to.extend_from_slice(&n.to_le_bytes());
        }
        Value::Num(n) => {
            to.push(2);
            to.extend_from_slice(&n.to_bits().to_le_bytes());
        }
        Value::Bool(yes) => to.extend_from_slice(&[3, u8::from(*yes)]),
        Value::Text(text) => {
            to.push(4);
            put(to, text.as_bytes());
        }
        Value::List(items) => {
            to.push(5);
            write_all(to, items);
        }
        Value::Map(items) => {
            to.push(6);
            size(to, items.len());
            for (key, value) in items {
                write(to, key);
                write(to, value);
            }
        }
        Value::Record(fields) => {
            to.push(7);
            write_all(to, fields);
        }
        Value::Scope(_) => unreachable!("`values` gives none"),
    }
}

fn some<'a>(from: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (some, rest) = from.split_at_checked(count)?;
    *from = rest;
    Some(some)
}

fn read_size(from: &mut &[u8]) -> Option<usize> {
    let size = some(from, 4)?.try_into().ok()?;
    usize::try_from(u32::from_le_bytes(size)).ok()
}

fn take<'a>(from: &mut &'a [u8]) -> Option<&'a [u8]> {
    let size = read_size(from)?;
    some(from, size)
}

fn read_all(from: &mut &[u8], deep: usize) -> Option<Vec<Value>> {
    let size = read_size(from)?;
    (0..size).map(|_| read(from, deep)).collect()
}

fn read(from: &mut &[u8], deep: usize) -> Option<Value> {
    if deep > DEEP {
        return None;
    }
    Some(match some(from, 1)?[0] {
        0 => Value::Nil,
        1 => Value::Int(i64::from_le_bytes(some(from, 8)?.try_into().ok()?)),
        2 => {
            let bits = u64::from_le_bytes(some(from, 8)?.try_into().ok()?);
            Value::Num(f64::from_bits(bits))
        }
        3 => Value::Bool(some(from, 1)?[0] == 1),
        4 => Value::Text(String::from_utf8(take(from)?.into()).ok()?),
        5 => Value::List(read_all(from, deep + 1)?),
        6 => {
            let size = read_size(from)?;
            let mut item = || Some((read(from, deep + 1)?, read(from, deep + 1)?));
            Value::Map((0..size).map(|_| item()).collect::<Option<_>>()?)
        }
        7 => Value::Record(read_all(from, deep + 1)?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back() {
        let all = vec![
            Value::Nil,
            Value::Int(-3),
            Value::Num(0.5),
            Value::Bool(true),
            Value::List(vec![Value::Text("ä".into()), Value::Record(vec![Value::Nil])]),
            Value::Map(vec![(Value::Int(1), Value::List(Vec::new()))]),
        ];
        let mut bytes = Vec::new();
        write_all(&mut bytes, &all);
        assert_eq!(read_all(&mut &bytes[..], 0), Some(all));
        // Half of one is none.
        for end in 0..bytes.len() {
            assert_eq!(read_all(&mut &bytes[..end], 0), None);
        }
    }
}
