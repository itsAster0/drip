//! Values that come from outside or go there.

use crate::Vm;
use crate::heap::{Heap, SOME_ZERO};
use crate::place;
use drip_code::border::{Kept, Row, Value};
use drip_code::fits;
use drip_code::{Bug, Type};
use std::collections::{HashMap, HashSet};

impl Vm {
    /// Makes values of these types, or gives nothing and has changed nothing when one doesn't fit. They may go over the limit, and
    /// then the next run cleans up.
    pub(crate) fn values(&mut self, from: Vec<Value>, types: &[u16]) -> Option<Vec<u64>> {
        let values = from;
        let rows = Vec::new();
        self.kept(&Kept { values, rows }, types)
    }

    /// The same for what the phone kept.
    pub(crate) fn kept(&mut self, from: &Kept, types: &[u16]) -> Option<Vec<u64>> {
        let mut found = Found {
            records: vec![None; from.rows.len()],
            next: Vec::new(),
        };
        if !self.all_fit(&from.values, types, 0, &mut found) {
            return None;
        }
        while let Some((at, record)) = found.next.pop() {
            let table = &self.heap.tables[usize::from(record)];
            let types = &self.heap.field_types[table.first..][..table.width];
            if !self.all_fit(&from.rows[at], types, 0, &mut found) {
                return None;
            }
        }
        // The task that gets a record didn't make it, so changes of it need notes.
        self.heap.epoch = 0;
        // Making one only fails when the phone has no memory at all.
        self.make_all(from, types, &found.records).ok()
    }

    fn make_all(
        &mut self,
        from: &Kept,
        types: &[u16],
        records: &[Option<u16>],
    ) -> Result<Vec<u64>, Bug> {
        // All are there before one gets its fields, because they can lead to each other. Zero is a value of every type.
        let mut rows = Vec::new();
        for (record, fields) in records.iter().zip(&from.rows) {
            rows.push(match record {
                Some(record) => {
                    let zeros = vec![0; fields.len()];
                    self.heap
                        .unlimited(|heap| heap.new_row((*record).into(), &zeros))?
                }
                None => 0,
            });
        }
        for ((record, fields), &row) in records.iter().zip(&from.rows).zip(&rows) {
            let Some(record) = record else {
                continue;
            };
            let first = self.heap.tables[usize::from(*record)].first;
            for (column, value) in (first..).zip(fields) {
                let value = self.make(value, self.heap.field_types[column], &rows)?;
                let value = self
                    .heap
                    .unlimited(|heap| heap.store_field(column, value))?;
                self.heap.columns[column][place(row)] = value;
            }
        }
        let values = from.values.iter().zip(types);
        let values = values.map(|(value, &ty)| self.make(value, ty, &rows));
        values.collect()
    }

    fn all_fit(&self, values: &[Value], types: &[u16], depth: usize, found: &mut Found) -> bool {
        let mut both = values.iter().zip(types);
        values.len() == types.len() && both.all(|(it, &ty)| self.fits(it, ty, depth, found))
    }

    /// Whether the value is one of this type, down to its last item. A kept record waits in `found` for its turn.
    fn fits(&self, value: &Value, ty: u16, depth: usize, found: &mut Found) -> bool {
        if depth > Value::DEEPEST {
            return false;
        }
        match (self.heap.types[usize::from(ty)], value) {
            (Type::Int, Value::Int(_))
            | (Type::Num, Value::Num(_))
            | (Type::Bool, Value::Bool(_))
            | (Type::Text, Value::Text(_))
            | (Type::Opt(_) | Type::Record(_) | Type::Func(_), Value::Nil) => true,
            (Type::Opt(inner), value) => self.fits(value, inner, depth, found),
            (Type::List(item), Value::List(items)) => {
                let mut items = items.iter();
                items.all(|value| self.fits(value, item, depth + 1, found))
            }
            (Type::Map(key, item), Value::Map(items)) => {
                let fit = |(k, v): &(Value, Value)| {
                    self.fits(k, key, depth + 1, found) && self.fits(v, item, depth + 1, found)
                };
                items.iter().all(fit) && no_key_twice(items)
            }
            (Type::Record(record), Value::Record(fields)) => {
                let table = &self.heap.tables[usize::from(record)];
                let types = &self.heap.field_types[table.first..][..table.width];
                self.all_fit(fields, types, depth + 1, found)
            }
            (Type::Record(record), Value::Kept(at)) => {
                let at = *at as usize;
                match found.records.get_mut(at) {
                    Some(Some(known)) => *known == record,
                    Some(new) => {
                        *new = Some(record);
                        found.next.push((at, record));
                        true
                    }
                    None => false,
                }
            }
            (Type::Scope(kind), Value::Scope(scope)) => {
                *scope == 0 || self.world.is_scope(*scope, kind)
            }
            _ => false,
        }
    }

