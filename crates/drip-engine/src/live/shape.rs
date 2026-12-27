//! Saved values as bytes. `docs/saved.md` has the format. What a value is made of is written next to it, with the names of fields and
//! cases. So a release that knows it by another [`Shape`] can read it, or says that it doesn't fit.

use crate::saved::Bytes;
use drip_code::border::{Interpreter, Kept, Row, Value};
use drip_code::{Case, Field, Is, Module, Record, Shape, Type};
use std::collections::{HashMap, HashSet};

/// All that the module of one version says about what is saved.
pub struct Shapes {
    shapes: Vec<Shape>,
    types: Vec<Type>,
    records: Vec<Record>,
}

impl Shapes {
    pub fn new(module: &Module) -> Self {
        Shapes {
            shapes: module.shapes.clone(),
            types: module.types.clone(),
            records: module.records.clone(),
        }
    }

    fn shape(&self, shape: u16) -> &Shape {
        &self.shapes[usize::from(shape)]
    }

    fn width(&self, shape: u16) -> usize {
        self.shape(shape).slots.len()
    }

    fn fields(&self, shape: u16) -> &[Field] {
        match &self.shape(shape).is {
            Is::Record { fields, .. } => fields,
            _ => unreachable!("only a record has fields"),
        }
    }

    /// The slots of an enum, and whether they are in a record that nobody sees.
    fn slots_of_enum(&self, shape: &Shape) -> (Vec<u16>, bool) {
        match self.types[usize::from(shape.slots[0])] {
            Type::Record(record) => (self.records[usize::from(record)].fields.clone(), true),
            _ => (shape.slots.clone(), false),
        }
    }

    fn zeros(&self, slots: &[u16]) -> Vec<Value> {
        let zero = |&ty: &u16| match self.types[usize::from(ty)] {
            Type::Int => Value::Int(0),
            Type::Num => Value::Num(0.0),
            Type::Bool => Value::Bool(false),
            Type::Text => Value::Text(String::new()),
            Type::List(_) => Value::List(Vec::new()),
            Type::Map(..) => Value::Map(Vec::new()),
            Type::Record(_) | Type::Opt(_) => Value::Nil,
            Type::Scope(_) | Type::Func(_) => unreachable!("nothing saves one"),
        };
        slots.iter().map(zero).collect()
    }

    /// This shape and all it leads to, by their numbers here. The same bytes in every release where they are the same.
    pub fn describe(&self, root: u16) -> Vec<u8> {
        let mut all = vec![root];
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(&shape) = all.get(at) {
            at += 1;
            let mut number = |out: &mut Vec<u8>, shape: u16| {
                let place = all.iter().position(|&known| known == shape);
                let place = place.unwrap_or_else(|| {
                    all.push(shape);
                    all.len() - 1
                });
                put_number(out, place);
            };
            let shape = self.shape(shape);
            match &shape.is {
                Is::Plain(name) => {
                    let kind = match self.types[usize::from(shape.slots[0])] {
                        Type::Int => 0,
                        Type::Num => 1,
                        Type::Bool => 2,
                        _ => 3,
                    };
                    out.extend([0, kind]);
                    put(&mut out, name.as_bytes());
                }
                Is::List(item) => {
                    out.push(1);
                    number(&mut out, *item);
                }
                Is::Map(key, value) => {
                    out.push(2);
                    number(&mut out, *key);
                    number(&mut out, *value);
                }
                Is::Maybe(of) => {
                    out.push(3);
                    number(&mut out, *of);
                }
                Is::Record { name, fields } => {
                    out.push(4);
                    put(&mut out, name.as_bytes());
                    put_number(&mut out, fields.len());
                    for field in fields {
                        put(&mut out, field.name.as_bytes());
                        number(&mut out, field.shape);
                    }
                }
                Is::Enum { name, error, cases } => {
                    out.extend([5, u8::from(*error)]);
                    put(&mut out, name.as_bytes());
                    put_number(&mut out, cases.len());
                    for case in cases {
                        put(&mut out, case.name.as_bytes());
                        put_number(&mut out, case.values.len());
                        for part in &case.values {
                            number(&mut out, part.shape);
                        }
                    }
                }
            }
        }
        out
    }
}

/// Writes what one entry of the file holds: the values of a state, or the fields of a record. Nothing from here is right after a `None`,
/// which means that too much is inside each other.
pub struct Writer<'a, I, F> {
    pub shapes: &'a Shapes,
    pub vm: &'a I,
    /// Gives the number of a record in the file.
    pub number: F,
    pub out: &'a mut Vec<u8>,
}

