//! Effects that nobody waits for, and the ones whose work is done in Drip.

use drip_code::border::{APP, Interpreter, Value};
use drip_code::needs::without_hosts;
use drip_compiler::typed::DeclKind;
use drip_compiler::{GAVE, Source, build_for, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 1_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

const TRACK: &str = r#"
pub type Item { name: text, count: int = 1 }
pub fn set(item: Item, count: int) { item.count = count }
pub effect Track { event(name: text, items: [Item])  flush() -> nil  id() -> text! }
"#;

/// Keeps what it's told, and sends it with another effect.
const IN_DRIP: &str = r#"
use track
effect Net { send(what: text) -> nil }
answer Track {
  event(name: text, items: [track.Item]) {
    for item in items { track.set(item, item.count + 100) }
    Net.send("{name} {items.sum(.count)}")
  }
  flush() -> nil { Net.send("flush") }
  id() -> text! { return "from Drip" }
}
"#;

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// The app of a test, and the calls that nobody answered yet.
struct App {
    live: Live<Vm>,
    said: Said,
    calls: Vec<u64>,
}

impl App {
    /// The files `main` and those plugins.
    fn new(main: &str, plugins: &[(&str, &str)]) -> App {
        let mut sources = vec![Source {
            name: "main",
            text: main,
            plugin: false,
        }];
        sources.extend(plugins.iter().map(|&(name, text)| Source {
            name,
            text,
            plugin: true,
        }));
        let checked = check(&sources);
        let app = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let is_main = |kind: &DeclKind| matches!(kind, DeclKind::Fn(_));
        let main = app.decls.iter();
        let main = main
            .clone()
            .position(|it| it.name == "main" && is_main(&it.kind));
        let built = build_for(&app, &[main.unwrap()], &|_, _| true);
        let built = built.unwrap_or_else(|all| panic!("{all:?}"));
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module, None, &mut said);
        let start = live.vm.name("main.main()");
        live.event(&mut said, APP, start, vec![]);
        App {
            live,
            said,
            calls: vec![],
        }
    }

    /// What it asked and told since the last time.
    fn said(&mut self) -> Vec<String> {
        let mut lines = vec![];
        for out in std::mem::take(&mut self.said.0) {
            let (word, effect, inputs) = match out {
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => {
                    self.calls.push(call);
                    ("ask", effect, inputs)
                }
                Out::Tell { effect, inputs } => ("tell", effect, inputs),
                Out::Refused => panic!("something was refused"),
                _ => continue,
            };
            let inputs: Vec<String> = inputs.iter().map(shown).collect();
            // Kotlin gets the name without `tell`.
            let name = without_hosts(self.live.vm.text(effect)).0;
            lines.push(format!("{word} {name} {}", inputs.join(" ")));
        }
        lines
    }

    /// Answers the oldest call without a value.
    fn answer(&mut self) -> Vec<String> {
        let call = self.calls.remove(0);
        self.live.answer(&mut self.said, call, vec![]);
        self.said()
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::Text(it) => it.clone(),
        Value::Int(it) => it.to_string(),
        Value::List(all) | Value::Record(all) => {
            format!("[{}]", all.iter().map(shown).collect::<Vec<_>>().join(" "))
        }
        other => format!("{other:?}"),
    }
}

const MAIN: &str = r#"
use track
state seen = 0
fn main() {
  let item = track.Item { name: "a" }
  Track.event("one", items: [item])
  track.set(item, 5)
  Track.event("two", items: [item, item])
  seen = item.count
  Track.flush()
  Track.event("three {seen}", items: [])
}
"#;

#[test]
fn nobody_waits_for_what_is_told() {
    let mut app = App::new(MAIN, &[("track", TRACK)]);
    // Both are out before the first pause, each with what the record held where it was told.
    assert_eq!(
        app.said(),
        [
            "tell track.Track.event one [[a 1]]",
            "tell track.Track.event two [[a 5] [a 5]]",
            "ask track.Track.flush ",
        ]
    );
    assert_eq!(app.answer(), ["tell track.Track.event three 5 []"]);
}

