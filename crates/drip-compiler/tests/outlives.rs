//! W12: a function made inside a `view`, `screen` or `behavior` that pauses or uses the view's
//! state is stored in a file-level or outer-scope `state`, where it may outlive its view.

use drip_compiler::{Source, check};

const BEGIN: &str = "\
use http
needs Http(\"a.com\")
type Holder { run: (() -> nil)? = nil }
type Task { name: text, run: () -> nil }
enum Action { Idle, Do(run: () -> nil) }
scope Account(key id: int) {
  state pending: (() -> nil)? = nil
}
state later: (() -> nil)? = nil
state queue: [() -> nil] = []
state by_name: [text: () -> nil] = [:]
state holder = Holder { }
state tasks: [Task] = []
state action: Action = .Idle
state count = 0
state compute: ((int) -> int)? = nil
fn pause_work() { wait(1s) }
fn fast_work() { count += 1 }
fn register(cb: () -> nil) { later = cb }
fn run_now(cb: () -> nil) { cb() }
";

/// The lines with a W12 warning, counted from the first one after [`BEGIN`].
fn warned(code: &str) -> Vec<usize> {
    let text = format!("{BEGIN}{code}\n");
    let http = include_str!("plugins/http.drip");
    let source = |name, text, plugin| Source { name, text, plugin };
    let checked = check(&[source("app", &text, false), source("http", http, true)]);
    let files = [("app", &*text), ("http", http)];
    let shown = |it: &drip_compiler::Error| it.show_in(&files);
    let others: String = checked
        .errors
        .iter()
        .filter(|it| it.code != "W12")
        .map(shown)
        .collect();
    assert!(others.is_empty(), "{code}\n{others}");
    let begin = BEGIN.lines().count();
    checked
        .errors
        .iter()
        .filter(|it| it.code == "W12")
        .map(|it| text[..it.span.start].lines().count() - begin)
        .collect()
}

fn messages(code: &str) -> Vec<String> {
    let text = format!("{BEGIN}{code}\n");
    let http = include_str!("plugins/http.drip");
    let source = |name, text, plugin| Source { name, text, plugin };
    let checked = check(&[source("app", &text, false), source("http", http, true)]);
    let files = [("app", &*text), ("http", http)];
    checked
        .errors
        .iter()
        .filter(|it| it.code == "W12")
        .map(|it| it.show_in(&files))
        .collect()
}

#[test]
fn warns_when_pausing_or_view_state_closure_is_stored_in_outer_state() {
    for code in [
        // Direct assignment in a screen button handler
        "screen S() { button(\"Go\") { later = () => { wait(1s) } } }",
        // Direct assignment in a view `on open`
        "view V() { on open { later = () => { pause_work() } } }",
        // Pausing effect call inside closure
        "view V() { button(\"Go\") { later = () => { let page = Http.get(\"/x\") else { return }  count = page.status } } }",
        // Stored into outer scope state
        "view V() in Account { button(\"Go\") { pending = () => { wait(1s) } } }",
        // Stored into a list/map/record/enum in file state
        "view V() { button(\"Go\") { queue.push(() => { wait(1s) }) } }",
        "view V() { button(\"Go\") { queue.insert(0, () => { wait(1s) }) } }",
        "view V() { button(\"Go\") { by_name[\"a\"] = () => { wait(1s) } } }",
        "view V() { button(\"Go\") { holder.run = () => { wait(1s) } } }",
        "view V() { button(\"Go\") { holder = Holder { run: () => { wait(1s) } } } }",
        "view V() { button(\"Go\") { tasks.push(Task { name: \"a\", run: () => { wait(1s) } }) } }",
        "view V() { button(\"Go\") { action = .Do(() => { wait(1s) }) } }",
        // Stored via a local `let` or `var`
        "view V() { let work = () => { wait(1s) }  button(\"Go\") { later = work } }",
        "view V() { button(\"Go\") { let work = () => { wait(1s) }  later = work } }",
        "view V() { button(\"Go\") { var next: [() -> nil] = []  next.push(() => { wait(1s) })  queue = next } }",
        // Mutating a record alias from file state
        "view V() { button(\"Go\") { let h = holder  h.run = () => { wait(1s) } } }",
        // Passed to a helper `fn` that stores its parameter in file state
        "view V() { button(\"Go\") { register(() => { wait(1s) }) } }",
        // Uses view's own `state` (stops when view closes even without pausing)
        "view V() { state n = 0  button(\"Go\") { later = () => { n += 1 } }  text(\"{n}\") }",
        "view V() { state n = 0  button(\"Go\") { compute = x => x + n }  text(\"{n}\") }",
        // Inside a behavior
        "behavior B() { tap { later = () => { wait(1s) } } }",
        // Closure calling an unknown `() -> nil` input that may pause
        "view V(cb: () -> nil) { button(\"Go\") { later = () => { cb() } } }",
        // Closure created in a `view` inside a `scope` that has local state and implicitly uses the outer scope
        "view V() in Account { state open = false  button(\"Go\") { later = () => { pending = nil } }  text(\"{open}\") }",
    ] {
        assert_eq!(warned(code), [1], "{code}");
    }
}

#[test]
fn message_explains_why_and_notes_earlier_closure_definition() {
    let direct =
        messages("screen Home() {\n  button(\"Go\") {\n    later = () => { wait(1s) }\n  }\n}");
    assert_eq!(direct.len(), 1);
    assert!(
        direct[0].contains("stops silently at its first pause once `Home` closes"),
        "{}",
        direct[0]
    );
    assert!(
        direct[0].contains("move this function to a `fn` outside `Home`"),
        "{}",
        direct[0]
    );
    assert!(
        !direct[0].contains("this function is made here"),
        "{}",
        direct[0]
    );

    let via_let = messages(
        "screen Home() {\n  let job = () => { wait(1s) }\n  button(\"Go\") {\n    later = job\n  }\n}",
    );
    assert_eq!(via_let.len(), 1);
    assert!(
        via_let[0].contains("this function is made here"),
        "{}",
        via_let[0]
    );

    let view_state = messages(
        "view Card() {\n  state open = false\n  button(\"Go\") {\n    later = () => { open = true }\n  }\n  text(\"{open}\")\n}",
    );
    assert_eq!(view_state.len(), 1);
    assert!(
        view_state[0].contains("uses `Card`'s state"),
        "{}",
        view_state[0]
    );
    assert!(
        view_state[0].contains("stops silently once `Card` closes"),
        "{}",
        view_state[0]
    );
}

#[test]
fn quiet_when_harmless_or_not_in_outer_state() {
    for code in [
        // Kept in the view's own `state`
        "view V() { state own: (() -> nil)? = nil  button(\"Go\") { own = () => { wait(1s) } }  text(\"{own != nil}\") }",
        "screen S() { state own: [() -> nil] = []  button(\"Go\") { own.push(() => { wait(1s) }) }  text(\"{own.len}\") }",
        // Top-level `fn` reference stored in file state
        "view V() { button(\"Go\") { later = pause_work } }",
        "view V() { button(\"Go\") { queue.push(pause_work) } }",
        "view V() { button(\"Go\") { register(pause_work) } }",
        // Closure created in a top-level `fn`, `on`, or `test`
        "fn setup() { later = () => { wait(1s) } }",
        "on open { later = () => { wait(1s) } }",
        "test \"ok\" { later = () => { wait(1s) } }",
        // Pure non-pausing closure that does not touch view state
        "view V() { button(\"Go\") { compute = x => x + 1 } }",
        "view V() { state n = 0  button(\"Go\") { compute = x => x * 2 }  text(\"{n}\") }",
        // Non-pausing closure that only mutates file-level state (no view state, no pause)
        "view V() { button(\"Go\") { later = () => { count += 1 } } }",
        "view V() { button(\"Go\") { later = () => { fast_work() } } }",
        // Passed to a helper `fn` that only runs it immediately and does not store it in state
        "view V() { button(\"Go\") { run_now(() => { wait(1s) }) } }",
        // Passed to UI parts (button, tap, on open) directly
        "screen S() { on open { wait(1s) }  button(\"Go\") { wait(1s) } }",
        // Overwritten `var` cleared with a top-level `fn` before storing
        "view V() { button(\"Go\") { var f: () -> nil = () => { wait(1s) }  f = pause_work  later = f } }",
    ] {
        assert_eq!(warned(code), [0; 0], "{code}");
    }
}
