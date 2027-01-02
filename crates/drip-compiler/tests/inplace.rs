//! End-to-end tests for in-place list and map mutation in `state` and record fields:
//! copy budgets, aliased reads, self-loops, `else undo`, bug rollback after pause,
//! view redraws/snapshots, and live swap.

use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build_to_run, check, check_and_make};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use live::{MadeUp, Outcome};

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

fn parse_app(text: &str) -> App {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    checked.app.unwrap_or_else(|| panic!("{shown}"))
}

fn run_test(text: &str, name: &str, limits: Limits) -> String {
    let app = parse_app(text);
    let id = app
        .decls
        .iter()
        .position(|decl| decl.name == name)
        .unwrap_or_else(|| panic!("missing test `{name}`"));
    let mut built = build_to_run(&app, &[id]).unwrap_or_else(|errors| panic!("{errors:?}"));
    if let Err(errors) = &built.runs[0].func {
        panic!("{errors:?}");
    }
    match live::run(
        built.module.clone(),
        &built.runs[0].start,
        limits,
        &mut MadeUp { left: 100_000 },
    ) {
        Outcome::Gave(results) => match &app.decls[id].kind {
            DeclKind::Test(_) => match built.failed(id, &results) {
                Some(_) => "failed".into(),
                None => "passed".into(),
            },
            _ => built
                .show(id, &results)
                .unwrap_or_else(|why| format!("error {why}")),
        },
        Outcome::Bug(failure) => match failure.bug {
            drip_code::Bug::Stop(number) => built.stop(number).unwrap_or("").into(),
            bug => format!("{bug:?}"),
        },
        Outcome::Stopped | Outcome::TooLong(_) => "stopped".into(),
        Outcome::Needs(effect) => format!("needs {effect}"),
    }
}

#[test]
fn four_thousand_mutations_need_almost_no_copies() {
    let src = r#"
type Box { items: [int], counts: [int: int] }
state items: [int] = []
state box: Box = Box { items: [], counts: [:] }
state counts: [int: int] = [:]

test "state list" {
  for i in 0..4000 { items.push(i) }
  check(items.len == 4000)
  check(items[0] == 0)
  check(items[3999] == 3999)
}

test "field list" {
  for i in 0..4000 { box.items.push(i) }
  check(box.items.len == 4000)
  check(box.items[0] == 0)
  check(box.items[3999] == 3999)
}

test "state map" {
  for i in 0..4000 { counts[i] = i * 3 }
  check(counts.len == 4000)
  check(counts[0] == 0)
  check(counts[3999] == 11997)
}

test "field map" {
  for i in 0..4000 { box.counts[i] = i * 5 }
  check(box.counts.len == 4000)
  check(box.counts[0] == 0)
  check(box.counts[3999] == 19995)
}

test "const args" {
  for i in 0..500 {
    items.push(1)
    box.items.push(2)
    counts[i] = 7
    box.counts[i] = 9
  }
  items[0] = 42
  box.items[0] = 43
  items.insert(1, 99)
  box.items.insert(1, 98)
  items.remove(2)
  box.items.remove(2)
  counts.remove(0)
  box.counts.remove(0)
  check(items.len == 500)
  check(items[0] == 42)
  check(items[1] == 99)
  check(box.items.len == 500)
  check(box.items[0] == 43)
  check(box.items[1] == 98)
  check(counts.len == 499)
  check(box.counts.len == 499)
}
"#;
    // Without in-place mutation, 4,000 pushes require ~8,000,000 copies and immediately hit Bug::Copies.
    let tight = Limits {
        copies: 100,
        ..LIMITS
    };
    for name in [
        "state list",
        "field list",
        "state map",
        "field map",
        "const args",
    ] {
        assert_eq!(run_test(src, name, tight), "passed", "{name}");
    }
}

