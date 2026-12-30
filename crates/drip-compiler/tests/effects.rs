//! Look `effects` (blur, colour tables, effect shaders, and tracked blur): compiler, AGSL and engine.

use drip_code::border::{APP, Interpreter};
use drip_code::can::Can;
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Along, Changes, Effect, Screen};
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

fn window_bytes(unit: f32) -> Vec<u8> {
    let mut out = vec![9u8];
    for size in [300i32, 400] {
        out.extend(size.to_le_bytes());
    }
    out.extend(unit.to_le_bytes());
    out.extend(1.0f32.to_le_bytes());
    for zero in [0i32; 5] {
        out.extend(zero.to_le_bytes());
    }
    out.push(0); // dark
    out.push(1); // less_motion
    out.push(0); // right_to_left
    out.extend(300i32.to_le_bytes());
    out
}

fn run_screen(text: &str, unit: f32) -> (Screen, Vec<String>) {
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
    let main = app.decls.iter().position(|it| it.name == "main").unwrap();
    let built = build_to_run(&app, &[main]).unwrap_or_else(|err| panic!("{err:?}"));
    if let Err(err) = &built.runs[0].func {
        panic!("{err:?}");
    }
    let used: Vec<String> = Can::used(&built.module)
        .into_iter()
        .map(|it| it.key())
        .collect();
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
    live.tick(&mut said, 1_000);
    live.deliver(&mut said, &window_bytes(unit)).unwrap();
    let start = live.vm.name(&built.runs[0].start);
    live.event(&mut said, APP, start, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    live.answer(&mut said, call.unwrap(), vec![]);
    let bytes = live.present(&mut said, &mut Letters).unwrap();
    let mut window = Window::default();
    window.apply(&bytes).unwrap();
    (window.screen, used)
}

fn errors_of(text: &str) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    checked.errors.iter().map(|it| it.show_in(&files)).collect()
}

#[test]
fn blur_colors_and_effect_shader_reach_the_screen_in_order() {
    let source = r#"
fn ripple(x: num, y: num, amount: num, sample: (num, num) -> Rgb) -> Rgb {
  let offset = sin(y * 0.2) * amount
  return sample(x + offset, y)
}
screen Home() {
  box(
    width: 100,
    height: 100,
    fill: #FF0000,
    effects: [.Blur(8), .Colors(grey(1)), .Shader(shader(ripple, amount: 4))],
  ) {
    text("Hello")
  }
}
fn main() { go(Home()) }
"#;
    let (screen, used) = run_screen(source, 2.0);
    assert!(used.iter().any(|key| key == "look effects"));
    assert_eq!(screen.shaders.len(), 1);
    assert!(screen.shaders[0].contains("uniform shader _in;"));
    assert!(screen.shaders[0].contains("_sample("));
    assert_eq!(screen.paints.len(), 1);

    let box_node = screen
        .nodes
        .values()
        .find(|node| !node.effects.is_empty())
        .expect("a box with effects");
    assert_eq!(box_node.effects.len(), 3);
    assert_eq!(box_node.effects[0], Effect::Blur(16.0));
    match &box_node.effects[1] {
        Effect::Colors(matrix) => {
            assert!((matrix[0] - 0.2126).abs() < 1e-4);
            assert!((matrix[1] - 0.7152).abs() < 1e-4);
            assert!((matrix[2] - 0.0722).abs() < 1e-4);
            assert!((matrix[18] - 1.0).abs() < 1e-4);
        }
        other => panic!("expected Colors, got {other:?}"),
    }
    assert_eq!(box_node.effects[2], Effect::Shader(0));
}