#[test]
fn an_answer_in_drip_gets_copies_one_after_the_other() {
    let mut app = App::new(MAIN, &[("track", TRACK), ("own_track", IN_DRIP)]);
    // The call of `flush` waits like any other, and the first `event` is on its way meanwhile.
    assert_eq!(
        app.said(),
        [
            "ask own_track.Net.send flush",
            "ask own_track.Net.send one 101"
        ]
    );
    // The app goes on. Its record is still what it was, so `seen` is 5.
    assert!(app.answer().is_empty());
    // The next one begins when the one before is done.
    assert_eq!(app.answer(), ["ask own_track.Net.send two 210"]);
    assert_eq!(app.answer(), ["ask own_track.Net.send three 5 0"]);
}

#[test]
fn what_a_bug_took_back_was_never_told() {
    let main = r#"
use track
state all: [int] = []
fn main() {
  Track.event("one", items: [])
  wait(1s)
  Track.event("two", items: [])
  all[3] = 1
}
"#;
    let mut app = App::new(main, &[("track", TRACK)]);
    assert_eq!(
        app.said(),
        ["tell track.Track.event one []", "ask wait 1000"]
    );
    assert!(app.answer().is_empty());
}

#[test]
fn a_default_counts_when_nobody_else_answers() {
    let with_default = format!(
        "{TRACK}\neffect Say {{ it(what: text) }}\nanswer Track {{\n  event(name: text, items: [Item]) {{ Say.it(\"default {{name}}\") }}\n  flush() -> nil {{ }}\n  id() -> text! {{ return \"default\" }}\n}}\n"
    );
    let main = r#"
use track
fn main() {
  let id = Track.id() else { return }
  Track.event(id, items: [])
}
"#;
    let mut app = App::new(main, &[("track", &with_default)]);
    assert_eq!(app.said(), ["tell track.Say.it default default"]);
    let mut app = App::new(main, &[("track", &with_default), ("own_track", IN_DRIP)]);
    assert_eq!(app.said(), ["ask own_track.Net.send from Drip 0"]);
    let picks = format!("{main}answer Track with track\n");
    let mut app = App::new(&picks, &[("track", &with_default), ("own_track", IN_DRIP)]);
    assert_eq!(app.said(), ["tell track.Say.it default default"]);
}

#[test]
fn a_test_sees_what_was_told() {
    let text = format!(
        "{TRACK}\n{}",
        r#"
fn f() { Track.event("a", items: [])  Track.event("b", items: []) }
test "nobody has to answer it" {
  f()
  check(calls(Track.event) == 2)
}
test "an answer changes nothing" {
  answer(Track.event, nil)
  f()
  check(calls(Track.event) == 2)
}
"#
    );
    let sources = [Source {
        name: "main",
        text: &text,
        plugin: false,
    }];
    let checked = check(&sources);
    let app = checked
        .app
        .unwrap_or_else(|| panic!("{:?}", checked.errors));
    let tests = app.decls.iter().enumerate();
    let tests = tests.filter(|(_, it)| matches!(it.kind, DeclKind::Test(_)));
    let tests: Vec<usize> = tests.map(|(id, _)| id).collect();
    let mut built = build_to_run(&app, &tests).unwrap_or_else(|all| panic!("{all:?}"));
    let starts: Vec<String> = built.runs.iter().map(|run| run.start.clone()).collect();
    for (id, start) in tests.iter().zip(starts) {
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        let start = live.vm.name(&start);
        live.event(&mut said, APP, start, vec![]);
        let gave = said.0.iter().find_map(|out| match out {
            Out::Start { effect, inputs, .. } if live.vm.text(*effect) == GAVE => Some(inputs),
            _ => None,
        });
        // It never paused, so it's over at once.
        let gave = gave.unwrap_or_else(|| panic!("{:?}", said.0));
        assert!(built.failed(*id, gave).is_none(), "{gave:?}");
    }
}

