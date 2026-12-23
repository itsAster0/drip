//! Shows a value that a module gave the way it is written in Drip.

use crate::build::Built;
use crate::lower::types::Says;
use crate::typed::*;

/// What the interpreter wrote, as `docs/module.md` says.
#[derive(Clone)]
enum Raw {
    /// A number, `true`, `false` or `nil`.
    Word(String),
    Text(String),
    List(Vec<Raw>),
    Map(Vec<(Raw, Raw)>),
    Record(Vec<Raw>),
    /// It is too deep inside of other records.
    Deep,
}

impl Raw {
    fn is(&self, word: &str) -> bool {
        matches!(self, Raw::Word(own) if own == word)
    }

    fn number(&self) -> i64 {
        match self {
            Raw::Word(word) => word.parse().unwrap_or(0),
            _ => 0,
        }
    }
}

struct Read<'t> {
    text: &'t [u8],
    at: usize,
}

impl Read<'_> {
    fn take(&mut self, sign: u8) -> bool {
        let there = self.text.get(self.at) == Some(&sign);
        self.at += usize::from(there);
        there
    }

    fn until(&mut self, ends: &[u8]) -> String {
        let start = self.at;
        while self.text.get(self.at).is_some_and(|c| !ends.contains(c)) {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.text[start..self.at]).into_owned()
    }

    fn value(&mut self) -> Raw {
        if self.take(b'"') {
            let digits = self.until(b"\"");
            self.at += 1;
            let bytes: Vec<u8> = (0..digits.len() / 2)
                .filter_map(|at| u8::from_str_radix(&digits[2 * at..2 * at + 2], 16).ok())
                .collect();
            return Raw::Text(String::from_utf8_lossy(&bytes).into_owned());
        }
        if self.take(b'[') {
            return Raw::List(self.values(b']'));
        }
        if self.take(b'{') {
            let mut all = vec![];
            while !self.take(b'}') && self.at < self.text.len() {
                let key = self.value();
                self.take(b':');
                all.push((key, self.value()));
                self.take(b' ');
            }
            return Raw::Map(all);
        }
        if self.text[self.at..].starts_with(b"(..)") {
            self.at += 4;
            return Raw::Deep;
        }
        if self.take(b'(') {
            return Raw::Record(self.values(b')'));
        }
        Raw::Word(self.until(b" )]}:"))
    }

    fn values(&mut self, end: u8) -> Vec<Raw> {
        let mut all = vec![];
        while !self.take(end) && self.at < self.text.len() {
            all.push(self.value());
            self.take(b' ');
        }
        all
    }
}

fn read(text: &str) -> Raw {
    let text = text.as_bytes();
    Read { text, at: 0 }.value()
}

/// The two sides of a failed `check`, or why else a test failed.
pub enum Why {
    /// Only that it was false.
    False,
    Sides(String, String),
    /// It ended with an error, and this is its message.
    Error(String),
}

