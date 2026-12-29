//! What the user has to allow: the question comes by itself before the call, and an app can say why it asks.

use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::typed::{App as Typed, DeclKind};
use drip_compiler::{Source, build_for, check};
use drip_engine::live::{Live, Out, Outside};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 1_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

const CAMERA: &str = "
pub type Session { }
pub effect Camera { scan() -> text!  open<T>(run: (Session) -> T!) -> T!  light() -> text! }
answer Camera
";

/// Says why with an effect, where an app would open a screen.
const WHY: &str = "
effect Screen { open(name: text, blocked: bool) -> bool }
answer Reason { explain(want: Want) -> bool { Screen.open(want.name, want.blocked) } }
";

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct App {
    live: Live<Vm>,
    said: Said,
    calls: Vec<u64>,
    /// Whether anybody sees the app.
    screen: bool,
}

fn typed(main: &str, plugins: &[(&str, &str)]) -> Typed {
    let own = [("main", main, false)].into_iter();
    let plugins = plugins.iter().map(|&(name, text)| (name, text, true));
    let sources: Vec<Source> = own
        .chain(plugins)
        .map(|(name, text, plugin)| Source { name, text, plugin })
        .collect();
    let checked = check(&sources);
    checked
        .app
        .unwrap_or_else(|| panic!("{:?}", checked.errors))
}

/// With what the phone asks the user about.
fn asking(main: &str, plugins: &[(&str, &str)]) -> Typed {
    let mut app = typed(main, plugins);
    let camera = app.decls.iter().position(|it| it.name == "Camera").unwrap();
    app.asks_user = [
        ((camera, 0), "CAMERA".into()),
        ((camera, 1), "CAMERA MIC".into()),
    ]
    .into();
    app
}

fn main_of(app: &Typed) -> usize {
    let is_main = |kind: &DeclKind| matches!(kind, DeclKind::Fn(_));
    let mut decls = app.decls.iter();
    decls
        .position(|it| it.name == "main" && is_main(&it.kind))
        .unwrap()
}

impl App {
    /// `can_ask` says whether the app build knows of permissions.
    fn new(main: &str, plugins: &[(&str, &str)], can_ask: bool) -> App {
        let app = asking(main, plugins);
        let permission = app.decls.iter().position(|it| it.name == "Permission");
        let has = |id, _| can_ask || Some(id) != permission;
        let built = build_for(&app, &[main_of(&app)], &has).unwrap_or_else(|all| panic!("{all:?}"));
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module, None, &mut said);
        let start = live.vm.name("main.main()");
        live.event(&mut said, APP, start, vec![]);
        App {
            live,
            said,
            calls: vec![],
            screen: true,
        }
    }

    fn said(&mut self) -> Vec<String> {
        let mut lines = vec![];
        let mut screens = vec![];
        for out in std::mem::take(&mut self.said.0) {
            if let Out::Start {
                call,
                effect,
                inputs,
            } = out
            {
                if self.live.vm.text(effect) == "Phone.has_screen" {
                    screens.push(call);
                    continue;
                }
                self.calls.push(call);
                let mut line = self.live.vm.text(effect).to_string();
                for input in &inputs {
                    match input {
                        Value::Text(it) => line += &format!(" {it}"),
                        other => line += &format!(" {other:?}"),
                    }
                }
                lines.push(line);
            }
        }
        for call in screens {
            let there = Value::Bool(self.screen);
            self.live.answer(&mut self.said, call, vec![there]);
            lines.extend(self.said());
        }
        lines
    }

    /// Answers the oldest call.
    fn answer(&mut self, with: Value) -> Vec<String> {
        let call = self.calls.remove(0);
        self.live.answer(&mut self.said, call, vec![with]);
        self.said()
    }
}

const ALLOWED: Value = Value::Int(0);
const NOT_YET: Value = Value::Int(1);
const BLOCKED: Value = Value::Int(2);
const YES: Value = Value::Bool(true);
const NO: Value = Value::Bool(false);

const MAIN: &str = r#"
use camera
effect Say { it(what: text) -> nil }
fn main() {
  let code = Camera.scan() else err {
    Say.it("no: {err == .Denied}")
    return
  }
  Say.it(code)
}
"#;

