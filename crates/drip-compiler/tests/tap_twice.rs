//! Compiler and engine tests for `tap_twice`.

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

    fn tap_twice(&mut self, node: u32, at: [f32; 2]) {
        let mut bytes = vec![23u8];
        bytes.extend(node.to_le_bytes());
        for value in at {
            bytes.extend(value.to_le_bytes());
        }
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.draw();
    }

    fn offer(&mut self, node: u32, which: u8) {
        let mut bytes = vec![13u8];
        bytes.extend(node.to_le_bytes());
        bytes.push(which);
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
fn tap_twice_runs_with_spot_and_exposes_screen_reader_action() {
    let mut phone = Phone::new(
        r#"
state words = ""

screen Home() {
  column {
    text(words)
    box(width: 200, height: 80) {
      tap { words = "{words}S" }
      tap_twice(about: "Zoom photo") { spot => words = "{words}D({round(spot.x)},{round(spot.y)})" }
      text("Photo")
    }
    box(width: 120, height: 60) {
      tap_twice { spot => words = "{words}A({round(spot.x)},{round(spot.y)})" }
      text("Default")
    }
  }
}

fn main() { go(Home()) }
"#,
    );
    let photo = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears == (hears::TAP | hears::TAP_TWICE))
        .map(|(&id, _)| id)
        .unwrap();
    let default_box = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears == hears::TAP_TWICE)
        .map(|(&id, _)| id)
        .unwrap();

    assert_eq!(phone.window.screen.nodes[&photo].offers, vec!["Zoom photo"]);
    assert_eq!(
        phone.window.screen.nodes[&default_box].offers,
        vec!["Double tap"]
    );

    phone.tap_twice(photo, [42.0, 18.0]);
    assert!(phone.has("D(42,18)"), "{}", phone.window.screen);

    // A screen reader invokes it through its action, tapping the middle.
    phone.offer(default_box, 0);
    assert!(phone.has("D(42,18)A(60,30)"), "{}", phone.window.screen);
}

#[test]
fn tap_twice_mirrors_spot_in_right_to_left() {
    let mut phone = Phone::new(
        r#"
state words = ""

screen Home() {
  box(width: 200, height: 80) {
    tap_twice { spot => words = "{round(spot.x)},{round(spot.y)}" }
    text(words)
  }
}

fn main() { go(Home()) }
"#,
    );
    let mut window = Window::begins();
    window[39] = 1;
    phone.live.deliver(&mut phone.said, &window).unwrap();
    phone.draw();

    let target = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears == hears::TAP_TWICE)
        .map(|(&id, _)| id)
        .unwrap();

    phone.tap_twice(target, [30.0, 20.0]);
    assert!(phone.has("170,20"), "{}", phone.window.screen);
}

#[test]
fn has_tap_twice_guard_compiles() {
    let sources = [Source {
        name: "main",
        text: r#"
state count = 0
screen Home() {
  box(width: 100, height: 50) {
    if has tap_twice {
      tap_twice { _ => count += 1 }
    }
    text("{count}")
  }
}
fn main() { go(Home()) }
"#,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
}
