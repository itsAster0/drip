//! Reads what a phone wrote down. `docs/replay.md` has the format. Somebody may have changed the file, so nothing in it is taken for granted.

use drip_android::replay::values::Kinds;
use drip_code::Type;
use drip_code::border::{Kept, Value};

/// Lists, maps and records inside each other. More than this, no phone writes.
const DEEPEST: usize = 100;

pub struct Recording {
    /// `none` for an app without releases.
    pub release: String,
    /// The name of the module that ran.
    pub module: String,
    /// What the clock of the phone said at 0.
    pub clock: i64,
    pub random: u64,
    pub before: bool,
    /// The phone had it only in memory, for `Replay.lately`.
    pub lately: bool,
    /// What the phone had kept, by the names of the states, each with its line in the file.
    pub saved: Vec<(usize, String, String)>,
    /// The first one is the start.
    pub rounds: Vec<Round>,
    /// It got too large, so the rest is missing.
    pub is_full: bool,
    /// The last lines of what is missing. Only a person can use them.
    pub newest: Vec<String>,
}

/// What came in the same moment, before the screen was drawn again.
pub struct Round {
    pub clock: i64,
    pub ms: u64,
    pub steps: Vec<Step>,
}

pub struct Step {
    /// In the file, from 1.
    pub line: usize,
    /// Such as `tap 4f2a.0 500 500`.
    pub what: String,
    /// What the app did then, such as `ask http.Http.get 1`.
    pub did: Vec<String>,
}

pub fn read(text: &str) -> Result<Recording, String> {
    let mut lines = (1..).zip(text.lines().map(str::trim_end));
    let mut lines = lines.by_ref().filter(|it| !it.1.is_empty());
    match lines
        .next()
        .and_then(|it| it.1.strip_prefix("drip replay "))
    {
        Some("1") => {}
        Some(other) => {
            return Err(format!(
                "It has the format {other}, and this `drip` reads 1. Use the `drip` of that release"
            ));
        }
        None => {
            return Err(
                "It isn't what `Replay` wrote down: that begins with `drip replay 1`".into(),
            );
        }
    }
    let mut it = Recording {
        release: "none".into(),
        module: String::new(),
        clock: 0,
        random: 0,
        before: false,
        lately: false,
        saved: vec![],
        rounds: vec![],
        is_full: false,
        newest: vec![],
    };
    let mut clock = 0;
    for (line, text) in lines {
        if it.is_full {
            it.newest.push(text.into());
            continue;
        }
        let wrong = || format!("Line {line} can't be read: {text}");
        let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
        let step = |what: &str| Step {
            line,
            what: what.into(),
            did: vec![],
        };
        match first {
            "clock" => {
                clock = rest.parse().map_err(|_| wrong())?;
                if it.rounds.is_empty() {
                    it.clock = clock;
                }
            }
            "release" if it.rounds.is_empty() => it.release = rest.into(),
            "module" if it.rounds.is_empty() => it.module = rest.into(),
            "random" if it.rounds.is_empty() => it.random = rest.parse().map_err(|_| wrong())?,
            "before" if it.rounds.is_empty() => it.before = true,
            "lately" if it.rounds.is_empty() => it.lately = true,
            "saved" => {
                let (name, values) = rest.split_once(' ').unwrap_or((rest, ""));
                it.saved.push((line, name.into(), values.into()));
            }
            "full" => it.is_full = true,
            ">" => {
                let round = it.rounds.last_mut().ok_or_else(wrong)?;
                let step = round.steps.last_mut().ok_or_else(wrong)?;
                step.did.push(rest.into());
            }
            "+" => {
                let round = it.rounds.last_mut().ok_or_else(wrong)?;
                round.steps.push(step(rest));
            }
            ms => {
                let ms: u64 = ms.parse().map_err(|_| wrong())?;
                let last = it.rounds.last().map(|it| it.ms);
                if last.is_none() != (rest == "start") || last.is_some_and(|last| last > ms) {
                    return Err(wrong());
                }
                it.rounds.push(Round {
                    clock,
                    ms,
                    steps: vec![step(rest)],
                });
            }
        }
    }
    if it.rounds.is_empty() {
        return Err("It ends before the app started".into());
    }
    Ok(it)
}

/// A value as it's written, before anyone knows its type.
enum Raw {
    Nil,
    Hidden,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(String),
    List(Vec<Raw>),
    Map(Vec<(Raw, Raw)>),
    Record(Vec<Raw>),
    /// The record of a `saved` with this place.
    Row(usize),
}

struct Reader<'a> {
    left: &'a str,
}

