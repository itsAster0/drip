//! Every rule of the spec, with a program that builds and one that doesn't. `rules.txt` has them, with the message word for word.
//! After a change to a message, `DRIP_WRITE=1` writes the new ones, to be read before they are kept.

use drip_compiler::{Source, check};
use std::fmt::Write;

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const RULES: &str = include_str!("rules.txt");

const OTHERS: [(&str, &str, bool); 6] = [
    ("http", include_str!("plugins/http.drip"), true),
    ("alerts", include_str!("plugins/alerts.drip"), true),
    ("push", include_str!("plugins/push.drip"), true),
    ("camera", include_str!("plugins/camera.drip"), true),
    ("background", include_str!("plugins/background.drip"), true),
    ("bus", include_str!("plugins/bus.drip"), false),
];

/// The files in `code`, where `>>> name` starts another one.
fn sources(code: &str) -> Vec<Source<'_>> {
    let mut sources = vec![];
    for (at, part) in code.split(">>> ").enumerate() {
        let (name, text) = if at == 0 {
            ("app", part)
        } else {
            part.split_once('\n').unwrap()
        };
        let (name, plugin) = name
            .strip_suffix(" plugin")
            .map_or((name, false), |name| (name, true));
        sources.push(Source { name, text, plugin });
    }
    for (name, text, plugin) in OTHERS {
        sources.push(Source { name, text, plugin });
    }
    sources
}

fn mistakes(code: &str) -> String {
    show(&sources(code))
}

fn show(sources: &[Source]) -> String {
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let errors = check(sources).errors;
    errors.iter().map(|error| error.show_in(&files)).collect()
}

struct Rule {
    name: &'static str,
    good: &'static str,
    bad: &'static str,
    says: &'static str,
}

fn rules() -> Vec<Rule> {
    let rules: Vec<Rule> = RULES
        .split("=== ")
        .skip(1)
        .map(|rule| {
            let (name, rest) = rule.split_once("\n--- good\n").unwrap();
            let (good, rest) = rest.split_once("--- bad\n").unwrap();
            let (bad, says) = rest.split_once("--- says\n").unwrap_or((rest, ""));
            Rule {
                name,
                good,
                bad,
                says,
            }
        })
        .collect();
    assert!(rules.len() > 100, "only {} rules", rules.len());
    rules
}

fn fix(sources: &[Source]) -> Vec<String> {
    drip_compiler::fix(sources, &[], &maker::run)
}

#[test]
fn every_rule_has_a_program_that_builds() {
    let mut shown = String::new();
    for rule in rules() {
        let mistakes = mistakes(rule.good);
        if !mistakes.is_empty() {
            write!(shown, "=== {}\n{mistakes}", rule.name).unwrap();
        }
    }
    assert!(shown.is_empty(), "{shown}");
}

#[test]
fn every_rule_has_a_program_that_does_not_build() {
    let write = std::env::var_os("DRIP_WRITE").is_some();
    let (mut shown, mut all) = (String::new(), String::new());
    for Rule {
        name,
        good,
        bad,
        says,
    } in rules()
    {
        let mistakes = mistakes(bad);
        write!(
            all,
            "=== {name}\n--- good\n{good}--- bad\n{bad}--- says\n{mistakes}"
        )
        .unwrap();
        if mistakes != says || mistakes.is_empty() {
            write!(
                shown,
                "=== {name}\nit says\n{mistakes}and should say\n{says}"
            )
            .unwrap();
        }
    }
    if write {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rules.txt"), all).unwrap();
        return;
    }
    assert!(shown.is_empty(), "{shown}");
}

/// One mistake gives one error, so nobody has to find out which of them counts.
#[test]
fn one_mistake_gives_one_message() {
    for rule in rules() {
        let heads = rule.says.lines().filter(|line| {
            line.contains(": E0") || line.contains(": E1") || line.contains(": warning W0")
        });
        assert_eq!(heads.count(), 1, "{}", rule.name);
    }
}

/// `drip fix` only makes changes with one right answer, so nothing may be left to do after them.
#[test]
fn what_fix_changes_builds() {
    let (mut fixed, mut shown) = (0, String::new());
    for rule in rules() {
        let sources = sources(rule.bad);
        let changes = check(&sources).errors.iter().any(|it| !it.edits.is_empty());
        let texts = fix(&sources);
        let same = texts.iter().zip(&sources).all(|(new, old)| new == old.text);
        assert_eq!(same, !changes, "{}", rule.name);
        if !changes {
            continue;
        }
        fixed += 1;
        let now: Vec<Source> = sources
            .iter()
            .zip(&texts)
            .map(|(source, text)| Source { text, ..*source })
            .collect();
        let left = show(&now);
        if !left.is_empty() {
            write!(shown, "=== {}\n{}{left}", rule.name, texts[0]).unwrap();
        }
    }
    assert!(shown.is_empty(), "{shown}");
    assert!(fixed > 15, "only {fixed} can be fixed");
}

