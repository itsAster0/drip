//! A `let` of a file is worked out once: a plain value by the build, and anything else when the app starts.

use drip_code::Checked;
use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::{GAVE, Source, build_to_run, check_and_make, typed::DeclKind};
use drip_engine::live::{Live, Out, Outside};
use drip_vm::{Limits, Vm};
use std::collections::HashMap;

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const LIMITS: Limits = Limits {
    steps: 1_000_000,
    depth: 1000,
    copies: 1_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// The module and the start of each function without inputs, or the mistakes.
fn build(text: &str) -> Result<(Checked, HashMap<String, String>), String> {
    let source = Source {
        name: "app",
        text,
        plugin: false,
    };
    let checked = check_and_make(&[source], &maker::run);
    let errors = checked.errors.iter();
    let shown: String = errors.map(|it| it.show_in(&[("app", text)])).collect();
    let app = checked.app.ok_or(shown)?;
    let starts = |id: &usize| {
        let decl = &app.decls[*id];
        decl.file == 0 && matches!(&decl.kind, DeclKind::Fn(it) if it.inputs.is_empty())
    };
    let wanted: Vec<usize> = (0..app.decls.len()).filter(starts).collect();
    let built = build_to_run(&app, &wanted).unwrap_or_else(|errors| panic!("{errors:?}"));
    let mut starts = HashMap::new();
    for run in &built.runs {
        assert!(run.func.is_ok(), "{:?}", run.func);
        starts.insert(app.decls[run.decl].name.clone(), run.start.clone());
    }
    Ok((built.module, starts))
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct App {
    live: Live<Vm>,
    starts: HashMap<String, String>,
}

impl App {
    fn new(text: &str) -> Self {
        let (module, starts) = build(text).unwrap();
        let mut said = Said::default();
        let live = Live::new(Vm::empty(LIMITS), module, None, &mut said);
        assert!(!said.0.contains(&Out::BadFirst), "{text}");
        App { live, starts }
    }

    /// A new version comes while the app runs.
    fn update(&mut self, text: &str) {
        let (module, starts) = build(text).unwrap();
        let mut said = Said::default();
        self.live.load(&mut said, module, true);
        assert!(!said.0.contains(&Out::BadFirst), "{text}");
        self.starts = starts;
    }

    /// Runs a function that gives a text, or nothing.
    fn does(&mut self, name: &str) -> String {
        let start = self.live.vm.name(&self.starts[name]);
        let mut said = Said::default();
        self.live.event(&mut said, APP, start, vec![]);
        for out in said.0 {
            if let Out::Start { effect, inputs, .. } = out
                && self.live.vm.text(effect) == GAVE
            {
                return match &*inputs {
                    [Value::Text(text)] => text.clone(),
                    _ => String::new(),
                };
            }
        }
        panic!("{name} ended with {:?}", self.live.vm.failure())
    }
}

const ROWS: &str = "\
type Row { n: int }
let first = Row { n: 1 }
let rows = [first, Row { n: 2 }]
let numbers = rows.map(it => it.n)
state picked = rows[1]
fn set() {
  rows[0].n = 7
  picked.n = 8
}
fn all() -> text { \"{first.n} {rows[0].n} {rows[1].n} {numbers[0]} {rows[0] == first} {rows.has(picked)}\" }
";

#[test]
fn everyone_sees_the_same_record() {
    let mut app = App::new(ROWS);
    assert_eq!(app.does("all"), "1 1 2 1 true true");
    app.does("set");
    assert_eq!(app.does("all"), "7 7 8 1 true true");
}

#[test]
fn a_new_version_keeps_what_would_be_made_the_same() {
    let mut app = App::new(ROWS);
    app.does("set");
    // Other lines, other names inside and another function change nothing in them.
    let moved = ROWS
        .replace("it", "one")
        .replace("let first", "// why\n\nlet first");
    app.update(&format!("fn more() -> int {{ 1 }}\n{moved}"));
    assert_eq!(app.does("all"), "7 7 8 1 true true");
    // `first` is still the old one, and only what is made of the other row is new.
    app.update(&ROWS.replace("Row { n: 2 }", "Row { n: 3 }"));
    assert_eq!(app.does("all"), "7 7 3 7 true false");
}

#[test]
fn a_plain_value_leaves_nothing_behind() {
    let text = "\
let seats = div(90, 2)
let half: num = seats / 2
let day = 24 * 60 * 60s
let name = \"{seats} seats\"
let mood = if seats > 40 { Mood.Full(seats) } else { Mood.Free }
let nobody: int? = nil
let id = Id(name)
enum Mood { Free, Full(by: int) }
type Id = new text
fn all() -> text {
  let full = match mood { .Free => 0, .Full(by) => by }
  return \"{seats} {half} {day} {name} {full} {nobody ?? -1} {id.raw}\"
}
";
    assert!(build(text).unwrap().0.states.is_empty());
    let mut app = App::new(text);
    assert_eq!(app.does("all"), "45 22.5 1d 45 seats 45 -1 45 seats");
}

#[test]
fn a_function_and_a_long_text_are_there_once() {
    let text = "\
let line = [\"-\", \"-\"].map(it => \"{it}{it}{it}{it}{it}{it}{it}{it}\").join(\"{100000000000}{100000000000}{100000000000}\")
let long = \"{line}{line}{line}{line}\"
let add: (int) -> int = n => n + base[0]
let base = [40, 2]
let both: How = .By(add)
enum How { Not, By(how: (int) -> int) }
fn all() -> text {
  let by = match both { .Not => 0, .By(how) => how(1) }
  return \"{long.len} {add(2)} {by}\"
}
";
    let (module, _) = build(text).unwrap();
    assert_eq!(module.states.len(), 4);
    assert_eq!(App::new(text).does("all"), "208 42 41");
}

fn wrong(text: &str) -> String {
    build(text)
        .err()
        .unwrap_or_else(|| panic!("no mistake in {text}"))
}

#[test]
fn a_bug_is_a_mistake_of_the_build() {
    let cases = [
        (
            "let rows = [1, 2]\nlet last = rows[2]\nlet more = [last]\nfn main() -> int { more[0] }",
            "app:2:12: E095: The build can't work out `last`: There is no item at this place of a list",
        ),
        // Also when nothing uses it.
        (
            "fn part(n: int) -> int { div(1, n) }\nlet none = part(0)",
            "app:1:26: E095: The build can't work out `none`: ",
        ),
        (
            "fn again(n: int) -> [int] {\n  var all = [n]\n  while true { all[0] += 1 }\n  return all\n}\nlet none = again(0)",
            "E095: The build can't work out `none`: It ran for too long",
        ),
        // The place is the rule, because one `let` can make many.
        (
            "type Span { from: int, to: int, rule to > from, \"Ends \\\"too\\\" early\" }\nlet ALL = [Span { from: 1, to: 2 }, Span { from: 2, to: 2 }]",
            "app:1:33: E095: The build can't work out `ALL`: A rule of `Span` is broken: Ends \\\"too\\\" early",
        ),
    ];
    for (text, want) in cases {
        let got = wrong(text);
        assert!(got.contains(want), "{text}\ngave {got}\nnot  {want}");
        assert_eq!(got.matches("E095").count(), 1, "{got}");
    }
}