impl Reader<'_> {
    fn takes(&mut self, what: &str) -> bool {
        let rest = self.left.strip_prefix(what);
        self.left = rest.unwrap_or(self.left);
        rest.is_some()
    }

    /// Up to `end`, which every value but the last one has a comma before.
    fn all<T>(&mut self, end: &str, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut all = vec![];
        while !self.takes(end) {
            if !all.is_empty() && !self.takes(", ") {
                return None;
            }
            all.push(one(self)?);
        }
        Some(all)
    }

    fn value(&mut self, depth: usize) -> Option<Raw> {
        if depth > DEEPEST {
            return None;
        }
        if self.takes("(") {
            return Some(Raw::Record(self.all(")", |it| it.value(depth + 1))?));
        }
        if self.takes("[") {
            let mut entries = vec![];
            let items = self.all("]", |it| {
                let item = it.value(depth + 1)?;
                if !it.takes(": ") {
                    return Some(Some(item));
                }
                entries.push((item, it.value(depth + 1)?));
                Some(None)
            })?;
            let count = items.len();
            let items: Vec<Raw> = items.into_iter().flatten().collect();
            return match (items.len(), entries.len()) {
                (0, some) if some > 0 => Some(Raw::Map(entries)),
                (all, 0) if all == count => Some(Raw::List(items)),
                _ => None,
            };
        }
        if self.left.starts_with('"') {
            return Some(Raw::Text(self.text()?));
        }
        let end = self.left.find([' ', ',', ')', ']', ':']);
        let (word, rest) = self.left.split_at(end.unwrap_or(self.left.len()));
        self.left = rest;
        Some(match word {
            "nil" => Raw::Nil,
            "hidden" => Raw::Hidden,
            "true" | "false" => Raw::Bool(word == "true"),
            _ if word.starts_with('@') => Raw::Row(word[1..].parse().ok()?),
            _ => match word.parse() {
                Ok(value) => Raw::Int(value),
                Err(_) => Raw::Num(word.parse().ok()?),
            },
        })
    }

    fn text(&mut self) -> Option<String> {
        let mut out = String::new();
        let mut letters = self.left.char_indices().skip(1);
        while let Some((at, letter)) = letters.next() {
            match letter {
                '"' => {
                    self.left = &self.left[at + 1..];
                    return Some(out);
                }
                '\\' => out.push(match letters.next()?.1 {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        letters.next().filter(|it| it.1 == '{')?;
                        let number = letters.by_ref().map(|it| it.1).take_while(|it| *it != '}');
                        let number: String = number.take(8).collect();
                        char::from_u32(u32::from_str_radix(&number, 16).ok()?)?
                    }
                    same @ ('"' | '\\') => same,
                    _ => return None,
                }),
                letter => out.push(letter),
            }
        }
        None
    }
}

/// What is typed, which comes last in its line. Nothing for `hidden`.
pub fn typed(text: &str) -> Result<Option<String>, String> {
    let mut reader = Reader { left: text };
    match reader.value(0) {
        Some(Raw::Text(text)) if reader.left.is_empty() => Ok(Some(text)),
        Some(Raw::Hidden) if reader.left.is_empty() => Ok(None),
        _ => Err("a text in quotes has to stand there, or `hidden`".into()),
    }
}

/// How many values stand there.
pub fn count(text: &str) -> usize {
    let mut reader = Reader { left: text };
    let mut all = 0;
    while reader.value(0).is_some() {
        all += 1;
        if !reader.takes(" ") {
            break;
        }
    }
    all
}

/// Values by their types, and how many of them were hidden. Those have something else in their place.
pub fn values(kinds: &Kinds, types: &[u16], text: &str) -> Result<(Vec<Value>, usize), String> {
    let (kept, hidden) = fill(kinds, types, text, false)?;
    Ok((kept.values, hidden))
}

/// The same for a `saved`. Nothing when the phone had nothing for it.
pub fn saved(kinds: &Kinds, types: &[u16], text: &str) -> Result<(Option<Kept>, usize), String> {
    if text.is_empty() && !types.is_empty() {
        return Ok((None, 0));
    }
    let (kept, hidden) = fill(kinds, types, text, true)?;
    Ok((Some(kept), hidden))
}

fn fill(kinds: &Kinds, types: &[u16], text: &str, is_saved: bool) -> Result<(Kept, usize), String> {
    let mut reader = Reader { left: text };
    let (mut values, mut rows) = (vec![], vec![]);
    while !reader.left.is_empty() {
        let first = values.is_empty() && rows.is_empty();
        let is_row = !first && reader.takes(" | ");
        if !first && !is_row && !reader.takes(" ") {
            return Err(format!("nobody knows what `{}` is", reader.left));
        }
        let before = reader.left;
        let value = reader.value(0);
        let value = value.ok_or_else(|| format!("nobody can read a value in `{before}`"))?;
        if is_row { &mut rows } else { &mut values }.push(value);
    }
    if values.len() != types.len() {
        let (has, wants) = (values.len(), types.len());
        return Err(format!(
            "it has {has} values, and this version of the app takes {wants}"
        ));
    }
    let mut fills = Fills {
        kinds,
        is_saved,
        at: vec![None; rows.len()],
        raw: &rows,
        rows: vec![],
        hidden: 0,
    };
    let mut all = types.iter().zip(&values);
    let values = all
        .by_ref()
        .map(|(&ty, raw)| fills.value(ty, raw))
        .collect::<Result<_, _>>()?;
    let kept = Kept {
        values,
        rows: fills.rows,
    };
    Ok((kept, fills.hidden))
}

