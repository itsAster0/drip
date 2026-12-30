//! Tests for `selectable` on `text` and `paragraph`: compiler `private` checks, `has selectable`, wire round-trip and damaged bytes.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Paragraph, Piece, Screen, Style, Tree};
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

fn window_event() -> Vec<u8> {
    let mut bytes = vec![9];
    for number in [400i32, 800i32] {
        bytes.extend(number.to_le_bytes());
    }
    for number in [1.0f32, 1.0f32] {
        bytes.extend(number.to_bits().to_le_bytes());
    }
    bytes.extend([0; 5 * 4]);
    bytes.extend([0, 1, 0]);
    bytes.extend(0i32.to_le_bytes());
    bytes
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
}

impl Phone {
    fn open(text: &str) -> Phone {
        let sources = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let files = [("main", text)];
        let checked = check(&sources);
        let app = checked.app.unwrap_or_else(|| {
            let errors: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
            panic!("{errors}")
        });
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]).unwrap();
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &window_event()).unwrap();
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

    fn paragraph_with(&self, needle: &str) -> Paragraph {
        self.window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Text(paragraph))
                    if paragraph.pieces.iter().any(|piece| piece.text == needle) =>
                {
                    Some(paragraph.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no text {needle:?} on screen"))
    }
}

fn check_errors(text: &str) -> Vec<(String, String)> {
    let checked = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    checked
        .errors
        .into_iter()
        .filter(|error| !error.warning)
        .map(|error| (error.code.to_string(), error.message))
        .collect()
}

#[test]
fn selectable_sets_wire_flag_only_where_asked_and_builds_with_guard() {
    let app = r#"
screen Home() {
  column(pad: 8, gap: 8) {
    text("Plain")
    if has selectable {
      text("Copyable", selectable: true)
      text("ExplicitFalse", selectable: false)
      paragraph(selectable: true) {
        text("Copy ")
        link("terms") { }
      }
      paragraph {
        text("PlainPara")
      }
    }
  }
}

fn main() { open(Home()) }
"#;
    let phone = Phone::open(app);
    assert!(!phone.paragraph_with("Plain").selectable);
    assert!(phone.paragraph_with("Copyable").selectable);
    assert!(!phone.paragraph_with("ExplicitFalse").selectable);
    assert!(phone.paragraph_with("Copy ").selectable);
    assert!(!phone.paragraph_with("PlainPara").selectable);
}

#[test]
fn selectable_rejects_private_values_in_text_and_paragraph() {
    let bad_text = r#"
screen Home(secret: private text) {
  text(secret, selectable: true)
}
"#;
    let errors = check_errors(bad_text);
    assert!(
        errors.iter().any(|(code, message)| code == "E071"
            && message.contains("private")
            && message.contains("selectable")),
        "expected E071 for private selectable text: {errors:?}"
    );

    let bad_dynamic = r#"
screen Home(secret: private text, allow: bool) {
  text(secret, selectable: allow)
}
"#;
    let errors = check_errors(bad_dynamic);
    assert!(
        errors
            .iter()
            .any(|(code, message)| code == "E071" && message.contains("private")),
        "expected E071 for private text with dynamic selectable: {errors:?}"
    );

    let bad_paragraph = r#"
screen Home(secret: private text) {
  paragraph(selectable: true) {
    text("Token: ")
    text(secret)
  }
}
"#;
    let errors = check_errors(bad_paragraph);
    assert!(
        errors.iter().any(|(code, message)| code == "E071"
            && message.contains("private")
            && message.contains("paragraph")),
        "expected E071 for private selectable paragraph: {errors:?}"
    );

    let bad_paragraph_image = r#"
screen Home(photo: private Image) {
  paragraph(selectable: true) {
    text("Pic: ")
    image(photo, width: 20, height: 20)
  }
}
"#;
    let errors = check_errors(bad_paragraph_image);
    assert!(
        errors
            .iter()
            .any(|(code, message)| code == "E071" && message.contains("private")),
        "expected E071 for private image in selectable paragraph: {errors:?}"
    );

    // Explicit `selectable: false` or omitted `selectable` with a private value stays allowed.
    let allowed = r#"
screen Home(secret: private text) {
  column {
    text(secret)
    text(secret, selectable: false)
    paragraph(selectable: false) { text(secret) }
    paragraph { text(secret) }
  }
}
"#;
    let errors = check_errors(allowed);
    assert!(errors.is_empty(), "expected no errors: {errors:?}");
}

#[test]
fn selectable_wire_rejects_damaged_bool() {
    let mut tree = Tree::new();
    let text_node = tree.add_leaf(Content::Text(Paragraph {
        style: Style::default(),
        selectable: true,
        pieces: vec![Piece {
            text: "Hello".into(),
            ..Piece::default()
        }],
        ..Paragraph::default()
    }));
    tree.insert(drip_engine::layout::WINDOW, 0, text_node)
        .unwrap();
    tree.set_window(400, 800, 1.0, false);
    let bytes = tree.present(&mut Letters).unwrap();
    let mut screen = Screen::new();
    screen.apply(&bytes).unwrap();

    // Corrupt SHOW_TEXT with invalid selectable bool byte (2).
    let mut bad_bool = vec![1, 6];
    bad_bool.extend(text_node.to_le_bytes());
    bad_bool.extend(0u32.to_le_bytes()); // empty font
    bad_bool.extend(16.0f32.to_bits().to_le_bytes());
    bad_bool.extend(400u16.to_le_bytes());
    bad_bool.push(0); // slanted
    bad_bool.extend(0.0f32.to_bits().to_le_bytes()); // line_height
    bad_bool.extend(0.0f32.to_bits().to_le_bytes()); // spacing
    bad_bool.extend([0; 5]); // color
    bad_bool.extend([0; 5]); // behind
    bad_bool.push(0); // bits
    bad_bool.push(0); // align
    bad_bool.extend(0u16.to_le_bytes()); // lines
    bad_bool.push(2); // invalid selectable bool
    bad_bool.extend(0u16.to_le_bytes()); // 0 pieces
    assert!(screen.apply(&bad_bool).is_err());
}