/// What people write, what the message says to write instead, and the line with that in it.
#[test]
fn a_name_from_another_language_gets_its_counterpart() {
    for (wrong, says, right) in [
        ("let a = xs.first", "xs.get(0)", "let a = xs.get(0)"),
        (
            "let a = xs.first == 1",
            "xs.get(0)",
            "let a = xs.get(0) == 1",
        ),
        (
            "let a = xs.first(x => x > 1)",
            "xs.find",
            "let a = xs.find(x => x > 1)",
        ),
        ("let a = xs.first()", "xs.get(0)", "let a = xs.get(0)"),
        ("let a = xs.firstOrNull()", "xs.get(0)", "let a = xs.get(0)"),
        ("let a = xs.size", "xs.len", "let a = xs.len"),
        ("let a = xs.length", "xs.len", "let a = xs.len"),
        ("let a = xs.size()", "xs.len", "let a = xs.len"),
        (
            "let a = !xs.isEmpty",
            "xs.len == 0",
            "let a = !(xs.len == 0)",
        ),
        ("let a = xs.isEmpty()", "xs.len == 0", "let a = xs.len == 0"),
        (
            "let a = name.isEmpty()",
            "name.len == 0",
            "let a = name.len == 0",
        ),
        ("let a = m.isNotEmpty()", "m.len > 0", "let a = m.len > 0"),
        ("xs.append(1)", "xs.push", "xs.push(1)"),
        ("xs.push_back(1)", "xs.push", "xs.push(1)"),
        ("xs.add(1)", "xs.push", "xs.push(1)"),
        ("xs.removeAt(0)", "xs.remove", "xs.remove(0)"),
        ("m.delete(\"a\")", "m.remove", "m.remove(\"a\")"),
        ("let a = xs.contains(1)", "xs.has", "let a = xs.has(1)"),
        ("let a = xs.sorted()", "xs.sort", "let a = xs.sort()"),
        (
            "let a = xs.maxBy(x => -x)",
            "xs.max",
            "let a = xs.max(x => -x)",
        ),
        (
            "xs.forEach(x => toast(\"{x}\"))",
            "for item in xs { }",
            "for x in xs { toast(\"{x}\") }",
        ),
        ("let a: Boolean = true", "bool", "let a: bool = true"),
        ("let a: Double = 1.5", "num", "let a: num = 1.5"),
    ] {
        let program = |line: &str| {
            format!(
                "fn f(xs_now: [int], name: text) {{\n  var xs = xs_now\n  var m = [\"a\": 1]\n  xs.push(m.len + name.len)\n  {line}\n}}\n"
            )
        };
        let text = program(wrong);
        let sources = sources(&text);
        let errors = check(&sources).errors;
        let errors: Vec<_> = errors.iter().filter(|error| !error.warning).collect();
        assert_eq!(errors.len(), 1, "{wrong}: {errors:?}");
        assert_eq!(
            errors[0].fix.as_deref(),
            Some(&*format!("write `{says}`")),
            "{wrong}"
        );
        // A change that is made without asking is the right one.
        if !errors[0].edits.is_empty() {
            assert_eq!(fix(&sources)[0], program(right), "{wrong}");
        }
        let text = program(right);
        let left = check(&self::sources(&text)).errors;
        let left: Vec<_> = left.iter().filter(|error| !error.warning).collect();
        assert!(left.is_empty(), "{right}: {left:?}");
    }
}

#[test]
fn fix_makes_exactly_these_changes() {
    let habits = "\
import bus
const size = 'big';
function f(n: int) -> int? {
  if n === 1 and n != 2 { return null };
  return nil // Not found;
}
view Row() { text('{size}') }
";
    let fixed = "\
use bus
let size = \"big\"
fn f(n: int) -> int? {
  if n == 1 && n != 2 { return nil }
  return nil // Not found;
}
view Row() { text('{size}') }
";
    assert_eq!(fix(&sources(habits))[0], fixed);
    // Two files are missing here, and both changes go to the same place.
    let two =
        "fn f() { bus.fetch_stop() else { return } }\non Push.opened { x => toast(x.title) }\n";
    let both = "use bus\nuse push\nfn f() { bus.fetch_stops() else { return } }\non Push.opened { x => toast(x.title) }\n";
    let texts = fix(&sources(two));
    assert_eq!(
        texts[0].replace("use push\nuse bus", "use bus\nuse push"),
        both
    );
}

#[test]
fn same_type_inputs_are_not_blamed_on_order() {
    let shown = show(&sources("fn f() -> int { div(1s, 1m) }\n"));
    assert!(
        shown.contains("`1s` is a `duration`, but the input `a` of `div` takes an `int`"),
        "{shown}"
    );
    assert!(
        shown.contains("`1m` is a `duration`, but the input `b` of `div` takes an `int`"),
        "{shown}"
    );
    assert!(!shown.contains("in the order of the inputs"), "{shown}");
}

