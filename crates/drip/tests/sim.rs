//! Tests for `drip sim`: determinism, perturbations, built-in faults, and zero false alarms.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn temp_app(name: &str, code: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("drip-sim-test-{}-{n}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.drip");
    fs::write(&path, code).unwrap();
    path
}

fn run_sim(path: &PathBuf, extra: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_drip"));
    cmd.arg("sim").arg(path);
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.output().expect("runs drip sim")
}

#[test]
fn same_seed_gives_same_output() {
    let path = temp_app(
        "determinism",
        r#"
effect Net { fetch() -> text! }
state label = "idle"

fn load() {
  let got = Net.fetch() else {
    label = "offline"
    return
  }
  label = got
}

screen Home() {
  column {
    text(label)
    button("Load") { load() }
  }
}

fn main() { open(Home()) }

test "loads label" {
  answer(Net.fetch, "ready")
  open(Home())
  press("Load")
  check(shows("ready"))
}
"#,
    );
    let a = run_sim(&path, &["--seed", "42", "--runs", "25"]);
    let b = run_sim(&path, &["--seed", "42", "--runs", "25"]);
    assert!(
        a.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&a.stdout),
        String::from_utf8_lossy(&a.stderr)
    );
    assert_eq!(
        a.stdout, b.stdout,
        "same seed must produce identical output"
    );
    let out = String::from_utf8_lossy(&a.stdout);
    assert!(out.contains("25 runs of 1 test"), "got:\n{out}");
    assert!(out.contains("no faults"), "got:\n{out}");
}

#[test]
fn finds_bug_on_failed_fetch() {
    let path = temp_app(
        "bug_on_fail",
        r#"
effect Net { fetch() -> [text]! }
state items: [text] = []
state first = ""

fn load() {
  let got = Net.fetch() else {
    items = []
    first = items[0]
    return
  }
  items = got
  if items.len > 0 { first = items[0] }
}

screen Home() {
  column {
    text(first)
    button("Load") { load() }
  }
}

fn main() { open(Home()) }

test "happy path works" {
  answer(Net.fetch, ["one"])
  open(Home())
  press("Load")
  check(shows("one"))
}
"#,
    );
    let out = run_sim(&path, &["--seed", "1", "--runs", "40"]);
    assert!(
        !out.status.success(),
        "expected fault, got:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("fault bug:"), "got:\n{text}");
}

#[test]
fn finds_fetch_loop_without_false_alarm_on_distinct_inputs() {
    let looping = temp_app(
        "loop_bug",
        r#"
effect Net { get(id: text) -> text! }
state count = 0

fn hammer() {
  var tries = 0
  while tries < 10 {
    tries += 1
    let ok = Net.get("same") else { continue }
    count += 1
    return
  }
}

screen Home() {
  column {
    text("{count}")
    button("Go") { hammer() }
  }
}

fn main() { open(Home()) }

test "happy path" {
  answer(Net.get, "ok")
  open(Home())
  press("Go")
  check(shows("1"))
}
"#,
    );
    let out = run_sim(&looping, &["--seed", "1", "--runs", "40"]);
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected loop fault, got:\n{text}\nstderr:\n{err}"
    );
    assert!(text.contains("fault loop:"), "got:\n{text}\nstderr:\n{err}");

    let distinct = temp_app(
        "distinct_inputs",
        r#"
effect Net { get(id: int) -> text! }
state done = 0

fn load_many() {
  for i in 0..10 {
    let ok = Net.get(i) else { return }
  }
  done += 1
}

screen Home() {
  column {
    text("{done}")
    button("Go") { load_many() }
  }
}

fn main() { open(Home()) }

test "ten distinct requests" {
  answer(Net.get, "ok")
  open(Home())
  press("Go")
  check(shows("1"))
}
"#,
    );
    let ok = run_sim(&distinct, &["--seed", "1", "--runs", "20"]);
    assert!(
        ok.status.success(),
        "unexpected fault:\n{}",
        String::from_utf8_lossy(&ok.stdout)
    );
}

#[test]
fn finds_stuck_overlay_and_ignores_dismissible_or_static_root() {
    let trapped = temp_app(
        "stuck_overlay",
        r#"
state show_modal = false

screen Home() {
  column {
    button("Open") { show_modal = true }
    dialog(show_modal, () => { }) {
      text("Stuck here")
      button("Noop") { }
    }
  }
}

fn main() { open(Home()) }

test "opens modal" {
  open(Home())
  press("Open")
  check(shows("Stuck here"))
}
"#,
    );
    let out = run_sim(&trapped, &["--seed", "1", "--runs", "10"]);
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected stuck fault, got:\n{text}\nstderr:\n{err}"
    );
    assert!(
        text.contains("fault stuck:"),
        "got:\n{text}\nstderr:\n{err}"
    );

    let static_root = temp_app(
        "static_root",
        r#"
screen ClockFace() {
  column {
    text("12:00")
  }
}

fn main() { open(ClockFace()) }

test "shows clock" {
  open(ClockFace())
  check(shows("12:00"))
}
"#,
    );
    let ok = run_sim(&static_root, &["--seed", "1", "--runs", "15"]);
    assert!(
        ok.status.success(),
        "static root must not trigger stuck:\n{}",
        String::from_utf8_lossy(&ok.stdout)
    );
}

#[test]
fn private_values_never_appear_in_output() {
    let path = temp_app(
        "private_mask",
        r#"
effect Auth { send(pw: private text) -> nil! }
state secret: private text = ""

fn submit() {
  let _ = Auth.send(secret) else {
    let xs: [int] = []
    let _ = xs[0]
    return
  }
}

screen Login() {
  column {
    input(secret, hint: "Password", secret: true) { v => secret = v }
    button("Sign in") { submit() }
  }
}

fn main() { open(Login()) }

test "signs in" {
  answer(Auth.send, nil)
  open(Login())
  write("hunter2-super-secret", by: "Password")
  press("Sign in")
}
"#,
    );
    let out = run_sim(&path, &["--seed", "1", "--runs", "40"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "expected fault, got:\n{text}");
    assert!(
        !text.contains("hunter2-super-secret"),
        "private text leaked:\n{text}"
    );
}
