//! Tests for font options, image fit, smallest/largest sizes in looks, and input focus.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Fit, Style};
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

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
}

fn errors(text: &str) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let files = [("main", text)];
    let errors = check(&sources).errors;
    errors.iter().map(|it| it.show_in(&files)).collect()
}

fn window_event(width: i32, height: i32, unit: f32, font_scale: f32) -> Vec<u8> {
    let mut bytes = vec![9];
    for number in [width, height] {
        bytes.extend(number.to_le_bytes());
    }
    for number in [unit, font_scale] {
        bytes.extend(number.to_bits().to_le_bytes());
    }
    bytes.extend([0; 5 * 4]);
    bytes.extend([0, 1, 0]);
    bytes.extend(0i32.to_le_bytes());
    bytes
}

impl Phone {
    fn open(text: &str, event: &[u8]) -> Phone {
        let sources = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let app = check(&sources)
            .app
            .unwrap_or_else(|| panic!("{}", errors(text)));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, event).unwrap();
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
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
    }

    fn send(&mut self, bytes: &[u8]) {
        self.live.deliver(&mut self.said, bytes).unwrap();
        self.draw();
    }

    fn write(&mut self, what: &str, by: &str) {
        let parent = |node| self.live.views.parent(node);
        let events = self.window.write(what, by, parent).expect(by);
        for event in events {
            self.send(&event);
        }
    }

    fn text_node(&self, words: &str) -> (Style, [i32; 4]) {
        self.window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Text(p))
                    if p.pieces
                        .iter()
                        .map(|it| it.text.as_str())
                        .collect::<String>()
                        == words =>
                {
                    Some((p.pieces[0].style.clone(), node.place))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no text {words:?} on screen"))
    }

    fn input_node(&self, hint: &str) -> (Style, [i32; 4]) {
        self.window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Input(input)) if input.hint == hint => {
                    Some((input.style.clone(), node.place))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no input with hint {hint:?} on screen"))
    }

    fn image_fit(&self, about: &str) -> Fit {
        self.window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Image { fit, .. }) if node.says.label == about => Some(*fit),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no image with about {about:?} on screen"))
    }
}

#[test]
fn font_options_apply_to_text_and_input_and_scale_with_phone_letters() {
    let app = r#"
theme Book {
  fonts {
    body: font("Sans", 16, weight: 500, line_height: 28, letter_spacing: 1.5, slanted: true)
    title: font("Sans", 20, bold: true)
    heavy: font("Sans", 18, weight: 800)
  }
}

screen Home() {
  state note = ""
  column(pad: 8) {
    text("Theme body")
    text("Theme title", font: .title)
    text("Plain bold", bold: true)
    text("Heavy bold", font: .heavy, bold: true)
    text(
      "Direct",
      font: font("Serif", 14, weight: 600, line_height: 36, letter_spacing: 2, slanted: true)
    )
    input(
      note,
      hint: "Field",
      font: font("Sans", 15, weight: 500, line_height: 32, letter_spacing: 1, slanted: true)
    ) { next => note = next }
    box(width: 32, height: 32) {
      text("S", font: font("Sans", 12, line_height: 20, letter_spacing: 1))
    }
    themed(Book.with(font_scale: 1.5)) {
      text("Scaled theme")
    }
  }
}

fn main() { open(Home()) }
"#;
    let normal = Phone::open(app, &window_event(400, 800, 1.0, 1.0));
    let (body, body_place) = normal.text_node("Theme body");
    assert_eq!(body.weight, 500);
    assert!(body.slanted);
    assert!((body.size - 16.0).abs() < 1e-4);
    assert!((body.line_height - 28.0).abs() < 1e-4);
    assert!((body.spacing - 1.5).abs() < 1e-4);
    assert_eq!(body_place[3], 28, "headless measure respects line_height");

    let (title, _) = normal.text_node("Theme title");
    assert_eq!(title.weight, 700);
    assert!(!title.slanted);
    assert!((title.line_height - 0.0).abs() < 1e-4);
    assert!((title.spacing - 0.0).abs() < 1e-4);

    let (plain_bold, _) = normal.text_node("Plain bold");
    assert_eq!(plain_bold.weight, 700);

    let (heavy_bold, _) = normal.text_node("Heavy bold");
    assert_eq!(heavy_bold.weight, 800);

    let (direct, direct_place) = normal.text_node("Direct");
    assert_eq!(direct.font, "Serif");
    assert_eq!(direct.weight, 600);
    assert!(direct.slanted);
    assert!((direct.size - 14.0).abs() < 1e-4);
    assert!((direct.line_height - 36.0).abs() < 1e-4);
    assert!((direct.spacing - 2.0).abs() < 1e-4);
    assert_eq!(direct_place[3], 36);

    let (field, field_place) = normal.input_node("Field");
    assert_eq!(field.weight, 500);
    assert!(field.slanted);
    assert!((field.size - 15.0).abs() < 1e-4);
    assert!((field.line_height - 32.0).abs() < 1e-4);
    assert!((field.spacing - 1.0).abs() < 1e-4);
    assert_eq!(field_place[3], 32);

    let (scaled_theme, _) = normal.text_node("Scaled theme");
    assert!((scaled_theme.size - 24.0).abs() < 1e-4);
    assert!((scaled_theme.line_height - 42.0).abs() < 1e-4);
    assert!((scaled_theme.spacing - 2.25).abs() < 1e-4);

    // At 200% phone letter size, size, line_height and letter_spacing double for both text and input.
    let large = Phone::open(app, &window_event(400, 800, 1.0, 2.0));
    let (direct_large, direct_large_place) = large.text_node("Direct");
    assert!((direct_large.size - 28.0).abs() < 1e-4);
    assert!((direct_large.line_height - 72.0).abs() < 1e-4);
    assert!((direct_large.spacing - 4.0).abs() < 1e-4);
    assert_eq!(direct_large_place[3], 72);

    let (field_large, field_large_place) = large.input_node("Field");
    assert!((field_large.size - 30.0).abs() < 1e-4);
    assert!((field_large.line_height - 64.0).abs() < 1e-4);
    assert!((field_large.spacing - 2.0).abs() < 1e-4);
    assert_eq!(field_large_place[3], 64);

    // Inside a symbol (<48x48), sizes do not grow with the phone's letter setting.
    let (sym, _) = large.text_node("S");
    assert!((sym.size - 12.0).abs() < 1e-4);
    assert!((sym.line_height - 20.0).abs() < 1e-4);
    assert!((sym.spacing - 1.0).abs() < 1e-4);
}

