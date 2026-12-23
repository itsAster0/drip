//! State, scopes and effects: what docs/events.md says each of them becomes, and what they do when they run.

use drip_code::{Module, Op};
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build, build_to_run, check};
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
    checked.app.unwrap_or_else(|| panic!("{text}\n{shown}"))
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
        Outcome::Stopped | Outcome::TooLong => "stopped".into(),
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
                Op::GetS | Op::SetS => format!(" {:?} {}", ins.op, module.states[k].name),
                Op::Ask => format!(" Ask {}", module.effects[k].name),
                Op::Single => format!(" Single {}", module.starts[k].name),
                Op::Open | Op::Current => format!(" {:?} {}", ins.op, kind(ins.k as u16)),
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
        let built = build(&app, &wanted).unwrap_or_else(|errors| panic!("{program}\n{errors:?}"));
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