#[test]
fn value_semantics_aliased_reads_and_self_loops() {
    let src = r#"
type Pair { a: [int], b: [int], m: [int: int] }
state items: [int] = [1, 2]
state counts: [int: int] = [1: 10]
state pair: Pair = Pair { a: [10, 20], b: [30], m: [1: 100] }

test "aliased state list" {
  items.push(3)
  let old = items
  items.push(4)
  items.push(5)
  check(old.len == 3)
  check(items.len == 5)
  check(old[2] == 3)
  check(items[4] == 5)
}

test "aliased state map" {
  counts[2] = 20
  let old = counts
  counts[3] = 30
  counts[1] = 99
  check(old.len == 2)
  check(counts.len == 3)
  check(old[1] == 10)
  check(counts[1] == 99)
}

test "aliased field list and map" {
  pair.a.push(25)
  let old_a = pair.a
  pair.a.push(26)
  check(old_a.len == 3)
  check(pair.a.len == 4)

  pair.b = pair.a
  pair.b.push(99)
  check(pair.a.len == 4)
  check(pair.b.len == 5)

  pair.m[2] = 200
  let old_m = pair.m
  pair.m[3] = 300
  pair.m[1] = 999
  check(old_m.len == 2)
  check(pair.m.len == 3)
  check(old_m[1] == 100)
  check(pair.m[1] == 999)
}

test "self loop" {
  items.push(3)
  for x in items {
    items.push(x * 10)
  }
  check(items.len == 6)
  check(items[3] == 10)
  check(items[5] == 30)

  pair.a.push(25)
  for x in pair.a {
    pair.a.push(x + 1)
  }
  check(pair.a.len == 6)
  check(pair.a[5] == 26)
}
"#;
    for name in [
        "aliased state list",
        "aliased state map",
        "aliased field list and map",
        "self loop",
    ] {
        assert_eq!(run_test(src, name, LIMITS), "passed", "{name}");
    }
}