impl Built<'_> {
    /// Shows what the function of this declaration gave: each of its results, as the interpreter wrote it. An `Err` has the message
    /// of an error.
    pub fn show(&mut self, decl: Id, results: &[String]) -> Result<String, String> {
        let app = self.app;
        let DeclKind::Fn(function) = &app.decls[decl].kind else {
            return Ok(String::new());
        };
        let mut slots = vec![];
        let mut results = results.iter().map(|text| read(text));
        let stored = self.made.types.stored(&function.result);
        for part in self.made.types.parts(&stored) {
            if part.record.is_none() {
                slots.extend(results.by_ref().take(part.slots.len()));
            } else if let Some(Raw::Record(fields)) = results.next() {
                slots.extend(fields);
            }
        }
        let Type::OrError(of, kind) = &function.result else {
            return Ok(self.value(&slots, &function.result));
        };
        let errors = self.count(&Type::named(*kind, &[]));
        let (error, value) = slots[1..].split_at(errors);
        if slots[0].is("true") {
            return Err(self.message(error, *kind));
        }
        Ok(self.value(value, of))
    }

    /// Which check of a test failed, from what the test gave. Nothing when it passed.
    pub fn failed(&mut self, decl: Id, results: &[String]) -> Option<(crate::Spot, Why)> {
        let Raw::Record(fields) = read(results.first()?) else {
            return None;
        };
        let report = self.made.reports.get(&decl)?;
        let check = &report.checks[usize::try_from(fields[0].number()).ok()?];
        let place = check.place;
        let why = match &check.kind {
            crate::lower::CheckKind::False => Why::False,
            crate::lower::CheckKind::Error(at) => match &fields[usize::from(*at)] {
                Raw::Text(text) => Why::Error(text.clone()),
                _ => Why::Error(String::new()),
            },
            crate::lower::CheckKind::Sides(sides) => {
                let sides = sides.clone();
                let [left, right] = sides.map(|(ty, places)| {
                    let slots: Vec<Raw> = places
                        .iter()
                        .map(|&at| fields[usize::from(at)].clone())
                        .collect();
                    self.value(&slots, &ty)
                });
                Why::Sides(left, right)
            }
        };
        Some((place, why))
    }

    /// How many slots a type takes.
    fn count(&mut self, ty: &Type) -> usize {
        let ty = self.made.types.stored(ty);
        self.made.types.slots(&ty).len()
    }

    /// Apart from each other again, when several slots went into one record.
    fn slots_of(&mut self, raw: &Raw, ty: &Type) -> Vec<Raw> {
        let ty = self.made.types.stored(ty);
        match (self.made.types.slots(&ty).len(), raw) {
            (0, _) => vec![],
            (1, raw) => vec![raw.clone()],
            (_, Raw::Record(fields)) => fields.clone(),
            (count, _) => vec![Raw::Deep; count],
        }
    }

    fn message(&mut self, slots: &[Raw], kind: Id) -> String {
        let app = self.app;
        let (slots, cases) = self.enum_slots(slots, kind, &[].into());
        if let Some(Raw::Text(text)) = slots.get(1) {
            return text.clone();
        }
        let DeclKind::Enum { cases: names, .. } = &app.decls[kind].kind else {
            return String::new();
        };
        let which = slots.first().map_or(0, Raw::number) as usize;
        let inside = |at: usize| -> Vec<Raw> {
            let places = &cases.values[which][at].1;
            places
                .iter()
                .map(|&at| slots[usize::from(at)].clone())
                .collect()
        };
        match names.get(which).and_then(|case| self.made.types.says(case)) {
            Some(Says::Text(text)) => text.to_string(),
            Some(Says::Value(at)) => match &inside(at)[..] {
                [Raw::Text(text)] => text.clone(),
                _ => String::new(),
            },
            Some(Says::Error(at)) => self.message(&inside(at), self.made.types.error),
            None => String::new(),
        }
    }

    fn enum_slots(
        &mut self,
        slots: &[Raw],
        id: Id,
        of: &std::rc::Rc<[Type]>,
    ) -> (Vec<Raw>, std::rc::Rc<crate::lower::types::Cases>) {
        let of = of.iter().map(|ty| self.made.types.stored(ty)).collect();
        let cases = self.made.types.cases(id, &of);
        let slots = match (cases.record, slots) {
            (Some(_), [Raw::Record(fields)]) => fields.clone(),
            (Some(_), _) => vec![],
            (None, slots) => slots.to_vec(),
        };
        (slots, cases)
    }

    /// `ty` still says what is private and which types are new.
    fn value(&mut self, slots: &[Raw], ty: &Type) -> String {
        let app = self.app;
        let item = |built: &mut Self, raw: &Raw, ty: &Type| {
            let slots = built.slots_of(raw, ty);
            built.value(&slots, ty)
        };
        match (ty, slots) {
            (Type::Private(_), _) => "private".into(),
            (_, [Raw::Deep, ..]) => "..".into(),
            (Type::Nil, _) => "nil".into(),
            (Type::Maybe(of), slots) => {
                let stored = self.made.types.stored(ty);
                let flag = self.made.types.slots(&stored).len() > self.count(of);
                match (slots, flag) {
                    ([first, rest @ ..], true) if first.is("true") => self.value(rest, of),
                    (_, true) => "nil".into(),
                    ([one], false) if one.is("nil") => "nil".into(),
                    (slots, false) => self.value(slots, of),
                }
            }
            (Type::Num, [Raw::Word(word)]) => {
                let bits = word.strip_prefix("0x");
                let bits = bits.and_then(|digits| u64::from_str_radix(digits, 16).ok());
                bits.map_or(f64::NAN, f64::from_bits).to_string()
            }
            (Type::Duration, [value]) => duration(value.number()),
            (Type::Time, [value]) => format!("a time ({})", value.number()),
            (Type::Date, [value]) => format!("a date ({})", value.number()),
            (Type::Text, [Raw::Text(text)]) => format!("{text:?}"),
            (Type::Fn(..), _) => "a function".into(),
            (Type::List(of), [Raw::List(items)]) => {
                let items: Vec<String> = items.iter().map(|raw| item(self, raw, of)).collect();
                format!("[{}]", items.join(", "))
            }
            (Type::Map(key, of), [Raw::Map(entries)]) => {
                if entries.is_empty() {
                    return "[:]".into();
                }
                let entries: Vec<String> = entries
                    .iter()
                    .map(|(name, value)| {
                        // Only the case of a plain `enum` is in there.
                        let name = self.value(std::slice::from_ref(name), key);
                        format!("{name}: {}", item(self, value, of))
                    })
                    .collect();
                format!("[{}]", entries.join(", "))
            }
            (Type::Named(id, of), slots) => match &app.decls[*id].kind {
                DeclKind::New(inside) => {
                    format!("{}({})", app.decls[*id].name, self.value(slots, inside))
                }
                DeclKind::Record { fields, .. } => {
                    let [Raw::Record(values)] = slots else {
                        return "..".into();
                    };
                    let stored = of.iter().map(|ty| self.made.types.stored(ty)).collect();
                    let row = self.made.types.row(*id, &stored);
                    let shown: Vec<String> = fields
                        .iter()
                        .zip(&row.fields)
                        .map(|(field, (_, places))| {
                            let slots: Vec<Raw> = places
                                .iter()
                                .filter_map(|&at| values.get(usize::from(at)).cloned())
                                .collect();
                            let value = self.value(&slots, &field.ty.fill(*id, of));
                            format!("{}: {value}", field.name)
                        })
                        .collect();
                    format!("{} {{ {} }}", app.decls[*id].name, shown.join(", "))
                }
                DeclKind::Enum { cases: names, .. } => {
                    let (slots, cases) = self.enum_slots(slots, *id, of);
                    let which = slots.first().map_or(0, Raw::number) as usize;
                    let Some(case) = names.get(which) else {
                        return "..".into();
                    };
                    let values: Vec<String> = case
                        .values
                        .iter()
                        .zip(&cases.values[which])
                        .map(|((_, ty), (_, places))| {
                            let slots: Vec<Raw> = places
                                .iter()
                                .filter_map(|&at| slots.get(usize::from(at)).cloned())
                                .collect();
                            self.value(&slots, &ty.fill(*id, of))
                        })
                        .collect();
                    match &values[..] {
                        [] => format!(".{}", case.name),
                        values => format!(".{}({})", case.name, values.join(", ")),
                    }
                }
                _ => "..".into(),
            },
            (_, [Raw::Word(word)]) => word.clone(),
            _ => "..".into(),
        }
    }
}

/// `1h` `90s` `300ms`: with the largest unit that leaves nothing over.
fn duration(value: i64) -> String {
    let units = [
        (86_400_000, "d"),
        (3_600_000, "h"),
        (60_000, "m"),
        (1000, "s"),
        (1, "ms"),
    ];
    for (size, unit) in units {
        if value != 0 && value % size == 0 {
            return format!("{}{unit}", value / size);
        }
    }
    "0ms".into()
}
