//! Tests for `worker fn`: parsing, formatting, type/purity checks, capabilities, privacy, and end-to-end runs.

use drip_code::Bug;
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build_for, build_to_run, check_and_make, format};
use drip_engine::live::own_effects;
use drip_engine::window::Seen;
use drip_vm::Limits;
use live::{MadeUp, Outcome};

#[expect(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1_000,
    copies: 10_000_000,
    bytes: 64 << 20,
    event: 1 << 20,
};

fn sources<'a>(code: &'a str, extras: &[(&'a str, &'a str, bool)]) -> Vec<Source<'a>> {
    let mut all = vec![Source {
        name: "main",
        text: code,
        plugin: false,
    }];
    for &(name, text, plugin) in extras {
        all.push(Source { name, text, plugin });
    }
    all
}

fn check_codes(code: &str, extras: &[(&str, &str, bool)]) -> (Option<App>, Vec<String>, String) {
    let srcs = sources(code, extras);
    let files: Vec<(&str, &str)> = srcs.iter().map(|it| (it.name, it.text)).collect();
    let checked = check_and_make(&srcs, &maker::run);
    let codes = checked
        .errors
        .iter()
        .map(|it| it.code.to_string())
        .collect();
    let shown = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    (checked.app, codes, shown)
}

fn run_tests(code: &str, extras: &[(&str, &str, bool)]) -> Vec<(String, Outcome)> {
    let (app, _, shown) = check_codes(code, extras);
    let app = app.unwrap_or_else(|| panic!("check failed:\n{shown}"));
    let tests: Vec<usize> = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Test(_)))
        .collect();
    let built = build_to_run(&app, &tests).unwrap_or_else(|e| panic!("{e:?}"));
    let mut out = Vec::new();
    for (at, &id) in tests.iter().enumerate() {
        let name = app.decls[id].name.clone();
        let outcome = live::run_test(
            &built.module,
            &built.runs[at].earlier,
            &built.runs[at].start,
            LIMITS,
            &mut MadeUp { left: 100_000 },
            &mut Seen::default(),
            live::Eyes::default(),
        );
        out.push((name, outcome));
    }
    out
}

/// A function that is a value leads to code and to what it took along, and both belong to the thread that made it.
#[test]
fn a_function_never_goes_to_another_thread() {
    let hidden = [
        "worker fn bad(all: [() -> int]) -> int { all.len }",
        "worker fn bad(all: [text: (int) -> int]) -> int { all.len }",
        "worker fn bad(f: (() -> int)?) -> int { 1 }",
        "worker fn bad(n: int) -> [() -> int] { [() => n] }",
        "worker fn bad(n: int) -> (() -> int)? { nil }",
        "type Job { run: () -> int }\nworker fn bad(job: Job) -> int { 1 }",
        "type Job { run: () -> int }\nworker fn bad(n: int) -> [Job] { [Job { run: () => n }] }",
        "enum Job { None, Run(does: () -> int) }\nworker fn bad(job: Job) -> int { 1 }",
        "type Box<T> { it: T }\nworker fn bad(box: Box<() -> int>) -> int { 1 }",
        "enum Bad { Later(does: () -> int) }\nworker fn bad(n: int) -> int!Bad { n }",
        "type Job { run: () -> int }\ntype Deep { all: [text: [Job]] }\nworker fn bad(deep: Deep) -> int { 1 }",
    ];
    for case in hidden {
        let (app, codes, shown) = check_codes(case, &[]);
        assert!(app.is_none(), "should fail: {case}\n{shown}");
        assert!(
            codes.iter().any(|it| it == "E074"),
            "{case}: {codes:?}\n{shown}"
        );
    }
    // `T: Save` is filled in where it's called.
    let calls = [
        "worker fn echo<T: Save>(x: T) -> int { 1 }\nfn main() { let n = echo(() => 1) }",
        "type Job { run: () -> int }\nworker fn echo<T: Save>(x: T) -> int { 1 }\nfn main() { let n = echo([Job { run: () => 1 }]) }",
    ];
    for case in calls {
        let (app, _, shown) = check_codes(case, &[]);
        assert!(app.is_none(), "should fail: {case}\n{shown}");
    }
}

