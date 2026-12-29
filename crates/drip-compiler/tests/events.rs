//! State, scopes and effects: what docs/events.md says each of them becomes, and what they do when they run.

use drip_code::{Module, Op, To};
use drip_compiler::improve::without;
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build, build_for, build_to_run, check};
use drip_vm::Limits;
use live::{MadeUp, Outcome};

#[path = "../../drip/src/live.rs"]
mod live;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

fn app(text: &str) -> App {
    let plugin = |name, text| Source {
        name,
        text,
        plugin: true,
    };
    let sources = [
        Source {
            name: "main",
            text,
            plugin: false,
        },
        plugin("http", include_str!("plugins/http.drip")),
    ];
    let count = if text.contains("use http") { 2 } else { 1 };
    let checked = check(&sources[..count]);
    let files = [("main", text), ("http", sources[1].text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    checked.app.unwrap_or_else(|| panic!("{shown}"))
}

/// What the test or function ends with, as text.
fn outcome(text: &str, name: &str) -> String {
    let app = app(text);
    let id = app.decls.iter().position(|decl| decl.name == name);
    let id = id.expect("it is there");
    let mut built = build_to_run(&app, &[id]).unwrap_or_else(|errors| panic!("{errors:?}"));
    if let Err(errors) = &built.runs[0].func {
        panic!("{errors:?}");
    }
    match live::run(
        built.module.clone(),
        &built.runs[0].start,
        LIMITS,
        &mut MadeUp { left: 100_000 },
    ) {
        Outcome::Gave(results) => match &app.decls[id].kind {
            DeclKind::Test(_) => match built.failed(id, &results) {
                Some(_) => "failed".into(),
                None => "passed".into(),
            },
            _ => built
                .show(id, &results)
                .unwrap_or_else(|why| format!("error {why}")),
        },
        Outcome::Bug(failure) => match failure.bug {
            drip_code::Bug::Stop(number) => built.stop(number).unwrap_or("").into(),
            bug => format!("{bug:?}"),
        },
        Outcome::Stopped | Outcome::TooLong(_) => "stopped".into(),
        Outcome::Needs(effect) => format!("needs {effect}"),
    }
}

#[test]
fn everything_passes() {
    let text = include_str!("events.drip");
    let names: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("test \"")?.split_once('"'))
        .map(|it| it.0)
        .collect();
    assert!(names.len() > 10);
    for name in names {
        assert_eq!(outcome(text, name), "passed", "{name}");
    }
}

#[test]
fn a_part_never_changes_what_a_later_effect_gets() {
    let text = "use http
needs Http(host: \"a.com\")
state n = 2
fn sets() -> int! {
  n = 5
  wait(1ms)
  return 1
}
fn say(url: text, cookies: private text, connect: duration, wait: duration, redirects: int, answer: int) -> http.Page { http.Page { body: url, status: 200 } }
test \"it\" {
  answer(Http.get, say)
  let a, b = together(sets(), Http.get(\"/{n}\")) else fail
  check(b.body == \"/2\")
}
";
    assert_eq!(outcome(text, "it"), "passed");
}

/// The tables, and of each function the instructions that say something about state and tasks. `Ret` with a number is how many
/// results it gives.
fn text(module: &Module) -> String {
    let mut out = String::new();
    let kind = |of: u16| match of {
        0 => "the app".to_string(),
        of => module.scopes[usize::from(of) - 1].name.clone(),
    };
    for scope in &module.scopes {
        out += &format!(
            "scope {} in {}, key {}\n",
            scope.name,
            kind(scope.parent),
            scope.key.len()
        );
    }
    for state in &module.states {
        out += &format!(
            "{}state {}: {} in {} = {}\n",
            if state.private { "private " } else { "" },
            state.name,
            state.means,
            kind(state.scope),
            state.first
        );
    }
    for effect in &module.effects {
        out += &format!(
            "effect {} {} -> {}\n",
            effect.name,
            effect.inputs.len(),
            effect.results.len()
        );
    }
    for start in &module.starts {
        let when = match (start.after, start.every) {
            (true, _) => "after ",
            (_, true) => "every ",
            _ => "",
        };
        out += &format!("{when}start {} = {}\n", start.name, start.func);
    }
    for group in &module.groups {
        out += &format!("group {group:?}\n");
    }
    for (at, func) in module.funcs.iter().enumerate() {
        let mut line = format!("{at}:");
        for (flag, name) in [
            (func.inside, "inside"),
            (func.pauses, "pauses"),
            (func.sets, "sets"),
        ] {
            if flag {
                line += &format!(" {name}");
            }
        }
        line += " |";
        for ins in &func.code {
            let k = ins.k as usize;
            line += &match ins.op {
                Op::GetS | Op::SetS | Op::AddS => {
                    format!(" {:?} {}", ins.op, module.states[k].name)
                }
                Op::Ask => format!(" Ask {}", module.effects[k].name),
                Op::Tell => match module.tells[k].to {
                    To::Effect(at) => format!(" Tell {}", module.effects[at as usize].name),
                    To::Start(at) => format!(" Tell {}", module.starts[at as usize].name),
                },
                Op::Single => format!(" Single {}", module.starts[k].name),
                Op::Open | Op::Forget | Op::Current => {
                    format!(" {:?} {}", ins.op, kind(ins.k as u16))
                }
                Op::Call | Op::Together => format!(" {:?} {k}", ins.op),
                Op::Ret => format!(" Ret {}", func.results.len()),
                Op::Move | Op::Take | Op::Int | Op::Bool | Op::Text | Op::NoRow | Op::Nil => {
                    continue;
                }
                op => format!(" {op:?}"),
            };
        }
        out += &line;
        out.push('\n');
    }
    out
}

/// Rows of the table in docs/events.md: a program, and its module for all that has the name `f`.
#[test]
fn the_module_is_what_the_table_says() {
    let (mut wrong, mut all) = (String::new(), String::new());
    for case in include_str!("events.txt").split("=== ").skip(1) {
        let (name, rest) = case.split_once('\n').unwrap();
        let (program, want) = rest.split_once("--- module\n").unwrap();
        let app = app(program);
        let wanted: Vec<usize> = (0..app.decls.len())
            .filter(|&id| {
                let decl = &app.decls[id];
                decl.file == 0 && (decl.name == "f" || matches!(decl.kind, DeclKind::On(_)))
            })
            .collect();
        // The table has them as a release has them.
        let built = without(&[], || build(&app, &wanted));
        let built = built.unwrap_or_else(|errors| panic!("{program}\n{errors:?}"));
        for run in &built.runs {
            assert!(run.func.is_ok(), "{program}\n{:?}", run.func);
        }
        let got = text(&built.module);
        all += &format!("=== {name}\n{program}--- module\n{got}");
        if got != want {
            wrong += &format!("{program}gave\n{got}not\n{want}\n");
        }
    }
    if std::env::var_os("DRIP_WRITE").is_some() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/events.txt"),
            all,
        )
        .unwrap();
        return;
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn what_ends_a_run_says_why() {
    let cases = [
        (
            "test \"a\" { check(Random.int(1, 2) == 1) }",
            "a",
            "This effect has no answer. Give it one with `answer(..)`",
        ),
        (
            "use http\nneeds Http(\"a.com\")\nfn main() { Http.get(\"/\") else { return } }",
            "main",
            "needs http.Http.get",
        ),
        (
            "state n = 1\nfn late() -> nil! {\n  wait(1ms)\n  fail(\"no\")\n}\nfn inner() { late() else undo }\nfn main() -> int {\n  n = 2\n  inner()\n  return n\n}",
            "main",
            "stopped",
        ),
        (
            "scope A(key n: int) { state x = 1 }\nfn main() -> int in A { x }",
            "main",
            "The scope that this needs isn't open",
        ),
        (
            "scope A(key n: int) { state x = 1 }\nfn main() -> int {\n  let a = A.open(1)\n  A.close()\n  return go_on(a)\n}\nfn go_on(a: A) -> int {\n  wait(1ms)\n  return a.x\n}",
            "main",
            "stopped",
        ),
        (
            "state n = 1 % zero()\nfn zero() -> int { 0 }\nfn main() -> int { n }",
            "main",
            "DivZero",
        ),
    ];
    for (text, name, want) in cases {
        assert_eq!(outcome(text, name), want, "{text}");
    }
}

const SCANNER: &str = "\
effect Camera { scan() -> text!  photo() -> text!  on code: text }
effect Clipboard { copy(it: text) }
state found = \"\"
fn scan_it() { found = Camera.scan() else { return } }
fn main() {
  if has Camera.scan { scan_it() } else { found = \"typed\" }
  let way = if !has Camera.photo { 1 } else { 2 }
  if found == \"\" && has Camera { Camera.photo() else { return } }
  if !has Clipboard.copy { return }
  Clipboard.copy(\"{way}\")
}
on Camera.code { it => found = it }
";

/// What a module for a build with these parts asks for and waits for.
fn uses(text: &str, there: &[&str]) -> (Vec<String>, Vec<String>) {
    let app = app(text);
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let has = |id, part| there.contains(&&*app.effect_name(id, part));
    let built = build_for(&app, &[main.unwrap()], &has).unwrap_or_else(|all| panic!("{all:?}"));
    let good = built.runs.iter().all(|run| run.func.is_ok());
    assert!(good, "{text}");
    let asks = built.asks().into_iter();
    let mut asks: Vec<String> = asks
        .map(|ask| [vec![ask.name], ask.hosts].concat().join(" "))
        .collect();
    asks.sort();
    asks.dedup();
    let events = built.events().into_iter();
    let events = events.map(|((id, part), _)| app.effect_name(id, part));
    let events = events.collect();
    (asks, events)
}

#[test]
fn a_build_gets_only_the_branch_that_it_can_run() {
    let all = [
        "main.Camera.scan",
        "main.Camera.photo",
        "main.Camera.code",
        "main.Clipboard.copy",
    ];
    let (asks, events) = uses(SCANNER, &all);
    assert_eq!(
        asks,
        [
            "main.Camera.photo",
            "main.Camera.scan",
            "main.Clipboard.copy"
        ]
    );
    assert_eq!(events, ["main.Camera.code"]);
    // Without `photo` there is no whole `Camera`.
    let (asks, events) = uses(SCANNER, &["main.Camera.scan", "main.Clipboard.copy"]);
    assert_eq!(asks, ["main.Camera.scan", "main.Clipboard.copy"]);
    assert!(events.is_empty());
    assert_eq!(uses(SCANNER, &[]), (vec![], vec![]));
    // Also one that only a view waits for.
    let shown = "effect Push { on opened: text }\nscreen Home() { on Push.opened { text => } }\nfn main() { go(Home()) }";
    assert_eq!(uses(shown, &["main.Push.opened"]).1, ["main.Push.opened"]);
    assert!(uses(shown, &[]).1.is_empty());
    // Used without asking first, so it's still there, and whoever wants the module sees that.
    let bare = "effect Camera { scan() -> text! }\nfn main() { Camera.scan() else { return } }";
    assert_eq!(uses(bare, &[]).0, ["main.Camera.scan"]);
}

#[test]
fn each_file_reaches_only_its_own_hosts() {
    let text = "use http\nneeds Http(\"b.com\")\nneeds Http(\"a.com\")\nneeds Http(\"b.com\")\n\
                fn main() { Http.get(\"https://a.com/\") else { return }  wait(1s) }";
    let asks = uses(text, &["http.Http.get"]).0;
    assert_eq!(asks, ["http.Http.get a.com b.com", "wait"]);
}

#[test]
fn answers_can_ignore_trailing_defaults() {
    let text = r#"use http
needs Http("a.com")
fn page(url: text) -> http.Page { http.Page { body: url, status: 200 } }
test "answers" {
  answer(Http.get, page)
  let first = Http.get("/one", cookies: "kept", redirects: 1) else fail
  check(first.body == "/one")
  answer(Http.get, url => page("got {url}"))
  let second = Http.get("/two") else fail
  check(second.body == "got /two")
  check(calls(Http.get) == 2)
}
"#;
    assert_eq!(outcome(text, "answers"), "passed");
}

#[test]
fn a_plugin_stand_in_takes_only_the_first_inputs() {
    let text = r#"
effect Fetch { read(key: int?, retry: int = 2) -> int }
test answer Fetch { read(key: int?) -> int { key ?? -1 } }
test "read" {
  check(Fetch.read(12, retry: 4) == 12)
  check(Fetch.read(nil) == -1)
}
"#;
    assert_eq!(outcome(text, "read"), "passed");
}

#[test]
fn plugin_prefix_answers_keep_their_own_inputs() {
    let text = r#"
effect Fetch { read(key: int, query: private [text: text] = [:]) -> int }
test answer Fetch { read(key: int) -> int { key } }
test "read" {
  check(Fetch.read(12, query: ["name": "Ada"]) == 12)
  check(Fetch.read(3) == 3)
}
"#;
    assert_eq!(outcome(text, "read"), "passed");
}
