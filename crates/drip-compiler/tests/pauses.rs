//! What may pause and change state, and the warning about a value that got old during a pause.

use drip_compiler::typed::{DeclKind, Does, ExprKind, StmtKind};
use drip_compiler::{Source, check};

const START: &str = r#"use bank
use bus

type Account { key id: text, balance: int, name: text, limits: [int], owner: Owner }
type Owner { visits: int }

state total = 0
state open_account: Account? = nil
"#;

const BANK: &str = r#"use http
needs Http("bank.example.com")

pub fn pay() -> nil! { Http.post("/pay") else fail }
pub fn price() -> int! {
  let page = Http.get("/price") else fail
  return page.status
}
pub fn work(n: int) -> int { n * 2 }
pub fn twice(run: () -> nil!) -> nil! {
  run() else fail
  run() else fail
}
"#;

/// The mistakes in one function, as places and codes.
fn mistakes(code: &str) -> String {
    let text = format!("{START}{code}");
    let sources = [
        Source {
            name: "app",
            text: &text,
            plugin: false,
        },
        Source {
            name: "bank",
            text: BANK,
            plugin: true,
        },
        Source {
            name: "bus",
            text: include_str!("plugins/bus.drip"),
            plugin: false,
        },
        Source {
            name: "http",
            text: include_str!("plugins/http.drip"),
            plugin: true,
        },
    ];
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    check(&sources)
        .errors
        .iter()
        .map(|error| error.show_in(&files))
        .collect()
}

/// Functions that write an old value back.
const OLD: [(&str, &str); 26] = [
    (
        "the example of the spec",
        "fn f(a: Account) {
  let left = a.balance - 100
  bank.pay() else { return }
  a.balance = left
}",
    ),
    (
        "a pause inside a helper",
        "fn wait_for_it() { wait(1s) }
fn f(a: Account) {
  let left = a.balance - 100
  wait_for_it()
  a.balance = left
}",
    ),
    (
        "a pause that only happens in a branch",
        "fn f(a: Account, slow: bool) {
  let left = a.balance - 100
  if slow { wait(1s) }
  a.balance = left
}",
    ),
    (
        "a pause in one case of a match",
        "fn f(a: Account, err: Error) {
  let left = a.balance - 100
  match err {
    .Offline => { wait(1s) }
    _ => { }
  }
  a.balance = left
}",
    ),
    (
        "read in a branch",
        "fn f(a: Account, all: bool) {
  let left = if all { 0 } else { a.balance - 100 }
  wait(1s)
  a.balance = left
}",
    ),
    (
        "written in a branch",
        "fn f(a: Account, all: bool) {
  let left = a.balance - 100
  wait(1s)
  if all { a.balance = left }
}",
    ),
    (
        "over several names",
        "fn f(a: Account) {
  let now = a.balance
  let less = now - 100
  wait(1s)
  let more = less + 1
  a.balance = max(0, more)
}",
    ),
    (
        "over a `var`",
        "fn f(a: Account) {
  var left = 0
  left += a.balance
  wait(1s)
  a.balance = left
}",
    ),
    (
        "read and paused in one expression",
        "fn seats() -> int {
  wait(1s)
  return 1
}
fn f(a: Account) { a.balance = a.balance - seats() }",
    ),
    (
        "a loop that comes around",
        "fn f(a: Account) {
  var left = a.balance
  for i in 0..3 {
    a.balance = left
    wait(1s)
  }
}",
    ),
    (
        "a pause in a loop that may not run",
        "fn f(a: Account, times: int) {
  let left = a.balance
  for i in 0..times { wait(1s) }
  a.balance = left
}",
    ),
    (
        "another name for the same record",
        "fn f(a: Account) {
  let same = a
  let left = a.balance - 100
  wait(1s)
  same.balance = left
}",
    ),
    (
        "a field inside a field",
        "fn f(a: Account) {
  let seen = a.owner.visits + 1
  wait(1s)
  a.owner.visits = seen
}",
    ),
    (
        "a state",
        "fn f() {
  let more = total + 1
  wait(1s)
  total = more
}",
    ),
    (
        "a list that is copied and written back",
        "fn f(a: Account) {
  var copy = a.limits
  copy.push(3)
  wait(1s)
  a.limits = copy
}",
    ),
    (
        "a place in a list",
        "fn f(a: Account, i: int) {
  let limit = a.limits[i]
  wait(1s)
  a.limits[i] = limit * 2
}",
    ),
    (
        "a helper that writes",
        "fn put(a: Account, left: int) { a.balance = left }
fn f(a: Account) {
  let left = a.balance - 100
  wait(1s)
  put(a, left)
}",
    ),
    (
        "a helper that pauses and then writes what it was given",
        "fn put(a: Account, left: int) {
  wait(1s)
  a.balance = left
}
fn f(a: Account) { put(a, a.balance - 100) }",
    ),
    (
        "a helper that reads and then pauses",
        "fn less(a: Account) -> int {
  let left = a.balance - 100
  wait(1s)
  return left
}
fn f(a: Account) { a.balance = less(a) }",
    ),
    (
        "a function that is passed in and pauses",
        "fn f(a: Account) {
  let left = a.balance - 100
  bank.twice(() => bank.pay()) else { return }
  a.balance = left
}",
    ),
    (
        "a function that is passed in and writes",
        "fn f(a: Account) {
  let left = a.balance - 100
  bank.twice(() => {
    a.balance = left
    bank.pay() else fail
  }) else { return }
}",
    ),
    (
        "a small function with a name",
        "fn f(a: Account) {
  let left = a.balance - 100
  let rest = () => { wait(1s) }
  rest()
  a.balance = left
}",
    ),
    (
        "an input that is a function",
        "fn f(a: Account, run: () -> nil) {
  let left = a.balance - 100
  run()
  a.balance = left
}",
    ),
    (
        "the block after `else`",
        "fn f(a: Account) {
  let before = a.balance
  a.balance = 0
  bank.pay() else {
    a.balance = before
    return
  }
}",
    ),
    (
        "in the event of a view",
        "view V(a: Account) {
  button(\"Pay\") {
    let left = a.balance - 100
    wait(1s)
    a.balance = left
  }
}",
    ),
    (
        "a value that was drawn",
        "view V(a: Account) {
  let left = a.balance - 100
  button(\"Pay\") {
    wait(1s)
    a.balance = left
  }
}",
    ),
];

