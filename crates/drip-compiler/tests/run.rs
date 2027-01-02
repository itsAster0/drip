//! Programs and what they give: from source to a module, through its check, and through the interpreter.

use drip_compiler::improve::{ALL, Improvement, without};
use drip_compiler::{Lines, Source, build, build_to_run, check, typed::DeclKind};
use drip_vm::Limits;
use live::Outcome;

#[path = "../../drip/src/live.rs"]
mod live;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// What `main` gives, as it is written in Drip. An error starts with `error`, a bug with `bug`, and mistakes with their code.
fn run(text: &str) -> String {
    run_with(text, LIMITS)
}

fn run_with(text: &str, limits: Limits) -> String {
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
    let mut built = match build_to_run(&app, &[main]) {
        Ok(built) => built,
        Err(errors) => return shown(&errors),
    };
    if let Err(errors) = &built.runs[0].func {
        return shown(errors);
    }
    let mut time = live::MadeUp { left: 1000 };
    match live::run(
        built.module.clone(),
        &built.runs[0].start,
        limits,
        &mut time,
    ) {
        Outcome::Bug(failure) => format!("bug {:?}", failure.bug),
        Outcome::Gave(results) => match built.show(main, &results) {
            Ok(text) => text,
            Err(message) => format!("error {message}"),
        },
        Outcome::Stopped | Outcome::TooLong(_) => "stopped".into(),
        Outcome::Needs(effect) => format!("needs {effect}"),
    }
}

/// Programs, each after a line `// = ` with what it gives.
fn programs_give(run: impl Fn(&str) -> String) {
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

#[test]
fn programs() {
    programs_give(run);
}

/// Each improvement has to be right also when no other one was there before it.
#[test]
fn programs_with_one_improvement() {
    for one in ALL {
        let others: Vec<Improvement> = ALL.into_iter().filter(|it| *it != one).collect();
        programs_give(|text| without(&others, || run(text)));
    }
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
        (
            "source of(n: int): [int] = load(n)\nfn load(n: int) -> [int]! {\n  wait(1s)\n  return [n]\n}\nfn refresh_one(s: Source<[int]>) { s.refresh() }\nfn main() {\n  let one = of(1)\n  refresh_one(one)\n}",
            "A source as a value can't run yet",
        ),
        (
            "fn load() -> int! { 1 }\nscreen Home() { source n: int = load() }\nfn main() { go(Home()) }",
            "Sources in a view can't run yet",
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
    let built = without(&[], || build(&app, &[main.unwrap()]));
    let built = built.unwrap_or_else(|_| panic!("there is no module"));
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
            "fn one(n: int) -> int {{ if n < 0 {{ one(n + 1) }} else {{ n }} }}\nfn main() -> int {{\n{lets}  var sum = 0\n{sum}  return sum\n}}"
        )
    };
    let record = |count| {
        let fields = all(count, &|at| format!("a{at}: int = {at}"), ", ");
        format!("type A {{ {fields} }}\nfn main() -> int {{ [A {{ }}][0].a7 }}")
    };
    let inputs = |count| {
        let inputs = all(count, &|at| format!("a{at}: int"), ", ");
        let given = all(count, &|at| at.to_string(), ", ");
        format!("fn many({inputs}) -> int {{ a7 }}\nfn main() -> int {{ many({given}) }}")
    };
    assert_eq!(run(&values(200)), "19900");
    assert_eq!(run(&record(200)), "7");
    assert_eq!(run(&inputs(200)), "7");
    // An instruction names a register with one byte. The other values are further away.
    assert_eq!(run(&values(300)), "44850");
    assert_eq!(run(&values(3000)), "4498500");
    for program in [values(5000), record(300), inputs(300)] {
        let got = run(&program);
        assert!(got.contains(": E101: "), "{got}");
    }
}

/// The module for `main` with all improvements, and how many calls are gone.
fn built(text: &str) -> (drip_code::Module, usize) {
    with_built(text, |built| {
        (drip_code::Module::clone(&built.module), built.built_in)
    })
}

fn with_built<T>(text: &str, look: impl FnOnce(&drip_compiler::Built) -> T) -> T {
    let source = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let app = check(&source).app.expect("it has no mistakes");
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let built = without(&[], || build(&app, &[main.unwrap()]));
    look(&built.unwrap_or_else(|_| panic!("there is no module")))
}