/// Inside of a worker a function is as good a value as any other, as long as it only works something out.
#[test]
fn a_worker_has_functions_of_its_own() {
    let outcomes = run_tests(
        r#"
        type Step { name: text, run: (int) -> int }

        let steps = [Step { name: "add", run: it => it + 1 }, Step { name: "double", run: it => it * 2 }]

        fn twice(run: (int) -> int) -> (int) -> int { it => run(run(it)) }

        worker fn all(n: int, by: int) -> [int] {
          var runs: [(int) -> int] = []
          for i in 0..n { runs.push(it => it * by + i) }
          var out: [int] = []
          for run in runs { out.push(twice(run)(1)) }
          for step in steps { out.push(step.run(n)) }
          return out
        }

        // It rests many times in the middle of this, and cleanup runs, while the functions hold their lists.
        worker fn long(n: int) -> int {
          var runs: [() -> int] = []
          for i in 0..100 {
            let mine = [i, i + 1]
            runs.push(() => mine[0] + mine[1])
          }
          var sum = 0
          for i in 0..n {
            let gone = ["{i}"]
            sum += runs[i % 100]() + gone.len
          }
          return sum
        }

        test "taken along" {
          check(all(2, 3) == [9, 13, 3, 4])
          check(all(2, 3) == [9, 13, 3, 4])
        }
        test "at rest" { check(long(400000) == 40400000) }
        "#,
        &[],
    );
    assert_eq!(outcomes.len(), 2);
    for (name, outcome) in outcomes {
        let bug = match outcome {
            Outcome::Gave(_) => continue,
            Outcome::Bug(failure) => failure.to_string(),
            _ => "it stopped".into(),
        };
        panic!("{name}: {bug}");
    }

    // One that uses state isn't allowed, also when only a value leads to it.
    let state = "state n = 0\n";
    let cases = [
        (
            "E055",
            "worker fn bad() -> int {\n  let f = () => { n += 1 }\n  f()\n  return 1\n}",
        ),
        (
            "E051",
            "fn bump() { n += 1 }\nlet runs = [bump]\nworker fn bad() -> int {\n  runs[0]()\n  return 1\n}",
        ),
        (
            "E055",
            "worker fn bad() -> int {\n  let all = [() => n]\n  return all[0]()\n}",
        ),
        (
            "E055",
            "let read = () => n\nworker fn bad() -> int { read() }",
        ),
        (
            "E055",
            "fn get() -> int { n }\nlet all = [get]\nlet more = all\nworker fn bad() -> int { more[0]() }",
        ),
        (
            "E055",
            "fn make() -> () -> int { () => n }\nworker fn bad() -> int { make()() }",
        ),
        (
            "E055",
            "fn make() -> () -> int { () => n }\nlet read = make()\nfn call() -> int { read() }\nworker fn bad() -> int { call() }",
        ),
        (
            "E051",
            "let go = () => { back() }\nworker fn bad() -> int {\n  go()\n  return 1\n}",
        ),
    ];
    for (code, case) in cases {
        let (app, codes, shown) = check_codes(&format!("{state}{case}"), &[]);
        assert!(app.is_none(), "should fail: {case}\n{shown}");
        assert_eq!(codes, [code], "{shown}");
    }
    // Without a worker each of these is fine, and so is one that the worker never gets to.
    let (app, _, shown) = check_codes(
        "state n = 0\nlet read = () => n\nlet more = () => 1\nworker fn good() -> int { more() }\nfn main() { log(\"{read() + good()}\") }",
        &[],
    );
    assert!(app.is_some(), "{shown}");
}

#[test]
fn syntax_formatting_and_contextual_keyword() {
    let code = r#"let worker = 1

pub worker fn double(n: int) -> int { n * 2 }

fn main() {
  let x = double(worker)
  log("{x}")
}
"#;
    let formatted = format(code).unwrap();
    assert_eq!(formatted, code);
    assert_eq!(format(&formatted).unwrap(), code);
    let (app, codes, shown) = check_codes(code, &[]);
    assert!(app.is_some(), "{shown}");
    assert!(codes.is_empty(), "{shown}");
}