    /// A value that `fits`. Nothing cleans up while this runs.
    fn make(&mut self, value: &Value, ty: u16, rows: &[u64]) -> Result<u64, Bug> {
        let kind = self.heap.types[usize::from(ty)];
        Ok(match (kind, value) {
            (Type::Opt(_) | Type::Record(_) | Type::Func(_), Value::Nil) => 0,
            (Type::Opt(inner), value) => match self.make(value, inner, rows)? {
                0 => SOME_ZERO,
                value => value,
            },
            (_, Value::Int(value)) => value.cast_unsigned(),
            (_, Value::Num(value)) => value.to_bits(),
            (_, Value::Bool(value)) => u64::from(*value),
            (_, Value::Scope(scope)) => *scope,
            (_, Value::Text(text)) => self.heap.unlimited(|heap| heap.text_from(text))?,
            (Type::List(item), Value::List(items)) => {
                let items = items.iter().map(|value| self.make(value, item, rows));
                let items = items.collect::<Result<Vec<_>, _>>()?;
                self.heap.unlimited(|heap| heap.list_from(ty, &items))?
            }
            (Type::Map(key, item), Value::Map(items)) => {
                let items = items
                    .iter()
                    .map(|(k, v)| Ok((self.make(k, key, rows)?, self.make(v, item, rows)?)));
                let items = items.collect::<Result<Vec<_>, _>>()?;
                self.heap.unlimited(|heap| heap.map_from(ty, &items))?
            }
            (Type::Record(record), Value::Record(fields)) => {
                let first = self.heap.tables[usize::from(record)].first;
                let types = self.heap.field_types[first..][..fields.len()].to_vec();
                let fields = fields.iter().zip(types);
                let fields = fields.map(|(value, ty)| self.make(value, ty, rows));
                let fields = fields.collect::<Result<Vec<_>, _>>()?;
                self.heap
                    .unlimited(|heap| heap.new_row(record.into(), &fields))?
            }
            (_, Value::Kept(at)) => rows[*at as usize],
            _ => unreachable!("the value fits"),
        })
    }

    /// Values as they are in the interpreter, where records stay.
    pub(crate) fn look(&self, values: impl Iterator<Item = (u64, u16)>) -> Option<Vec<Value>> {
        let look = |(value, ty)| {
            let fits = self
                .heap
                .measure(value, ty, Records::Stay, 0, &mut u64::MAX.clone());
            fits.ok()
                .map(|()| self.heap.value(value, ty, Records::Stay))
        };
        values.map(look).collect()
    }

    /// The same as the phone keeps them, with each record once. Nothing when too much is inside each other.
    pub(crate) fn keep(&self, values: impl Iterator<Item = (u64, u16)>) -> Option<Kept> {
        let mut found = Rows::default();
        let mut values = self.look(values)?;
        values.iter_mut().for_each(|value| found.number(value));
        let mut rows = Vec::new();
        while let Some(&row) = found.all.get(rows.len()) {
            let mut fields =
                self.look(self.heap.fields(fits!(row.record, u16), row.row as usize))?;
            fields.iter_mut().for_each(|value| found.number(value));
            rows.push(fields);
        }
        Some(Kept { values, rows })
    }
}