#[test]
fn a_branch_of_fail_is_one_expression_even_after_a_fix() {
    let text = r#"fn get() -> int! { fail(.Offline) }
fn read(a: bool) -> int! {
  let n = get() else err { fail(if a { "one" } else { err.message }) }
  return n
}"#;
    let repaired = fix(&sources(text));
    assert_eq!(repaired[0], text.replace("err.message", "err"));
    let wrong =
        mistakes("fn f(a: bool) -> int! { fail(if a { \"one\" } else { .Offline }, \"extra\") }");
    assert!(wrong.contains("E010") && wrong.contains("Error"), "{wrong}");
}

#[test]
fn fix_renames_old_direction_and_move_words() {
    let before = "\
look card.shifted {
  move: 4
  move_down: 8
  pressed { move: 6  move_down: 10 }
  dark { move_down: 12 }
}

fn label(w: Way) -> text {
  match w {
    .Sideways => \"across\"
    .Upright => \"down\"
    _ => \"other\"
  }
}

behavior SlideA() {
  let a = drag(.Sideways)
  action(\"A\") { }
  look {
    move: a.x
    pressed { move: a.x }
  }
}

behavior SlideB() {
  let b = drag(.sideways)
  action(\"B\") { }
  look { move: b.x }
}

behavior SlideC() {
  let c = drag(.Upright)
  action(\"C\") { }
  look {
    move_down: c.y
    pressed { move_down: c.y }
  }
}

behavior SlideD() {
  let d = drag(.upright)
  action(\"D\") { }
  look { move_down: d.y }
}

screen Home() {
  let w1 = Way.Sideways
  let w2 = Way.Upright
  let ok = has look.move && has look.move_down
  let where = scrolled()
  column {
    text(\"{label(w1)} {label(w2)} {ok}\")
    box(move: 10, move_down: where.follow([0: 0, 100: -20])) {
      SlideA()
      SlideC()
      text(\"Card\")
    }
    box {
      SlideB()
      SlideD()
      text(\"More\")
    }
    card(.shifted, move: over(300ms, at => at * 12), move_down: 5) { text(\"Moved\") }
  }
}

fn main() { go(Home()) }
";
    let expected = "\
look card.shifted {
  move_x: 4
  move_y: 8
  pressed { move_x: 6  move_y: 10 }
  dark { move_y: 12 }
}

fn label(w: Way) -> text {
  match w {
    .Across => \"across\"
    .Down => \"down\"
    _ => \"other\"
  }
}

behavior SlideA() {
  let a = drag(.Across)
  action(\"A\") { }
  look {
    move_x: a.x
    pressed { move_x: a.x }
  }
}

behavior SlideB() {
  let b = drag(.Across)
  action(\"B\") { }
  look { move_x: b.x }
}

behavior SlideC() {
  let c = drag(.Down)
  action(\"C\") { }
  look {
    move_y: c.y
    pressed { move_y: c.y }
  }
}

behavior SlideD() {
  let d = drag(.Down)
  action(\"D\") { }
  look { move_y: d.y }
}

screen Home() {
  let w1 = Way.Across
  let w2 = Way.Down
  let ok = has look.move_x && has look.move_y
  let where = scrolled()
  column {
    text(\"{label(w1)} {label(w2)} {ok}\")
    box(move_x: 10, move_y: where.follow([0: 0, 100: -20])) {
      SlideA()
      SlideC()
      text(\"Card\")
    }
    box {
      SlideB()
      SlideD()
      text(\"More\")
    }
    card(.shifted, move_x: over(300ms, at => at * 12), move_y: 5) { text(\"Moved\") }
  }
}

fn main() { go(Home()) }
";
    let after = fix(&sources(before));
    assert_eq!(after[0], expected);
    let errors: Vec<_> = check(&sources(&after[0]))
        .errors
        .into_iter()
        .filter(|it| !it.warning)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn drag_at_and_both_rest_checks_and_fix() {
    // Literal `rest` and `at` are rewritten by `drip fix`, even together with old `Way` names.
    let before = "\
behavior PullA() {
  let d = drag(.Upright, rest: [0, 72], at: 1)
  action(\"Pull\") { }
  look { move_down: d.y }
}
behavior PullB() {
  let d = drag(.Across, rest: [-100, 0, 100], at: 0)
  action(\"Slide\") { }
  look { move_x: d.x }
}
screen Home() {
  box { PullA()  text(\"A\") }
  box { PullB()  text(\"B\") }
}
fn main() { go(Home()) }
";
    let expected = "\
behavior PullA() {
  let d = drag(.Down, rest: [0, 72], place: 72)
  action(\"Pull\") { }
  look { move_y: d.y }
}
behavior PullB() {
  let d = drag(.Across, rest: [-100, 0, 100], place: -100)
  action(\"Slide\") { }
  look { move_x: d.x }
}
screen Home() {
  box { PullA()  text(\"A\") }
  box { PullB()  text(\"B\") }
}
fn main() { go(Home()) }
";
    let after = fix(&sources(before));
    assert_eq!(after[0], expected);
    let errors: Vec<_> = check(&sources(&after[0]))
        .errors
        .into_iter()
        .filter(|it| !it.warning)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");

    // Non-literal `at:` explains `place:` and is not rewritten blindly.
    let dynamic_at = "\
behavior Pull(works: bool) {
  let d = drag(.Down, rest: [0, 72], at: if works { 1 } else { 0 })
  action(\"Pull\") { }
}
";
    let msg = mistakes(dynamic_at);
    assert!(msg.contains("place:"), "{msg}");
    assert!(msg.contains("rest: [0, 72], place: 72"), "{msg}");
    assert_eq!(fix(&sources(dynamic_at))[0], dynamic_at);

    // `rest` with `.Both` is a compile-time mistake.
    let both_rest = "\
behavior Free() {
  let d = drag(.Both, rest: [0, 100])
  action(\"Move\") { }
}
";
    let msg = mistakes(both_rest);
    assert!(
        msg.contains("`rest` can't be used with `Way.Both`"),
        "{msg}"
    );

    // `.Both` clashes with `.Across` or `.Down` on the same part.
    let clash = "\
behavior A() { let d = drag(.Both)  action(\"A\") { } }
behavior B() { let d = drag(.Across)  action(\"B\") { } }
screen Home() { box { A()  B()  text(\"x\") } }
";
    let msg = mistakes(clash);
    assert!(msg.contains("E072"), "{msg}");
}

#[test]
fn key_view_checks_types_looks_and_contextual_key_word() {
    let valid = "\
type UserId = new int
type User { key id: UserId, name: text }
type Pair { key: text, val: int }
enum Tab { Home, Settings }

view Row(key id: int, label: text) {
  saved note = \"\"
  text(\"{label} {note}\")
}
view Named(key: text) { text(key) }
view Boxed<K: Key>(k: K, body: view) { key(k) { body() } }

screen Home(user: User, tab: Tab) {
  let key_val = 1
  column {
    key(key_val) { text(\"int\") }
    key(\"abc\") { text(\"text\") }
    key(tab) { text(\"enum\") }
    key(user.id) { text(\"new\") }
    key(user) { text(\"record\") }
    key(true) { text(\"bool\") }
    key(1.5) { text(\"num\") }
    Boxed(tab) { Row(1, \"r\") }
    Named(key: Pair { key: \"k\", val: 1 }.key)
  }
}

fn plain() -> int {
  let key = 42
  return key
}

fn main() { go(Home(User { id: UserId(1), name: \"A\" }, .Home)) }
";
    let errors: Vec<_> = check(&sources(valid))
        .errors
        .into_iter()
        .filter(|it| !it.warning)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");

    // Unkeyed record, list, enum with payload, and optional are refused.
    for (label, code) in [
        (
            "list",
            "screen S() { key([1, 2]) { text(\"x\") } }\nfn main() { go(S()) }\n",
        ),
        (
            "unkeyed record",
            "type Plain { a: int }\nscreen S(p: Plain) { key(p) { text(\"x\") } }\nfn main() { go(S(Plain { a: 1 })) }\n",
        ),
        (
            "payload enum",
            "enum Kind { One(n: int) }\nscreen S(k: Kind) { key(k) { text(\"x\") } }\nfn main() { go(S(.One(1))) }\n",
        ),
        (
            "maybe",
            "screen S(n: int?) { key(n) { text(\"x\") } }\nfn main() { go(S(nil)) }\n",
        ),
    ] {
        let msg = mistakes(code);
        assert!(msg.contains("can't be a `key`"), "{label}: {msg}");
    }

    // `key` takes no look, `shared`, or `mark`.
    let with_look = "screen S() { key(1, pad: 8) { text(\"x\") } }\nfn main() { go(S()) }\n";
    let msg = mistakes(with_look);
    assert!(
        msg.contains("`key` isn't a part of its own, so it takes no look"),
        "{msg}"
    );
    let with_mark = "screen S() { key(1, mark: \"a\") { text(\"x\") } }\nfn main() { go(S()) }\n";
    assert!(mistakes(with_mark).contains("`mark` works on a part or view, not on `key`"));
    let with_shared =
        "screen S() { key(1, shared: \"a\") { text(\"x\") } }\nfn main() { go(S()) }\n";
    assert!(mistakes(with_shared).contains("`shared` works on a box or view, not on `key`"));
}
