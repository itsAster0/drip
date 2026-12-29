//! Tests for `.Name` starting a new item/statement on a new line, and `.name` staying a chain with comma fix.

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
    fix(&sources, &[], &|_, _| Ok(vec![]))[0].clone()
}

#[test]
fn capital_case_starts_new_item_in_list_map_call_and_blocks() {
    let code = r#"
enum Part {
  One(n: int)
  Two(s: text)
}

fn pair(a: Weekday, b: Weekday) -> [Weekday] {
  [
    a
    b
  ]
}

fn main() -> [int] {
  let days: [Weekday] = [
    .Monday
    .Tuesday
    .Wednesday
  ]
  let parts: [Part] = [
    .One(1)
    .Two("hi")
    .One(3)
  ]
  let weights: [Weekday: int] = [
    .Monday: 10
    .Tuesday: 20
  ]
  let both = pair(
    .Thursday
    .Friday
  )
  // Chaining with lowercase `.method()` still works across line breaks inside lists and calls.
  let chained = [
    [1, 2, 3]
      .filter(x => x > 1)
      .map(x => x * 10)
      .sum()
  ]
  return [
    days.len,
    parts.len,
    (weights[.Monday] ?? 0) + (weights[.Tuesday] ?? 0),
    both.len,
    chained[0],
  ]
}
"#;
    assert_eq!(eval(code), "[3, 3, 30, 2, 50]");
}

#[test]
fn capital_case_after_statement_in_if_and_match_does_not_chain() {
    // Before this change, `log("a")\n  .Monday` was read as `log("a").Monday` ("nil has no Monday").
    // Now `.Monday` is parsed as a separate statement, so an `if`/`match` value branch reports E044 (not E008).
    let in_if = r#"
fn pick(ok: bool) -> Weekday {
  if ok {
    log("a")
    .Monday
  } else {
    .Tuesday
  }
}
"#;
    let checked = check(&source(in_if));
    assert!(
        checked.errors.iter().any(|e| e.code == "E044"),
        "expected E044 (branch must be one expr or leave), got {:?}",
        checked.errors
    );
    assert!(
        !checked.errors.iter().any(|e| e.code == "E008"),
        "should not chain `.Monday` onto `log(\"a\")`: {:?}",
        checked.errors
    );

    let in_match = r#"
fn pick(ok: bool) -> Weekday {
  match Weekday.Monday {
    .Monday => {
      log("a")
      .Tuesday
    }
    _ => .Wednesday
  }
}
"#;
    let checked = check(&source(in_match));
    assert!(
        checked.errors.iter().any(|e| e.code == "E044"),
        "expected E044, got {:?}",
        checked.errors
    );
    assert!(
        !checked.errors.iter().any(|e| e.code == "E008"),
        "should not chain `.Tuesday` onto `log(\"a\")`: {:?}",
        checked.errors
    );
}

#[test]
fn lowercase_dot_stays_chain_and_suggests_comma_fix_in_lists_and_calls() {
    // Two theme colours in a list without comma.
    let colors = "fn f() -> [Color] {\n  [\n    .ink\n    .accent\n  ]\n}\n";
    let checked = check(&source(colors));
    assert_eq!(checked.errors.len(), 1, "{:?}", checked.errors);
    assert_eq!(checked.errors[0].code, "E008");
    assert!(
        checked.errors[0]
            .fix
            .as_deref()
            .unwrap_or("")
            .contains("`,`"),
        "{:?}",
        checked.errors[0]
    );
    let fixed = apply_fix(colors);
    assert_eq!(
        fixed,
        "fn f() -> [Color] {\n  [\n    .ink,\n    .accent\n  ]\n}\n"
    );
    assert!(
        check(&source(&fixed)).errors.is_empty(),
        "{:?}",
        check(&source(&fixed)).errors
    );

    // Three theme colours in a list without commas (multi-round `drip fix`).
    let three = "fn f() -> [Color] {\n  [\n    .ink\n    .accent\n    .card\n  ]\n}\n";
    let fixed_three = apply_fix(three);
    assert_eq!(
        fixed_three,
        "fn f() -> [Color] {\n  [\n    .ink,\n    .accent,\n    .card\n  ]\n}\n"
    );
    assert!(check(&source(&fixed_three)).errors.is_empty());

    // Hex colour followed by `.accent` without comma.
    let hex_then_theme = "fn f() -> [Color] {\n  [\n    #FFFFFF\n    .accent\n  ]\n}\n";
    let fixed_hex = apply_fix(hex_then_theme);
    assert_eq!(
        fixed_hex,
        "fn f() -> [Color] {\n  [\n    #FFFFFF,\n    .accent\n  ]\n}\n"
    );
    assert!(check(&source(&fixed_hex)).errors.is_empty());

    // View call `text("Hi"\n  .small)` without comma.
    let view_call = "view V() {\n  text(\n    \"Hi\"\n    .small\n  )\n}\n";
    let checked_view = check(&source(view_call));
    assert_eq!(checked_view.errors.len(), 1, "{:?}", checked_view.errors);
    assert_eq!(checked_view.errors[0].code, "E008");
    let fixed_view = apply_fix(view_call);
    assert_eq!(
        fixed_view,
        "view V() {\n  text(\n    \"Hi\",\n    .small\n  )\n}\n"
    );
    assert!(check(&source(&fixed_view)).errors.is_empty());

    // Outside a list/call, a broken `.field` on a new line does NOT suggest adding a comma.
    let outside = "fn f(s: text) -> int {\n  s\n    .small\n}\n";
    let checked_out = check(&source(outside));
    assert_eq!(checked_out.errors.len(), 1);
    assert!(
        !checked_out.errors[0]
            .fix
            .as_deref()
            .unwrap_or("")
            .contains("`,`"),
        "{:?}",
        checked_out.errors[0]
    );
}

#[test]
fn formatter_keeps_capital_lists_comma_theme_lists_and_chains() {
    for src in [
        "let days: [Weekday] = [\n  .Monday\n  .Tuesday\n  .Wednesday\n]\n",
        "let colors: [Color] = [\n  .ink,\n  .accent,\n  .card\n]\n",
        "fn f(xs: [int]) -> [int] {\n  [\n    xs.filter(x => x > 0)\n      .map(x => x + 1)\n      .sum()\n  ]\n}\n",
        "fn f() -> [Weekday] {\n  pair(\n    .Monday\n    .Tuesday\n  )\n}\n",
    ] {
        let once = format(src).unwrap_or_else(|e| panic!("format failed for:\n{src}\n{e:?}"));
        assert_eq!(once, src, "format changed:\n{src}");
        assert_eq!(format(&once).unwrap(), once, "format not idempotent");
    }
}