fn calls(module: &drip_code::Module) -> usize {
    let code = module.funcs.iter().flat_map(|func| &func.code);
    code.filter(|ins| ins.op == drip_code::Op::Call).count()
}

/// What a phone's report of a bug in the first instruction of this kind says, from the file of lines.
fn explained(text: &str, bug: &str, op: drip_code::Op) -> String {
    with_built(text, |built| {
        let funcs = built.module.funcs.iter().enumerate();
        let mut all = funcs.flat_map(|(func, it)| (0..it.code.len()).map(move |at| (func, at)));
        let (func, at) = all
            .find(|(func, at)| built.module.funcs[*func].code[*at].op == op)
            .unwrap();
        let bytes = built.lines(&[("main.drip", text)]).encode();
        // A file that is damaged says so or shows another place, but never stops the tool.
        for at in 0..bytes.len() {
            assert!(Lines::decode(&bytes[..at]).is_none());
            let mut bytes = bytes.clone();
            bytes[at] ^= 1 << (at % 8);
            if let Some(lines) = Lines::decode(&bytes) {
                lines.explain(&format!("{bug} {func}:{at}")).unwrap();
            }
        }
        let lines = Lines::decode(&bytes).unwrap();
        assert_eq!(lines, built.lines(&[("main.drip", text)]));
        for wrong in ["", "Rang 0:0", "Range 0", "Range 0:a", "Stop()"] {
            assert_eq!(lines.explain(wrong), None);
        }
        lines.explain(&format!("{bug} {func}:{at}")).unwrap()
    })
}

#[test]
fn a_bug_in_a_small_function_keeps_its_line() {
    let program = "\
fn main() -> int {
  let n = 0
  return outer(8, n)
}
fn outer(a: int, b: int) -> int {
  let part = part(a, b)
  return part * 2
}
fn part(a: int, b: int) -> int {
  let more = a + 1
  return div(more, b)
}";
    assert_eq!(run(program), "bug DivZero");
    let (module, gone) = built(program);
    assert_eq!((module.funcs.len(), gone), (1, 2));
    let want = "\
main.drip:11:10: Something was divided by zero
  11 |   return div(more, b)
     |          ^^^^^^^^^^^^
  in `part`
  called at main.drip:6 in `outer`
  called at main.drip:3 in `main`
";
    assert_eq!(explained(program, "DivZero", drip_code::Op::DivI), want);
}

#[test]
fn a_bug_in_a_short_form_keeps_its_line() {
    let far = "\
fn main() -> int {
  let zero = 0
  let all: [int]? = if zero == 0 { [1, 2] } else { nil }
  return all
    ?.filter(it => it > zero)
    .slice(0, div(2, zero)).len ?? 0
}";
    let apart = "\
type Pair { one: int, two: int }
fn pair(n: int) -> Pair { Pair { one: n, two: n } }
fn main() -> int {
  let zero = 0
  let { one, two } =
    pair(div(2, zero))
  return one + two
}";
    for (program, place) in [
        (
            far,
            "6:15: Something was divided by zero\n  6 |     .slice(",
        ),
        (
            apart,
            "6:10: Something was divided by zero\n  6 |     pair(",
        ),
    ] {
        assert_eq!(run(program), "bug DivZero");
        let got = explained(program, "DivZero", drip_code::Op::DivI);
        assert!(got.starts_with(&format!("main.drip:{place}")), "{got}");
    }
}

/// `count` calls a function that is a value. Built in, it's the test itself: four instructions for each item.
#[test]
fn a_small_function_that_is_a_value_makes_no_call() {
    let program = "\
type Paid { n: int, done: bool }
fn main() -> int {
  let least = 2
  let all = [Paid { n: 1, done: true }, Paid { n: 5, done: false }, Paid { n: 7, done: true }]
  let most = all.max(it => it.n)
  let some = all.filter(it => it.done && it.n > least)
  let largest = if let it = most { it.n } else { 0 }
  return all.count(it => !it.done) + some.len * 10 + largest * 100
}";
    assert_eq!(run(program), "711");
    let (module, _) = built(program);
    assert_eq!((module.funcs.len(), calls(&module)), (1, 0));

    let count = "\
type Paid { done: bool }
fn main() -> int { all(3).count(it => !it.done) }
fn all(n: int) -> [Paid] { if n > 9 { all(n - 1) } else { [Paid { done: n > 5 }] } }";
    assert_eq!(run(count), "1");
    let (module, _) = built(count);
    let main = &module.funcs[0].code;
    let each = main.iter().position(|it| it.op == drip_code::Op::Each);
    let first = main.iter().position(|it| it.op == drip_code::Op::GetF);
    assert_eq!(each.unwrap() - first.unwrap(), 3, "{main:?}");
}

