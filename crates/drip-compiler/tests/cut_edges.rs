//! Compiler and engine tests for `cut_top` and `cut_bottom`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Along, Changes};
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
fn cut_top_and_cut_bottom_set_static_look_and_scroll_follows() {
    let phone = Phone::new(
        r#"
screen Home() {
  let scrolled = scrolled()
  stack(height: .fill) {
    scroll(scroll: scrolled, height: .fill) {
      column {
        box(width: .fill, height: 1000) { text("Body") }
      }
    }
    box(width: .fill, height: 120, cut_top: 10, cut_bottom: scrolled.follow([0: 0, 80: 60])) {
      text("Header")
    }
  }
}

fn main() { go(Home()) }
"#,
    );
    let scroll = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.part == 6)
        .map(|(&id, _)| id)
        .unwrap();
    let header = phone
        .window
        .screen
        .nodes
        .values()
        .find(|node| node.look.cut_top == 10.0)
        .unwrap();
    assert_eq!(header.look.cut_bottom, 0.0);
    assert_eq!(header.follows.len(), 1);
    assert_eq!(header.follows[0].what, Changes::CutBottom);
    assert_eq!(header.follows[0].along, Along::Scroll(scroll));
    assert_eq!(header.follows[0].points, vec![[0.0, 0.0], [80.0, 60.0]]);
}

#[test]
fn has_look_cut_top_and_cut_bottom_compile() {
    let sources = [Source {
        name: "main",
        text: r#"
screen Home() {
  if has look.cut_top && has look.cut_bottom {
    box(width: 100, height: 100, cut_top: 12, cut_bottom: 12) { text("Cut") }
  }
}
fn main() { go(Home()) }
"#,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
}
