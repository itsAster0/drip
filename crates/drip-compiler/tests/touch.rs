//! Compiler and engine tests for `touch(down:, up:)`.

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

    fn touch(&mut self, node: u32, down: bool, at: [f32; 2]) {
        let mut bytes = vec![22u8];
        bytes.extend(node.to_le_bytes());
        bytes.push(u8::from(down));
        for n in at {
            bytes.extend(n.to_le_bytes());
        }
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.draw();
    }

    fn has(&self, what: &str) -> bool {
        self.window
            .screen
            .to_string()
            .contains(&format!(" {what:?} size"))
    }

    fn press(&mut self, what: &str) {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, "", parent).expect(what);
        self.live.deliver(&mut self.said, &tap).unwrap();
        self.draw();
    }
}

#[test]
fn touch_fires_down_and_up_once_and_respects_disabled_and_leave() {
    let mut phone = Phone::new(
        r#"
state log = ""
state shown = true
state off = false

screen Home() {
  column {
    text(log)
    if shown {
      box(width: 200, height: 80) {
        says(.Button, disabled: off)
        touch(
          down: spot => { log = "{log}d({round(spot.x)},{round(spot.y)})" }
          up: spot => { log = "{log}u({round(spot.x)},{round(spot.y)})" }
        )
        tap { log = "{log}T" }
        text("Target")
      }
    }
    button("Hide") { shown = false }
    button("Off") { off = !off }
  }
}

fn main() { go(Home()) }
"#,
    );
    let target = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.hears == (hears::TAP | hears::TOUCH))
        .map(|(&id, _)| id)
        .unwrap();

    // Normal down then up, plus duplicate up ignored.
    phone.touch(target, true, [30.0, 20.0]);
    assert!(phone.has("d(30,20)"), "{}", phone.window.screen);
    phone.touch(target, false, [35.0, 25.0]);
    phone.touch(target, false, [35.0, 25.0]);
    assert!(phone.has("d(30,20)u(35,25)"), "{}", phone.window.screen);

    // Tap still works alongside touch.
    phone.press("Target");
    assert!(phone.has("d(30,20)u(35,25)T"), "{}", phone.window.screen);

    // When disabled while down, up fires once and disabled part hears nothing after.
    phone.touch(target, true, [10.0, 10.0]);
    phone.press("Off");
    assert!(
        phone.has("d(30,20)u(35,25)Td(10,10)u(10,10)"),
        "{}",
        phone.window.screen
    );
    phone.touch(target, true, [15.0, 15.0]);
    assert!(
        phone.has("d(30,20)u(35,25)Td(10,10)u(10,10)"),
        "{}",
        phone.window.screen
    );

    // Re-enable, press down, then hide the part: up fires once when the part leaves.
    phone.press("Off");
    let target = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.hears & hears::TOUCH != 0)
        .map(|(&id, _)| id)
        .unwrap();
    phone.touch(target, true, [50.0, 40.0]);
    phone.press("Hide");
    assert!(
        phone.has("d(30,20)u(35,25)Td(10,10)u(10,10)d(50,40)u(50,40)"),
        "{}",
        phone.window.screen
    );
}

#[test]
fn touch_fires_up_when_app_goes_away_and_mirrors_in_rtl() {
    let mut phone = Phone::new(
        r#"
state log = ""

screen Home() {
  column {
    text(log)
    box(width: 200, height: 80) {
      touch(
        down: spot => { log = "{log}d({round(spot.x)})" }
        up: spot => { log = "{log}u({round(spot.x)})" }
      )
      text("Pad")
    }
  }
}

fn main() { go(Home()) }
"#,
    );
    let mut mirrored = Window::begins();
    mirrored[39] = 1;
    phone.live.deliver(&mut phone.said, &mirrored).unwrap();
    phone.draw();
    let pad = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.hears == hears::TOUCH)
        .map(|(&id, _)| id)
        .unwrap();
    phone.touch(pad, true, [40.0, 10.0]);
    assert!(phone.has("d(160)"), "{}", phone.window.screen);
    phone.live.away(&mut phone.said, true);
    phone.draw();
    assert!(phone.has("d(160)u(160)"), "{}", phone.window.screen);
    // Going away again doesn't fire a second up.
    phone.live.away(&mut phone.said, true);
    phone.draw();
    assert!(phone.has("d(160)u(160)"), "{}", phone.window.screen);
}

#[test]
fn touch_has_guard_and_defaults() {
    let sources = [Source {
        name: "main",
        text: r#"
state n = 0
screen Home() {
  if has touch {
    box {
      touch(down: _ => { n += 1 })
      text("OnlyDown")
    }
    box {
      touch(up: _ => { n += 1 })
      text("OnlyUp")
    }
  }
}
fn main() { go(Home()) }
"#,
        plugin: false,
    }];
    let checked = check(&sources);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
}
