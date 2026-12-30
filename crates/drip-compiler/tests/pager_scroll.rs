//! Compiler and engine tests for `pager(.., scroll: at)`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::Along;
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
fn pager_scroll_emits_pages_follow_with_hundred_as_one_page() {
    let phone = Phone::new(
        r#"
state at = 0

screen Home() {
  let turned = scrolled()
  column(width: .fill, height: .fill) {
    box(width: 40, height: 8, opacity: turned.follow([0: 1, 100: 0.5, 200: 0]), move_x: turned.follow([0: 0, 200: 100])) { }
    pager(["One", "Two", "Three"], at, next => { at = next }, scroll: turned, height: .fill) { item =>
      text(item)
    }
  }
}

fn main() { go(Home()) }
"#,
    );
    let pager = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.part == 6 && node.rest.is_some())
        .map(|(&id, _)| id)
        .unwrap();
    let follower = phone
        .window
        .screen
        .nodes
        .values()
        .find(|node| !node.follows.is_empty())
        .unwrap();
    assert_eq!(follower.follows.len(), 2);
    for follow in &follower.follows {
        assert_eq!(follow.along, Along::Pages(pager));
    }
    let opacity = follower
        .follows
        .iter()
        .find(|it| it.what == drip_engine::layout::Changes::Opacity)
        .unwrap();
    assert_eq!(opacity.points, vec![[0.0, 1.0], [1.0, 0.5], [2.0, 0.0]]);
    let across = follower
        .follows
        .iter()
        .find(|it| it.what == drip_engine::layout::Changes::Across)
        .unwrap();
    assert_eq!(across.points, vec![[0.0, 0.0], [2.0, 100.0]]);
}

#[test]
fn has_pager_scroll_guard_compiles() {
    let sources = [Source {
        name: "main",
        text: r#"
state at = 0
screen Home() {
  let turned = scrolled()
  if has pager.scroll {
    pager(["A", "B"], at, next => { at = next }, scroll: turned) { item => text(item) }
  }
}
fn main() { go(Home()) }
"#,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
}
