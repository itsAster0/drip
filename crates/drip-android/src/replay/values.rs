//! Values in a recording: as text, by their types, and without what is private.

use drip_code::border::Value;
use drip_code::needs::hidden;
use drip_code::{Checked, Type};
use std::collections::HashMap;
use std::fmt::Write;

/// The types of what is in a module, and which values of it are private.
type Slots = (Vec<u16>, Vec<bool>);

pub struct Kinds {
    pub types: Vec<Type>,
    pub records: Vec<Slots>,
    /// The fields of each record that has something private, by its name.
    pub fields: HashMap<String, Vec<u16>>,
    /// The results of each effect, by its whole name.
    pub effects: HashMap<String, Slots>,
    /// What each event of a plugin brings that an `on` waits for.
    pub events: HashMap<String, Slots>,
    pub states: HashMap<String, Slots>,
    /// What a native view gives a function of the app, by the start that calls it.
    pub calls: HashMap<String, Vec<u16>>,
}

impl Kinds {
    pub fn new(module: &Checked) -> Self {
        let hides = |name: &str| hidden(name).unwrap_or_default();
        let records = module.records.iter();
        let marked = records.clone().filter(|it| hidden(&it.name).is_some());
        let effects = module.effects.iter();
        let states = module.states.iter().map(|it| {
            let types = module.funcs[it.first as usize].results.clone();
            (it.name.clone(), (types, hides(&it.means)))
        });
        let mut events = HashMap::new();
        let mut calls = HashMap::new();
        for start in &module.starts {
            let func = &module.funcs[start.func as usize];
            // Such as `call fn(text)`. The function itself comes first.
            if start.name.starts_with("call ") {
                let types = func.regs[1..usize::from(func.inputs)].to_vec();
                calls.insert(start.name.clone(), types);
            }
            // Such as `main.on 1 camera.Camera.code(text)`.
            let mut words = start.name.splitn(3, ' ');
            if words.next().is_some_and(|first| first.ends_with(".on"))
                && let Some((event, inputs)) = words.nth(1).and_then(|it| it.split_once('('))
            {
                let types = func.regs[usize::from(func.inside)..usize::from(func.inputs)].to_vec();
                let hides = vec![inputs.contains("private "); types.len()];
                events.insert(event.to_string(), (types, hides));
            }
        }
        Kinds {
            types: module.types.clone(),
            fields: marked
                .map(|it| (it.name.clone(), it.fields.clone()))
                .collect(),
            records: records
                .map(|it| (it.fields.clone(), hides(&it.name)))
                .collect(),
            effects: effects
                .map(|it| (it.name.clone(), (it.results.clone(), hides(&it.name))))
                .collect(),
            events,
            states: states.collect(),
            calls,
        }
    }

    /// What a function of the app takes that a native view or an `on` in a view calls.
    pub fn call(&self, start: &str, marks: &str) -> Option<Slots> {
        let types = self.calls.get(start)?;
        Some((types.clone(), hidden(marks).unwrap_or_default()))
    }

    /// What an event of a plugin brings, by an `on` of a file or one in a view that is there. Several values are one record in a view.
    /// `hearer` gives the start of such a one, and its marks.
    pub fn event<'a>(
        &self,
        event: &str,
        count: usize,
        hearer: impl FnOnce() -> Option<(&'a str, &'a str)>,
    ) -> Option<Slots> {
        if let Some(own) = self.events.get(event) {
            return Some(own.clone());
        }
        let (types, hides) = {
            let (start, marks) = hearer()?;
            self.call(start, marks)?
        };
        match (count, &types[..]) {
            (0 | 1, _) => Some((types, hides)),
            (_, &[one]) if let Type::Record(record) = self.inside(one) => {
                let (types, own) = self.records[usize::from(record)].clone();
                let all = vec![true; types.len()];
                Some((types, if hides.contains(&true) { all } else { own }))
            }
            _ => None,
        }
    }

    /// The type of what is there, when it can be nothing.
    pub fn inside(&self, ty: u16) -> Type {
        match self.types[usize::from(ty)] {
            Type::Opt(of) => self.types[usize::from(of)],
            ty => ty,
        }
    }
}

/// The records of a `saved`. They are written after the values that lead to them, because one can lead to itself.
pub struct Rows<'a> {
    all: &'a [Vec<Value>],
    /// Which record each one is. One that only something hidden leads to has none.
    of: Vec<Option<u16>>,
    left: Vec<usize>,
}

impl<'a> Rows<'a> {
    pub fn new(all: &'a [Vec<Value>]) -> Self {
        Rows {
            all,
            of: vec![None; all.len()],
            left: vec![],
        }
    }

    /// ` | (..)` for each, in their order.
    pub fn put(mut self, out: &mut String, kinds: &Kinds) {
        let mut written = vec![String::from("()"); self.all.len()];
        while let Some(at) = self.left.pop() {
            let record = self.of[at].expect("something led to it");
            let mut own = String::new();
            put_fields(&mut own, kinds, record, &self.all[at], &mut self);
            written[at] = own;
        }
        for own in written {
            _ = write!(out, " | {own}");
        }
    }
}

fn put_fields(out: &mut String, kinds: &Kinds, record: u16, fields: &[Value], rows: &mut Rows) {
    let (types, hides) = &kinds.records[usize::from(record)];
    out.push('(');
    for (at, (&ty, value)) in types.iter().zip(fields).enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        let hides = hides.get(at).copied().unwrap_or(false);
        put(out, kinds, ty, value, hides, rows);
    }
    out.push(')');
}

/// Whether there is a value is no secret, but what it is.
pub fn put(out: &mut String, kinds: &Kinds, ty: u16, value: &Value, hides: bool, rows: &mut Rows) {
    let written = match (kinds.inside(ty), value) {
        (_, Value::Nil) => write!(out, "nil"),
        _ if hides => write!(out, "hidden"),
        (Type::Int, Value::Int(value)) => write!(out, "{value}"),
        (Type::Num, Value::Num(value)) => write!(out, "{value:?}"),
        (Type::Bool, Value::Bool(value)) => write!(out, "{value}"),
        (Type::Text, Value::Text(text)) => write!(out, "{}", quoted(text)),
        (Type::List(of), Value::List(items)) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                out.push_str(if at > 0 { ", " } else { "" });
                put(out, kinds, of, item, false, rows);
            }
            write!(out, "]")
        }
        (Type::Map(key, of), Value::Map(entries)) => {
            out.push('[');
            for (at, (name, value)) in entries.iter().enumerate() {
                out.push_str(if at > 0 { ", " } else { "" });
                put(out, kinds, key, name, false, rows);
                out.push_str(": ");
                put(out, kinds, of, value, false, rows);
            }
            write!(out, "]")
        }
        (Type::Record(record), Value::Record(fields)) => {
            put_fields(out, kinds, record, fields, rows);
            Ok(())
        }
        (Type::Record(record), Value::Kept(at)) => {
            let at = *at as usize;
            if let Some(of @ None) = rows.of.get_mut(at) {
                *of = Some(record);
                rows.left.push(at);
            }
            write!(out, "@{at}")
        }
        // A plugin gave something else than it promised, or there is nothing outside that this could be.
        _ => write!(out, "hidden"),
    };
    written.expect("a text takes everything");
}

/// In one line.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for letter in text.chars() {
        match letter {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            letter if letter.is_control() => {
                _ = write!(out, "\\u{{{:x}}}", u32::from(letter));
            }
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}
