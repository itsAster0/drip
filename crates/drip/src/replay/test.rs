//! Writes a recording as a `test` of the app.

use super::read::{Recording, saved, values};
use super::{Went, What, by_of, short};
use crate::app::App as Files;
use drip_android::replay::values::Kinds;
use drip_code::border::{Kept, Value};
use drip_code::needs::without_hosts;
use drip_compiler::typed::{App, DeclKind, From, Id};
use drip_compiler::{Built, duration, format, quoted, read_once, tree::ItemKind};
use std::collections::{BTreeSet, HashMap};

/// An answer that never came on the phone doesn't come in a test either, as long as it takes less than this.
const NEVER: &str = "365d";

/// How wide the window of a test is.
const WIDTH: i32 = 400;

struct Test<'a, 'b> {
    typed: &'a App,
    built: &'a mut Built<'b>,
    kinds: &'a Kinds,
    /// Each effect by its name, with its part.
    effects: HashMap<String, (Id, usize)>,
    /// What each effect gives now, so that nobody says it twice.
    answers: HashMap<String, String>,
    /// The files that the test needs something of.
    uses: BTreeSet<usize>,
    out: Vec<String>,
}

pub fn write(
    files: &Files,
    typed: &App,
    built: &mut Built,
    kinds: &Kinds,
    recording: &Recording,
    went: &[Went],
    is_same: bool,
) -> String {
    let decls = typed.decls.iter().enumerate();
    let effects = decls.filter_map(|(id, decl)| match &decl.kind {
        DeclKind::Effect { calls, .. } => Some((0..calls.len()).map(move |at| (id, at))),
        _ => None,
    });
    let effects = effects.flatten();
    let clock = built.asks().iter().any(|it| it.name == "Clock.now");
    let mut test = Test {
        effects: effects
            .map(|(id, at)| (typed.effect_name(id, at), (id, at)))
            .collect(),
        typed,
        built,
        kinds,
        answers: HashMap::new(),
        uses: BTreeSet::new(),
        out: vec![],
    };
    test.earlier(recording);
    test.steps(recording, went, clock);
    let path = &files.files[0].path;
    let mut head = format!(
        "// What a user did with release {}, from `drip replay`. Put it at the end of {path}\n",
        recording.release
    );
    if !is_same {
        head += "// Another version of the app wrote it down, so the end may be missing\n";
    }
    let read = read_once(&files.files[0].text);
    let used: Vec<&str> = (read.file.items.iter())
        .filter_map(|item| match &item.kind {
            ItemKind::Use(name) => Some(&*name.text),
            _ => None,
        })
        .collect();
    for &at in &test.uses {
        let name = &*typed.files[at].name;
        if at != 0 && typed.files[at].from != From::Language && !used.contains(&name) {
            head += &format!("// It needs `use {name}` at the top of the file\n");
        }
    }
    let text = format!(
        "{head}test \"what a user did\" {{\n{}\n}}\n",
        test.out.join("\n")
    );
    // As it is, it can still be repaired by hand.
    format(&text).unwrap_or(text)
}

impl Test<'_, '_> {
    fn says(&mut self, line: impl Into<String>) {
        self.out.push(line.into());
    }

    /// What the phone had kept before.
    fn earlier(&mut self, recording: &Recording) {
        let (mut lines, mut not) = (vec![], vec![]);
        let mut seen = BTreeSet::new();
        for (_, name, text) in &recording.saved {
            // The app may have read it again after it wrote it, and only the first time counts here.
            if !seen.insert(name) || text.is_empty() {
                continue;
            }
            let found = (0..self.typed.decls.len()).find(|&id| self.typed.path(id) == *name);
            let decl = found.map(|id| (id, &self.typed.decls[id]));
            let own = decl.filter(|(_, it)| it.file == 0 && it.scope.is_none());
            let source = own.and_then(|(id, decl)| {
                let (types, _) = self.kinds.states.get(name)?;
                let (kept, hidden) = saved(self.kinds, types, text).ok()?;
                let values = whole(&kept?)?;
                let source = self.built.state(id, &values)?;
                Some((format!("{} = {source}", decl.name), hidden))
            });
            match source {
                Some((line, 0)) => lines.push(line),
                Some((line, _)) => {
                    lines.push("// Some of it was hidden on the phone".into());
                    lines.push(line);
                }
                None => not.push(name),
            }
        }
        if !lines.is_empty() {
            self.says("earlier {");
            self.out.append(&mut lines);
            self.says("}");
        }
        for name in not {
            self.says(format!(
                "// The phone also had something for the saved `{name}`, which this file can't set"
            ));
        }
    }

