//! Compiler and engine tests for `slip(height, first: true)`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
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
}

#[test]
fn slip_first_sets_flag_and_default_leaves_it_false() {
    let first_phone = Phone::new(
        r#"
screen Home() {
  let away = slip(74, first: true)
  stack(height: .fill) {
    scroll(height: .fill) {
      column {
        box(width: .fill, height: 1000) { text("Body") }
      }
    }
    box(width: .fill, height: 74, move_y: away.follow([0: 0, 74: -74])) { text("Bar") }
  }
}

fn main() { go(Home()) }
"#,
    );
    let node = first_phone
        .window
        .screen
        .nodes
        .values()
        .find(|node| node.slip == 74.0)
        .unwrap();
    assert!(node.slip_first);

    let default_phone = Phone::new(
        r#"
screen Home() {
  let away = slip(74)
  stack(height: .fill) {
    scroll(height: .fill) {
      column {
        box(width: .fill, height: 1000) { text("Body") }
      }
    }
    box(width: .fill, height: 74, move_y: away.follow([0: 0, 74: -74])) { text("Bar") }
  }
}

fn main() { go(Home()) }
"#,
    );
    let node = default_phone
        .window
        .screen
        .nodes
        .values()
        .find(|node| node.slip == 74.0)
        .unwrap();
    assert!(!node.slip_first);
}

#[test]
fn has_slip_first_guard_compiles() {
    let sources = [Source {
        name: "main",
        text: r#"
screen Home() {
  let away = if has slip.first { slip(74, first: true) } else { slip(74) }
  stack(height: .fill) {
    scroll(height: .fill) { text("Body") }
    box(move_y: away.y) { text("Bar") }
  }
}
fn main() { go(Home()) }
"#,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
}
