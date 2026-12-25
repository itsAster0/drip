//! W08: a loop that copies a list or map of a state or a record each time it changes it. It only speaks up where that is clear.

use drip_compiler::{Source, check};

const BEGIN: &str = "\
use http
needs Http(\"a.com\")
type Day { key id: int, notes: [int], by: [text: int], next: Day? }
scope Account(key id: int) { state items: [int] = [] }
state all: [int] = []
state seen: [int: int] = [:]
state grid: [[int]] = []
state days: [Day] = []
state today: Day? = nil
let MOST = 5
";

/// The lines with a warning, counted from the first one after [`BEGIN`].
fn warned(code: &str) -> Vec<usize> {
    let text = format!("{BEGIN}{code}\n");
    let http = include_str!("plugins/http.drip");
    let source = |name, text, plugin| Source { name, text, plugin };
    let checked = check(&[source("app", &text, false), source("http", http, true)]);
    let files = [("app", &*text), ("http", http)];
    let shown = |it: &drip_compiler::Error| it.show_in(&files);
    let others = checked.errors.iter().filter(|it| it.code != "W08");
    let others: String = others.map(shown).collect();
    assert!(others.is_empty(), "{code}\n{others}");
    let begin = BEGIN.lines().count();
    let all = checked.errors.iter();
    all.map(|it| text[..it.span.start].lines().count() - begin)
        .collect()
}

#[test]
fn a_loop_that_copies_a_list_each_time() {
    for code in [
        "fn f(n: int) { for i in 0..n { all.push(i) } }",
        "fn f(n: int) { for i in 0..n { all[i] = i } }",
        "fn f(n: int) { for i in 0..n { all[i] += 1 } }",
        "fn f() { while all.len > 0 { all.remove(0) } }",
        "fn f(xs: [int]) { for x in xs { all.insert(0, x) } }",
        "fn f(xs: [int]) { for x in xs { seen[x] = 1 } }",
        "fn f(xs: [int]) { for x in xs { seen.remove(x) } }",
        "fn f(xs: [int]) { for x in xs { if x > 3 { all.push(x) } } }",
        "fn f(xs: [int]) { for x in xs { if !all.has(x) { all.push(x) } } }",
        // A field of a record that is the same in each round
        "fn f(day: Day, xs: [int]) { for x in xs { day.notes.push(x) } }",
        "fn f(day: Day, xs: [int]) { for x in xs { day.by[\"a\"] = x } }",
        "fn f(xs: [int]) { for x in xs { days[0].notes.push(x) } }",
        "fn f(xs: [int]) { let day = days[0]  for x in xs { day.notes.push(x) } }",
        "fn f(account: Account, xs: [int]) { for x in xs { account.items.push(x) } }",
        // A fixed place in a list of lists
        "fn f(xs: [int]) { for x in xs { grid[0].push(x) } }",
        // Few rounds in each of many
        "fn f(xs: [int]) { for x in xs { for i in 0..3 { all.push(x + i) } } }",
        "fn f() { for x in 0..50 { for y in 0..50 { all.push(x * y) } } }",
        "fn f() { for x in 0..101 { all.push(x) } }",
        // The end of the inner loop doesn't end the outer one.
        "fn f(xs: [int]) { for x in xs { for y in xs { if x == y { all.push(x)  break } } } }",
        // It goes on after a `continue`.
        "fn f(xs: [int]) { for x in xs { if x > 3 { all.push(x)  continue } } }",
        // In what a tap does, and in a state of a view
        "screen S() { button(\"Go\") { for i in 0..all.len { all[i] = 0 } } }",
        "screen S() { state own: [int] = []  button(\"Go\") { for x in all { own.push(x) } }  text(\"{own.len}\") }",
        "on open { for x in all { grid.push([x]) } }",
    ] {
        assert_eq!(warned(code), [1], "{code}");
    }
}

#[test]
fn one_loop_and_one_list_are_one_warning() {
    let twice =
        "fn f(xs: [int]) {\n for x in xs {\n  all.push(x)\n  all.push(x)\n  seen[x] = 1\n }\n}";
    assert_eq!(warned(twice), [3, 5]);
    let loops = "fn f(xs: [int]) {\n for x in xs { all.push(x) }\n for x in xs { all.push(x) }\n}";
    assert_eq!(warned(loops), [2, 3]);
}

#[test]
fn nothing_where_it_is_not_clear() {
    for code in [
        // One's own list, and the way that the warning shows
        "fn f(n: int) -> [int] { var mine: [int] = []  for i in 0..n { mine.push(i) }  return mine }",
        "fn f(n: int) { var now = all  for i in 0..n { now.push(i) }  all = now }",
        // No loop, and few rounds
        "fn f() { all.push(1) }",
        "fn f() { for i in 0..100 { all.push(i) } }",
        "fn f() { for i in 0..MOST { all.push(i) } }",
        "fn f() { for x in [1, 2, 3] { all.push(x) } }",
        "fn f() { let few = [1, 2, 3]  for x in few { all.push(x) } }",
        "fn f() { for x in 0..10 { for y in 0..10 { all.push(x * y) } } }",
        // It leaves right after the change.
        "fn f(xs: [int]) { for x in xs { if x > 3 { all.push(x)  return } } }",
        "fn f(xs: [int]) { for x in xs { if x > 3 { all.push(x)  break } } }",
        "fn f(xs: [int]) { for x in xs { if x > 3 { if x > 4 { all.push(x) }  break } } }",
        "fn f(xs: [int]) { for x in xs { for y in xs { if x == y { all.push(x)  return } } } }",
        // Another record in each round
        "fn f() { for day in days { day.notes.push(1) } }",
        "fn f() { for i in 0..days.len { days[i].notes.push(1) } }",
        "fn f() { for day in days { for i in 0..3 { day.notes.push(i) } } }",
        "fn f() { for i in 0..days.len { let day = days[i]  day.notes.push(1) } }",
        "fn f(first: Day) { var day = first  while day.id > 0 { day.notes.push(1)  day = day.next ?? first } }",
        "fn f(accounts: [Account]) { for account in accounts { account.items.push(1) } }",
        "fn f() { for i in 0..grid.len { grid[i].push(1) } }",
        // A list that begins anew in each round
        "fn f(xs: [int]) { for x in xs { all = []  for i in 0..9 { all.push(x) } } }",
        "fn f(xs: [int]) { for x in xs { all.clear()  all.push(x) } }",
        // It waits in between, so people may want to see it grow. What a value does isn't known.
        "fn f(xs: [int]) -> nil! { for x in xs { let page = Http.get(\"/{x}\") else fail  all.push(page.status) } }",
        "fn wait_a_bit() { wait(1s) }\nfn f(xs: [int]) { for x in xs { wait_a_bit()  all.push(x) } }",
        "fn f(xs: [int], then: (int) -> nil) { for x in xs { then(x)  all.push(x) } }",
        // Each tap changes it once.
        "screen S() { for x in all { button(\"{x}\") { all.push(x) } } }",
        // In a test nobody waits.
        "test \"many\" { for i in 0..all.len + 1000 { all.push(i) }  check(all.len == 1000) }",
    ] {
        assert_eq!(warned(code), [0; 0], "{code}");
    }
}
