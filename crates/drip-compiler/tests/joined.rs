//! `joined` boolean paths on a `canvas`: compiler, engine, RTL mirroring, limits, and `has joined` capability.

use drip_code::border::{APP, Interpreter};
use drip_code::can::Can;
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Form, Joining, Shape, Step};
use drip_engine::live::{Live, Out, Outside};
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

fn window_bytes(rtl: bool) -> Vec<u8> {
    let mut out = vec![9u8];
    for n in [200i32, 200] {
        out.extend(n.to_le_bytes());
    }
    out.extend(1.0f32.to_le_bytes());
    out.extend(1.0f32.to_le_bytes());
    for n in [0i32; 5] {
        out.extend(n.to_le_bytes());
    }
    out.push(0); // dark
    out.push(1); // less_motion
    out.push(u8::from(rtl));
    out.extend(200i32.to_le_bytes());
    out
}

fn run_canvas(text: &str, rtl: bool) -> (Vec<Shape>, Vec<String>) {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    assert!(shown.is_empty(), "{shown}\n{text}");
    let app = checked.app.unwrap();
    let main = app.decls.iter().position(|d| d.name == "main").unwrap();
    let built = build_to_run(&app, &[main]).unwrap_or_else(|e| panic!("{e:?}"));
    if let Err(e) = &built.runs[0].func {
        panic!("{e:?}");
    }
    let used: Vec<String> = Can::used(&built.module)
        .into_iter()
        .map(|it| it.key())
        .collect();
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
    live.tick(&mut said, 1_000);
    live.deliver(&mut said, &window_bytes(rtl)).unwrap();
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
    (shapes, used)
}

#[test]
fn joined_all_four_ops_and_rtl_mirroring() {
    let src = r#"
screen Home() {
  canvas("Boolean shapes", width: 100, height: 100) { _, _ =>
    let a = svg_path("M10 10h40v40h-40z")
    let b = svg_path("M30 10h40v40h-40z")
    let c = svg_path("M20 20h20v20h-20z")
    return [
      joined(a, [.And(b), .Without(c), .Common(a), .Either(b)], fill: .accent, line: .ink, stroke: 2)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let (ltr, used) = run_canvas(src, false);
    assert!(used.iter().any(|k| k == "draw.joined"));
    assert_eq!(ltr.len(), 1);
    let Form::Joined { first, joinings } = &ltr[0].form else {
        panic!("expected Form::Joined, got {:?}", ltr[0].form);
    };
    assert_eq!(first[0], Step::Move([10.0, 10.0]));
    assert_eq!(joinings.len(), 4);
    assert_eq!(joinings[0].0, Joining::And);
    assert_eq!(joinings[1].0, Joining::Without);
    assert_eq!(joinings[2].0, Joining::Common);
    assert_eq!(joinings[3].0, Joining::Either);

    // In RTL across width 100, x=10 mirrors to 90, x=30 mirrors to 70.
    let (rtl, _) = run_canvas(src, true);
    let Form::Joined { first, joinings } = &rtl[0].form else {
        panic!("expected Form::Joined");
    };
    assert_eq!(first[0], Step::Move([90.0, 10.0]));
    assert_eq!(joinings[0].1[0], Step::Move([70.0, 10.0]));
}

#[test]
fn empty_ops_collapses_to_plain_path_and_too_many_ops_stops_safely() {
    let empty_ops = r#"
screen Home() {
  canvas("Plain", width: 100, height: 100) { _, _ =>
    [joined(svg_path("M0 0h20v20z"), [], fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    let (shapes, _) = run_canvas(empty_ops, false);
    assert_eq!(shapes.len(), 1);
    assert!(matches!(shapes[0].form, Form::Path(_)));

    let too_many = r#"
screen Home() {
  canvas("Too many", width: 100, height: 100) { _, _ =>
    var joinings: [Joining] = []
    for _ in 0..65 { joinings.push(.And(svg_path("M0 0h10v10z"))) }
    return [joined(svg_path("M0 0h10v10z"), joinings, fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    let (shapes, _) = run_canvas(too_many, false);
    assert!(
        shapes.is_empty(),
        "over 64 ops should stop canvas cleanly and show empty"
    );
}

#[test]
fn plain_canvas_does_not_require_joined_and_has_joined_works() {
    let plain = r#"
screen Home() {
  canvas("Plain", width: 100, height: 100) { _, _ =>
    [path(svg_path("M0 0h20v20z"), fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    let (_, used) = run_canvas(plain, false);
    assert!(!used.iter().any(|k| k == "draw.joined"));

    let guarded = r#"
screen Home() {
  if has joined {
    canvas("J", width: 100, height: 100) { _, _ =>
      [joined(svg_path("M0 0h20v20z"), [.And(svg_path("M10 0h20v20z"))], fill: .accent)]
    }
  } else {
    text("fallback")
  }
}
fn main() { go(Home()) }
"#;
    let (shapes, used) = run_canvas(guarded, false);
    assert_eq!(shapes.len(), 1);
    assert!(used.iter().any(|k| k == "draw.joined"));
}