/// Two accounts, and an answer in Drip that needs the network. `Net.next` gives the test its turns.
const SYNC: &str = r#"
pub effect Sync { note(id: int)  fails() -> nil! }
effect Net { send(id: int) -> nil }
state sent = ""
pub fn all() -> text { return sent }
answer Sync {
  note(id: int) {
    sent = "{sent} {id}"
    Net.send(id)
    sent = "{sent} {id * 10}"
  }
  fails() -> nil! { fail(.Offline) }
}
"#;

const ACCOUNTS: &str = r#"
use sync
effect Turn { next(what: text) -> nil }
scope Account(key id: text) { state count = 0 }
"#;

fn with_sync(main: &str) -> App {
    App::new(&format!("{ACCOUNTS}{main}"), &[("sync", SYNC)])
}

#[test]
fn it_starts_only_when_the_event_went_well_up_to_there() {
    for ends in ["all[3] = 1", "Sync.fails() else undo"] {
        let mut app = with_sync(&format!(
            r#"
state all: [int] = []
fn main() {{
  Sync.note(1)
  Turn.next("a")
  Sync.note(2)
  {ends}
}}
"#
        ));
        // The first one is on its way before the event pauses.
        let first = ["ask main.Turn.next a", "ask sync.Net.send 1"];
        assert_eq!(app.said(), first, "{ends}");
        app.answer();
        assert!(app.answer().is_empty(), "{ends}");
        assert!(app.calls.is_empty(), "the second one never starts: {ends}");
    }
}

#[test]
fn an_undo_in_it_takes_back_only_its_own() {
    for ends in [
        "Net.try(id) else undo",
        "Net.wait()  let xs = [1]  sent = \"{xs[id]}\"",
    ] {
        let sync = format!(
            r#"
pub effect Sync {{ note(id: int) }}
effect Net {{ try(id: int) -> nil!  wait() -> nil }}
state sent = ""
pub fn all() -> text {{ return sent }}
answer Sync {{
  note(id: int) {{
    sent = "{{sent}} {{id}}"
    if id == 2 {{ {ends} }}
  }}
}}
"#
        );
        let main = format!(
            r#"{ACCOUNTS}
state mine = 0
fn main() {{
  mine = 7
  Sync.note(1)
  Sync.note(2)
  Turn.next("a")
  Turn.next("{{mine}} {{sync.all()}}")
}}
"#
        );
        let mut app = App::new(&main, &[("sync", &sync)]);
        assert_eq!(app.said().len(), 2, "{ends}");
        // The network fails, or the bug comes after its pause.
        let failed = if ends.contains("undo") {
            let message = Value::Text(String::new());
            vec![Value::Bool(true), Value::Int(0), Value::Nil, message]
        } else {
            vec![]
        };
        app.live.answer(&mut app.said, app.calls[1], failed);
        app.live.answer(&mut app.said, app.calls[0], vec![]);
        let left = if ends.contains("undo") { " 1" } else { " 1 2" };
        assert_eq!(
            app.said(),
            [format!("ask main.Turn.next 7 {left}")],
            "{ends}"
        );
    }
}

#[test]
fn it_ends_when_the_scope_that_told_it_closes() {
    // Told in the scope, by a function outside of it that one inside calls, and in a part.
    for tells in [
        "Sync.note(id)",
        "helps(id)",
        "let a, b = together(part(id), part(id + 1)) else { return }",
    ] {
        let mut app = with_sync(&format!(
            r#"
fn helps(id: int) {{ Sync.note(id) }}
fn part(id: int) -> nil! {{ Sync.note(id) }}
pub fn tell(id: int) in Account {{ count += 1  {tells} }}
fn main() {{
  let first = Account.open("a")
  first.tell(1)
  Turn.next("a")
  Account.open("b").tell(5)
  Sync.note(8)
  Turn.next(sync.all())
}}
"#
        ));
        assert_eq!(
            app.said(),
            ["ask main.Turn.next a", "ask sync.Net.send 1"],
            "{tells}"
        );
        // What waited for the first account is over, and what it told after that never starts.
        assert_eq!(
            app.answer(),
            ["ask main.Turn.next  1", "ask sync.Net.send 5"],
            "{tells}"
        );
        // Nobody waits for that call any more.
        assert!(app.answer().is_empty(), "{tells}");
    }
}