#[test]
fn a_bracket_without_an_end_ends_before_the_worker() {
    let shown = |word: &str| {
        let code = format!("fn first() {{ log(\"a\"\n{word} fn next() -> int {{ 1 }}\n");
        let (_, _, shown) = check_codes(&code, &[]);
        shown.replace(word, "WORD")
    };
    assert_eq!(shown("worker"), shown("single"));
}

#[test]
fn refuses_scope_and_uncopyable_types() {
    // `in Scope` and nested inside `scope { }` are both refused on a `worker fn`.
    for case in [
        "scope Account(key id: text) { }\nworker fn bad() -> int in Account { 1 }",
        "scope Account(key id: text) { worker fn bad() -> int { 1 } }",
    ] {
        let (app, _, shown) = check_codes(case, &[]);
        assert!(app.is_none(), "should fail: {case}\n{shown}");
    }

    // Function, view, scope, handle, and unbounded generic `<T>` are refused.
    let cases = [
        "worker fn bad(f: () -> int) -> int { f() }",
        "worker fn bad() -> () -> int { () => 1 }",
        "worker fn bad(v: view) -> int { 1 }",
        "scope Account(key id: text) { }\nworker fn bad(a: Account) -> int { 1 }",
        "type Handle { }\nworker fn bad(h: Handle) -> int { 1 }",
        "worker fn bad<T>(x: T) -> T { x }",
    ];
    for case in cases {
        let (app, codes, shown) = check_codes(case, &[]);
        assert!(app.is_none(), "should fail: {case}\n{shown}");
        assert!(
            codes.iter().any(|c| c == "E074"),
            "expected E074 for {case}, got {codes:?}\n{shown}"
        );
    }

    // Generic `<T: Save>` is allowed.
    let (app, codes, shown) = check_codes(
        r#"
        worker fn echo<T: Save>(x: T) -> T { x }
        test "generic save" { check(echo(42) == 42) }
        "#,
        &[],
    );
    assert!(app.is_some() && codes.is_empty(), "{shown}");
}

#[test]
fn body_must_be_pure_and_call_site_may_pause() {
    let http = ("http", include_str!("plugins/http.drip"), true);
    let bad_bodies = [
        "state n = 0\nworker fn bad() -> int { n }",
        "state n = 0\nworker fn bad() { n = 1 }",
        "worker fn bad() { wait(1ms) }",
        "worker fn bad() { toast(\"hi\") }",
        "worker fn bad() { back() }",
        "screen Home() { text(\"x\") }\nworker fn bad() { open(Home()) }",
        "worker fn bad() -> int { Random.int(1, 6) }",
        "worker fn bad() -> time { Clock.now() }",
        "worker fn a() -> int { 1 }\nworker fn bad() -> int { a() }",
        "fn risky() -> int! { fail(\"no\") }\nworker fn bad() -> int { risky() else undo }",
        "fn risky() -> int! { fail(\"no\") }\nfn ends() -> int { risky() else undo }\nworker fn bad() -> int { ends() }",
        "scope Account(key id: text) { }\nworker fn bad() { Account.open(\"a\") }",
        "use http\nneeds Http(\"a.com\")\nworker fn bad() -> text! { let p = Http.get(\"/\") else fail\nreturn p.body }",
    ];
    for case in bad_bodies {
        let (app, _, shown) = check_codes(case, &[http]);
        assert!(app.is_none(), "expected error for:\n{case}\n{shown}");
    }

    let (_, codes, shown) = check_codes(
        "fn risky() -> int! { fail(\"no\") }\nworker fn bad() -> int { risky() else undo }",
        &[],
    );
    assert!(codes.iter().any(|it| it == "E053"), "{shown}");
    let (_, codes, shown) = check_codes(
        "worker fn one() -> int { 1 }\nworker fn bad() -> int { one() }",
        &[],
    );
    assert_eq!(codes, ["E051"], "{shown}");
    assert!(
        shown.contains("`one` is a `worker fn`, so whoever calls it waits"),
        "{shown}"
    );

    // Calling a `worker fn` in draw or file `let` is refused because it pauses.
    let bad_calls = [
        "worker fn work() -> int { 1 }\nscreen Home() { text(\"{work()}\") }",
        "worker fn work() -> int { 1 }\nlet x = work()",
    ];
    for case in bad_calls {
        let (app, _, shown) = check_codes(case, &[]);
        assert!(app.is_none(), "expected error for:\n{case}\n{shown}");
    }

    // W01 warns when state read before a worker call is written back after it.
    let (app, codes, shown) = check_codes(
        r#"
        state count = 0
        worker fn slow(n: int) -> int { n + 1 }
        fn bump() {
          let before = count
          let next = slow(before)
          if next > 0 { count = before + 1 }
        }
        "#,
        &[],
    );
    assert!(app.is_some(), "{shown}");
    assert!(codes.iter().any(|c| c == "W01"), "expected W01: {shown}");

    // A worker may change the records that it made, and its copy of an input.
    let results = run_tests(
        r#"
        type Box { n: int }
        worker fn good(box: Box) -> int {
          box.n += 1
          let own = Box { n: 10 }
          own.n += box.n
          return own.n
        }
        test "own records" {
          let box = Box { n: 1 }
          check(good(box) == 12 && box.n == 1)
        }
        "#,
        &[],
    );
    assert!(matches!(results[0].1, Outcome::Gave(_)));

    // Top-level `let` constant, pure helper, `log`, and `span` are allowed inside `worker fn`.
    let (app, codes, shown) = check_codes(
        r#"
        let BASE = 10
        fn helper(n: int) -> int { n + BASE }
        worker fn compute(n: int) -> int {
          log("running")
          return span("work") { helper(n) }
        }
        test "pure body" { check(compute(5) == 15) }
        "#,
        &[],
    );
    assert!(app.is_some() && codes.is_empty(), "{shown}");
}

