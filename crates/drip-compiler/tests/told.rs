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

/// Existing permanent IDs never shift or get reused, and every `Look`, `Whens`, `Settings` and `Op` item is registered.
/// Append new entries at the end of `drip_code::caps` with the next unused number.
/// Raise a capability's `meaning` version (from 1 to 2, ...) whenever an existing look, setting, mini-protocol or engine
/// effect keeps the same shape but changes its unit, default, order, grammar or behaviour.
#[test]
fn frozen_ids_and_per_capability_shapes_are_guarded() {
    use drip_code::caps::{
        ENGINE_EFFECT_DEPS, LOOK_IDS, MINI_PROTOCOLS, OP_DEFS, SETTING_IDS, WHENS_BITS, look_id,
        mini_protocol_version, parse_language_caps, setting_by_name, when_bit,
    };
    use drip_code::settings::Settings;
    use drip_engine::live::own_effects;

    let language = include_str!("../src/language.drip");
    let caps = parse_language_caps(language);

    // 1. Every `Look` field in `language.drip` has a permanent ID in `LOOK_IDS`.
    for (field, _) in &caps.look_fields {
        assert!(
            look_id(field).is_some(),
            "Look field `{field}` is missing from `drip_code::caps::LOOK_IDS`. Append it at the end with the next unused ID — never insert or reuse an ID."
        );
    }
    // 2. Every `Whens` condition in `language.drip` has a permanent bit in `WHENS_BITS`.
    for field in &caps.when_fields {
        assert!(
            when_bit(field).is_some(),
            "Whens condition `{field}` is missing from `drip_code::caps::WHENS_BITS`. Append it at the end with the next unused bit."
        );
    }
    // 3. Every `Settings` field has a permanent ID in `SETTING_IDS`.
    for (name, _, _, _) in Settings::default().fields() {
        assert!(
            setting_by_name(name).is_some(),
            "Setting `{name}` is missing from `drip_code::caps::SETTING_IDS`. Append it at the end with the next unused ID."
        );
    }
    // 4. Every engine-handled `own_effects()` entry has a binding in `ENGINE_EFFECT_DEPS`.
    for name in own_effects() {
        assert!(
            ENGINE_EFFECT_DEPS.iter().any(|it| it.0 == name),
            "Engine effect `{name}` is missing from `drip_code::caps::ENGINE_EFFECT_DEPS`. Add its binding there; if an existing effect changes meaning while keeping its shape, raise its number in `EFFECT_MEANINGS`."
        );
        assert!(
            caps.digests.contains_key(name),
            "Engine effect `{name}` produced no shape digest"
        );
    }
    // 5. Frozen prefix check: existing IDs/codes/bits must never shift or be reused.
    let op_prefix: Vec<(u8, &str)> = OP_DEFS[..100].iter().map(|it| (it.code, it.name)).collect();
    assert_eq!(
        drip_code::caps::digest64(
            &op_prefix
                .iter()
                .map(|(c, n)| format!("{c}:{n}"))
                .collect::<Vec<_>>()
                .join(",")
        ),
        drip_code::caps::digest64(
            "0:Int,1:IntK,2:Num,3:Bool,4:Text,5:Move,6:Take,7:Lend,8:AddI,9:SubI,10:MulI,11:DivI,12:RemI,13:AddIK,14:MulIK,15:RemIK,16:AddN,17:SubN,18:MulN,19:DivN,20:RemN,21:ToNum,22:Floor,23:ScaleN,24:MulAddN,25:EqI,26:LtI,27:LeI,28:EqN,29:LtN,30:LeN,31:EqT,32:LtT,33:EqR,34:Not,35:Jump,36:Back,37:JumpIf,38:JumpNot,39:JumpLtI,40:JumpLeI,41:JumpLtIK,42:Loop,43:Some,44:Nil,45:JumpNil,46:Call,47:Ret,48:Stop,49:New,50:NoRow,51:GetF,52:SetF,53:NewL,54:LenL,55:GetL,56:TryL,57:GetLF,58:Each,59:SumF,60:SetL,61:Push,62:Insert,63:Append,64:RemoveL,65:SortL,66:NewM,67:LenM,68:TryM,69:SetM,70:RemoveM,71:KeyM,72:Join,73:JoinL,74:LenT,75:IntT,76:NumT,77:FindT,78:CutT,79:SplitT,80:CharT,81:CodesT,82:ReadN,83:GetS,84:SetS,85:KeyS,86:Outer,87:Current,88:Open,89:Close,90:Ask,91:Single,92:Together,93:Undo,94:Quit,95:Forget,96:NewF,97:CallF,98:AddF,99:AddS"
        ),
        "Existing opcode numbers in `OP_DEFS` changed. Opcodes are permanent: append new ones at the end and never change an existing opcode's meaning."
    );
    let look_prefix: Vec<(u16, &str)> = LOOK_IDS[..45].iter().map(|it| (it.id, it.name)).collect();
    assert_eq!(
        look_prefix,
        [
            (0, "pad"),
            (1, "pad_x"),
            (2, "pad_y"),
            (3, "pad_start"),
            (4, "pad_end"),
            (5, "pad_top"),
            (6, "pad_bottom"),
            (7, "gap"),
            (8, "width"),
            (9, "height"),
            (10, "align"),
            (11, "justify"),
            (12, "fill"),
            (13, "gradient"),
            (14, "gradient_angle"),
            (15, "opacity"),
            (16, "blur"),
            (17, "corners"),
            (18, "corners_top"),
            (19, "corners_bottom"),
            (20, "corners_start"),
            (21, "corners_end"),
            (22, "corners_top_start"),
            (23, "corners_top_end"),
            (24, "corners_bottom_start"),
            (25, "corners_bottom_end"),
            (26, "border"),
            (27, "border_dash"),
            (28, "shadow"),
            (29, "clip"),
            (30, "ink"),
            (31, "font"),
            (32, "text_align"),
            (33, "lines"),
            (34, "enter"),
            (35, "exit"),
            (36, "transition"),
            (37, "scale"),
            (38, "move"),
            (39, "move_down"),
            (40, "rotate"),
            (41, "shared"),
            (42, "mark"),
            (43, "shader_fill"),
            (44, "dynamic_fill"),
        ],
        "Existing IDs in `LOOK_IDS` changed. IDs are permanent; append new fields at the end."
    );
    let when_prefix: Vec<(u8, &str)> = WHENS_BITS[..7].iter().map(|it| (it.bit, it.name)).collect();
    assert_eq!(
        when_prefix,
        [
            (0, "pressed"),
            (1, "focused"),
            (2, "selected"),
            (3, "disabled"),
            (4, "dark"),
            (5, "wide"),
            (6, "less_motion"),
        ],
        "Existing bits in `WHENS_BITS` changed. Bits are permanent; append new conditions at the end."
    );
    let setting_prefix: Vec<(u16, &str)> = SETTING_IDS[..13]
        .iter()
        .map(|it| (it.id, it.name))
        .collect();
    assert_eq!(
        setting_prefix,
        [
            (0, "memory"),
            (1, "memory warn at"),
            (2, "memory lower"),
            (3, "saved"),
            (4, "saved each"),
            (5, "saved warn at"),
            (6, "workers"),
            (7, "workers memory"),
            (8, "workers waiting"),
            (9, "script steps"),
            (10, "source kept"),
            (11, "display width"),
            (12, "display limit"),
        ],
        "Existing IDs in `SETTING_IDS` changed. IDs are permanent; append new settings at the end."
    );

    // 6. Fixed-example check for `Phone.language` 59-slot table mini-protocol.
    assert_eq!(mini_protocol_version("phone_table"), Some(1));
    assert!(!MINI_PROTOCOLS.is_empty());
    let default_table = language
        .lines()
        .find(|line| line.trim_start().starts_with("state phone_table = \""))
        .expect("default phone_table in language.drip");
    let raw = default_table.split('"').nth(1).expect("quoted phone_table");
    let slots: Vec<&str> = raw.split('|').collect();
    assert_eq!(
        slots.len(),
        59,
        "`phone_table` slot count changed; raise `phone_table` in `MINI_PROTOCOLS`"
    );
    assert_eq!(
        (
            slots[0], slots[1], slots[12], slots[13], slots[37], slots[44], slots[52]
        ),
        ("en", "0123456789", "1", "Jan", "Monday", "MMMM y", "Mon"),
        "`phone_table` slot meaning changed; raise `phone_table` in `MINI_PROTOCOLS`"
    );
}
