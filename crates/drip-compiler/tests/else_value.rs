//! Tests for `else value` after something that can fail.

use drip_compiler::{Source, build_to_run, check, fix, format, typed::DeclKind};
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

fn source(text: &str) -> [Source<'_>; 1] {
    [Source {
        name: "app",
        text,
        plugin: false,
    }]
}

fn eval(code: &str) -> String {
    let sources = source(code);
    let checked = check(&sources);
    assert!(
        checked.errors.is_empty(),
        "unexpected errors:\n{:?}\nin:\n{code}",
        checked.errors
    );
    let app = checked.app.expect("checked app");
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
        .expect("main");
    let mut built = build_to_run(&app, &[main]).expect("build_to_run");
    assert!(built.runs[0].func.is_ok(), "{:?}", built.runs[0].func);
    let mut time = live::MadeUp { left: 1000 };
    match live::run(
        built.module.clone(),
        &built.runs[0].start,
        LIMITS,
        &mut time,
    ) {
        Outcome::Bug(failure) => panic!("bug {:?}", failure.bug),
        Outcome::Gave(results) => built.show(main, &results).expect("show"),
        Outcome::Stopped | Outcome::TooLong(_) => panic!("stopped"),
        Outcome::Needs(effect) => panic!("needs {effect}"),
    }
}

fn apply_fix(code: &str) -> String {
    let sources = source(code);
    let fixed = fix(&sources, &[], &|_, _| Ok(vec![]));
    fixed[0].clone()
}

#[test]
fn else_value_gives_fallback_only_on_failure() {
    let code = r#"
state hits = 0
fn fallback() -> int {
  hits += 1
  return 99
}
fn parse(ok: bool) -> int! {
  if !ok { fail("bad") }
  return 42
}
fn main() -> [int] {
  let a = parse(true) else fallback()
  let b = parse(false) else fallback()
  return [a, b, hits]
}
"#;
    assert_eq!(eval(code), "[42, 99, 1]");
}

#[test]
fn else_nil_gives_maybe_and_preserves_maybe() {
    let code = r#"
fn get(ok: bool) -> int! {
  if !ok { fail("bad") }
  return 7
}
fn maybe_get(mode: int) -> int?! {
  if mode == 0 { fail("bad") }
  if mode == 1 { return nil }
  return 9
}
fn main() -> [int] {
  let a: int? = get(true) else nil
  let b: int? = get(false) else nil
  let c: int? = maybe_get(0) else nil
  let d: int? = maybe_get(1) else nil
  let e: int? = maybe_get(2) else nil
  let f: int? = get(false) else a
  return [a ?? -1, b ?? -1, c ?? -1, d ?? -1, e ?? -1, f ?? -1]
}
"#;
    assert_eq!(eval(code), "[7, -1, -1, -1, 9, 7]");
}