#[test]
fn privacy_is_preserved_across_worker_border() {
    // Cannot log a private input inside a worker body.
    let (app, _, shown) = check_codes(
        r#"
        worker fn bad(secret: private text) -> int {
          log(secret)
          return 1
        }
        "#,
        &[],
    );
    assert!(app.is_none(), "private value should not log:\n{shown}");

    // Cannot return a private input as plain text.
    let (app, _, shown) = check_codes(
        r#"
        worker fn bad(secret: private text) -> text { secret }
        "#,
        &[],
    );
    assert!(app.is_none(), "private value should not unbox:\n{shown}");

    // Returning `private text` stays private at the caller and carries `~` in the emitted effect name.
    let (app, codes, shown) = check_codes(
        r#"
        worker fn keep(secret: private text) -> private text { secret }
        state saved_secret: private text = ""
        fn main() {
          let s: private text = "top-secret"
          saved_secret = keep(s)
        }
        "#,
        &[],
    );
    let app = app.unwrap_or_else(|| panic!("{shown}"));
    assert!(codes.is_empty(), "{shown}");
    let main = app
        .decls
        .iter()
        .position(|it| it.name == "main" && matches!(it.kind, DeclKind::Fn(_)))
        .unwrap();
    let built = build_for(&app, &[main], &|_, _| true).unwrap();
    let worker_effect = built
        .module
        .effects
        .iter()
        .find(|e| e.name.starts_with(drip_code::needs::WORKER))
        .expect("worker effect");
    assert!(
        drip_code::needs::hidden(&worker_effect.name).is_some(),
        "expected privacy mark on {}",
        worker_effect.name
    );
}

#[test]
fn release_capability_required_only_when_used() {
    assert!(own_effects().any(|e| e == "worker"));

    let check_asks = |code: &str| {
        let (app, _, shown) = check_codes(code, &[]);
        let app = app.unwrap_or_else(|| panic!("{shown}"));
        let main = app
            .decls
            .iter()
            .position(|it| it.name == "main" && matches!(it.kind, DeclKind::Fn(_)))
            .unwrap();
        let built = build_for(&app, &[main], &|_, _| true).unwrap();
        built.asks().into_iter().map(|a| a.name).collect::<Vec<_>>()
    };

    let without = check_asks("fn main() { log(\"hi\") }");
    assert!(!without.iter().any(|n| n == "worker"), "{without:?}");

    let unused = check_asks("worker fn w(x: int) -> int { x + 1 }\nfn main() { log(\"hi\") }");
    assert!(!unused.iter().any(|n| n == "worker"), "{unused:?}");

    let used = check_asks("worker fn w(x: int) -> int { x + 1 }\nfn main() { log(\"{w(1)}\") }");
    assert!(used.iter().any(|n| n == "worker"), "{used:?}");
}