/// Functions that do nothing of the kind.
const FINE: [(&str, &str); 22] = [
    (
        "read again after the pause",
        "fn f(a: Account) {
  let old = a.balance
  wait(1s)
  let left = a.balance - 100
  a.balance = left
}",
    ),
    (
        "in one step",
        "fn f(a: Account) {
  wait(1s)
  a.balance -= 100
}",
    ),
    (
        "in one step, with a value from before",
        "fn f(a: Account) {
  let part = div(a.balance, 2)
  wait(1s)
  a.balance -= part
}",
    ),
    (
        "another field",
        "fn f(a: Account) {
  let seen = a.balance
  wait(1s)
  a.owner.visits = seen
}",
    ),
    (
        "another record",
        "fn f(a: Account, b: Account) {
  let left = a.balance
  wait(1s)
  b.balance = left
}",
    ),
    (
        "another place in a list",
        "fn f(a: Account, i: int, j: int) {
  let limit = a.limits[i]
  wait(1s)
  a.limits[j] = limit
}",
    ),
    (
        "an input that can't change",
        "fn f(a: Account, left: int) {
  wait(1s)
  a.balance = left
}",
    ),
    (
        "a copy that is kept on purpose",
        "fn f(a: Account) {
  let before = a.balance
  wait(1s)
  if a.balance != before { toast(\"It was {before}\") }
}",
    ),
    (
        "written before the pause",
        "fn f(a: Account) {
  let left = a.balance - 100
  a.balance = left
  wait(1s)
}",
    ),
    (
        "no pause at all",
        "fn f(a: Account) {
  let left = bank.work(a.balance)
  a.balance = left
}",
    ),
    (
        "a branch that pauses and leaves",
        "fn f(a: Account, slow: bool) {
  let left = a.balance - 100
  if slow {
    wait(1s)
    return
  }
  a.balance = left
}",
    ),
    (
        "read again in each round",
        "fn f(a: Account) {
  for i in 0..3 {
    let left = a.balance - 1
    a.balance = left
    wait(1s)
  }
}",
    ),
    (
        "a value from the network",
        "fn f(a: Account) {
  let price = bank.price() else { return }
  a.balance = price
}",
    ),
    (
        "only asked about",
        "fn f(a: Account) {
  let empty = if a.balance > 0 { 1 } else { 0 }
  wait(1s)
  a.balance = empty
}",
    ),
    (
        "a `var` that is set again",
        "fn f(a: Account) {
  var left = a.balance
  wait(1s)
  left = 5
  a.balance = left
}",
    ),
    (
        "a name for a record that can change",
        "fn f() {
  let first = open_account else { return }
  let left = first.balance
  wait(1s)
  let second = open_account else { return }
  second.balance = left
}",
    ),
    (
        "the time, which nobody waits for",
        "fn f(a: Account) {
  let left = a.balance
  let now = Clock.now()
  a.balance = left
}",
    ),
    (
        "a new record",
        "fn f(a: Account) -> Account {
  let left = a.balance
  wait(1s)
  return Account { ..a, id: \"new\", balance: left }
}",
    ),
    (
        "a helper that writes another field",
        "fn put(a: Account, name: text) { a.name = name }
fn f(a: Account) {
  let left = a.balance
  wait(1s)
  put(a, \"{left}\")
}",
    ),
    (
        "a helper that reads again",
        "fn less(a: Account) -> int { a.balance - 100 }
fn f(a: Account) {
  let left = less(a)
  wait(1s)
  a.balance = less(a)
}",
    ),
    (
        "a helper for another record",
        "fn put(a: Account, left: int) { a.balance = left }
fn f(a: Account, b: Account) {
  let left = a.balance
  wait(1s)
  put(b, left)
}",
    ),
    (
        "the block after `else` that leaves",
        "fn f(a: Account) {
  let left = a.balance
  let note = open_account else {
    wait(1s)
    return
  }
  a.balance = left
}",
    ),
];

