//! Compiler, wire and engine tests for `strokes`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Event, MOST_STROKE_POINTS, StrokePoint, hears};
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

fn compile(source: &str) -> Result<(drip_code::Checked, String), Vec<(String, String)>> {
    let checked = check(&[Source {
        name: "main",
        text: source,
        plugin: false,
    }]);
    if !checked.errors.is_empty() {
        return Err(checked
            .errors
            .into_iter()
            .map(|error| (error.code.to_string(), error.message))
            .collect());
    }
    let app = checked.app.expect("checked app");
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main")
        .unwrap();
    let built = build_to_run(&app, &[main]).expect("build");
    assert!(built.runs[0].func.is_ok(), "{:?}", built.runs[0].func);
    Ok((built.module, built.runs[0].start.clone()))
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
}

impl Phone {
    fn new(source: &str, right_to_left: bool) -> Phone {
        let (module, start_name) = compile(source).expect("compiles");
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), module, None, &mut said);
        live.tick(&mut said, 1_000);
        let mut begins = Window::begins();
        if right_to_left {
            // Byte index 43 is `right_to_left` in Window event (1 + 4+4+4+4 + 16 + 4 + 1+1 + 1).
            let at = begins.len() - 5;
            begins[at] = 1;
        }
        live.deliver(&mut said, &begins).unwrap();
        let start = live.vm.name(&start_name);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
    }

    fn send_strokes(&mut self, node: u32, points: &[StrokePoint]) {
        let bytes = strokes_bytes(node, points);
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.draw();
    }

    fn has(&self, what: &str) -> bool {
        self.window
            .screen
            .to_string()
            .contains(&format!(" {what:?} size"))
    }
}

fn strokes_bytes(node: u32, points: &[StrokePoint]) -> Vec<u8> {
    let mut bytes = vec![25u8];
    bytes.extend(node.to_le_bytes());
    bytes.extend((points.len() as u16).to_le_bytes());
    for point in points {
        bytes.extend(point.x.to_le_bytes());
        bytes.extend(point.y.to_le_bytes());
        bytes.extend(point.force.to_le_bytes());
        bytes.extend(point.time.to_le_bytes());
    }
    bytes
}

#[test]
fn strokes_delivers_points_in_units_and_mirrors_rtl() {
    let source = r#"
state summary = "none"

screen Home() {
  column {
    text(summary)
    box(width: 200, height: 100) {
      canvas("Pad", width: .fill, height: .fill) { _, _ => [] }
      strokes { points =>
        let first = points[0]
        let last = points[points.len - 1]
        summary = "n={points.len} a={round(first.x)},{round(first.y)},{round(first.force * 10)},{first.time} b={round(last.x)},{round(last.y)},{last.time}"
      }
    }
  }
}

fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(source, false);
    let pad = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears & hears::STROKES != 0)
        .map(|(&id, _)| id)
        .expect("expected a box hearing strokes");
    let unit = 1.0f32;
    let sample = [
        StrokePoint {
            x: 10.0 * unit,
            y: 20.0 * unit,
            force: 0.5,
            time: 0,
        },
        StrokePoint {
            x: 40.0 * unit,
            y: 50.0 * unit,
            force: 0.8,
            time: 12,
        },
    ];
    phone.send_strokes(pad, &sample);
    assert!(
        phone.has("n=2 a=10,20,5,0 b=40,50,12"),
        "unexpected LTR summary:\n{}",
        phone.window.screen
    );

    let mut mirrored = Phone::new(source, true);
    let mirrored_pad = mirrored
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears & hears::STROKES != 0)
        .map(|(&id, _)| id)
        .expect("expected RTL box hearing strokes");
    mirrored.send_strokes(mirrored_pad, &sample);
    assert!(
        mirrored.has("n=2 a=190,20,5,0 b=160,50,12"),
        "unexpected RTL summary:\n{}",
        mirrored.window.screen
    );
}