#[test]
fn record_isolation_json_decode_and_together() {
    let json = ("json", include_str!("../../../plugins/json.drip"), true);
    let code = r#"
use json

type Item { name: text, count: int }

worker fn update_copy(item: Item) -> Item {
  Item { ..item, name: "changed", count: item.count + 1 }
}

worker fn echo_item(item: Item) -> Item { item }

worker fn parse_items(raw: text) -> [Item]! {
  json.decode(raw)
}

worker fn double_ok(n: int) -> int! { n * 2 }

test "record copy isolation and inequality" {
  let sent = Item { name: "orig", count: 1 }
  let back = update_copy(sent)
  let same_fields = echo_item(sent)
  check(sent.name == "orig" && sent.count == 1)
  check(back.name == "changed" && back.count == 2)
  check(back != sent && same_fields != sent)
  same_fields.name = "again"
  check(sent.name == "orig" && same_fields.name == "again")
}

test "json decode in worker" {
  let raw = "[\{\"name\":\"a\",\"count\":3},\{\"name\":\"b\",\"count\":7}]"
  let items = parse_items(raw) else fail
  check(items.len == 2 && items[0].name == "a" && items[1].count == 7)
}

worker fn gaps(raw: text) -> [int?]! { json.decode(raw) }

worker fn turned(all: [text: Item?]) -> [text: Item?] { all }

test "what isn't there goes to a worker and back" {
  let all = gaps("[1, null, 3]") else fail
  check(all == [1, nil, 3])
  check(json.encode(all) == "[1,null,3]")
  let back = turned(["a": nil, "b": Item { name: "x", count: 2 }])
  check(back.len == 2 && back.has("a") && back["a"] == nil)
  check(back["b"]?.count == 2)
}

test "together runs workers in parallel" {
  let a, b = together(double_ok(10), double_ok(21)) else fail
  check(a == 20 && b == 42)
}
"#;
    let results = run_tests(code, &[json]);
    assert_eq!(results.len(), 4);
    for (name, outcome) in results {
        match outcome {
            Outcome::Gave(values) => {
                assert_eq!(values, vec![drip_code::border::Value::Nil], "{name}");
            }
            Outcome::Bug(f) => panic!("{name}: bug {f}"),
            Outcome::Stopped => panic!("{name}: stopped"),
            Outcome::TooLong(_) => panic!("{name}: too long"),
            Outcome::Needs(e) => panic!("{name}: needs {e}"),
        }
    }
}

#[test]
fn worker_bugs_and_together_cancellation() {
    let code = r#"
worker fn boom(xs: [int]) -> int! { xs[99] }
worker fn spin() -> int! {
  var i = 0
  while true { i += 1 }
  return i
}

test "bug stops event" {
  let a = boom([1, 2]) else fail
  check(a < 0)
}

test "bug inside together cancels sibling" {
  let a, b = together(boom([1]), spin()) else fail
  check(a + b < 0)
}

// The order in which the threads end changes nothing: the one that was asked first is told first.
test "the first one is told first" {
  let a, b = together(spin(), boom([1])) else fail
  check(a + b < 0)
}

test "infinite loop hits time limit" {
  let a = spin() else fail
  check(a < 0)
}
"#;
    let results = run_tests(code, &[]);
    assert_eq!(results.len(), 4);
    for (name, expected) in [
        ("the first one is told first", Bug::Time),
        ("bug stops event", Bug::Range),
        ("bug inside together cancels sibling", Bug::Range),
        ("infinite loop hits time limit", Bug::Time),
    ] {
        let (_, outcome) = results.iter().find(|(n, _)| n == name).unwrap();
        match outcome {
            Outcome::Bug(failure) => {
                assert_eq!(failure.bug, expected, "{name}: got {failure}");
                assert!(!failure.places.is_empty(), "{name}: expected stack places");
            }
            _ => panic!("{name}: expected bug {expected:?}"),
        }
    }
}