#[test]
fn pure_helper_on_fresh_record_still_warns_w01() {
    let code = "fn read_balance(a: Account) -> int { a.balance }
fn f() {
  let a = Account { id: \"1\", name: \"Ada\", balance: 100 }
  let left = read_balance(a)
  wait(1s)
  a.balance = left - 10
}";
    let got = mistakes(code);
    assert_eq!(got.matches(": warning W01: ").count(), 1, "{got}");
}

/// Only what is near a pause is followed. These are far from it at first sight.
#[test]
fn an_old_value_is_seen_from_afar() {
    let through_a_let = "let bank = Account { id: \"1\", name: \"Ada\", balance: 100 }
fn left() -> int { bank.balance }
fn f() {
  let old = left()
  wait(1s)
  bank.balance = old - 10
}";
    let in_a_circle = "fn both(a: Account) {
  second(a, 1)
  first(a, 1)
}
fn first(a: Account, n: int) {
  let left = second(a, n)
  wait(1s)
  a.balance = left - 1
}
fn second(a: Account, n: int) -> int {
  if n > 0 { first(a, n - 1) }
  return a.balance
}";
    let pauses_in_what_it_calls = "fn left(a: Account, run: () -> nil) -> int {
  let left = a.balance
  run()
  return left
}
fn f(a: Account) { a.balance = left(a, () => { }) - 1 }";
    for code in [through_a_let, in_a_circle, pauses_in_what_it_calls] {
        let got = mistakes(code);
        assert_eq!(got.matches(": warning W01: ").count(), 1, "{code}\n{got}");
    }
}

/// Each function calls the next one, which is deeper than the stack of a thread.
#[test]
fn a_long_way_to_a_pause() {
    let mut code = String::new();
    for i in 0..20_000 {
        code += &format!("fn f{i}(a: Account) {{ f{}(a) }}\n", i + 1);
    }
    code += "fn f20000(a: Account) {\n  let left = a.balance\n  wait(1s)\n  a.balance = left\n}";
    let got = mistakes(&code);
    assert_eq!(got.matches(": warning W01: ").count(), 1, "{got}");
}