impl<I: Interpreter, F: FnMut(Row, u16) -> u32> Writer<'_, I, F> {
    pub fn fields(&mut self, shape: u16, row: Row) -> Option<()> {
        let values = self.vm.row_values(row)?;
        let mut rest = &values[..];
        for field in self.shapes.fields(shape) {
            let (own, others) = rest.split_at(self.shapes.width(field.shape));
            self.value(field.shape, own, 0)?;
            rest = others;
        }
        Some(())
    }

    pub fn value(&mut self, shape: u16, slots: &[Value], deep: usize) -> Option<()> {
        if deep > Value::DEEPEST {
            return None;
        }
        let place = shape;
        let shape = self.shapes.shape(place);
        match (&shape.is, &slots[0]) {
            (Is::Plain(_), Value::Int(n)) => self.out.extend(n.to_le_bytes()),
            (Is::Plain(_), Value::Num(n)) => self.out.extend(n.to_bits().to_le_bytes()),
            (Is::Plain(_), Value::Bool(yes)) => self.out.push((*yes).into()),
            (Is::Plain(_), Value::Text(text)) => put(self.out, text.as_bytes()),
            (Is::List(of), Value::List(items)) => {
                put_number(self.out, items.len());
                for item in items {
                    self.item(*of, item, deep + 1)?;
                }
            }
            (Is::Map(key, of), Value::Map(items)) => {
                put_number(self.out, items.len());
                for (k, item) in items {
                    self.item(*key, k, deep + 1)?;
                    self.item(*of, item, deep + 1)?;
                }
            }
            (Is::Maybe(_), Value::Nil | Value::Bool(false)) => self.out.push(0),
            (Is::Maybe(of), _) => {
                self.out.push(1);
                let own = if slots.len() == 1 { slots } else { &slots[1..] };
                self.value(*of, own, deep)?;
            }
            (Is::Record { .. }, Value::Nil) => put_number(self.out, 0),
            (Is::Record { .. }, Value::Row(row)) => {
                let number = (self.number)(*row, place);
                put_number(self.out, number as usize);
            }
            (Is::Enum { error, cases, .. }, _) => {
                let (types, held) = self.shapes.slots_of_enum(shape);
                if !held {
                    return self.case(*error, cases, slots, deep);
                }
                let slots = self.hidden(&types, &slots[0])?;
                self.case(*error, cases, &slots, deep + 1)?;
            }
            _ => unreachable!("the check compared the shape with the types"),
        }
        Some(())
    }

    fn case(&mut self, error: bool, cases: &[Case], slots: &[Value], deep: usize) -> Option<()> {
        if deep > Value::DEEPEST {
            return None;
        }
        // Another number is no value of this enum, so nobody can read it.
        let Value::Int(place) = slots[0] else {
            return None;
        };
        let place = usize::try_from(place).ok()?;
        let case = cases.get(place)?;
        put_number(self.out, place);
        if error {
            match &slots[1] {
                Value::Text(text) => {
                    self.out.push(1);
                    put(self.out, text.as_bytes());
                }
                _ => self.out.push(0),
            }
        }
        for part in &case.values {
            let at = |slot: &u8| usize::from(*slot);
            let first = at(&part.slots[0]);
            if part
                .slots
                .iter()
                .map(at)
                .eq(first..first + part.slots.len())
            {
                self.value(part.shape, &slots[first..][..part.slots.len()], deep)?;
            } else {
                let own = part.slots.iter().map(|slot| slots[at(slot)].clone());
                self.value(part.shape, &own.collect::<Vec<_>>(), deep)?;
            }
        }
        Some(())
    }

    fn item(&mut self, shape: u16, item: &Value, deep: usize) -> Option<()> {
        let slots = &self.shapes.shape(shape).slots;
        if slots.len() == 1 {
            return self.value(shape, std::slice::from_ref(item), deep);
        }
        let slots = self.hidden(slots, item)?;
        self.value(shape, &slots, deep + 1)
    }

    /// The fields of a record that nobody sees.
    fn hidden(&self, types: &[u16], value: &Value) -> Option<Vec<Value>> {
        match value {
            Value::Row(row) => self.vm.row_values(*row),
            _ => Some(self.shapes.zeros(types)),
        }
    }
}