/// Which function it is can't be known here, and what one takes along is what it was when the function was made.
#[test]
fn a_function_that_changes_is_still_the_right_one() {
    let program = "\
fn main() -> [int] {
  var by = 1
  var all: [int] = []
  var next: (int) -> int = n => n + 1
  for round in 0..4 {
    let take = by
    let older: (int) -> int = n => n * take
    by = by * 10
    all.push(older(round) + next(0))
    if round == 1 { next = n => n - 5 }
    if round == 2 { next = older }
  }
  return all
}";
    let want = "[1, 11, 195, 3000]";
    assert_eq!(run(program), want);
    assert_eq!(without(&ALL, || run(program)), want);
}

#[test]
fn a_bug_in_a_function_that_is_a_value_keeps_its_line() {
    let program = "\
fn main() -> int {
  let all = [4, 0]
  return all.count(it =>
    div(8, it) > 1)
}";
    assert_eq!(run(program), "bug DivZero");
    assert_eq!(calls(&built(program).0), 0);
    let got = explained(program, "DivZero", drip_code::Op::DivI);
    assert!(
        got.starts_with("main.drip:4:5: Something was divided by zero"),
        "{got}"
    );
    assert!(got.ends_with("called at main.drip:3 in `main`\n"), "{got}");
}

/// Not one item is copied, so nothing here is shared.
#[test]
fn a_list_is_shared_only_when_it_has_to_be() {
    let limits = Limits {
        copies: 0,
        ..LIMITS
    };
    let around =
        "fn long(all: [int], n: int) -> int { if n > 90 { long(all, n - 1) } else { all[0] + n } }
fn add(all: [int], n: int) -> [int] {
  if n < 0 { return add(all, -n) }
  var mine = all
  mine.push(n)
  return mine
}
fn split(all: [int], n: int) -> [int]! {
  if n > 1000 { return split(all, n - 1) }
  if n < 0 { fail(\"No\") }
  return all
}
";
    for body in [
        // It is only read, so it is lent.
        "for n in 0..100 { all.push(long(all, n)) }",
        // Nobody needs the old one, so it is taken.
        "for n in 0..100 { all = add(all, n) }",
        "for n in 0..100 { all = split(all, n) ?? all }",
        "for n in 0..100 { all.insert(n, n) }",
        "for n in all { if n > 0 { other += n } }\n  for n in 0..100 { all.push(n + other) }",
    ] {
        let body = body.replace("split(all, n) ?? all", "split(all, n) else fail");
        let program = format!(
            "fn main() -> int! {{\n  var all = [1]\n  var other = 0\n  {body}\n  return all.len + other - other\n}}\n{around}"
        );
        let got = run_with(&program, limits);
        let want = if body.contains("add(") || body.contains("push") || body.contains("insert") {
            "101"
        } else {
            "1"
        };
        assert_eq!(got, want, "{program}");
    }
}

#[test]
fn several_results_make_no_record() {
    for program in [
        "fn main() -> int? { f(3) }\nfn f(n: int) -> int? { if n > 9 { f(n - 1) } else { n } }",
        "fn main() -> int! { f(3) }\nfn f(n: int) -> int! { if n < 0 { fail(\"No\") } else { f(n - 1) } }",
        "enum Shape { Dot, Line(length: int) }\nfn main() -> Shape { f(3) }\nfn f(n: int) -> Shape { if n > 9 { f(n - 1) } else { .Line(n) } }",
    ] {
        assert!(built(program).0.records.is_empty(), "{program}");
    }
}

#[test]
fn what_calls_itself_is_never_built_in() {
    let once = "fn main() -> int { down(5) }\nfn down(n: int) -> int { if n == 0 { 0 } else { down(n - 1) } }";
    assert_eq!(run(once), "0");
    assert_eq!(built(once).1, 0);
    let through = "fn main() -> bool { even(7) }\nfn even(n: int) -> bool { if n == 0 { true } else { odd(n - 1) } }\nfn odd(n: int) -> bool { if n == 0 { false } else { even(n - 1) } }";
    assert_eq!(run(through), "false");
    assert_eq!(built(through).1, 0);
    // What only calls such a function can be built in.
    let around =
        format!("{once}\nfn around(n: int) -> int {{ down(n) }}").replace("down(5)", "around(5)");
    let (module, gone) = built(&around);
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
    let (module, gone) = built(&program);
    assert!(gone > 10 && calls(&module) > 10);
    let most = module.funcs.iter().map(|func| func.code.len()).max();
    assert!(most < Some(200), "{most:?} instructions");

    let many: String = (0..2000).map(|_| "  sum += one(sum)\n").collect();
    let program = format!(
        "fn main() -> int {{\n  var sum = 0\n{many}  return sum % 10\n}}\nfn one(n: int) -> int {{ if n > 5 {{ -n + 1 }} else {{ n % 5 + 1 }} }}"
    );
    let (module, gone) = built(&program);
    assert!(gone > 50 && calls(&module) > 1000);
}

#[test]
fn many_values_and_a_small_function_are_together() {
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
    assert_eq!(calls(&built(&program(253)).0), 0);
    assert_eq!(run(&program(253)), (252 * 253 / 2 + 10).to_string());
}

/// Lists, calls and records with more values than an instruction can name. A list that is far away is still changed in its place.
#[test]
fn far_values_do_all_that_others_do() {
    let lines = |count: usize, one: &dyn Fn(usize) -> String| -> String {
        (0..count).map(|at| format!("  {}\n", one(at))).collect()
    };
    let program = format!(
        "\
type Pair {{ a: [int], b: text }}
fn one(n: int) -> int {{ if n < 0 {{ one(n + 1) }} else {{ n }} }}
fn show(all: [int]) -> text {{ all.map(n => \"{{n}}\").join(\"-\") }}
fn grown(all: [int], n: int) -> [int] {{
  var new = all
  if n < 0 {{ return grown(new, n + 1) }}
  new.push(n)
  return new
}}
fn main() -> text {{
  let n = one(0)
{}{}{}  for at in 0..30000 {{ l7.push(at) }}
  let before = l8
  l8.push(100)
  let pair = Pair {{ a: grown(l9, 5), b: \"{{t3}}{{t299}}\" }}
  let far = [1, 2].map(it => it + a250)
  var sum = 0
{}{}  return \"{{sum}} {{l7.len}} {{before.len}} {{show(l8)}} {{show(l9)}} {{show(pair.a)}} {{pair.b}} {{show(far)}} {{t0}}\"
}}",
        lines(300, &|at| format!("var l{at} = [n, {at}]")),
        lines(300, &|at| format!("let a{at} = one({at})")),
        lines(300, &|at| format!("let t{at} = \"{{a{at}}}\"")),
        lines(300, &|at| format!("sum += a{at} + l{at}.len")),
        lines(300, &|at| format!("sum += t{at}.len")),
    );
    // The sum of all numbers, the length of all lists, and of all texts.
    let sum = 299 * 150 + (600 + 30000 + 1) + (10 + 90 * 2 + 200 * 3);
    let want = format!("\"{sum} 30002 2 0-8-100 0-9 0-9-5 3299 251-252 0\"");
    assert_eq!(run(&program), want);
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
    let (module, gone) = built(program);
    assert_eq!((module.funcs.len(), gone), (1, 2));
    assert_eq!(run(program), "40003");
}

/// Where a test of a variable is moved to the place that sets it, a later round of the loop can still read it.
#[test]
fn a_variable_stays_from_one_round_to_the_next() {
    let sets = ["!(n > 5)", "!no", "yes", "yes && !no", "!(yes && no)"];
    let lists = ["[true, false, false]", "[false, true, false, true]"];
    let tests = [
        "if t { n += 1 }",
        "if !t { m += 1 } else { n += 1 }",
        "if t && yes { n += 1 }",
    ];
    for set in sets {
        for list in lists {
            for test in tests {
                let program = format!(
                    "\
fn main() -> int {{
  var t = false
  var n = 0
  var m = 0
  var no = false
  var yes = true
  for x in {list} {{
    if x {{ t = {set} }}
    {test}
  }}
  no = m > 100
  yes = !no
  return n
}}"
                );
                for off in [&[][..], &ALL] {
                    let got = without(off, || run(&program));
                    assert_eq!(got, "3", "{program}\nwithout {off:?}");
                }
            }
        }
    }
}

/// A loop over a list that ends in its first round isn't one, also when a loop around it comes to it again.
#[test]
fn a_loop_that_ends_in_its_first_round_can_be_in_another_one() {
    let program = "\
fn main() -> int {
  var n = 0
  for i in 0..3 {
    for x in [5, 6] {
      n += x
      break
    }
    for x in [n, 1] {
      if x > 5 { n += 1 }
      for y in [x] { break }
    }
  }
  return n
}";
    assert_eq!(run(program), "17");
    assert_eq!(without(&ALL, || run(program)), "17");
}

/// Loops over so many items that the interpreter takes up to 256 at a time.
#[test]
fn many_rows_at_a_time_give_what_one_by_one_gives() {
    // The lines of the loop, and what `n`, `m` and the length of `kept` are after it for the numbers from -1 to 598.
    let loops = [
        ("n += x", "[179100, 0, 0]"),
        ("if x < 0 { n -= x } else { m += 1 }", "[1, 599, 0]"),
        ("if x > 300 { kept.push(x) }", "[0, 0, 298]"),
        ("if x == 400 { break }\n n += 1", "[401, 0, 0]"),
        (
            "if x % 7 == 3 { continue }\n n += 1\n m = x",
            "[514, 597, 0]",
        ),
        ("if x > 590 { n = n * 2 + 1 }", "[255, 0, 0]"),
        ("m = x\n if x > n { n = x }", "[598, 598, 0]"),
        // One register after the other holds what is added, and then something else.
        (
            "n += x % 5\n m -= x % 3\n if x % 11 == 4 { kept.push(x * 2) }\n if x % 2 == 0 { n += 1 }",
            "[1500, -600, 55]",
        ),
        (
            "let row = rows[x + 1]\n if row.name.has(\"e 59\") { n += row.id }",
            "[6004, 0, 0]",
        ),
    ];
    for (body, want) in loops {
        let program = format!(
            "\
type Row {{ id: int, name: text }}

fn main() -> [int] {{
  var xs: [int] = []
  var rows: [Row] = []
  for i in 0..600 {{
    xs.push(i - 1)
    rows.push(Row {{ id: i, name: \"The one {{i}}\" }})
  }}
  var n = 0
  var m = 0
  var kept: [int] = []
  for x in xs {{
    {body}
  }}
  return [n, m, kept.len]
}}"
        );
        assert_eq!(run(&program), want, "{body}");
    }
    let kept = "\
fn main() -> int {
  var xs: [int] = []
  for i in 0..600 { xs.push(i) }
  var kept: [int] = []
  var n = 0
  for x in xs {
    kept.push(x * 3)
    n += x * 5 + 1
  }
  for x in kept { n -= x }
  return n
}";
    assert_eq!(run(kept), "360000");
    // Over the numbers themselves: up to the largest one, none at all, and with the number after the loop as its end.
    let ranges = [
        ("for i in 0..600 { n += i % 7 }", "1795"),
        (
            "for i in 0..600 { if i * i > 90000 { break }\n n = i }",
            "300",
        ),
        (
            "for i in 9223372036854775000..9223372036854775807 { n = i }",
            "9223372036854775806",
        ),
        ("for i in 0..9 - 600 { n = i }", "0"),
        (
            "for i in 0..600 { for j in i..i + 9 { n += j - i } }",
            "21600",
        ),
    ];
    for (body, want) in ranges {
        let program = format!("fn main() -> int {{\n var n = 0\n {body}\n return n\n}}");
        assert_eq!(run(&program), want, "{body}");
    }
    let too_large = "\
fn main() -> int {
  var xs: [int] = []
  for i in 0..600 { xs.push(i * 10000000000000000) }
  var n = 0
  for x in xs { n += x }
  return n
}";
    assert_eq!(run(too_large), "bug Overflow");
}

/// What is for any type can be used with many of them, as in a large app. Before, 1,000 and 5,000 were the most.
#[test]
fn many_types_come_to_an_end() {
    let mut text = String::new();
    for n in 0..1500 {
        text += &format!("type A{n} {{ n: int }}\ntype B{n} {{ a: Box<A{n}>, b: Box<[A{n}]> }}\n");
    }
    text += "type Box<T> { inside: T }\nfn one<T>(of: T) -> int { 1 }\nfn main() -> int {\n  var all = 0\n";
    for part in 0..75 {
        text += &format!("  all += part{part}()\n");
    }
    text += "  return all\n}\n";
    for part in 0..75 {
        text += &format!("fn part{part}() -> int {{\n  var all = 0\n");
        for n in part * 20..part * 20 + 20 {
            text += &format!(
                "  all += one(B{n} {{ a: Box {{ inside: A{n} {{ n: 1 }} }}, b: Box {{ inside: [] }} }})\n"
            );
        }
        text += "  return all\n}\n";
    }
    assert_eq!(run(&text), "1500");
}

/// The message says how the types grow, also when each one asks for several.
#[test]
fn types_that_only_get_larger_say_so() {
    let programs = [
        (
            "fn deep<T>(x: T, n: int) -> int { if n == 0 { 0 } else { deep([x], n - 1) } }\nfn main() -> int { deep(1, 3) }",
            "`deep` needs itself for larger and larger types: for `int`, then `[int]`, then `[[int]]`, which never ends",
        ),
        (
            "fn deep<T>(x: T, n: int) -> int { if n == 0 { 0 } else { other([x], n) + other([1: x], n) } }\nfn other<T>(x: T, n: int) -> int { deep(x, n - 1) + deep([x, x], n - 1) + deep([\"a\": x], n - 1) }\nfn main() -> int { deep(true, 3) }",
            "`deep` needs itself for larger and larger types: for `bool`, then `",
        ),
    ];
    for (program, want) in programs {
        let got = run(program);
        assert!(got.contains(want), "{program}\ngave {got}\nnot  {want}");
    }
}

/// Code only gets as far as the types that it names, so a type may lead to larger and larger ones.
#[test]
fn a_type_can_lead_to_larger_ones() {
    let programs = [
        "type Box<T> { inside: T, next: Box<[T]>? }
fn main() -> int {
  let last = Box { inside: [[7]], next: nil }
  let all = Box { inside: 1, next: Box { inside: [2], next: last } }
  if let two = all.next { if let three = two.next { return three.inside[0][0] } }
  return 0
}",
        "type Pair<A, B> { a: A, b: B }
type Tree<T> { of: T, a: Tree<Pair<T, T>>?, b: Tree<[T]>?, c: Tree<[int: T]>? }
fn main() -> int {
  let all: Tree<int> = Tree { of: 7, a: nil, b: nil, c: nil }
  return if all.a == nil { all.of } else { 0 }
}",
    ];
    for program in programs {
        assert_eq!(run(program), "7", "{program}");
    }
}

#[test]
fn let_binds_a_source_and_ago_is_removed() {
    // `let` binds a source (with inputs) in functions and aliases.
    let fn_prog = r#"
state fetches = 0
source classes(id: text): [text] = load(id)
fn load(id: text) -> [text]! {
  fetches += 1
  return ["{id}:{fetches}"]
}
fn main() -> text {
  let week = classes("mon")
  let again = week
  let a = week.get() else { return "err" }
  again.expire()
  let b = again.get() else { return "err" }
  return "{a.join(",")}|{b.join(",")}"
}
"#;
    assert_eq!(run(fn_prog), "\"mon:1|mon:2\"");

    // `ago` is removed from `language.drip` (unknown name, not E100).
    let ago_prog = "fn main() -> text { ago(Clock.now()) }";
    let checked_ago = check(&[Source {
        name: "main",
        text: ago_prog,
        plugin: false,
    }]);
    assert!(
        checked_ago.errors.iter().any(|e| e.code == "E006"),
        "{:?}",
        checked_ago.errors
    );
}

#[test]
fn a_phone_report_distinguishes_a_short_text_from_a_short_list() {
    let text = r#"fn main() -> text { "".slice(0, 1) }"#;
    let shown = explained(text, "Range", drip_code::Op::CutT);
    assert!(shown.contains("The text is shorter"), "{shown}");
}

#[test]
fn private_text_slice_runs_and_keeps_errors_silent() {
    // Gmail OTP extraction pattern: `find` on `private text` gives `private int?`, whose
    // unwrapped offsets slice the `private text` and keep the extracted code private.
    let otp = r#"
fn extract_otp(body: private text) -> private text? {
  let label = "OTP is "
  let at = body.find(label) else { return nil }
  let start = at + label.len
  let end = min(start + 6, body.len)
  return body.slice(start, end)
}
fn digit_at(d: private int) -> private text {
  return "0123456789".slice(d, d + 1)
}
fn plain_part(s: text) -> text {
  return s.slice(1, 4)
}
fn main() -> text {
  let email: private text = "Hello! Your OTP is 482910. Valid for 5m."
  let code = extract_otp(email) ?? ""
  let ok_otp = if code == "482910" { "otp" } else { "bad" }
  let unicode: private text = "कखग:987654!"
  let u_at = unicode.find(":") ?? 0
  let u_part = unicode.slice(u_at + 1, unicode.len - 1)
  let ok_u = if u_part == "987654" { "uni" } else { "bad" }
  let idx: private int = 7
  let ok_pub = if digit_at(idx) == "7" { "pub" } else { "bad" }
  return "{ok_otp}|{ok_u}|{ok_pub}|{plain_part("abcde")}"
}
"#;
    assert_eq!(run(otp), "\"otp|uni|pub|bcd\"");

    // Out-of-range slice with private text and private offsets must never leak the secret
    // string or runtime offset values into the wire failure string or decoded bug report.
    let oob = r#"
fn bad(secret: private text) -> private text {
  let from = secret.len * 100 + 37
  let to = from + 6
  return secret.slice(from, to)
}
fn main() -> int {
  let body: private text = "OTP-482910-SECRET"
  let part = bad(body)
  return if part == "" { 0 } else { 1 }
}
"#;
    let sources = [Source {
        name: "main",
        text: oob,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let app = checked.app.unwrap();
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
        .unwrap();
    let built = build_to_run(&app, &[main]).unwrap();
    let mut time = live::MadeUp { left: 1000 };
    let Outcome::Bug(failure) = live::run(
        built.module.clone(),
        &built.runs[0].start,
        LIMITS,
        &mut time,
    ) else {
        panic!("expected out-of-range bug");
    };
    assert_eq!(failure.bug, drip_code::Bug::Range);
    let wire = failure.to_string();
    let report = built
        .lines(&[("main.drip", oob)])
        .explain(&wire)
        .expect("explainable bug report");
    for leaked in ["OTP-482910-SECRET", "482910", "1737", "1743"] {
        assert!(!wire.contains(leaked), "wire leaked {leaked}: {wire}");
        assert!(!report.contains(leaked), "report leaked {leaked}: {report}");
    }

    // A failing `check` on a public text sliced with a private offset hides both sides.
    let check_prog = r#"
test "private slice check hides values" {
  let idx: private int = 4
  let got = "0123456789".slice(idx, idx + 3)
  check(got == "999")
}
"#;
    let checked = check(&[Source {
        name: "main",
        text: check_prog,
        plugin: false,
    }]);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let app = checked.app.unwrap();
    let test_id = app
        .decls
        .iter()
        .position(|decl| matches!(decl.kind, DeclKind::Test(_)))
        .unwrap();
    let mut built = build_to_run(&app, &[test_id]).unwrap();
    let mut time = live::MadeUp { left: 1000 };
    let Outcome::Gave(results) = live::run(
        built.module.clone(),
        &built.runs[0].start,
        LIMITS,
        &mut time,
    ) else {
        panic!("expected test failure report");
    };
    let (_, why) = built.failed(test_id, &results).expect("check should fail");
    let drip_compiler::Why::Check(halves) = why else {
        panic!("expected check failure");
    };
    assert_eq!(halves.len(), 1);
    let drip_compiler::Looked::Sides(left, right) = &halves[0].looked else {
        panic!("expected comparison sides");
    };
    assert_eq!((left.as_str(), right.as_str()), ("private", "private"));
}