#[test]
fn undo_and_bug_rollback_with_and_without_pause() {
    let src = r#"
type Box { items: [int], counts: [int: int] }
state items: [int] = [1]
state counts: [int: int] = [1: 1]
state box: Box = Box { items: [1], counts: [1: 1] }

fn maybe_fail(bad: bool) -> nil! {
  wait(1ms)
  if bad { fail("boom") }
}

fn mutate_and_undo() {
  for i in 2..50 {
    items.push(i)
    counts[i] = i
    box.items.push(i)
    box.counts[i] = i
  }
  maybe_fail(true) else undo
}

fn mutate_pause_and_undo() {
  for i in 2..20 {
    items.push(i)
    counts[i] = i
    box.items.push(i)
    box.counts[i] = i
  }
  wait(1ms)
  for i in 20..40 {
    items.push(i)
    counts[i] = i
    box.items.push(i)
    box.counts[i] = i
  }
  maybe_fail(true) else undo
}

test "undo without pause" {
  let ok = event { mutate_and_undo() }
  Clock.move(10ms)
  check(!ok)
  check(items.len == 1)
  check(items[0] == 1)
  check(counts.len == 1)
  check(box.items.len == 1)
  check(box.counts.len == 1)
}

test "undo after pause" {
  let ok = event { mutate_pause_and_undo() }
  Clock.move(10ms)
  check(!ok)
  check(items.len == 1)
  check(items[0] == 1)
  check(counts.len == 1)
  check(box.items.len == 1)
  check(box.counts.len == 1)
}
"#;
    assert_eq!(run_test(src, "undo without pause", LIMITS), "passed");
    assert_eq!(run_test(src, "undo after pause", LIMITS), "passed");
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

#[test]
fn bug_after_pause_rolls_back_only_to_pause() {
    let src = r#"
type Box { items: [int], counts: [int: int] }
state items: [int] = [1]
state counts: [int: int] = [1: 1]
state box: Box = Box { items: [1], counts: [1: 1] }

fn bug_in_second_part() {
  for i in 2..12 {
    items.push(i)
    counts[i] = i
    box.items.push(i)
    box.counts[i] = i
  }
  wait(1ms)
  for i in 12..25 {
    items.push(i)
    counts[i] = i
    box.items.push(i)
    box.counts[i] = i
  }
  let boom = items[9999]
  items.push(boom)
}

fn check_after() {
  if items.len != 11 { items.push(items[9999]) }
  if items[10] != 11 { items.push(items[9999]) }
  if counts.len != 11 { items.push(items[9999]) }
  if box.items.len != 11 { items.push(items[9999]) }
  if box.items[10] != 11 { items.push(items[9999]) }
  if box.counts.len != 11 { items.push(items[9999]) }
}

fn main() {}
"#;
    let app = parse_app(src);
    let ids: Vec<usize> = ["bug_in_second_part", "check_after"]
        .iter()
        .map(|name| app.decls.iter().position(|d| d.name == *name).unwrap())
        .collect();
    let built = build_to_run(&app, &ids).unwrap();
    let mut said = Said::default();
    let vm = Vm::empty(LIMITS);
    let mut live = Live::new(vm, built.module.clone(), None, &mut said);
    live.tick(&mut said, 1_000);

    let first = live.vm.name(&built.runs[0].start);
    live.event(&mut said, APP, first, vec![]);
    let calls: Vec<u64> = said
        .0
        .iter()
        .filter_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 1, "expected one wait call");
    said.0.clear();
    live.answer(&mut said, calls[0], vec![]);
    assert!(
        said.0
            .iter()
            .any(|out| matches!(out, Out::Ended { end: End::Bug, .. })),
        "second part should hit Bug::Range"
    );

    // Verify states and record fields rolled back to exactly the post-pause snapshot (11 items, NOT 1 and NOT 24).
    said.0.clear();
    let check_fn = live.vm.name(&built.runs[1].start);
    live.event(&mut said, APP, check_fn, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    if let Some(call) = call {
        live.answer(&mut said, call, vec![]);
    }
    assert!(
        !said
            .0
            .iter()
            .any(|out| matches!(out, Out::Ended { end: End::Bug, .. })),
        "post-rollback check failed: {:?}",
        live.vm.failures()
    );
    let items_first = built
        .module
        .states
        .iter()
        .position(|s| s.name == "items" || s.name.ends_with(".items"))
        .unwrap();
    let items_val = live.vm.state_values(APP, items_first as u32).unwrap();
    let Value::List(list) = &items_val[0] else {
        panic!("expected list");
    };
    assert_eq!(list.len(), 11);
    assert_eq!(list[10], Value::Int(11));
}

#[test]
fn view_redraws_and_snapshots_with_in_place_mutation() {
    let src = r#"
type Box { items: [int] }
state items: [int] = [1]
state box: Box = Box { items: [10] }

screen Home() {
  let snap = items
  text("s={items.len} b={box.items.len} last={items[items.len - 1]} snap={snap.len}")
  button("Add") {
    for i in 0..20 {
      items.push(i + 100)
      box.items.push(i + 200)
    }
  }
}

fn main() {
  open(Home())
}
"#;
    let sources = [Source {
        name: "main",
        text: src,
        plugin: false,
    }];
    let checked = check_and_make(&sources, &maker::run);
    let app = checked.app.expect("screen checks");
    let main_id = app.decls.iter().position(|d| d.name == "main").unwrap();
    let built = build_to_run(&app, &[main_id]).expect("screen builds");

    let mut said = Said::default();
    let vm = Vm::empty(LIMITS);
    let mut live = Live::new(vm, built.module.clone(), None, &mut said);
    live.tick(&mut said, 1_000);
    live.deliver(&mut said, &Window::begins()).unwrap();
    let start = live.vm.name(&built.runs[0].start);
    live.event(&mut said, APP, start, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    if let Some(call) = call {
        live.answer(&mut said, call, vec![]);
    }
    let mut window = Window::default();
    let bytes = live.present(&mut said, &mut Letters).unwrap();
    window.apply(&bytes).unwrap();
    let screen = window.screen.to_string();
    assert!(
        screen.contains(r#" "s=1 b=1 last=1 snap=1" size"#),
        "initial screen:\n{screen}"
    );

    // Tap "Add" -> mutates `items` and `box.items` in place 20 times each!
    let tap = window
        .press("Add", "", |node| live.views.parent(node))
        .expect("Add button");
    live.deliver(&mut said, &tap).unwrap();
    let bytes = live.present(&mut said, &mut Letters).unwrap();
    window.apply(&bytes).unwrap();
    assert!(
        !said
            .0
            .iter()
            .any(|out| matches!(out, Out::Ended { end: End::Bug, .. })),
        "tap had bug: {:?}",
        live.vm.failures()
    );
    let screen = window.screen.to_string();
    assert!(
        screen.contains(r#" "s=21 b=21 last=119 snap=21" size"#),
        "after tap screen:\n{screen}"
    );
}

#[test]
fn live_swap_preserves_cell_owned_lists_and_maps() {
    let v1_src = r#"
type Box { items: [int] }
state items: [int] = []
state counts: [int: int] = [:]
state box: Box = Box { items: [] }

fn fill() {
  for i in 0..50 {
    items.push(i)
    counts[i] = i * 2
    box.items.push(i + 100)
  }
}

fn main() { fill() }
"#;
    let v2_src = r#"
type Box { items: [int] }
state items: [int] = []
state counts: [int: int] = [:]
state box: Box = Box { items: [] }

fn more_and_check() {
  let before_items = items
  let before_counts = counts
  for i in 50..100 {
    items.push(i)
    counts[i] = i * 2
    box.items.push(i + 100)
  }
  if before_items.len != 50 { items.push(items[9999]) }
  if before_counts.len != 50 { items.push(items[9999]) }
  if items.len != 100 { items.push(items[9999]) }
  if counts.len != 100 { items.push(items[9999]) }
  if box.items.len != 100 { items.push(items[9999]) }
}

fn main() {}
"#;
    let v1_app = parse_app(v1_src);
    let main_id = v1_app.decls.iter().position(|d| d.name == "main").unwrap();
    let v1_built = build_to_run(&v1_app, &[main_id]).unwrap();
    let v2_app = parse_app(v2_src);
    let more_id = v2_app
        .decls
        .iter()
        .position(|d| d.name == "more_and_check")
        .unwrap();
    let v2_built = build_to_run(&v2_app, &[more_id]).unwrap();

    let mut said = Said::default();
    let vm = Vm::empty(LIMITS);
    let mut live = Live::new(vm, v1_built.module.clone(), None, &mut said);
    live.tick(&mut said, 1_000);
    let main_start = live.vm.name(&v1_built.runs[0].start);
    live.event(&mut said, APP, main_start, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    if let Some(call) = call {
        live.answer(&mut said, call, vec![]);
    }
    assert!(
        !said
            .0
            .iter()
            .any(|out| matches!(out, Out::Ended { end: End::Bug, .. })),
        "v1 bug: {:?}",
        live.vm.failures()
    );

    // Live swap to v2 while `items`, `counts`, `box.items` are cell-owned!
    said.0.clear();
    live.load(&mut said, v2_built.module.clone(), false);
    assert!(
        !said.0.iter().any(|out| matches!(out, Out::Later)),
        "swap should happen immediately"
    );
    let more_start = live.vm.name(&v2_built.runs[0].start);
    live.event(&mut said, APP, more_start, vec![]);
    let call = said.0.iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    if let Some(call) = call {
        live.answer(&mut said, call, vec![]);
    }
    assert!(
        !said
            .0
            .iter()
            .any(|out| matches!(out, Out::Ended { end: End::Bug, .. })),
        "v2 bug: {:?}",
        live.vm.failures()
    );
}
