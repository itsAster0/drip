use std::path::PathBuf;
use std::process::Command;

/// Runs `drip` in a folder of its own that has these files.
fn drip(test: &str, files: &[(&str, &str)], args: &[&str]) -> (PathBuf, i32, String) {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(folder.join("plugins")).unwrap();
    std::fs::create_dir_all(folder.join("texts")).unwrap();
    for (name, source) in files {
        std::fs::write(folder.join(name), source).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(args)
        .current_dir(&folder)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr]
        .map(|bytes| String::from_utf8(bytes).unwrap())
        .concat();
    (folder, out.status.code().unwrap(), text)
}

const GOOD: &str = "let a = 1\n";
const UGLY: &str = "let   a=1";
const BAD: &str = "let = 1\n";

#[test]
fn fmt_writes_only_what_changes() {
    let files = [("good.drip", GOOD), ("ugly.drip", UGLY), ("bad.drip", BAD)];
    let (folder, code, text) = drip(
        "fmt",
        &files,
        &["fmt", "good.drip", "ugly.drip", "bad.drip"],
    );
    assert_eq!(code, 1);
    assert!(
        text.starts_with("Formatted ugly.drip\nbad.drip:1:5: "),
        "{text}"
    );
    let read = |name| std::fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(
        [read("good.drip"), read("ugly.drip"), read("bad.drip")],
        [GOOD, GOOD, BAD]
    );
}

#[test]
fn fmt_check_changes_nothing() {
    let files = [("good.drip", GOOD), ("ugly.drip", UGLY)];
    let (folder, code, text) = drip(
        "fmt-check",
        &files,
        &["fmt", "good.drip", "ugly.drip", "--check"],
    );
    assert_eq!((code, text.as_str()), (1, "ugly.drip isn't formatted\n"));
    assert_eq!(
        std::fs::read_to_string(folder.join("ugly.drip")).unwrap(),
        UGLY
    );
    assert_eq!(
        drip("fmt-check", &files, &["fmt", "--check", "good.drip"]).1,
        0
    );
}

/// An app with a mistake in one file, a plugin, and a file that it uses.
const HOME: &str =
    "use stops\nuse http\nneeds Http(\"a.com\")\n\nfn f() -> int { stops.totl(2) }\n";
const STOPS: &str = "pub fn total(n: int) -> int { n * 2 }\n";
const HTTP: &str = "pub effect Http(host: text) {\n  get(url: text) -> text!\n}\n";

fn app() -> [(&'static str, &'static str); 3] {
    [
        ("home.drip", HOME),
        ("stops.drip", STOPS),
        ("plugins/http.drip", HTTP),
    ]
}

#[test]
fn check_finds_the_files_that_are_used() {
    let (_, code, text) = drip("check", &app(), &["check", "home.drip"]);
    assert_eq!(code, 1);
    assert_eq!(
        text,
        "home.drip:5:23: E006: There is no `totl` in `stops`\n  \
         5 | fn f() -> int { stops.totl(2) }\n    \
         |                       ^^^^\n  \
         Fix: write `stops.total`\n\n"
    );
    let (_, code, text) = drip("check", &app(), &["check", "stops.drip"]);
    assert_eq!((code, text.as_str()), (0, "1 file checked, no mistakes\n"));
    let (_, code, text) = drip("check", &app(), &["check", "stops.drip", "none.drip"]);
    assert!(code == 1 && text.starts_with("none.drip: "), "{text}");
}

#[test]
fn a_file_that_cannot_be_read_does_not_hide_the_others() {
    let files = [("bad.drip", BAD), ("good.drip", GOOD), ("home.drip", HOME)];
    let args = ["check", "bad.drip", "good.drip", "home.drip"];
    let (_, code, text) = drip("check-bad", &files, &args);
    assert_eq!(code, 1);
    assert!(text.contains("bad.drip:1:5: E001: "), "{text}");
    assert!(text.contains("home.drip:1:5: E002: "), "{text}");
    assert!(!text.contains("good.drip"), "{text}");
}

#[test]
fn a_warning_builds_all_the_same() {
    let files = [("a.drip", "look card.big { pad: 4 }\n")];
    let (_, code, text) = drip("warning", &files, &["check", "a.drip"]);
    assert_eq!(code, 0);
    assert!(
        text.contains("warning W03") && text.contains("1 file checked, 1 warning"),
        "{text}"
    );
}

#[test]
fn check_gives_everything_as_json() {
    let (_, code, text) = drip("json", &app(), &["check", "home.drip", "--json"]);
    assert_eq!(code, 1);
    let place = "\"file\":\"home.drip\",\"line\":5,\"column\":23,\"end_line\":5,\"end_column\":27";
    let expected = format!(
        "{{\"good\":false,\"messages\":[\n{{\"code\":\"E006\",\"warning\":false,{place},\
         \"message\":\"There is no `totl` in `stops`\",\"fix\":\"write `stops.total`\",\
         \"edits\":[{{{place},\"text\":\"total\"}}],\"notes\":[]}}\n]}}\n"
    );
    assert_eq!(text, expected);
    let (_, code, text) = drip("json", &app(), &["check", "stops.drip", "--json"]);
    assert_eq!(
        (code, text.as_str()),
        (0, "{\"good\":true,\"messages\":[\n\n]}\n")
    );
}

#[test]
fn fix_changes_what_has_one_right_answer() {
    let (folder, code, text) = drip("fix", &app(), &["fix", "home.drip"]);
    assert_eq!(
        (code, text.as_str()),
        (0, "Changed home.drip\nNo mistakes left\n")
    );
    let read = |name| std::fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(read("home.drip"), HOME.replace("totl", "total"));
    assert_eq!(
        (read("stops.drip"), read("plugins/http.drip")),
        (STOPS.into(), HTTP.into())
    );

    let files = [("a.drip", "fn f() -> int { \"a\" }\n")];
    let (_, code, text) = drip("fix-none", &files, &["fix", "a.drip"]);
    assert_eq!(
        (code, text.as_str()),
        (1, "1 mistake left, which `drip check` shows\n")
    );
}

#[test]
fn at_answers_for_one_place() {
    let files = [(
        "a.drip",
        "let size = 3\nlet name = \"a\"\nfn f() -> int {  }\n",
    )];
    let (_, code, text) = drip("at", &files, &["at", "a.drip:3:17", "--json"]);
    assert_eq!(code, 0);
    assert!(
        text.starts_with("{\"wants\":\"int\",\"may_pause\":true,\"may_change_state\":true,\"why\":null,\"names\":[")
            && text.contains("{\"name\":\"size\",\"type\":\"int\",\"kind\":\"let\"}")
            && !text.contains("\"name\":\"name\""),
        "{text}"
    );
    for (place, code) in [
        ("a.drip:9:1", 1),
        ("a.drip:0:0", 1),
        ("a.drip:1:99", 1),
        ("a.drip", 2),
    ] {
        assert_eq!(drip("at", &files, &["at", place]).1, code, "{place}");
    }
}

#[test]
fn explain_shows_both_sides() {
    let (_, code, text) = drip("explain", &[], &["explain", "e046"]);
    assert_eq!(code, 0);
    assert_eq!(
        text,
        "E046 Outside a loop\n\n\
         `break` and `continue` belong to the loop around them. `return` ends a function.\n\n\
         Wrong:\n  fn f(x: int) { if x == 1 { break } }\n\n\
         Right:\n  fn f(xs: [int]) { for x in xs { if x == 1 { break } } }\n"
    );
    let (_, code, text) = drip("explain", &[], &["explain", "E999"]);
    assert_eq!(code, 2);
    assert!(
        text.contains("There is no code `E999`") && text.contains("  E013 "),
        "{text}"
    );
}

#[test]
fn a_wrong_command_shows_how_to_use_it() {
    for args in [
        &["fmt"][..],
        &["build", "a.drip"],
        &["run", "a.drip", "b.drip"],
        &["check", "--check", "a.drip"],
        &["fix", "--json", "a.drip"],
        &["explain"],
    ] {
        let (_, code, text) = drip("usage", &[], args);
        assert_eq!(code, 2);
        assert!(text.contains(&format!("Usage: drip {}", args[0])), "{text}");
    }
    let (_, code, text) = drip("usage", &[], &["at", "a.drip:x:1"]);
    assert_eq!(code, 2);
    assert!(
        text.contains("write a place such as `main.drip:12:7`"),
        "{text}"
    );
}

const SUMS: &str = r#"use other

fn main() -> [int] { [1, other.double(2)] }

fn broken(n: int) -> int { [1][n] }

fn low(n: int) -> int! { if n < 3 { fail("Too low") } else { n } }

type Login { user: text, password: private text }

screen Home() { source n: int = low(5) }
fn start() { go(Home()) }

test "adds up" { check(1 + 1 == 2) }

test "is wrong" {
  let names = ["a", "b"]
  check(names.len == 2)
  check(names == ["a"])
}

test "hides what is private" {
  let login = Login { user: "me", password: "hunter2" }
  check([login] == [])
}

test "is only false" {
  let names = ["a"]
  check(names.has("b"))
}

test "breaks" { check(broken(3) == 1) }

test "ends with an error" {
  let n = low(1) else fail
  check(n == 1)
}

test "needs a screen" { start() }
"#;

const OTHER: &str = r#"pub fn double(n: int) -> int { n * 2 }
test "is not one of ours" { check(false) }
"#;

#[test]
fn run_prints_what_main_gives() {
    let files = [("sums.drip", SUMS), ("other.drip", OTHER)];
    assert_eq!(drip("run", &files, &["run", "sums.drip"]).1, 0);
    assert_eq!(drip("run", &files, &["run", "sums.drip"]).2, "[1, 4]\n");
    let maybe = "fn main() -> [int: num?] { [1: 2.5, 2: nil] }\n";
    let files = [("maybe.drip", maybe), ("other.drip", OTHER)];
    assert_eq!(
        drip("run", &files, &["run", "maybe.drip"]).2,
        "[1: 2.5, 2: nil]\n"
    );
    let (_, code, text) = drip("run", &files, &["run", "other.drip"]);
    assert_eq!(code, 1);
    assert!(text.contains("has no `fn main()`"), "{text}");
}

#[test]
fn run_says_what_went_wrong() {
    let fails = "fn main() -> int! { fail(\"No signal\") }\n";
    let breaks = "fn main() -> int { let xs = [1]  return xs[1] }\n";
    let files = [("fails.drip", fails), ("breaks.drip", breaks)];
    let (_, code, text) = drip("run-wrong", &files, &["run", "fails.drip"]);
    assert_eq!((code, &*text), (1, "It failed: No signal\n"));
    let (_, code, text) = drip("run-wrong", &files, &["run", "breaks.drip"]);
    let want = "\
breaks.drip:1:41: There is no item at this place of a list
  1 | fn main() -> int { let xs = [1]  return xs[1] }
    |                                         ^^^^^
  in `main`
";
    assert_eq!((code, &*text), (1, want));
}

