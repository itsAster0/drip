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
    use drip_code::settings::{MB, Settings};
    use drip_engine::live::own_effects;

    let language = include_str!("../src/language.drip");
    let caps = parse_language_caps(language);
    assert!(
        caps.fns
            .get("wait")
            .is_some_and(|sig| sig.contains("time: duration")),
        "`wait` must have its real signature from language.drip, got {:?}",
        caps.fns.get("wait")
    );
    assert!(
        caps.fns
            .get("lock_take")
            .is_some_and(|sig| sig.contains("name: text")),
        "`lock_take` must have its real signature from language.drip, got {:?}",
        caps.fns.get("lock_take")
    );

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
    let op_prefix: Vec<(u8, &str)> = OP_DEFS[..101].iter().map(|it| (it.code, it.name)).collect();
    assert_eq!(
        drip_code::caps::digest64(
            &op_prefix
                .iter()
                .map(|(c, n)| format!("{c}:{n}"))
                .collect::<Vec<_>>()
                .join(",")
        ),
        drip_code::caps::digest64(
            "0:Int,1:IntK,2:Num,3:Bool,4:Text,5:Move,6:Take,7:Lend,8:AddI,9:SubI,10:MulI,11:DivI,12:RemI,13:AddIK,14:MulIK,15:RemIK,16:AddN,17:SubN,18:MulN,19:DivN,20:RemN,21:ToNum,22:Floor,23:ScaleN,24:MulAddN,25:EqI,26:LtI,27:LeI,28:EqN,29:LtN,30:LeN,31:EqT,32:LtT,33:EqR,34:Not,35:Jump,36:Back,37:JumpIf,38:JumpNot,39:JumpLtI,40:JumpLeI,41:JumpLtIK,42:Loop,43:Some,44:Nil,45:JumpNil,46:Call,47:Ret,48:Stop,49:New,50:NoRow,51:GetF,52:SetF,53:NewL,54:LenL,55:GetL,56:TryL,57:GetLF,58:Each,59:SumF,60:SetL,61:Push,62:Insert,63:Append,64:RemoveL,65:SortL,66:NewM,67:LenM,68:TryM,69:SetM,70:RemoveM,71:KeyM,72:Join,73:JoinL,74:LenT,75:IntT,76:NumT,77:FindT,78:CutT,79:SplitT,80:CharT,81:CodesT,82:ReadN,83:GetS,84:SetS,85:KeyS,86:Outer,87:Current,88:Open,89:Close,90:Ask,91:Single,92:Together,93:Undo,94:Quit,95:Forget,96:NewF,97:CallF,98:AddF,99:AddS,100:Now"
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
            (38, "move_x"),
            (39, "move_y"),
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
    let setting_defaults: Vec<(u16, &str, u32)> = SETTING_IDS[..13]
        .iter()
        .zip(Settings::default().fields())
        .map(|(def, (name, value, _, _))| {
            assert_eq!(def.name, name);
            (def.id, def.name, value)
        })
        .collect();
    assert_eq!(
        setting_defaults,
        [
            (0, "memory", 128 * MB),
            (1, "memory warn at", 75),
            (2, "memory lower", 1),
            (3, "saved", 32 * MB),
            (4, "saved each", MB),
            (5, "saved warn at", 28 * MB),
            (6, "workers", 0),
            (7, "workers memory", 64 * MB),
            (8, "workers waiting", 64),
            (9, "script steps", 100_000_000),
            (10, "source kept", 32),
            (11, "display width", 0),
            (12, "display limit", 15),
        ],
        "A default in `Settings::default()` changed. Because default settings are omitted from module bytes, an older engine would use its own old default: raise `drip_code::FORMAT` or always send that setting in `Settings::custom_pairs()`."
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

/// Pins the lowered module-level wire signature of every internal engine effect (`own_effects()`).
/// If a lowering change alters slot count, order, or types while keeping the `language.drip` view/fn
/// signature the same, this test fails so you raise `EFFECT_MEANINGS` before updating the table.
#[test]
fn every_own_effect_wire_signature_is_pinned() {
    use drip_code::needs::{WORKER, WORKER_GAVE, without_hosts};
    use drip_engine::live::own_effects;
    use std::collections::{BTreeMap, BTreeSet};

    let plugin = r#"
pub type JobSpec { name: text, run: () -> nil! }
pub word fn job(name: text, run: () -> nil!) -> JobSpec { JobSpec { name, run } }

pub type Pipe { }
pub effect Ping {
  on heard: text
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
    wait(until: count >= 0)
    exclusive("job") {
      Display.use(.Compact)
      scroller.show("m", at: .Start)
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
              action("Act") { count += 1 }
              text("hello")
              counting(count)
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
          list(["x", "y"], scroll: scroller) { item => text(item) }
          pager(["p1", "p2"], page_at, next => { page_at = next }) { item => text(item) }
          zoom(3.0) { text("z") }
          canvas("Chart", width: 40, height: 40) { w, h => [circle(w / 2, h / 2, 10, fill: #2563EB)] }
          labels(at: (w, h) => [anchor(w / 2, h / 2, across: .Center, down: .Center)]) { text("L") }
          arranged(pack, pack) { text("A") }
          NativeLeaf("leaf")
          NativeBox("box") { text("inside") }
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
    for eff in &built.module.effects {
        let (raw, _) = without_hosts(&eff.name);
        let key = if raw.starts_with(WORKER) || raw == WORKER_GAVE {
            "worker".to_string()
        } else {
            raw.to_string()
        };
        seen.entry(key)
            .or_default()
            .insert(describe_effect_wire(&built.module, eff));
    }

    let own: BTreeSet<&str> = own_effects().collect();
    let missing: Vec<&str> = own
        .iter()
        .copied()
        .filter(|name| !seen.contains_key(*name))
        .collect();
    assert!(
        missing.is_empty(),
        "every own_effects() entry must be exercised by this test; missing: {missing:?}"
    );

    let mut actual: Vec<(String, Vec<String>)> = own
        .iter()
        .map(|&name| {
            let sigs: Vec<String> = seen[name].iter().cloned().collect();
            (name.to_string(), sigs)
        })
        .collect();
    actual.sort();

    const EXPECTED: &[(&str, &[&str])] = &[
        ("always.begins", &["tell(fn()->())->()"]),
        ("always.ends", &["tell()->()"]),
        ("close", &["tell(int)->()"]),
        ("display.size", &["tell(int)->()"]),
        (
            "draw.above",
            &[
                "tell(int,int,fn()->(),bool,num,int,int)->()",
                "tell(int,int,fn()->(),bool,num,int,num,int,int)->()",
            ],
        ),
        ("draw.action", &["tell(int,int,text,fn()->())->()"]),
        ("draw.anchors", &["tell([Anchor{num,num,int,int}])->()"]),
        (
            "draw.arranged",
            &[
                "tell(int,int,fn(Area{bool,num,num,[Piece{num,num,num,bool,num,bool,num,num,num}]})->(),fn(Area{bool,num,num,[Piece{num,num,num,bool,num,bool,num,num,num}]})->(),text)->()",
            ],
        ),
        (
            "draw.box",
            &[
                "tell(int,int)->()",
                "tell(int,int,int,int,num,int,int,num)->()",
                "tell(int,int,int,int,num,int,int,num,int,int)->()",
                "tell(int,int,int,int,num,text)->()",
                "tell(int,int,int,text)->()",
            ],
        ),
        (
            "draw.button",
            &["tell(int,int,text,bool,text,fn()->())->()"],
        ),
        (
            "draw.canvas",
            &["tell(int,int,text,fn(num,num)->(),text,int,int,num,int,int,num)->()"],
        ),
        ("draw.card", &["tell(int,int)->()"]),
        (
            "draw.column",
            &["tell(int,int)->()", "tell(int,int,int,text)->()"],
        ),
        (
            "draw.counting",
            &["tell(int,int,num,int,bool,int,bool,num,bool,text)->()"],
        ),
        ("draw.drag", &["tell(int,int,int,text,bool,num,bool)->()"]),
        (
            "draw.dressed",
            &["tell(int,int,int)->()", "tell(int,int,int,int,num)->()"],
        ),
        ("draw.end", &["tell()->()"]),
        ("draw.grid", &["tell(int,int,int)->()"]),
        ("draw.hold", &["tell(int,int,fn()->())->()"]),
        ("draw.holder", &["tell(int,int,text,text,text)->()"]),
        ("draw.icon", &["tell(int,int,text,text)->()"]),
        ("draw.image", &["tell(int,int,text,text,int)->()"]),
        (
            "draw.input",
            &[
                "tell(int,int,text,int,text,bool,int,int,bool,bool,int,bool,bool,text,fn()->(),fn()->(),fn()->(),fn(text)->(),bool,bool,bool)->()",
            ],
        ),
        ("draw.item", &["tell(text)->()"]),
        ("draw.labels", &["tell(int,int,fn(num,num)->(),text)->()"]),
        ("draw.link", &["tell(int,int,text,fn()->())->()"]),
        (
            "draw.list",
            &["tell(int,int,[text],fn(text)->(),text,int,text,int)->()"],
        ),
        ("draw.loop", &["tell(int)->()"]),
        (
            "draw.pages",
            &["tell(int,int,int,fn(int)->(),bool,bool,int,int,num,num,int,num,int,num)->()"],
        ),
        ("draw.paragraph", &["tell(int,int)->()"]),
        ("draw.phone", &["tell(int,int,text,text,text)->()"]),
        ("draw.placed", &["tell(Placed{[Place{num,num}],num})->()"]),
        ("draw.private", &["tell()->()"]),
        ("draw.row", &["tell(int,int)->()"]),
        (
            "draw.says",
            &["tell(int,int,int,text,text,bool,bool,bool)->()"],
        ),
        ("draw.scroll", &["tell(int,int,bool,int)->()"]),
        (
            "draw.shapes",
            &[
                "tell([Figure{int,num,num,num,num,num,[{int,num,num,num,num,num,num}]?,Brush{int,int,num,num,num,num,[int]?,[num]?,text}?,Brush{int,int,num,num,num,num,[int]?,[num]?,text}?,num,bool,[num]?}])->()",
            ],
        ),
        ("draw.slip", &["tell(int,int,num)->()"]),
        ("draw.space", &["tell(int,int,num)->()"]),
        (
            "draw.stack",
            &[
                "tell(int,int)->()",
                "tell(int,int,int,int,num,int,int,num)->()",
            ],
        ),
        ("draw.swipe", &["tell(int,int,fn()->())->()"]),
        ("draw.tap", &["tell(int,int,fn()->())->()"]),
        (
            "draw.tap_at",
            &["tell(int,int,fn(Spot{num,num,num,num})->(),text)->()"],
        ),
        ("draw.text", &["tell(int,int,text,bool)->()"]),
        ("draw.themed", &["tell(int,int,text)->()"]),
        ("draw.tip", &["tell(int,int,text)->()"]),
        ("draw.wears", &["tell(int,int,int,int,num,text)->()"]),
        (
            "draw.zooms",
            &["tell(int,int,num,int,int,num,int,int,num)->()"],
        ),
        ("every", &["ask(int,text)->()"]),
        ("kept.begin", &["tell(int,bool)->()"]),
        ("kept.end", &["tell()->()"]),
        ("kept.used", &["tell(int)->()"]),
        ("lock.give", &["tell(text)->()"]),
        ("lock.take", &["ask(text)->(bool)"]),
        ("log", &["tell(text)->()"]),
        ("look", &["tell(int,int)->()"]),
        (
            "look.set",
            &[
                "tell(int,int,int)->()",
                "tell(int,int,int,int,num,num)->()",
                "tell(int,int,int,num)->()",
                "tell(int,int,int,num,text)->()",
                "tell(int,int,num)->()",
                "tell(int,int,text,num,bool,int,num,num,bool)->()",
            ],
        ),
        ("on.back", &["tell(int,text,fn()->())->()"]),
        ("on.change", &["tell(int,int,int,text,fn()->())->()"]),
        (
            "on.drag",
            &["tell(int,int,int,text,fn(Drag{num,num,num,num},num)->())->()"],
        ),
        ("on.every", &["tell(int,int,text,fn()->())->()"]),
        ("on.open", &["tell(int,text,fn()->())->()"]),
        ("on.past", &["tell(int,int,num,text,fn(bool)->())->()"]),
        ("on.sent", &["tell(int,text,text,fn(text)->())->()"]),
        ("on.turned", &["tell(int,int,text,fn(bool)->())->()"]),
        ("screen.answer", &["ask()->({bool,bool})"]),
        ("screen.ask", &["tell(fn()->())->()"]),
        ("screen.back", &["tell()->()", "tell({bool,bool})->()"]),
        (
            "screen.drawn_still",
            &["ask()->(StillDrawn{text,text,text,[StillSpot{text,text,Spot{num,num,num,num}}]})"],
        ),
        ("screen.go", &["tell(fn()->())->()"]),
        ("screen.open", &["tell(fn()->())->()"]),
        ("screen.over", &["tell()->()"]),
        ("screen.still", &["tell(fn()->(),num,num,bool)->()"]),
        ("screen.toast", &["tell(fn()->())->()"]),
        ("scroll.show", &["tell(int,text,int,bool)->()"]),
        ("slip.show", &["tell(int)->()"]),
        ("shader.def", &["tell(int,text)->()"]),
        ("span.begins", &["tell(text)->()"]),
        ("span.ends", &["tell()->()"]),
        ("theme", &["tell(int,int)->()"]),
        ("theme.color", &["tell(int,int,bool)->()"]),
        ("theme.corner", &["tell(int,num)->()"]),
        (
            "theme.font",
            &["tell(int,text,num,bool,int,num,num,bool)->()"],
        ),
        ("theme.space", &["tell(int,num)->()"]),
        ("theme.use", &["tell(text)->()"]),
        ("theme.view", &["tell(text,text)->()"]),
        ("wait", &["ask(int)->()"]),
        ("wait.until", &["ask(bool)->()"]),
        ("word", &["tell(text,text,text)->()"]),
        ("word.done", &["ask()->()"]),
        ("word.failed", &["ask(text)->()"]),
        ("word.field", &["tell(text,text)->()"]),
        ("worker", &["ask(int)->()", "ask(int)->(int)"]),
    ];

    let expected_map: BTreeMap<&str, &[&str]> = EXPECTED.iter().copied().collect();
    for (name, sigs) in &actual {
        let Some(&want) = expected_map.get(name.as_str()) else {
            panic!(
                "New own effect `{name}` is missing from EXPECTED in `every_own_effect_wire_signature_is_pinned`. Add it with its wire signature: {sigs:?}"
            );
        };
        let got: Vec<&str> = sigs.iter().map(String::as_str).collect();
        assert_eq!(
            got, want,
            "Wire signature of internal engine effect `{name}` changed (lowering altered its slots/order/types). Raise `{name}` in `drip_code::caps::EFFECT_MEANINGS` before updating this table."
        );
    }
    assert_eq!(
        expected_map.len(),
        actual.len(),
        "EXPECTED has stale entries not in own_effects()"
    );
}
