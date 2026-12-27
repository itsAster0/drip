//! `canvas` from the source to the shapes sent to the renderer: line charts, rings of progress, signatures, themes, right to left, and limits.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Color, Content, Dash, Form, Gradient, Role, Shape, Step};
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

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
    stops: Vec<String>,
}

fn window(width: i32, unit: f32, dark: bool, right_to_left: bool) -> Vec<u8> {
    window_scaled(width, unit, 1.0, dark, right_to_left)
}

fn window_scaled(
    width: i32,
    unit: f32,
    font_scale: f32,
    dark: bool,
    right_to_left: bool,
) -> Vec<u8> {
    let mut out = vec![9u8];
    for n in [width, 800] {
        out.extend(n.to_le_bytes());
    }
    out.extend(unit.to_le_bytes());
    out.extend(font_scale.to_le_bytes());
    for n in [0i32; 5] {
        out.extend(n.to_le_bytes());
    }
    out.push(u8::from(dark));
    out.push(1); // less_motion
    out.push(u8::from(right_to_left));
    out.extend(width.min(800).to_le_bytes());
    out
}

fn checked(text: &str) -> Result<drip_compiler::typed::App, String> {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

impl Phone {
    fn new(text: &str) -> Phone {
        Phone::with(text, &window(400, 1.0, false, false))
    }

    fn with(text: &str, win: &[u8]) -> Phone {
        let app = checked(text).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let stops = (0..).map_while(|at| built.stop(at)).map(str::to_owned);
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, win).unwrap();
        let start = live.vm.name(&built.runs[0].start);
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
            stops: stops.collect(),
        };
        phone.draw();
        phone
    }

    /// Gives how often a canvas was painted in this frame.
    fn draw(&mut self) -> usize {
        let before = self.live.views.painted;
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        self.live.views.painted - before
    }

    fn press(&mut self, what: &str) -> usize {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, "", parent).expect(what);
        self.live.deliver(&mut self.said, &tap).unwrap();
        self.draw()
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.live.deliver(&mut self.said, bytes).unwrap();
        self.draw()
    }

    fn bugs(&mut self) -> Vec<String> {
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        let count = self.said.0.drain(..).filter(bug).count();
        let last = self.live.vm.failure().map(|(_, it)| match it.bug {
            Bug::Stop(number) => self.stops[number as usize].clone(),
            bug => format!("{bug:?}"),
        });
        vec![last.unwrap_or_default(); count]
    }

    /// Every canvas node on the screen, with its shapes, size, and accessibility label.
    fn canvases(&self) -> Vec<(Vec<Shape>, [i32; 4], Role, String)> {
        let mut out = vec![];
        for node in self.window.screen.nodes.values() {
            if let Some(Content::Canvas(shapes)) = &node.content {
                out.push((
                    shapes.clone(),
                    node.place,
                    node.says.role,
                    node.says.label.clone(),
                ));
            }
        }
        out
    }

    fn color(&self, color: Color) -> u32 {
        match color {
            Color::None => 0,
            Color::Is(argb) => argb,
            Color::Named(at) => self.window.screen.colors[at as usize],
            Color::Shader(idx) => match self.window.screen.paints[idx as usize].fallback {
                Color::Is(argb) => argb,
                Color::Named(at) => self.window.screen.colors[at as usize],
                _ => 0,
            },
        }
    }
}