#[test]
fn an_event_that_closes_its_scope_ends_what_it_told_there() {
    let mut app = with_sync(
        r#"
pub fn out() in Account { Sync.note(1)  Account.close() }
fn main() {
  let account = Account.open("a")
  account.out()
  Sync.note(2)
}
"#,
    );
    // The app told the second one, and is still there.
    assert_eq!(app.said(), ["ask sync.Net.send 2"]);
}

#[test]
fn an_error_in_it_is_handled_or_it_does_not_build() {
    let sync = r#"
pub effect Sync { note(id: int) }
effect Net { try(id: int) -> nil! }
answer Sync { note(id: int) { Net.try(id) } }
"#;
    let source = |name, text, plugin| Source { name, text, plugin };
    let checked = check(&[
        source("main", "use sync\nfn main() { Sync.note(1) }", false),
        source("sync", sync, true),
    ]);
    let codes: Vec<&str> = checked.errors.iter().map(|it| &*it.code).collect();
    assert_eq!(codes, ["E014"], "{:?}", checked.errors);
}

#[test]
fn the_engine_can_start_what_hears_of_a_bug() {
    let crash = r#"
effect Send { it(what: text) }
answer Bugs { found(bug: text, release: text) { Send.it("{release}: {bug}") } }
"#;
    let mut app = App::new("fn main() { }", &[("crash", crash)]);
    let start = app.live.vm.name("answer Bugs.found");
    let inputs = ["Range 1:2", "3-1f0c"].map(|it| Value::Text(it.into()));
    app.live.on(&mut app.said, APP, start, inputs.to_vec());
    assert_eq!(app.said(), ["tell crash.Send.it 3-1f0c: Range 1:2"]);
    // An app can tell of something itself, and an effect of its own can have the same name.
    let main = r#"
effect Bugs { found(bug: text, release: text) }
fn main() { Bugs.found("mine", release: "") }
"#;
    let mut app = App::new(main, &[("crash", crash)]);
    assert_eq!(app.said(), ["tell main.Bugs.found mine "]);
    let mut app = App::new(
        "fn main() { Bugs.found(\"mine\", release: \"1\") }",
        &[("crash", crash)],
    );
    assert_eq!(app.said(), ["tell crash.Send.it 1: mine"]);
}

const ENDLESS: &str = r#"
use sync
effect Turn { next(what: text) -> nil }
fn main() {
  Sync.note(1)
  Turn.next("a")
  Sync.note(2)
  Turn.next("b")
  Turn.next(if sync.worked() { "well" } else { "nothing" })
}
"#;

/// Scripts that set each other off without ever waiting for something from outside. The app goes on after each.
#[test]
fn what_would_go_on_for_ever_ends_with_a_bug() {
    // An answer can't tell itself, because the build refuses that (E088). But a value or a source can stand in between.
    let by_itself = "on change(sent) { Sync.note(sent) }";
    let source = "\
type Item { key id: int }
source all: [Item] = next()
fn next() -> [Item]! { [Item { id: sent }] }
fn ask() { all.refresh() }
on all.changed { sent += 1  all.refresh() }";
    // Two sources of which each fetches the other one again.
    let two = "\
type Item { key id: int }
source ones: [Item] = next()
source others: [Item] = next()
fn next() -> [Item]! {
  sent += 1
  return [Item { id: sent }]
}
fn ask() { ones.refresh() }
on ones.changed { others.refresh() }
on others.changed { ones.refresh() }";
    // The same with a value between them.
    let between = "\
type Item { key id: int }
source ones: [Item] = next()
state turn = 0
fn next() -> [Item]! { [Item { id: sent }] }
fn ask() { ones.refresh() }
on ones.changed { turn += 1  sent += 1 }
on change(turn) { Sync.note(turn) }";
    for (more, asks) in [
        (by_itself, ""),
        (source, "ask()"),
        (two, "ask()"),
        (between, "ask()"),
    ] {
        let sync = format!(
            r#"
pub effect Sync {{ note(n: int) }}
answer Sync {{ note(n: int) {{ sent += 1  {asks} }} }}
state sent = 0
{more}
pub fn worked() -> bool {{ sent > 0 }}
"#
        );
        let mut app = App::new(ENDLESS, &[("sync", &sync)]);
        assert_eq!(app.said(), ["ask main.Turn.next a"], "{sync}");
        assert_eq!(app.answer(), ["ask main.Turn.next b"], "{sync}");
        assert_eq!(app.answer(), ["ask main.Turn.next well"], "{sync}");
    }
}

