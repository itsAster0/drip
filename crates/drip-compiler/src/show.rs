//! Shows a value that a module gave the way it is written in Drip.

use crate::build::Built;
use crate::ir::Place as Spot;
use crate::lower::types::Says;
use crate::lower::{CheckKind, Of};
use crate::typed::*;
use drip_code::border::Value;

fn number(value: &Value) -> i64 {
    match value {
        Value::Int(value) => *value,
        _ => 0,
    }
}

/// Why a test failed.
pub enum Why {
    /// One of these had to be right. Without `||` there is only one.
    Check(Vec<Half>),
    /// It ended with an error, and this is its message.
    Error(String),
}

/// A part of a failed `check`, such as one side of an `&&`.
pub struct Half {
    pub place: Spot,
    pub was: bool,
    pub looked: Looked,
}

/// What it looked at.
pub enum Looked {
    Nothing,
    /// The two sides of a comparison.
    Sides(String, String),
    /// `shows(..)` with this text.
    Screen(String),
}

/// Whom a value is for.
#[derive(Clone, Copy, PartialEq)]
enum For {
    /// Somebody reads it, so nothing private is in it.
    Shown,
    /// It has to be right in a script.
    Source,
}
use For::{Shown, Source};

/// In place of what nobody can write. No text has it, because `quoted` writes it in another way.
const NO_SOURCE: char = '\0';