    fn steps(&mut self, recording: &Recording, went: &[Went], clock: bool) {
        // When each answer came, and what it was.
        let mut came: HashMap<String, (u64, &str)> = HashMap::new();
        let first = recording.rounds[0].ms;
        for round in &recording.rounds {
            for step in &round.steps {
                let mut words = step.what.splitn(4, ' ');
                if words.next() == Some("answer")
                    && let (Some(effect), Some(nth)) = (words.next(), words.next())
                {
                    let values = words.next().unwrap_or("");
                    came.insert(format!("{effect} {nth}"), (round.ms - first, values));
                }
            }
        }
        // The time of the test, and the place of the last `write` with its field, as long as nothing else came after it.
        let mut at = 0;
        let mut field: Option<(usize, &str, &str)> = None;
        for it in went {
            if let What::Write { way, text, .. } = &it.what
                && let Some((line, last, by)) = field
                && last == way
                && it.did.is_empty()
            {
                // The letters of one word, which nobody writes one by one.
                self.out[line] = write_to(text, by);
                continue;
            }
            if !matches!(it.what, What::Quiet) {
                field = None;
            }
            let wakes = it.says == "time goes by" || !it.did.is_empty();
            if matches!(it.what, What::Quiet) && it.number > 1 && !wakes {
                continue;
            }
            self.answer(it, &came);
            for (name, value) in &it.random {
                let value = match value {
                    Value::Num(value) => value.to_string(),
                    Value::Int(value) => value.to_string(),
                    _ => continue,
                };
                self.gives(name, value, "");
            }
            if clock {
                let now = format!("Clock.epoch() + {} * 1ms", it.clock);
                self.gives("Clock.now", now, "");
            }
            if it.ms > at {
                self.says(format!("Clock.move({})", duration((it.ms - at) as i64)));
                at = it.ms;
            }
            if it.number == 1 {
                self.says("main()");
            }
            if let Some(note) = &it.note
                && !matches!(it.what, What::Quiet)
            {
                self.says(format!("// Step {}: {note}", it.number));
            }
            match &it.what {
                What::Press { what, by } => {
                    self.says(format!("press({}{})", quoted(what), by_of(by)));
                }
                What::Write { way, text, by } => {
                    self.says(write_to(text, by));
                    field = Some((self.out.len() - 1, way, by));
                }
                What::Back => self.says("back()"),
                What::Happens { event, inputs } => {
                    let line = self.happens(event, inputs);
                    let cannot =
                        || format!("// Step {}: {}. No test can do that", it.number, it.says);
                    self.says(line.unwrap_or_else(cannot));
                }
                What::Resize(width) if *width != WIDTH => self.says(format!("resize({width})")),
                What::Resize(_) | What::Quiet => {}
                What::Other => self.says(format!(
                    "// Step {}: {}. No test can do that",
                    it.number, it.says
                )),
            }
        }
        self.says(
            "check(true) // write here what has to be right, such as `shows(\"Attendance\")`",
        );
    }

    fn happens(&mut self, event: &str, inputs: &[Value]) -> Option<String> {
        let &(id, part) = self.effects.get(event)?;
        let with = self.built.event(id, part, inputs)?;
        self.uses.insert(self.typed.decls[id].file);
        let comma = if with.is_empty() { "" } else { ", " };
        Some(format!("happen({}{comma}{with})", short(event)))
    }

    /// What the effects give that the app asks for in this step.
    fn answer(&mut self, it: &Went, came: &HashMap<String, (u64, &str)>) {
        let mut asked: Vec<&str> = vec![];
        for call in it.did.iter().filter_map(|it| it.strip_prefix("ask ")) {
            let name = call.split(' ').next().unwrap_or(call);
            let mut all = self.kinds.effects.iter();
            let slots = all.find(|it| without_hosts(it.0).0 == name);
            let (Some(slots), Some(&(id, part))) = (slots, self.effects.get(name)) else {
                continue;
            };
            let types = &slots.1.0;
            if asked.contains(&name) {
                self.says(format!(
                    "// Step {} asks {} more than once, and a test has one answer for all of them. A function that looks at the inputs can tell them apart",
                    it.number, short(name)
                ));
                continue;
            }
            asked.push(name);
            let (after, text) = match came.get(call) {
                Some(&(then, _)) if then == it.ms => (String::new(), came[call].1),
                Some(&(then, text)) => (duration((then - it.ms) as i64), text),
                None => (NEVER.into(), ""),
            };
            let never = after == NEVER;
            // It needs some value, although nobody ever gets it.
            let text = if never {
                ["hidden"].repeat(types.len()).join(" ")
            } else {
                text.into()
            };
            let found = values(self.kinds, types, &text).ok();
            let source = found
                .and_then(|(values, hidden)| Some((self.built.answer(id, part, &values)?, hidden)));
            let Some((source, hidden)) = source else {
                self.says(format!(
                    "// Step {} asks {}, and its answer can't be written here",
                    it.number,
                    short(name)
                ));
                continue;
            };
            if never {
                self.says(format!("// {} never answered on the phone", short(name)));
            } else if hidden > 0 {
                self.says("// Some of it was hidden on the phone");
            }
            self.uses.insert(self.typed.decls[id].file);
            let after = match &*after {
                "" => String::new(),
                after => format!(", after: {after}"),
            };
            self.gives(short(name), source, &after);
        }
    }

    fn gives(&mut self, effect: &str, value: String, after: &str) {
        let line = format!("answer({effect}, {value}{after})");
        if self.answers.get(effect) != Some(&line) {
            self.out.push(line.clone());
            self.answers.insert(effect.into(), line);
        }
    }
}

fn write_to(text: &str, by: &str) -> String {
    format!("write({}{})", quoted(text), by_of(by))
}

/// The values with their records in them. Nothing when one leads to itself, which no source can say.
fn whole(kept: &Kept) -> Option<Vec<Value>> {
    fn one(kept: &Kept, value: &Value, depth: usize) -> Option<Value> {
        if depth > 100 {
            return None;
        }
        let all = |items: &[Value]| -> Option<Vec<Value>> {
            items.iter().map(|it| one(kept, it, depth + 1)).collect()
        };
        Some(match value {
            Value::Kept(at) => Value::Record(all(kept.rows.get(*at as usize)?)?),
            Value::Record(fields) => Value::Record(all(fields)?),
            Value::List(items) => Value::List(all(items)?),
            Value::Map(entries) => {
                let (names, values): (Vec<Value>, Vec<Value>) = entries.iter().cloned().unzip();
                Value::Map(names.into_iter().zip(all(&values)?).collect())
            }
            value => value.clone(),
        })
    }
    kept.values.iter().map(|it| one(kept, it, 0)).collect()
}