#[test]
fn the_question_comes_before_the_first_call() {
    let mut app = App::new(MAIN, &[("camera", CAMERA)], true);
    assert_eq!(app.said(), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(NOT_YET), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(NOT_YET), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(NOT_YET), ["Permission.ask CAMERA"]);
    assert_eq!(app.answer(YES), ["camera.Camera.scan"]);

    let mut app = App::new(MAIN, &[("camera", CAMERA)], true);
    app.said();
    assert_eq!(app.answer(ALLOWED), ["camera.Camera.scan"]);
}

#[test]
fn a_no_is_denied_and_the_plugin_hears_nothing() {
    let mut app = App::new(MAIN, &[("camera", CAMERA)], true);
    app.said();
    for _ in 0..3 {
        app.answer(NOT_YET);
    }
    assert_eq!(app.answer(NO), ["main.Say.it no: true"]);
}

#[test]
fn a_plugin_can_say_why_first() {
    let all = [("camera", CAMERA), ("why", WHY)];
    let mut app = App::new(MAIN, &all, true);
    app.said();
    app.answer(NOT_YET);
    assert_eq!(
        app.answer(NOT_YET),
        ["why.Screen.open Camera.scan Bool(false)"]
    );
    // Android's own question isn't used up.
    assert_eq!(app.answer(NO), ["main.Say.it no: true"]);

    // The user allowed it in the settings, so nothing is left to ask.
    let mut app = App::new(MAIN, &all, true);
    app.said();
    app.answer(BLOCKED);
    assert_eq!(
        app.answer(BLOCKED),
        ["why.Screen.open Camera.scan Bool(true)"]
    );
    assert_eq!(app.answer(YES), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(ALLOWED), ["camera.Camera.scan"]);
}

/// The question is about what the effect does, and not about who does it.
#[test]
fn an_answer_in_drip_waits_for_the_question_too() {
    let written = "
pub effect Lens { see() -> text! }
answer Lens
pub effect Camera { scan() -> text! }
answer Camera { scan() -> text! {
  let code = Lens.see() else fail
  return code
} }
";
    let mut app = App::new(MAIN, &[("camera", written)], true);
    assert_eq!(app.said(), ["Permission.state CAMERA"]);
    for _ in 0..2 {
        assert_eq!(app.answer(NOT_YET), ["Permission.state CAMERA"]);
    }
    assert_eq!(app.answer(NOT_YET), ["Permission.ask CAMERA"]);
    assert_eq!(app.answer(YES), ["camera.Lens.see"]);

    let mut app = App::new(MAIN, &[("camera", written)], true);
    app.said();
    for _ in 0..3 {
        app.answer(NOT_YET);
    }
    assert_eq!(app.answer(NO), ["main.Say.it no: true"]);
}

/// A job runs while the app is closed, and would wait there for an answer that nobody can give.
#[test]
fn without_a_screen_nobody_is_asked() {
    let all = [("camera", CAMERA), ("why", WHY)];
    for state in [NOT_YET, BLOCKED] {
        let mut app = App::new(MAIN, &all, true);
        app.screen = false;
        app.said();
        app.answer(state.clone());
        assert_eq!(app.answer(state), ["main.Say.it no: true"]);
    }
    let mut app = App::new(MAIN, &all, true);
    app.screen = false;
    app.said();
    assert_eq!(app.answer(ALLOWED), ["camera.Camera.scan"]);
}

#[test]
fn two_calls_at_once_ask_once() {
    let main = r#"
use camera
fn main() {
  let a, b = together(Camera.scan(), Camera.scan()) else { return }
}
"#;
    let mut app = App::new(main, &[("camera", CAMERA)], true);
    assert_eq!(
        app.said(),
        ["Permission.state CAMERA", "Permission.state CAMERA"]
    );
    assert_eq!(app.answer(NOT_YET), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(NOT_YET), [""; 0]);
    assert_eq!(app.answer(NOT_YET), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(NOT_YET), ["Permission.ask CAMERA"]);
    assert_eq!(
        app.answer(YES),
        ["camera.Camera.scan", "camera.Camera.scan"]
    );
}