#[test]
fn blur_can_follow_a_scroll_track_without_running_scripts() {
    let source = r#"
screen Home() {
  let where = scrolled()
  scroll(scroll: where) {
    box(
      width: 100,
      height: 100,
      fill: #2244AA,
      effects: [.Colors(tinted(#00FF00, 0.5)), .Blur(where.follow([0: 0, 120: 10]))],
    ) {
      text("Card")
    }
    box(height: 600) { }
  }
}
fn main() { go(Home()) }
"#;
    let (screen, _) = run_screen(source, 2.0);
    let box_node = screen
        .nodes
        .values()
        .find(|node| !node.effects.is_empty())
        .expect("a box with tracked blur");
    assert_eq!(box_node.effects.len(), 2);
    assert_eq!(box_node.effects[1], Effect::Blur(0.0));
    assert_eq!(box_node.follows.len(), 1);
    let follow = &box_node.follows[0];
    assert_eq!(follow.what, Changes::Effect(1));
    assert!(matches!(follow.along, Along::Scroll(_)));
    // Places and blur radius are both scaled by unit = 2.0.
    assert_eq!(follow.points, vec![[0.0, 0.0], [240.0, 20.0]]);
}

#[test]
fn colour_table_helpers_produce_exact_matrices() {
    let source = r#"
screen Home() {
  box(width: 20, height: 20, effects: [
    .Colors(grey(0)),
    .Colors(saturated(2)),
    .Colors(brighter(0.25)),
    .Colors(contrast(0)),
    .Colors(tinted(#FF0000, 1)),
  ]) { }
}
fn main() { go(Home()) }
"#;
    let (screen, _) = run_screen(source, 1.0);
    let box_node = screen
        .nodes
        .values()
        .find(|node| node.effects.len() == 5)
        .expect("a box with five colour effects");
    let matrices: Vec<[f32; 20]> = box_node
        .effects
        .iter()
        .map(|it| match it {
            Effect::Colors(matrix) => *matrix,
            other => panic!("expected Colors, got {other:?}"),
        })
        .collect();
    // grey(0) is the identity matrix.
    assert!((matrices[0][0] - 1.0).abs() < 1e-4);
    assert!(matrices[0][1].abs() < 1e-4);
    assert!((matrices[0][6] - 1.0).abs() < 1e-4);
    assert!((matrices[0][12] - 1.0).abs() < 1e-4);
    // saturated(2): diagonal > 1, off-diagonal < 0, row sum = 1.
    assert!(matrices[1][0] > 1.0 && matrices[1][1] < 0.0);
    assert!(((matrices[1][0] + matrices[1][1] + matrices[1][2]) - 1.0).abs() < 1e-4);
    // brighter(0.25): offsets at [4, 9, 14] are 0.25.
    assert!((matrices[2][4] - 0.25).abs() < 1e-4);
    assert!((matrices[2][9] - 0.25).abs() < 1e-4);
    assert!((matrices[2][14] - 0.25).abs() < 1e-4);
    // contrast(0): flat mid-grey (scale 0, offset 0.5).
    assert!(matrices[3][0].abs() < 1e-4 && (matrices[3][4] - 0.5).abs() < 1e-4);
    // tinted(#FF0000, 1): pure red.
    assert!(matrices[4][0].abs() < 1e-4);
    assert!((matrices[4][4] - 1.0).abs() < 1e-4);
    assert!(matrices[4][9].abs() < 1e-4);
    assert!(matrices[4][14].abs() < 1e-4);
}

#[test]
fn effect_shader_checks_sample_type_and_refuses_else_and_plain_shaders() {
    let bad_else = r#"
fn pass(x: num, y: num, sample: (num, num) -> Rgb) -> Rgb { sample(x, y) }
screen Home() {
  box(effects: [.Shader(shader(pass, else: .card))]) { }
}
fn main() { go(Home()) }
"#;
    let shown = errors_of(bad_else);
    assert!(shown.contains("else:"), "{shown}");

    let bad_sample_type = r#"
fn broken(x: num, y: num, sample: (num) -> Rgb) -> Rgb { sample(x) }
screen Home() {
  box(effects: [.Shader(shader(broken))]) { }
}
fn main() { go(Home()) }
"#;
    let shown = errors_of(bad_sample_type);
    assert!(shown.contains("sample"), "{shown}");

    let plain_in_effect = r#"
fn solid(x: num, y: num) -> Rgb { rgb(1, 0, 0) }
screen Home() {
  box(effects: [.Shader(shader(solid, else: .card))]) { }
}
fn main() { go(Home()) }
"#;
    let shown = errors_of(plain_in_effect);
    assert!(!shown.is_empty(), "a fill shader must not fit in .Shader");

    let on_text = r#"
screen Home() {
  text("hi", effects: [.Blur(4)])
}
fn main() { go(Home()) }
"#;
    let shown = errors_of(on_text);
    assert!(!shown.is_empty(), "effects must not be allowed on text");
}

#[test]
fn plain_box_has_no_effects_and_has_look_effects_works() {
    let plain = r#"
screen Home() {
  box(width: 50, height: 50, fill: .card) { text("plain") }
}
fn main() { go(Home()) }
"#;
    let (screen, used) = run_screen(plain, 1.0);
    assert!(!used.iter().any(|key| key == "look effects"));
    assert!(screen.nodes.values().all(|node| node.effects.is_empty()));

    let guarded = r#"
screen Home() {
  if has look.effects {
    box(width: 50, height: 50, effects: [.Blur(4)]) { }
  }
}
fn main() { go(Home()) }
"#;
    let (screen, used) = run_screen(guarded, 1.0);
    assert!(used.iter().any(|key| key == "look effects"));
    assert!(screen.nodes.values().any(|node| !node.effects.is_empty()));
}
