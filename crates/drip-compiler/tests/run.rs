//! Programs and what they give: from source to a module, through its check, and through the interpreter.

use drip_compiler::{Source, build, check, typed::DeclKind};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// What `main` gives, as it is written in Drip. An error starts with `error`, a bug with `bug`, and mistakes with their code.
fn run(text: &str) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let files = [("main", text)];
    let checked = check(&sources);
    let Some(app) = checked.app else {
        let errors: Vec<String> = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        return errors.join("\n");
    };
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
        .expect("the program has a `main`");
    let shown = |errors: &[drip_compiler::Error]| {
        let errors: Vec<String> = errors.iter().map(|it| it.show_in(&files)).collect();
        errors.join("\n")
    };
    let mut built = match build(&app, &[main]) {
        Ok(built) => built,
        Err(errors) => return shown(&errors),
    };
    let func = match &built.runs[0].func {
        Ok(func) => *func,
        Err(errors) => return shown(errors),
    };
    let mut vm = Vm::new(built.module.clone(), LIMITS);
    match vm.run(func, &[]) {
        Err(bug) => format!("bug {bug:?}"),
        Ok(value) => {
            let text = match (value, built.module.funcs[func].result) {
                (Some(value), Some(ty)) => vm.show(value, ty),
                _ => String::new(),
            };
            match built.show(main, &text) {
                Ok(text) => text,
                Err(message) => format!("error {message}"),
            }
        }
    }
}

/// Programs, each after a line `// = ` with what it gives.
#[test]
fn programs() {
    let mut wrong = String::new();
    for program in include_str!("programs.drip").split("\n// = ").skip(1) {
        let (want, text) = program.split_once('\n').unwrap();
        let got = run(text);
        if got != want {
            wrong += &format!("{text}\ngave {got}\nnot  {want}\n\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A release is known by what its files contain, so the same source has to give the same bytes each time.
#[test]
fn the_same_source_gives_the_same_module() {
    for program in include_str!("programs.drip").split("\n// = ").skip(1) {
        let (_, text) = program.split_once('\n').unwrap();
        let source = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let bytes = || {
            let app = check(&source).app?;
            let all: Vec<usize> = (0..app.decls.len())
                .filter(|&id| app.decls[id].name == "main")
                .collect();
            let built = build(&app, &all).ok()?;
            Some(drip_code::encode(&built.module))
        };
        let first = bytes();
        for _ in 0..3 {
            assert!(bytes() == first, "{text}");
        }
    }
}

/// What isn't built yet is refused with the reason, and never does something wrong.
#[test]
fn what_can_not_run_yet_says_so() {
    let programs = [
        ("state n = 1\nfn main() -> int { n }", "State can't run yet"),
        ("state n = 1\nfn main() { n += 1 }", "State can't run yet"),
        ("fn main() { wait(1s) }", "`wait` can't run yet"),
        (
            "fn main() -> time { Clock.now() }",
            "Effects such as `Clock.now` can't run yet",
        ),
        (
            "fn main() -> int { one() }\nsingle fn one() -> int { 1 }",
            "A `single fn` can't run yet",
        ),
        (
            "screen Home() { text(\"a\") }\nfn main() { go(Home()) }",
            "`go` can't run yet",
        ),
        (
            "fn main() -> bool { \"a\" < \"b\" }",
            "Which of two texts comes first",
        ),
        (
            "fn main() -> [text] { [\"b\", \"a\"].sort() }",
            "Which of two texts comes first",
        ),
        (
            "fn main() -> text { \"{1.5}\" }",
            "A `num` in a text can't run yet",
        ),
        (
            "fn main() -> [text] { \"a b\".split(\" \") }",
            "`split` can't run yet",
        ),
        (
            "type A { n: int }\nlet a = A { n: 1 }\nfn main() -> int { a.n }",
            "`a` holds a record",
        ),
        (
            "fn all(n: int) -> int { if n == 0 { 0 } else { more([n], n) } }\nfn more<T>(x: T, n: int) -> int { if n == 0 { 0 } else { more([x], n - 1) } }\nfn main() -> int { all(3) }",
            "E101",
        ),
    ];
    for (program, want) in programs {
        let got = run(program);
        assert!(got.contains(want), "{program}\ngave {got}\nnot  {want}");
        assert!(got.starts_with("main:"), "{program}\ngave {got}");
    }
}

#[test]
fn only_what_is_used_goes_into_the_module() {
    let sources = [
        ("main", "use other\nfn main() -> int { other.used([1]) }\nfn unused() -> text { \"no\" }"),
        ("other", "pub fn used(all: [int]) -> int { inside(all.len) }\nfn inside(n: int) -> int { n + 1000000000000 }\npub fn not(x: num) -> num { x * 1.5 }"),
    ]
    .map(|(name, text)| Source {
        name,
        text,
        plugin: false,
    });
    let app = check(&sources).app.expect("it has no mistakes");
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let built = build(&app, &[main.unwrap()]).unwrap_or_else(|_| panic!("there is no module"));
    let module = &built.module;
    assert_eq!(module.funcs.len(), 3);
    assert_eq!(module.ints, [1_000_000_000_000]);
    assert!(module.nums.is_empty() && module.texts.is_empty() && module.records.is_empty());
    assert_eq!(module.types.len(), 2);
}

#[test]
fn what_is_too_large_says_so() {
    let all = |count: usize, one: &dyn Fn(usize) -> String, between: &str| {
        let all: Vec<String> = (0..count).map(one).collect();
        all.join(between)
    };
    let values = |count| {
        let lets = all(count, &|at| format!("  let a{at} = one({at})\n"), "");
        let sum = all(count, &|at| format!("  sum += a{at}\n"), "");
        format!(
            "fn one(n: int) -> int {{ n }}\nfn main() -> int {{\n{lets}  var sum = 0\n{sum}  return sum\n}}"
        )
    };
    let record = |count| {
        let fields = all(count, &|at| format!("a{at}: int = {at}"), ", ");
        format!("type A {{ {fields} }}\nfn main() -> int {{ A {{ }}.a7 }}")
    };
    let inputs = |count| {
        let inputs = all(count, &|at| format!("a{at}: int"), ", ");
        let given = all(count, &|at| at.to_string(), ", ");
        format!("fn many({inputs}) -> int {{ a7 }}\nfn main() -> int {{ many({given}) }}")
    };
    assert_eq!(run(&values(200)), "19900");
    assert_eq!(run(&record(200)), "7");
    assert_eq!(run(&inputs(200)), "7");
    for program in [values(300), record(300), inputs(300)] {
        let got = run(&program);
        assert!(got.contains(": E101: "), "{got}");
    }
}
