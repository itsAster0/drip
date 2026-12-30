//! `svg_path`: build-time parsing for written-out SVG paths (with exact error spans and no runtime
//! parser in the module) and runtime parsing for dynamic texts (returning `[PathStep]!`).

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::svg_path::{self, Step as SvgStep};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Form, Shape, Step};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

fn check_src(text: &str) -> drip_compiler::Checked {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    check(&sources)
}

fn window_bytes() -> Vec<u8> {
    let mut out = vec![9u8];
    for n in [400i32, 800] {
        out.extend(n.to_le_bytes());
    }
    out.extend(1.0f32.to_le_bytes());
    out.extend(1.0f32.to_le_bytes());
    for n in [0i32; 5] {
        out.extend(n.to_le_bytes());
    }
    out.push(0); // dark
    out.push(1); // less_motion
    out.push(0); // rtl
    out.extend(400i32.to_le_bytes());
    out
}

fn run_canvas_shapes(text: &str) -> (usize, Vec<Shape>) {
    let checked = check_src(text);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    assert!(shown.is_empty(), "{shown}\n{text}");
    let app = checked.app.unwrap();
    let main = app.decls.iter().position(|d| d.name == "main").unwrap();
    let built = build_to_run(&app, &[main]).unwrap_or_else(|e| panic!("{e:?}"));
    if let Err(e) = &built.runs[0].func {
        panic!("{e:?}");
    }
    let funcs = built.module.funcs.len();
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
    live.tick(&mut said, 1_000);
    live.deliver(&mut said, &window_bytes()).unwrap();
    let start = live.vm.name(&built.runs[0].start);
    live.event(&mut said, APP, start, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    live.answer(&mut said, call.unwrap(), vec![]);
    let bytes = live.present(&mut said, &mut Letters).unwrap();
    let mut win = Window::default();
    win.apply(&bytes).unwrap();
    let shapes = win
        .screen
        .nodes
        .values()
        .filter_map(|node| match &node.content {
            Some(Content::Canvas(shapes)) => Some(shapes.clone()),
            _ => None,
        })
        .next()
        .unwrap_or_default();
    (funcs, shapes)
}

fn run_drip_test(text: &str) {
    let checked = check_src(text);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    assert!(shown.is_empty(), "{shown}\n{text}");
    let app = checked.app.unwrap();
    let tests: Vec<_> = app
        .decls
        .iter()
        .enumerate()
        .filter(|(_, d)| matches!(d.kind, drip_compiler::typed::DeclKind::Test(_)))
        .map(|(id, _)| id)
        .collect();
    assert!(!tests.is_empty(), "expected at least one test");
    let built = build_to_run(&app, &tests).unwrap_or_else(|e| panic!("{e:?}"));
    let stops: Vec<String> = (0..)
        .map_while(|at| built.stop(at))
        .map(str::to_owned)
        .collect();
    for (run, &id) in built.runs.iter().zip(&tests) {
        if let Err(e) = &run.func {
            panic!("test {} failed to build: {e:?}", app.decls[id].name);
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        let start = live.vm.name(&run.start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        if let Some(call) = call {
            live.answer(&mut said, call, vec![]);
        }
        let mut done = false;
        for out in &said.0 {
            if let Out::Ended { end, .. } = out {
                match end {
                    End::Done => done = true,
                    End::Bug => {
                        let why = live.vm.failure().map(|(_, it)| match it.bug {
                            Bug::Stop(number) => stops[number as usize].clone(),
                            bug => format!("{bug:?}"),
                        });
                        panic!("test `{}` failed: {why:?}", app.decls[id].name);
                    }
                    other => panic!("test `{}` ended with {other:?}", app.decls[id].name),
                }
            }
        }
        assert!(
            done,
            "test `{}` did not finish: {:?}",
            app.decls[id].name, said.0
        );
    }
}

#[test]
fn literal_svg_path_compiles_without_else_and_ships_no_parser() {
    let plain = r#"
screen Home() {
  canvas("Box", width: 40, height: 40) { _, _ =>
    [path([.Move(4, 4), .Line(20, 4), .Line(20, 20), .Close], fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    let literal = r#"
screen Home() {
  canvas("Box", width: 40, height: 40) { _, _ =>
    [path(svg_path("M4 4h16v16z"), fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    let dynamic = r#"
state d = "M4 4h16v16z"
screen Home() {
  canvas("Box", width: 40, height: 40) { _, _ =>
    [path(svg_path(d) else [], fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;

    let (plain_funcs, plain_shapes) = run_canvas_shapes(plain);
    let (lit_funcs, lit_shapes) = run_canvas_shapes(literal);
    let (dyn_funcs, dyn_shapes) = run_canvas_shapes(dynamic);

    // Literal svg_path produces the exact same steps as hand-written PathSteps
    assert_eq!(plain_shapes, lit_shapes);
    assert_eq!(plain_shapes, dyn_shapes);
    // And ships ZERO parser functions (same function count as hand-written path, strictly fewer than dynamic)
    assert_eq!(lit_funcs, plain_funcs);
    assert!(
        dyn_funcs > lit_funcs,
        "dynamic ({dyn_funcs}) should include parser functions absent from literal ({lit_funcs})"
    );
}

#[test]
fn literal_svg_path_errors_point_to_exact_span() {
    // Unknown command `X`
    let src = "fn f() -> [PathStep] { svg_path(\"M0 0 X10\") }";
    let checked = check_src(src);
    assert_eq!(checked.errors.len(), 1);
    let err = &checked.errors[0];
    assert_eq!(&src[err.span.start..err.span.end], "X");
    assert!(err.message.contains("Unknown SVG path command"));

    // Must start with M/m
    let src = "fn f() -> [PathStep] { svg_path(\"L10 20\") }";
    let checked = check_src(src);
    assert_eq!(checked.errors.len(), 1);
    assert_eq!(
        &src[checked.errors[0].span.start..checked.errors[0].span.end],
        "L"
    );

    // Invalid arc flag
    let src = "fn f() -> [PathStep] { svg_path(\"M0 0 A10 10 0 2 0 10 10\") }";
    let checked = check_src(src);
    assert_eq!(checked.errors.len(), 1);
    assert_eq!(
        &src[checked.errors[0].span.start..checked.errors[0].span.end],
        "2"
    );

    // With escape sequence before the error
    let src = "fn f() -> [PathStep] { svg_path(\"M0 0\\nX10\") }";
    let checked = check_src(src);
    assert_eq!(checked.errors.len(), 1);
    assert_eq!(
        &src[checked.errors[0].span.start..checked.errors[0].span.end],
        "X"
    );

    // Missing coordinate at end highlights closing quote
    let src = "fn f() -> [PathStep] { svg_path(\"M0 0 L10\") }";
    let checked = check_src(src);
    assert_eq!(checked.errors.len(), 1);
    assert_eq!(
        &src[checked.errors[0].span.start..checked.errors[0].span.end],
        "\""
    );
}

#[test]
fn dynamic_svg_path_requires_else_and_handles_errors() {
    let missing_else = r#"
fn f(d: text) -> [PathStep] { svg_path(d) }
"#;
    let checked = check_src(missing_else);
    assert!(
        !checked.errors.is_empty(),
        "dynamic svg_path without else must be a compile error"
    );

    let program = r#"
fn parse_or_empty(d: text) -> [PathStep] {
  svg_path(d) else []
}

fn parse_err(d: text) -> text {
  let steps = svg_path(d) else err { return err.message }
  return if steps.len >= 0 { "ok" } else { "bad" }
}

test "all commands match between literal and runtime" {
  let samples = [
    ""
    "  \t\n "
    "M4 4h16v16z"
    "M.5.5 1-2+3.5e1-4.25"
    "m10,20 5-5 -2,3Z"
    "M0 0 H10 V20 h-5 v-10 L0 0 z"
    "M0 0 C10 0 20 10 20 20 S30 40 40 40 s10 10 20 0"
    "M0 0 L10 10 S20 30 40 50"
    "M0 0 Q30 60 60 0 T120 0 t60 0"
    "M0 10 A10 10 0 0120 10 a10 10 0 10-20 0"
    "M0 0 A0 10 0 0010 20"
    "M5 5 A10 10 0 115 5"
  ]
  for s in samples {
    check(parse_err(s) == "ok")
  }
  check(parse_or_empty("M4 4h16v16z") == svg_path("M4 4h16v16z"))
  check(parse_or_empty("M.5.5 1-2+3.5e1-4.25") == svg_path("M.5.5 1-2+3.5e1-4.25"))
  check(parse_or_empty("M0 0 C10 0 20 10 20 20 S30 40 40 40") == svg_path("M0 0 C10 0 20 10 20 20 S30 40 40 40"))
  check(parse_or_empty("M0 0 Q30 60 60 0 T120 0") == svg_path("M0 0 Q30 60 60 0 T120 0"))

  // Errors never panic/bug and give a message
  let bad = ["L10 20", "M0 0 X10", "M0 0 A10 10 0 2 0 10 10", "M0 0,", "M0 0 L10", "M1e999 0", "M,10 10", "M0 0 10,,20", "M1e 0"]
  for s in bad {
    check(parse_err(s) != "ok")
    check(parse_or_empty(s).len == 0)
  }
}
"#;
    run_drip_test(program);
}

#[test]
fn runtime_arc_matches_compile_time_arc_closely() {
    let src = r#"
state d = "M0 10 A10 10 0 0120 10"
screen Home() {
  canvas("Arcs", width: 100, height: 100) { _, _ =>
    [
      path(svg_path("M0 10 A10 10 0 0120 10"), stroke: 2, line: .accent)
      path(svg_path(d) else [], stroke: 2, line: .accent)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let (_, shapes) = run_canvas_shapes(src);
    assert_eq!(shapes.len(), 2);
    let (Form::Path(a), Form::Path(b)) = (&shapes[0].form, &shapes[1].form) else {
        panic!("expected two paths");
    };
    assert_eq!(a.len(), b.len());
    for (sa, sb) in a.iter().zip(b.iter()) {
        match (sa, sb) {
            (Step::Move([ax, ay]), Step::Move([bx, by]))
            | (Step::Line([ax, ay]), Step::Line([bx, by])) => {
                assert!((ax - bx).abs() < 1e-4 && (ay - by).abs() < 1e-4);
            }
            (
                Step::Curve([ax1, ay1, ax2, ay2, ax, ay]),
                Step::Curve([bx1, by1, bx2, by2, bx, by]),
            ) => {
                assert!(
                    (ax1 - bx1).abs() < 1e-4
                        && (ay1 - by1).abs() < 1e-4
                        && (ax2 - bx2).abs() < 1e-4
                        && (ay2 - by2).abs() < 1e-4
                        && (ax - bx).abs() < 1e-4
                        && (ay - by).abs() < 1e-4
                );
            }
            (Step::Close, Step::Close) => {}
            _ => panic!("step mismatch: {sa:?} vs {sb:?}"),
        }
    }
    // Also verify drip_compiler::svg_path directly produces the same steps
    let rust_steps = svg_path::parse("M0 10 A10 10 0 0120 10").unwrap();
    assert_eq!(rust_steps.len(), a.len());
    assert!(matches!(rust_steps[0], SvgStep::Move(0.0, 10.0)));
}

#[test]
fn runtime_parser_agrees_with_rust_on_fuzzed_inputs() {
    let mut seed: u64 = 0x1234_5678_9ABC_DEF0;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let alphabet = b"MmLlHhVvCcSsQqTtAaZz0123456789.,+-eE ";
    let mut cases = Vec::new();
    for i in 0..150 {
        let len = (next() % 28) as usize;
        let mut s = String::new();
        if i % 2 == 0 {
            s.push('M');
        }
        for _ in 0..len {
            s.push(alphabet[(next() as usize) % alphabet.len()] as char);
        }
        let expected = svg_path::parse(&s).map(|v| v.len() as i64).unwrap_or(-1);
        cases.push((s, expected));
    }

    let mut script = String::from(
        "fn count_or_err(d: text) -> int {\n  let s = svg_path(d) else { return -1 }\n  return s.len\n}\ntest \"fuzz\" {\n",
    );
    for (s, expected) in &cases {
        let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
        script.push_str(&format!(
            "  check(count_or_err(\"{escaped}\") == {expected})\n"
        ));
    }
    script.push_str("}\n");
    run_drip_test(&script);
}