#[test]
fn strokes_wire_rejects_bad_counts_and_values() {
    let empty = strokes_bytes(1, &[]);
    assert_eq!(
        Event::read(&empty).unwrap_err().what,
        "wrong count of stroke points"
    );

    let valid = vec![
        StrokePoint {
            x: 1.0,
            y: 2.0,
            force: 0.5,
            time: 3,
        };
        MOST_STROKE_POINTS
    ];
    assert!(matches!(
        Event::read(&strokes_bytes(1, &valid)),
        Ok(Event::Strokes { node: 1, points }) if points.len() == MOST_STROKE_POINTS
    ));

    let too_many = vec![
        StrokePoint {
            x: 1.0,
            y: 2.0,
            force: 0.5,
            time: 3,
        };
        MOST_STROKE_POINTS + 1
    ];
    assert_eq!(
        Event::read(&strokes_bytes(1, &too_many)).unwrap_err().what,
        "wrong count of stroke points"
    );

    let bad_force = strokes_bytes(
        1,
        &[StrokePoint {
            x: 1.0,
            y: 2.0,
            force: 1.5,
            time: 0,
        }],
    );
    assert!(Event::read(&bad_force).is_err());

    let bad_time = strokes_bytes(
        1,
        &[StrokePoint {
            x: 1.0,
            y: 2.0,
            force: 0.5,
            time: -1,
        }],
    );
    assert!(Event::read(&bad_time).is_err());
}

#[test]
fn disabled_strokes_hears_nothing() {
    let source = r#"
screen Home() {
  box(width: 200, height: 100) {
    says(.Button, "Pad", disabled: true)
    strokes { _ => return }
    text("off")
  }
}

fn main() { go(Home()) }
"#;
    let phone = Phone::new(source, false);
    assert!(
        phone
            .window
            .screen
            .nodes
            .values()
            .all(|node| node.hears & hears::STROKES == 0),
        "disabled box must not hear strokes"
    );
}

#[test]
fn has_strokes_compiles() {
    let source = r#"
screen Home() {
  if has strokes {
    box(width: 100, height: 100) {
      strokes { _ => return }
      text("pad")
    }
  }
}

fn main() { go(Home()) }
"#;
    compile(source).expect("has strokes should compile");
}

#[test]
fn two_strokes_in_one_batch_draw_two_separate_lines() {
    let source = r#"
state lines: [PathStep] = []

view SketchPad() {
  box(width: 200, height: 200, fill: .card) {
    canvas("Sketch pad", width: .fill, height: .fill) { _, _ =>
      if lines.len == 0 { return [] }
      return [path(lines, line: .ink, stroke: 3, round: true)]
    }
    strokes { points =>
      var now = lines
      for point in points {
        if point.time == 0 {
          now.push(.Move(point.x, point.y))
        } else {
          now.push(.Line(point.x, point.y))
        }
      }
      lines = now
    }
  }
}

screen Home() { SketchPad() }
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(source, false);
    let pad = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears & hears::STROKES != 0)
        .map(|(&id, _)| id)
        .expect("expected SketchPad box hearing strokes");
    let two_strokes = [
        StrokePoint {
            x: 10.0,
            y: 10.0,
            force: 0.5,
            time: 0,
        },
        StrokePoint {
            x: 50.0,
            y: 10.0,
            force: 0.5,
            time: 10,
        },
        StrokePoint {
            x: 10.0,
            y: 60.0,
            force: 0.5,
            time: 0,
        },
        StrokePoint {
            x: 50.0,
            y: 60.0,
            force: 0.5,
            time: 12,
        },
    ];
    phone.send_strokes(pad, &two_strokes);
    let canvas_shapes = phone
        .window
        .screen
        .nodes
        .values()
        .find_map(|node| match &node.content {
            Some(drip_engine::layout::Content::Canvas(shapes)) => Some(shapes),
            _ => None,
        })
        .expect("expected canvas shapes");
    assert_eq!(canvas_shapes.len(), 1);
    let drip_engine::layout::Form::Path(steps) = &canvas_shapes[0].form else {
        panic!("expected a path shape");
    };
    assert_eq!(
        steps,
        &vec![
            drip_engine::layout::Step::Move([10.0, 10.0]),
            drip_engine::layout::Step::Line([50.0, 10.0]),
            drip_engine::layout::Step::Move([10.0, 60.0]),
            drip_engine::layout::Step::Line([50.0, 60.0]),
        ]
    );
}