#[test]
fn what_opens_something_asks_too() {
    let main = r#"
use camera
effect Say { it(what: text) -> nil }
fn main() {
  let seen = Camera.open() { session => "open" } else err { Say.it("{err == .Denied}")  return }
}
"#;
    let mut app = App::new(main, &[("camera", CAMERA)], true);
    assert_eq!(app.said(), ["Permission.state CAMERA MIC"]);
    let opens = app.answer(ALLOWED);
    assert!(opens[0].contains("camera.Camera.open"), "{opens:?}");
    let mut app = App::new(main, &[("camera", CAMERA)], true);
    app.said();
    for _ in 0..3 {
        app.answer(NOT_YET);
    }
    assert_eq!(app.answer(NO), ["main.Say.it true"]);
}

#[test]
fn a_script_can_ask_early() {
    let main = r#"
use camera
effect Say { it(what: text) -> nil }
fn main() {
  if Permission.state(Camera.scan) == .NotYet { Say.it("{Permission.ask(Camera.scan)}") }
  Permission.state(Camera.light)
}
"#;
    let mut app = App::new(main, &[("camera", CAMERA)], true);
    assert_eq!(app.said(), ["Permission.state CAMERA"]);
    assert_eq!(app.answer(NOT_YET), ["Permission.ask CAMERA"]);
    assert_eq!(app.answer(YES), ["main.Say.it true"]);
    // The phone has nothing to ask for the light.
    let call = app.calls.remove(0);
    app.live.answer(&mut app.said, call, vec![]);
    assert_eq!(app.said(), ["Permission.state "]);
}

/// Nothing would ever answer there.
#[test]
fn an_app_build_that_knows_no_permissions_gets_the_plain_call() {
    let mut app = App::new(MAIN, &[("camera", CAMERA)], false);
    assert_eq!(app.said(), ["camera.Camera.scan"]);
}

/// The question would wait for the explanation, and the explanation for the question.
#[test]
fn an_explanation_cannot_need_a_yes_itself() {
    let refused = |why: &str| {
        let app = asking(MAIN, &[("camera", CAMERA), ("why", why)]);
        match build_for(&app, &[main_of(&app)], &|_, _| true) {
            Ok(_) => vec![],
            Err(errors) => {
                assert!(errors.iter().all(|it| it.code == "E049" && it.file == 2));
                let all = errors.iter().map(|it| &why[it.span.start..it.span.end]);
                all.map(str::to_string).collect::<Vec<_>>()
            }
        }
    };
    let explain = |body: &str, more: &str| {
        format!(
            "use camera\nanswer Reason {{ explain(want: Want) -> bool {{ {body} }} }}\n{more}\n"
        )
    };
    let direct = explain(
        "let code = Camera.scan() else { return false }  return code != \"\"",
        "",
    );
    let asks = "let yes = ask(Why()) else { return false }  return yes";
    let button = "screen Why() -> bool { button(\"Look\") { look() } }\nfn look() { Camera.scan() else { return } }";
    let shown = "screen Why() -> bool { Seen() }\nview Seen() { source code = Camera.scan()\n  text(code.value ?? \"\") }";
    let opens =
        "screen Why() -> bool { button(\"Look\") { Camera.open() { it => 1 } else { return } } }";
    for (why, call) in [
        (direct, "Camera.scan()"),
        (explain(asks, button), "Camera.scan()"),
        (explain(asks, shown), "Camera.scan()"),
        (explain(asks, opens), "Camera.open() { it => 1 }"),
    ] {
        assert_eq!(refused(&why), [call], "{why}");
    }

    // The light needs no yes, and asking what is allowed isn't using it.
    let good = "screen Why() -> bool { button(\"Look\") { let on = Camera.light() else { return }  back(Permission.state(Camera.scan) == .Allowed) } }";
    // After `open` nothing explains any more.
    let away = "screen Why() -> bool { button(\"Home\") { open(Home()) } }\nscreen Home() { source code = Camera.scan()\n  text(code.value ?? \"\") }";
    for more in [good, away] {
        assert_eq!(refused(&explain(asks, more)), [""; 0], "{more}");
    }
}

#[test]
fn only_the_function_of_an_effect_can_be_asked_for() {
    for wrong in ["\"CAMERA\"", "Camera.scan()", "main", "", "of: Camera.scan"] {
        let main = format!("use camera\nfn main() {{ Permission.ask({wrong}) }}\n");
        let source = |name, text, plugin| Source { name, text, plugin };
        let checked = check(&[source("main", &main, false), source("camera", CAMERA, true)]);
        assert!(!checked.errors.is_empty(), "{wrong}");
        assert!(checked.app.is_none(), "{wrong}");
    }
}