/// A shape as the file has it.
enum Old<'a> {
    Plain(u8, &'a [u8]),
    List(u16),
    Map(u16, u16),
    Maybe(u16),
    Record(&'a [u8], Vec<(&'a [u8], u16)>),
    Enum {
        name: &'a [u8],
        error: bool,
        cases: Vec<(&'a [u8], Vec<u16>)>,
    },
}

impl<'a> Old<'a> {
    fn read(from: &mut &'a [u8]) -> Option<Self> {
        Some(match byte(from)? {
            0 => Old::Plain(byte(from)?, take(from)?),
            1 => Old::List(place(from)?),
            2 => Old::Map(place(from)?, place(from)?),
            3 => Old::Maybe(place(from)?),
            4 => Old::Record(
                take(from)?,
                many(from, |from| Some((take(from)?, place(from)?)))?,
            ),
            5 => Old::Enum {
                error: byte(from)? == 1,
                name: take(from)?,
                cases: many(from, |from| Some((take(from)?, many(from, place)?)))?,
            },
            _ => return None,
        })
    }

    fn inside(&self) -> Vec<u16> {
        match self {
            Old::Plain(..) => Vec::new(),
            Old::List(of) | Old::Maybe(of) => vec![*of],
            Old::Map(key, of) => vec![*key, *of],
            Old::Record(_, fields) => fields.iter().map(|field| field.1).collect(),
            Old::Enum { cases, .. } => cases.iter().flat_map(|case| case.1.clone()).collect(),
        }
    }
}

/// How a record of the file becomes one of this version.
struct Plan {
    /// For each field in the file its first slot and its shape here, or nothing when it's gone.
    to: Vec<Option<(usize, u16)>>,
    /// The first slot and the function of each field that is new.
    new: Vec<(usize, u32)>,
    width: usize,
}

/// What each function for a missing field gave, or nothing after a bug.
pub type Defaults = HashMap<u32, Option<Vec<Value>>>;

/// The entries of one state, by their numbers. 0 is the state itself, and the others are its records.
pub type Entries = Vec<(u32, Bytes)>;

/// Reads one state from its entries.
pub struct Reader<'a> {
    shapes: &'a Shapes,
    root: u16,
    old: Vec<Old<'a>>,
    /// Each with the shape in the file and the one here. There are few.
    plans: Vec<((u16, u16), Plan)>,
    /// What comes after the shapes in the first entry
    values: &'a [u8],
    /// Whether the types of the app have to have the same names.
    names: bool,
}

/// The records that were found, in the order in which something first led to them.
struct Found<'a> {
    entries: &'a Entries,
    /// The entry of each, and its shape in the file and here
    all: Vec<(usize, u16, u16)>,
    /// Where each entry is in `all`
    places: Vec<Option<u32>>,
}

/// A state as it is in the file.
pub struct Fetched {
    pub kept: Kept,
    /// The entries that were read, in that same order. The state itself comes first.
    pub order: Entries,
}

impl<'a> Reader<'a> {
    /// Nothing when the shapes don't fit. Without `names` only what is in the types of the app counts, and not what it calls them. A
    /// value under a name from before is read like that: its type can have another name now, or be there next to one that took it.
    pub fn new(shapes: &'a Shapes, root: u16, first: &'a [u8], names: bool) -> Option<Self> {
        let mut values = first;
        let mut from = take(&mut values)?;
        let mut old = Vec::new();
        while !from.is_empty() {
            old.push(Old::read(&mut from)?);
        }
        let known = |&of: &u16| usize::from(of) < old.len();
        if old.is_empty() || !old.iter().all(|old| old.inside().iter().all(known)) {
            return None;
        }
        let mut reader = Reader {
            shapes,
            root,
            old,
            plans: Vec::new(),
            values,
            names,
        };
        reader.compare()?;
        Some(reader)
    }

