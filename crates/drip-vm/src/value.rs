//! Values that come from outside or go there.

use crate::Vm;
use crate::heap::SOME_ZERO;
use drip_code::border::Value;
use drip_code::{Bug, Type};
use std::collections::HashSet;

impl Vm {
    /// Makes values of these types, or gives nothing and has changed nothing when one doesn't fit. They may go over the limit, and
    /// then the next run cleans up.
    pub(crate) fn values(&mut self, from: &[Value], types: &[u16]) -> Option<Vec<u64>> {
        let fits = |(value, &ty)| self.fits(value, ty, 0);
        if from.len() != types.len() || !from.iter().zip(types).all(fits) {
            return None;
        }
        // The task that gets a record didn't make it, so changes of it need notes.
        self.heap.epoch = 0;
        let values = from
            .iter()
            .zip(types)
            .map(|(value, &ty)| self.make(value, ty));
        // Making one only fails when the phone has no memory at all.
        values.collect::<Result<_, Bug>>().ok()
    }

    /// Whether the value is one of this type, down to its last item.
    fn fits(&self, value: &Value, ty: u16, depth: usize) -> bool {
        if depth > Value::DEEPEST {
            return false;
        }
        match (self.heap.types[usize::from(ty)], value) {
            (Type::Int, Value::Int(_))
            | (Type::Num, Value::Num(_))
            | (Type::Bool, Value::Bool(_))
            | (Type::Text, Value::Text(_))
            | (Type::Opt(_) | Type::Record(_), Value::Nil) => true,
            (Type::Opt(inner), value) => self.fits(value, inner, depth),
            (Type::List(item), Value::List(items)) => {
                items.iter().all(|value| self.fits(value, item, depth + 1))
            }
            (Type::Map(key, item), Value::Map(items)) => {
                let fit = |(k, v): &(Value, Value)| {
                    self.fits(k, key, depth + 1) && self.fits(v, item, depth + 1)
                };
                items.iter().all(fit) && no_key_twice(items)
            }
            (Type::Record(record), Value::Record(fields)) => {
                let table = &self.heap.tables[usize::from(record)];
                let types = &self.heap.field_types[table.first..][..table.width];
                let mut both = fields.iter().zip(types);
                fields.len() == types.len() && both.all(|(it, &ty)| self.fits(it, ty, depth + 1))
            }
            (Type::Scope(kind), Value::Scope(scope)) => {
                *scope == 0 || self.world.is_scope(*scope, kind)
            }
            _ => false,
        }
    }

    /// A value that `fits`. Nothing cleans up while this runs.
    fn make(&mut self, value: &Value, ty: u16) -> Result<u64, Bug> {
        let kind = self.heap.types[usize::from(ty)];
        Ok(match (kind, value) {
            (Type::Opt(_) | Type::Record(_), Value::Nil) => 0,
            (Type::Opt(inner), value) => match self.make(value, inner)? {
                0 => SOME_ZERO,
                value => value,
            },
            (_, Value::Int(value)) => value.cast_unsigned(),
            (_, Value::Num(value)) => value.to_bits(),
            (_, Value::Bool(value)) => u64::from(*value),
            (_, Value::Scope(scope)) => *scope,
            (_, Value::Text(text)) => self.heap.unlimited(|heap| heap.text_from(text))?,
            (Type::List(item), Value::List(items)) => {
                let items = items.iter().map(|value| self.make(value, item));
                let items = items.collect::<Result<Vec<_>, _>>()?;
                self.heap.unlimited(|heap| heap.list_from(ty, &items))?
            }
            (Type::Map(key, item), Value::Map(items)) => {
                let items = items
                    .iter()
                    .map(|(k, v)| Ok((self.make(k, key)?, self.make(v, item)?)));
                let items = items.collect::<Result<Vec<_>, _>>()?;
                self.heap.unlimited(|heap| heap.map_from(ty, &items))?
            }
            (Type::Record(record), Value::Record(fields)) => {
                let first = self.heap.tables[usize::from(record)].first;
                let types = self.heap.field_types[first..][..fields.len()].to_vec();
                let fields = fields.iter().zip(types);
                let fields = fields.map(|(value, ty)| self.make(value, ty));
                let fields = fields.collect::<Result<Vec<_>, _>>()?;
                self.heap
                    .unlimited(|heap| heap.new_row(record.into(), &fields))?
            }
            _ => unreachable!("the value fits"),
        })
    }

    /// Whether a value can go outside: there everything is copied, also what is shared here. A record that leads to itself would never end.
    pub(crate) fn measure(
        &self,
        value: u64,
        ty: u16,
        depth: usize,
        left: &mut u64,
    ) -> Result<(), Bug> {
        if depth > Value::DEEPEST {
            return Err(Bug::Depth);
        }
        let at = value as usize;
        let mut take = |items: usize| {
            *left = left.checked_sub(items as u64).ok_or(Bug::Time)?;
            Ok(())
        };
        match self.heap.types[usize::from(ty)] {
            Type::Int | Type::Num | Type::Bool | Type::Scope(_) => {}
            Type::Text => take(self.heap.texts[at].len() / 8)?,
            Type::Opt(_) | Type::Record(_) if value == 0 => {}
            Type::Opt(inner) => self.measure(some(value), inner, depth, left)?,
            Type::List(item) => {
                let items = &self.heap.lists[at].items;
                take(items.len())?;
                for &value in items {
                    self.measure(value, item, depth + 1, left)?;
                }
            }
            Type::Map(key, item) => {
                let map = &self.heap.maps[at];
                take(map.keys.len())?;
                for (&k, &v) in map.keys.iter().zip(&map.values) {
                    self.measure(k, key, depth + 1, left)?;
                    self.measure(v, item, depth + 1, left)?;
                }
            }
            Type::Record(record) => {
                take(1)?;
                for (value, ty) in self.fields(record, at) {
                    self.measure(value, ty, depth + 1, left)?;
                }
            }
        }
        Ok(())
    }

    /// The fields of a record, with their types.
    pub(crate) fn fields(&self, record: u16, row: usize) -> impl Iterator<Item = (u64, u16)> {
        let table = &self.heap.tables[usize::from(record)];
        let columns = self.heap.columns[table.first..][..table.width].iter();
        let types = &self.heap.field_types[table.first..];
        columns
            .map(move |column| column[row])
            .zip(types.iter().copied())
    }

    /// A value that went through `measure`.
    pub(crate) fn value(&self, value: u64, ty: u16) -> Value {
        let at = value as usize;
        match self.heap.types[usize::from(ty)] {
            Type::Int => Value::Int(value.cast_signed()),
            Type::Num => Value::Num(f64::from_bits(value)),
            Type::Bool => Value::Bool(value != 0),
            Type::Scope(_) => Value::Scope(value),
            Type::Text => Value::Text(self.heap.str(value).into()),
            Type::Opt(_) | Type::Record(_) if value == 0 => Value::Nil,
            Type::Opt(inner) => self.value(some(value), inner),
            Type::List(item) => {
                let items = self.heap.lists[at].items.iter();
                Value::List(items.map(|&value| self.value(value, item)).collect())
            }
            Type::Map(key, item) => {
                let map = &self.heap.maps[at];
                let items = map.keys.iter().zip(&map.values);
                let items = items.map(|(&k, &v)| (self.value(k, key), self.value(v, item)));
                Value::Map(items.collect())
            }
            Type::Record(record) => {
                let fields = self.fields(record, at);
                Value::Record(fields.map(|(value, ty)| self.value(value, ty)).collect())
            }
        }
    }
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
