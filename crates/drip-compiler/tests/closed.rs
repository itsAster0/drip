//! What an effect opens for a block is closed once, however the block ends.

use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::{GAVE, Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 1_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

const CAMERA: &str = r#"
type Session { }
effect Camera {
  open<T>(light: bool, run: (Session) -> T!) -> T!
  photo(from: Session) -> text!
}
state shown = "nothing"
fn see() -> text { shown }
"#;

/// The app of a test and all that it told the phone, one line for each. Calls are counted from 1.
struct App {
    live: Live<Vm>,
    said: Said,
    calls: Vec<u64>,
    see: String,
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

impl App {
    /// Starts `main` of this script.
    fn new(main: &str) -> App {
        let text = format!("{CAMERA}{main}");
        let checked = check(&[Source {
            name: "main",
            text: &text,
            plugin: false,
        }]);
        let shown = checked.errors.iter();
        let shown: String = shown.map(|it| it.show("main", &text)).collect();
        let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
        let named = |name| app.decls.iter().position(|it| it.name == name).unwrap();
        let wanted = [named("main"), named("see")];
        let built = build_to_run(&app, &wanted).unwrap_or_else(|all| panic!("{all:?}"));
        for run in &built.runs {
            assert!(run.func.is_ok(), "{:?}", run.func);
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        App {
            live,
            said,
            calls: vec![],
            see: built.runs[1].start.clone(),
        }
    }

    /// What it told since the last time.
    fn said(&mut self) -> Vec<String> {
        let mut lines = vec![];
        for out in std::mem::take(&mut self.said.0) {
            match out {
                Out::Start {
                    call,
                    effect,
                    inputs,
                } if self.live.vm.text(effect) != GAVE => {
                    self.calls.push(call);
                    let inputs = inputs.iter().map(|it| match it {
                        // A handle is the number of the call that opened it.
                        Value::Int(it) if self.calls.contains(&(*it as u64)) => {
                            format!("of {}", self.number(*it as u64))
                        }
                        other => format!("{other:?}"),
                    });
                    let inputs: Vec<String> = inputs.collect();
                    let (at, name) = (self.calls.len(), self.live.vm.text(effect));
                    let name = name.strip_prefix("main.Camera.").unwrap_or(name);
                    lines.push(format!("{at} {name} {}", inputs.join(" ")));
                }
                Out::Cancel { call } => lines.push(format!("{} is over", self.number(call))),
                Out::Dropped { call } => lines.push(format!("{} is late", self.number(call))),
                _ => {}
            }
        }
        lines
    }

    fn number(&self, call: u64) -> usize {
        1 + self.calls.iter().position(|it| *it == call).unwrap()
    }

    fn answer(&mut self, at: usize, value: Option<&str>) -> Vec<String> {
        let mut results = vec![
            Value::Bool(false),
            Value::Int(0),
            Value::Nil,
            Value::Text(String::new()),
        ];
        results.extend(value.map(|it| Value::Text(it.into())));
        self.live
            .answer(&mut self.said, self.calls[at - 1], results);
        self.said()
    }

    /// `Camera.open` gives only whether it worked. Its handle comes from the engine.
    fn opens(&mut self, at: usize) -> Vec<String> {
        self.answer(at, None)
    }

    fn fails(&mut self, at: usize, photo: bool) -> Vec<String> {
        let mut results = vec![Value::Bool(true), Value::Int(0), Value::Nil];
        results.push(Value::Text(String::new()));
        results.extend(photo.then(|| Value::Text(String::new())));
        self.live
            .answer(&mut self.said, self.calls[at - 1], results);
        self.said()
    }

    fn see(&mut self) -> String {
        let start = self.live.vm.name(&self.see);
        self.live.event(&mut self.said, APP, start, vec![]);
        for out in std::mem::take(&mut self.said.0) {
            if let Out::Start { effect, inputs, .. } = out
                && self.live.vm.text(effect) == GAVE
                && let [Value::Text(text)] = &*inputs
            {
                return text.clone();
            }
        }
        panic!("it gives a text");
    }
}

/// Opens the camera, and takes one photo with it.
const PHOTO: &str = r#"
fn main() {
  let photo = Camera.open(true) { camera =>
    let one = Camera.photo(camera) else fail
    return "photo {one}"
  } else err {
    shown = "failed: {err.message}"
    return
  }
  shown = photo
}
"#;

#[test]
fn it_is_closed_when_the_block_is_over() {
    let mut app = App::new(PHOTO);
    assert_eq!(app.said(), ["1 open {} Bool(true)"]);
    assert_eq!(app.opens(1), ["2 photo of 1"]);
    assert_eq!(app.answer(2, Some("a")), ["1 is over"]);
    assert_eq!(app.see(), "photo a");
}

#[test]
fn a_failure_in_the_block_closes_it_too() {
    let mut app = App::new(PHOTO);
    app.said();
    assert_eq!(app.opens(1), ["2 photo of 1"]);
    assert_eq!(app.fails(2, true), ["1 is over"]);
    assert_eq!(app.see(), "failed: There is no connection");
}

#[test]
fn what_did_not_open_is_not_closed() {
    let mut app = App::new(PHOTO);
    app.said();
    assert!(app.fails(1, false).is_empty());
    assert_eq!(app.see(), "failed: There is no connection");
}

#[test]
fn leaving_the_block_early_closes_it() {
    let mut app = App::new(
        r#"
fn main() {
  let photo = Camera.open(false) { camera =>
    let one = Camera.photo(camera) else { return "none" }
    return one
  } else { return }
  shown = photo
  shown = Camera.open(true) { camera => Camera.photo(camera) } else { return }
}
"#,
    );
    app.said();
    app.opens(1);
    // It's closed before the next one is opened, because many phones have only one.
    assert_eq!(app.fails(2, true), ["1 is over", "3 open {} Bool(true)"]);
    assert_eq!(app.see(), "none");
}

#[test]
fn leaving_the_app_or_the_account_closes_it() {
    let text = r#"
scope Account(key id: text) {
  on App.active { }
}
fn main() {
  let account = Account.open("ada")
  let a, b = together(leaves(), account.takes()) else { return }
}
fn leaves() -> nil! { wait(1s)  Account.close() }
fn takes() -> nil! in Account {
  Camera.open(true) { camera =>
    Camera.photo(camera) else fail
    shown = "never"
    return
  } else fail
}
"#;
    // While the block runs.
    let mut app = App::new(text);
    assert_eq!(app.said().len(), 2);
    app.opens(2);
    app.live.answer(&mut app.said, app.calls[0], vec![]);
    assert_eq!(app.said(), ["3 is over", "2 is over"]);
    // While it opens. The phone closes what comes too late, because nobody waits for that call any more.
    let mut app = App::new(text);
    app.said();
    app.live.answer(&mut app.said, app.calls[0], vec![]);
    assert_eq!(app.said(), ["2 is over"]);
    assert_eq!(app.opens(2), ["2 is late"]);
    assert_eq!(app.see(), "nothing");
}

#[test]
fn a_bug_closes_all_of_them_the_last_one_first() {
    let mut app = App::new(
        r#"
fn main() {
  Camera.open(true) { one =>
    Camera.open(true) { two =>
      Camera.photo(two) else fail
      Camera.photo(one) else fail
      let none: [int] = []
      shown = "{none[3]}"
      return
    } else fail
    return
  } else { return }
}
"#,
    );
    app.said();
    assert_eq!(app.opens(1), ["2 open {} Bool(true)"]);
    assert_eq!(app.opens(2), ["3 photo of 2"]);
    assert_eq!(app.answer(3, Some("a")), ["4 photo of 1"]);
    assert_eq!(app.answer(4, Some("a")), ["2 is over", "1 is over"]);
}

#[test]
fn a_test_says_whether_it_opens() {
    let text = format!(
        "{CAMERA}{PHOTO}{}",
        r#"
test "a photo" {
  answer(Camera.open, nil)
  answer(Camera.photo, "sky")
  main()
  check(shown == "photo sky")
  check(calls(Camera.open) == 1)
}
test "no camera" {
  answer(Camera.open, fail("no"))
  main()
  check(shown == "failed: no")
}
"#
    );
    let checked = check(&[Source {
        name: "main",
        text: &text,
        plugin: false,
    }]);
    let shown: String = checked
        .errors
        .iter()
        .map(|it| it.show("main", &text))
        .collect();
    assert!(shown.is_empty(), "{shown}");
}
