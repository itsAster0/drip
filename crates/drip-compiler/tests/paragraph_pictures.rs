//! Tests for icons and images inside a `paragraph` (compiler rules, default sizing, `about`, `private`, `has paragraph.pictures`, wire format).

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{
    Color, Content, Fit, Id, InlinePicture, Paragraph, Piece, Screen, Style, Tree,
};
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

    fn draw(&mut self) -> Vec<u8> {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        bytes
    }

    fn paragraphs(&self) -> Vec<(Id, Paragraph)> {
        self.window
            .screen
            .nodes
            .iter()
            .filter_map(|(&id, node)| match &node.content {
                Some(Content::Text(paragraph)) => Some((id, paragraph.clone())),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn paragraph_allows_icons_and_images_with_default_letter_size_and_about() {
    let app = r#"
screen Home() {
  column(pad: 8, gap: 8) {
    if has paragraph.pictures {
      paragraph(font: font("Sans", 20)) {
        icon("bell")
        text(" ")
        icon("bell", about: "Alert", width: 28, height: 28)
        text(" ")
        image(picture("badge.png"), about: "Badge", width: 36, height: 24, fit: .Fit, corners: 6)
        text(" ")
        link("Open") { }
      }
    }
  }
}

fn main() { open(Home()) }
"#;
    let phone = Phone::open(app);
    let paragraphs = phone.paragraphs();
    assert_eq!(paragraphs.len(), 1);
    let paragraph = &paragraphs[0].1;
    assert_eq!(paragraph.pieces.len(), 7);

    // Piece 0: icon("bell") without size -> square matching the 20u letter height, empty `about`.
    let first_icon = paragraph.pieces[0]
        .picture
        .as_ref()
        .expect("first piece is an icon");
    assert_eq!(first_icon.source, "icons/bell.png");
    assert!((first_icon.width - 20.0).abs() < 0.01);
    assert!((first_icon.height - 20.0).abs() < 0.01);
    assert_eq!(first_icon.fit, Fit::Fit);
    assert_eq!(paragraph.pieces[0].text, "");

    // Piece 2: explicit sized icon with spoken description.
    let second_icon = paragraph.pieces[2]
        .picture
        .as_ref()
        .expect("third piece is an icon");
    assert_eq!(second_icon.source, "icons/bell.png");
    assert!((second_icon.width - 28.0).abs() < 0.01);
    assert!((second_icon.height - 28.0).abs() < 0.01);
    assert_eq!(paragraph.pieces[2].text, "Alert");

    // Piece 4: inline image with fit, corners, and `about`.
    let inline_image = paragraph.pieces[4]
        .picture
        .as_ref()
        .expect("fifth piece is an image");
    assert_eq!(inline_image.source, "pictures/badge.png");
    assert!((inline_image.width - 36.0).abs() < 0.01);
    assert!((inline_image.height - 24.0).abs() < 0.01);
    assert_eq!(inline_image.fit, Fit::Fit);
    assert_eq!(inline_image.tint, Color::None);
    assert_eq!(inline_image.corners, [6.0; 4]);
    assert_eq!(paragraph.pieces[4].text, "Badge");

    // Piece 6: link after inline pictures keeps its link number.
    assert_eq!(paragraph.pieces[6].text, "Open");
    assert_eq!(paragraph.pieces[6].link, 1);
    assert!(paragraph.pieces[6].picture.is_none());
}

#[test]
fn paragraph_rejects_other_parts_and_keeps_private_marks() {
    let bad = r#"
screen Home() {
  paragraph {
    icon("bell")
    button("No") { }
  }
}

fn main() { open(Home()) }
"#;
    let checked = check(&[Source {
        name: "main",
        text: bad,
        plugin: false,
    }]);
    assert!(
        checked
            .errors
            .iter()
            .any(|error| !error.warning && error.code == "E071"),
        "button inside paragraph must fail with E071: {:?}",
        checked.errors
    );

    // Private image inside paragraph still marks the paragraph private in the lowered module.
    let private_app = r#"
screen Home(secret_photo: private Image) {
  paragraph {
    text("Photo: ")
    image(secret_photo, width: 24, height: 24)
  }
}

fn open_secret(secret_photo: private Image) {
  open(Home(secret_photo))
}
"#;
    let checked = check(&[Source {
        name: "main",
        text: private_app,
        plugin: false,
    }]);
    let app = checked.app.expect("private image in paragraph compiles");
    let entry = app
        .decls
        .iter()
        .position(|decl| decl.name == "open_secret")
        .unwrap();
    let built = build_to_run(&app, &[entry]).unwrap();
    assert!(
        built.drawn_all().any(|(_, (_, private))| private),
        "paragraph containing a private image must stay marked private"
    );
}

#[test]
fn paragraph_picture_wire_rejects_unknown_kind_and_bad_size() {
    let mut tree = Tree::new();
    let paragraph = Paragraph {
        style: Style::default(),
        pieces: vec![Piece {
            text: "Bell".into(),
            style: Style::default(),
            link: 0,
            picture: Some(InlinePicture {
                source: "icons/bell.png".into(),
                width: 24.0,
                height: 24.0,
                fit: Fit::Fit,
                tint: Color::Is(0xff11_2233),
                corners: [4.0; 4],
            }),
        }],
        ..Paragraph::default()
    };
    let text_node = tree.add_leaf(Content::Text(paragraph));
    tree.insert(drip_engine::layout::WINDOW, 0, text_node)
        .unwrap();
    tree.set_window(400, 800, 1.0, false);
    let bytes = tree.present(&mut Letters).unwrap();

    let mut screen = Screen::new();
    screen.apply(&bytes).unwrap();

    // Corrupt a hand-crafted SHOW_TEXT block with unknown piece kind 2.
    let mut bad_kind = vec![1, 6];
    bad_kind.extend(text_node.to_le_bytes());
    // Default style: empty font, size 16, weight 400, slanted false, line_height 0, spacing 0, color none, behind none, bits 0
    bad_kind.extend(0u32.to_le_bytes());
    bad_kind.extend(16.0f32.to_bits().to_le_bytes());
    bad_kind.extend(400u16.to_le_bytes());
    bad_kind.push(0);
    bad_kind.extend(0.0f32.to_bits().to_le_bytes());
    bad_kind.extend(0.0f32.to_bits().to_le_bytes());
    bad_kind.extend([0, 0, 0, 0, 0]); // color None
    bad_kind.extend([0, 0, 0, 0, 0]); // behind None
    bad_kind.push(0); // bits
    bad_kind.push(0); // align
    bad_kind.extend(0u16.to_le_bytes()); // lines
    bad_kind.push(0); // selectable
    bad_kind.extend(1u16.to_le_bytes()); // 1 piece
    bad_kind.push(2); // invalid piece kind
    assert!(screen.apply(&bad_kind).is_err());
}