#[test]
fn an_old_value_is_seen() {
    let mut wrong = String::new();
    for (name, code) in OLD {
        let mistakes = mistakes(code);
        if mistakes.matches(": warning W01: ").count() != 1 || mistakes.contains(": E0") {
            wrong += &format!("== {name}\n{mistakes}");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_fresh_value_is_left_alone() {
    let mut wrong = String::new();
    for (name, code) in FINE {
        let mistakes = mistakes(code);
        if !mistakes.is_empty() {
            wrong += &format!("== {name}\n{mistakes}");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn the_warning_shows_the_way_to_the_pause() {
    let code = "fn put(a: Account, left: int) {
  bank.pay() else { return }
  a.balance = left
}
fn f(a: Account) { put(a, a.balance - 100) }";
    let expected = "\
app:13:20: warning W01: `put` sets `a.balance` to a value that is older than its pause
  13 | fn f(a: Account) { put(a, a.balance - 100) }
     |                    ^^^^^^^^^^^^^^^^^^^^^^^
  app:13:27: it was read here, before the pause
  13 | fn f(a: Account) { put(a, a.balance - 100) }
     |                           ^^^^^^^^^
  app:10:3: others can change it during this pause
  10 |   bank.pay() else { return }
     |   ^^^^^^^^^^
  bank:4:24: `pay` pauses here, at `Http.post`
  4 | pub fn pay() -> nil! { Http.post(\"/pay\") else fail }
    |                        ^^^^^^^^^^^^^^^^^
  app:11:3: it's set here
  11 |   a.balance = left
     |   ^^^^^^^^^^^^^^^^
  Fix: read it again after the pause, or change it in one step, such as `a.balance += ..`
";
    assert_eq!(mistakes(code), expected);
}

/// The next step reads from each call whether it can fail, pause or change state.
#[test]
fn every_call_knows_what_it_does() {
    let code = "fn plain(n: int) -> int { n }
fn sets(n: int) -> int {
  total = n
  return n
}
fn run(f: (int) -> int) -> int { f(1) }
fn each() {
  plain(1)
  sets(1)
  run(plain)
  run(sets)
  run(n => sets(n))
  [1].map(n => plain(n))
  wait(1s)
  toast(\"done\")
  bank.pay() else { return }
}";
    let text = format!("{START}{code}");
    let sources = [
        Source {
            name: "app",
            text: &text,
            plugin: false,
        },
        Source {
            name: "bank",
            text: BANK,
            plugin: true,
        },
        Source {
            name: "bus",
            text: include_str!("plugins/bus.drip"),
            plugin: false,
        },
        Source {
            name: "http",
            text: include_str!("plugins/http.drip"),
            plugin: true,
        },
    ];
    let app = check(&sources).app.expect("it builds");
    let each = app.decls.iter().find(|decl| decl.name == "each").unwrap();
    let DeclKind::Fn(function) = &each.kind else {
        panic!()
    };
    let does: Vec<Does> = function
        .body
        .iter()
        .flat_map(|body| &body.block.statements)
        .map(|statement| match &statement.kind {
            StmtKind::Expr { value, .. } => match &value.kind {
                ExprKind::Call(call) => call.does,
                _ => panic!(),
            },
            _ => panic!(),
        })
        .collect();
    let does_what = |fails, pauses, changes| Does {
        fails,
        pauses,
        changes,
    };
    let nothing = Does::default();
    let changes = does_what(false, false, true);
    assert_eq!(
        does,
        [
            nothing,
            changes,
            nothing,
            changes,
            changes,
            nothing,
            does_what(false, true, false),
            changes,
            does_what(true, true, false),
        ]
    );
    assert_eq!(function.does, does_what(false, true, true));
}

#[test]
fn branches_and_loop_exits_keep_exact_pause_state() {
    let nested = "fn f(a: Account, x: bool, y: bool) {
  let left = a.balance
  if x {
    if y { wait(1s) } else { }
  } else {
    let other = 1
  }
  a.balance = left
}";
    assert_eq!(mistakes(nested).matches(": warning W01: ").count(), 1);

    let break_after_pause = "fn f(a: Account, stop: bool) {
  let left = a.balance
  for i in 0..3 {
    wait(1s)
    if stop { break }
  }
  a.balance = left
}";
    assert_eq!(
        mistakes(break_after_pause)
            .matches(": warning W01: ")
            .count(),
        1
    );

    let match_return = "fn f(a: Account, err: Error) {
  let left = a.balance
  match err {
    .Offline => {
      wait(1s)
      return
    }
    _ => { }
  }
  a.balance = left
}";
    assert_eq!(mistakes(match_return), "");
}