impl Built<'_> {
    /// Shows what the function of this declaration gave: each of its results. An `Err` has the message
    /// of an error.
    pub fn show(&mut self, decl: Id, results: &[Value]) -> Result<String, String> {
        let app = self.app;
        let DeclKind::Fn(function) = &app.decls[decl].kind else {
            return Ok(String::new());
        };
        let slots = self.apart(&function.result, results);
        let Type::OrError(of, kind) = &function.result else {
            return Ok(self.value(&slots, &function.result, Shown));
        };
        let errors = self.count(&Type::named(*kind, &[]));
        let (error, value) = slots[1..].split_at(errors);
        if slots[0] == Value::Bool(true) {
            return Err(self.message(error, *kind));
        }
        Ok(self.value(value, of, Shown))
    }

    /// The slots of what a function gave. Many of them go as records.
    fn apart(&mut self, ty: &Type, results: &[Value]) -> Vec<Value> {
        let mut slots = vec![];
        let mut results = results.iter().cloned();
        let stored = self.made.types.stored(ty);
        for part in self.made.types.parts(&stored) {
            if part.record.is_none() {
                slots.extend(results.by_ref().take(part.slots.len()));
            } else if let Some(Value::Record(fields)) = results.next() {
                slots.extend(fields);
            }
        }
        slots
    }

    /// What goes into `answer(..)` of a test, so that this part of an effect gives these results. Nothing for what no test can write.
    pub fn answer(&mut self, effect: Id, part: usize, results: &[Value]) -> Option<String> {
        let app = self.app;
        let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
            return None;
        };
        let EffectKind::Call { result, .. } = &calls[part].kind else {
            return None;
        };
        let slots = self.apart(result, results);
        let text = match result {
            Type::OrError(of, kind) => {
                let kind = Type::named(*kind, &[]);
                let (failed, rest) = slots.split_first()?;
                let (error, value) = rest.split_at_checked(self.count(&kind))?;
                match failed {
                    Value::Bool(true) => format!("fail({})", self.value(error, &kind, Source)),
                    _ => self.value(value, of, Source),
                }
            }
            ty => self.value(&slots, ty, Source),
        };
        Some(text).filter(|it| !it.contains(NO_SOURCE))
    }

    /// What goes into `happen(..)` of a test after the event, so that these values come with it. It's empty for an event without any.
    pub fn event(&mut self, effect: Id, part: usize, inputs: &[Value]) -> Option<String> {
        let app = self.app;
        let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
            return None;
        };
        let EffectKind::Event(ty) = &calls[part].kind else {
            return None;
        };
        if *ty == Type::Nil {
            return Some(String::new());
        }
        let slots = self.apart(ty, inputs);
        let text = self.value(&slots, ty, Source);
        Some(text).filter(|it| !it.contains(NO_SOURCE))
    }

    /// What the phone had kept for the state with this path, for somebody who reads it.
    pub fn kept(&mut self, path: &str, values: &[Value]) -> Option<String> {
        let app = self.app;
        let id = (0..app.decls.len()).find(|&id| app.path(id) == path)?;
        let ty = match &app.decls[id].kind {
            DeclKind::State { value, .. } => &value.ty,
            DeclKind::Source { ty, .. } => ty,
            _ => return None,
        };
        let ty = match ty {
            Type::OrError(of, _) => of,
            ty => ty,
        };
        let own = self.packed(ty);
        let slots = self.apart(ty, values.get(..own)?);
        Some(self.value(&slots, ty, Shown))
    }

    /// How many values a type takes where many go as records.
    fn packed(&mut self, ty: &Type) -> usize {
        let stored = self.made.types.stored(ty);
        let parts = self.made.types.parts(&stored);
        let own = |it: &crate::lower::types::Part| match it.record {
            Some(_) => 1,
            None => it.slots.len(),
        };
        parts.iter().map(own).sum()
    }

    /// What a state has with these values, as somebody would write it.
    pub fn state(&mut self, id: Id, values: &[Value]) -> Option<String> {
        let app = self.app;
        let DeclKind::State { value, .. } = &app.decls[id].kind else {
            return None;
        };
        let slots = self.apart(&value.ty, values);
        let text = self.value(&slots, &value.ty, Source);
        Some(text).filter(|it| !it.contains(NO_SOURCE))
    }

    /// Which check of a test failed, from what the test gave. Nothing when it passed.
    pub fn failed(&mut self, decl: Id, results: &[Value]) -> Option<(Spot, Why)> {
        let Value::Record(fields) = results.first()? else {
            return None;
        };
        let report = self.made.reports.get(&decl)?;
        let check = &report.checks[usize::try_from(number(&fields[0])).ok()?];
        let place = check.place;
        let text = |at: u16| match &fields[usize::from(at)] {
            Value::Text(text) => text.clone(),
            _ => String::new(),
        };
        let halves = match &check.kind {
            CheckKind::Error(at) => return Some((place, Why::Error(text(*at)))),
            CheckKind::Halves(halves) => halves,
        };
        let mut looked: Vec<_> = halves
            .iter()
            .map(|half| {
                let (looked, sides) = match &half.of {
                    Of::Nothing => (Looked::Nothing, None),
                    Of::Shows(at) => (Looked::Screen(text(*at)), None),
                    Of::Sides(sides) => (Looked::Nothing, Some(sides.clone())),
                };
                let half = Half {
                    place: half.place,
                    was: half.was,
                    looked,
                };
                (half, sides)
            })
            .collect();
        for (half, sides) in &mut looked {
            if let Some(sides) = sides.take() {
                let [left, right] = sides.map(|(ty, places)| {
                    let slots: Vec<Value> = places
                        .iter()
                        .map(|&at| fields[usize::from(at)].clone())
                        .collect();
                    self.value(&slots, &ty, Shown)
                });
                half.looked = Looked::Sides(left, right);
            }
        }
        let halves = looked.into_iter().map(|it| it.0).collect();
        Some((place, Why::Check(halves)))
    }

    /// What a test was asked for, as `Http.get("/stops")`, from the name of the effect and its inputs.
    pub fn asked(&mut self, name: &str, inputs: &[Value]) -> Option<String> {
        let answer = self.made.answers.get(name)?.clone();
        let mut left = inputs;
        let mut shown = vec![];
        for (at, ty) in answer.inputs.into_iter().enumerate() {
            let setting = answer.settings.iter().find(|s| s.0 == at);
            let value = match ty {
                Err(instead) => instead.into(),
                Ok(ty) => {
                    let (own, rest) = left.split_at_checked(self.count(&ty))?;
                    left = rest;
                    if let Some((_, _, index)) = setting {
                        use crate::settings::Literal;
                        let same = match (&self.app.plugin_settings[*index].value, own) {
                            (Literal::Number(n), [Value::Int(i)]) => n == i,
                            (Literal::Bool(b), [Value::Bool(v)]) => b == v,
                            (Literal::Text(s), [Value::Text(t)]) => s == t,
                            (Literal::Case(c), [Value::Int(i)]) => *c as i64 == *i,
                            _ => false,
                        };
                        if same {
                            continue;
                        }
                    }
                    self.value(own, &ty, Shown)
                }
            };
            shown.push(match setting {
                Some((_, name, _)) => format!("{name}: {value}"),
                None => value,
            });
        }
        Some(format!("{}({})", answer.name, shown.join(", ")))
    }

    /// What an answer of a test gave, from what it told after its number: a value, or an error. Nothing when that can't be told.
    pub fn came(&mut self, name: &str, values: &[Value]) -> Option<Result<String, String>> {
        let gives = self.made.answers.get(name)?.gives.clone()?;
        self.gave_as(&gives, values)
    }

    /// The same for an effect of a phone, from its results.
    pub fn gave(
        &mut self,
        effect: Id,
        part: usize,
        results: &[Value],
    ) -> Option<Result<String, String>> {
        let app = self.app;
        let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
            return None;
        };
        let EffectKind::Call { result, .. } = &calls[part].kind else {
            return None;
        };
        let slots = self.apart(result, results);
        self.gave_as(result, &slots)
    }

    fn gave_as(&mut self, ty: &Type, slots: &[Value]) -> Option<Result<String, String>> {
        let Type::OrError(of, kind) = ty else {
            return Some(Ok(self.value(slots, ty, Shown)));
        };
        let kind = Type::named(*kind, &[]);
        let (failed, rest) = slots.split_first()?;
        let (error, value) = rest.split_at_checked(self.count(&kind))?;
        Some(match failed {
            Value::Bool(true) => Err(self.value(error, &kind, Shown)),
            _ => Ok(self.value(value, of, Shown)),
        })
    }

    /// What a phone was asked for, as `Http.get("https://a.com/stops")`, from the values that it got.
    pub fn called(&mut self, effect: Id, part: usize, inputs: &[Value]) -> Option<String> {
        let app = self.app;
        let DeclKind::Effect { calls, .. } = &app.decls[effect].kind else {
            return None;
        };
        let call = &calls[part];
        let EffectKind::Call { inputs: types, .. } = &call.kind else {
            return None;
        };
        let mut left = inputs;
        let mut shown = vec![];
        for input in types.iter() {
            // The block of something open stays in the app.
            if matches!(input.ty, Type::Fn(..)) {
                continue;
            }
            let (own, rest) = left.split_at_checked(self.count(&input.ty))?;
            left = rest;
            shown.push(self.value(own, &input.ty, Shown));
        }
        let name = &app.decls[effect].name;
        Some(format!("{name}.{}({})", call.name, shown.join(", ")))
    }

    /// How many slots a type takes.
    fn count(&mut self, ty: &Type) -> usize {
        let ty = self.made.types.stored(ty);
        self.made.types.slots(&ty).len()
    }

    /// Apart from each other again, when several slots went into one record.
    fn slots_of(&mut self, raw: &Value, ty: &Type) -> Vec<Value> {
        let ty = self.made.types.stored(ty);
        match (self.made.types.slots(&ty).len(), raw) {
            (0, _) => vec![],
            (1, raw) => vec![raw.clone()],
            (_, Value::Record(fields)) => fields.clone(),
            (count, _) => vec![Value::Nil; count],
        }
    }

    fn message(&mut self, slots: &[Value], kind: Id) -> String {
        let app = self.app;
        let (slots, cases) = self.enum_slots(slots, kind, &[].into());
        if let Some(Value::Text(text)) = slots.get(1) {
            return text.clone();
        }
        let DeclKind::Enum { cases: names, .. } = &app.decls[kind].kind else {
            return String::new();
        };
        let which = slots.first().map_or(0, number) as usize;
        let inside = |at: usize| -> Vec<Value> {
            let places = &cases.values[which][at].1;
            places
                .iter()
                .map(|&at| slots[usize::from(at)].clone())
                .collect()
        };
        match names.get(which).and_then(|case| self.made.types.says(case)) {
            Some(Says::Text(text)) => text.to_string(),
            Some(Says::Value(at)) => match &inside(at)[..] {
                [Value::Text(text)] => text.clone(),
                _ => String::new(),
            },
            Some(Says::Error(at)) => self.message(&inside(at), self.made.types.error),
            None => String::new(),
        }
    }

    fn enum_slots(
        &mut self,
        slots: &[Value],
        id: Id,
        of: &std::rc::Rc<[Type]>,
    ) -> (Vec<Value>, std::rc::Rc<crate::lower::types::Cases>) {
        let of = of.iter().map(|ty| self.made.types.stored(ty)).collect();
        let cases = self.made.types.cases(id, &of);
        let slots = match (cases.record, slots) {
            (Some(_), [Value::Record(fields)]) => fields.clone(),
            (Some(_), _) => vec![],
            (None, slots) => slots.to_vec(),
        };
        (slots, cases)
    }

    /// `ty` still says what is private and which types are new.
    fn value(&mut self, slots: &[Value], ty: &Type, whom: For) -> String {
        let app = self.app;
        let name = |id: Id| match whom {
            Shown => app.decls[id].name.clone(),
            Source => app.path_in(id, 0),
        };
        let unknown = || match whom {
            Shown => "..".to_string(),
            Source => NO_SOURCE.into(),
        };
        let item = |built: &mut Self, raw: &Value, ty: &Type| {
            let slots = built.slots_of(raw, ty);
            built.value(&slots, ty, whom)
        };
        let shown = match (ty, slots) {
            (Type::Private(of), slots) if whom == Source => self.value(slots, of, whom),
            (Type::Private(_), _) => "private".into(),
            (Type::Nil, _) => "nil".into(),
            (Type::Maybe(of), slots) => {
                let stored = self.made.types.stored(ty);
                let flag = self.made.types.slots(&stored).len() > self.count(of);
                match (slots, flag) {
                    ([first, rest @ ..], true) if *first == Value::Bool(true) => {
                        self.value(rest, of, whom)
                    }
                    (_, true) => "nil".into(),
                    ([one], false) if *one == Value::Nil => "nil".into(),
                    (slots, false) => self.value(slots, of, whom),
                }
            }
            (Type::Num, [Value::Num(value)]) => value.to_string(),
            (Type::Duration, [value]) => duration(number(value)),
            (Type::Time, [value]) if whom == Source => {
                format!("Clock.epoch() + {} * 1ms", number(value))
            }
            (Type::Date, [value]) if whom == Source => {
                format!("(\"{}\".date() else fail)", day(number(value)))
            }
            (Type::Time, [value]) => time(number(value)),
            (Type::Date, [value]) => day(number(value)),
            (Type::Text, [Value::Text(text)]) => quoted(text),
            (Type::Fn(..), _) if whom == Shown => "a function".into(),
            (Type::List(of), [Value::List(items)]) => {
                let items: Vec<String> = items.iter().map(|raw| item(self, raw, of)).collect();
                format!("[{}]", items.join(", "))
            }
            (Type::Map(key, of), [Value::Map(entries)]) => {
                if entries.is_empty() {
                    return "[:]".into();
                }
                let entries: Vec<String> = entries
                    .iter()
                    .map(|(name, value)| {
                        // Only the case of a plain `enum` is in there.
                        let name = self.value(std::slice::from_ref(name), key, whom);
                        format!("{name}: {}", item(self, value, of))
                    })
                    .collect();
                format!("[{}]", entries.join(", "))
            }
            (Type::Named(id, of), slots) => match &app.decls[*id].kind {
                DeclKind::New(inside) => {
                    format!("{}({})", name(*id), self.value(slots, inside, whom))
                }
                DeclKind::Record { fields, .. } => {
                    let [Value::Record(values)] = slots else {
                        return unknown();
                    };
                    let stored = of.iter().map(|ty| self.made.types.stored(ty)).collect();
                    let row = self.made.types.row(*id, &stored);
                    let shown: Vec<String> = fields
                        .iter()
                        .zip(&row.fields)
                        .map(|(field, (_, places))| {
                            let slots: Vec<Value> = places
                                .iter()
                                .filter_map(|&at| values.get(usize::from(at)).cloned())
                                .collect();
                            let value = self.value(&slots, &field.ty.fill(*id, of), whom);
                            format!("{}: {value}", field.name)
                        })
                        .collect();
                    format!("{} {{ {} }}", name(*id), shown.join(", "))
                }
                DeclKind::Enum { cases: names, .. } => {
                    let (slots, cases) = self.enum_slots(slots, *id, of);
                    let which = slots.first().map_or(0, number) as usize;
                    let Some(case) = names.get(which) else {
                        return unknown();
                    };
                    let values: Vec<String> = case
                        .values
                        .iter()
                        .zip(&cases.values[which])
                        .map(|((_, ty), (_, places))| {
                            let slots: Vec<Value> = places
                                .iter()
                                .filter_map(|&at| slots.get(usize::from(at)).cloned())
                                .collect();
                            self.value(&slots, &ty.fill(*id, of), whom)
                        })
                        .collect();
                    match &values[..] {
                        [] => format!(".{}", case.name),
                        values => format!(".{}({})", case.name, values.join(", ")),
                    }
                }
                _ => unknown(),
            },
            (_, [Value::Int(value)]) => value.to_string(),
            (_, [Value::Bool(value)]) => value.to_string(),
            _ => unknown(),
        };
        // A test may have interpolated any environment literal into a longer text.
        // Runtime slots no longer say where a constant came from, so hide matches too.
        if whom == Shown
            && app.hidden_env.iter().any(|hidden| {
                if shown == *hidden {
                    return true;
                }
                if !matches!(ty, Type::Text) {
                    return false;
                }
                let part = hidden.trim_start_matches('.');
                let part = if part.starts_with('"') {
                    &part[1..part.len() - 1]
                } else {
                    part
                };
                !part.is_empty() && shown.contains(part)
            })
        {
            "private".into()
        } else {
            shown
        }
    }
}