#[test]
fn image_fit_defaults_to_fill_and_supports_fit_and_stretch() {
    let app = r#"
screen Gallery() {
  column(pad: 8, gap: 8) {
    image(picture("wide.png"), about: "Default", width: 120, height: 120)
    image(picture("wide.png"), about: "Whole", fit: .Fit, width: 120, height: 120)
    image(picture("wide.png"), about: "Stretched", fit: .Stretch, width: 120, height: 120)
  }
}

fn main() { open(Gallery()) }
"#;
    let phone = Phone::open(app, &window_event(400, 800, 1.0, 1.0));
    assert_eq!(phone.image_fit("Default"), Fit::Fill);
    assert_eq!(phone.image_fit("Whole"), Fit::Fit);
    assert_eq!(phone.image_fit("Stretched"), Fit::Stretch);
}

#[test]
fn least_and_most_width_and_height_clamp_layout() {
    let app = r#"
theme Grid {
  space { tap: 48 }
}

look box.bounded {
  least_width: 140
  least_height: .tap
}

screen Sheet() {
  column(align: .Start, gap: 4) {
    box(.bounded) { text("Min") }
    box(width: .fill, most_width: 180, most_height: 50) {
      box(height: 120) { text("Max") }
    }
    box(least_width: 160, most_width: 100) { text("Least wins") }
    themed(Grid.with(space_scale: 2)) {
      box(.bounded) { text("Scaled min") }
    }
  }
}

fn main() { open(Sheet()) }
"#;
    let phone = Phone::open(app, &window_event(400, 800, 1.0, 1.0));
    let box_of = |label: &str| {
        let text_id = phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| match &node.content {
                Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == label) => {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {label}"));
        let parent = phone.window.screen.nodes[&text_id].parent.unwrap();
        phone.window.screen.nodes[&parent].place
    };

    let min_box = box_of("Min");
    assert_eq!((min_box[2], min_box[3]), (140, 48));

    // "Max" sits inside an inner box (height: 120) inside the outer bounded box (most_width: 180, most_height: 50).
    let max_text = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, node)| match &node.content {
            Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == "Max") => {
                Some(id)
            }
            _ => None,
        })
        .unwrap();
    let inner = phone.window.screen.nodes[&max_text].parent.unwrap();
    let outer = phone.window.screen.nodes[&inner].parent.unwrap();
    let max_box = phone.window.screen.nodes[&outer].place;
    assert_eq!((max_box[2], max_box[3]), (180, 50));

    let wins_box = box_of("Least wins");
    assert_eq!(wins_box[2], 160);

    let scaled = box_of("Scaled min");
    assert_eq!((scaled[2], scaled[3]), (140, 96));
}

#[test]
fn input_focus_fires_when_gained_and_leave_when_lost() {
    let app = r#"
screen Form() {
  state first = ""
  state second = ""
  state third = ""
  state events = ""

  column(pad: 8, gap: 8) {
    text("Log: {events}")
    text("Values: {first}/{second}/{third}")
    input(
      first,
      hint: "First",
      about: "First",
      focus: () => { events = "{events}f1," },
      leave: () => { events = "{events}l1," },
      submit: () => { events = "{events}s1," }
    ) { next => first = next }
    input(
      second,
      hint: "Second",
      focus: () => { events = "{events}f2," },
      leave: () => { events = "{events}l2," }
    ) { next => second = next }
    input(third, hint: "Plain") { next => third = next }
  }
}

fn main() { open(Form()) }
"#;
    let mut phone = Phone::open(app, &window_event(400, 800, 1.0, 1.0));
    assert!(phone.window.shows("Log: "));

    phone.write("hi", "First");
    assert!(phone.window.shows("Log: f1,"));
    assert!(phone.window.shows("Values: hi//"));

    // Typing again into the already-focused field does not re-fire `focus`.
    phone.write("hi!", "First");
    assert!(phone.window.shows("Log: f1,"));
    assert!(phone.window.shows("Values: hi!//"));

    // Submitting First still fires `submit`.
    let first_id = phone
        .window
        .field("First", |node| phone.live.views.parent(node))
        .unwrap();
    let mut submit_ev = vec![6];
    submit_ev.extend(first_id.to_le_bytes());
    phone.send(&submit_ev);
    assert!(phone.window.shows("Log: f1,s1,"));

    // Moving to Second fires `leave` on First and `focus` on Second.
    phone.write("yo", "Second");
    assert!(phone.window.shows("Log: f1,s1,l1,f2,"));
    assert!(phone.window.shows("Values: hi!/yo/"));

    // Moving to Plain (no `focus`/`leave`) fires `leave` on Second cleanly.
    phone.write("ok", "Plain");
    assert!(phone.window.shows("Log: f1,s1,l1,f2,l2,"));
    assert!(phone.window.shows("Values: hi!/yo/ok"));
}