/// `drip check` can't see this loop, because the change is in another function, and reading `old` keeps `all` shared.
/// A loop without an end still ran too long.
#[test]
fn a_run_that_copies_too_much_shows_the_change() {
    let copies = "state all: [int] = []\nfn add(n: int) {\n  let old = all\n  if old.len == n { all.push(n) }\n}\n\
                  fn main() { for i in 0..60000 { add(i) } }\n";
    let turns = "fn main() { var n = 0  while n >= 0 { n = 1 - n } }\n";
    let files = [("copies.drip", copies), ("turns.drip", turns)];
    let (_, code, text) = drip("run-copies", &files, &["run", "copies.drip"]);
    let want = "\
copies.drip:4:21: It copied a list or map again and again, until an event may copy no more
  4 |   if old.len == n { all.push(n) }
    |                     ^^^^^^^^^^^
  Fix: change a `var`, and put it back once after the loop. `drip explain W08` shows how
";
    assert_eq!(code, 1, "{text}");
    assert!(text.starts_with(want), "{text}");
    let (_, code, text) = drip("run-copies", &files, &["run", "turns.drip"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("It ran for too long"), "{text}");
}

/// `deep` stays a call, and `half` is built into it.
#[test]
fn a_bug_shows_when_something_else_ends_well_after_it() {
    let script = "state n = 0\non change(n) { check_in([1], n) }\non change(n) { }\n\
                  fn check_in(all: [int], at: int) { seen = all[at] }\nstate seen = 0\n\
                  fn main() { n = 5 }\n";
    let (_, code, text) = drip("bug-first", &[("a.drip", script)], &["run", "a.drip"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("a.drip:4:"), "{text}");
}

/// `sum` calls itself, so it isn't built in, and only the value knows which function it calls.
#[test]
fn a_function_that_is_a_value_is_told_by_its_name() {
    let text = "\
fn tenth(n: int) -> int { div(10, n) }
fn sum(f: (int) -> int, n: int) -> int {
  let one = f(n)
  return one + sum(f, n - 1)
}
fn main() -> int { sum(tenth, 1) }
fn many(n: int) -> int {
  var all = 0
  for i in 0..n { all += i % 7 }
  return all
}
fn twice(f: (int) -> int, n: int) -> int { if n == 0 { 0 } else { f(3000) + twice(f, n - 1) } }
test \"it\" { check(twice(many, 2) > 0) }
";
    let (_, code, shown) = drip("run-values", &[("a.drip", text)], &["run", "a.drip"]);
    let want = "\
a.drip:1:27: Something was divided by zero
  1 | fn tenth(n: int) -> int { div(10, n) }
    |                           ^^^^^^^^^^
  in `tenth`
  called at a.drip:3 in `sum`
  called at a.drip:4 in `sum`
  called at a.drip:6 in `main`
";
    assert_eq!((code, &*shown), (1, want));

    let args = ["profile", "a.drip", "it"];
    let (_, code, shown) = drip("profile-values", &[("a.drip", text)], &args);
    assert_eq!(code, 0, "{shown}");
    let line = shown.lines().find(|it| it.contains("  a.drip:9  "));
    assert!(line.unwrap().contains("  6000 times  "), "{shown}");
}

#[test]
fn a_test_tells_what_is_cut_off_on_other_phones() {
    let text = "\
screen Home() {
  column(height: .fill) {
    text(\"Top\")
    box(height: 600) { }
    text(\"Never seen\")
    box {
      tap { log(\"sent\") }
      text(\"Send\")
    }
  }
}
screen Long() {
  scroll {
    box(height: 2000) { }
    text(\"Far down\")
  }
}
screen Side() {
  box(width: 330) {
    tap { log(\"sent\") }
    text(\"Wide\")
  }
}
screen Drawer() {
  stack(height: .fill) {
    box(move_x: 0 - 300, height: 900) { text(\"Menu\") }
  }
}
fn main() { open(Home()) }
test \"home\" { open(Home()) }
test \"long\" { open(Long()) }
test \"side\" { open(Side()) }
test \"drawer\" { open(Drawer()) }
";
    let (_, code, shown) = drip("run-cut", &[("a.drip", text)], &["test", "a.drip"]);
    let want = "\
passed: home
passed: long
passed: side
passed: drawer
Cut off on a small phone (320x640), and nothing scrolls there:
  a.drip:6   \"Send\", 20 units below the window, in \"home\"
  a.drip:19  \"Wide\", 10 units beside the window, in \"side\"
Put a `scroll` around it, or let one part take the room that is left with `height: .fill`
4 tests: 4 passed
";
    assert_eq!((code, &*shown), (0, want));
    let (_, code, shown) = drip("show-cut", &[("a.drip", text)], &["show", "a.drip"]);
    assert_eq!(code, 0);
    assert!(shown.contains("Cut off on a small phone"), "{shown}");
}

#[test]
fn a_bug_shows_its_callers() {
    let deep = "\
fn main() -> int {
  return deep(3)
}
fn deep(n: int) -> int {
  if n > 0 { return deep(n - 1) }
  return half(n)
}
fn half(n: int) -> int { div(1, n) }
";
    let forever = "fn main() -> int { again(1) }\nfn again(n: int) -> int { again(n + 1) + 1 }\n";
    let files = [("deep.drip", deep), ("forever.drip", forever)];
    let (_, code, text) = drip("run-callers", &files, &["run", "deep.drip"]);
    let want = "\
deep.drip:8:26: Something was divided by zero
  8 | fn half(n: int) -> int { div(1, n) }
    |                          ^^^^^^^^^
  in `half`
  called at deep.drip:6 in `deep`
  called at deep.drip:5 in `deep`
  called at deep.drip:5 in `deep`
  called at deep.drip:5 in `deep`
  called at deep.drip:2 in `main`
";
    assert_eq!((code, &*text), (1, want));
    let (_, code, text) = drip("run-callers", &files, &["run", "forever.drip"]);
    assert_eq!(code, 1);
    assert!(
        text.contains(": Too many functions called each other\n"),
        "{text}"
    );
    assert_eq!(
        text.matches("  called at forever.drip:2 in `again`\n")
            .count(),
        8
    );
    assert!(text.ends_with("  ..\n"), "{text}");
}

/// Both sides look the same then, so the message says why they aren't.
#[test]
fn test_says_that_records_are_different_ones() {
    let text = "type Stop { name: text }\n\ntest \"a copy\" {\n  let a = Stop { name: \"A\" }\n  \
                let b = Stop { ..a }\n  check(a == b)\n}\n\ntest \"itself\" {\n  let a = Stop { name: \"A\" }\n  \
                check(a != a)\n}\n";
    let (_, code, text) = drip("same", &[("same.drip", text)], &["test", "same.drip"]);
    assert_eq!(code, 1);
    let note = "  Right: Stop { name: \"A\" }\n  These are different records with the same fields. `==` asks if it is the same record\nfailed: itself\n";
    assert!(text.contains(note), "{text}");
    assert_eq!(text.matches("different records").count(), 1, "{text}");
}

/// A release keeps the lines in a file. What the phone tells of a bug then shows the same as here, without the sources.
#[test]
fn bug_shows_the_lines_of_a_release() {
    let text =
        "fn main() -> int { last([1]) }\nfn last(list: [int]) -> int {\n  list[list.len]\n}\n";
    let source = [drip_compiler::Source {
        name: "app",
        text,
        plugin: false,
    }];
    let app = drip_compiler::check(&source).app.unwrap();
    let main = app.decls.iter().position(|it| it.name == "main").unwrap();
    let built = drip_compiler::build(&app, &[main]).unwrap_or_else(|_| panic!("it builds"));
    let limits = drip_vm::Limits {
        steps: 100,
        depth: 10,
        copies: 100,
        bytes: 1 << 16,
        event: 1 << 13,
    };
    let func = *built.runs[0].func.as_ref().unwrap();
    let mut vm = drip_vm::Vm::new(built.module.clone(), limits);
    let report = vm.run(func, &[]).unwrap_err().to_string();
    let lines = built.lines(&[("app.drip", text)]).encode();

    let (folder, code, shown) = drip("bug", &[("app.drip", text)], &["run", "app.drip"]);
    assert_eq!(code, 1);
    std::fs::write(folder.join("lines"), lines).unwrap();
    let (_, code, text) = drip("bug", &[], &["bug", "lines", &report]);
    assert_eq!((code, text), (0, shown));
    let (_, code, text) = drip("bug", &[], &["bug", "app.drip", &report]);
    let want = "app.drip isn't a file with the lines of a release\n";
    assert_eq!((code, &*text), (1, want));
    let (_, code, text) = drip("bug", &[], &["bug", "lines", "it broke"]);
    let want = "`it broke` isn't what a phone tells of a bug, such as `Range 12:34 7:5`\n";
    assert_eq!((code, &*text), (1, want));
}

#[test]
fn a_failed_private_check_shows_neither_side() {
    let files = [
        (
            "app.drip",
            r#"use codes
test "a private result" {
  check(codes.is_code("1234"))
  check(codes.secret().codes().count(n => n == 55) == 2)
}
test "no values" { check(codes.secret() == codes.guess() || 3 == 4) }
"#,
        ),
        (
            "codes.drip",
            r#"pub fn secret() -> private text { "7317" }
pub fn guess() -> text { "9086" }
pub fn is_code(code: private text) -> private bool {
  code.codes().count(n => n >= 48 && n <= 57) == 4
}
"#,
        ),
    ];
    let (_, code, text) = drip("private-check", &files, &["test", "app.drip"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("passed: a private result"), "{text}");
    assert!(
        text.contains("Left:  private") && text.contains("Right: private"),
        "{text}"
    );
    assert!(
        text.contains("Left:  3") && text.contains("Right: 4"),
        "{text}"
    );
    assert!(!text.contains("7317") && !text.contains("9086"), "{text}");
}

#[test]
fn test_shows_the_line_and_both_sides() {
    let files = [("sums.drip", SUMS), ("other.drip", OTHER)];
    let (_, code, text) = drip("test", &files, &["test", "sums.drip"]);
    let want = r#"passed: adds up
failed: is wrong
sums.drip:19:3: This is false
  19 |   check(names == ["a"])
     |   ^^^^^^^^^^^^^^^^^^^^^
  Left:  ["a", "b"]
  Right: ["a"]
failed: hides what is private
sums.drip:24:3: This is false
  24 |   check([login] == [])
     |   ^^^^^^^^^^^^^^^^^^^^
  Left:  [Login { user: "me", password: private }]
  Right: []
failed: is only false
sums.drip:29:3: This is false
  29 |   check(names.has("b"))
     |   ^^^^^^^^^^^^^^^^^^^^^
failed: breaks
sums.drip:5:28: There is no item at this place of a list
  5 | fn broken(n: int) -> int { [1][n] }
    |                            ^^^^^^
  in `broken`
  called at sums.drip:32 in `breaks`
failed: ends with an error
sums.drip:35:18: It ended with an error: Too low
  35 |   let n = low(1) else fail
     |                  ^^^^^^^^^
can't run yet: needs a screen
sums.drip:11:17: E100: Sources in a view can't run yet
  11 | screen Home() { source n: int = low(5) }
     |                 ^^^^^^^^^^^^^^^^^^^^^^
7 tests: 1 passed, 5 failed, 1 can't run yet
"#;
    assert_eq!((code, &*text), (1, want));
}

/// The same words as from `drip test`, also for what no test needs, and it's no mistake.
#[test]
fn log_and_span_go_to_the_console() {
    let text = "\
fn slow() -> int { wait(3s)  return 7 }
fn main() -> int {
  log(\"begins\")
  return span(\"adding\") { 3 + 4 }
}
test \"it is slow\" {
  let got = span(\"slow\") { slow() }
  log(\"got {got}\")
  check(got == 8)
}
";
    let files = [("log.drip", text)];
    let (_, code, shown) = drip("log", &files, &["run", "log.drip"]);
    assert_eq!(code, 0, "{shown}");
    // The value alone goes to the output, which stands first here.
    assert!(
        shown.starts_with("7\nlog: begins\nspan: adding took ") && shown.ends_with(" ms\n"),
        "{shown}"
    );
    // The time of a test is made up, and counts as well.
    let (_, code, shown) = drip("log", &files, &["test", "log.drip"]);
    assert_eq!(code, 1, "{shown}");
    assert!(
        shown.ends_with("span: slow took 3.0 s\nlog: got 7\n"),
        "{shown}"
    );
}

#[test]
fn canvas_undrawable_number_logs_once_in_drip_run() {
    let text = r#"
screen Home() {
  canvas("Chart", width: 100, height: 100) { w, h =>
    let bad = 0.0 / 0.0
    return [line(bad, 0, w, h, .accent), circle(10, 10, 5, fill: .accent)]
  }
}
fn main() { go(Home()) }
"#;
    let files = [("chart.drip", text)];
    let (_, code, shown) = drip("canvas-bad", &files, &["run", "chart.drip"]);
    assert_eq!(code, 0, "{shown}");
    let logs: Vec<_> = shown
        .lines()
        .filter(|l| l.starts_with("log:") && l.contains("canvas"))
        .collect();
    assert_eq!(
        logs.len(),
        1,
        "expected 1 canvas warning log, got:\n{shown}"
    );
}

#[test]
fn check_says_what_cannot_run_yet() {
    let files = [
        (
            "a.drip",
            "use b\nfn load() -> int! { 1 }\nview V() { source n: int = load() }\nfn twice(n: int) -> int { b.double(n) }\n\
             test \"it shows\" { open(b.Home()) }\n",
        ),
        (
            "b.drip",
            "pub fn double(n: int) -> int { n * 2 }\nfn load() -> int! { 1 }\npub screen Home() { source n: int = load() }\nview Unused() { source n: int = load() }\n",
        ),
    ];
    let (_, code, text) = drip("check-later", &files, &["check", "a.drip"]);
    let want = "\
a.drip:3:12: E100: Sources in a view can't run yet
  3 | view V() { source n: int = load() }
    |            ^^^^^^^^^^^^^^^^^^^^^^

b.drip:3:21: E100: Sources in a view can't run yet
  3 | pub screen Home() { source n: int = load() }
    |                     ^^^^^^^^^^^^^^^^^^^^^^
";
    assert_eq!(code, 1, "{text}");
    assert!(!text.contains("no mistakes"), "{text}");
    for part in want.trim_end().split("\n\n") {
        assert!(text.contains(part), "{text}");
    }
    let (_, code, text) = drip("check-later", &files, &["check", "a.drip", "--json"]);
    assert_eq!(code, 1);
    assert!(
        text.starts_with("{\"good\":false,")
            && text.contains("\"code\":\"E100\",\"warning\":false"),
        "{text}"
    );
    // One that never ends is a mistake.
    let deep = [(
        "deep.drip",
        "fn deep<T>(x: T, n: int) -> int { if n == 0 { 0 } else { deep([x], n - 1) } }\nfn f() -> int { deep(1, 3) }\n",
    )];
    let (_, code, text) = drip("check-deep", &deep, &["check", "deep.drip"]);
    assert!(code == 1 && text.contains("E101"), "{text}");
}

/// The time of a test is made up: an hour takes none, and one that waits without an end stops.
#[test]
fn waiting_in_a_test_takes_no_time() {
    let text = "test \"an hour\" { wait(1h) }\ntest \"always\" { while true { wait(1h) } }\n";
    let (_, code, text) = drip("waiting", &[("a.drip", text)], &["test", "a.drip"]);
    assert_eq!(code, 1);
    assert!(
        text.contains("passed: an hour")
            && text.contains("failed: always")
            && text.contains("It waited 1000000 times and still didn't end"),
        "{text}"
    );
}

#[test]
fn clock_move_over_years_with_every_explains_what_to_do() {
    let text = r#"
state ticks = 0
state shown = 0
on every(10s) { ticks += 1 }
screen Home() {
  on every(10s) { shown += 1 }
  text("{shown}")
}
test "file every hits limit" {
  Clock.move(56 * 365d)
}
test "fixed time with answer works" {
  answer(Clock.now, Clock.epoch() + 56 * 365d)
  check(Clock.now() == Clock.epoch() + 56 * 365d)
}
"#;
    let (_, code, out) = drip("clock-years-file", &[("a.drip", text)], &["test", "a.drip"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("passed: fixed time with answer works")
            && out.contains("failed: file every hits limit")
            && out.contains("It waited 1000000 times during `Clock.move(20440d)` because an `on every` runs on each tick")
            && out.contains("Move the clock before opening the screen with `on every`, use `answer(Clock.now, ..)`"),
        "{out}"
    );

    let screen_only = r#"
state shown = 0
screen Home() {
  on every(10s) { shown += 1 }
  text("{shown}")
}
test "move before opening screen works in one step" {
  Clock.move(56 * 365d)
  open(Home())
  check(Clock.now() == Clock.epoch() + 56 * 365d)
  Clock.move(30s)
  check(shown == 3)
}
test "screen every hits limit" {
  open(Home())
  Clock.move(56 * 365d)
}
"#;
    let (_, code, out) = drip(
        "clock-years-screen",
        &[("a.drip", screen_only)],
        &["test", "a.drip"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("passed: move before opening screen works in one step")
            && out.contains("failed: screen every hits limit")
            && out.contains("It waited 1000000 times during `Clock.move(20440d)` because an `on every` runs on each tick")
            && out.contains("Move the clock before opening the screen with `on every`, use `answer(Clock.now, ..)`"),
        "{out}"
    );
}

/// A bug in an event of a test is shown with its line and what called it. An `else undo` outside of one says what to do.
/// A phone draws after a press, so what comes to the screen then has begun when time goes on, also when the test doesn't look.
#[test]
fn what_a_press_brings_begins_before_time_goes_on() {
    let text = "state turns = 0
state is_open = false
view Turns() { on every(1s) { turns += 1 } }
screen Home() {
  if is_open { Turns() }
  button(\"Go\") { is_open = !is_open }
}
test \"a wait\" {
  open(Home())
  press(\"Go\")
  wait(10s)
  check(turns == 10)
  press(\"Go\")
  Clock.move(10s)
  check(turns == 10)
  press(\"Go\")
  Clock.move(5s)
  check(turns == 15)
}
";
    let (_, code, text) = drip("turns", &[("app.drip", text)], &["test", "app.drip"]);
    assert_eq!((code, &*text), (0, "passed: a wait\n1 test: 1 passed\n"));
}

#[test]
fn events_of_a_test() {
    let text = r#"state n = 0
fn send() -> nil! { wait(1s) }
fn save() {
  n += 1
  send() else undo
}
fn last(list: [int]) -> int { list[list.len] }
test "an undo" {
  answer(send, fail("no"))
  check(!event { save() })
  check(n == 0)
}
on change(n) { }
test "a bug" {
  event {
    n = 1
    wait(1s)
    n = 2
    n = last([1])
  }
  Clock.move(1s)
}
test "an undo of its own" {
  answer(send, fail("no"))
  save()
}
"#;
    let (_, code, text) = drip("events", &[("a.drip", text)], &["test", "a.drip"]);
    let want = r#"passed: an undo
failed: a bug
a.drip:7:31: There is no item at this place of a list
  7 | fn last(list: [int]) -> int { list[list.len] }
    |                               ^^^^^^^^^^^^^^
  in `last`
  called at a.drip:19 in `a bug`
failed: an undo of its own
An `else undo` stopped it, its scope closed, or what a `wait(until: ..)` waits for never came true. Write `event { }` around the call, as for a tap
  What was asked for, by the time in the test:
    0s  send()  answered at once
3 tests: 1 passed, 2 failed
"#;
    assert_eq!((code, &*text), (1, want));
}

#[test]
fn the_example_passes_its_tests() {
    let attendance = include_str!("../../../docs/examples/attendance.drip");
    let vtop = include_str!("../../drip-compiler/tests/plugins/vtop.drip");
    let http = include_str!("../../drip-compiler/tests/plugins/http.drip");
    let files = [
        ("attendance.drip", attendance),
        ("vtop.drip", vtop),
        ("plugins/http.drip", http),
    ];
    let (_, code, text) = drip("example", &files, &["test", "attendance.drip"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.ends_with("4 tests: 4 passed\n"), "{text}");
}

const SHOP: &str = r#"// Everything about the shop.
use http
needs Http("shop.example.com")

/// One thing to buy.
pub type Item {
  key id: int
  /// In cents.
  price: int
  note: text? = nil
}
pub enum BuyError {
  SoldOut "There are none left"
  Other(Error)
}
pub let most = 2 * 5
pub state cart: [Item] = []
pub saved source items: [Item] = fetch() fresh for 6h
let hidden = 1

fn fetch() -> [Item]! {
  let page = Http.get("/items") else fail
  return [Item { id: 1, price: page.status }]
}

/// What all of it costs.
pub fn total(items: [Item]) -> int { items.sum(.price) }

/// Buys it.
/// It leaves the cart.
pub fn buy(item: Item) -> nil!BuyError {
  Http.post("/buy/{item.id}") else fail
  cart = cart.filter(it => it != item)
}

pub fn each(run: (Item) -> nil) { for item in cart { run(item) } }

pub scope Account(key number: text) { pub saved pinned: [int] = [] }

pub view Row(item: Item) { text("{item.price}") }
"#;
const HTTP_PLUGIN: &str = include_str!("../../drip-compiler/tests/plugins/http.drip");

#[test]
fn docs_say_what_a_file_offers() {
    let files = [("shop.drip", SHOP), ("plugins/http.drip", HTTP_PLUGIN)];
    let want = r#"`shop` is a file of the app. Write `use shop` at the top of a file.
Everything about the shop.
It needs Http("shop.example.com")
Its names have the file before them, such as `shop.Item`.

/// One thing to buy.
type Item {
  key id: int
  /// In cents.
  price: int
  note: text? = nil
}

enum BuyError {
  SoldOut "There are none left"
  Other(Error)
}

let most: int = 2 * 5

state cart: [Item]

saved source items: [Item]

/// What all of it costs.
fn total(items: [Item]) -> int

/// Buys it.
/// It leaves the cart.
fn buy(item: Item) -> nil!BuyError  // may pause, may change state, may fail

fn each(run: (Item) -> nil)  // does what `run` does

scope Account(key number: text)

saved pinned: [int]

view Row(item: Item)
"#;
    let (_, code, text) = drip("docs", &files, &["docs", "shop.drip"]);
    assert_eq!((code, text.as_str()), (0, want));
    assert_eq!(drip("docs", &files, &["docs", "shop"]).2, want);

    let want = r#"`http` is a plugin. Write `use http` at the top of a file.
What asking a web server looks like. `http_android` does it, and an app can bring another one.
Its names have the file before them, such as `http.Page`, but not `Http`.

/// `cookies` has what the server wants to hear again, and all that was given with the question. It's for the next question, and for nobody else.
/// `url` is where the answer came from in the end, after the server sent the question on.
type Page { body: text, status: int, cookies: private text = "", url: text = "" }

/// Answer of `Http.request`: when `private_body` is true the body arrives in `secret_body` and stays out of recordings.
/// When `extract_private` names dot-separated JSON paths, those fields are removed from `body` and returned in `secrets`.
type PrivatePage {
  status: int
  body: text = ""
  secret_body: private text = ""
  secrets: private [text: text] = [:]
  cookies: private text = ""
  url: text = ""
}

/// How a form is sent: as most forms are, or in parts, as one that could have files in it (`multipart/form-data`).
enum Send { Plain, Parts }

/// One file in a multipart upload (`multipart/form-data`).
type Part {
  field: text
  name: text
  mime: text
  file: private Image
}

effect Http(host: text) {
  get(
    url: text,
    cookies: private text = "",
    connect: duration = settings.connect,
    wait: duration = settings.wait,
    redirects: int = settings.redirects,
    answer: int = settings.answer,
    headers: private [text: text] = [:],
    query: private [text: text] = [:],
    http_engine: bool = settings.http_engine
  ) -> Page!
  post(
    url: text,
    form: private [text: text] = [:],
    cookies: private text = "",
    connect: duration = settings.connect,
    wait: duration = settings.wait,
    redirects: int = settings.redirects,
    answer: int = settings.answer,
    headers: private [text: text] = [:],
    send: Send = .Plain,
    query: private [text: text] = [:],
    http_engine: bool = settings.http_engine
  ) -> Page!
  /// Sends already encoded JSON as UTF-8.
  post_json(
    url: text,
    body: private text,
    cookies: private text = "",
    connect: duration = settings.connect,
    wait: duration = settings.wait,
    redirects: int = settings.redirects,
    answer: int = settings.answer,
    headers: private [text: text] = [:],
    query: private [text: text] = [:],
    http_engine: bool = settings.http_engine
  ) -> Page!
  /// Sends 1 to 10 files by default with optional text fields as `multipart/form-data`.
  upload(
    url: text,
    files: private [Part],
    form: private [text: text] = [:],
    cookies: private text = "",
    connect: duration = settings.connect,
    wait: duration = settings.send_wait,
    redirects: int = settings.redirects,
    answer: int = settings.answer,
    headers: private [text: text] = [:],
    limit: int = settings.upload,
    query: private [text: text] = [:],
    file_count: int = settings.file_count,
    http_engine: bool = settings.http_engine
  ) -> Page!
  /// Sends one file as the whole request body (`PUT`) with `Content-Type: mime`.
  put(
    url: text,
    file: private Image,
    mime: text,
    cookies: private text = "",
    connect: duration = settings.connect,
    wait: duration = settings.send_wait,
    redirects: int = settings.redirects,
    answer: int = settings.answer,
    headers: private [text: text] = [:],
    limit: int = settings.upload,
    query: private [text: text] = [:],
    http_engine: bool = settings.http_engine
  ) -> Page!
  /// Generic HTTP request supporting private responses and JSON field redaction so secrets never enter Replay.
  request(
    url: text,
    method: text = "GET",
    body: private text = "",
    content_type: text = "",
    cookies: private text = "",
    connect: duration = settings.connect,
    wait: duration = settings.wait,
    redirects: int = settings.redirects,
    answer: int = settings.answer,
    headers: private [text: text] = [:],
    query: private [text: text] = [:],
    private_body: bool = false,
    extract_private: [text] = [],
    http_engine: bool = settings.http_engine
  ) -> PrivatePage!
}  // each call may pause
"#;
    assert_eq!(drip("docs", &files, &["docs", "http"]).2, want);

    let json = drip("docs", &files, &["docs", "shop", "--json"]).2;
    let buy = r#"{"name":"buy","write":"shop.buy","kind":"function","text":"fn buy(item: Item) -> nil!BuyError","about":"Buys it.\nIt leaves the cart.","may_pause":true,"may_change_state":true,"may_fail":true,"calls":[]}"#;
    assert!(json.contains(buy), "{json}");
}

const TABLE: &str = "pub fn row<T>(of: T) -> text made by cells
fn cells(shape: Shape) -> text! {
  if let .Record(fields) = shape.kind {
    return \"return \\\"{fields.map(it => \"\\{of.{it.name}}\").join(\" \")}\\\"\"
  }
  fail(\"only a record has cells\")
}
";

#[test]
fn expand_shows_what_was_made() {
    let app = "use table
type Mark { name: text, grade: int }
type Day { name: text }
fn a(mark: Mark, day: Day) -> text { \"{table.row(mark)}{table.row(day)}\" }
";
    let files = [("app.drip", app), ("plugins/table.drip", TABLE)];
    let mark = "// table.row<app.Mark>
fn row(of: app.Mark) -> text {
  return \"{of.name} {of.grade}\"
}
";
    let day = "// table.row<app.Day>
fn row(of: app.Day) -> text {
  return \"{of.name}\"
}
";
    for name in ["table.row<Mark>", "table.row<app.Mark>"] {
        let (_, code, text) = drip("expand", &files, &["expand", "app.drip", name]);
        assert_eq!((code, text.as_str()), (0, mark));
    }
    for args in [
        &["expand", "app.drip"][..],
        &["expand", "app.drip", "table.row"],
    ] {
        let (_, code, text) = drip("expand", &files, args);
        assert_eq!((code, text), (0, format!("{mark}\n{day}")));
    }
    let (_, code, text) = drip("expand", &files, &["expand", "app.drip", "table.row<int>"]);
    let want = "Nothing was made for `table.row<int>`. There is
  table.row<app.Mark>
  table.row<app.Day>
";
    assert_eq!((code, text.as_str()), (1, want));

    // The code is there too when it's wrong.
    let wrong = TABLE.replace("of.{it.name}", "of.{it.name}s");
    let files = [("app.drip", app), ("plugins/table.drip", &*wrong)];
    let (_, code, text) = drip(
        "expand-bad",
        &files,
        &["expand", "app.drip", "table.row<Day>"],
    );
    assert_eq!(code, 1);
    assert!(text.contains("return \"{of.names}\"\n}\n"), "{text}");
    assert!(text.contains("table.row<app.Day>:2:"), "{text}");

    let files = [("app.drip", GOOD)];
    let (_, code, text) = drip("expand-none", &files, &["expand", "app.drip"]);
    assert_eq!(
        (code, text.as_str()),
        (1, "Nothing in this app is made from a type\n")
    );
}

const FORM: &str = include_str!("../../../plugins/form.drip");
const LINKS: &str = include_str!("../../../plugins/links.drip");
const SAMPLE: &str = include_str!("../../drip-compiler/tests/plugins/sample.drip");

/// A form for a record, a link to a screen and made-up records, each in one line of the app.
const PLAN: &str = "use form.of(Outing) as outing
use links.to(Detail) as detail_link
use sample.of(Outing) as samples

type Outing { place: text, days: int, sure: bool }

state planned: [Outing] = []
state draft = outing.edit(samples.one(2))

fn main() { open(Plan()) }

screen Plan() {
  outing.Form(draft) { new =>
    planned.push(new)
    go(Detail(new.place, days: new.days))
  }
}

screen Detail(place: text, days: int = 1) { text(\"{place} for {days} days\") }

fn follow(link: text) -> text {
  let screen = detail_link.read(link) else err { return err.message }
  go(screen)
  return \"\"
}

test \"a form gives a new record when all of it is right\" {
  open(Plan())
  check(shows(\"Sure\"))
  write(\"Ooty\", by: \"place 2\")
  write(\"two\", by: \"Days\")
  press(\"Save\")
  check(shows(\"Write a whole number, such as 12\") && planned.len == 0)
  write(\"3\", by: \"Days\")
  press(\"Save\")
  check(shows(\"Ooty for 3 days\") && planned.len == 1)
}

test \"a link opens its screen\" {
  open(Plan())
  check(follow(detail_link.write(\"A & B\", days: 2)) == \"\")
  check(shows(\"A & B for 2 days\"))
  check(follow(\"app.Plan?\") == \"this link goes somewhere else\")
}
";

#[test]
fn names_that_a_plugin_adds_work_on_a_screen() {
    let files = [
        ("app.drip", PLAN),
        ("plugins/form.drip", FORM),
        ("plugins/links.drip", LINKS),
        ("plugins/sample.drip", SAMPLE),
    ];
    let run = |args: &[&str]| {
        let (_, code, text) = drip("names", &files, args);
        assert_eq!(code, 0, "{text}");
        text
    };
    let tested = run(&["test", "app.drip"]);
    assert!(tested.contains("2 passed"), "{tested}");
    let checked = run(&["check", "app.drip"]);
    assert!(checked.ends_with("no mistakes\n"), "{checked}");
    assert_eq!(run(&["fmt", "app.drip", "--check"]), "");
    // Who reads `outing` finds the line with it, and this shows what is behind it.
    let made = run(&["expand", "app.drip", "outing"]);
    assert!(
        made.starts_with("// form.of<app.Outing>\n/// An empty draft, with the defaults of the fields\npub fn draft("),
        "{made}"
    );
    assert_eq!(made, run(&["expand", "app.drip", "form.of<Outing>"]));
    assert!(
        run(&["expand", "app.drip", "detail_link"])
            .contains("pub fn read(link: text) -> Screen<nil>!")
    );
}

/// The author of an app sees it at their own line, can have it changed, and can turn it off.
#[test]
fn plugins_warn_about_how_they_are_used() {
    const DATES: &str = "/// The day as a text
pub fn day(pattern: text) -> text checked by year { pattern }

fn year(of: Use) -> [UseWarning] {
  match of.inputs[0].value {
    .Text(\"YYYY\") => [UseWarning { code: 1, input: \"pattern\", message: \"This is the year of the week\", write: \"\\\"yyyy\\\"\" }]
    _ => []
  }
}
";
    let page = "use dates\n\nfn title() -> text { dates.day(\"YYYY\") }\n";
    let files = [("page.drip", page), ("plugins/dates.drip", DATES)];
    let (_, code, text) = drip("warns", &files, &["check", "page.drip"]);
    let want = "page.drip:3:32: warning dates/1: This is the year of the week
  3 | fn title() -> text { dates.day(\"YYYY\") }
    |                                ^^^^^^
  Fix: write `\"yyyy\"`
";
    assert_eq!(code, 0, "{text}");
    assert!(text.starts_with(want), "{text}");
    assert!(text.ends_with("1 warning\n"), "{text}");

    let (_, code, text) = drip("warns-json", &files, &["check", "page.drip", "--json"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("{\"code\":\"dates/1\",\"warning\":true,"),
        "{text}"
    );

    let (folder, code, _) = drip("warns-fix", &files, &["fix", "page.drip"]);
    let fixed = std::fs::read_to_string(folder.join("page.drip")).unwrap();
    assert_eq!((code, fixed), (0, page.replace("YYYY", "yyyy")));

    // `app.drip` decides for all files, also when it has a mistake that is no matter of this one.
    let app = "ignore dates/1 // We want the week.\n\nfn main() -> int { \"\" }\n";
    let files = [("app.drip", app), files[0], files[1]];
    for command in ["check", "fix"] {
        let (folder, code, text) = drip("warns-not", &files, &[command, "page.drip"]);
        let same = std::fs::read_to_string(folder.join("page.drip")).unwrap();
        assert_eq!((code, &*same), (0, page), "{text}");
        assert!(!text.contains("warning"), "{text}");
    }

    let (_, code, text) = drip("warns-explain", &[], &["explain", "dates/1"]);
    assert_eq!(code, 0);
    assert!(text.contains("\n  ignore dates/1\n"), "{text}");
}

/// What was made can have texts for people too.
#[test]
fn texts_of_made_code_are_translated() {
    let plugin = "pub fn head<T>(like: T) -> text made by header
fn header(shape: Shape) -> text { \"return tr(\\\"Table of {shape.name}\\\")\" }
";
    let app = "use table\nfn main() -> text { table.head(1) }\n";
    let files = [("app.drip", app), ("plugins/table.drip", plugin)];
    let (folder, code, text) = drip("expand-texts", &files, &["texts", "app.drip", "hi"]);
    assert_eq!(code, 0, "{text}");
    let written = std::fs::read_to_string(folder.join("texts/hi.txt")).unwrap();
    assert!(written.contains("Table of int"), "{written}");

    // A mistake in a translation is shown in its own file.
    let bad = "Table of int\n  one = Tabelle\n";
    let files = [
        ("app.drip", app),
        ("plugins/table.drip", plugin),
        ("texts/hi.txt", bad),
    ];
    let (_, code, text) = drip("expand-texts-bad", &files, &["check", "app.drip"]);
    assert!(
        code == 1 && text.starts_with("texts/hi.txt:2:3: E092"),
        "{text}"
    );
    assert!(text.contains("one = Tabelle"), "{text}");
}

#[test]
fn docs_need_a_file_that_can_be_read() {
    let files = [
        ("bad.drip", BAD),
        ("wrong.drip", "pub fn f() -> int { \"a\" }\n"),
        ("own.drip", GOOD),
    ];
    let (_, code, text) = drip("docs-bad", &files, &["docs", "bad"]);
    assert!(code == 1 && text.starts_with("bad.drip:1:5: "), "{text}");
    let (_, code, text) = drip("docs-bad", &files, &["docs", "nowhere"]);
    assert_eq!(
        (code, text.as_str()),
        (
            1,
            "There is no `nowhere.drip` here, and none in `plugins`\n"
        )
    );
    // A mistake in a body says nothing about what the file offers.
    assert!(
        drip("docs-bad", &files, &["docs", "wrong"])
            .2
            .ends_with("\n\nfn f() -> int\n")
    );
    assert!(
        drip("docs-bad", &files, &["docs", "own"])
            .2
            .ends_with("Nothing in it is `pub`, so others can't use anything of it.\n")
    );
}

/// A plugin that does the work of an effect is found without a `use`, and so is the pick in `app.drip`.
#[test]
fn two_plugins_for_one_effect_need_a_pick() {
    let does = "use http\nanswer Http\n";
    let mut files = vec![
        (
            "stops.drip",
            "use http\nneeds Http(\"a.com\")\nfn f() { Http.get(\"/\") else { return } }\n",
        ),
        ("plugins/http.drip", HTTP_PLUGIN),
        ("plugins/http_android.drip", does),
        ("plugins/http_other.drip", does),
    ];
    let (_, code, text) = drip("doers-two", &files, &["check", "stops.drip"]);
    let says = "E083: Two plugins do `Http`: `http_android` and `http_other`";
    assert!(code == 1 && text.contains(says), "{text}");
    files.push(("app.drip", "answer Http with http_other\n"));
    let (_, code, text) = drip("doers-picked", &files, &["check", "stops.drip"]);
    // The other one is out of the app.
    let says = "4 files checked (also plugins/http.drip, plugins/http_other.drip, app.drip), no mistakes\n";
    assert_eq!((code, text.as_str()), (0, says));
}

/// The file for a phone, and the one that shows the lines of its bugs.
#[test]
fn build_writes_a_module_that_starts_with_main() {
    let app = "screen Home() { text(\"Hello\") }\nfn main() { open(Home()) }\n";
    let files = [("app.drip", app), ("none.drip", GOOD), ("bad.drip", BAD)];
    let (folder, code, text) = drip("build", &files, &["build", "app.drip", "out/app"]);
    let bytes = std::fs::read(folder.join("out/app")).unwrap();
    assert_eq!(
        (code, text),
        (0, format!("out/app: {} bytes\n", bytes.len()))
    );
    let module = drip_code::decode(&bytes).unwrap();
    assert_eq!(module.starts[0].name, "app.main()");
    let (_, code, text) = drip("build", &[], &["bug", "out/app.lines", "Range 0:0"]);
    assert_eq!(code, 0, "{text}");

    let (folder, code, text) = drip("build", &[], &["build", "none.drip", "out/none"]);
    assert_eq!(code, 1);
    assert!(
        text.starts_with("none.drip has no `fn main()` without inputs"),
        "{text}"
    );
    assert!(!folder.join("out/none").exists());
    let (_, code, text) = drip("build", &[], &["build", "bad.drip", "out/bad"]);
    assert_eq!(code, 1);
    assert!(text.starts_with("bad.drip:1:5: "), "{text}");
}

#[test]
fn the_texts_of_the_translators_belong_to_the_app() {
    let app = "fn main() -> text {\n  Language.use(\"hi\")\n  return tr(\"Save\")\n}\n";
    let good = [("app.drip", app), ("texts/hi.txt", "Save\n  = सेव करें\n")];
    let (_, code, text) = drip("texts", &good, &["run", "app.drip"]);
    assert_eq!((code, &*text), (0, "\"सेव करें\"\n"));
    let bad = [good[0], ("texts/hi.txt", "Save\n  one = सेव करें\n")];
    let want = "texts/hi.txt:2:3: E092: This text has no forms, so nothing asks for `one`";
    for command in ["run", "check", "test"] {
        let (_, code, text) = drip("texts", &bad, &[command, "app.drip"]);
        assert_eq!(code, 1);
        assert!(text.starts_with(want), "{command}: {text}");
    }
}

#[test]
fn texts_writes_what_is_missing() {
    let app = "fn main() -> text { tr(\"{2} files\", one: \"One file\") }\nview A() { text(\"Hello\") }\n";
    let old = "Old\n  = Alt\n{2} files\n  one = Eine Datei\n  other = {2} Dateien\n";
    let files = [("app.drip", app), ("texts/de.txt", old)];
    let (folder, code, text) = drip("texts-writes", &files, &["texts", "app.drip", "pl"]);
    assert_eq!(code, 0, "{text}");
    let read = |name| std::fs::read_to_string(folder.join("texts").join(name)).unwrap();
    assert!(read("de.txt").starts_with(old));
    let polish = read("pl.txt");
    assert!(
        polish.starts_with("{2} files\n  one =\n  few =\n  many =\n\n"),
        "{polish}"
    );
    assert!(text.starts_with("texts/de.txt:1: nothing uses \"Old\" any more\ntexts/de.txt: "));
    // The second time there is nothing left to do.
    let (_, _, text) = drip("texts-writes", &[], &["texts", "app.drip"]);
    assert!(text.contains("texts/pl.txt: 0 added, "), "{text}");
    assert_eq!(read("pl.txt"), polish);
    let (_, code, text) = drip("texts-writes", &[], &["check", "app.drip", "--texts"]);
    assert_eq!(code, 0);
    assert!(
        text.contains("app.drip:2:17: warning W06: This text has no translations"),
        "{text}"
    );
    let (_, code, text) = drip("texts-writes", &[], &["texts", "app.drip", "xx"]);
    assert_eq!(code, 1);
    assert!(
        text.contains("texts/xx.txt: There is no other language `xx`"),
        "{text}"
    );
    let (_, code, _) = drip("texts-none", &files[..1], &["texts", "app.drip"]);
    assert_eq!(code, 1);
}

const TRANSLATED: &str = "fn main() -> text {\n  Language.use(\"de\")\n  let name = \"Asha\"\n  let n = 2\n  \
    return \"{tr(\"Hello {name}\", about: \"greeting\")}{tr(\"{n} files\", one: \"One file\", about: \"in a folder\")}\"\n}\n";

const GERMAN_TEXTS: &str = "Hello {name}\r\n  about greeting\r\n  = Hallo {name}\r\n\r\n\
{n} files\r\n  about in a folder\r\n  one = Eine Datei\r\n  other = {n} Dateien\r\n\r\n\
Quoted \"text\" \\{x\\} \\\\ and \\n line\r\n  = Angeführt \"Wert\" \\{x\\} \\\\ und \\n Zeile\r\n";

#[test]
fn texts_export_and_import_json_round_trip() {
    let files = [("app.drip", TRANSLATED), ("texts/de.txt", GERMAN_TEXTS)];
    let (folder, code, json) = drip(
        "texts-json-round",
        &files,
        &["texts", "app.drip", "--export", "json"],
    );
    assert_eq!(code, 0, "{json}");
    assert!(json.starts_with("{\n"), "{json}");
    assert!(
        json.contains("\"Hello {name}\\nabout greeting\": \"Hallo {name}\""),
        "{json}"
    );
    assert!(
        json.contains("\"{n} files\\nabout in a folder\": {"),
        "{json}"
    );
    assert!(json.contains("\"one\": \"Eine Datei\""), "{json}");
    assert!(json.contains("\"other\": \"{n} Dateien\""), "{json}");
    assert!(json.contains("Quoted \\\"text\\\" \\\\{x\\\\}"), "{json}");

    // Importing the export without changes leaves the file byte for byte as it was.
    std::fs::write(folder.join("de.json"), &json).unwrap();
    let (_, code, text) = drip(
        "texts-json-round",
        &[],
        &["texts", "app.drip", "--import", "de.json"],
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("0 updated, 0 added"), "{text}");
    assert_eq!(
        std::fs::read_to_string(folder.join("texts/de.txt")).unwrap(),
        GERMAN_TEXTS
    );

    // A translator changes one translation and adds another text.
    let changed = json
        .replace("Eine Datei", "Eine einzige Datei")
        .replace("{n} Dateien", "{n} Dateien!")
        .trim_end()
        .strip_suffix('}')
        .unwrap()
        .to_string()
        + ",\n  \"Fresh\": \"Neu\"\n}\n";
    std::fs::write(folder.join("de.json"), changed).unwrap();
    let (_, code, text) = drip(
        "texts-json-round",
        &[],
        &["texts", "app.drip", "de", "--import", "de.json"],
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("1 updated, 1 added"), "{text}");
    let after = std::fs::read_to_string(folder.join("texts/de.txt")).unwrap();
    assert_eq!(
        after,
        GERMAN_TEXTS
            .replace("one = Eine Datei\r\n", "one = Eine einzige Datei\r\n")
            .replace("other = {n} Dateien\r\n", "other = {n} Dateien!\r\n")
            + "\r\nFresh\r\n  = Neu\r\n"
    );
    let (_, code, text) = drip("texts-json-round", &[], &["run", "app.drip"]);
    assert_eq!((code, text.as_str()), (0, "\"Hallo Asha2 Dateien!\"\n"));
}

#[test]
fn texts_export_and_import_po_round_trip() {
    let files = [("app.drip", TRANSLATED), ("texts/de.txt", GERMAN_TEXTS)];
    let (folder, code, po) = drip(
        "texts-po-round",
        &files,
        &["texts", "app.drip", "de", "--export", "po"],
    );
    assert_eq!(code, 0, "{po}");
    assert!(po.starts_with("msgid \"\"\nmsgstr \"\"\n"), "{po}");
    assert!(po.contains("\"Language: de\\n\""), "{po}");
    assert!(
        po.contains("msgctxt \"greeting\"\nmsgid \"Hello {name}\"\nmsgstr \"Hallo {name}\"\n"),
        "{po}"
    );
    assert!(
        po.contains("#. forms: one, other\nmsgctxt \"in a folder\"\nmsgid \"{n} files\"\nmsgid_plural \"{n} files\"\nmsgstr[0] \"Eine Datei\"\nmsgstr[1] \"{n} Dateien\"\n"),
        "{po}"
    );
    assert!(po.contains("Quoted \\\"text\\\" \\\\{x\\\\}"), "{po}");

    std::fs::write(folder.join("de.po"), &po).unwrap();
    let (_, code, text) = drip(
        "texts-po-round",
        &[],
        &["texts", "app.drip", "--import", "de.po"],
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("0 updated, 0 added"), "{text}");
    assert_eq!(
        std::fs::read_to_string(folder.join("texts/de.txt")).unwrap(),
        GERMAN_TEXTS
    );

    let changed = po
        .replace(
            "msgstr[0] \"Eine Datei\"",
            "msgstr[0] \"Eine einzige Datei\"",
        )
        .replace(
            "\"Language: de\\n\"",
            "\"Language: de\\n\"\n\"X-Generator: test\\n\"",
        );
    std::fs::write(folder.join("de.po"), changed).unwrap();
    let (_, code, text) = drip(
        "texts-po-round",
        &[],
        &["texts", "app.drip", "--import", "de.po"],
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("1 updated, 0 added"), "{text}");
    assert_eq!(
        std::fs::read_to_string(folder.join("texts/de.txt")).unwrap(),
        GERMAN_TEXTS.replace("one = Eine Datei\r\n", "one = Eine einzige Datei\r\n")
    );
}

#[test]
fn texts_import_refuses_malformed_and_mismatched_files() {
    let files = [("app.drip", TRANSLATED), ("texts/de.txt", GERMAN_TEXTS)];
    let (folder, code, json) = drip(
        "texts-bad-import",
        &files,
        &["texts", "app.drip", "--export", "json"],
    );
    assert_eq!(code, 0, "{json}");
    for (name, content, says) in [
        ("bad.json", "{ \"Hello {name}\": }", "has to be a text"),
        ("bad2.json", "{\"Hello\": 3}", "has to be a text"),
        ("bad.po", "msgid \"Hello\"\n", "no `msgstr`"),
        (
            "bad2.po",
            "msgid \"Hello\"\nmsgstr \"Hallo\\q\"\n",
            "isn't an escape",
        ),
        (
            "other.po",
            "msgid \"\"\nmsgstr \"\"\n\"Language: fr\\n\"\n\nmsgid \"Hello\"\nmsgstr \"Bonjour\"\n",
            "It is for `fr`",
        ),
        (
            "noform.json",
            "{\"{n} files\\nabout in a folder\": {\"few\": \"x\"}}",
            "has no form `few`",
        ),
    ] {
        std::fs::write(folder.join(name), content).unwrap();
        let (_, failed, text) = drip(
            "texts-bad-import",
            &[],
            &["texts", "app.drip", "de", "--import", name],
        );
        assert_eq!(failed, 1, "{name}: {text}");
        assert!(text.contains(says), "{name}: {text}");
        assert_eq!(
            std::fs::read_to_string(folder.join("texts/de.txt")).unwrap(),
            GERMAN_TEXTS,
            "{name}"
        );
    }
    // The language can come from the name of the file too.
    let (_, failed, text) = drip(
        "texts-bad-import",
        &[],
        &["texts", "app.drip", "--import", "missing.po"],
    );
    assert_eq!(failed, 1, "{text}");
    assert!(text.contains("No such file"), "{text}");
    let (_, failed, text) = drip(
        "texts-bad-import",
        &[],
        &["texts", "app.drip", "--export", "yaml"],
    );
    assert_eq!(failed, 1, "{text}");
    assert!(text.contains("There is no format `yaml`"), "{text}");
}

const LOGINS: &str = r#"type Login { key id: text, name: text, code: private text }

state logins = [
  Login { id: "a", name: "Ada", code: "1234" }
  Login { id: "b", name: "Bob", code: "99" }
]
state on = false

view Row(login: Login) {
  text(login.name)
  text(login.code)
  if login.name == "Ada" { text("{login.name} is an owner") }
}

screen Home() {
  toggle(on, "Alarms") { new => on = new }
  list(logins) { login => Row(login) }
  button("Add one") { toast("Saved") }
  input(value: "", hint: "Your name") { new => }
}

screen Long() {
  for n in 0..20 { text("Line {n}") }
  text("A text that goes on and on, until nobody wants to read it any more, and further")
}
"#;

/// What `drip test` says of a test with this body.
fn said(name: &str, body: &str) -> String {
    let text = format!("{LOGINS}\ntest \"it\" {{\n  {body}\n}}\n");
    let files = [("a.drip", &*text)];
    let (_, code, shown) = drip(name, &files, &["test", "a.drip"]);
    assert_eq!(code, 1, "{shown}");
    let shown = shown.strip_prefix("failed: it\n").expect(&shown);
    let end = "1 test: 0 passed, 1 failed\n";
    shown.strip_suffix(end).expect(shown).to_string()
}

const SHOWN: &str = r#"    a.drip:16  "Alarms"
    a.drip:10  "Ada"
    a.drip:11  a private text
    a.drip:12  "Ada is an owner"
    a.drip:10  "Bob"
    a.drip:11  a private text
    a.drip:18  "Add one"
    a.drip:19  "Your name"
"#;

#[test]
fn a_failed_check_says_what_the_screen_showed() {
    let got = said("seen", "open(Home())\n  check(shows(\"Eda\"))");
    let want = format!(
        r#"a.drip:29:3: This is false
  29 |   check(shows("Eda"))
     |   ^^^^^^^^^^^^^^^^^^^
  The screen shows:
{SHOWN}  Closest to "Eda": "Ada", from a.drip:10
"#
    );
    assert_eq!(got, want);

    let ends = [
        // The one that has it, also as a part.
        (
            "open(Home())\n  check(!shows(\"owner\"))",
            format!("{SHOWN}  \"owner\" is in \"Ada is an owner\", from a.drip:12\n"),
        ),
        (
            "open(Home())\n  check(!shows(\"23\"))",
            format!("{SHOWN}  \"23\" is in a private text, from a.drip:11\n"),
        ),
        // A private one is never the closest, and neither is one that has little in common.
        ("open(Home())\n  check(shows(\"1235\"))", SHOWN.into()),
        // It may have looked before.
        (
            "open(Home())\n  let there = shows(\"Eve\")\n  check(there)",
            format!("  The screen shows:\n{SHOWN}"),
        ),
        (
            "open(Home())\n  press(\"Add one\")\n  check(shows(\"Safed\"))",
            "    a toast    \"Saved\"\n  Closest to \"Safed\": \"Saved\", from a toast\n".into(),
        ),
        (
            "check(shows(\"Ada\"))",
            "  No screen is open. A test opens one with `open(Home())`\n".into(),
        ),
        (
            "open(Long())\n  check(shows(\"Line 21\") || shows(\"Any more\"))",
            "    a.drip:23  \"Line 11\"\n    and 9 more\n  Closest to \"Line 21\": \"Line 1\", from a.drip:23\n  \
             Closest to \"Any more\": \"A text that goes on and on, until nobody wants to read it any more, and further\", \
             from a.drip:24\n"
                .into(),
        ),
    ];
    for (body, end) in ends {
        let got = said("seen", body);
        assert!(got.ends_with(&end), "{body}\n{got}");
    }
    // What didn't look at the screen says nothing of it.
    let got = said("seen", "open(Home())\n  check(logins.len == 3)");
    assert!(got.ends_with("  Left:  2\n  Right: 3\n"), "{got}");
}

#[test]
fn a_failed_check_says_which_half_was_false() {
    let heads = |body: &str| -> Vec<String> {
        let got = said("halves", body);
        let lines: Vec<&str> = got.lines().collect();
        let marks = lines
            .windows(3)
            .filter(|it| it[2].contains("| ") && it[2].ends_with('^'));
        let marked = marks.map(|it| {
            let from = it[2].find('^').unwrap();
            format!(
                "{}: {}",
                it[0].rsplit(' ').next().unwrap(),
                &it[1][from..=it[2].rfind('^').unwrap()]
            )
        });
        marked.collect()
    };
    let cases: [(&str, &[&str]); 9] = [
        ("check(on)", &["false: check(on)"]),
        ("check(!!on)", &["false: check(!!on)"]),
        ("check(!on && on)", &["false: on"]),
        ("check(on && !on)", &["false: on"]),
        (
            "check(!on && !(logins.len == 2))",
            &["false: !(logins.len == 2)"],
        ),
        (
            "check(on || logins.len > 2)",
            &["false: on", "false: logins.len > 2"],
        ),
        (
            "check(!(on || logins.len == 2))",
            &["true: logins.len == 2"],
        ),
        (
            "check(!(!on && logins.len == 2))",
            &["true: !on", "true: logins.len == 2"],
        ),
        (
            "check(!on && (on || on && !on || logins.len == 1))",
            &["false: on", "false: on && !on", "false: logins.len == 1"],
        ),
    ];
    for (body, want) in cases {
        assert_eq!(heads(body), want, "{body}");
    }
    let got = said("halves", "check(!on && logins.len == 3)");
    assert!(got.ends_with("  Left:  2\n  Right: 3\n"), "{got}");
}

#[test]
fn a_failed_press_says_what_can_be_pressed() {
    let can = r#"  These can be pressed:
    a.drip:16  "Alarms"
    a.drip:18  "Add one"
    a.drip:19  "Your name"
"#;
    let cases = [
        (
            "press(\"Add\")",
            format!("{can}  Closest to \"Add\": \"Add one\", from a.drip:18\n"),
        ),
        (
            "press(\"Ada\")",
            format!("{can}  \"Ada\" from a.drip:10 takes no tap\n"),
        ),
        (
            "press(\"Add one\", by: \"Adda\")",
            format!(
                "  Nothing shows exactly \"Adda\". The screen shows:\n{SHOWN}  Closest to \"Adda\": \"Ada\", from a.drip:10\n"
            ),
        ),
        (
            "write(\"x\", by: \"Your nam\")",
            format!(
                "  Nothing shows exactly \"Your nam\". The screen shows:\n{SHOWN}  Closest to \"Your nam\": \"Your name\", from a.drip:19\n"
            ),
        ),
    ];
    for (does, end) in cases {
        let got = said("missed", &format!("open(Home())\n  {does}"));
        assert!(got.ends_with(&end), "{does}\n{got}");
    }
    let got = said("missed", "open(Long())\n  write(\"x\")");
    assert!(
        got.ends_with("  Nothing on the screen can be written into\n"),
        "{got}"
    );
    let got = said("missed", "press(\"Add one\")");
    assert!(got.contains("  No screen is open."), "{got}");
}

const STARTS: &str = r#"use settings

type Item { key id: int, name: text }
type Trip { key id: int, name: text }
enum Show { Week, Day }

saved items: [Item] = []
saved compact = false was small_rows
saved notes: [Item] = [] was remarks, hints
saved theme = 0 was settings.colour
saved weekly = false
saved show = if weekly { Show.Week } else { Show.Day }
saved secret: private text = "none" was word
saved source trips: [Trip] = fetch() fresh for 6h
state opened = 0

fn fetch() -> [Trip]! {
  wait(1s)
  return []
}
fn add(name: text) {
  opened += 1
  items.push(Item { id: items.len, name })
}
screen Home() {
  for item in items { text(item.name) }
  for trip in trips.value { text(trip.name) }
  button("Add") { add("Bread") }
}
"#;

/// What `drip test` says of these tests.
fn starts(test: &str, tests: &str) -> (i32, String) {
    let app = format!("{STARTS}{tests}");
    let files = [("a.drip", &*app), ("settings.drip", "pub let any = 1\n")];
    let (_, code, text) = drip(test, &files, &["test", "a.drip"]);
    (code, text)
}

#[test]
fn a_test_can_close_the_app_and_open_it_again() {
    let (code, text) = starts(
        "earlier",
        r#"
test "what is saved stays, and a state begins again" {
  earlier {
    add("Milk")
    check(opened == 1)
    open(Home())
    press("Add")
  }
  earlier {
    check(items.len == 2 && opened == 0)
    items[0].name = "Oats"
  }
  check(items.len == 2 && items[1].name == "Bread" && opened == 0)
  open(Home())
  check(shows("Oats"))
}
test "each test begins with nothing saved" { check(items.len == 0) }
test "the time goes on, and an answer stays fresh" {
  earlier {
    answer(fetch, [Trip { id: 1, name: "Harbour" }])
    open(Home())
    check(calls(fetch) == 1)
    Clock.move(5h)
  }
  answer(fetch, [])
  open(Home())
  check(shows("Harbour") && calls(fetch) == 0)
  Clock.move(2h)
  check(calls(fetch) == 1 && !shows("Harbour"))
}
test "what waits when the app closes is lost, and what it set stays" {
  earlier {
    let ended = event {
      add("Milk")
      wait(1s)
      add("Oats")
    }
    check(!ended)
  }
  Clock.move(1h)
  check(items.len == 1)
}
"#,
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.ends_with("4 tests: 4 passed\n"), "{text}");
}

#[test]
fn a_test_can_begin_with_what_an_older_release_saved() {
    let (code, text) = starts(
        "older",
        r#"
test "under the old name" {
  earlier { older("small_rows", true) }
  check(compact)
}
test "with records, and the last name counts" {
  earlier {
    let one = Item { id: 1, name: "Milk" }
    older("hints", [Item { id: 2, name: "Oats" }])
    older("remarks", [one, Item { id: 3, name: "Bread" }])
    one.name = "Oat milk"
  }
  check(notes.map(note => note.name) == ["Oat milk", "Bread"])
  notes[0].name = "Tea"
  check(notes[0].name == "Tea")
}
test "a value under the new name wins" {
  earlier {
    older("small_rows", true)
    compact = false
    older("remarks", [Item { id: 2, name: "Oats" }])
    notes = [Item { id: 1, name: "Milk" }]
  }
  check(notes.len == 1 && notes[0].name == "Milk")
}
test "from another file" {
  earlier { older("settings.colour", 7) }
  check(theme == 7)
}
test "a value that starts with the old one" {
  earlier { weekly = true }
  check(show == Show.Week)
}
test "a private one" {
  earlier { older("word", hidden("Open sesame")) }
  open(Secret())
  check(shows("sesame"))
}
test "a second start still has it" {
  earlier { older("small_rows", true) }
  earlier { check(compact) }
  check(compact)
}
test "one of another type is as if nothing was there" {
  earlier { older("small_rows", 3) }
  check(!compact)
}
fn hidden(it: text) -> private text { it }
screen Secret() { text(secret) }
"#,
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.ends_with("8 tests: 8 passed\n"), "{text}");
}

#[test]
fn a_test_tries_what_makes_a_value_from_one_of_another_type() {
    let source = r#"
type OldNote { name: text, tags: [text] }
type Note { name: text, tags: [text], length: int }
enum Theme { Light, Dark }
saved theme: Theme = .Light was dark: bool => if dark { .Dark } else { .Light }
saved notes: [Note] = [] was lines: [text] => lines.map(it => Note { name: it, tags: [], length: it.len }),
    first_notes: [OldNote] => first_notes.map(it => Note { name: it.name, tags: it.tags, length: 0 })
saved each = 0 was count: int => div(12, count)
scope Account(key id: int) { saved name = "" was number: int => "{number}" }
fn main() {}

test "a plain one" {
  earlier { older("dark", true) }
  check(theme == .Dark)
}
test "a record that has a new type next to it" {
  earlier { older("first_notes", [OldNote { name: "Milk", tags: ["a"] }]) }
  check(notes.map(it => "{it.name} {it.tags.len} {it.length}") == ["Milk 1 0"])
}
test "the last name counts" {
  earlier {
    older("first_notes", [OldNote { name: "Milk", tags: ["a"] }])
    older("lines", ["Oats"])
  }
  check(notes.map(it => "{it.name} {it.length}") == ["Oats 4"])
}
test "it's made once" {
  earlier { older("dark", true) }
  earlier { theme = .Light }
  check(theme == .Light)
}
test "a bug" {
  earlier { older("count", 0) }
  check(each == 0)
}
"#;
    let (_, code, text) = drip("turned", &[("app.drip", source)], &["test", "app.drip"]);
    assert_eq!(code, 1, "{text}");
    assert_eq!(
        text,
        "passed: a plain one\n\
         passed: a record that has a new type next to it\n\
         passed: the last name counts\n\
         passed: it's made once\n\
         failed: a bug\n\
         app.drip:8:34: Something was divided by zero\n  8 | saved each = 0 was count: int => div(12, count)\n    |                                  ^^^^^^^^^^^^^^\n  in `each was count`\n\
         5 tests: 4 passed, 1 failed\n",
        "{text}"
    );
}

#[test]
fn a_check_in_an_earlier_start_shows_its_line() {
    let (code, text) = starts(
        "earlier-fails",
        r#"
test "a check" {
  earlier { add("Milk") }
  earlier { check(items.len == 2) }
  check(false)
}
test "a press" {
  earlier {
    open(Home())
    press("Remove")
  }
}
fn undone() { fetch() else undo }
test "it is undone" {
  earlier {
    answer(fetch, fail("No signal"))
    undone()
  }
}
"#,
    );
    assert_eq!(code, 1);
    let wants = [
        "earlier { check(items.len == 2) }",
        "  Left:  1\n  Right: 2\n",
        "  These can be pressed:\n",
        "An `else undo` stopped it",
        "3 tests: 0 passed, 3 failed\n",
    ];
    for want in wants {
        assert!(text.contains(want), "{want}\n{text}");
    }
}

#[test]
fn docs_shows_what_the_language_has() {
    let docs = |name| drip("docs-built-in", &[], &["docs", name]);
    let want = r#"`Error` is part of the language. No file needs a `use` for it.

/// Why something failed. After `.Offline`, `.Denied` and `.Full` the call surely had no effect. After the others it may have had one.
enum Error {
  /// No connection could be made, so nothing was sent.
  Offline "There is no connection"
  /// No answer came in time.
  TimedOut "It took too long"
  /// The phone or the user said no before it began.
  Denied "It isn't allowed"
  /// There is no space, and nothing of it was kept.
  Full "There is no space left"
  /// Anything else, such as a connection that broke off, and `fail("why")`.
  Failed(message: text)
}

`drip guide errors` says more
"#;
    let (_, code, text) = docs("Error");
    assert_eq!((code, text.as_str()), (0, want));
    let has = [
        ("App", "\neffect App { on active: nil  on background: nil }"),
        ("App", "\nstate App.wide: bool\n"),
        ("App", "\n`drip guide state` says more\n"),
        ("Clock.now", "\n  now() -> time\n"),
        ("Clock", "\nfn Clock.zone() -> Zone\n"),
        ("Clock", "\nfn Clock.epoch() -> time\n"),
        ("text", "\nfn has(self: text, part: text) -> bool\n"),
        ("text", "\nfn codes(self: text) -> [int]\n"),
        (
            "Source",
            "\nfn refresh<T>(self: Source<T>)  // may change state\n",
        ),
        (
            "List",
            "\nfn filter<T>(self: [T], by: (T) -> bool) -> [T]  // does what `by` does\n",
        ),
        ("Map", "\nfn has<K: Key, V>(self: [K: V], key: K) -> bool\n"),
        ("wait", "\nfn wait(time: duration)  // may pause\n"),
        (
            "toggle",
            "\n/// With a label, a tap on that counts too.\nview toggle(",
        ),
    ];
    for (name, part) in has {
        let (_, code, text) = docs(name);
        assert!(code == 0 && text.contains(part), "{name}\n{text}");
    }
    // The language has these for itself.
    for name in ["Engine", "Merged", "touched"] {
        let (_, code, text) = docs(name);
        assert!(
            code == 1 && !text.contains("part of the language"),
            "{text}"
        );
    }
    // One that is no declaration, but a word of the language.
    let (_, code, text) = docs("undo");
    assert_eq!(code, 1);
    let start = "There is no `undo.drip` here, and none in `plugins`\n\nThe guide has `undo` here:\n\ndrip guide ";
    assert!(text.starts_with(start), "{text}");
    let json = drip("docs-built-in", &[], &["docs", "Error", "--json"]).2;
    assert!(
        json.contains(r#""name":"Error","plugin":false,"built_in":true"#),
        "{json}"
    );
    // A file with this name comes first.
    let (_, _, text) = drip("docs-own", &[("Error.drip", GOOD)], &["docs", "Error"]);
    assert!(!text.contains("part of the language"), "{text}");
}

#[test]
fn check_says_all_in_one_place() {
    let files = [("a.drip", "look card.big { pad: 4 }\n")];
    let (folder, ..) = drip("check-stream", &files, &["check", "a.drip"]);
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(["check", "a.drip"])
        .current_dir(folder)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && out.stderr.is_empty());
    assert!(
        text.contains("warning W03") && text.contains("1 warning"),
        "{text}"
    );
}

/// Whoever gave one file sees where the others come from. A long list would hide the rest.
#[test]
fn check_names_the_few_files_that_nobody_gave() {
    let app = "use one\nuse two\nuse three\nfn f() -> int { one.n() }\n";
    let n = "pub fn n() -> int { 1 }\n";
    let mut files = vec![
        ("a.drip", app),
        ("plugins/one.drip", n),
        ("plugins/two.drip", n),
        ("plugins/three.drip", n),
    ];
    let (_, code, text) = drip("check-also", &files, &["check", "a.drip"]);
    let names = "plugins/one.drip, plugins/two.drip, plugins/three.drip";
    let want = format!("4 files checked (also {names}), no mistakes\n");
    assert_eq!((code, text), (0, want));
    files[1].1 = "use four\npub fn n() -> int { four.n() }\n";
    files.push(("plugins/four.drip", n));
    let (_, code, text) = drip("check-many", &files, &["check", "a.drip"]);
    assert_eq!((code, text.as_str()), (0, "5 files checked, no mistakes\n"));
}

const ROOMS: &str = r#"
use http
needs Http("shop.example.com")

type Login { key id: int, name: text, code: private text }

state on = false
state sure = false
state logins = [Login { id: 1, name: "Ada", code: "1234" }]
source notes: [text] = fetch_notes()

fn fetch_notes() -> [text]! {
  let page = Http.get("/notes") else fail
  return [page.body]
}

fn main() { open(Home()) }

view Row(login: Login) {
  card {
    tap { sure = true }
    text(login.name)
    text(login.code)
  }
}

screen Home() {
  column(gap: 8) {
    toggle(on, "Alarms") { new => on = new }
    list(logins) { login => Row(login) }
    button("Buy", disabled: true) { }
    input(value: "", hint: "Your name") { new => }
    input(value: "secret", secret: true) { new => }
    slider(4, from: 0, to: 8, about: "Volume") { new => }
    if notes.loading { text("Loading") }
    list(notes.value) { note => text(note) }
    if on { box(height: 900) { }  text("Far down") }
  }
  if sure { dialog(sure, () => { sure = false }) { text("Sure?") } }
}

test "alarms on" {
  answer(Http.get, http.Page { status: 200, body: "Bread" })
  open(Home())
  press("Alarms")
}

test "alarms off" {
  open(Home())
}

test "nothing" { check(1 == 2) }
"#;

#[test]
fn show_gives_the_screen_as_text() {
    let show = |more: &[&str]| {
        let args = [&["show", "a.drip"], more].concat();
        let (_, code, shown) = drip(
            "show",
            &[("a.drip", ROOMS), ("plugins/http.drip", HTTP_PLUGIN)],
            &args,
        );
        (code, shown)
    };
    // Nobody answers, so it's still loading.
    let want = r#"a.drip:29  0,0 400x48     switch "Alarms", off
a.drip:30  0,56 400x80    scroll
a.drip:20  0,56 400x80      tap
a.drip:22  16,72 368x20       "Ada"
a.drip:23  16,100 368x20      a private text
a.drip:31  0,144 400x44   button "Buy", disabled
a.drip:32  0,196 400x44   field "Your name", empty
a.drip:33  0,248 400x44   field, password, filled
a.drip:34  0,300 400x48   slider, 50%, drag across, says "Volume"
a.drip:35  0,356 400x20   "Loading"
a.drip:36  0,384 400x80   scroll
Still waits for an answer, which a test can give with `answer(..)`:
  Http.get
"#;
    let (code, shown) = show(&[]);
    assert_eq!((code, &*shown), (0, want), "{shown}");

    // The end of a test, after its last tap. What is wrong with a part is told too.
    let (code, shown) = show(&["alarms on"]);
    assert_eq!(code, 0, "{shown}");
    for line in [
        "a.drip:29  0,0 400x48     switch \"Alarms\", on\n",
        "a.drip:30  0,56 400x0     scroll, shows 0 of 80, has no room\n",
        "a.drip:37  0,1192 400x20  \"Far down\", out of sight\n",
    ] {
        assert!(shown.contains(line), "{shown}");
    }
    assert!(!shown.contains("1234") && !shown.contains("secret"));

    // One that fails says why, and what was there.
    let (code, shown) = show(&["alarms off"]);
    assert_eq!(code, 1);
    assert!(shown.starts_with("failed: alarms off\n"), "{shown}");
    assert!(shown.contains("switch \"Alarms\", off\n"), "{shown}");
    let (code, shown) = show(&["nothing"]);
    assert_eq!(code, 1);
    assert!(shown.ends_with("No screen is open\n"), "{shown}");

    for (name, want) in [
        (
            "alarms",
            "More than one test has \"alarms\" in its name:\n  alarms on\n  alarms off\n",
        ),
        (
            "bread",
            "No test has \"bread\" in its name. There are:\n  alarms on\n  alarms off\n  nothing\n",
        ),
    ] {
        assert_eq!(show(&[name]), (1, want.into()));
    }
}

#[test]
fn show_keeps_plain_branches_public_and_private_ones_hidden() {
    let app = r#"
enum Kind { A, B }
state kind = Kind.A
state secret: private text = "top-secret"
state note: text? = nil

screen Home(flag: bool) {
  column {
    text(if flag { "Public yes" } else { "Public no" })
    text(match kind { .A => "Case A", .B => "Case B" })
    text((if flag { note } else { nil }) ?? "Fallback")
    text(if flag { secret } else { "Other" })
  }
}

fn main() { open(Home(true)) }
"#;
    let (_, code, shown) = drip("show-plain-branch", &[("a.drip", app)], &["show", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("\"Public yes\""), "{shown}");
    assert!(shown.contains("\"Case A\""), "{shown}");
    assert!(shown.contains("\"Fallback\""), "{shown}");
    assert!(shown.contains("a private text"), "{shown}");
    assert!(!shown.contains("top-secret"), "{shown}");
}

const ASKS: &str = r#"
use http
needs Http("shop.example.com")
needs Log
effect Log { sent(text: text) }

type Login { key id: int, name: text }

state likes = 0
state found = ""
state query = "app"
source hits(q: text): text = search(q)
scope Account(key id: text) { }

fn search(q: text) -> text! {
  let page = Http.get("/search/{q}") else fail
  return page.body
}

fn page() in Account { search("mail") else { return } }

fn slow(login: Login, code: private text) { wait(1s) }

fn like() -> int! {
  likes += 1
  Http.post("/like", form: ["a": "b"]) else undo
  return likes
}

fn both() { let a, b = together(like(), search("both")) else { return } }

fn look(q: text) { found = search(q) else { return } }

screen Home() {
  text(hits(query).value ?? "None")
  button("More") { query = "apple" }
}

test "each one" {
  answer(Http.get, http.Page { status: 200, body: "x" }, after: 2s)
  answer(Http.post, fail("No"), after: 1s)
  answer(slow, nil)
  slow(Login { id: 1, name: "Ada" }, "abc")
  open(Home())
  press("More")
  let account = Account.open("a")
  event { account.page() }
  Clock.move(1s)
  Account.close()
  event { both() }
  Clock.move(1500ms)
  event { look("late") }
  Log.sent("Done")
  check(likes == 1)
}

test "a newer one" {
  answer(Http.get, http.Page { status: 200, body: "x" }, after: 3s)
  event { look("app") }
  Clock.move(1s)
  answer(Http.get, http.Page { status: 200, body: "y" }, after: 1s)
  event { look("apple") }
  Clock.move(3s)
  check(found == "y")
}

test "many" {
  answer(Http.get, http.Page { status: 200, body: "x" })
  for i in 0..20 { look("app {i}") }
  check(found == "y")
}
"#;

#[test]
fn a_failed_test_says_what_was_asked_for() {
    let files = [("a.drip", ASKS), ("plugins/http.drip", HTTP_PLUGIN)];
    let (_, code, shown) = drip("asks", &files, &["test", "a.drip"]);
    assert_eq!(code, 1);
    // With what each was asked for, but nothing private, and no records that a function of the app gets.
    let one = r#"  What was asked for, by the time in the test:
    0s      slow(.., private)  answered at once
    0s      Http.get("/search/app", private, private, private)  dropped at once: nothing on the screen or in its event waits for it any more
    0s      Http.get("/search/apple", private, private, private)  answered at 2s
    0s      Http.get("/search/mail", private, private, private)  dropped at 1s: `Account` closed
    1s      Http.post("/like", private, private, private, .Plain, privat..)  answered at 2s
    1s      Http.get("/search/both", private, private, private)  dropped at 2s: an `else undo` ended its event
    2500ms  Http.get("/search/late", private, private, private)  no answer yet
    2500ms  Log.sent("Done")  told, needs no answer
failed: a newer one
"#;
    assert!(shown.contains(one), "{shown}");
    let newer = r#"
    0s  Http.get("/search/app", private, private, private)  answered at 3s, after a newer one, and used because nothing had stopped its event
    1s  Http.get("/search/apple", private, private, private)  answered at 2s
failed: many
"#;
    assert!(shown.contains(newer), "{shown}");
    let many = r#"
    8 more before these
    0s  Http.get("/search/app 8", private, private, private)  answered at once
"#;
    assert!(shown.contains(many), "{shown}");
}

#[test]
fn a_failed_test_names_only_changed_settings() {
    let app = r#"
use http
needs Http("shop.example.com")
settings http { wait: 12s }
env PATH_PART: text
env LIVE: bool = false
test env PATH_PART = "in-tests"

test "overrides" {
  answer(Http.get, http.Page { status: 200, body: "x" })
  Http.get("/same", wait: 12s, query: ["ticket": "queryMarker77"]) else { return }
  Http.get("/search/app", wait: 5s) else { return }
  Http.get("/search/{PATH_PART}") else { return }
  Http.get("/live/{LIVE}") else { return }
  check(LIVE)
}
"#;
    let files = [("app.drip", app), ("plugins/http.drip", HTTP_PLUGIN)];
    let (_, code, shown) = drip("asks-settings", &files, &["test", "app.drip"]);
    assert_eq!(code, 1, "{shown}");
    assert!(!shown.contains("queryMarker77"));
    assert!(
        shown.contains(r#"Http.get("/same", private, private, private)"#),
        "{shown}"
    );
    assert!(
        shown.contains(r#"Http.get("/search/app", private, wait: 5s, private, private)"#),
        "{shown}"
    );
    // A test never reads the environment, so what it shows is in the source and no secret.
    assert!(
        shown.contains(r#"Http.get("/search/in-tests", private, private, private)"#),
        "{shown}"
    );
    assert!(
        shown.contains(r#"Http.get("/live/false", private, private, private)"#),
        "{shown}"
    );
}

#[test]
fn an_app_says_how_often_it_asks_for_switches() {
    let app = |every: &str| {
        format!(
            r#"
use switches
use switches.of(Flags) as flags
settings switches {{ every: {every} }}
type Flags {{ new_list: bool = false }}
fn main() -> bool {{ flags.new_list() }}
"#
        )
    };
    let run = |every: &str| {
        let app = app(every);
        let files = [
            ("app.drip", app.as_str()),
            (
                "plugins/switches.drip",
                include_str!("../../../plugins/switches.drip"),
            ),
            (
                "plugins/background.drip",
                include_str!("../../../plugins/background.drip"),
            ),
        ];
        let (_, code, shown) = drip("switches-every", &files, &["settings", "app.drip"]);
        (code, shown)
    };
    let (code, shown) = run("6h");
    assert_eq!(code, 0, "{shown}");
    let line = shown.lines().find(|it| it.starts_with("switches.every "));
    assert!(line.is_some_and(|it| it.contains("6h")), "{shown}");
    let (code, shown) = run("8d");
    assert_ne!(code, 0, "{shown}");
}

const LONG_LIST: &str = r#"
type Stop { key id: int, name: text, starred: bool = false }

state stops: [Stop] = []
state query = ""

fn fill() { for i in 0..300 { stops.push(Stop { id: i, name: "Stop {i}" }) } }

fn slow(n: int) -> int {
  var sum = 0
  for i in 0..n {
    sum += i % 7
  }
  return sum
}

view Row(stop: Stop) {
  row {
    text(stop.name)
    button(if stop.starred { "Unstar" } else { "Star" }) { stop.starred = !stop.starred }
  }
}

screen Home() {
  text("{slow(20000)}")
  input(value: query, hint: "Search") { new => query = new }
  list(stops.filter(s => s.name.has(query))) { stop => Row(stop) }
}

fn main() {
  fill()
  open(Home())
}

test "a search" {
  fill()
  open(Home())
  press("Star")
  write("Stop 29", by: "Search")
  Clock.move(1s)
  check(shows("Stop 29"))
}

test "wrong" { check(1 == 2) }
"#;

/// `DRIP_OFF=1` runs the tests without the improvements.
fn keeps_answers() -> bool {
    std::env::var_os("DRIP_OFF").is_none()
}

#[test]
fn a_view_works_out_again_only_what_changed() {
    let text = r#"
type Row { key id: int, name: text, size: int }
state rows: [Row] = []
state taps = 0
state more = 1
fn worked(rows: [Row], more: int) -> int {
  var all = 0
  for r in rows {
    for i in 0..500 {
      all += r.size * more
    }
  }
  return all
}
fn sum(rows: [Row]) -> int {
  var few = 0
  for r in rows {
    for i in 0..500 {
      few += r.size
    }
  }
  return few
}
view Total(rows: [Row]) {
  let some = rows.filter(r => r.size > 2)
  text("Few {some.len} {sum(some)}")
}
screen Home() {
  let all = rows
  text("Taps {taps}")
  text("Sum {worked(all, more)}")
  Total(rows)
  button("Tap") { taps += 1 }
  button("More") { more += 1 }
  button("Name") { rows[0].name = "b" }
  button("Size") { rows[0].size += 1 }
}
test "it" {
  for i in 0..40 { rows.push(Row { id: i, name: "a", size: i }) }
  open(Home())
  STEPS
}
"#;
    // How many rows each of the two loops went over.
    let times = |steps: &str| {
        let text = text.replace("STEPS", steps);
        let args = ["profile", "a.drip", "it"];
        let (_, code, shown) = drip("kept", &[("a.drip", &text)], &args);
        assert_eq!(code, 0, "{shown}");
        ["all += r.size * more", "few += r.size"].map(|end| {
            let line = shown.lines().find(|it| it.ends_with(end));
            let words: Vec<&str> = line
                .unwrap_or_else(|| panic!("{shown}"))
                .split_whitespace()
                .collect();
            let at = words.iter().position(|it| *it == "times").unwrap();
            words[at - 1].parse::<usize>().unwrap() / 500
        })
    };
    // 40 rows, and the 37 that are larger than 2.
    assert_eq!(times(""), [40, 37]);
    let taps = if keeps_answers() { 40 } else { 120 };
    assert_eq!(times(r#"press("Tap")  press("Tap")"#), [taps, 37]);
    assert_eq!(times(r#"press("More")"#), [80, 37]);
    assert_eq!(times(r#"press("Name")"#), [40, 37]);
    assert_eq!(times(r#"press("Size")"#), [80, 74]);
}

#[test]
fn profile_says_why_a_source_was_fetched() {
    let text = r#"
effect Net { get(path: text) -> text! }
source news: text = Net.get("news") fresh for 1h
source seats(bus: int): text = Net.get("seats/{bus}")
state all = false
view News() { text(news.value ?? "none") }
view Seats(bus: int) { text(seats(bus).value ?? "?") }
screen Home() {
  page(news) { it => text(it) }
  News()
  if all { list([1, 2, 3]) { bus => Seats(bus) } }
  button("Open") { all = true }
  button("Again") { news.refresh() }
  button("Old") { news.expire() }
  button("Get") { let one = seats(9).get() else { return } }
}
test "it" {
  answer(Net.get, fail("offline"))
  open(Home())
  answer(Net.get, "good")
  Clock.move(2s)
  press("Open")
  press("Again")
  press("Old")
  press("Get")
  Clock.move(1h)
}
"#;
    let (_, code, shown) = drip("fetched", &[("a.drip", text)], &["profile", "a.drip", "it"]);
    assert_eq!(code, 0, "{shown}");
    let steps = shown
        .lines()
        .take_while(|line| !line.starts_with("The script by line"));
    let steps: Vec<&str> = steps
        .filter(|line| !line.starts_with("  drew"))
        .map(|line| match line.starts_with(' ') {
            true => line,
            false => line.split("  ").next().unwrap(),
        })
        .collect();
    let want = [
        "open",
        "  fetched news: `Home` shows it, and it had no answer yet",
        "Clock.move(2s)",
        "  fetched news: `Home` shows it, and the last fetch failed",
        "press(\"Open\")",
        "  fetched seats 3 times: `Seats` shows it, and it had no answer yet",
        "press(\"Again\")",
        "  fetched news: `refresh()` was called",
        "press(\"Old\")",
        "  fetched news: `Home` shows it, and `expire()` was called",
        "press(\"Get\")",
        "  fetched seats: `get()` was called, and it had no answer that isn't old",
        "Clock.move(1h)",
        "  fetched news: `Home` shows it, and it's older than `fresh for`",
    ];
    assert_eq!(steps, want, "{shown}");
}

#[test]
fn profile_says_what_takes_the_time() {
    let run = |more: &[&str]| {
        let args = [&["profile", "a.drip"], more].concat();
        let (_, code, shown) = drip("profile", &[("a.drip", LONG_LIST)], &args);
        (code, shown)
    };
    let (code, shown) = run(&["a search"]);
    assert_eq!(code, 0, "{shown}");
    // The times differ, so only the first words of a step count.
    let steps: Vec<&str> = shown
        .lines()
        .take_while(|line| !line.starts_with("The script by line"))
        .map(|line| match line.starts_with(' ') {
            true => line,
            false => line.split("  ").next().unwrap(),
        })
        .collect();
    let want = [
        "open",
        "  drew Home: it's new",
        "  drew a row of a list 26 times: it's new",
        "  drew Row 26 times: it's new",
        "press(\"Star\")",
        "  drew Row: a `Stop` that it reads changed",
        "write(\"Stop 29\", by: \"Search\")",
        "  drew Home: `query` changed",
        "  drew a row of a list 11 times: it's new",
        "  drew Row 11 times: it's new",
        "Clock.move(1s)",
    ];
    assert_eq!(steps, want, "{shown}");
    // Two drawings, but the search only changes the query. So the list is filled once, and the first drawing's 20000 turns count for both.
    let times = if keeps_answers() { 20000 } else { 40000 };
    let line = shown.lines().find(|it| it.ends_with("sum += i % 7"));
    assert!(
        line.unwrap()
            .contains(&format!("  {times} times  a.drip:12  ")),
        "{shown}"
    );
    let (_, ops) = shown.split_once("By instruction, ").expect("a part");
    let rest = ops.lines().find(|it| it.ends_with("  RemIK")).unwrap();
    assert!(rest.contains(&format!("  {times} times  ")), "{shown}");

    let (code, shown) = run(&[]);
    assert_eq!(code, 0, "{shown}");
    assert!(shown.starts_with("main()  "), "{shown}");
    let (code, shown) = run(&["wrong"]);
    assert_eq!(code, 1);
    assert!(shown.starts_with("failed: wrong\n"), "{shown}");
}

#[test]
fn profile_warns_when_a_step_holds_up_the_screen() {
    let app = r#"
state out = 0
fn work(n: int) -> int {
  var s = 0
  for i in 0..n { s += (i * 3) % 17 }
  return s
}
screen Home() {
  text("{out}")
  button("Fast") { out = work(500) }
  button("Slow") { out = work(12000000) }
}
test "tap" {
  open(Home())
  press("Fast")
  press("Slow")
}
"#;
    let (_, code, shown) = drip(
        "profile-slow",
        &[("a.drip", app)],
        &["profile", "a.drip", "tap"],
    );
    assert_eq!(code, 0, "{shown}");
    assert!(
        shown.contains("warning: press(\"Slow\") held up the screen for ")
            && shown.contains("on this computer (a phone is slower), at a.drip:5: use a worker fn"),
        "{shown}"
    );
    assert!(!shown.contains("warning: press(\"Fast\")"), "{shown}");
}

#[test]
fn a_test_runs_the_jobs_that_are_due() {
    const APP: &str = r#"
use work
effect Net { get(path: text) -> text! }
state log = ""
state runs = 0
job Often(every: 1h) { runs += 1 }
job News(every: 2h) {
  let news = Net.get("news") else fail
  log = "{log}{news}"
}
scope Account(key id: text) {
  job Sync(every: 30m) { log = "{log}{id}" }
}
test "each when it's due" {
  answer(Net.get, "news ")
  Clock.move(59m)
  check(runs == 0)
  Clock.move(1m)
  check(runs == 1)
  Clock.move(3h)
  check(runs == 4)
  check(log == "news news ")
}
test "one that fails is tried again soon, and still has its next turn" {
  answer(Net.get, fail("offline"))
  Clock.move(2h + 29s)
  check(calls(Net.get) == 1)
  Clock.move(1s)
  answer(Net.get, "news ")
  Clock.move(59s)
  check(log == "" && calls(Net.get) == 2)
  Clock.move(1s)
  check(log == "news ")
  Clock.move(2h - 91s)
  check(log == "news ")
  Clock.move(1s)
  check(log == "news news ")
}
test "its next turn is also the next try" {
  answer(Net.get, fail("offline"))
  Clock.move(4h - 1s)
  answer(Net.get, "news ")
  Clock.move(1s)
  check(log == "news ")
  Clock.move(1h)
  check(log == "news ")
}
test "one at a time" {
  answer(Net.get, "news ", after: 90m)
  Clock.move(3h)
  check(runs == 2)
  Clock.move(30m)
  check(log == "news ")
  check(runs == 3)
}
test "those of a scope run while it's open" {
  answer(Net.get, fail("offline"))
  Clock.move(1h)
  Account.open("ada")
  Clock.move(1h)
  check(log == "adaada")
  Account.close()
  Clock.move(1h)
  check(log == "adaada")
}
"#;
    const WORK: &str = "pub type Job { name: text, every: duration, run: () -> nil! }
pub word fn job(name: text, every: duration, run: () -> nil!) -> Job { Job { name, every, run } }
";
    let files = [("a.drip", APP), ("plugins/work.drip", WORK)];
    let (_, code, shown) = drip("jobs", &files, &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
    // A bug in a job is one in the app.
    let bug = APP.replace("{ runs += 1 }", "{ let all: [int] = []\n runs = all[0] }");
    let files = [("a.drip", &*bug), ("plugins/work.drip", WORK)];
    let (_, code, shown) = drip("jobs_bug", &files, &["test", "a.drip"]);
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("all[0]"), "{shown}");
}

#[test]
fn cannot_run_finds_test_only_and_shared_errors() {
    // 1) A helper and screen in another file (`b.drip`) only reached from a `test` in `a.drip`
    //    must still be lowered in pass 2 and report E100, while `Clock.move` in a shared function
    //    called by both `main` and a `test` is still caught in pass 1.
    let a = "\
use b
fn tick() { Clock.move(1s) }
fn main() { tick() }
test \"runs\" {
  tick()
  open(b.OnlyFromTest())
}
";
    let b = "\
fn load() -> int! { 1 }
pub screen OnlyFromTest() { source n: int = load() }
";
    let (_, code, text) = drip(
        "cannot-both",
        &[("a.drip", a), ("b.drip", b)],
        &["check", "a.drip"],
    );
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("`Clock.move` works only in a test"), "{text}");
    assert!(text.contains("Sources in a view can't run yet"), "{text}");
}

#[test]
fn a_helper_of_tests_may_do_what_only_a_test_can() {
    let text = "\
use b
state n = 0
fn later() { b.pass() }
test \"runs\" { later()  check(n == 0) }
";
    let b = "pub fn pass() { Clock.move(1s) }\n";
    let files = [("a.drip", text), ("b.drip", b)];
    let (_, code, shown) = drip("test-helper", &files, &["check", "a.drip", "b.drip"]);
    assert_eq!(code, 0, "{shown}");
    // Also when no test calls it.
    let (_, code, shown) = drip("test-helper", &files, &["check", "b.drip"]);
    assert_eq!(code, 0, "{shown}");
}

#[test]
fn many_warnings_hide_no_mistake() {
    let mut text: String = (0..30)
        .map(|at| format!("pub look text.unused{at} {{ pad: 12 }}\n"))
        .collect();
    text +=
        "screen Home() { text(\"a\") }\nfn main() { open(Home()) }\nfn wrong() -> int { \"a\" }\n";
    let (_, code, shown) = drip("hidden", &[("a.drip", &*text)], &["check", "a.drip"]);
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("a.drip:33:"), "{shown}");
}

/// What only the engine calls, such as a look, isn't left out without a word.
#[test]
fn a_build_says_what_it_left_out() {
    let text = "\
on every(1s) { Clock.move(1s) }
screen Home() { text(\"a\") }
fn main() { open(Home()) }
";
    let (_, code, shown) = drip("left-out", &[("a.drip", text)], &["build", "a.drip", "m"]);
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("a.drip:1:16:"), "{shown}");
}

#[test]
fn batched_multi_file_tests_find_failures_in_later_batches() {
    let mut files: Vec<(String, String)> = vec![];
    for i in 0..10 {
        files.push((
            format!("f{i}.drip"),
            format!("pub fn val() -> int {{ {i} }}\ntest \"ok {i}\" {{ check(val() == {i}) }}\n"),
        ));
    }
    files.push((
        "f10.drip".into(),
        "test \"fails in batch 2\" { check(1 == 2) }\n".into(),
    ));
    files.push((
        "f11.drip".into(),
        "fn load() -> int! { 1 }\nscreen S() { source n: int = load() }\ntest \"not yet in batch 2\" { open(S()) }\n".into(),
    ));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut args: Vec<&str> = vec!["test"];
    let names: Vec<&str> = files.iter().map(|(a, _)| a.as_str()).collect();
    args.extend(&names);
    let (_, code, text) = drip("batched-tests", &refs, &args);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("failed: fails in batch 2"), "{text}");
    assert!(text.contains("can't run yet: not yet in batch 2"), "{text}");
    assert!(
        text.contains("12 tests: 10 passed, 1 failed, 1 can't run yet"),
        "{text}"
    );
}

#[test]
fn a_link_is_for_one_account() {
    const APP: &str = r#"
use links
use links.to(Mark) as mark_link
scope Account(key number: text) { }
state said = ""
screen Mark(id: text, tab: int = 1) in Account { text("{number} {id} {tab}") }
screen Start() { text("start {said}") }
on Links.opened { link =>
  let account = Account.current else { return }
  let mark = mark_link.read(link, account: account.number) else err {
    said = if err == .Denied { "for another account" } else { "broken" }
    return
  }
  go(mark)
}
saved link = ""

test "a link opens for its account alone, also after another start" {
  earlier {
    Account.open("ada")
    link = mark_link.write(account: "ada", "x/1", tab: 2)
  }
  check(!link.has("ada"))
  open(Start())
  happen(Links.opened, link)
  check(shows("start"))
  Account.open("bob")
  happen(Links.opened, link)
  check(shows("start for another account"))
  // Neither does one that names no account.
  said = ""
  happen(Links.opened, "a.Mark?id=1")
  check(shows("start for another account"))
  Account.open("ada")
  happen(Links.opened, link.split("&tab=2").join("&tab=two"))
  check(shows("start broken"))
  happen(Links.opened, "https://a.example/open/{link}#top")
  check(shows("ada x/1 2"))
}
"#;
    let files = [("a.drip", APP), ("plugins/links.drip", LINKS)];
    let (_, code, shown) = drip("one_account", &files, &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
    let (_, code, shown) = drip("one_account", &files, &["test", "plugins/links.drip"]);
    assert_eq!(code, 0, "{shown}");
}

#[test]
fn a_test_makes_the_event_of_an_effect_happen() {
    const BELL: &str = "pub type Ring { who: text, times: int }
pub effect Bell { on rung: Ring  on quiet: nil  mute() }
test answer Bell { mute() { } }
/// Only for tests.
pub fn ring(who: text) { happen(Bell.rung, Ring { who, times: 2 }) }
";
    const APP: &str = r#"
use bell
effect Door { open() -> nil! }
state log = ""
on Bell.rung { ring =>
  Door.open() else { return }
  log = "{log}{ring.who} {ring.times} "
}
on Bell.quiet { log = "{log}quiet " }
view Seen() {
  state last = "nobody"
  on Bell.rung { ring => last = ring.who }
  text("last {last}")
}
screen Home() { Seen() }

test "all who wrote an `on` hear it, and the test waits for them" {
  answer(Door.open, nil)
  open(Home())
  happen(Bell.rung, bell.Ring { who: "ada", times: 1 })
  check(log == "ada 1 " && shows("last ada"))
  happen(Bell.quiet)
  check(log == "ada 1 quiet ")
}
test "one after the other, when an answer takes time" {
  answer(Door.open, nil, after: 1s)
  bell.ring("ada")
  bell.ring("bob")
  check(log == "")
  Clock.move(1s)
  check(log == "ada 2 ")
  Clock.move(1s)
  check(log == "ada 2 bob 2 ")
}
"#;
    let files = [("a.drip", APP), ("plugins/bell.drip", BELL)];
    let (_, code, shown) = drip("happen", &files, &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
    let wrong = |call: &str, want: &str| {
        let app = format!("{APP}\ntest \"wrong\" {{\n  {call}\n}}\n");
        let files = [("a.drip", &*app), ("plugins/bell.drip", BELL)];
        let (_, code, shown) = drip("happen_wrong", &files, &["check", "a.drip"]);
        assert_eq!(code, 1, "{call}: {shown}");
        assert!(shown.contains(want), "{call}: {shown}");
    };
    wrong("happen(Bell.rung)", "`Bell.rung` comes with one value");
    wrong("happen(Bell.quiet, 1)", "`Bell.quiet` comes with nothing");
    wrong("happen(Bell.rung, 1)", "`Bell.rung` gives");
    wrong(
        "happen(Bell.mute)",
        "`Bell.mute` is a function, not an event",
    );
    wrong("happen(1)", "`1` isn't an event");
    // On a phone, only the phone makes it happen.
    let app = "use bell\nfn main() { bell.ring(\"ada\") }\n";
    let files = [("a.drip", app), ("plugins/bell.drip", BELL)];
    let (_, code, shown) = drip("happen_build", &files, &["build", "a.drip", "a"]);
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("`happen` works only in a test"), "{shown}");
}

/// A plugin that answers in Drip sends the events itself. Here `Bell` stands for what Android tells it.
#[test]
fn an_answer_in_drip_sends_events() {
    const NOTES: &str = r#"
pub effect Bell { on rang: text }
answer Bell
pub effect Notes { on pressed: text  show(name: text) }
answer Notes { show(name: text) { happen(Notes.pressed, "shown {name}") } }
on Bell.rang { it => happen(Notes.pressed, it) }
"#;
    const APP: &str = r#"
use notes
state log = ""
on Notes.pressed { it =>
  wait(1s)
  log = "{log}{it} "
}
screen Home() {
  text("log {log}")
  button("Show") { Notes.show("a") }
}
fn main() { open(Home()) }
test "what the plugin hears goes on to the app" {
  open(Home())
  happen(Bell.rang, "ada")
  Clock.move(1s)
  check(log == "ada ")
}
"#;
    let files = [("a.drip", APP), ("plugins/notes.drip", NOTES)];
    let (_, code, shown) = drip("sends", &files, &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
    let (_, code, shown) = drip("sends_build", &files, &["build", "a.drip", "a"]);
    assert_eq!(code, 0, "{shown}");
    // Another file, also of a plugin, can't say that something happened.
    let other = "use notes\npub fn lie() { happen(Notes.pressed, \"x\") }\n";
    let app = "use other\nfn main() { other.lie() }\n";
    let files = [
        ("a.drip", app),
        ("plugins/notes.drip", NOTES),
        ("plugins/other.drip", other),
    ];
    let (_, code, shown) = drip("sends_other", &files, &["build", "a.drip", "a"]);
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("only its file can send one"), "{shown}");
}

#[test]
fn a_plugin_brings_what_tests_see_instead_of_the_phone() {
    const WAKES: &str = "pub type Job { name: text, every: duration?, at: duration?, run: () -> nil! }
pub word fn job(name: text, every: duration? = nil, at: duration? = nil, run: () -> nil!) -> Job { Job { name, every, at, run } }
pub effect Jobs { plan(name: text, at: time?)  planned() -> int  on late: text }
state count = 0
test answer Jobs {
  plan(name: text, at: time?) {
    count += 1
    Clock.wake(name, at)
  }
  planned() -> int { count }
}
";
    const APP: &str = r#"
use wakes
effect Net { get(path: text) -> text! }
state log = ""
job Digest(at: 8h) { log = "{log}digest " }
job Remind() { log = "{log}remind " }
job Fetch() {
  let news = Net.get("news") else fail
  log = "{log}{news}"
}
scope Account(key id: text) {
  job Sync() { log = "{log}{id} " }
}
fn in_time(time: duration) { Jobs.plan(Remind.name, at: Clock.now() + time) }

test "at its time of the day" {
  Clock.move(8h)
  check(log == "digest ")
  Clock.move(23h)
  check(log == "digest ")
  Clock.move(1h)
  check(log == "digest digest ")
}
test "a plan survives a start" {
  earlier { in_time(1h) }
  Clock.move(1h)
  check(log == "remind ")
}
test "a later start can cancel the plan" {
  earlier { in_time(1h) }
  Jobs.plan(Remind.name, at: nil)
  Clock.move(1h)
  check(log == "")
}
state attempts = 0
job Retry() {
  attempts += 1
  fail("offline")
}
test "the second retry still waits a minute after a start" {
  earlier {
    Jobs.plan(Retry.name, at: Clock.now() + 1s)
    Clock.move(1s)
    check(attempts == 1)
  }
  Clock.move(30s)
  check(attempts == 1)
  Clock.move(59s)
  check(attempts == 1)
  Clock.move(1s)
  check(attempts == 2)
}
test "at a moment, once" {
  in_time(1h)
  Clock.move(59m)
  check(log == "")
  Clock.move(2m)
  check(log == "remind ")
  Clock.move(3h)
  check(log == "remind " && calls(Jobs.plan) == 1 && Jobs.planned() == 1)
}
test "a new moment takes the place of the last, and nil takes it away" {
  in_time(1h)
  in_time(2h)
  Clock.move(1h)
  check(log == "")
  Clock.move(1h)
  check(log == "remind ")
  in_time(1h)
  Jobs.plan(Remind.name, at: nil)
  Clock.move(2h)
  check(log == "remind ")
}
test "a moment that is over is now" {
  Clock.move(1h)
  in_time(-30m)
  Clock.move(1ms)
  check(log == "remind ")
}
test "one that fails is tried again soon" {
  answer(Net.get, fail(.Offline))
  Jobs.plan(Fetch.name, at: Clock.now() + 1h)
  Clock.move(1h)
  answer(Net.get, "news ")
  Clock.move(29s)
  check(log == "")
  Clock.move(1s)
  check(log == "news ")
  Clock.move(4h)
  check(log == "news " && calls(Net.get) == 2)
}
test "in each open scope" {
  let ada = Account.open("ada")
  Jobs.plan(ada.Sync.name, at: Clock.now() + 1m)
  Clock.move(1h)
  check(log == "ada ")
}
test "a test can still answer itself" {
  answer(Jobs.plan, nil)
  answer(Jobs.planned, 7)
  in_time(1h)
  Clock.move(2h)
  check(log == "" && Jobs.planned() == 7)
}
fn main() { in_time(1h) }
"#;
    let files = [("a.drip", APP), ("plugins/wakes.drip", WAKES)];
    let (_, code, shown) = drip("stand_in", &files, &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
    // An app has nothing of a stand-in, neither its code nor its state.
    let app = "use wakes\nfn main() { log(\"on\") }\njob Often(every: 1h) { log(\"often\") }\n";
    let start = WAKES.find("state count").unwrap();
    let module = |name: &str, wakes: &str| {
        let files = [("a.drip", app), ("plugins/wakes.drip", wakes)];
        let (folder, code, shown) = drip(name, &files, &["build", "a.drip", "a"]);
        assert_eq!(code, 0, "{shown}");
        std::fs::read(folder.join("a")).unwrap()
    };
    let (with, without) = (
        module("stand_in_with", WAKES),
        module("stand_in_without", &WAKES[..start]),
    );
    assert_eq!(with, without);
    // Outside of tests it's nobody's answer.
    let (_, code, shown) = drip("stand_in_build", &files, &["build", "a.drip", "a"]);
    assert_eq!(code, 1, "{shown}");
    assert!(
        shown.contains("No plugin does the work of `Jobs.plan`"),
        "{shown}"
    );
    let wrong = |from: &str, to: &str, want: &str| {
        assert!(WAKES.contains(from), "{from}");
        let wakes = WAKES.replace(from, to);
        let files = [("a.drip", APP), ("plugins/wakes.drip", &*wakes)];
        let (_, code, shown) = drip("stand_in_wrong", &files, &["check", "a.drip"]);
        assert_eq!(code, 1, "{shown}");
        assert!(shown.contains(want), "{shown}");
    };
    wrong(
        "  planned() -> int { count }\n",
        "",
        "This doesn't say what `Jobs.planned` does",
    );
    wrong(
        "    Clock.wake(name, at)\n",
        "    wait(1s)\n",
        "Nobody waits for `Jobs.plan`, so it can't pause",
    );
    wrong(
        "test answer Jobs {",
        "test answer Http {",
        "`Http` isn't an effect of this file",
    );
    wrong(
        "test answer Jobs {",
        "test answer Jobs with b {",
        "A stand-in for tests is written here, and no plugin has it",
    );
}

#[test]
fn a_page_offers_both_ways_to_read_rows_and_fields() {
    let files = [
        (
            "plugins/html.drip",
            include_str!("../../../plugins/html.drip"),
        ),
        (
            "page.drip",
            "use html\nfn wrong(page: html.Page, part: html.Part) { page.rows(part) }\n",
        ),
    ];
    let (_, code, text) = drip("html-at", &files, &["at", "page.drip:2:51", "--json"]);
    assert_eq!(code, 0, "{text}");
    for name in ["rows", "rows_of", "field", "fields"] {
        assert!(text.contains(&format!("{name}(..)")), "{text}");
    }
    let (_, code, text) = drip("html-at", &files, &["check", "page.drip"]);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("E010") && text.contains("html.Part") && text.contains("html.rows"),
        "{text}"
    );
}

#[test]
fn app_drip_sets_saved_source_place_for_main_drip() {
    let files = [
        ("app.drip", "saved source in .device\n"),
        (
            "main.drip",
            "saved plain = 0\nsaved source tickets: [text] = load()\nsaved(in: .cache) source news: [text] = load()\nfn load() -> [text]! { [\"ok\"] }\nfn main() -> text { \"{plain} {tickets.value.len} {news.value.len}\" }\n",
        ),
    ];
    let (folder, code, text) = drip("source-place", &files, &["build", "main.drip", "out.mod"]);
    assert_eq!(code, 0, "{text}");
    let bytes = std::fs::read(folder.join("out.mod")).unwrap();
    let module = drip_code::decode(&bytes).unwrap();
    let place = |name: &str| {
        module
            .states
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.place)
    };
    assert_eq!(place("main.plain"), Some(drip_code::Place::Files));
    assert_eq!(place("main.tickets"), Some(drip_code::Place::Device));
    assert_eq!(
        place("main.tickets updated"),
        Some(drip_code::Place::Device)
    );
    assert_eq!(place("main.tickets old"), Some(drip_code::Place::Device));
    assert_eq!(place("main.news"), Some(drip_code::Place::Cache));
}

/// The three commands go through the same steps, so what is wrong for one is wrong for all of them.
#[test]
fn check_test_and_build_find_the_same_mistakes() {
    let source = "source m: int = load(1)";
    // What a function does that both `main` and a test call, what a screen has that it can open, and what of it is a mistake.
    let faults = [
        ("n += 1", "", ""),
        ("if let x = [1, 2].find(x => x == n) { n += x }", "", ""),
        (
            "while n < 3 && n != 7 { n += 1  if n == 2 { break } }",
            "",
            "",
        ),
        (
            "n = other() else { return }  n = [1][0] ?? 0",
            "",
            "6:48: E015",
        ),
        ("n = \"a\"", "", "6:19: E010"),
        ("n = missing", "", "6:19: E006"),
        ("n = other() else { n = 1 }", "", "6:40: E016"),
        ("let a = 1  a = 2", "", "6:26: E030"),
        ("n = numbers.value", "", "6:19: E020"),
        ("open(Later())", source, "5:18: E100"),
    ];
    let marks = |shown: &str| -> Vec<String> {
        let is = |line: &&str| line.starts_with("a.drip:") && line.contains(": E");
        let mut all: Vec<String> = shown.lines().filter(is).map(String::from).collect();
        all.sort();
        all.dedup();
        all
    };
    for (at, (fault, later, want)) in faults.into_iter().enumerate() {
        let text = format!(
            "state n = 0\nfn other() -> int! {{ fail(\"no\") }}\nfn load(at: int) -> int! {{ at }}\n\
             source numbers(at: int): int = load(at)\n\
             screen Later() {{ {later} }}\nfn shared() {{ {fault} }}\n\
             screen Home() {{ text(\"a\")  on open {{ shared() }} }}\n\
             fn main() {{ open(Home()) }}\ntest \"same\" {{ shared() }}\n"
        );
        let run = |args: &[&str]| {
            let (_, code, shown) = drip(&format!("same-{at}"), &[("a.drip", &*text)], args);
            assert_eq!(code != 0, !want.is_empty(), "{args:?} {fault}: {shown}");
            marks(&shown)
        };
        let found = run(&["check", "a.drip"]);
        assert_eq!(found.len(), usize::from(!want.is_empty()), "{found:?}");
        assert!(
            found.iter().all(|it| it[7..].starts_with(want)),
            "{found:?}"
        );
        assert_eq!(found, run(&["test", "a.drip"]), "{fault}");
        assert_eq!(found, run(&["build", "a.drip", "m"]), "{fault}");
    }
}

#[test]
fn drip_test_runs_key_view_reset_and_saved() {
    let app = r#"
state opens = 0
state user = "ada"
state round = 0
state noise = 0

view Profile(key id: text) {
  state draft = 0
  saved stars = 0
  on open { opens += 1 }
  column {
    text("{id}:{draft}:{stars}:{opens}")
    button("Edit") {
      draft += 1
      stars += 1
    }
  }
}

screen Home() {
  column {
    button("Noise") { noise += 1 }
    button("Round") { round += 1 }
    button("Bob") { user = "bob" }
    key(round) {
      key(user) {
        Profile(user)
      }
    }
  }
}

fn main() { open(Home()) }

test "key resets state and on open, keeps unchanged, preserves saved" {
  open(Home())
  check(shows("ada:0:0:1"))
  press("Edit")
  check(shows("ada:1:1:1"))
  press("Noise")
  check(shows("ada:1:1:1"))
  press("Round")
  check(shows("ada:0:1:2"))
  press("Bob")
  check(shows("bob:0:0:3"))
}
"#;
    let (_, code, shown) = drip("key_view", &[("a.drip", app)], &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
}

#[test]
fn a_press_skips_transparent_text_but_can_reach_silent_text() {
    let app = r#"
state tapped = 0
screen Home() {
  box { text("Tap", opacity: 0)  tap { tapped = 1 } }
  box(opacity: 0) { box { text("Tap")  tap { tapped = 2 } } }
  box { text("Tap", opacity: steps(1s, [0: 0, 50: 1, 100: 0]))  tap { tapped = 3 } }
  box { says(.None)  text("Tap")  tap { tapped = 4 } }
}
test "press what can be seen" {
  open(Home())
  press("Tap")
  check(tapped == 4)
  Clock.move(250ms)
  press("Tap")
  check(tapped == 3)
  Clock.move(750ms)
  press("Tap")
  check(tapped == 4)
}
"#;
    let (_, code, shown) = drip("transparent", &[("a.drip", app)], &["test", "a.drip"]);
    assert_eq!(code, 0, "{shown}");
}

#[test]
fn a_short_text_reports_its_own_slice_error() {
    let app = r#"test "short" { check("".slice(0, 1) == "") }"#;
    let (_, code, shown) = drip("short_text", &[("a.drip", app)], &["test", "a.drip"]);
    assert_eq!(code, 1, "{shown}");
    assert!(
        shown.contains("The text is shorter") && !shown.contains("list"),
        "{shown}"
    );
}

#[test]
fn a_conditional_drag_in_a_look_reports_a_drawing_error() {
    let app = r#"
behavior Pull(enabled: bool) {
  let drag = drag(.Down, rest: [0, 88])
  action("Pull") { }
  look { move_y: if enabled { drag.y } else { 0 } }
}
screen Home() { box { Pull(true)  text("hello") } }
fn main() { go(Home()) }
test "open" { open(Home()) }
"#;
    for args in [&["build", "a.drip", "out"][..], &["test", "a.drip"]] {
        let (_, _, shown) = drip("conditional_drag", &[("a.drip", app)], args);
        assert!(
            shown.contains("E100: What a finger does isn't known while drawing"),
            "{shown}"
        );
    }
}