#[test]
fn ring_of_progress_box_line_and_screen_reader() {
    let text = r#"
state done = 0.25
screen Home() {
  canvas("Progress ring", width: 80, height: 80) { width, height =>
    let r = min(width, height) / 2 - 4
    return [
      rect(2, 2, width - 4, height - 4, corners: 10, fill: .card, line: #112233, stroke: 2)
      circle(width / 2, height / 2, r, line: .line, stroke: 6)
      arc(width / 2, height / 2, r, from: -90, by: 360 * done, line: .accent, stroke: 6, round: true)
      line(0, height, width, height, .ink, stroke: 1, round: true)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::with(text, &window(400, 2.0, false, false));
    assert_eq!(phone.bugs(), [""; 0]);
    let all = phone.canvases();
    assert_eq!(all.len(), 1);
    let (shapes, place, role, label) = &all[0];
    assert_eq!((place[2], place[3]), (160, 160));
    assert_eq!((*role, label.as_str()), (Role::Image, "Progress ring"));
    assert_eq!(shapes.len(), 4);

    // Rounded box scaled by unit = 2.0
    assert_eq!(
        shapes[0].form,
        Form::Rectangle([4.0, 4.0, 152.0, 152.0, 20.0])
    );
    assert!(matches!(shapes[0].fill, Color::Named(_)));
    assert_eq!(shapes[0].line, Color::Is(0xff11_2233));
    assert_eq!(shapes[0].width, 4.0);

    // Circle scaled by unit = 2.0: center (40,40)->(80,80), r=36->72
    assert_eq!(shapes[1].form, Form::Circle([80.0, 80.0, 72.0]));
    assert_eq!(shapes[1].fill, Color::None);
    assert!(matches!(shapes[1].line, Color::Named(_)));
    assert_eq!(shapes[1].width, 12.0);

    // Arc from -90 deg by 90 deg (top to right): Move + 2 curves of 45 deg
    let Form::Path(steps) = &shapes[2].form else {
        panic!("arc becomes a path");
    };
    assert_eq!(steps.len(), 3);
    let Step::Move([sx, sy]) = steps[0] else {
        panic!("starts with move");
    };
    assert!(
        (sx - 80.0).abs() < 0.01 && (sy - 8.0).abs() < 0.01,
        "{sx},{sy}"
    );
    let Step::Curve([_, _, _, _, ex, ey]) = steps[2] else {
        panic!("ends with curve");
    };
    assert!(
        (ex - 152.0).abs() < 0.01 && (ey - 80.0).abs() < 0.01,
        "{ex},{ey}"
    );
    assert!(shapes[2].round);

    // Line
    assert_eq!(shapes[3].form, Form::Line([0.0, 160.0, 160.0, 160.0]));
    assert!(shapes[3].round);
}

#[test]
fn theme_and_dark_mode_redraw_without_running_script() {
    let text = r#"
theme Base {
  colors { accent: #1F5AE0 }
  dark { accent: #8FB0FF }
}
theme Warm from Base {
  colors { accent: #D94E28 }
  dark { accent: #FF9470 }
}
screen Home() {
  button("Warm") { Theme.use(Warm) }
  canvas(width: 100, height: 100) { w, h => [circle(w / 2, h / 2, 20, fill: .accent)] }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    let color_before = phone.color(phone.canvases()[0].0[0].fill);
    assert_eq!(color_before, 0xff1f_5ae0);
    // Switch theme: canvas function doesn't run again, only the color table changes.
    assert_eq!(phone.press("Warm"), 0);
    let color_warm = phone.color(phone.canvases()[0].0[0].fill);
    assert_eq!(color_warm, 0xffd9_4e28);
    // Switch to dark mode: still no canvas script run!
    assert_eq!(phone.send(&window(400, 1.0, true, false)), 0);
    let color_dark = phone.color(phone.canvases()[0].0[0].fill);
    assert_eq!(color_dark, 0xffff_9470);
    // Empty `about` leaves out screen reader label.
    assert_eq!(phone.canvases()[0].2, Role::None);
    assert_eq!(phone.canvases()[0].3, "");
}

#[test]
fn right_to_left_mirrors_every_figure() {
    let text = r#"
screen Home() {
  canvas(width: 100, height: 100) { w, h => [
    line(10, 20, 30, 40, .ink)
    rect(10, 20, 25, 30, corners: 4, fill: .card)
    circle(20, 50, 10, fill: .accent)
    arc(50, 50, 30, from: -90, by: 90, line: .accent, stroke: 4)
    path([.Move(10, 10), .Curve(20, 10, 30, 20, 40, 30), .Close], line: .ink)
  ] }
}
fn main() { go(Home()) }
"#;
    let phone = Phone::with(text, &window(400, 1.0, false, true));
    let shapes = &phone.canvases()[0].0;
    assert_eq!(shapes[0].form, Form::Line([90.0, 20.0, 70.0, 40.0]));
    assert_eq!(
        shapes[1].form,
        Form::Rectangle([65.0, 20.0, 25.0, 30.0, 4.0])
    );
    assert_eq!(shapes[2].form, Form::Circle([80.0, 50.0, 10.0]));
    // Arc from top (-90) sweeping 90 deg mirrored goes to left (x=20, y=50)
    let Form::Path(arc) = &shapes[3].form else {
        panic!("arc is a path");
    };
    let Step::Curve([_, _, _, _, ex, ey]) = arc[2] else {
        panic!("ends with curve");
    };
    assert!(
        (ex - 20.0).abs() < 0.01 && (ey - 50.0).abs() < 0.01,
        "{ex},{ey}"
    );
    let Form::Path(p) = &shapes[4].form else {
        panic!("path");
    };
    assert_eq!(
        p[..],
        [
            Step::Move([90.0, 10.0]),
            Step::Curve([80.0, 10.0, 70.0, 20.0, 60.0, 30.0]),
            Step::Close,
        ]
    );
}

#[test]
fn paints_again_only_when_what_it_reads_or_its_size_changes() {
    let text = r#"
type Point { x: num, y: num }
state points = [Point { x: 10, y: 10 }, Point { x: 40, y: 30 }]
state other = 0
state tall = 100
view Chart() {
  canvas("Signature", width: .fill, height: tall) { w, h =>
    var steps: [PathStep] = []
    for p, i in points {
      steps.push(if i == 0 { .Move(p.x, p.y) } else { .Line(p.x, p.y) })
    }
    return [path(steps, line: .ink, stroke: 2, round: true)]
  }
}
screen Home() {
  text("other {other}")
  button("Other") { other += 1 }
  button("Move") { points[1].x = 75 }
  button("Taller") { tall = 150 }
  Chart()
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert_eq!(phone.live.views.painted, 1);
    let drawn = phone.live.views.drawn;
    // Unrelated state changes: canvas does not paint again.
    assert_eq!(phone.press("Other"), 0);
    // Record field read inside canvas changes: canvas paints again without redrawing Chart!
    let drawn_before = phone.live.views.drawn;
    assert_eq!(phone.press("Move"), 1);
    assert_eq!(phone.live.views.drawn, drawn_before);
    let Form::Path(steps) = &phone.canvases()[0].0[0].form else {
        panic!("path");
    };
    assert_eq!(steps[1], Step::Line([75.0, 30.0]));
    // Height changes: canvas paints again with the new height.
    assert_eq!(phone.press("Taller"), 1);
    assert_eq!(phone.canvases()[0].1[3], 150);
    assert!(drawn >= 1);
}

#[test]
fn signature_under_a_finger_with_tap_at() {
    let text = r#"
type Point { x: num, y: num }
state stroke: [Point] = []
screen Sign() {
  box(width: 200, height: 100) {
    tap_at { spot => stroke.push(Point { x: spot.x, y: spot.y }) }
    canvas("Signature", width: .fill, height: .fill) { w, h =>
      var steps: [PathStep] = []
      for p, i in stroke {
        steps.push(if i == 0 { .Move(p.x, p.y) } else { .Line(p.x, p.y) })
      }
      return if steps.len > 0 { [path(steps, line: .ink, stroke: 2, round: true)] } else { [] }
    }
  }
}
fn main() { go(Sign()) }
"#;
    let mut phone = Phone::new(text);
    assert!(phone.canvases()[0].0.is_empty());
    // Find the box node that hears tap.
    let box_id = *phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.hears != 0)
        .unwrap()
        .0;
    let tap = |x: f32, y: f32| {
        let mut bytes = vec![1u8];
        bytes.extend(box_id.to_le_bytes());
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes
    };
    assert_eq!(phone.send(&tap(20.0, 30.0)), 1);
    assert_eq!(phone.send(&tap(80.0, 60.0)), 1);
    let Form::Path(steps) = &phone.canvases()[0].0[0].form else {
        panic!("signature path");
    };
    assert_eq!(
        steps[..],
        [Step::Move([20.0, 30.0]), Step::Line([80.0, 60.0])]
    );
}

#[test]
fn limits_and_bugs_stop_with_a_clear_message_and_keep_the_screen() {
    let over_figures = r#"
screen Home() {
  text("still here")
  canvas(width: 100, height: 100) { w, h =>
    var all: [Figure] = []
    for i in 0..10001 { all.push(line(0, 0, 1, 1, .ink)) }
    return all
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(over_figures);
    assert_eq!(
        phone.bugs(),
        ["A canvas can draw at most 10,000 figures at once"]
    );
    assert!(phone.canvases()[0].0.is_empty());
    assert!(phone.window.texts().iter().any(|it| it.1 == "still here"));

    let over_steps = r#"
screen Home() {
  canvas(width: 100, height: 100) { w, h =>
    var steps: [PathStep] = []
    for i in 0..50001 { steps.push(.Line(0, 0)) }
    return [path(steps, line: .ink)]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(over_steps);
    assert_eq!(
        phone.bugs(),
        ["A canvas can draw at most 50,000 path steps at once"]
    );
    assert!(phone.canvases()[0].0.is_empty());
}

#[test]
fn canvas_only_works_something_out() {
    let app = |body: &str| {
        checked(&format!(
            "state n = 0\nscreen Home() {{\n  canvas(width: 50, height: 50) {{ w, h =>\n    {body}\n    return []\n  }}\n}}\nfn main() {{ go(Home()) }}\n"
        ))
    };
    assert!(app("let a = n").is_ok());
    let changes = app("n += 1").err().unwrap();
    assert!(changes.contains("E052"), "{changes}");
    let pauses = app("wait(1s)").err().unwrap();
    assert!(pauses.contains("E050"), "{pauses}");
}

#[test]
fn line_chart_of_1000_points() {
    let text = r#"
state shift = 0.0
screen Home() {
  button("Next") { shift += 0.1 }
  canvas("Line chart", width: .fill, height: 200) { w, h =>
    let n = 1000
    let dx = w / (n - 1)
    var steps: [PathStep] = []
    for i in 0..n {
      let y = ((i % 20) / 20.0 + shift) % 1.0 * h
      steps.push(if i == 0 { .Move(0, y) } else { .Line(i * dx, y) })
    }
    return [
      line(0, h, w, h, .line)
      path(steps, line: .accent, stroke: 2, round: true)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert_eq!(phone.bugs(), [""; 0]);
    let shapes = &phone.canvases()[0].0;
    assert_eq!(shapes.len(), 2);
    let Form::Path(steps) = &shapes[1].form else {
        panic!("chart path");
    };
    assert_eq!(steps.len(), 1000);
    assert_eq!(phone.press("Next"), 1);
    assert_eq!(phone.bugs(), [""; 0]);
}

/// `cargo test --release -p drip-compiler --test canvas -- --ignored --nocapture speed`
#[test]
#[ignore = "a measurement"]
fn speed() {
    use std::time::Instant;
    let text = r#"
state shift = 0.0
state other = 0
screen Home() {
  text("other {other}")
  button("Other") { other += 1 }
  button("Next") { shift += 0.1 }
  canvas("Line chart", width: .fill, height: 200) { w, h =>
    let n = 1000
    let dx = w / (n - 1)
    var steps: [PathStep] = []
    for i in 0..n {
      let y = ((i % 20) / 20.0 + shift) % 1.0 * h
      steps.push(if i == 0 { .Move(0, y) } else { .Line(i * dx, y) })
    }
    return [
      line(0, h, w, h, .line)
      path(steps, line: .accent, stroke: 2, round: true)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    let mut measure = |what: &str| {
        let mut times = Vec::new();
        for _ in 0..25 {
            let parent = |node| phone.live.views.parent(node);
            let tap = phone.window.press(what, "", parent).unwrap();
            phone.live.deliver(&mut phone.said, &tap).unwrap();
            let start = Instant::now();
            let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
            times.push(start.elapsed().as_secs_f64() * 1e6);
            phone.window.apply(&bytes).unwrap();
        }
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    let redraw = measure("Next");
    let skip = measure("Other");
    println!(
        "1,000-point line chart frame median: redraw {redraw:.0} µs, unrelated tap {skip:.0} µs"
    );
}

#[test]
fn canvas_in_list_rows_painted_ahead_of_scroll_and_during_fling() {
    let text = r#"
type Row { key id: int, peak: num }
fn make_rows() -> [Row] {
  var out: [Row] = []
  for i in 0..40 { out.push(Row { id: i, peak: 10.0 + (i % 5) * 8.0 }) }
  return out
}
state rows = make_rows()
screen Home() {
  list(rows, height: .fill) { r =>
    column(height: 80) {
      text("Row {r.id}")
      canvas("Chart {r.id}", width: .fill, height: 50) { w, h =>
        [
          line(0, h - 1, w, h - 1, .line)
          path([.Move(0, h), .Line(w / 2, h - r.peak), .Line(w, h / 2)], line: .accent, stroke: 2)
        ]
      }
    }
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert_eq!(phone.bugs(), [""; 0]);
    let scroll = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, node)| node.scroll.is_some().then_some(id))
        .expect("list scroll node");

    let check_all_painted = |phone: &Phone, scroll_y: i32| {
        let mut visible = 0usize;
        let mut ahead = 0usize;
        for (&id, node) in &phone.window.screen.nodes {
            let Some(Content::Canvas(shapes)) = &node.content else {
                continue;
            };
            assert_eq!(
                shapes.len(),
                2,
                "canvas node {id} at scroll_y={scroll_y} is empty or incomplete"
            );
            // Compute y in window by walking parents up to root.
            let mut y = node.place[1];
            let mut cur = phone.live.views.parent(id);
            while let Some(p) = cur {
                if let Some(pn) = phone.window.screen.nodes.get(&p) {
                    y += pn.place[1];
                    if pn.scroll.is_some() {
                        y -= scroll_y;
                    }
                }
                cur = phone.live.views.parent(p);
            }
            if y < 800 && y + node.place[3] > 0 {
                visible += 1;
            } else if y >= 800 {
                ahead += 1;
            }
        }
        (visible, ahead)
    };

    // Before any scroll event, rows made ahead of the viewport are already painted.
    let (vis0, ahead0) = check_all_painted(&phone, 0);
    assert!(vis0 >= 8, "visible={vis0}");
    assert!(
        ahead0 >= 1,
        "expected rows made ahead of scroll to be painted before scrolling (ahead={ahead0})"
    );

    // Simulate a fling across the list and back: no visible (or made-ahead) chart is ever empty.
    for scroll_y in [250i32, 750, 1500, 2100, 1200, 0] {
        let mut ev = vec![4u8];
        ev.extend(scroll.to_le_bytes());
        ev.extend(0i32.to_le_bytes());
        ev.extend(scroll_y.to_le_bytes());
        phone.send(&ev);
        assert_eq!(phone.bugs(), [""; 0]);
        let (vis, _) = check_all_painted(&phone, scroll_y);
        assert!(vis >= 8, "scroll_y={scroll_y} visible={vis}");
    }
}

#[test]
fn undrawable_numbers_never_reach_shapes() {
    let text = r#"
screen Home() {
  canvas("Safe", width: 100, height: 100) { w, h =>
    let nan = 0.0 / 0.0
    let inf = 1.0 / 0.0
    let ninf = -1.0 / 0.0
    var huge = 1.0
    for i in 0..300 { huge = huge * 10.0 }
    return [
      line(nan, 0, 10, 10, .accent)
      line(0, inf, 10, 10, .accent)
      line(0, 0, huge, 10, .accent)
      line(0, 0, 10, 10, .accent, stroke: nan)
      line(0, 0, 10, 10, .accent, stroke: inf)
      line(0, 0, 10, 10, .accent, stroke: huge)
      rect(nan, 0, 10, 10, fill: .accent)
      rect(0, 0, huge, 10, fill: .accent)
      rect(0, 0, 10, 10, corners: inf, fill: .accent)
      circle(ninf, 10, 5, fill: .accent)
      circle(10, 10, nan, fill: .accent)
      circle(10, 10, huge, fill: .accent)
      arc(10, 10, 20, from: nan, by: 90, line: .accent)
      arc(10, 10, huge, from: 0, by: 90, line: .accent)
      arc(10, 10, 20, from: 0, by: huge, line: .accent)
      path([.Move(0, 0), .Line(nan, 10)], line: .accent)
      path([.Move(0, 0), .Line(inf, 10)], line: .accent)
      path([.Move(0, 0), .Curve(0, 0, huge, 10, 20, 20)], line: .accent)
      path([.Move(0, 0), .Line(10, 10)], line: .accent, stroke: huge)
      circle(20, 20, 10, fill: .accent)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert_eq!(phone.bugs(), [""; 0]);
    let all = phone.canvases();
    assert_eq!(all.len(), 1);
    let shapes = &all[0].0;
    // Every bad figure is dropped; only the one valid circle reaches the phone.
    assert_eq!(shapes.len(), 1, "{shapes:?}");
    assert_eq!(shapes[0].form, Form::Circle([20.0, 20.0, 10.0]));
    assert!(shapes[0].width.is_finite() && shapes[0].width <= 100_000.0);
}

#[test]
fn talkback_about_and_empty_about() {
    let text = r#"
state note = "Live chart"
screen Home() {
  button("Clear") { note = "" }
  button("Restore") { note = "Live chart" }
  canvas("75% done", width: 80, height: 80) { w, h => [circle(w / 2, h / 2, 20, fill: .accent)] }
  canvas(width: 80, height: 80) { w, h => [circle(w / 2, h / 2, 20, fill: .line)] }
  canvas(note, width: 80, height: 80) { w, h => [circle(w / 2, h / 2, 20, fill: .accent)] }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    let labels = |phone: &Phone| -> Vec<(Role, String)> {
        let mut v: Vec<_> = phone
            .canvases()
            .into_iter()
            .map(|(_, _, role, label)| (role, label))
            .collect();
        v.sort_by(|a, b| a.1.cmp(&b.1));
        v
    };
    assert_eq!(
        labels(&phone),
        vec![
            (Role::None, "".into()),
            (Role::Image, "75% done".into()),
            (Role::Image, "Live chart".into()),
        ]
    );
    phone.press("Clear");
    assert_eq!(
        labels(&phone),
        vec![
            (Role::None, "".into()),
            (Role::None, "".into()),
            (Role::Image, "75% done".into()),
        ]
    );
    phone.press("Restore");
    assert_eq!(
        labels(&phone),
        vec![
            (Role::None, "".into()),
            (Role::Image, "75% done".into()),
            (Role::Image, "Live chart".into()),
        ]
    );
}

/// `cargo test --release -p drip-compiler --test canvas -- --ignored --nocapture animation_frames`
#[test]
#[ignore = "a measurement"]
fn animation_frames() {
    use std::time::Instant;
    for count in [10usize, 100, 1000] {
        let text = format!(
            r#"
state step = 0
screen Home() {{
  button("Tick") {{ step += 1 }}
  canvas("Ring", width: 200, height: 200) {{ w, h =>
    let done = ((step % 18) + 1) / 18.0
    let r = min(w, h) / 2 - 8
    var out: [Figure] = [
      circle(w / 2, h / 2, r, line: .line, stroke: 6)
      arc(w / 2, h / 2, r, from: -90, by: 360 * done, line: .accent, stroke: 6, round: true)
    ]
    for i in 2..{count} {{
      let x = (i % 50) * 3.5 + done * 4.0
      let y = (i / 50) * 8.0 + 4.0
      out.push(line(x, y, x + 2.0, y, .accent, stroke: 1))
    }}
    return out
  }}
}}
fn main() {{ go(Home()) }}
"#
        );
        let mut phone = Phone::new(&text);
        let mut times = Vec::new();
        let mut wire_bytes = 0usize;
        for _ in 0..18 {
            let parent = |node| phone.live.views.parent(node);
            let tap = phone.window.press("Tick", "", parent).unwrap();
            phone.live.deliver(&mut phone.said, &tap).unwrap();
            let start = Instant::now();
            let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
            times.push(start.elapsed().as_secs_f64() * 1e6);
            wire_bytes = bytes.len();
            phone.window.apply(&bytes).unwrap();
        }
        times.sort_by(f64::total_cmp);
        let med = times[times.len() / 2];
        println!("animation {count} figures: median {med:.0} µs/frame, wire {wire_bytes} bytes");
    }
}

#[test]
fn undrawable_numbers_log_once_per_canvas_in_dev_and_never_on_phone() {
    let text = r#"
state tick = 0
screen Home() {
  button("Tick") { tick += 1 }
  canvas("First", width: 100, height: 100) { w, h =>
    let bad = 0.0 / 0.0
    return [line(bad, tick * 1.0, w, h, .accent), circle(10, 10, 5, fill: .accent)]
  }
  canvas("Second", width: 100, height: 100) { w, h =>
    let inf = 1.0 / 0.0
    return [circle(inf, tick * 1.0, 5, fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    // Default (`warn_canvas = false`, as on a user's phone): zero logs on first draw or redraws.
    let mut phone = Phone::new(text);
    let logs = |p: &Phone| {
        p.said
            .0
            .iter()
            .filter(|out| matches!(out, Out::Log { .. }))
            .count()
    };
    assert_eq!(logs(&phone), 0, "phone must not log canvas warnings");
    phone.press("Tick");
    phone.press("Tick");
    assert_eq!(logs(&phone), 0, "phone must not log on redraws");

    // Dev (`warn_canvas = true`, as in `drip run`): logs once per canvas, not on subsequent frames.
    let app = checked(text).unwrap();
    let main = app.decls.iter().position(|d| d.name == "main").unwrap();
    let built = build_to_run(&app, &[main]).unwrap();
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
    live.views.warn_canvas = true;
    live.tick(&mut said, 1_000);
    live.deliver(&mut said, &window(400, 1.0, false, false))
        .unwrap();
    let start = live.vm.name(&built.runs[0].start);
    live.event(&mut said, APP, start, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    live.answer(&mut said, call.unwrap(), vec![]);
    let mut dev = Phone {
        live,
        window: Window::default(),
        said,
        stops: vec![],
    };
    dev.draw();
    assert_eq!(
        logs(&dev),
        2,
        "expected 1 warning per canvas on first draw, got {:?}",
        dev.said.0
    );
    // Redrawing both canvases on subsequent frames must NOT log again.
    dev.press("Tick");
    dev.press("Tick");
    assert_eq!(
        logs(&dev),
        2,
        "must not repeat canvas warning on later frames"
    );
}

/// Measures a 365-point line chart whose data changes on each frame, separating script time from `canvas_shapes`.
/// `cargo test --release -p drip-compiler --test canvas -- --ignored --nocapture line_chart_365_points`
#[test]
#[ignore = "a measurement"]
fn line_chart_365_points() {
    use drip_engine::live::Watch;
    use std::time::{Duration, Instant};

    let path_chart = r#"
fn initial() -> [num] {
  var out: [num] = []
  for i in 0..365 { out.push(20.0 + (i % 60) * 1.5) }
  return out
}
state series = initial()
state frame = 0
screen Home() {
  button("Next") {
    frame += 1
    var next: [num] = []
    for i in 0..365 { next.push(20.0 + ((i + frame * 7) % 60) * 1.5) }
    series = next
  }
  canvas("365-point path", width: 360, height: 180) { w, h =>
    var steps: [PathStep] = []
    let dx = w / 364.0
    for i in 0..365 {
      let y = h - (series[i] / 120.0) * h
      steps.push(if i == 0 { .Move(0, y) } else { .Line(i * dx, y) })
    }
    return [
      line(0, h, w, h, .line)
      path(steps, line: .accent, stroke: 2, round: true)
    ]
  }
}
fn main() { go(Home()) }
"#;

    let segments_chart = r#"
fn initial() -> [num] {
  var out: [num] = []
  for i in 0..365 { out.push(20.0 + (i % 60) * 1.5) }
  return out
}
state series = initial()
state frame = 0
screen Home() {
  button("Next") {
    frame += 1
    var next: [num] = []
    for i in 0..365 { next.push(20.0 + ((i + frame * 7) % 60) * 1.5) }
    series = next
  }
  canvas("365-point lines", width: 360, height: 180) { w, h =>
    var out: [Figure] = [line(0, h, w, h, .line)]
    let dx = w / 364.0
    for i in 0..364 {
      let y1 = h - (series[i] / 120.0) * h
      let y2 = h - (series[i + 1] / 120.0) * h
      out.push(line(i * dx, y1, (i + 1) * dx, y2, .accent, stroke: 2, round: true))
    }
    return out
  }
}
fn main() { go(Home()) }
"#;

    for (label, text) in [
        ("365-point path (1 path of 365 steps + axis)", path_chart),
        (
            "365-point segments (364 line figures + axis)",
            segments_chart,
        ),
    ] {
        let mut phone = Phone::new(text);
        phone.live.views.watch = Some(Watch::default());
        let mut script_us = Vec::new();
        let mut shapes_us = Vec::new();
        let mut present_us = Vec::new();
        let mut wire_bytes = 0usize;
        // 5 warm-up frames, then 50 measured frames where all 365 data points change each frame.
        for run in 0..55 {
            let parent = |node| phone.live.views.parent(node);
            let tap = phone.window.press("Next", "", parent).unwrap();
            phone.live.deliver(&mut phone.said, &tap).unwrap();
            if let Some(w) = phone.live.views.watch.as_mut() {
                w.canvas_script = Duration::ZERO;
                w.canvas_shapes = Duration::ZERO;
            }
            let t0 = Instant::now();
            let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
            let total = t0.elapsed();
            let (s_us, c_us) = phone
                .live
                .views
                .watch
                .as_ref()
                .map(|w| {
                    (
                        w.canvas_script.as_secs_f64() * 1e6,
                        w.canvas_shapes.as_secs_f64() * 1e6,
                    )
                })
                .unwrap();
            wire_bytes = bytes.len();
            phone.window.apply(&bytes).unwrap();
            if run >= 5 {
                script_us.push(s_us);
                shapes_us.push(c_us);
                present_us.push(total.as_secs_f64() * 1e6);
            }
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        println!(
            "{label}: script+copy {:.0} µs, canvas_shapes {:.0} µs, total present {:.0} µs, wire {wire_bytes} B",
            med(&mut script_us),
            med(&mut shapes_us),
            med(&mut present_us),
        );
    }
}

#[test]
fn gradients_linear_radial_sweep_symbolic_theme_and_dark_mode() {
    let text = r#"
theme Base {
  colors { accent: #1F5AE0  good: #1B7F4B  bad: #C0322B  card: #FFFFFF }
  dark { accent: #8FB0FF  good: #6FD3A0  bad: #FF9A93  card: #1A1D24 }
}
theme Warm from Base {
  colors { accent: #D94E28  good: #2E8B57  bad: #B02A2A  card: #FFF8F0 }
  dark { accent: #FF9470  good: #7EE0A8  bad: #FF8A8A  card: #241B16 }
}
state flat = false
screen Home() {
  button("Warm") { Theme.use(Warm) }
  button("Flat") { flat = !flat }
  canvas("Gradients", width: 100, height: 100) { w, h =>
    let line_brush: Brush = if flat { .accent } else { gradient(0, 0, w, 0, [.good, .accent]) }
    return [
      rect(0, 0, w, h, fill: gradient(0, 0, 0, h, [.accent, .card]))
      circle(50, 50, 30, fill: gradient_around(50, 50, 30, [.accent, .card], stops: [0, 0.8]))
      arc(50, 50, 40, from: 150, by: 240, line: gradient_arc(50, 50, [.good, .accent, .bad], from: 150, by: 240), stroke: 6, round: true)
      line(0, 50, w, 50, line_brush, stroke: 3)
      circle(10, 10, 5, fill: gradient(0, 0, 10, 10, [.good]))
      circle(20, 20, 5, fill: gradient(0, 0, 10, 10, []))
    ]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::with(text, &window(400, 2.0, false, false));
    assert_eq!(phone.bugs(), [""; 0]);
    let shapes = phone.canvases()[0].0.clone();
    assert_eq!(shapes.len(), 6);

    let Gradient::Linear { points, stops } = &shapes[0].fill_gradient else {
        panic!("expected linear gradient: {:?}", shapes[0]);
    };
    assert_eq!(*points, [0.0, 0.0, 0.0, 200.0]);
    assert_eq!(stops.len(), 2);
    assert_eq!(stops[0].at, 0.0);
    assert_eq!(stops[1].at, 1.0);
    assert!(matches!(stops[0].color, Color::Named(_)));
    assert_eq!(phone.color(stops[0].color), 0xff1f_5ae0);

    let Gradient::Radial {
        center,
        radius,
        stops: rstops,
    } = &shapes[1].fill_gradient
    else {
        panic!("expected radial gradient");
    };
    assert_eq!(*center, [100.0, 100.0]);
    assert_eq!(*radius, 60.0);
    assert_eq!(rstops[0].at, 0.0);
    assert!((rstops[1].at - 0.8).abs() < 1e-5);

    let Gradient::Sweep {
        center,
        from,
        by,
        stops: sstops,
    } = &shapes[2].line_gradient
    else {
        panic!("expected sweep gradient");
    };
    assert_eq!(*center, [100.0, 100.0]);
    assert_eq!((*from, *by), (150.0, 240.0));
    assert_eq!(sstops.len(), 3);
    assert_eq!(phone.color(sstops[0].color), 0xff1b_7f4b);
    assert_eq!(phone.color(sstops[2].color), 0xffc0_322b);

    // Line gradient
    assert!(matches!(shapes[3].line_gradient, Gradient::Linear { .. }));
    // 1-color gradient collapses to solid; 0-color gradient draws nothing.
    assert_eq!(shapes[4].fill_gradient, Gradient::None);
    assert_eq!(phone.color(shapes[4].fill), 0xff1b_7f4b);
    assert_eq!(shapes[5].fill_gradient, Gradient::None);
    assert_eq!(shapes[5].fill, Color::None);

    // Theme switch and dark mode redraw with ZERO canvas script runs!
    assert_eq!(phone.press("Warm"), 0);
    assert_eq!(phone.color(stops[0].color), 0xffd9_4e28);
    assert_eq!(phone.send(&window(400, 2.0, true, false)), 0);
    assert_eq!(phone.color(stops[0].color), 0xffff_9470);
    assert_eq!(phone.color(sstops[0].color), 0xff7e_e0a8);
}

#[test]
fn gradients_mirror_in_right_to_left() {
    let text = r#"
screen Home() {
  canvas(width: 100, height: 100) { w, h => [
    rect(0, 0, w, h, fill: gradient(10, 20, 90, 40, [.good, .bad]))
    circle(20, 50, 15, fill: gradient_around(20, 50, 15, [.accent, .card]))
    arc(30, 50, 25, from: 150, by: 240, line: gradient_arc(30, 50, [.good, .bad], from: 150, by: 240), stroke: 4)
  ] }
}
fn main() { go(Home()) }
"#;
    let phone = Phone::with(text, &window(400, 1.0, false, true));
    let shapes = &phone.canvases()[0].0;
    let Gradient::Linear { points, .. } = &shapes[0].fill_gradient else {
        panic!("linear");
    };
    assert_eq!(*points, [90.0, 20.0, 10.0, 40.0]);
    let Gradient::Radial { center, radius, .. } = &shapes[1].fill_gradient else {
        panic!("radial");
    };
    assert_eq!(*center, [80.0, 50.0]);
    assert_eq!(*radius, 15.0);
    let Gradient::Sweep {
        center, from, by, ..
    } = &shapes[2].line_gradient
    else {
        panic!("sweep");
    };
    assert_eq!(*center, [70.0, 50.0]);
    assert_eq!((*from, *by), (30.0, -240.0));
}

#[test]
fn dashes_on_canvas_and_box_border_dash() {
    let text = r#"
screen Home() {
  box(width: 120, height: 40, border: 2, border_dash: 6, corners: 8) {
    text("Dashed")
  }
  box(width: 120, height: 40, border_dash: 6) {
    text("No border")
  }
  canvas("Dashed shapes", width: 100, height: 100) { w, h => [
    line(0, 10, w, 10, .ink, stroke: 2, dash: [6, 4])
    arc(50, 50, 30, from: 0, by: 180, line: .accent, stroke: 3, dash: [5])
    path([.Move(0, 80), .Line(w, 80)], line: .line, stroke: 2, dash: [8, 3, 2, 3])
    rect(10, 10, 20, 20, line: .ink, dash: [0, 0])
  ] }
}
fn main() { go(Home()) }
"#;
    let phone = Phone::with(text, &window(400, 2.0, false, false));
    let shapes = &phone.canvases()[0].0;
    assert_eq!(shapes[0].dash, Dash(vec![12.0, 8.0]));
    assert_eq!(shapes[1].dash, Dash(vec![10.0, 10.0]));
    assert_eq!(shapes[2].dash, Dash(vec![16.0, 6.0, 4.0, 6.0]));
    assert_eq!(shapes[3].dash, Dash::default());

    let dashed_boxes: Vec<(f32, f32)> = phone
        .window
        .screen
        .nodes
        .values()
        .filter(|n| n.look.border > 0.0 || n.look.border_dash > 0.0)
        .map(|n| (n.look.border, n.look.border_dash))
        .collect();
    assert_eq!(dashed_boxes, vec![(4.0, 12.0)]);
}

#[test]
fn subpixel_canvas_dash_draws_solid() {
    let text = r#"
screen Home() {
  canvas("Subpixel dashes", width: 100, height: 100) { w, h => [
    line(0, 10, w, 10, .ink, stroke: 2, dash: [0.001])
    line(0, 20, w, 20, .ink, stroke: 2, dash: [0.3, 0.4])
    line(0, 30, w, 30, .ink, stroke: 2, dash: [0.6])
  ] }
}
fn main() { go(Home()) }
"#;
    let phone = Phone::with(text, &window(400, 1.0, false, false));
    let shapes = &phone.canvases()[0].0;
    assert_eq!(shapes.len(), 3);
    assert_eq!(shapes[0].dash, Dash::default());
    assert_eq!(shapes[1].dash, Dash::default());
    assert_eq!(shapes[2].dash, Dash(vec![0.6, 0.6]));
}

#[test]
fn subpixel_box_border_dash_draws_solid() {
    let text = r#"
screen Home() {
  column {
    box(width: 100, height: 20, border: 2, border_dash: 0.001) { text("Tiny") }
    box(width: 100, height: 20, border: 2, border_dash: 0.4) { text("Short") }
    box(width: 100, height: 20, border: 2, border_dash: 0.5) { text("Visible") }
  }
}
fn main() { go(Home()) }
"#;
    let phone = Phone::with(text, &window(400, 1.0, false, false));
    let mut dashes: Vec<f32> = phone
        .window
        .screen
        .nodes
        .values()
        .filter(|n| n.look.border > 0.0)
        .map(|n| n.look.border_dash)
        .collect();
    dashes.sort_by(f32::total_cmp);
    assert_eq!(dashes, vec![0.0, 0.0, 0.5]);
}

#[test]
fn undrawable_gradients_and_dashes_never_reach_shapes() {
    let text = r#"
screen Home() {
  canvas("Safe", width: 100, height: 100) { w, h =>
    let nan = 0.0 / 0.0
    let inf = 1.0 / 0.0
    var too_many: [Color] = []
    for i in 0..33 { too_many.push(.accent) }
    var long_dash: [num] = []
    for i in 0..34 { long_dash.push(2.0) }
    return [
      rect(0, 0, 10, 10, fill: gradient(nan, 0, 10, 10, [.good, .bad]))
      rect(0, 0, 10, 10, fill: gradient(0, 0, 10, 10, [.good, .bad], stops: [0]))
      rect(0, 0, 10, 10, fill: gradient(0, 0, 10, 10, [.good, .bad], stops: [nan, 1]))
      rect(0, 0, 10, 10, fill: gradient(0, 0, 10, 10, too_many))
      circle(10, 10, 5, fill: gradient_around(10, 10, 0, [.good, .bad]))
      circle(10, 10, 5, fill: gradient_around(10, 10, -5, [.good, .bad]))
      arc(10, 10, 5, from: 0, by: 90, line: gradient_arc(10, 10, [.good, .bad], from: 0, by: 0))
      line(0, 0, 10, 10, .ink, dash: [-2, 4])
      line(0, 0, 10, 10, .ink, dash: [inf, 4])
      line(0, 0, 10, 10, .ink, dash: long_dash)
      circle(20, 20, 10, fill: .accent)
    ]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert_eq!(phone.bugs(), [""; 0]);
    let shapes = &phone.canvases()[0].0;
    assert_eq!(shapes.len(), 1, "{shapes:?}");
    assert_eq!(shapes[0].form, Form::Circle([20.0, 20.0, 10.0]));
}

#[test]
fn labels_follow_canvas_sides_clamping_overlap_and_200_percent_letters() {
    let text = r#"
let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"]
screen Home() {
  stack(width: 240, height: 140) {
    canvas("Chart") { w, h => [line(0, h - 24, w, h - 24, .line)] }
    labels(at: (w, h) => [
      anchor(0, 0, across: .Center, down: .Above)
      anchor(w, 0, across: .End, down: .Below)
      anchor(w / 2, h / 2, across: .Center, down: .Center)
      anchor(0, h, across: .Start, down: .Below)
      anchor(w * 0.2, h, across: .Center, down: .Below)
      anchor(w * 0.4, h, across: .Center, down: .Below)
      anchor(w * 0.6, h, across: .Center, down: .Below)
      anchor(w * 0.8, h, across: .Center, down: .Below)
      anchor(w, h, across: .End, down: .Below)
    ]) {
      text("TL", .small)
      text("TR", .small)
      text("MID", .small)
      for m in months { text(m, .small) }
    }
  }
}
fn main() { go(Home()) }
"#;
    let check_bounds_and_no_overlap = |phone: &Phone| -> Vec<(String, [i32; 4])> {
        let mut shown = Vec::new();
        for (id, words) in phone.window.texts() {
            let place = phone.window.screen.nodes[&id].place;
            if place[2] > 0 && place[3] > 0 {
                assert!(
                    place[0] >= 0
                        && place[1] >= 0
                        && place[0] + place[2] <= 240
                        && place[1] + place[3] <= 140,
                    "label {words:?} out of bounds: {place:?}"
                );
                shown.push((words, place));
            }
        }
        for i in 0..shown.len() {
            for j in i + 1..shown.len() {
                let a = shown[i].1;
                let b = shown[j].1;
                let overlaps = a[0] < b[0] + b[2]
                    && a[0] + a[2] > b[0]
                    && a[1] < b[1] + b[3]
                    && a[1] + a[3] > b[1];
                assert!(
                    !overlaps,
                    "labels {:?} ({a:?}) and {:?} ({b:?}) overlap",
                    shown[i].0, shown[j].0
                );
            }
        }
        shown
    };

    // At 100% letters, all 9 labels fit with zero overlap and zero cut-off.
    let mut phone = Phone::with(text, &window_scaled(400, 1.0, 1.0, false, false));
    assert_eq!(phone.bugs(), [""; 0]);
    let at100 = check_bounds_and_no_overlap(&phone);
    assert_eq!(at100.len(), 9, "{at100:?}");
    let tl = at100.iter().find(|it| it.0 == "TL").unwrap().1;
    let tr = at100.iter().find(|it| it.0 == "TR").unwrap().1;
    let mid = at100.iter().find(|it| it.0 == "MID").unwrap().1;
    assert_eq!((tl[0], tl[1]), (0, 0), "clamped top-left: {tl:?}");
    assert_eq!(tr[0] + tr[2], 240, "aligned top-right: {tr:?}");
    assert!((mid[0] + mid[2] / 2 - 120).abs() <= 1, "centred X: {mid:?}");
    assert!((mid[1] + mid[3] / 2 - 70).abs() <= 1, "centred Y: {mid:?}");

    // At 200% letters, labels grow, stay inside bounds, never overlap, and crowded months hide cleanly.
    phone.send(&window_scaled(400, 1.0, 2.0, false, false));
    assert_eq!(phone.bugs(), [""; 0]);
    let at200 = check_bounds_and_no_overlap(&phone);
    let mid200 = at200.iter().find(|it| it.0 == "MID").unwrap().1;
    assert!(
        mid200[2] > mid[2] && mid200[3] > mid[3],
        "grew at 200%: {mid:?} -> {mid200:?}"
    );
    assert!(
        at200.len() < 9 && at200.len() >= 5,
        "expected crowded labels hidden cleanly: {at200:?}"
    );
}

#[test]
fn labels_mirror_in_right_to_left_and_stay_pure() {
    let text = r#"
screen Home() {
  stack(width: 200, height: 100) {
    canvas("Chart") { w, h => [line(0, h, w, h, .line)] }
    labels(at: (w, h) => [
      anchor(10, 20, across: .Start, down: .Below)
      anchor(0.0 / 0.0, 50)
    ]) {
      text("Start", .small)
      text("Bad", .small)
    }
  }
}
fn main() { go(Home()) }
"#;
    let ltr = Phone::with(text, &window(400, 1.0, false, false));
    let rtl = Phone::with(text, &window(400, 1.0, false, true));
    let place_of = |p: &Phone, word: &str| {
        let id = p
            .window
            .texts()
            .into_iter()
            .find(|it| it.1 == word)
            .unwrap()
            .0;
        p.window.screen.nodes[&id].place
    };
    let a = place_of(&ltr, "Start");
    let b = place_of(&rtl, "Start");
    let ltr_x = ltr.canvases()[0].1[0];
    let rtl_x = rtl.canvases()[0].1[0];
    assert_eq!(a[0] - ltr_x, 10);
    assert_eq!(b[0] - rtl_x, 200 - 10 - b[2]);
    // NaN anchor hides only that label safely.
    assert_eq!(place_of(&ltr, "Bad")[2..4], [0, 0]);

    // Purity check: mutating state or pausing inside `labels` is refused.
    let bad_set = checked("state n = 0\nscreen Home() {\n  labels(at: (w, h) => {\n    n += 1\n    return []\n  }) { }\n}\nfn main() { go(Home()) }\n").err().unwrap();
    assert!(bad_set.contains("E052"), "{bad_set}");
    let bad_pause = checked("screen Home() {\n  labels(at: (w, h) => {\n    wait(1s)\n    return []\n  }) { }\n}\nfn main() { go(Home()) }\n").err().unwrap();
    assert!(bad_pause.contains("E050"), "{bad_pause}");
}

#[test]
fn labels_content_axis_grows_at_200_percent_and_reacts_to_state() {
    let text = r#"
state y_pos = 20.0
screen Home() {
  button("Move") { y_pos = 80.0 }
  row(width: 240, height: 120) {
    labels(width: .content, height: .fill, at: (w, h) => [
      anchor(w, y_pos, across: .End, down: .Center)
      anchor(w, h, across: .End, down: .Above)
    ]) {
      text("100%", .small)
      text("0%", .small)
    }
    canvas("Plot") { w, h => [line(0, h, w, h, .line)] }
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::with(text, &window_scaled(400, 1.0, 1.0, false, false));
    assert_eq!(phone.bugs(), [""; 0]);
    let plot_w_100 = phone.canvases()[0].1[2];
    let top_y_before = {
        let id = phone
            .window
            .texts()
            .into_iter()
            .find(|it| it.1 == "100%")
            .unwrap()
            .0;
        phone.window.screen.nodes[&id].place[1]
    };
    phone.press("Move");
    let top_y_after = {
        let id = phone
            .window
            .texts()
            .into_iter()
            .find(|it| it.1 == "100%")
            .unwrap()
            .0;
        phone.window.screen.nodes[&id].place[1]
    };
    assert!(
        top_y_after > top_y_before + 40,
        "{top_y_before} -> {top_y_after}"
    );

    // At 200% letters, the `.content` Y-axis widens automatically, leaving the rest for the canvas.
    phone.send(&window_scaled(400, 1.0, 2.0, false, false));
    let plot_w_200 = phone.canvases()[0].1[2];
    assert!(
        plot_w_200 < plot_w_100,
        "Y-axis should widen at 200%: plot {plot_w_100} -> {plot_w_200}"
    );
}