#[test]
fn answers_in_drip_receive_only_the_prefix_they_name() {
    let plugin = r#"
pub effect Mail {
  send(name: text, copy: text = "")
  read(name: text, copy: text = "") -> text
}
effect See { name(value: text) }
answer Mail {
  send(name: text) { See.name(name) }
  read(name: text) -> text { "read {name}" }
}
"#;
    let mut app = App::new(
        r#"use mail
fn main() { Mail.send(Mail.read("one", copy: "two"), copy: "three") }"#,
        &[("mail", plugin)],
    );
    assert_eq!(app.said(), ["tell mail.See.name read one"]);
}

/// What a look and the settings have in the file of the language is what the engine knows, in that order. Their places are their numbers.
#[test]
fn the_engine_knows_each_look_and_setting() {
    use drip_code::told::{FIELDS, WHENS, is_look};
    let language = include_str!("../src/language.drip");
    let fields = |name: &str| -> Vec<&str> {
        let from = language
            .find(&format!("type {name} {{"))
            .unwrap_or_else(|| panic!("no {name}"));
        let body = language[from..]
            .split_once('{')
            .unwrap()
            .1
            .split("\n}")
            .next()
            .unwrap();
        let lines = body.lines().map(|it| it.split("//").next().unwrap());
        let names = lines
            .flat_map(|it| it.split(", "))
            .filter_map(|it| it.split_once(':'));
        names
            .map(|it| it.0.trim())
            .filter(|it| it.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
            .collect()
    };
    let own = FIELDS.iter().filter(|it| is_look(it.id));
    let mut want: Vec<&str> = own.map(|it| it.name).collect();
    let mut look = fields("Look");
    want.sort_unstable();
    look.sort_unstable();
    assert_eq!(look, want);
    assert_eq!(fields("Whens"), WHENS);
}

/// A module leaves out a setting that is as usual, so an app in the field takes its own. Another usual value needs another setting.
#[test]
fn settings_keep_what_is_usual() {
    use drip_code::settings::{MB, Settings};
    let usual: Vec<(&str, u32)> = Settings::default()
        .fields()
        .iter()
        .map(|it| (it.0, it.1))
        .collect();
    let want = [
        ("memory", 128 * MB),
        ("memory warn at", 75),
        ("memory lower", 1),
        ("saved", 32 * MB),
        ("saved each", MB),
        ("saved warn at", 28 * MB),
        ("workers", 0),
        ("workers memory", 64 * MB),
        ("workers waiting", 64),
        ("script steps", 100_000_000),
        ("source kept", 32),
        ("display width", 0),
        ("display limit", 15),
        ("updates after", 3000),
        ("updates every", 1_800_000),
        ("updates on_leave", 0),
        ("updates ready_wait", 15_000),
    ];
    assert_eq!(usual, want);
}

fn describe_module_type(module: &drip_code::Checked, id: u16, depth: usize) -> String {
    use drip_code::Type;
    if depth > 6 {
        return "...".into();
    }
    match &module.types[id as usize] {
        Type::Int => "int".into(),
        Type::Num => "num".into(),
        Type::Bool => "bool".into(),
        Type::Text => "text".into(),
        Type::List(of) => format!("[{}]", describe_module_type(module, *of, depth + 1)),
        Type::Map(k, v) => format!(
            "[{}:{}]",
            describe_module_type(module, *k, depth + 1),
            describe_module_type(module, *v, depth + 1)
        ),
        Type::Record(rec) => {
            let r = &module.records[*rec as usize];
            let fields: Vec<String> = r
                .fields
                .iter()
                .map(|&f| describe_module_type(module, f, depth + 1))
                .collect();
            let short = r.name.split_whitespace().next().unwrap_or("");
            if short.is_empty() {
                format!("{{{}}}", fields.join(","))
            } else {
                format!("{short}{{{}}}", fields.join(","))
            }
        }
        Type::Opt(of) => format!("{}?", describe_module_type(module, *of, depth + 1)),
        Type::Scope(s) => format!("scope({s})"),
        Type::Func(f) => {
            let v = &module.values[*f as usize];
            let ins: Vec<String> = v
                .inputs
                .iter()
                .map(|&t| describe_module_type(module, t, depth + 1))
                .collect();
            let outs: Vec<String> = v
                .results
                .iter()
                .map(|&t| describe_module_type(module, t, depth + 1))
                .collect();
            format!("fn({})->({})", ins.join(","), outs.join(","))
        }
    }
}

fn describe_effect_wire(module: &drip_code::Checked, eff: &drip_code::Effect) -> String {
    let kind = if eff.tells { "tell" } else { "ask" };
    let inputs: Vec<String> = eff
        .inputs
        .iter()
        .map(|&t| describe_module_type(module, t, 0))
        .collect();
    let results: Vec<String> = eff
        .results
        .iter()
        .map(|&t| describe_module_type(module, t, 0))
        .collect();
    format!("{kind}({})->({})", inputs.join(","), results.join(","))
}

/// An app that tells the engine everything there is. What it tells has to be what the engine reads by [`drip_code::told`], and what it asks
/// for keeps its form.
#[test]
fn everything_is_told_as_the_engine_reads_it() {
    use drip_code::needs::{WORKER, WORKER_GAVE, without_hosts};
    use drip_code::told::{THINGS, misfit};
    use drip_engine::live::own_effects;
    use std::collections::{BTreeMap, BTreeSet};

    let plugin = r#"
pub type JobSpec { name: text, run: () -> nil! }
pub word fn job(name: text, run: () -> nil!) -> JobSpec { JobSpec { name, run } }

pub type Pipe { }
pub effect Ping {
  on heard: text
  on beat: num
  open<T>(run: (Pipe) -> T!) -> T!
}
pub view NativeLeaf(title: text) {
  phone("Leaf", title: title)
}
pub view NativeBox(title: text, content: view) {
  phone("Box", title: title) { content() }
}
"#;

    let main = r#"
use ext

job BackgroundWork() {
  if false { fail(.Offline) }
}

view CustomBadge(label: text) {
  text(label)
}
view Secret(it: private text) { text(it) }

theme Alt {
  colors { accent: #2563EB }
  space { small: 8 }
  corners { card: 16 }
  fonts { body: font("Sans", 14) }
  view badge(label: text) { CustomBadge(label) }
}

look column.card_style {
  pad: 8
}

fn tint(u: num, v: num, base: Color) -> Color { base }
fn pack(area: Area) -> Placed { Placed { size: area.room ?? 0.0, parts: [] } }
worker fn compute(x: int) -> int { x + 1 }
fn expensive(xs: [int]) -> int {
  var total = 0
  for x in xs { total += x }
  return total
}

state count = 0
state items = [1, 2, 3]
state page_at = 0
state open_sheet = false
state query = ""
state msg = ""

on every(10s) { count += 1 }

behavior WearsLook() {
  look { opacity: 0.9 }
}

view KeptChild(n: int) {
  let total = expensive(items)
  text("{total + n}")
}

screen Modal() -> bool over dialog {
  column {
    text("Confirm")
    button("Yes") { back(true) }
  }
}

screen Other() {
  column {
    text("Other")
    button("Back") { back() }
  }
}

screen Home() {
  let scroller = scrolled()
  on open {
    log("opened")
    span("work") {
      wait(10ms)
      let res = compute(1)
      count = res
    }
    always { count = 0 }
    let drawn = still(Secret("1234"), width: 40, height: 20) else { return }
    log(drawn.words)
    let shot = capture("m") else { return }
    log(shot.words)
    let size = measure("hello", width: 100)
    log("{size.lines}")
    wait(until: count >= 0)
    exclusive("job") {
      Display.use(.Compact)
      scroller.show("m", at: .Start)
      scroller.show("m", at: .Start, inset: 24)
      Ping.open() { pipe => log("opened") } else { return }
    }
  }
  on every(5s) { count += 1 }
  on change(count) { log("{count}") }
  on Ping.heard { text_val => msg = text_val }
  on scroller.past(50) { _ => toast("past") }
  let away = slip(74)
  on scroller.turned { _ =>
    toast("turned")
    away.show()
  }
  on scroller.first { _ => toast("first") }
  on back { toast("back") }

  themed(Alt) {
    pull_to_refresh(false, () => { count += 1 }) {
      scroll(scroll: scroller) {
        column(.card_style, mark: "m") {
          WearsLook()
          KeptChild(count, pad: 4)
          badge("b")
          row {
            box(fill: shader(tint, base: #2563EB, else: #2563EB)) {
              says(.Button, "Tap")
              tap { count += 1 }
              tap_at { spot => msg = "{spot.x}" }
              touch(down: spot => { msg = "{spot.x}" }, up: spot => { msg = "{spot.y}" })
              tap_twice { spot => msg = "{spot.x}" }
              action("Act") { count += 1 }
              takes { words => msg = words }
              text("hello")
              counting(count)
            }
            box {
              carry("copy")
              strokes { _ => return }
              text("drag")
            }
            card {
              hold { count += 1 }
              paragraph {
                text("hi ")
                link("open") { go(Other()) }
              }
            }
            stack {
              space(4)
              icon("star")
              image(picture("logo"))
              tooltip("Tip") {
                button("Ask") {
                  let ok = ask(Modal()) else { return }
                  if ok { toast("yes") }
                }
              }
              input(query, hint: "Search") { next => query = next }
            }
          }
          grid(2) {
            for item in ["a", "b"] {
              text(item)
            }
          }
          scroll(across: true, clip_cross: false) { text("over") }
          list(["x", "y"], scroll: scroller) { item => text(item) }
          pager(["p1", "p2"], page_at, next => { page_at = next }) { item => text(item) }
          zoom(3.0) { text("z") }
          box(move_y: Ping.beat.follow([0: 0, 90: 1])) { text("beats") }
          canvas("Chart", width: 40, height: 40) { w, h => [
            circle(w / 2, h / 2, 10, fill: #2563EB)
            joined(svg_path("M0 0h10v10z"), [.And(svg_path("M5 5h10v10z"))], fill: #2563EB)
          ] }
          labels(at: (w, h) => [anchor(w / 2, h / 2, across: .Center, down: .Center)]) { text("L") }
          arranged(pack, pack) { text("A") }
          NativeLeaf("leaf")
          NativeBox("box") { text("inside") }
          behind_bars {
            let area = edges()
            column {
              in_sight()
              text("{area.top}")
            }
          }
          sized(width: 80, height: 40) { width, height => text("{width}") }
          box(width: 60, height: 60) {
            clipped(by: (width, height) => [.Move(0, 0), .Line(width, height), .Close])
            text("cut")
          }
          sheet(open_sheet, () => { open_sheet = false }) { text("sheet") }
        }
      }
    }
  }
}

fn main() {
  Alt.use()
  open(Home())
}
"#;

    let sources = [
        Source {
            name: "main",
            text: main,
            plugin: false,
        },
        Source {
            name: "ext",
            text: plugin,
            plugin: true,
        },
    ];
    let checked = check(&sources);
    let app = checked
        .app
        .unwrap_or_else(|| panic!("check errors: {:?}", checked.errors));
    let main_id = app
        .decls
        .iter()
        .position(|d| d.file == 0 && d.name == "main")
        .expect("main fn");
    let built = drip_compiler::build_for(&app, &[main_id], &|_, _| true)
        .unwrap_or_else(|e| panic!("build: {e:?}"));

    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut told = BTreeSet::new();
    for eff in &built.module.effects {
        let (raw, _) = without_hosts(&eff.name);
        if eff.tells {
            told.insert(raw.to_string());
            continue;
        }
        let key = if raw.starts_with(WORKER) || raw == WORKER_GAVE {
            "worker".to_string()
        } else {
            raw.to_string()
        };
        seen.entry(key)
            .or_default()
            .insert(describe_effect_wire(&built.module, eff));
    }
    assert_eq!(misfit(&built.module), None);
    let things: BTreeSet<String> = THINGS.iter().map(|it| it.name.to_string()).collect();
    assert_eq!(told, things);

    let asked = own_effects().filter(|name| !things.contains(*name));
    let actual: Vec<(&str, Vec<&str>)> = asked
        .map(|name| {
            let forms = seen.get(name);
            let forms = forms.unwrap_or_else(|| panic!("the app has to ask for `{name}`"));
            (name, forms.iter().map(String::as_str).collect())
        })
        .collect();
    let mut actual = actual;
    actual.sort();
    let want: [(&str, Vec<&str>); 11] = [
        ("every", vec!["ask(int,text)->()"]),
        ("lock.take", vec!["ask(text)->(bool)"]),
        ("screen.answer", vec!["ask()->({bool,bool})"]),
        (
            "screen.captured",
            vec![
                "ask()->(StillDrawn{text,text,text,[StillSpot{text,text,Spot{num,num,num,num}}]})",
            ],
        ),
        ("text.measured", vec!["ask()->(TextSize{num,num,int})"]),
        ("wait", vec!["ask(int)->()"]),
        ("wait.until", vec!["ask(bool)->()"]),
        ("word.done", vec!["ask()->()"]),
        ("word.failed", vec!["ask(text)->()"]),
        ("worker", vec!["ask(int)->()", "ask(int)->(int)"]),
        (
            "screen.drawn_still",
            vec![
                "ask()->(StillDrawn{text,text,text,[StillSpot{text,text,Spot{num,num,num,num}}]})",
            ],
        ),
    ];
    let mut want = want.to_vec();
    want.sort();
    assert_eq!(actual, want);
}

/// The numbers of the cases that the engine reads are those of the language.
#[test]
fn the_engine_knows_every_case() {
    use drip_code::told::{Kind, field, thing};
    let language = include_str!("../src/language.drip");
    let cases = |name: &str| {
        let from = language
            .find(&format!("pub enum {name} {{"))
            .unwrap_or_else(|| panic!("no {name}"));
        let body = &language[from..];
        let body = &body[body.find('{').unwrap() + 1..body.find("\n}").unwrap_or(body.len())];
        let body = body.split_once('}').map_or(body, |it| it.0);
        let mut depth = 0;
        let mut names = body
            .lines()
            .map(|it| it.split("//").next().unwrap())
            .collect::<Vec<_>>()
            .join(",");
        names.retain(|it| {
            depth += i32::from(it == '(') - i32::from(it == ')');
            depth == 0
        });
        names.split(',').filter(|it| !it.trim().is_empty()).count()
    };
    for (part, input, name) in [
        ("draw.input", "keyboard", "Keyboard"),
        ("draw.input", "purpose", "Purpose"),
        ("draw.input", "enter", "Enter"),
        ("draw.image", "fit", "ImageFit"),
        ("draw.counting", "style", "NumberStyle"),
        ("draw.says", "role", "Role"),
        ("draw.drag", "way", "Way"),
    ] {
        let thing = thing(part).unwrap();
        let kind = thing.input(input).and_then(|it| thing.kind(it));
        assert_eq!(kind, Some(Kind::Case(cases(name) as u8)), "{name}");
    }
    let slot = |field: u16, slot: usize| drip_code::told::FIELDS[usize::from(field)].slots[slot];
    for (kind, name) in [
        (slot(field::WIDTH, 0), "Size"),
        (slot(field::SHADOW, 0), "Shadow"),
        (slot(field::ALIGN, 0), "Align"),
        (slot(field::JUSTIFY, 0), "Justify"),
        (slot(field::ENTER, 0), "Motion"),
        (slot(field::SCALE, 0), "Moving"),
        (slot(field::TRANSITION, 0), "Transition"),
        (slot(field::FILL, 2), "Brush"),
    ] {
        assert_eq!(kind, Kind::Case(cases(name) as u8), "{name}");
    }
}
