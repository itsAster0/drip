//! Tests for `input` `selection:` and `select:` (`Selection`, change 35 `select`, event 21 `selected`, clamping, stale runs, `secret` safety).

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Event, Id, Input, Screen, Tree};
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

fn typed_event(node: Id, run: u32, text: &str) -> Vec<u8> {
    let mut bytes = vec![5];
    bytes.extend(node.to_le_bytes());
    bytes.extend(run.to_le_bytes());
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text.as_bytes());
    bytes
}

fn selected_event(node: Id, run: u32, from: i32, to: i32) -> Vec<u8> {
    let mut bytes = vec![21];
    bytes.extend(node.to_le_bytes());
    bytes.extend(run.to_le_bytes());
    bytes.extend(from.to_le_bytes());
    bytes.extend(to.to_le_bytes());
    bytes
}

fn tap_event(node: Id) -> Vec<u8> {
    let mut bytes = vec![1];
    bytes.extend(node.to_le_bytes());
    bytes.extend(10.0f32.to_bits().to_le_bytes());
    bytes.extend(10.0f32.to_bits().to_le_bytes());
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

    fn input_by_hint(&self, hint: &str) -> (Id, Input, Option<(u32, i32, i32)>) {
        self.window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| match &node.content {
                Some(Content::Input(input)) if input.hint == hint => {
                    Some((id, input.clone(), node.selection))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no input with hint {hint:?}"))
    }

    fn button_by_label(&self, label: &str) -> Id {
        self.window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| (node.says.label == label).then_some(id))
            .unwrap_or_else(|| panic!("no button {label:?}"))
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
fn selection_clamps_tracks_runs_handles_emoji_and_protects_secret() {
    let app = r#"
screen Home() {
  state value = "a😀é👨‍👩‍👧z"
  state at = Selection { from: -3, to: 999 }
  state pin = "1234"
  state pin_sel = -1
  state plain = "hi"

  column(pad: 8, gap: 8) {
    text("Len: {value.len}")
    text("Sel: {at.from}..{at.to}")
    text("PinSel: {pin_sel}")
    if has input.selection {
      input(
        value,
        hint: "Main",
        selection: at,
        select: new => { at = new }
      ) { next => value = next }
      input(
        pin,
        hint: "Secret",
        secret: true,
        selection: Selection { from: 1, to: 2 },
        select: new => { pin_sel = new.from }
      ) { next => pin = next }
    }
    input(plain, hint: "Plain") { next => plain = next }
    button("Move") { at = Selection { from: 2, to: 4 } }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::open(app);

    // "a😀e\u{0301}👨‍👩‍👧z" = a (1) + 😀 (1) + e (1) + combining acute (1) + 👨 (1) + ZWJ (1) + 👩 (1) + ZWJ (1) + 👧 (1) + z (1) = 10 code points.
    assert!(phone.has_text("Len: 10"));

    // Main input has HEARS_SELECT bit and clamped selection (0..10) on run 0.
    let (main_id, main_field, main_selection) = phone.input_by_hint("Main");
    assert_ne!(main_field.bits & Input::HEARS_SELECT, 0);
    assert_eq!(main_selection, Some((0, 0, 10)));

    // Plain input without `select:` does NOT set HEARS_SELECT and emits no change 35.
    let (_, plain_field, plain_selection) = phone.input_by_hint("Plain");
    assert_eq!(plain_field.bits & Input::HEARS_SELECT, 0);
    assert_eq!(plain_selection, None);

    // Secret input NEVER sets HEARS_SELECT and NEVER emits change 35.
    let (secret_id, secret_field, secret_selection) = phone.input_by_hint("Secret");
    assert_eq!(secret_field.bits & Input::HEARS_SELECT, 0);
    assert_eq!(secret_selection, None);

    // Incoming selected event on secret field is ignored.
    phone
        .live
        .deliver(&mut phone.said, &selected_event(secret_id, 0, 1, 2))
        .unwrap();
    phone.draw();
    assert!(phone.has_text("PinSel: -1"));

    // Incoming selected event on main input updates script state and does not echo SELECT back.
    phone
        .live
        .deliver(&mut phone.said, &selected_event(main_id, 0, 2, 5))
        .unwrap();
    let bytes = phone.draw();
    assert!(phone.has_text("Sel: 2..5"));
    assert!(
        !bytes.contains(&35) || phone.input_by_hint("Main").2 == Some((0, 0, 10)),
        "accepted selection should not echo SELECT back"
    );

    // User types -> run advances to 1.
    phone
        .live
        .deliver(&mut phone.said, &typed_event(main_id, 1, "hello"))
        .unwrap();
    phone.draw();

    // Stale selected event (run 0 < current run 1) is dropped.
    phone
        .live
        .deliver(&mut phone.said, &selected_event(main_id, 0, 1, 1))
        .unwrap();
    phone.draw();
    assert!(phone.has_text("Sel: 2..5"));

    // Current-run selected event (run 1) is accepted and clamped to "hello".len == 5.
    phone
        .live
        .deliver(&mut phone.said, &selected_event(main_id, 1, 3, 99))
        .unwrap();
    phone.draw();
    assert!(phone.has_text("Sel: 3..5"));

    // Programmatic button updates `at` -> emits change 35 with run 1.
    let button = phone.button_by_label("Move");
    phone
        .live
        .deliver(&mut phone.said, &tap_event(button))
        .unwrap();
    phone.draw();
    assert_eq!(phone.input_by_hint("Main").2, Some((1, 2, 4)));
}

#[test]
fn select_wire_rejects_damaged_bytes_on_both_directions() {
    // Event 21: negative from/to or truncated bytes must fail cleanly.
    let mut bad_from = vec![21];
    bad_from.extend(1u32.to_le_bytes());
    bad_from.extend(0u32.to_le_bytes());
    bad_from.extend((-1i32).to_le_bytes());
    bad_from.extend(0i32.to_le_bytes());
    assert!(Event::read(&bad_from).is_err());

    assert!(Event::read(&[21, 1, 0, 0, 0]).is_err());

    // Change 35: non-input node, negative index, or truncated bytes must fail in Screen::apply.
    let mut tree = Tree::new();
    let box_id = tree.add(drip_engine::layout::Kind::Box);
    tree.insert(drip_engine::layout::WINDOW, 0, box_id).unwrap();
    tree.set_window(400, 800, 1.0, false);
    let init = tree.present(&mut Letters).unwrap();
    let mut screen = Screen::new();
    screen.apply(&init).unwrap();

    // Change 35 targeting a box (part 1, not input part 5) -> refused.
    let mut wrong_part = vec![1, 35];
    wrong_part.extend(box_id.to_le_bytes());
    wrong_part.extend(0u32.to_le_bytes());
    wrong_part.extend(0i32.to_le_bytes());
    wrong_part.extend(0i32.to_le_bytes());
    assert!(screen.apply(&wrong_part).is_err());
}