/// Records in the order in which something first led to them.
#[derive(Default)]
struct Rows {
    all: Vec<Row>,
    at: HashMap<Row, u32>,
}

impl Rows {
    /// Puts the place of each record where the record is.
    fn number(&mut self, value: &mut Value) {
        match value {
            Value::Row(row) => {
                let next = fits!(self.all.len(), u32);
                let at = *self.at.entry(*row).or_insert(next);
                if at == next {
                    self.all.push(*row);
                }
                *value = Value::Kept(at);
            }
            Value::List(items) => items.iter_mut().for_each(|item| self.number(item)),
            // A key is no record.
            Value::Map(items) => items.iter_mut().for_each(|(_, item)| self.number(item)),
            _ => {}
        }
    }
}

impl Heap {
    /// Whether a value can go outside: there everything is copied, also what is shared here. A record that leads to itself would never
    /// end, unless records only go out as a `Row`.
    pub(crate) fn measure(
        &self,
        value: u64,
        ty: u16,
        records: Records,
        depth: usize,
        left: &mut u64,
    ) -> Result<(), Bug> {
        if depth > Value::DEEPEST {
            return Err(Bug::Depth);
        }
        let at = || place(value);
        let mut take = |items: usize| {
            *left = left.checked_sub(items as u64).ok_or(Bug::Time)?;
            Ok(())
        };
        match self.types[usize::from(ty)] {
            Type::Int | Type::Num | Type::Bool | Type::Scope(_) | Type::Func(_) => {}
            Type::Text => take(self.texts[at()].len() / 8)?,
            Type::Opt(_) if value == 0 => {}
            Type::Opt(inner) => self.measure(some(value), inner, records, depth, left)?,
            Type::List(item) => {
                let items = &self.lists[at()].items;
                take(items.len())?;
                if items.is_empty() {
                    return Ok(());
                }
                if depth + 1 > Value::DEEPEST {
                    return Err(Bug::Depth);
                }
                match self.types[usize::from(item)] {
                    Type::Int | Type::Num | Type::Bool | Type::Scope(_) | Type::Func(_) => {}
                    Type::Text => {
                        let mut sum = 0u64;
                        for &v in items {
                            sum = sum.saturating_add((self.texts[place(v)].len() / 8) as u64);
                        }
                        *left = left.checked_sub(sum).ok_or(Bug::Time)?;
                    }
                    Type::Record(record) if records == Records::Copied => {
                        let table = &self.tables[usize::from(record)];
                        let flat = (0..table.width).all(|f| {
                            let mut fty = self.field_types[table.first + f];
                            loop {
                                match self.types[usize::from(fty)] {
                                    Type::Int
                                    | Type::Num
                                    | Type::Bool
                                    | Type::Text
                                    | Type::Scope(_)
                                    | Type::Func(_) => break true,
                                    Type::Opt(inner) => fty = inner,
                                    Type::List(_) | Type::Map(..) | Type::Record(_) => break false,
                                }
                            }
                        });
                        if flat {
                            let non_zero = items.iter().filter(|&&r| r != 0).count();
                            if non_zero == 0 {
                                return Ok(());
                            }
                            if table.width > 0 && depth + 2 > Value::DEEPEST {
                                take(1)?;
                                return Err(Bug::Depth);
                            }
                            take(non_zero)?;
                            let mut text_cost = 0u64;
                            for f in 0..table.width {
                                let mut fty = self.field_types[table.first + f];
                                let mut is_opt = false;
                                while let Type::Opt(inner) = self.types[usize::from(fty)] {
                                    is_opt = true;
                                    fty = inner;
                                }
                                if self.types[usize::from(fty)] == Type::Text {
                                    let col = &self.columns[table.first + f];
                                    for &r in items {
                                        if r != 0 {
                                            let v = col[place(r)];
                                            if v != 0 && (!is_opt || v != SOME_ZERO) {
                                                text_cost = text_cost.saturating_add(
                                                    (self.texts[place(v)].len() / 8) as u64,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            *left = left.checked_sub(text_cost).ok_or(Bug::Time)?;
                        } else {
                            for &value in items {
                                self.measure(value, item, records, depth + 1, left)?;
                            }
                        }
                    }
                    _ => {
                        for &value in items {
                            self.measure(value, item, records, depth + 1, left)?;
                        }
                    }
                }
            }
            Type::Map(key, item) => {
                let map = &self.maps[at()];
                take(map.keys.len())?;
                for (&k, &v) in map.keys.iter().zip(&map.values) {
                    self.measure(k, key, records, depth + 1, left)?;
                    self.measure(v, item, records, depth + 1, left)?;
                }
            }
            Type::Record(_) if value == 0 || records == Records::Stay => {}
            Type::Record(record) => {
                take(1)?;
                for (value, ty) in self.fields(record, at()) {
                    self.measure(value, ty, records, depth + 1, left)?;
                }
            }
        }
        Ok(())
    }

    /// The fields of a record, with their types.
    pub(crate) fn fields(&self, record: u16, row: usize) -> impl Iterator<Item = (u64, u16)> {
        let table = &self.tables[usize::from(record)];
        let columns = self.columns[table.first..][..table.width].iter();
        let types = &self.field_types[table.first..];
        columns
            .map(move |column| column[row])
            .zip(types.iter().copied())
    }

    /// A value that went through `measure`.
    pub(crate) fn value(&self, value: u64, ty: u16, records: Records) -> Value {
        let at = || place(value);
        match self.types[usize::from(ty)] {
            Type::Int => Value::Int(value.cast_signed()),
            Type::Num => Value::Num(f64::from_bits(value)),
            Type::Bool => Value::Bool(value != 0),
            Type::Scope(_) => Value::Scope(value),
            Type::Text => Value::Text(self.str(value).into()),
            Type::Opt(_) if value == 0 => Value::Nil,
            Type::Opt(inner) => self.value(some(value), inner, records),
            Type::List(item) => {
                let items = self.lists[at()].items.iter();
                Value::List(items.map(|&it| self.value(it, item, records)).collect())
            }
            Type::Map(key, item) => {
                let map = &self.maps[at()];
                let items = map.keys.iter().zip(&map.values);
                let items = items.map(|(&k, &v)| {
                    let key = self.value(k, key, records);
                    (key, self.value(v, item, records))
                });
                Value::Map(items.collect())
            }
            Type::Record(_) | Type::Func(_) if value == 0 => Value::Nil,
            // Outside it only counts that there is one.
            Type::Func(_) => Value::Record(Vec::new()),
            Type::Record(record) if records == Records::Stay => Value::Row(Row {
                record: record.into(),
                row: fits!(value, u32),
            }),
            Type::Record(record) => {
                let fields = self.fields(record, at());
                Value::Record(fields.map(|(it, ty)| self.value(it, ty, records)).collect())
            }
        }
    }
}

/// What becomes of a record in a value that goes outside.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Records {
    /// All its fields go along.
    Copied,
    /// It's a `Value::Row`.
    Stay,
}

/// What `fits` finds out about the rows in a `Kept`.
struct Found {
    /// Which record each has to be, once something led to it.
    records: Vec<Option<u16>>,
    /// Those whose fields aren't compared yet.
    next: Vec<(usize, u16)>,
}

fn some(value: u64) -> u64 {
    if value == SOME_ZERO { 0 } else { value }
}

fn no_key_twice(items: &[(Value, Value)]) -> bool {
    let (mut numbers, mut texts) = (HashSet::new(), HashSet::new());
    items.iter().all(|(key, _)| match key {
        Value::Int(key) => numbers.insert(*key),
        Value::Bool(key) => numbers.insert((*key).into()),
        Value::Text(key) => texts.insert(&**key),
        _ => false,
    })
}
