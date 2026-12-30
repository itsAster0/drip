//! Compiler and engine tests for `drag(..., rest: [0, .Part(0.5), .Part(1)])`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::hears;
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

impl Phone {
    fn new(text: &str) -> Phone {
        let sources = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let checked = check(&sources);
        let app = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let main = app.decls.iter().position(|d| d.name == "main").unwrap();
        let built = build_to_run(&app, &[main]).unwrap();
        assert!(built.runs[0].func.is_ok(), "{:?}", built.runs[0].func);
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &Window::begins()).unwrap();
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

    fn resize(&mut self, width: i32, height: i32) {
        let mut bytes = Window::begins();
        bytes[1..5].copy_from_slice(&width.to_le_bytes());
        bytes[5..9].copy_from_slice(&height.to_le_bytes());
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.draw();
    }

    fn rests(&mut self, node: u32, place: u16) {
        let mut bytes = vec![11u8];
        bytes.extend(node.to_le_bytes());
        bytes.extend(place.to_le_bytes());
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

#[test]
fn drag_rest_parts_turn_into_pixels_and_update_on_resize() {
    let mut phone = Phone::new(
        r#"
state ended = -1.0

behavior Slide() {
  let finger = drag(.Across, rest: [0, .Part(0.5), .Part(1)])
  look { move_x: finger.x }
  on finger.end { place => ended = place }
}

screen Home() {
  column(width: .fill) {
    text("end={round(ended)}")
    box(width: .fill, height: 80) {
      Slide()
      text("Card")
    }
  }
}

fn main() { go(Home()) }
"#,
    );
    let card = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears & hears::DRAG_ACROSS != 0)
        .map(|(&id, _)| id)
        .unwrap();

    // Window::begins is 400 units wide at scale 1.0 -> [0, 200, 400].
    assert_eq!(
        phone.window.screen.nodes[&card].rest,
        Some((vec![0.0, 200.0, 400.0], 0))
    );

    // Rest at place 1 (.Part(0.5)) gives 200 units to on drag.end.
    phone.rests(card, 1);
    assert!(phone.has("end=200"), "{}", phone.window.screen);

    // Resize window to 600 wide -> rest places update to [0, 300, 600] and stay at index 1.
    phone.resize(600, 800);
    assert_eq!(
        phone.window.screen.nodes[&card].rest,
        Some((vec![0.0, 300.0, 600.0], 1))
    );
    phone.rests(card, 2);
    assert!(phone.has("end=600"), "{}", phone.window.screen);
}

#[test]
fn drag_rest_parts_pick_initial_place_and_mirror_in_right_to_left() {
    let mut phone = Phone::new(
        r#"
behavior Drawer() {
  let finger = drag(.Across, rest: [0, .Part(0.5), .Part(1)], place: 200)
  look { move_x: finger.x }
}

screen Home() {
  box(width: 400, height: 80) {
    Drawer()
    text("Drawer")
  }
}

fn main() { go(Home()) }
"#,
    );
    let drawer = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears & hears::DRAG_ACROSS != 0)
        .map(|(&id, _)| id)
        .unwrap();
    // place: 200 matches .Part(0.5) (index 1) on the first frame.
    assert_eq!(
        phone.window.screen.nodes[&drawer].rest,
        Some((vec![0.0, 200.0, 400.0], 1))
    );

    let mut window = Window::begins();
    window[39] = 1;
    phone.live.deliver(&mut phone.said, &window).unwrap();
    phone.draw();
    // In RTL, places are mirrored and sorted ascending: [-400, -200, 0], index 1 is -200.
    assert_eq!(
        phone.window.screen.nodes[&drawer].rest,
        Some((vec![-400.0, -200.0, 0.0], 1))
    );
}

#[test]
fn has_drag_part_guard_compiles() {
    let sources = [Source {
        name: "main",
        text: r#"
behavior Sheet() {
  let finger = drag(.Down, rest: if has drag.part { [0, .Part(0.5), .Part(1)] } else { [0, 300] })
  look { move_y: finger.y }
  action("Close") { return }
}
screen Home() {
  box(width: 200, height: 300) {
    Sheet()
    text("Sheet")
  }
}
fn main() { go(Home()) }
"#,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
}
