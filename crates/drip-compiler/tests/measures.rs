//! Compiler and engine tests for `measure(..)`: text size and lines with the look and width.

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
        for _ in 0..4 {
            while self.live.draw_still(&mut self.said, Some(&mut Letters)) {}
            let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
            self.window.apply(&bytes).unwrap();
            if !self.live.views.has_measures() {
                break;
            }
        }
    }

    fn has(&self, text: &str) -> bool {
        self.window.texts().iter().any(|(_, it)| it == text)
    }
}

#[test]
fn measure_gives_the_width_height_and_lines_of_a_text_with_its_look() {
    let phone = Phone::new(
        r#"
look text.big { font: font("Sans", 16) }

screen Home() {
  state info = "none"
  on open {
    let wide = measure("one two three four", .big, width: 1000)
    let narrow = measure("one two three four", .big, width: 100)
    info = "{wide.lines} {wide.width} {wide.height} {narrow.lines} {narrow.width} {narrow.height}"
  }
  text(info)
}
fn main() { go(Home()) }
"#,
    );
    assert!(phone.has("1 144 20 2 80 40"), "{:?}", phone.window.texts());
}

#[test]
fn measure_takes_look_fields_and_counts_no_limit_as_unbounded() {
    let phone = Phone::new(
        r#"
screen Home() {
  state info = "none"
  on open {
    let size = measure("hello", font: font("Sans", 20), lines: 1)
    info = "{size.lines} {size.width} {size.height}"
  }
  text(info)
}
fn main() { go(Home()) }
"#,
    );
    // At 20 units: each letter is 10 wide, and a line is 25 tall.
    assert!(phone.has("1 50 25"), "{:?}", phone.window.texts());
}