#[test]
fn else_value_record_vs_error_block() {
    let code = r#"
type Page { title: text }
fn load(ok: bool) -> Page! {
  if !ok { fail("missing") }
  return Page { title: "Home" }
}
fn with_record(ok: bool) -> text {
  let p = load(ok) else Page { title: "Fallback" }
  return p.title
}
fn with_block(ok: bool) -> text {
  let p = load(ok) else err { return err.message }
  return p.title
}
fn main() -> [text] {
  [with_record(true), with_record(false), with_block(false)]
}
"#;
    assert_eq!(eval(code), r#"["Home", "Fallback", "missing"]"#);
}

#[test]
fn else_value_precedence_chaining_and_if_let() {
    let code = r#"
fn get(n: int) -> int! {
  if n < 0 { fail("neg") }
  return n
}
fn opt(n: int) -> int? {
  if n < 0 { nil } else { n }
}
fn main() -> [int] {
  // Right side has precedence of `??`: `+` and `??` bind tighter than `else`.
  let a = get(-1) else 10 + 5
  let b = get(-1) else opt(-1) ?? 20
  let c = get(-1) else get(-2) else 30
  let d = get(-1) else get(40) else 30
  // In `if let` with and without parens, and with a variable name before `{`.
  let fallback: int? = 50
  var e = 0
  if let v = get(11) else nil { e = v }
  var f = 0
  if let v = get(-1) else fallback { f = v }
  var g = 0
  if let v = (get(12) else nil) { g = v }
  // Numeric promotion.
  let h: num = get(3) else 0.5
  let i: num = get(-1) else 0.5
  return [a, b, c, d, e, f, g, if h == 3.0 && i == 0.5 { 1 } else { 0 }]
}
"#;
    assert_eq!(eval(code), "[15, 20, 30, 40, 11, 50, 12, 1]");
}

#[test]
fn else_nil_on_nil_error() {
    let code = r#"
state ran = 0
fn ping(ok: bool) -> nil! {
  ran += 1
  if !ok { fail("down") }
}
fn main() -> int {
  ping(false) else nil
  ping(true) else nil
  return ran
}
"#;
    assert_eq!(eval(code), "2");
}

#[test]
fn drip_fix_swaps_else_on_maybe_and_or_else_on_error() {
    let on_maybe = "fn f(x: int?) -> int {\n  x else 0\n}\n";
    let checked = check(&source(on_maybe));
    assert_eq!(checked.errors.len(), 1);
    assert_eq!(checked.errors[0].code, "E015");
    let fixed = apply_fix(on_maybe);
    assert_eq!(fixed, "fn f(x: int?) -> int {\n  x ?? 0\n}\n");
    assert!(check(&source(&fixed)).errors.is_empty());

    let on_maybe_multiline = "fn f(x: int?) -> int {\n  x\n    else 0\n}\n";
    let fixed_ml = apply_fix(on_maybe_multiline);
    assert_eq!(fixed_ml, "fn f(x: int?) -> int {\n  x ?? 0\n}\n");
    assert!(check(&source(&fixed_ml)).errors.is_empty());

    let on_error = "fn g() -> int! { 1 }\nfn f() -> int {\n  g() ?? 0\n}\n";
    let checked = check(&source(on_error));
    assert_eq!(checked.errors.len(), 1);
    assert_eq!(checked.errors[0].code, "E015");
    let fixed = apply_fix(on_error);
    assert_eq!(
        fixed,
        "fn g() -> int! { 1 }\nfn f() -> int {\n  g() else 0\n}\n"
    );
    assert!(check(&source(&fixed)).errors.is_empty());

    let on_error_tight = "fn g() -> int! { 1 }\nfn f() -> int {\n  g()??0\n}\n";
    let fixed_tight = apply_fix(on_error_tight);
    assert_eq!(
        fixed_tight,
        "fn g() -> int! { 1 }\nfn f() -> int {\n  g() else 0\n}\n"
    );
    assert!(check(&source(&fixed_tight)).errors.is_empty());
}

#[test]
fn does_and_old_warnings_work_with_else_value() {
    let in_draw = r#"
effect Net { get() -> text! }
view Page() {
  let s = Net.get() else ""
  text(s)
}
"#;
    let checked = check(&source(in_draw));
    assert!(
        checked.errors.iter().any(|e| e.code == "E050"),
        "expected E050, got {:?}",
        checked.errors
    );

    let stale = r#"
effect Net { get() -> int! }
state total = 0
fn bump() {
  let old = total
  let extra = Net.get() else 0
  total = old + extra
}
"#;
    let checked = check(&source(stale));
    assert!(
        checked.errors.iter().any(|e| e.code == "W01"),
        "expected W01, got {:?}",
        checked.errors
    );
}

#[test]
fn named_else_argument_on_next_line_is_not_an_else_value() {
    // Named `else:` in `shader(..., else: .card)` must not be stolen by `else value` across a line break.
    let src = "fn f() {\n  box(width: 10, height: 10, fill: shader(\n    s\n    else: .card\n  )) { }\n}\n";
    let formatted = format(src);
    assert!(formatted.is_ok(), "unexpected parse error: {formatted:?}");
}

#[test]
fn formatter_keeps_else_value_forms() {
    for src in [
        "fn f() -> int? {\n  load() else nil\n}\n",
        "fn f() -> int {\n  load()\n    else 0\n}\n",
        "fn f() -> int {\n  first()\n    else second()\n    else 0\n}\n",
        "fn f() -> Page {\n  load() else Page { title: \"\" }\n}\n",
        "fn f() {\n  if let page = load() else nil {\n    use(page)\n  }\n}\n",
    ] {
        let once = format(src).unwrap_or_else(|e| panic!("format failed for:\n{src}\n{e:?}"));
        assert_eq!(once, src, "format changed:\n{src}");
        assert_eq!(format(&once).unwrap(), once, "format not idempotent");
    }
}
