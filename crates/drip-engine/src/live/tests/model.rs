//! What random releases read of what others saved, for `drip-model saved` to read again. `model/compare` runs this.

use super::{App, Pretend, Release, Rng};
use crate::live::shape::{Defaults, Entries, Reader, Shapes};
use drip_code::border::{Kept, Value};
use drip_code::{Module, Type};
use std::fmt::Write as _;
use std::fs;

/// What the function of a missing field gives: something else than zero where that's easy, and a bug for each fifth one. The model has the
/// same rule.
fn given(module: &Module, func: u32) -> Option<Vec<Value>> {
    let value = |&ty: &u16| match module.types[usize::from(ty)] {
        Type::Int => Value::Int(i64::from(func)),
        Type::Num => Value::Num(0.5),
        Type::Bool => Value::Bool(true),
        Type::Text => Value::Text("new".into()),
        Type::List(_) => Value::List(Vec::new()),
        Type::Map(..) => Value::Map(Vec::new()),
        _ => Value::Nil,
    };
    let results = &module.funcs[func as usize].results;
    (func % 5 != 4).then(|| results.iter().map(value).collect())
}

/// Nothing when a map has a key twice, which the interpreter refuses.
fn show(out: &mut String, value: &Value) -> Option<()> {
    match value {
        Value::Nil => out.push_str("nil"),
        Value::Int(n) => write!(out, "{n}").ok()?,
        Value::Num(n) => write!(out, "0x{:016x}", n.to_bits()).ok()?,
        Value::Bool(yes) => write!(out, "{yes}").ok()?,
        Value::Text(text) => {
            out.push('"');
            text.bytes().try_for_each(|b| write!(out, "{b:02x}")).ok()?;
            out.push('"');
        }
        Value::List(items) => all(out, items, '[', ']')?,
        Value::Record(fields) => all(out, fields, '(', ')')?,
        Value::Map(items) => {
            for (at, (key, _)) in items.iter().enumerate() {
                (!items[..at].iter().any(|(known, _)| known == key)).then_some(())?;
            }
            let both = items.iter().flat_map(|(k, v)| [k.clone(), v.clone()]);
            all(out, &both.collect::<Vec<_>>(), '{', '}')?;
        }
        Value::Kept(at) => write!(out, "#{at}").ok()?,
        Value::Row(_) | Value::Scope(_) => unreachable!("nothing here comes from a script"),
    }
    Some(())
}

fn all(out: &mut String, values: &[Value], first: char, last: char) -> Option<()> {
    out.push(first);
    for (at, value) in values.iter().enumerate() {
        if at > 0 {
            out.push(' ');
        }
        show(out, value)?;
    }
    out.push(last);
    Some(())
}

fn line(kept: &Kept) -> Option<String> {
    let mut out = String::new();
    all(&mut out, &kept.values, '(', ')')?;
    for row in &kept.rows {
        all(&mut out, row, ' ', ' ')?;
    }
    Some(out)
}

/// A few bytes of one entry are others, or gone.
fn damage(entries: &mut Entries, rng: &mut Rng) {
    let at = rng.below(entries.len());
    let mut bytes = entries[at].1.to_vec();
    for _ in 0..1 + rng.below(3) {
        let place = rng.below(bytes.len().max(1));
        match rng.below(10) {
            0 => bytes.truncate(place),
            1 => bytes.push(rng.below(3) as u8),
            2 if place < bytes.len() => drop(bytes.remove(place)),
            3 => bytes.insert(place, rng.below(3) as u8),
            // Most numbers in there are small.
            4..=8 if place < bytes.len() => bytes[place] = rng.below(8) as u8,
            _ if place < bytes.len() => bytes[place] = rng.below(256) as u8,
            _ => {}
        }
    }
    entries[at].1 = bytes.into();
}

/// What the files have for the only state
fn entries(app: &mut App) -> Entries {
    let saved = app.live.saved().expect("it saves");
    let all: Vec<_> = saved.under(b"").collect();
    let itself = all.iter().map(|(key, _)| key.len()).min();
    let itself = itself.expect("it was set");
    let number = |key: &[u8]| match key[itself..].try_into() {
        Ok(number) => u32::from_be_bytes(number),
        Err(_) => 0,
    };
    let mut all: Entries = all.iter().map(|(k, v)| (number(k), (*v).clone())).collect();
    all.sort_by_key(|entry| entry.0);
    all
}

fn blob(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
}

#[test]
#[ignore = "model/compare runs it, with SAVED as the folder for both files, and COUNT and SEED"]
fn saved_for_the_model() {
    let number = |name: &str| std::env::var(name).unwrap().parse::<u64>().unwrap();
    let (count, first) = (number("COUNT"), number("SEED"));
    let folder = std::env::var("SAVED").unwrap();
    let (mut cases, mut lines) = (Vec::new(), String::new());
    for seed in first..first + count {
        let rng = &mut Rng(seed);
        let Some((old, new)) = Release::two(rng) else {
            continue;
        };
        let mut app = App::start(&Pretend::new(seed), &old.module);
        app.event("set", &[]);
        let mut entries = entries(&mut app);
        if rng.percent(40) {
            damage(&mut entries, rng);
        }
        let module: &Module = &new.module;
        let root = module.states[0].saved.expect("it's saved");
        let shapes = Shapes::new(module);
        // A value under a name from before is read without the names of its types.
        let names = rng.percent(60);
        let kept = Reader::new(&shapes, root, &entries[0].1, names).and_then(|reader| {
            let missing = reader.missing().into_iter();
            let defaults: Defaults = missing.map(|func| (func, given(module, func))).collect();
            line(&reader.read(&entries, &defaults)?.kept)
        });
        lines += &format!("{}\n", kept.as_deref().unwrap_or("no"));
        let mut case = Vec::new();
        blob(&mut case, &drip_code::encode(module));
        case.extend(root.to_le_bytes());
        case.push(names.into());
        case.extend((entries.len() as u32).to_le_bytes());
        for (number, bytes) in &entries {
            case.extend(number.to_le_bytes());
            blob(&mut case, bytes);
        }
        blob(&mut cases, &case);
    }
    fs::write(format!("{folder}/saved.cases"), cases).unwrap();
    fs::write(format!("{folder}/saved.rust"), lines).unwrap();
}
