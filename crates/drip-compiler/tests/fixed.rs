//! Tests for `num.fixed(digits)` and `int.fixed(digits)` and the E055 hint for `.show(..)`.

use drip_compiler::{Source, build_to_run, check, typed::DeclKind};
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

#[test]
fn fixed_matches_rust_on_non_halfway_values() {
    let values: &[f64] = &[
        0.0,
        1.0,
        -1.0,
        std::f64::consts::PI,
        -std::f64::consts::PI,
        0.1,
        0.2,
        0.3,
        0.1 + 0.2,
        123456.789,
        -123456.789,
        0.000123456789,
        99.9999,
        -99.9999,
        999999999.999,
        123456789012345.25,
        -123456789012345.25,
        9007199254740991.0,
        9007199254740992.0,
        -9007199254740992.0,
        1e16,
        -1e16,
        1e20,
        -1e20,
        1e22,
        -1e22,
        1e-10,
        1e-20,
    ];
    let mut lines = String::from("fn main() -> [text] {\n  [\n");
    let mut expected = Vec::new();
    for &v in values {
        for d in [0usize, 1, 2, 3, 6, 10, 15] {
            // Skip exact binary half-way points where Rust rounds half-to-even and Drip rounds half-away-from-zero.
            let frac = v.abs().fract();
            let scaled = frac * 10_f64.powi(d as i32);
            if v.abs() < 9007199254740992.0 && (scaled.fract() - 0.5).abs() < 1e-12 {
                continue;
            }
            let rust = format!("{v:.d$}");
            // Skip any exact negative zero from Rust (Drip never writes `-0.00`).
            let want = if rust.starts_with('-') && rust[1..].bytes().all(|b| b == b'0' || b == b'.')
            {
                rust[1..].to_string()
            } else {
                rust
            };
            let lit = format!("{v}");
            let lit = if lit.contains('.') {
                lit
            } else {
                format!("{lit}.0")
            };
            lines.push_str(&format!("    ({lit}).fixed({d}),\n"));
            expected.push(want);
        }
    }
    lines.push_str("  ]\n}\n");
    let got = eval(&lines);
    let want = format!(
        "[{}]",
        expected
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert_eq!(got, want);
}

#[test]
fn fixed_rounding_edges_int_specials_and_no_negative_zero() {
    let code = r#"
fn main() -> [text] {
  let zero = 0.0
  let neg_zero = -zero
  let nan = zero / zero
  let pos_inf = 1.0 / zero
  let neg_inf = -1.0 / zero
  let big_min = -9223372036854775807 - 1
  return [
    // Half away from zero (matches `show`).
    (0.5).fixed(0),
    (-0.5).fixed(0),
    (1.5).fixed(0),
    (2.5).fixed(0),
    (-2.5).fixed(0),
    (0.25).fixed(1),
    (-0.25).fixed(1),
    (0.125).fixed(2),
    (-0.125).fixed(2),
    // Never `-0.00`.
    neg_zero.fixed(0),
    neg_zero.fixed(2),
    (-0.001).fixed(2),
    (-0.4).fixed(0),
    // Carry across 9s.
    (9.999).fixed(2),
    (-9.999).fixed(2),
    (0.9999999999999999).fixed(15),
    // Clamped digits (< 0 and > 15).
    (3.14).fixed(-2),
    (3.14).fixed(20),
    // Int values including extremes.
    (0).fixed(0),
    (0).fixed(2),
    (42).fixed(3),
    (-42).fixed(2),
    (9223372036854775807).fixed(2),
    big_min.fixed(2),
    (42).fixed(-1),
    (42).fixed(20),
    // NaN, infinities, and huge floats match text interpolation.
    nan.fixed(2),
    pos_inf.fixed(2),
    neg_inf.fixed(2),
    (1000000000000000000000000000000.0).fixed(2),
  ]
}
"#;
    assert_eq!(
        eval(code),
        "[\"1\", \"-1\", \"2\", \"3\", \"-3\", \"0.3\", \"-0.3\", \"0.13\", \"-0.13\", \
         \"0\", \"0.00\", \"0.00\", \"0\", \"10.00\", \"-10.00\", \"1.000000000000000\", \
         \"3\", \"3.140000000000000\", \
         \"0\", \"0.00\", \"42.000\", \"-42.00\", \
         \"9223372036854775807.00\", \"-9223372036854775808.00\", \"42\", \"42.000000000000000\", \
         \"NaN\", \"inf\", \"-inf\", \"1000000000000000000000000000000.00\"]"
    );
}

#[test]
fn fixed_works_in_worker_let_and_rule() {
    let code = r#"
let pi = (3.14159).fixed(2)
let whole = (7).fixed(3)

type Price {
  amount: num
  rule amount.fixed(2) != "0.00", "Must not be zero"
}

let fallback_price = Price { amount: 9.0 }

worker fn format_many(xs: [num], n: int) -> text {
  "{xs.map(x => x.fixed(2)).join(", ")}|{n.fixed(1)}"
}

fn main() -> [text] {
  let ok = Price { amount: 1.25 } else fallback_price
  let bad = Price { amount: 0.001 } else fallback_price
  let from_worker = format_many([1.234, -0.001, 2.5], 42)
  return [pi, whole, ok.amount.fixed(2), bad.amount.fixed(2), from_worker]
}
"#;
    assert_eq!(
        eval(code),
        r#"["3.14", "7.000", "1.25", "9.00", "1.23, 0.00, 2.50|42.0"]"#
    );
}

#[test]
fn show_in_worker_suggests_fixed() {
    for code in [
        "worker fn f(x: num) -> text { x.show(digits: 2) }\n",
        "worker fn f(n: int) -> text { n.show() }\n",
    ] {
        let checked = check(&source(code));
        assert_eq!(checked.errors.len(), 1, "{:?}", checked.errors);
        assert_eq!(checked.errors[0].code, "E055");
        let fix = checked.errors[0].fix.as_deref().unwrap_or("");
        assert!(
            fix.contains(".fixed(..)"),
            "expected `.fixed(..)` in fix, got: {fix}"
        );
        assert!(
            fix.contains("language"),
            "expected mention of phone's language in fix, got: {fix}"
        );
    }
}
