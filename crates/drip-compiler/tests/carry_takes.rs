//! Tests for `carry` and `takes`: drag-and-drop text, privacy, long-press conflicts, disabled parts and length limits.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Event, MOST_DROPPED, hears};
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

fn compile(source: &str) -> Result<(drip_code::Checked, String), Vec<(String, String)>> {
    let checked = check(&[Source {
        name: "main",
        text: source,
        plugin: false,
    }]);
    if !checked.errors.is_empty() {
        return Err(checked
            .errors
            .into_iter()
            .map(|error| (error.code.to_string(), error.message))
            .collect());
    }
    let app = checked.app.expect("checked app");
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main")
        .unwrap();
    let built = build_to_run(&app, &[main]).expect("build");
    assert!(built.runs[0].func.is_ok(), "{:?}", built.runs[0].func);
    Ok((built.module, built.runs[0].start.clone()))
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
}

impl Phone {
    fn new(source: &str) -> Phone {
        let (module, start_name) = compile(source).expect("compiles");
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), module, None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &Window::begins()).unwrap();
        let start = live.vm.name(&start_name);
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

    fn drop_text(&mut self, node: u32, words: &str) {
        let bytes = dropped_bytes(node, words);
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

fn dropped_bytes(node: u32, words: &str) -> Vec<u8> {
    let mut bytes = vec![24];
    bytes.extend(node.to_le_bytes());
    bytes.extend((words.len() as u32).to_le_bytes());
    bytes.extend(words.as_bytes());
    bytes
}

#[test]
fn carry_sets_carries_and_takes_hears_dropped_text() {
    let source = r#"
state got = "none"

screen Home() {
  column {
    box {
      carry("hello world")
      text("source")
    }
    box {
      takes { words => got = words }
      text("got={got}")
    }
  }
}

fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(source);
    let carry_node = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.carries == "hello world")
        .map(|(&id, _)| id);
    assert!(carry_node.is_some(), "expected a box carrying text");

    let drop_node = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, node)| node.hears & hears::TAKES != 0)
        .map(|(&id, _)| id)
        .expect("expected a box hearing takes");

    phone.drop_text(drop_node, "dropped note");
    assert!(
        phone.has("got=dropped note"),
        "expected dropped text to update state:\n{}",
        phone.window.screen
    );
}

#[test]
fn carry_rejects_private_text() {
    let source = r#"
screen Home() {
  let secret: private text = "token"
  box {
    carry(secret)
    text("card")
  }
}

fn main() { go(Home()) }
"#;
    let errors = compile(source).expect_err("private text in carry must fail");
    assert!(
        errors
            .iter()
            .any(|(_, message)| message.contains("private")),
        "expected private error, got: {errors:?}"
    );
}

#[test]
fn carry_conflicts_with_hold_and_action() {
    let with_hold = r#"
screen Home() {
  box {
    carry("note")
    hold { return }
    text("card")
  }
}

fn main() { go(Home()) }
"#;
    let errors = compile(with_hold).expect_err("carry + hold must fail");
    assert!(
        errors.iter().any(|(code, _)| code == "E072"),
        "expected E072 for carry + hold, got: {errors:?}"
    );

    let with_action = r#"
screen Home() {
  box {
    carry("note")
    action("Copy") { return }
    text("card")
  }
}

fn main() { go(Home()) }
"#;
    let errors = compile(with_action).expect_err("carry + action must fail");
    assert!(
        errors.iter().any(|(code, _)| code == "E072"),
        "expected E072 for carry + action, got: {errors:?}"
    );
}

#[test]
fn disabled_carry_and_takes_hear_nothing() {
    let source = r#"
state got = "none"

screen Home() {
  column {
    box {
      says(.Button, "Source", disabled: true)
      carry("secret-free")
      text("source")
    }
    box {
      says(.Button, "Target", disabled: true)
      takes { words => got = words }
      text("got={got}")
    }
  }
}

fn main() { go(Home()) }
"#;
    let phone = Phone::new(source);
    assert!(
        phone
            .window
            .screen
            .nodes
            .values()
            .all(|node| node.carries.is_empty()),
        "disabled box must not carry text"
    );
    assert!(
        phone
            .window
            .screen
            .nodes
            .values()
            .all(|node| node.hears & hears::TAKES == 0),
        "disabled box must not hear takes"
    );
}

#[test]
fn dropped_text_empty_or_over_limit_is_rejected() {
    let empty = Event::read(&dropped_bytes(1, "")).expect_err("must reject empty drop");
    assert_eq!(empty.what, "dropped text is empty");

    let ok = "a".repeat(MOST_DROPPED);
    assert!(matches!(
        Event::read(&dropped_bytes(1, &ok)),
        Ok(Event::Dropped { node: 1, .. })
    ));

    let too_long = "a".repeat(MOST_DROPPED + 1);
    let mistake = Event::read(&dropped_bytes(1, &too_long)).expect_err("must reject long drop");
    assert_eq!(mistake.what, "dropped text is too long");
}

#[test]
fn has_carry_and_has_takes_compile() {
    let source = r#"
screen Home() {
  column {
    if has carry {
      box {
        carry("hi")
        text("carry")
      }
    }
    if has takes {
      box {
        takes { _ => return }
        text("takes")
      }
    }
  }
}

fn main() { go(Home()) }
"#;
    compile(source).expect("has carry and has takes should compile");
}

#[test]
fn carry_with_private_text_in_marked_capture_part() {
    let private_carry = r#"
state secret: private text = "token"

screen Home() {
  column {
    box(mark: "card") {
      carry(secret)
      text("card")
    }
    button("Snap") {
      let shot = capture("card") else { return }
      log(shot.words)
    }
  }
}

fn main() { go(Home()) }
"#;
    let errors = compile(private_carry).expect_err("carry(secret) in capture app must fail");
    assert!(
        errors.iter().any(|(code, _)| code == "E090"),
        "expected E090, got: {errors:?}"
    );

    let sibling_private = r#"
state secret: private text = "token"
state status = "ready"

screen Home() {
  column {
    box(mark: "card", width: 120, height: 60) {
      carry("public note")
      text(secret)
    }
    button("Snap") {
      let shot = capture("card") else err {
        status = "err:{err.message}"
        return
      }
      status = "ok:{shot.words}"
    }
    text(status)
  }
}

fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(sibling_private);
    let snap = phone
        .window
        .press("Snap", "", |node| phone.live.views.parent(node))
        .expect("Snap button");
    phone.live.deliver(&mut phone.said, &snap).unwrap();
    phone.draw();
    phone.draw();
    assert!(
        phone.has("err:can't capture something that is private"),
        "capture of marked part with carry and private text must be refused:\n{}",
        phone.window.screen
    );
}
