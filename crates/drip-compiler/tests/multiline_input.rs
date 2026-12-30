//! Tests for multiline `input` (`lines: 5`): grows from 1 to 5 lines, caps at 5, shrinks back, ignores Enter submit, keeps runs.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Enter, Id, Input};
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

fn window_event(width: i32, height: i32, keyboard: i32) -> Vec<u8> {
    let mut bytes = vec![9];
    for number in [width, height] {
        bytes.extend(number.to_le_bytes());
    }
    for number in [1.0f32, 1.0f32] {
        bytes.extend(number.to_bits().to_le_bytes());
    }
    for number in [0i32, 0, 0, 0, keyboard] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend([0, 1, 0]);
    bytes.extend(0i32.to_le_bytes());
    bytes
}

fn typed_event(node: Id, run: u32, text: &str) -> Vec<u8> {
    let mut bytes = vec![5];
    bytes.extend(node.to_le_bytes());
    bytes.extend(run.to_le_bytes());
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text.as_bytes());
    bytes
}

fn submit_event(node: Id) -> Vec<u8> {
    let mut bytes = vec![6];
    bytes.extend(node.to_le_bytes());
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
        live.deliver(&mut said, &window_event(400, 800, 0)).unwrap();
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

    fn input_by_hint(&self, hint: &str) -> (Id, Input, [i32; 4]) {
        self.window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| match &node.content {
                Some(Content::Input(input)) if input.hint == hint => {
                    Some((id, input.clone(), node.place))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no input with hint {hint:?}"))
    }

    fn has_text(&self, want: &str) -> bool {
        self.window
            .screen
            .nodes
            .values()
            .any(|node| match &node.content {
                Some(Content::Text(paragraph)) => {
                    paragraph.pieces.iter().any(|piece| piece.text == want)
                }
                _ => false,
            })
    }
}

#[test]
fn multiline_input_grows_up_to_lines_caps_shrinks_and_ignores_enter_submit() {
    let app = r#"
screen Home() {
  state note = ""
  state secret_note = ""
  state submitted = 0

  column(pad: 8, gap: 8) {
    text("Submits: {submitted}")
    text("Chars: {note.len}")
    input(note, hint: "Notes", lines: 5, submit: () => { submitted += 1 }) { next => note = next }
    input(secret_note, hint: "Pin", secret: true, lines: 5) { next => secret_note = next }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::open(app);
    let (id, input, place1) = phone.input_by_hint("Notes");
    assert_eq!(input.lines, 5);
    assert_eq!(input.enter, Enter::Auto);
    let line_height = place1[3];
    assert!(line_height > 0);

    // 2 lines -> doubles height (and renderer isn't redundantly echoed the unchanged value).
    phone
        .live
        .deliver(&mut phone.said, &typed_event(id, 1, "one\ntwo"))
        .unwrap();
    phone.draw();
    let (_, _, place2) = phone.input_by_hint("Notes");
    assert!(phone.has_text("Chars: 7"));
    assert_eq!(place2[3], line_height * 2);

    // 5 lines -> grows to 5x.
    phone
        .live
        .deliver(
            &mut phone.said,
            &typed_event(id, 2, "one\ntwo\nthree\nfour\nfive"),
        )
        .unwrap();
    phone.draw();
    let (_, _, place5) = phone.input_by_hint("Notes");
    assert_eq!(place5[3], line_height * 5);

    // 7 lines -> stays capped at 5 lines.
    phone
        .live
        .deliver(&mut phone.said, &typed_event(id, 3, "1\n2\n3\n4\n5\n6\n7"))
        .unwrap();
    phone.draw();
    let (_, _, place7) = phone.input_by_hint("Notes");
    assert_eq!(place7[3], line_height * 5);

    // Deleting back to 2 lines shrinks height back to 2x.
    phone
        .live
        .deliver(&mut phone.said, &typed_event(id, 4, "a\nb"))
        .unwrap();
    phone.draw();
    let (_, _, place_back) = phone.input_by_hint("Notes");
    assert_eq!(place_back[3], line_height * 2);

    // A stray submit event on a multiline input does not fire submit.
    phone
        .live
        .deliver(&mut phone.said, &submit_event(id))
        .unwrap();
    phone.draw();
    assert!(phone.has_text("Submits: 0"));

    // Secret field stays 1 line tall even with lines: 5 and newlines.
    let (secret_id, _, secret_place1) = phone.input_by_hint("Pin");
    phone
        .live
        .deliver(&mut phone.said, &typed_event(secret_id, 1, "a\nb\nc"))
        .unwrap();
    phone.draw();
    let (_, _, secret_place2) = phone.input_by_hint("Pin");
    assert_eq!(secret_place2[3], secret_place1[3]);
}
