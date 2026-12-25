//! Shapes for the states that a random module saves.

use crate::Rng;
use drip_code::{Case, Field, Is, Part, Record, Shape, Type};

pub struct Shapes<'a> {
    rng: &'a mut Rng,
    types: &'a [Type],
    records: &'a [Record],
    pub all: Vec<Shape>,
    /// The shape of each record that has one, because records can hold themselves.
    known: Vec<Option<u16>>,
    /// The records with a function somewhere in them, which can't be saved.
    calls: Vec<bool>,
    /// How many records that nobody sees are around this place.
    hidden: usize,
    /// The number of the first function that gives a field its value.
    first: usize,
    /// What each of those functions gives.
    pub defaults: Vec<Vec<u16>>,
}

impl<'a> Shapes<'a> {
    pub fn new(rng: &'a mut Rng, types: &'a [Type], records: &'a [Record], first: usize) -> Self {
        let mut calls = vec![false; records.len()];
        let has = |calls: &[bool], mut t: u16| loop {
            t = match types[usize::from(t)] {
                Type::Func(_) => return true,
                Type::Record(record) => return calls[usize::from(record)],
                Type::List(inner) | Type::Map(_, inner) | Type::Opt(inner) => inner,
                _ => return false,
            }
        };
        // Records are in each other.
        for _ in 0..records.len() {
            for (at, record) in records.iter().enumerate() {
                calls[at] = record.fields.iter().any(|&t| has(&calls, t));
            }
        }
        Shapes {
            calls,
            rng,
            types,
            records,
            all: vec![],
            known: vec![None; records.len()],
            hidden: 0,
            first,
            defaults: vec![],
        }
    }

    fn ty(&self, t: u16) -> Type {
        self.types[usize::from(t)]
    }

    fn add(&mut self, slots: &[u16], is: Is) -> u16 {
        self.all.push(Shape {
            slots: slots.to_vec(),
            is,
        });
        self.all.len() as u16 - 1
    }

    /// The shape of a value with these slots. Nothing when no type of the language has them.
    pub fn of(&mut self, slots: &[u16]) -> Option<u16> {
        if let [one] = *slots {
            return self.one(one);
        }
        let (&first, rest) = slots.split_first()?;
        let is = match self.ty(first) {
            Type::Bool => {
                let nil = |t| {
                    !matches!(
                        t,
                        Type::Int
                            | Type::Num
                            | Type::Bool
                            | Type::Opt(_)
                            | Type::Scope(_)
                            | Type::Func(_)
                    )
                };
                if matches!(*rest, [one] if nil(self.ty(one))) {
                    return None;
                }
                Is::Maybe(self.of(rest)?)
            }
            Type::Int => self.cases(slots),
            _ => return None,
        };
        Some(self.add(slots, is))
    }

    fn one(&mut self, t: u16) -> Option<u16> {
        let is = match self.ty(t) {
            Type::Int if self.rng.percent(30) => self.cases(&[t]),
            Type::Int | Type::Num | Type::Bool | Type::Text => Is::Plain("plain".into()),
            Type::List(item) => Is::List(self.item(item)?),
            Type::Map(key, value) => Is::Map(self.one(key)?, self.item(value)?),
            Type::Opt(inner) => Is::Maybe(self.one(inner)?),
            Type::Record(record) if self.calls[usize::from(record)] => return None,
            Type::Record(record) => return Some(self.record(t, record.into())),
            Type::Scope(_) | Type::Func(_) => return None,
        };
        Some(self.add(&[t], is))
    }

    /// An item of a list or a map, whose record may be one that nobody sees.
    fn item(&mut self, t: u16) -> Option<u16> {
        if let Type::Record(record) = self.ty(t) {
            let fields = &self.records[usize::from(record)].fields;
            if fields.len() > 1 && self.hidden < 2 && self.rng.percent(40) {
                self.hidden += 1;
                let shape = self.of(fields);
                self.hidden -= 1;
                if shape.is_some() {
                    return shape;
                }
            }
        }
        self.one(t)
    }

    fn record(&mut self, t: u16, record: usize) -> u16 {
        if let Some(shape) = self.known[record] {
            return shape;
        }
        let shape = self.add(&[t], Is::Plain(String::new()));
        self.known[record] = Some(shape);
        let slots = &self.records[record].fields;
        let whole = slots.first().is_some_and(|&t| self.ty(t) == Type::Int);
        let is = if whole && self.rng.percent(40) {
            self.cases(slots)
        } else {
            let mut fields = vec![];
            let mut at = 0;
            while at < slots.len() {
                let (shape, len) = self.some(&slots[at..]).expect("it can be saved");
                let default = self.rng.percent(30).then(|| {
                    self.defaults.push(slots[at..at + len].to_vec());
                    (self.first + self.defaults.len() - 1) as u32
                });
                fields.push(Field {
                    name: format!("field {at}"),
                    shape,
                    default,
                });
                at += len;
            }
            let name = "record".into();
            Is::Record { name, fields }
        };
        self.all[usize::from(shape)].is = is;
        shape
    }

    /// The shape of the first of these slots, or of a few, and how many.
    fn some(&mut self, slots: &[u16]) -> Option<(u16, usize)> {
        let len = 1 + self.rng.below(slots.len());
        if len > 1
            && let Some(shape) = self.of(&slots[..len])
        {
            return Some((shape, len));
        }
        self.one(slots[0]).map(|shape| (shape, 1))
    }

    /// An `enum`, whose first slot is an Int.
    fn cases(&mut self, slots: &[u16]) -> Is {
        let text = slots.get(1).map(|&t| self.ty(t));
        let text = matches!(text, Some(Type::Opt(t)) if self.ty(t) == Type::Text);
        let error = text && self.rng.percent(60);
        let mut cases = vec![];
        for case in 0..self.rng.below(4) {
            let mut values = vec![];
            let mut at = 1 + usize::from(error);
            while at < slots.len() {
                let found = self.rng.percent(60).then(|| self.some(&slots[at..]));
                let (shape, len) = found.flatten().unzip();
                let len = len.unwrap_or(1);
                if let Some(shape) = shape {
                    let slots = (at..at + len).map(|at| at as u8).collect();
                    values.push(Part { shape, slots });
                }
                at += len;
            }
            if self.rng.percent(50) {
                values.reverse();
            }
            cases.push(Case {
                name: format!("case {case}"),
                values,
            });
        }
        let name = "enum".into();
        Is::Enum { name, error, cases }
    }
}
