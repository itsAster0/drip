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
fn finds_a_place_that_is_never_given_back() {
    // Without the `always`, a call that fails or takes too long leaves `busy` at 1, and the next one waits for ever.
    let code = |before: &str, after: &str| {
        format!(
            r#"
effect Net {{ fetch() -> text! }}
state busy = 0

fn load() -> text! {{
  wait(until: busy == 0)
  busy += 1
  {before}
  let got = Net.fetch() else fail
  {after}
  return got
}}

fn try_it() {{ load() else {{ return }} }}

test "two after each other" {{
  answer(Net.fetch, "ready")
  try_it()
  try_it()
}}
screen Home() {{ text("busy {{busy}}") }}
fn main() {{ open(Home()) }}
"#
        )
    };
    let path = temp_app("never_given_back", &code("", "busy -= 1"));
    let out = run_sim(&path, &["--seed", "1", "--runs", "40"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("fault hang: a `wait(until: ..)`"), "{out:?}");

    let path = temp_app("given_back", &code("always { busy -= 1 }", ""));
    let out = run_sim(&path, &["--seed", "1", "--runs", "40"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("no faults"), "{out:?}");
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

#[test]
fn always_catches_double_send_on_lost_reply() {
    let path = temp_app(
        "double_send",
        r#"
effect Pay { charge(amount: int) -> text! }
state sent = false
state msg = "ready"

fn pay() {
  if sent { return }
  let receipt = Pay.charge(50) else {
    msg = "retry"
    return
  }
  sent = true
  msg = receipt
}

screen Checkout() {
  column {
    text(msg)
    button("Pay") { pay() }
  }
}

fn main() { open(Checkout()) }

always "never charges twice" {
  check(calls(Pay.charge) <= 1)
}

test "user pays once" {
  answer(Pay.charge, "ok-1")
  open(Checkout())
  press("Pay")
  check(shows("ok-1"))
}
"#,
    );
    let out = run_sim(&path, &["--seed", "1", "--runs", "60"]);
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected always fault for double charge, got:\n{text}\nstderr:\n{err}"
    );
    assert!(
        text.contains("fault always:") && text.contains("never charges twice"),
        "got:\n{text}\nstderr:\n{err}"
    );
    assert!(
        text.contains("answer lost") || text.contains("fails with"),
        "expected lost-reply or failure step, got:\n{text}"
    );
    // Same seed reproduces the exact minimized trace.
    let again = run_sim(&path, &["--seed", "1", "--runs", "60"]);
    assert_eq!(out.stdout, again.stdout);
}

#[test]
fn always_catches_stale_search_answer_out_of_order() {
    let path = temp_app(
        "stale_search",
        r#"
effect Search { find(q: text) -> text! }
state query = ""
state shown_for = ""
state result = ""

fn run_search(q: text) {
  query = q
  let got = Search.find(q) else { return }
  shown_for = q
  result = got
}

screen Find() {
  column {
    text(result)
    button("Search A") { run_search("a") }
    button("Search B") { run_search("b") }
  }
}

fn main() { open(Find()) }

always "result matches latest query" {
  check(shown_for == "" || shown_for == query)
}

test "searches twice" {
  answer(Search.find, q => "hits:{q}")
  open(Find())
  press("Search A")
  press("Search B")
  check(shows("hits:b"))
}
"#,
    );
    let out = run_sim(&path, &["--seed", "1", "--runs", "80"]);
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected stale search always fault, got:\n{text}\nstderr:\n{err}"
    );
    assert!(
        text.contains("fault always:") && text.contains("result matches latest query"),
        "got:\n{text}\nstderr:\n{err}"
    );
}

#[test]
fn always_rejects_pausing_or_mutating_body() {
    let mutates = temp_app(
        "always_mutates",
        r#"
state x = 0
always "bad" {
  x = 1
  check(x == 1)
}
fn main() { }
"#,
    );
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .arg("check")
        .arg(&mutates)
        .output()
        .expect("runs drip check");
    assert!(
        !out.status.success(),
        "expected check error for mutating always:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let pauses = temp_app(
        "always_pauses",
        r#"
effect Net { get() -> text! }
always "bad" {
  let _ = Net.get() else { return }
  check(true)
}
fn main() { }
"#,
    );
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .arg("check")
        .arg(&pauses)
        .output()
        .expect("runs drip check");
    assert!(
        !out.status.success(),
        "expected check error for pausing always:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn fmt_preserves_always_block() {
    let code = r#"state x = 0

always "non negative" {
  check(x >= 0)
}

fn main() { }
"#;
    let path = temp_app("fmt_always", code);
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .arg("fmt")
        .arg("--check")
        .arg(&path)
        .output()
        .expect("runs drip fmt");
    assert!(
        out.status.success(),
        "drip fmt --check failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn replay_file_replays_cleanly_and_hides_private() {
    let dir = std::env::temp_dir().join(format!("drip-sim-replay-dir-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let path = temp_app(
        "replay_http",
        r#"
use net

state secret: private text = ""
state items: [text] = []
state first = ""

fn load() {
  let body = Net.get("https://example.com/items") else {
    items = []
    first = items[0]
    return
  }
  first = body
}

screen Home() {
  column {
    input(secret, hint: "Token", secret: true) { v => secret = v }
    text(first)
    button("Load") { load() }
  }
}

fn main() { open(Home()) }

test "loads page" {
  answer(Net.get, "ok")
  open(Home())
  write("top-secret-token-99", by: "Token")
  press("Load")
  check(shows("ok"))
}
"#,
    );
    let plugins = path.parent().unwrap().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(
        plugins.join("net.drip"),
        "pub effect Net { get(url: text) -> text! }\nanswer Net\n",
    )
    .unwrap();
    let dir_str = dir.to_string_lossy().to_string();
    let out = run_sim(
        &path,
        &["--seed", "1", "--runs", "40", "--replay", &dir_str],
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected bug fault, got:\n{text}\nstderr:\n{err}"
    );
    assert!(
        !text.contains("top-secret-token-99"),
        "private value leaked to stdout:\n{text}"
    );
    let replay_line = text
        .lines()
        .find(|l| l.contains("Replay: drip replay "))
        .unwrap_or_else(|| panic!("expected Replay line in output:\n{text}"));
    let replay_file = replay_line
        .trim()
        .strip_prefix("Replay: drip replay ")
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    let replay_contents = fs::read_to_string(replay_file).expect("replay file exists");
    assert!(
        replay_contents.starts_with("drip replay 1\n"),
        "bad replay header:\n{replay_contents}"
    );
    assert!(
        !replay_contents.contains("top-secret-token-99"),
        "private value leaked into replay file:\n{replay_contents}"
    );
    let replayed = Command::new(env!("CARGO_BIN_EXE_drip"))
        .arg("replay")
        .arg(replay_file)
        .arg(&path)
        .output()
        .expect("runs drip replay");
    let r_out = String::from_utf8_lossy(&replayed.stdout);
    let r_err = String::from_utf8_lossy(&replayed.stderr);
    assert!(
        replayed.status.success(),
        "drip replay failed:\n{r_out}\nstderr:\n{r_err}\nfile:\n{replay_contents}"
    );
    assert!(
        !r_out.contains("it isn't the same") && !r_out.contains("can't be read"),
        "drip replay diverged:\n{r_out}\nfile:\n{replay_contents}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sim_txt_settings_and_cli_override() {
    let path = temp_app(
        "sim_txt",
        r#"
effect Net { fetch() -> [text]! }
state first = ""

fn load() {
  let got = Net.fetch() else {
    let empty: [text] = []
    first = empty[0]
    return
  }
  if got.len > 0 { first = got[0] }
}

screen Home() {
  column {
    text(first)
    button("Load") { load() }
  }
}

fn main() { open(Home()) }

test "alpha" {
  answer(Net.fetch, ["ok"])
  open(Home())
  press("Load")
}

test "beta" {
  answer(Net.fetch, ["ok"])
  open(Home())
  press("Load")
}
"#,
    );
    let sim_txt = path.parent().unwrap().join("sim.txt");
    // Disable `fail` and select only "alpha" with 12 runs and no time cap.
    fs::write(
        &sim_txt,
        "runs 12\ntime 0\nfaults slow, order\ntests \"alpha\"\nseed 7\n",
    )
    .unwrap();
    let out = run_sim(&path, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "with `fail` disabled in sim.txt, expected 0 faults:\n{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("12 runs of 1 test"), "got:\n{text}");
    assert!(text.contains("seed 7"), "got:\n{text}");

    // CLI `--runs` and `--seed` override `sim.txt`.
    let out2 = run_sim(&path, &["--runs", "5", "--seed", "99"]);
    let text2 = String::from_utf8_lossy(&out2.stdout);
    assert!(out2.status.success(), "got:\n{text2}");
    assert!(text2.contains("5 runs of 1 test"), "got:\n{text2}");
    assert!(text2.contains("seed 99"), "got:\n{text2}");
}

#[test]
fn acceptance_comment_requires_reason() {
    let accepted = temp_app(
        "accept_ok",
        r#"
effect Net { get(id: text) -> text! }
state count = 0

fn hammer() {
  var tries = 0
  while tries < 10 {
    tries += 1
    // sim: loop ok, intentional tight poll in this test
    let ok = Net.get("same") else { continue }
    count += 1
    return
  }
}

screen Home() { button("Go") { hammer() } }
fn main() { open(Home()) }

test "polls" {
  answer(Net.get, "ok")
  open(Home())
  press("Go")
}
"#,
    );
    let out = run_sim(&accepted, &["--seed", "1", "--runs", "40"]);
    assert!(
        out.status.success(),
        "accepted loop should pass:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );

    let no_reason = temp_app(
        "accept_no_reason",
        r#"
effect Net { get(id: text) -> text! }
state count = 0

fn hammer() {
  var tries = 0
  while tries < 10 {
    tries += 1
    // sim: loop ok,
    let ok = Net.get("same") else { continue }
    count += 1
    return
  }
}

screen Home() { button("Go") { hammer() } }
fn main() { open(Home()) }

test "polls" {
  answer(Net.get, "ok")
  open(Home())
  press("Go")
}
"#,
    );
    let out2 = run_sim(&no_reason, &["--seed", "1", "--runs", "40"]);
    assert!(
        !out2.status.success(),
        "comment without reason must NOT silence fault:\n{}",
        String::from_utf8_lossy(&out2.stdout)
    );
}

#[test]
fn plugin_sim_hook_narrows_errors_and_fires_events() {
    // 1. Plugin `s.errors` restricts `Net.fetch` to `.Offline` only, so a crash on `.TimedOut` never fires.
    let narrowed = temp_app(
        "plugin_errors",
        r#"
use net
state label = ""

fn load() {
  let got = Net.fetch() else err {
    if err == .TimedOut {
      let empty: [text] = []
      label = empty[0]
    }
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

test "loads" {
  answer(Net.fetch, "ok")
  open(Home())
  press("Load")
}
"#,
    );
    let plugins = narrowed.parent().unwrap().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(
        plugins.join("net.drip"),
        r#"
pub effect Net {
  fetch() -> text!
  on push: text
}
answer Net
pub fn sim_net(s: Sim) {
  s.errors(Net.fetch, [.Offline])
}
"#,
    )
    .unwrap();
    let out = run_sim(&narrowed, &["--seed", "1", "--runs", "40"]);
    assert!(
        out.status.success(),
        "plugin s.errors([.Offline]) should prevent .TimedOut bug:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. Plugin `s.event` injects a typed `Net.push` event that exposes a bug in `on Net.push`.
    let with_event = temp_app(
        "plugin_event",
        r#"
use net
state last = ""

on Net.push { payload =>
  if payload == "/broken" {
    let xs: [text] = []
    last = xs[0]
  }
}

screen Home() {
  column {
    text(last)
    button("Ping") {
      let got = Net.fetch() else { return }
      last = got
    }
  }
}

fn main() { open(Home()) }

test "pings" {
  answer(Net.fetch, "ok")
  open(Home())
  press("Ping")
}
"#,
    );
    let plugins2 = with_event.parent().unwrap().join("plugins");
    fs::create_dir_all(&plugins2).unwrap();
    fs::write(
        plugins2.join("net.drip"),
        r#"
pub effect Net {
  fetch() -> text!
  on push: text
}
answer Net
pub fn sim_net(s: Sim) {
  s.event(Net.push, "/broken")
}
"#,
    )
    .unwrap();
    let out2 = run_sim(&with_event, &["--seed", "1", "--runs", "40"]);
    let text2 = String::from_utf8_lossy(&out2.stdout);
    let err2 = String::from_utf8_lossy(&out2.stderr);
    assert!(
        !out2.status.success(),
        "plugin s.event should expose bug in on Net.push:\n{text2}\nstderr:\n{err2}"
    );
    assert!(text2.contains("fault bug:"), "got:\n{text2}");
    assert!(text2.contains("event Net.push"), "got:\n{text2}");
}

#[test]
fn help_and_guide_cover_sim() {
    let help = Command::new(env!("CARGO_BIN_EXE_drip"))
        .output()
        .expect("runs drip");
    let help_text = String::from_utf8_lossy(&help.stderr);
    assert!(
        help_text.contains("\n  sim  "),
        "`drip` alone doesn't have it:\n{help_text}"
    );

    let guide = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(["guide", "sim"])
        .output()
        .expect("runs drip guide sim");
    assert!(guide.status.success());
    let guide_text = String::from_utf8_lossy(&guide.stdout);
    assert!(guide_text.contains("always"), "got:\n{guide_text}");
    assert!(guide_text.contains("sim.txt"), "got:\n{guide_text}");
}

#[test]
fn phone_module_bytes_are_unchanged_by_always_and_sim_hooks() {
    let base_app = r#"
use net
state count = 0

fn load() {
  let got = Net.fetch() else { return }
  if got != "" { count += 1 }
}

screen Home() {
  column {
    text("{count}")
    button("Load") { load() }
  }
}

fn main() { open(Home()) }
"#;
    let with_sim = format!("{base_app}\nalways \"non negative\" {{\n  check(count >= 0)\n}}\n");
    let p_plain = temp_app("phone_plain", base_app);
    let p_sim = temp_app("phone_with_sim", &with_sim);
    for (path, plugin) in [
        (
            &p_plain,
            "pub effect Net { fetch() -> text! }\nanswer Net\n",
        ),
        (
            &p_sim,
            "pub effect Net { fetch() -> text! }\nanswer Net\npub fn sim_net(s: Sim) { s.errors(Net.fetch, [.Offline]) }\n",
        ),
    ] {
        let plugins = path.parent().unwrap().join("plugins");
        fs::create_dir_all(&plugins).unwrap();
        fs::write(plugins.join("net.drip"), plugin).unwrap();
    }
    let out_plain = p_plain.parent().unwrap().join("plain.bin");
    let out_sim = p_sim.parent().unwrap().join("sim.bin");
    for (src, dst) in [(&p_plain, &out_plain), (&p_sim, &out_sim)] {
        let status = Command::new(env!("CARGO_BIN_EXE_drip"))
            .arg("build")
            .arg(src)
            .arg(dst)
            .output()
            .expect("runs drip build");
        assert!(
            status.status.success(),
            "drip build failed:\n{}\n{}",
            String::from_utf8_lossy(&status.stdout),
            String::from_utf8_lossy(&status.stderr)
        );
    }
    assert_eq!(
        fs::read(&out_plain).unwrap(),
        fs::read(&out_sim).unwrap(),
        "always blocks and Sim hooks must add 0 bytes to the phone module"
    );
}

#[test]
fn real_samples_have_zero_false_alarms_and_seeded_once_fault_is_found() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for sample in ["samples/news/main.drip", "samples/phone/once.drip"] {
        let out = run_sim(
            &root.join(sample),
            &["--seed", "1", "--runs", "20", "--time", "0"],
        );
        assert!(
            out.status.success(),
            "unexpected fault in {sample}:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Copy samples/phone, remove the `.Unknown` guard in `once.drip`, and verify `drip sim` catches the double-send.
    let dir = std::env::temp_dir().join(format!("drip-sim-once-eval-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir(&root.join("samples/phone"), &dir);
    let once = dir.join("once.drip");
    let mut src = fs::read_to_string(&once).unwrap();
    src = src
        .replace(
            "step = if err == .Offline || err == .Denied || err == .Full { .Draft } else { .Unknown }",
            "step = .Draft",
        )
        .replace(
            "fn main() {\n  after_a_start()\n  look()\n}",
            "fn main() {\n  after_a_start()\n  open(OutingScreen())\n}",
        );
    src += r#"
screen OutingScreen() {
  column {
    text(match step { .Confirmed => "Sent", .Draft => "Draft", _ => "Pending" })
    button("Send") { send() }
  }
}

always "sent at most once" {
  check(calls(Http.post) <= 1)
}

test "sends outing" {
  answer(Http.post, http.Page { body: "", status: 200 })
  outing = Outing { place: "Museum", day: "Friday" }
  open(OutingScreen())
  press("Send")
  check(shows("Sent"))
}
"#;
    fs::write(&once, src).unwrap();
    let out = run_sim(
        &once,
        &[
            "sends outing",
            "--seed",
            "1",
            "--runs",
            "100",
            "--time",
            "0",
        ],
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "expected double-send fault, got:\n{text}"
    );
    assert!(
        text.contains("fault always:") && text.contains("sent at most once"),
        "got:\n{text}"
    );
    assert!(text.contains("answer lost"), "got:\n{text}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn time_cap_runs_tests_fairly_and_reports_min_runs() {
    let app = temp_app(
        "fair_time",
        r#"
fn work() -> int {
  var total = 0
  for i in 0..8000 { total += i % 7 }
  return total
}

screen Home() { text("{work()}") }

fn main() { open(Home()) }

test "t1" { open(Home()) }
test "t2" { open(Home()) }
test "t3" { open(Home()) }
test "t4" { open(Home()) }
"#,
    );
    // Short cap with many planned runs forces early stop; run-by-run order ensures every test runs.
    let out_json = run_sim(
        &app,
        &["--runs", "500", "--time", "30ms", "--seed", "1", "--json"],
    );
    assert!(
        out_json.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out_json.stderr)
    );
    let j = String::from_utf8_lossy(&out_json.stdout);
    assert!(j.contains("\"stopped_by_time\":true"), "got:\n{j}");
    let min_runs: usize = j
        .split("\"min_runs_per_test\":")
        .nth(1)
        .and_then(|s| s.split([',', '}']).next())
        .and_then(|s| s.parse().ok())
        .expect("min_runs_per_test in json");
    assert!(
        min_runs >= 1,
        "every test should get at least one run under run-by-run order; got:\n{j}"
    );

    let out_text = run_sim(&app, &["--runs", "500", "--time", "30ms", "--seed", "1"]);
    assert!(out_text.status.success());
    let text = String::from_utf8_lossy(&out_text.stdout);
    assert!(
        text.contains("stopped by time after ")
            && text.contains("at least ")
            && text.contains(" per test)"),
        "got:\n{text}"
    );
}

#[test]
fn skipped_always_test_and_sim_hook_are_reported_and_fail_exit() {
    let app = temp_app(
        "skipped_items",
        r#"
use net
state n = 0

fn use_it(by: (int) -> text) -> text { by(1) }

screen Home() { text("{n}") }

fn main() { open(Home()) }

always "cannot run always" {
  let s = use_it(net.show)
  check(s != "")
}

test "good" {
  open(Home())
}

test "cannot run test" {
  let s = use_it(net.show)
  check(s != "")
}
"#,
    );
    let plugins = app.parent().unwrap().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(
        plugins.join("net.drip"),
        r#"
pub effect Net { fetch() -> text! }
answer Net
pub fn show<T>(of: T) -> text made by make_show
fn make_show(shape: Shape) -> text { "return \"ok\"" }
fn use_it(by: (int) -> text) -> text { by(1) }
pub fn bad_sim(s: Sim) {
  let x = use_it(show)
  if x != "" { s.errors(Net.fetch, [.Offline]) }
}
"#,
    )
    .unwrap();

    let out = run_sim(&app, &["--runs", "5", "--time", "0", "--seed", "1"]);
    assert!(
        !out.status.success(),
        "must not exit 0 when an always block could not run"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("cannot run always"), "stderr:\n{err}");
    assert!(err.contains("cannot run test"), "stderr:\n{err}");
    assert!(err.contains("bad_sim"), "stderr:\n{err}");
    assert!(err.contains("can't be used as a value"), "stderr:\n{err}");

    let out_json = run_sim(
        &app,
        &["--runs", "5", "--time", "0", "--seed", "1", "--json"],
    );
    assert!(!out_json.status.success());
    let j = String::from_utf8_lossy(&out_json.stdout);
    assert!(j.contains("\"ok\":false"), "got:\n{j}");
    assert!(j.contains("\"kind\":\"always\""), "got:\n{j}");
    assert!(j.contains("\"kind\":\"test\""), "got:\n{j}");
    assert!(j.contains("\"kind\":\"sim_hook\""), "got:\n{j}");
}

#[test]
fn kill_can_lose_unsynced_writes_deterministically() {
    let app = temp_app(
        "unsynced_kill",
        r#"
effect Net { ping() -> text! }
saved v = 0
state saw_on_boot = -1

fn ping() {
  Net.ping() else { return }
}

screen Home() {
  on open { if v == 0 { v = 1 } }
  column {
    text("{v}")
    button("Ping") { ping() }
  }
}

fn main() {
  saw_on_boot = v
  open(Home())
}

always "on open saved survives kill" {
  check(saw_on_boot != 0)
}

test "saves on open then pings" {
  answer(Net.ping, "ok")
  open(Home())
  press("Ping")
}
"#,
    );
    let a = run_sim(&app, &["--runs", "80", "--time", "0", "--seed", "1"]);
    let b = run_sim(&app, &["--runs", "80", "--time", "0", "--seed", "1"]);
    assert!(!a.status.success(), "expected unsynced kill fault");
    assert_eq!(a.stdout, b.stdout, "unsynced kill must be deterministic");
    let text = String::from_utf8_lossy(&a.stdout);
    assert!(
        text.contains("unsynced writes lost"),
        "expected unsynced writes lost step, got:\n{text}"
    );
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dst = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dst);
        } else {
            fs::copy(entry.path(), dst).unwrap();
        }
    }
}

#[test]
fn sim_uses_only_test_environment_values() {
    let path = temp_app(
        "environment",
        r#"
env SIM_HOST: text
test env SIM_HOST = "test.in.example"
state wrong = false
always "uses test host" { check(!wrong) }
test "host" { wrong = SIM_HOST != "test.in.example" }
"#,
    );
    let output = || {
        Command::new(env!("CARGO_BIN_EXE_drip"))
            .arg("sim")
            .arg(&path)
            .args(["--runs", "1"])
            .env("SIM_HOST", "process.in.example")
            .output()
            .unwrap()
    };
    fs::write(path.with_file_name(".env"), "SIM_HOST=file.in.example\n").unwrap();
    let out = output();
    assert!(out.status.success(), "{out:?}");
    fs::write(
        &path,
        "env SIM_HOST: text\ntest \"missing\" { check(true) }\n",
    )
    .unwrap();
    let out = output();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("test env SIM_HOST"),
        "{out:?}"
    );
    assert!(!err.contains("in.example"), "{err}");
}

#[test]
fn sim_runs_memory_warnings_and_computed_plugin_bounds_across_starts() {
    let path = temp_app(
        "limits",
        r#"
use wire
memory 64 MB
settings wire { tag: "chosen" }
saved ready = false
state rows: [int] = []
state warned = false
state finished = false
on Memory.high { m => warned = m.limit == 33554432 && m.used > 0 }
fn probe(n: int, tag: text) -> bool {
  Wire.send(n: n, tag: tag) == "10 chosen"
}
always "reached the end" { check(!finished) }
test "limits" {
  earlier {
    ready = Memory.used() >= 0 && probe(20, "x")
  }
  Memory.limit(32 MB)
  Memory.warn_at(1%)
  var all: [int] = []
  for i in 0..50000 { all.push(i) }
  rows = all
  wait(1ms)
  finished = ready && warned && Memory.used() > 0 && probe(20, "x")
}
"#,
    );
    let plugins = path.parent().unwrap().join("plugins");
    fs::create_dir(&plugins).unwrap();
    fs::write(
        plugins.join("wire.drip"),
        r#"
pub settings {
  /// Tries.
  n: int = 3 from 1 to 10
  /// Tag.
  tag: text = "default" from 3 to 12
}
pub effect Wire { send(n: int = settings.n, tag: text = settings.tag) -> text }
test answer Wire { send(n: int, tag: text) -> text { "{n} {tag}" } }
"#,
    )
    .unwrap();
    // A deliberate fault proves that neither start silently stopped at an unanswered call.
    let out = run_sim(&path, &["--runs", "1", "--seed", "1"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success() && text.contains("fault always:") && text.contains("reached the end"),
        "{out:?}"
    );
}

#[test]
fn sim_runs_key_view_without_faults() {
    let path = temp_app(
        "key_view",
        r#"
type Row { key id: int, rev: int }
state opens = 0
state phase = 0
state rows = [Row { id: 1, rev: 0 }, Row { id: 2, rev: 0 }]

view Card(tag: text) {
  state count = 0
  on open { opens += 1 }
  row {
    text("{tag}:{count}")
    button("Bump {tag}") { count += 1 }
  }
}

screen Home() {
  column {
    button("Switch") { phase += 1 }
    button("ResetRow") { rows[0].rev += 1 }
    key(phase) {
      Card("main")
    }
    for r in rows {
      key(r.rev) {
        Card("r{r.id}")
      }
    }
  }
}

fn main() { open(Home()) }

always "opens matches resets" { check(opens >= 3) }

test "key resets under sim" {
  open(Home())
  check(shows("main:0") && shows("r1:0") && shows("r2:0"))
  press("Bump main")
  press("Bump r1")
  press("Bump r2")
  check(shows("main:1") && shows("r1:1") && shows("r2:1"))
  press("Switch")
  check(shows("main:0") && shows("r1:1") && shows("r2:1"))
  press("ResetRow")
  check(shows("main:0") && shows("r1:0") && shows("r2:1"))
}
"#,
    );
    let out = run_sim(&path, &["--seed", "7", "--runs", "15"]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("no faults"), "{text}");
}
