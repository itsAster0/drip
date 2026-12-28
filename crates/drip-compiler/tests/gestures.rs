//! What a finger can do beside a tap: a long press, the phone's back, and a scroll that changes its way or takes a bar along.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::hears;
use drip_engine::live::{End, Live, Out, Outside};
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
    stops: Vec<String>,
}

fn errors(text: &str) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let files = [("main", text)];
    let errors = check(&sources).errors;
    errors.iter().map(|it| it.show_in(&files)).collect()
}

impl Phone {
    fn new(text: &str) -> Phone {
        let sources = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let app = check(&sources)
            .app
            .unwrap_or_else(|| panic!("{}", errors(text)));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let stops = (0..).map_while(|at| built.stop(at)).map(str::to_owned);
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
            stops: stops.collect(),
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
    }

    fn send(&mut self, bytes: &[u8]) {
        self.live.deliver(&mut self.said, bytes).unwrap();
        self.draw();
    }

    fn press(&mut self, what: &str) {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, "", parent).expect(what);
        self.send(&tap);
    }

    fn press_long(&mut self, what: &str) {
        let parent = |node| self.live.views.parent(node);
        let press = self.window.press_long(what, "", parent).expect(what);
        self.send(&press);
    }

    /// Whether a text is there that is exactly this.
    fn has(&self, what: &str) -> bool {
        let screen = self.window.screen.to_string();
        screen.contains(&format!(" {what:?} size"))
    }

    fn bugs(&mut self) -> Vec<String> {
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        let count = self.said.0.drain(..).filter(bug).count();
        let last = self.live.vm.failure().map(|(_, it)| match it.bug {
            Bug::Stop(number) => self.stops[number as usize].clone(),
            bug => format!("{bug:?}"),
        });
        vec![last.unwrap_or_default(); count]
    }
}

const HOLDS: &str = r#"
state said = ""
state off = false
behavior Picks(what: text) { hold { said = "{said}{what}" } }
view Song(name: text) {
  box {
    says(.Button, disabled: off)
    text(name)
    tap { said = "{said}t" }
    hold { said = "{said}h" }
    Picks("b")
  }
}
screen Home() {
  text("said {said}")
  Song("Blue")
  box {
    text("Around")
    tap { said = "{said}T" }
    hold { said = "{said}H" }
    box {
      text("Taps")
      tap { said = "{said}i" }
    }
    box {
      text("Holds")
      hold { said = "{said}l" }
    }
    text("Neither")
  }
  box {
    text("Slow")
    hold {
      said = "{said}s"
      wait(1s)
    }
  }
  button("Off") { off = !off }
}
fn main() { go(Home()) }
"#;

#[test]
fn a_hold_runs_beside_a_tap() {
    let mut phone = Phone::new(HOLDS);
    phone.press("Blue");
    assert!(phone.has("said t"), "{}", phone.window.screen);
    // The behaviour hears it too, in the order in which they are written.
    phone.press_long("Blue");
    assert!(phone.has("said thb"), "{}", phone.window.screen);
    let mut nodes = phone.window.screen.nodes.values();
    let both = hears::TAP | hears::LONG;
    assert!(nodes.any(|it| it.hears == both));
    assert!(phone.bugs().is_empty());
}

#[test]
fn an_inner_part_with_its_own_goes_first() {
    let mut phone = Phone::new(HOLDS);
    phone.press_long("Neither");
    phone.press_long("Holds");
    assert!(phone.has("said Hl"), "{}", phone.window.screen);
    // The inner part takes only taps, and the finger is on it. So nothing hears a long press there.
    let parent = |node| phone.live.views.parent(node);
    assert!(phone.window.press_long("Taps", "", parent).is_none());
    // A part with only a `hold` leaves the tap to the one around it.
    phone.press("Holds");
    assert!(phone.has("said HlT"), "{}", phone.window.screen);
}

#[test]
fn a_hold_that_is_off_or_still_runs_takes_none() {
    let mut phone = Phone::new(HOLDS);
    phone.press_long("Slow");
    phone.press_long("Slow");
    assert!(phone.has("said s"), "{}", phone.window.screen);
    phone.press("Off");
    let parent = |node| phone.live.views.parent(node);
    assert!(phone.window.press_long("Blue", "", parent).is_none());
    phone.press("Off");
    phone.press_long("Blue");
    assert!(phone.has("said shb"), "{}", phone.window.screen);
}

#[test]
fn hold_and_action_on_one_part_do_not_build() {
    let both = |inside: &str| {
        errors(&format!(
            "behavior Held() {{ hold {{ toast(\"b\") }} }}\nscreen Home() {{\n  box {{\n    text(\"Milk\")\n    {inside}\n  }}\n}}\nfn main() {{ go(Home()) }}\n"
        ))
    };
    let action = "action(\"Remove\") { toast(\"a\") }";
    for hold in ["hold { toast(\"h\") }", "Held()"] {
        let said = both(&format!("{hold}\n    {action}"));
        assert!(
            said.contains("E072") && said.contains("same long press"),
            "{said}"
        );
    }
    // Each on a part of its own is fine.
    let said = both(&format!(
        "{action}\n    box {{ text(\"x\")  hold {{ toast(\"h\") }} }}"
    ));
    assert_eq!(said, "");
}