/// As `"{t}"` writes it.
fn time(ms: i64) -> String {
    let (days, ms) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (minutes, seconds) = (ms / 60_000, ms / 1000 % 60);
    let part = match ms % 1000 {
        0 => String::new(),
        part => format!(".{part:03}"),
    };
    let (hour, minute) = (minutes / 60, minutes % 60);
    format!("{}T{hour:02}:{minute:02}:{seconds:02}{part}Z", day(days))
}

/// As `"{day}"` writes it. `parts_of` in `language.drip` counts the same way.
fn day(days: i64) -> String {
    let since = i128::from(days) + 719_468;
    let (era, day) = (since.div_euclid(146_097), since.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let date = rest - (153 * month + 2) / 5 + 1;
    let year = era * 400 + year + i128::from(month > 9);
    let month = (month + 2) % 12 + 1;
    match year {
        0..=9999 => format!("{year:04}-{month:02}-{date:02}"),
        _ => format!("{year:+07}-{month:02}-{date:02}"),
    }
}

/// `1h` `90s` `300ms`: with the largest unit that leaves nothing over.
pub fn duration(value: i64) -> String {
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

/// Unlike `{:?}` this leaves the signs of Hindi and others whole.
pub fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\0' => out += "\\u{0}",
            '"' | '\\' | '\0'..='\x1f' | '\x7f' => out.extend(c.escape_debug()),
            c => out.push(c),
        }
    }
    out + "\""
}