struct Fills<'a> {
    kinds: &'a Kinds,
    is_saved: bool,
    raw: &'a [Raw],
    /// Where each of them is in `rows`.
    at: Vec<Option<u32>>,
    rows: Vec<Vec<Value>>,
    hidden: usize,
}

impl Fills<'_> {
    fn value(&mut self, ty: u16, raw: &Raw) -> Result<Value, String> {
        let ty = match (self.kinds.types[usize::from(ty)], raw) {
            // A record in an `enum` whose case has none.
            (Type::Opt(_) | Type::Record(_), Raw::Nil) => return Ok(Value::Nil),
            _ => self.kinds.inside(ty),
        };
        Ok(match (ty, raw) {
            (ty, Raw::Hidden) => {
                self.hidden += 1;
                self.instead(ty, &mut vec![])?
            }
            (Type::Int, Raw::Int(value)) => Value::Int(*value),
            (Type::Num, Raw::Int(value)) => Value::Num(*value as f64),
            (Type::Num, Raw::Num(value)) => Value::Num(*value),
            (Type::Bool, Raw::Bool(value)) => Value::Bool(*value),
            (Type::Text, Raw::Text(value)) => Value::Text(value.clone()),
            (Type::List(of), Raw::List(items)) => {
                let items = items.iter().map(|it| self.value(of, it));
                Value::List(items.collect::<Result<_, _>>()?)
            }
            (Type::Map(..), Raw::List(items)) if items.is_empty() => Value::Map(vec![]),
            (Type::Map(key, of), Raw::Map(entries)) => {
                let entries = entries.iter();
                let entries =
                    entries.map(|it| Ok((self.value(key, &it.0)?, self.value(of, &it.1)?)));
                Value::Map(entries.collect::<Result<_, String>>()?)
            }
            (Type::Record(record), Raw::Record(fields)) => {
                Value::Record(self.fields(record, fields)?)
            }
            (Type::Record(record), Raw::Row(at)) => self.row(record, *at)?,
            _ => return Err("a value has another type in this version of the app".into()),
        })
    }

    fn fields(&mut self, record: u16, fields: &[Raw]) -> Result<Vec<Value>, String> {
        let kinds = self.kinds;
        let types = &kinds.records[usize::from(record)].0;
        if types.len() != fields.len() {
            return Err("a record has other fields in this version of the app".into());
        }
        let mut fields = types.iter().zip(fields);
        fields
            .by_ref()
            .map(|(&ty, raw)| self.value(ty, raw))
            .collect()
    }

    fn row(&mut self, record: u16, at: usize) -> Result<Value, String> {
        let all = self.raw;
        let Some(raw) = all.get(at).filter(|_| self.is_saved) else {
            return Err(format!("there is no record @{at}"));
        };
        if let Some(at) = self.at[at] {
            return Ok(Value::Kept(at));
        }
        let Raw::Record(fields) = raw else {
            return Err(format!("@{at} isn't a record"));
        };
        // Before its fields, because one of them can lead to it.
        let own = self.rows.len();
        self.at[at] = Some(own as u32);
        self.rows.push(vec![]);
        self.rows[own] = self.fields(record, fields)?;
        Ok(Value::Kept(own as u32))
    }

    /// What stands in the place of something hidden. It has nothing in it that isn't needed. `inside` are the records that this is a part of.
    fn instead(&mut self, ty: Type, inside: &mut Vec<u16>) -> Result<Value, String> {
        Ok(match ty {
            Type::Int => Value::Int(0),
            Type::Num => Value::Num(0.0),
            Type::Bool => Value::Bool(false),
            Type::Text => Value::Text("hidden".into()),
            Type::List(_) => Value::List(vec![]),
            Type::Map(..) => Value::Map(vec![]),
            Type::Record(record) if !inside.contains(&record) => {
                let kinds = self.kinds;
                inside.push(record);
                let types = kinds.records[usize::from(record)].0.iter();
                let fields = types.map(|&ty| self.instead(kinds.types[usize::from(ty)], inside));
                let fields = fields.collect::<Result<_, _>>()?;
                inside.pop();
                if !self.is_saved {
                    return Ok(Value::Record(fields));
                }
                self.rows.push(fields);
                Value::Kept(self.rows.len() as u32 - 1)
            }
            // Only an `enum` has itself inside without a `?` or a list, and its first case needs none.
            Type::Record(_) | Type::Opt(_) => Value::Nil,
            _ => return Err("there is nothing to put in the place of `hidden`".into()),
        })
    }
}
