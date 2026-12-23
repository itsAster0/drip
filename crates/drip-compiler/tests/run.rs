//! Programs and what they give: from source to a module, through its check, and through the interpreter.

use drip_compiler::{Source, build, check, typed::DeclKind};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    copies: 10_000_000,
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
        Err(failure) => format!("bug {:?}", failure.bug),
        Ok(values) => {
            let both = values.iter().zip(&built.module.funcs[func].results);
            let results: Vec<String> = both.map(|(&value, &ty)| vm.show(value, ty)).collect();
            match built.show(main, &results) {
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
    // Both small ones are a part of `main`.
    assert_eq!(module.funcs.len(), 1);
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

/// The module for `main`, with where its instructions come from and how many calls are gone.
fn built(text: &str) -> (drip_code::Module, Vec<Vec<(drip_code::Op, usize)>>, usize) {
    let source = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let app = check(&source).app.expect("it has no mistakes");
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let built = build(&app, &[main.unwrap()]).unwrap_or_else(|_| panic!("there is no module"));
    let line = |func, at| {
        let place = built.place(func, at).unwrap();
        text[..place.span.start].lines().count()
    };
    let lines = built.module.funcs.iter().enumerate().map(|(func, it)| {
        let code = it.code.iter().enumerate();
        code.map(|(at, ins)| (ins.op, line(func, at))).collect()
    });
    (
        drip_code::Module::clone(&built.module),
        lines.collect(),
        built.built_in,
    )
}

fn calls(module: &drip_code::Module) -> usize {
    let code = module.funcs.iter().flat_map(|func| &func.code);
    code.filter(|ins| ins.op == drip_code::Op::Call).count()
}

#[test]
fn a_bug_in_a_small_function_keeps_its_line() {
    let program = "\
fn main() -> int {
  let n = 0
  return part(8, n)
}
fn part(a: int, b: int) -> int {
  let more = a + 1
  return div(more, b)
}";
    assert_eq!(run(program), "bug DivZero");
    let (module, lines, gone) = built(program);
    assert_eq!((module.funcs.len(), gone), (1, 1));
    let at = lines[0].iter().find(|it| it.0 == drip_code::Op::DivI);
    assert_eq!(at.unwrap().1, 7);
}

#[test]
fn what_calls_itself_is_never_built_in() {
    let once = "fn main() -> int { down(5) }\nfn down(n: int) -> int { if n == 0 { 0 } else { down(n - 1) } }";
    assert_eq!(run(once), "0");
    assert_eq!(built(once).2, 0);
    let through = "fn main() -> bool { even(7) }\nfn even(n: int) -> bool { if n == 0 { true } else { odd(n - 1) } }\nfn odd(n: int) -> bool { if n == 0 { false } else { even(n - 1) } }";
    assert_eq!(run(through), "false");
    assert_eq!(built(through).2, 0);
    // What only calls such a function can be built in.
    let around =
        format!("{once}\nfn around(n: int) -> int {{ down(n) }}").replace("down(5)", "around(5)");
    let (module, _, gone) = built(&around);
    assert_eq!((module.funcs.len(), gone), (2, 1));
}

#[test]
fn what_never_ends_still_stops() {
    for program in [
        "fn main() -> int { a(1) }\nfn a(n: int) -> int { b(n) }\nfn b(n: int) -> int { a(n) }",
        "fn main() { while more(1) { } }\nfn more(n: int) -> bool { n > 0 }",
        "fn main() { go() }\nfn go() { while true { } }",
        "fn main() { while true { go(1) } }\nfn go(n: int) { if n > 0 { return } }",
    ] {
        let got = run(program);
        assert!(
            got == "bug Time" || got == "bug Depth",
            "{program}\ngave {got}"
        );
    }
}

/// Each one calls the one before it twice, so without a limit the last one would have a billion instructions.
#[test]
fn a_function_grows_only_so_much() {
    let mut program = "fn main() -> int { f30(1) }\nfn f0(n: int) -> int { n % 7 }\n".to_string();
    for at in 1..=30 {
        let before = at - 1;
        program += &format!("fn f{at}(n: int) -> int {{ f{before}(n) + f{before}(n + 1) }}\n");
    }
    let (module, _, gone) = built(&program);
    assert!(gone > 10 && calls(&module) > 10);
    let most = module.funcs.iter().map(|func| func.code.len()).max();
    assert!(most < Some(200), "{most:?} instructions");

    let many: String = (0..2000).map(|_| "  sum += one(sum)\n").collect();
    let program = format!(
        "fn main() -> int {{\n  var sum = 0\n{many}  return sum % 10\n}}\nfn one(n: int) -> int {{ if n > 5 {{ -n + 1 }} else {{ n % 5 + 1 }} }}"
    );
    let (module, _, gone) = built(&program);
    assert!(gone > 50 && calls(&module) > 1000);
}

#[test]
fn a_call_stays_when_there_is_no_register_left() {
    let program = |count: usize| {
        let lets: String = (0..count)
            .map(|at| format!("  let a{at} = {at} + n\n"))
            .collect();
        let sum: String = (0..count).map(|at| format!("  sum += a{at}\n")).collect();
        let inside: String = (0..5)
            .map(|at| format!("  let b{at} = n + {at}\n"))
            .collect();
        let all: Vec<String> = (0..5).map(|at| format!("b{at}")).collect();
        let all = all.join(" + ");
        format!(
            "fn main() -> int {{\n  let n = zero_of(1)\n{lets}  var sum = small(n)\n{sum}  return sum\n}}\nfn zero_of(n: int) -> int {{ n - n }}\nfn small(n: int) -> int {{\n{inside}  return {all}\n}}"
        )
    };
    // 10 is what the small one gives.
    assert_eq!(calls(&built(&program(200)).0), 0);
    assert_eq!(run(&program(200)), (199 * 100 + 10).to_string());
    assert!(calls(&built(&program(253)).0) > 0);
    assert_eq!(run(&program(253)), (252 * 253 / 2 + 10).to_string());
}

/// The list that a function makes is the caller's own. Were it marked as shared, each `push` would copy it.
#[test]
fn a_list_from_a_small_function_is_not_copied() {
    let program = "\
fn main() -> int {
  var all = start(1)
  for n in 0..20000 { all.push(n) }
  var other = pick(true)
  for n in 0..20000 { other.push(n) }
  return all.len + other.len
}
fn start(n: int) -> [int] { [n] }
fn pick(good: bool) -> [int] {
  if good { return [1, 2] }
  return []
}";
    let (module, _, gone) = built(program);
    assert_eq!((module.funcs.len(), gone), (1, 2));
    assert_eq!(run(program), "40003");
}