    /// The rules are those of "When an update changes them" in `docs/spec.md`.
    fn compare(&mut self) -> Option<()> {
        let mut left = vec![(0, self.root)];
        let mut seen = HashSet::new();
        while let Some((old, new)) = left.pop() {
            if !seen.insert((old, new)) {
                continue;
            }
            let shape = self.shapes.shape(new);
            match (&self.old[usize::from(old)], &shape.is) {
                (Old::Plain(kind, name), Is::Plain(new)) => {
                    let ty = match kind {
                        0 => Type::Int,
                        1 => Type::Num,
                        2 => Type::Bool,
                        _ => Type::Text,
                    };
                    let same = self.shapes.types[usize::from(shape.slots[0])] == ty;
                    same.then_some(())?;
                    self.is_named(name, new)?;
                }
                (Old::List(old), Is::List(new)) | (Old::Maybe(old), Is::Maybe(new)) => {
                    left.push((*old, *new));
                }
                (Old::Map(key, old), Is::Map(new_key, new)) => {
                    left.extend([(*key, *new_key), (*old, *new)]);
                }
                (Old::Record(name, fields), Is::Record { name: now, .. }) => {
                    self.is_named(name, now)?;
                    let mut plan = Plan {
                        to: vec![None; fields.len()],
                        new: Vec::new(),
                        width: 0,
                    };
                    for field in self.shapes.fields(new) {
                        let known = |old: &(&[u8], u16)| old.0 == field.name.as_bytes();
                        if let Some(at) = fields.iter().position(known) {
                            plan.to[at] = Some((plan.width, field.shape));
                            left.push((fields[at].1, field.shape));
                        } else {
                            plan.new.push((plan.width, field.default?));
                        }
                        plan.width += self.shapes.width(field.shape);
                    }
                    self.plans.push(((old, new), plan));
                }
                (
                    Old::Enum { name, cases, .. },
                    Is::Enum {
                        name: now,
                        cases: new,
                        ..
                    },
                ) => {
                    self.is_named(name, now)?;
                    (cases.len() == new.len()).then_some(())?;
                    for ((name, values), new) in cases.iter().zip(new) {
                        let same = *name == new.name.as_bytes() && values.len() == new.values.len();
                        same.then_some(())?;
                        let new = new.values.iter().map(|part| part.shape);
                        left.extend(values.iter().copied().zip(new));
                    }
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn is_named(&self, old: &[u8], new: &str) -> Option<()> {
        // Those of the language have no dot, and stay what they are.
        // Adding or removing `for` on a `saved` in a view swaps between `InView` and `InViewFor` while keeping `value`.
        let view_wrap = matches!(
            (old, new),
            (b"InView", "InViewFor") | (b"InViewFor", "InView")
        );
        let own = !self.names && old.contains(&b'.') && new.contains('.');
        (view_wrap || own || old == new.as_bytes()).then_some(())
    }

    /// The functions for fields that the file may not have.
    pub fn missing(&self) -> HashSet<u32> {
        let plans = self.plans.iter();
        plans
            .flat_map(|(_, plan)| plan.new.iter().map(|n| n.1))
            .collect()
    }

    pub fn read(&self, entries: &Entries, defaults: &Defaults) -> Option<Fetched> {
        let mut found = Found {
            entries,
            all: Vec::new(),
            places: vec![None; entries.len()],
        };
        let mut kept = Kept::default();
        let mut from = self.values;
        self.value(&mut from, 0, self.root, &mut kept.values, &mut found, 0)?;
        from.is_empty().then_some(())?;
        let mut order = Vec::with_capacity(entries.len());
        order.push(entries[0].clone());
        let mut one = Vec::new();
        while let Some(&(entry, old, new)) = found.all.get(kept.rows.len()) {
            order.push(entries[entry].clone());
            let mut from = &*entries[entry].1;
            let fields = self.fields(&mut from, (old, new), defaults, &mut found, &mut one)?;
            from.is_empty().then_some(())?;
            kept.rows.push(fields);
        }
        Some(Fetched { kept, order })
    }

    fn fields(
        &self,
        from: &mut &[u8],
        shapes: (u16, u16),
        defaults: &Defaults,
        found: &mut Found<'_>,
        one: &mut Vec<Value>,
    ) -> Option<Vec<Value>> {
        let Old::Record(_, fields) = &self.old[usize::from(shapes.0)] else {
            return None;
        };
        let (_, plan) = self.plans.iter().find(|(of, _)| *of == shapes)?;
        let mut out = vec![Value::Nil; plan.width];
        for (&(_, old), to) in fields.iter().zip(&plan.to) {
            let Some((to, new)) = *to else {
                self.skip(from, old, 0)?;
                continue;
            };
            self.value(from, old, new, one, found, 0)?;
            for (out, value) in out[to..].iter_mut().zip(one.drain(..)) {
                *out = value;
            }
        }
        for (to, func) in &plan.new {
            let values = defaults.get(func)?.as_ref()?;
            out[*to..][..values.len()].clone_from_slice(values);
        }
        Some(out)
    }

    /// Reads a value of these shapes, and adds its slots to `out`.
    fn value(
        &self,
        from: &mut &[u8],
        old: u16,
        new: u16,
        out: &mut Vec<Value>,
        found: &mut Found<'_>,
        deep: usize,
    ) -> Option<()> {
        if deep > Value::DEEPEST {
            return None;
        }
        let shape = self.shapes.shape(new);
        match (&self.old[usize::from(old)], &shape.is) {
            (Old::Plain(kind, _), _) => out.push(plain(from, *kind)?),
            (Old::List(old), Is::List(new)) => {
                let mut items = Vec::new();
                for _ in 0..number(from)? {
                    items.push(self.item(from, *old, *new, found, deep + 1)?);
                }
                out.push(Value::List(items));
            }
            (Old::Map(key, old), Is::Map(new_key, new)) => {
                let mut items = Vec::new();
                for _ in 0..number(from)? {
                    let key = self.item(from, *key, *new_key, found, deep + 1)?;
                    items.push((key, self.item(from, *old, *new, found, deep + 1)?));
                }
                out.push(Value::Map(items));
            }
            (Old::Maybe(old), Is::Maybe(new)) => {
                let there = byte(from)? == 1;
                if shape.slots.len() > 1 {
                    out.push(Value::Bool(there));
                }
                if there {
                    self.value(from, *old, *new, out, found, deep)?;
                } else if shape.slots.len() > 1 {
                    out.extend(self.shapes.zeros(&shape.slots[1..]));
                } else {
                    out.push(Value::Nil);
                }
            }
            (Old::Record(..), _) => {
                let id = number(from)? as u32;
                if id == 0 {
                    out.push(Value::Nil);
                    return Some(());
                }
                let entries = found.entries;
                // Mostly it's the one after the last.
                let after = found.all.last().map_or(1, |last| last.0 + 1);
                let entry = match entries.get(after) {
                    Some(entry) if entry.0 == id => after,
                    _ => entries.binary_search_by_key(&id, |entry| entry.0).ok()?,
                };
                let next = found.all.len() as u32;
                let place = *found.places[entry].get_or_insert(next);
                if place == next {
                    found.all.push((entry, old, new));
                }
                // One record has one shape.
                (found.all[place as usize] == (entry, old, new)).then_some(())?;
                out.push(Value::Kept(place));
            }
            (
                Old::Enum { error, cases, .. },
                Is::Enum {
                    error: can_fail,
                    cases: new,
                    ..
                },
            ) => {
                let (types, held) = self.shapes.slots_of_enum(shape);
                let deep = deep + usize::from(held);
                let mut slots = self.shapes.zeros(&types);
                let place = number(from)?;
                slots[0] = Value::Int(place as i64);
                if *error && byte(from)? == 1 {
                    let said = plain(from, 3)?;
                    if *can_fail {
                        slots[1] = said;
                    }
                }
                let mut one = Vec::new();
                for (old, part) in cases.get(place)?.1.iter().zip(&new[place].values) {
                    self.value(from, *old, part.shape, &mut one, found, deep)?;
                    for (at, value) in part.slots.iter().zip(one.drain(..)) {
                        slots[usize::from(*at)] = value;
                    }
                }
                if held {
                    out.push(Value::Record(slots));
                } else {
                    out.extend(slots);
                }
            }
            _ => unreachable!("they were compared"),
        }
        Some(())
    }

    fn item(
        &self,
        from: &mut &[u8],
        old: u16,
        new: u16,
        found: &mut Found<'_>,
        deep: usize,
    ) -> Option<Value> {
        let hidden = self.shapes.width(new) > 1;
        let mut slots = Vec::with_capacity(1);
        self.value(
            from,
            old,
            new,
            &mut slots,
            found,
            deep + usize::from(hidden),
        )?;
        if hidden {
            Some(Value::Record(slots))
        } else {
            slots.pop()
        }
    }

    /// Goes past the value of a field that is gone.
    fn skip(&self, from: &mut &[u8], old: u16, deep: usize) -> Option<()> {
        if deep > Value::DEEPEST {
            return None;
        }
        match &self.old[usize::from(old)] {
            Old::Plain(kind, _) => drop(plain(from, *kind)?),
            Old::List(of) => {
                for _ in 0..number(from)? {
                    self.skip(from, *of, deep + 1)?;
                }
            }
            Old::Map(key, of) => {
                for _ in 0..number(from)? {
                    self.skip(from, *key, deep + 1)?;
                    self.skip(from, *of, deep + 1)?;
                }
            }
            Old::Maybe(of) => {
                if byte(from)? == 1 {
                    self.skip(from, *of, deep + 1)?;
                }
            }
            Old::Record(..) => drop(number(from)?),
            Old::Enum { error, cases, .. } => {
                let place = number(from)?;
                if *error && byte(from)? == 1 {
                    take(from)?;
                }
                for of in &cases.get(place)?.1 {
                    // It may be one that holds itself.
                    self.skip(from, *of, deep + 1)?;
                }
            }
        }
        Some(())
    }
}

pub fn put_number(to: &mut Vec<u8>, number: usize) {
    // More than this doesn't fit in the memory of a script.
    let number = u32::try_from(number).expect("less than four billion");
    to.extend(number.to_le_bytes());
}

pub fn put(to: &mut Vec<u8>, bytes: &[u8]) {
    put_number(to, bytes.len());
    to.extend_from_slice(bytes);
}

fn some<'a>(from: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (some, rest) = from.split_at_checked(count)?;
    *from = rest;
    Some(some)
}

fn byte(from: &mut &[u8]) -> Option<u8> {
    some(from, 1).map(|byte| byte[0])
}

fn number(from: &mut &[u8]) -> Option<usize> {
    let bytes = some(from, 4)?.try_into().ok()?;
    usize::try_from(u32::from_le_bytes(bytes)).ok()
}

/// The place of a shape.
fn place(from: &mut &[u8]) -> Option<u16> {
    number(from)?.try_into().ok()
}

fn take<'a>(from: &mut &'a [u8]) -> Option<&'a [u8]> {
    let size = number(from)?;
    some(from, size)
}

fn many<'a, T>(
    from: &mut &'a [u8],
    mut one: impl FnMut(&mut &'a [u8]) -> Option<T>,
) -> Option<Vec<T>> {
    (0..number(from)?).map(|_| one(from)).collect()
}

fn plain(from: &mut &[u8], kind: u8) -> Option<Value> {
    let mut eight = || some(from, 8)?.try_into().ok();
    Some(match kind {
        0 => Value::Int(i64::from_le_bytes(eight()?)),
        1 => Value::Num(f64::from_bits(u64::from_le_bytes(eight()?))),
        2 => Value::Bool(byte(from)? == 1),
        _ => Value::Text(str::from_utf8(take(from)?).ok()?.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_code::{Is, Module, Record, Shape, Type, check};

    #[test]
    fn skipping_a_cyclic_maybe_stops_at_depth_limit() {
        let module = check(Module {
            types: vec![Type::Record(0)],
            records: vec![Record {
                name: "R".into(),
                fields: vec![],
            }],
            shapes: vec![Shape {
                slots: vec![0],
                is: Is::Record {
                    name: "R".into(),
                    fields: vec![],
                },
            }],
            ..Module::default()
        })
        .unwrap();
        let shapes = Shapes::new(&module);
        // Old shape table: 0 = Record "R" with dropped field "gone" of shape 1; 1 = Maybe(1) (self-cycle).
        let mut table = Vec::new();
        table.push(4);
        put(&mut table, b"R");
        put_number(&mut table, 1);
        put(&mut table, b"gone");
        put_number(&mut table, 1);
        table.push(3);
        put_number(&mut table, 1);

        let mut first = Vec::new();
        put(&mut first, &table);
        put_number(&mut first, 1); // root record entry id = 1

        // More than `Value::DEEPEST` nested `Some` tags followed by `None` must be refused, not skipped unboundedly.
        let mut body = vec![1u8; Value::DEEPEST + 2];
        body.push(0);
        let entries: Entries = vec![(0, first.into()), (1, body.into())];
        let reader = Reader::new(&shapes, 0, &entries[0].1, true).unwrap();
        assert!(reader.read(&entries, &Defaults::new()).is_none());
    }

    #[test]
    fn hostile_shape_lying_lengths_cuts_deep_and_non_finite_numbers() {
        // Module with `num`, `[num]`, and `{text: num}` shapes.
        let module = check(Module {
            types: vec![Type::Num, Type::Text, Type::List(0), Type::Map(1, 0)],
            shapes: vec![
                Shape {
                    slots: vec![0],
                    is: Is::Plain("num".into()),
                },
                Shape {
                    slots: vec![1],
                    is: Is::Plain("text".into()),
                },
                Shape {
                    slots: vec![2],
                    is: Is::List(0),
                },
                Shape {
                    slots: vec![3],
                    is: Is::Map(1, 0),
                },
            ],
            ..Module::default()
        })
        .unwrap();
        let shapes = Shapes::new(&module);

        // Lying `u32::MAX` lengths in shape table and value payloads must never panic or allocate.
        let max = u32::MAX.to_le_bytes();
        let mut table_cases: Vec<Vec<u8>> = vec![
            // Table length itself lies.
            max.to_vec(),
            // Plain name length lies.
            [&[0u8, 0][..], &max].concat(),
            // Record field count lies.
            [&[4u8][..], &1u32.to_le_bytes(), b"R", &max].concat(),
            // Enum case count lies.
            [&[5u8, 0][..], &1u32.to_le_bytes(), b"E", &max].concat(),
            // Enum case value count lies.
            [
                &[5u8, 0][..],
                &1u32.to_le_bytes(),
                b"E",
                &1u32.to_le_bytes(),
                &1u32.to_le_bytes(),
                b"A",
                &max,
            ]
            .concat(),
        ];
        for raw in table_cases.drain(..) {
            let mut first = Vec::new();
            put(&mut first, &raw);
            assert!(Reader::new(&shapes, 0, &first, true).is_none());
        }
        // Lying `u32::MAX` list length and map length in value bytes.
        let list_desc = shapes.describe(2);
        let mut bad_list = Vec::new();
        put(&mut bad_list, &list_desc);
        bad_list.extend(max);
        let entries: Entries = vec![(0, bad_list.into())];
        let reader = Reader::new(&shapes, 2, &entries[0].1, true).unwrap();
        assert!(reader.read(&entries, &Defaults::new()).is_none());

        let map_desc = shapes.describe(3);
        let mut bad_map = Vec::new();
        put(&mut bad_map, &map_desc);
        bad_map.extend(max);
        let entries: Entries = vec![(0, bad_map.into())];
        let reader = Reader::new(&shapes, 3, &entries[0].1, true).unwrap();
        assert!(reader.read(&entries, &Defaults::new()).is_none());

        // Non-finite numbers (`NaN`, `-NaN`, custom-payload NaN, `-0.0`, `±Inf`) round-trip bit-for-bit without panicking.
        let specials = [
            f64::NAN,
            -f64::NAN,
            f64::from_bits(0x7ff0_0000_0000_0001),
            -0.0_f64,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut encoded = Vec::new();
        put(&mut encoded, &list_desc);
        put_number(&mut encoded, specials.len());
        for n in specials {
            encoded.extend(n.to_bits().to_le_bytes());
        }
        // Every truncation prefix must fail cleanly.
        for cut in 0..encoded.len() {
            if let Some(reader) = Reader::new(&shapes, 2, &encoded[..cut], true) {
                let entries: Entries = vec![(0, encoded[..cut].into())];
                assert!(reader.read(&entries, &Defaults::new()).is_none());
            }
        }
        let entries: Entries = vec![(0, encoded.into())];
        let reader = Reader::new(&shapes, 2, &entries[0].1, true).unwrap();
        let fetched = reader.read(&entries, &Defaults::new()).unwrap();
        let [Value::List(items)] = &fetched.kept.values[..] else {
            panic!("expected list");
        };
        let got: Vec<u64> = items
            .iter()
            .map(|v| match v {
                Value::Num(n) => n.to_bits(),
                other => panic!("expected num, got {other:?}"),
            })
            .collect();
        let want: Vec<u64> = specials.iter().map(|n| n.to_bits()).collect();
        assert_eq!(got, want);
    }

    /// Values saved by a version 17 module live in `SAVE` v1 files with self-describing shapes,
    /// independent of `drip_code::FORMAT`, so a `FORMAT = 18` module reads them without loss.
    #[test]
    fn saved_values_from_v17_survive_update_to_format_18() {
        use crate::capabilities::EngineCaps;
        use crate::saved::pretend::Pretend;
        use crate::saved::{Changes, Saved, ToyVault, Value as SavedValue};
        use drip_code::{Func, Ins, Op, Place, decode, encode};

        // Exact v17 shape description for `Note { title: text, count: int }` (written with SAVE v1).
        let v17_module = check(Module {
            types: vec![Type::Text, Type::Int, Type::Record(0)],
            records: vec![Record {
                name: "Note".into(),
                fields: vec![0, 1],
            }],
            shapes: vec![
                Shape {
                    slots: vec![0],
                    is: Is::Plain("text".into()),
                },
                Shape {
                    slots: vec![1],
                    is: Is::Plain("int".into()),
                },
                Shape {
                    slots: vec![2],
                    is: Is::Record {
                        name: "Note".into(),
                        fields: vec![
                            Field {
                                name: "title".into(),
                                shape: 0,
                                default: None,
                            },
                            Field {
                                name: "count".into(),
                                shape: 1,
                                default: None,
                            },
                        ],
                    },
                },
            ],
            ..Module::default()
        })
        .unwrap();
        let v17_shapes = Shapes::new(&v17_module);
        let desc = v17_shapes.describe(2);

        let mut root = Vec::new();
        put(&mut root, &desc);
        put_number(&mut root, 1); // root record lives at entry 1

        let mut row = Vec::new();
        put(&mut row, b"hello");
        row.extend(7i64.to_le_bytes());

        let disk = Pretend::new(42);
        let mut saved = Saved::in_memory(&disk, ToyVault::default()).unwrap();
        let mut changes = Changes::new();
        for (part, bytes) in [(0u32, root), (1u32, row)] {
            let mut key = b"app.note\0".to_vec();
            key.extend_from_slice(&part.to_le_bytes());
            changes.insert(
                key.into(),
                Some(SavedValue {
                    bytes: bytes.into(),
                    place: Place::Files,
                    private: false,
                }),
            );
        }
        saved.write(changes, true).unwrap();
        saved.flush().unwrap();
        drop(saved);

        // Now load a `FORMAT = 18` module (round-tripped through bytes) that adds a field with a default.
        let v18_bytes = encode(&Module {
            types: vec![Type::Text, Type::Int, Type::Bool, Type::Record(0)],
            records: vec![Record {
                name: "Note".into(),
                fields: vec![0, 1, 2],
            }],
            shapes: vec![
                Shape {
                    slots: vec![0],
                    is: Is::Plain("text".into()),
                },
                Shape {
                    slots: vec![1],
                    is: Is::Plain("int".into()),
                },
                Shape {
                    slots: vec![2],
                    is: Is::Plain("bool".into()),
                },
                Shape {
                    slots: vec![3],
                    is: Is::Record {
                        name: "Note".into(),
                        fields: vec![
                            Field {
                                name: "title".into(),
                                shape: 0,
                                default: None,
                            },
                            Field {
                                name: "count".into(),
                                shape: 1,
                                default: None,
                            },
                            Field {
                                name: "pinned".into(),
                                shape: 2,
                                default: Some(0),
                            },
                        ],
                    },
                },
            ],
            funcs: vec![Func {
                inputs: 0,
                lent: vec![],
                results: vec![2],
                regs: vec![2],
                code: vec![
                    Ins {
                        op: Op::Bool,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 1,
                    },
                    Ins {
                        op: Op::Ret,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 0,
                    },
                ],
                pauses: false,
                sets: false,
                inside: false,
            }],
            ..Module::default()
        });
        assert_eq!(
            u32::from_le_bytes(v18_bytes[4..8].try_into().unwrap()),
            drip_code::FORMAT
        );
        let v18_module = check(decode(&v18_bytes).unwrap()).unwrap();
        assert!(EngineCaps::current().check_module(&v18_module).is_ok());

        let reopened = Saved::in_memory(&disk, ToyVault::default()).unwrap();
        let mut entries: Entries = reopened
            .under(b"app.note\0")
            .filter_map(|(k, v)| {
                let tail = k.strip_prefix(b"app.note\0")?;
                let part = u32::from_le_bytes(tail.try_into().ok()?);
                Some((part, v.clone()))
            })
            .collect();
        entries.sort_by_key(|(part, _)| *part);

        let v18_shapes = Shapes::new(&v18_module);
        let mut defaults = Defaults::new();
        defaults.insert(0, Some(vec![Value::Bool(true)]));
        let reader = Reader::new(&v18_shapes, 3, &entries[0].1, true).unwrap();
        let fetched = reader.read(&entries, &defaults).unwrap();
        assert_eq!(
            fetched.kept.rows,
            vec![vec![
                Value::Text("hello".into()),
                Value::Int(7),
                Value::Bool(true),
            ]]
        );
    }
}
