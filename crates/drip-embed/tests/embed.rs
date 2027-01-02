//! End-to-end tests for `drip-embed`: all value types, errors, limits, concurrency, hot reload and JSON.

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row, Value as VmValue};
use drip_code::views::Hears;
use drip_compiler::{Built, GAVE, Source, Stopped, build, build_exports, check_and_make};
use drip_embed::{CallError, CallLimits, LoadError, LogLine, Module, PoolConfig, Runtime, Value};
use drip_vm::{Limits, Vm};
use std::collections::BTreeMap;
use std::sync::{Arc, Barrier};
use std::thread;

struct PureEngine;
impl Hears for PureEngine {}
impl Engine for PureEngine {
    fn noted(&self, _: Cell) -> bool {
        true
    }
    fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

fn run_maker(built: &Built, start: &str) -> Result<Vec<VmValue>, Stopped> {
    let limits = Limits {
        steps: 20_000_000,
        depth: 10_000,
        copies: 20_000_000,
        bytes: 1 << 26,
        event: 1 << 20,
    };
    let mut vm = Vm::new(built.module.clone(), limits);
    let mut engine = PureEngine;
    if !vm.open(APP, 0, 0, 0, &mut engine) {
        vm.fill(&mut engine);
    }
    let start_id = vm.name(start);
    let gave_id = vm.name(GAVE);
    assert!(vm.begin(1, 1, start_id, 0, vec![]));
    let mut used = 0;
    match Interpreter::run(&mut vm, 1, &mut used, &mut engine) {
        Rest::Ask { effect } if effect == gave_id => Ok(vm.asked(1)),
        other => Err(Stopped {
            why: format!("maker stopped with {other:?}"),
            place: None,
        }),
    }
}

fn compile_exports(files: &[(&str, &str, bool)], names: &[&str]) -> Vec<u8> {
    let srcs: Vec<Source<'_>> = files
        .iter()
        .map(|&(name, text, plugin)| Source { name, text, plugin })
        .collect();
    let shown: Vec<(&str, &str)> = srcs.iter().map(|it| (it.name, it.text)).collect();
    let checked = check_and_make(&srcs, &run_maker);
    let errs: String = checked.errors.iter().map(|e| e.show_in(&shown)).collect();
    let app = checked
        .app
        .unwrap_or_else(|| panic!("check failed:\n{errs}"));
    let ids: Vec<usize> = names
        .iter()
        .map(|&name| {
            (0..app.decls.len())
                .find(|&id| app.path(id) == name)
                .unwrap_or_else(|| panic!("missing decl `{name}`"))
        })
        .collect();
    let built = build_exports(&app, &ids).unwrap_or_else(|e| panic!("build_exports failed: {e:?}"));
    drip_code::encode(&built.module)
}

#[test]
fn round_trips_every_value_kind_and_json() {
    let src = r#"
pub type CourseId = new text

pub enum Status {
  Pending
  Graded(score: int, note: text?)
}

pub enum Tag {
  Low
  High
}

pub type Summary {
  id: CourseId
  count: int
  average: num
  passed: bool
  title: text
  day: date
  at: time
  took: duration
  scores: [int]
  by_name: [text: int]
  by_tag: [Tag: text]
  maybe_int: int?
  maybe_text: text?
  maybe_list: [int]?
  status: Status
  opt_status: Status?
}

pub fn echo(s: Summary) -> Summary { s }

pub fn make_empty_opts() -> Summary! {
  let day = "2026-12-24".date() else fail
  let at = "2026-12-24T18:45:00.250Z".time() else fail
  return Summary {
    id: CourseId("CS101"),
    count: 0,
    average: 0.0,
    passed: false,
    title: "",
    day: day,
    at: at,
    took: 1500ms,
    scores: [],
    by_name: [:],
    by_tag: [:],
    maybe_int: nil,
    maybe_text: "",
    maybe_list: [],
    status: .Pending,
    opt_status: nil
  }
}

pub fn do_nothing(x: int) -> nil {
  log("saw {x}")
}
"#;
    let bytes = compile_exports(
        &[("all", src, false)],
        &["all.echo", "all.make_empty_opts", "all.do_nothing"],
    );
    let module = Module::from_bytes(&bytes).unwrap();
    assert_eq!(module.functions().len(), 3);
    let info = module.function("all.echo").unwrap();
    assert_eq!(info.inputs.len(), 1);
    assert_eq!(info.inputs[0].0, "s");
    assert!(info.result.is_some());
    assert!(info.error.is_none());

    let rt = Runtime::new(module);

    // 2026-12-24 is 20811 days after 1970-01-01.
    let mut rec = BTreeMap::new();
    rec.insert("id".into(), Value::from("AP1"));
    rec.insert("count".into(), Value::from(3_i64));
    rec.insert("average".into(), Value::from(88.5_f64));
    rec.insert("passed".into(), Value::from(true));
    rec.insert("title".into(), Value::from("Algorithms"));
    rec.insert("day".into(), Value::Date(20_811));
    rec.insert("at".into(), Value::Time(1_798_137_900_250));
    rec.insert("took".into(), Value::Duration(90_000));
    rec.insert(
        "scores".into(),
        Value::List(vec![Value::from(90_i64), Value::from(87_i64)]),
    );
    rec.insert(
        "by_name".into(),
        Value::Map(vec![
            (Value::from("b"), Value::from(2_i64)),
            (Value::from("a"), Value::from(1_i64)),
        ]),
    );
    rec.insert(
        "by_tag".into(),
        Value::Map(vec![
            (Value::unit_case("High"), Value::from("urgent")),
            (Value::unit_case("Low"), Value::from("later")),
        ]),
    );
    rec.insert("maybe_int".into(), Value::from(42_i64));
    rec.insert("maybe_text".into(), Value::from("hello"));
    rec.insert("maybe_list".into(), Value::List(vec![Value::from(7_i64)]));
    rec.insert(
        "status".into(),
        Value::case("Graded", vec![Value::from(95_i64), Value::from("great")]),
    );
    rec.insert("opt_status".into(), Value::unit_case("Pending"));

    let input = Value::Record(rec);
    let echoed = rt.call("all.echo", std::slice::from_ref(&input)).unwrap();
    assert_eq!(echoed, input);

    // Verify JSON output matches Drip's JSON conventions.
    let json = echoed.to_json();
    assert!(json.contains("\"day\":\"2026-12-24\""), "{json}");
    assert!(
        json.contains("\"at\":\"2026-12-24T18:45:00.250Z\""),
        "{json}"
    );
    assert!(json.contains("\"took\":90000"), "{json}");
    assert!(
        json.contains("\"status\":{\"Graded\":[95,\"great\"]}"),
        "{json}"
    );
    assert!(json.contains("\"opt_status\":\"Pending\""), "{json}");
    assert!(
        json.contains("\"by_name\":{\"b\":2,\"a\":1}"),
        "map order preserved: {json}"
    );

    // Verify SOME_ZERO optionals (Some("") and Some([]) vs nil) round-trip accurately!
    let empties = rt.call("all.make_empty_opts", &[]).unwrap();
    assert_eq!(empties.field("maybe_int"), Some(&Value::Nil));
    assert_eq!(
        empties.field("maybe_text"),
        Some(&Value::Text(String::new()))
    );
    assert_eq!(empties.field("maybe_list"), Some(&Value::List(vec![])));
    assert_eq!(empties.field("opt_status"), Some(&Value::Nil));
    assert_eq!(
        rt.call("all.echo", std::slice::from_ref(&empties)).unwrap(),
        empties
    );

    // Nil return + logs.
    let out = rt
        .call_with_logs(
            "all.do_nothing",
            &[Value::from(9_i64)],
            CallLimits::default(),
        )
        .unwrap();
    assert_eq!(out.value, Value::Nil);
    assert_eq!(out.logs, vec![LogLine::Log("saw 9".into())]);
}

#[test]
fn reports_typed_errors_without_panicking() {
    let src = r#"
pub type Pair { a: int, b: text }

pub enum ParseErr {
  Empty "nothing to read"
  Bad(line: int) "bad line"
}

pub fn use_pair(p: Pair, m: [text: int]) -> int { p.a + m.len }
pub fn fail_plain(x: int) -> int! {
  if x < 0 { fail("must be non-negative") }
  return x * 2
}
pub fn fail_custom(x: int) -> int!ParseErr {
  if x == 0 { fail(.Empty) }
  if x < 0 { fail(.Bad(-x), "row failed") }
  return x
}
pub fn crash_div(n: int) -> int { div(100, n) }
"#;
    let bytes = compile_exports(
        &[("e", src, false)],
        &["e.use_pair", "e.fail_plain", "e.fail_custom", "e.crash_div"],
    );
    let rt = Runtime::from_bytes(&bytes).unwrap();

    // NotFound
    assert!(matches!(
        rt.call("e.missing", &[]),
        Err(CallError::NotFound(_))
    ));

    // WrongArity
    assert!(matches!(
        rt.call("e.fail_plain", &[]),
        Err(CallError::WrongArity {
            expected: 1,
            got: 0,
            ..
        })
    ));

    // Wrong primitive type
    assert!(matches!(
        rt.call("e.fail_plain", &[Value::from("oops")]),
        Err(CallError::Shape { .. })
    ));

    // Missing record field
    let missing_field = Value::record([("a", Value::from(1_i64))]);
    assert!(matches!(
        rt.call("e.use_pair", &[missing_field, Value::Map(vec![])]),
        Err(CallError::Shape { .. })
    ));

    // Unknown record field
    let extra_field = Value::record([
        ("a", Value::from(1_i64)),
        ("b", Value::from("ok")),
        ("c", Value::from(true)),
    ]);
    assert!(matches!(
        rt.call("e.use_pair", &[extra_field, Value::Map(vec![])]),
        Err(CallError::Shape { .. })
    ));

    // Duplicate map key
    let good_pair = Value::record([("a", Value::from(1_i64)), ("b", Value::from("ok"))]);
    let dup_map = Value::Map(vec![
        (Value::from("k"), Value::from(1_i64)),
        (Value::from("k"), Value::from(2_i64)),
    ]);
    assert!(matches!(
        rt.call("e.use_pair", &[good_pair, dup_map]),
        Err(CallError::Shape { .. })
    ));

    // Drip Error (T!)
    let err = rt.call("e.fail_plain", &[Value::from(-3_i64)]).unwrap_err();
    match err {
        CallError::Failed(e) => {
            assert_eq!(e.kind, "Error");
            assert_eq!(e.case, "Failed");
            assert_eq!(e.values, vec![Value::from("must be non-negative")]);
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(
        rt.call("e.fail_plain", &[Value::from(5_i64)]).unwrap(),
        Value::from(10_i64)
    );

    // Custom error enum (T!ParseErr) with and without custom message
    let err = rt.call("e.fail_custom", &[Value::from(0_i64)]).unwrap_err();
    match err {
        CallError::Failed(e) => {
            assert_eq!(e.kind, "e.ParseErr");
            assert_eq!(e.case, "Empty");
            assert!(e.values.is_empty());
            assert_eq!(e.message, None);
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    let err = rt
        .call("e.fail_custom", &[Value::from(-4_i64)])
        .unwrap_err();
    match err {
        CallError::Failed(e) => {
            assert_eq!(e.kind, "e.ParseErr");
            assert_eq!(e.case, "Bad");
            assert_eq!(e.values, vec![Value::from(4_i64)]);
            assert_eq!(e.message.as_deref(), Some("row failed"));
        }
        other => panic!("expected Failed, got {other:?}"),
    }

    // Runtime bug (division by zero) leaves runtime healthy
    assert!(matches!(
        rt.call("e.crash_div", &[Value::from(0_i64)]),
        Err(CallError::Bug(_))
    ));
    assert_eq!(
        rt.call("e.crash_div", &[Value::from(4_i64)]).unwrap(),
        Value::from(25_i64)
    );

    // Invalid module bytes and impure phone module are refused on load
    assert!(matches!(
        Module::from_bytes(b"not a module"),
        Err(LoadError::InvalidModule { .. })
    ));
    let srcs = [Source {
        name: "app",
        text: "screen Home() { text(\"hi\") }\nfn main() { open(Home()) }\n",
        plugin: false,
    }];
    let checked = check_and_make(&srcs, &run_maker);
    let app = checked.app.unwrap();
    let main_id = (0..app.decls.len())
        .find(|&i| app.decls[i].name == "main")
        .unwrap();
    let phone_mod = build(&app, &[main_id]).unwrap();
    let phone_bytes = drip_code::encode(&phone_mod.module);
    assert!(matches!(
        Module::from_bytes(&phone_bytes),
        Err(LoadError::NotPure(_))
    ));
}

#[test]
fn enforces_per_call_step_and_memory_limits_and_recovers() {
    let src = r#"
pub fn spin() -> int {
  var i = 0
  while true { i += 1 }
  return i
}

pub fn grow(n: int) -> [text] {
  var xs: [text] = []
  for i in 0..n { xs.push("item-{i}-padding-padding-padding") }
  return xs
}

pub fn ok(x: int) -> int { x + 1 }
"#;
    let bytes = compile_exports(&[("lim", src, false)], &["lim.spin", "lim.grow", "lim.ok"]);
    let rt = Runtime::with_config(
        Module::from_bytes(&bytes).unwrap(),
        PoolConfig {
            threads: 1,
            waiting: 4,
            memory: 8 << 20,
            ..PoolConfig::default()
        },
    );

    // Infinite loop hits StepLimit, then same worker stays reusable.
    let err = rt
        .call_with(
            "lim.spin",
            &[],
            CallLimits {
                steps: 5_000,
                ..CallLimits::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, CallError::StepLimit(_)), "{err:?}");
    assert_eq!(
        rt.call("lim.ok", &[Value::from(41_i64)]).unwrap(),
        Value::from(42_i64)
    );

    // Tight per-call memory limit stops allocation, while normal limit succeeds.
    let err = rt
        .call_with(
            "lim.grow",
            &[Value::from(5_000_i64)],
            CallLimits {
                memory: 32 * 1024,
                ..CallLimits::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, CallError::MemoryLimit(_)), "{err:?}");

    let res = rt.call("lim.grow", &[Value::from(50_i64)]).unwrap();
    assert_eq!(res.as_list().unwrap().len(), 50);
}

#[test]
fn handles_many_threads_and_hot_module_replacement_with_in_flight_calls() {
    let v1 = r#"
pub fn tag(n: int) -> text {
  var s = 0
  for i in 0..2000 { s += i }
  return "v1:{n}:{s}"
}
"#;
    let v2 = r#"
pub fn tag(n: int) -> text {
  var s = 0
  for i in 0..2000 { s += i }
  return "v2:{n}:{s}"
}
"#;
    let b1 = compile_exports(&[("m", v1, false)], &["m.tag"]);
    let b2 = compile_exports(&[("m", v2, false)], &["m.tag"]);

    let rt = Arc::new(Runtime::with_config(
        Module::from_bytes(&b1).unwrap(),
        PoolConfig {
            threads: 4,
            waiting: 128,
            memory: 32 << 20,
            ..PoolConfig::default()
        },
    ));
    assert_eq!(rt.version(), 1);

    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads + 1));
    let v1_done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let replaced = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut handles = Vec::new();
    for t in 0..threads {
        let rt = rt.clone();
        let barrier = barrier.clone();
        let v1_done = v1_done.clone();
        let replaced = replaced.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            let mut saw_v1 = 0usize;
            let mut saw_v2 = 0usize;
            let mut i = 0usize;
            while !replaced.load(std::sync::atomic::Ordering::Acquire) || saw_v2 < 20 {
                let n = (t * 10_000 + i) as i64;
                i += 1;
                let val = rt.call("m.tag", &[Value::from(n)]).unwrap();
                let s = val.as_text().unwrap();
                if s == format!("v1:{n}:1999000") {
                    saw_v1 += 1;
                    v1_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                } else if s == format!("v2:{n}:1999000") {
                    saw_v2 += 1;
                } else {
                    panic!("unexpected output: {s}");
                }
            }
            (saw_v1, saw_v2)
        }));
    }

    barrier.wait();
    // Wait until concurrent v1 calls are actively running, then test invalid + valid replace.
    while v1_done.load(std::sync::atomic::Ordering::Relaxed) < 16 {
        thread::yield_now();
    }
    assert!(rt.replace_bytes(b"corrupt").is_err());
    assert_eq!(rt.version(), 1);

    let ver = rt.replace_bytes(&b2).unwrap();
    assert_eq!(ver, 2);
    assert_eq!(rt.version(), 2);
    replaced.store(true, std::sync::atomic::Ordering::Release);

    let mut total_v1 = 0;
    let mut total_v2 = 0;
    for h in handles {
        let (a, b) = h.join().unwrap();
        total_v1 += a;
        total_v2 += b;
    }
    assert!(
        total_v1 >= 16,
        "expected v1 calls before swap, got {total_v1}"
    );
    assert!(
        total_v2 >= threads * 20,
        "expected v2 calls after swap, got {total_v2}"
    );

    // Every subsequent call sees v2.
    assert_eq!(
        rt.call("m.tag", &[Value::from(7_i64)]).unwrap(),
        Value::from("v2:7:1999000")
    );
}

#[test]
fn handles_multi_slot_containers_recursive_records_let_isolation_and_json_plugin() {
    let json_plugin = include_str!("../../../plugins/json.drip");
    let src = r#"
use json

let shared_box = Counter { n: 10 }
pub type Counter { n: int }

pub type Node {
  value: int
  next: Node?
}

pub enum Choice {
  Empty
  Pair(a: int, b: text)
}

pub type Wide {
  choices: [Choice]
  by_key: [text: Choice]
  tree: Node?
}

pub fn echo_wide(w: Wide) -> Wide { w }

pub fn mutate_let() -> int {
  shared_box.n += 1
  return shared_box.n
}

pub type Item {
  sku: text
  qty: int
}

pub fn parse_items(raw: text) -> [Item]! {
  json.decode(raw)
}

pub fn deep_recur(n: int) -> int {
  if n <= 0 { return 0 }
  return 1 + deep_recur(n - 1)
}
"#;
    let bytes = compile_exports(
        &[("p", src, false), ("json", json_plugin, true)],
        &[
            "p.echo_wide",
            "p.mutate_let",
            "p.parse_items",
            "p.deep_recur",
        ],
    );
    let rt = Runtime::from_bytes(&bytes).unwrap();

    // Multi-slot list/map items + recursive Node
    let node = Value::record([
        ("value", Value::from(1_i64)),
        (
            "next",
            Value::record([("value", Value::from(2_i64)), ("next", Value::Nil)]),
        ),
    ]);
    let wide = Value::record([
        (
            "choices",
            Value::List(vec![
                Value::unit_case("Empty"),
                Value::case("Pair", vec![Value::from(3_i64), Value::from("three")]),
            ]),
        ),
        (
            "by_key",
            Value::Map(vec![
                (Value::from("k1"), Value::unit_case("Empty")),
                (
                    Value::from("k2"),
                    Value::case("Pair", vec![Value::from(8_i64), Value::from("eight")]),
                ),
            ]),
        ),
        ("tree", node),
    ]);
    assert_eq!(
        rt.call("p.echo_wide", std::slice::from_ref(&wide)).unwrap(),
        wide
    );

    // File-level `let` mutation is isolated per call!
    assert_eq!(rt.call("p.mutate_let", &[]).unwrap(), Value::from(11_i64));
    assert_eq!(rt.call("p.mutate_let", &[]).unwrap(), Value::from(11_i64));

    // `plugins/json.drip` (`made by`) works inside embedded pure Drip!
    let parsed = rt
        .call(
            "p.parse_items",
            &[Value::from(
                r#"[{"sku":"A1","qty":3},{"sku":"B2","qty":5}]"#,
            )],
        )
        .unwrap();
    assert_eq!(
        parsed,
        Value::List(vec![
            Value::record([("sku", Value::from("A1")), ("qty", Value::from(3_i64))]),
            Value::record([("sku", Value::from("B2")), ("qty", Value::from(5_i64))]),
        ])
    );
    assert!(matches!(
        rt.call("p.parse_items", &[Value::from("{not json")]),
        Err(CallError::Failed(_))
    ));

    // Excessive recursion hits DepthLimit
    let err = rt
        .call_with(
            "p.deep_recur",
            &[Value::from(200_i64)],
            CallLimits {
                depth: 20,
                ..CallLimits::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, CallError::DepthLimit(_)), "{err:?}");

    // Deeply nested input value (> DEEPEST) returns Shape error without stack overflow
    let mut deep = Value::Nil;
    for i in 0..120_i64 {
        deep = Value::record([("value", Value::from(i)), ("next", deep)]);
    }
    let bad_wide = Value::record([
        ("choices", Value::List(vec![])),
        ("by_key", Value::Map(vec![])),
        ("tree", deep),
    ]);
    assert!(matches!(
        rt.call("p.echo_wide", &[bad_wide]),
        Err(CallError::Shape { .. })
    ));
}

#[test]
fn reports_busy_when_worker_queue_is_full() {
    let src = r#"
pub fn slow() -> int {
  var s = 0
  for i in 0..400000 { s += i }
  return s
}
"#;
    let bytes = compile_exports(&[("q", src, false)], &["q.slow"]);
    let rt = Arc::new(Runtime::with_config(
        Module::from_bytes(&bytes).unwrap(),
        PoolConfig {
            threads: 1,
            waiting: 1,
            ..PoolConfig::default()
        },
    ));
    let mut handles = Vec::new();
    let barrier = Arc::new(Barrier::new(6));
    for _ in 0..6 {
        let rt = rt.clone();
        let b = barrier.clone();
        handles.push(thread::spawn(move || {
            b.wait();
            rt.call("q.slow", &[])
        }));
    }
    let mut ok = 0;
    let mut busy = 0;
    for h in handles {
        match h.join().unwrap() {
            Ok(_) => ok += 1,
            Err(CallError::Busy) => busy += 1,
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }
    assert!(ok >= 1 && busy >= 1, "ok={ok}, busy={busy}");
}

#[test]
fn initializers_use_the_call_budget_and_failures_do_not_become_zero() {
    let src = r#"
fn count() -> int {
  var n = 0
  for i in 0..80 { n += i }
  return n
}
type Counter { n: int }
let first = Counter { n: count() }
let second = Counter { n: count() }
pub fn total() -> int { first.n + second.n }
"#;
    let bytes = compile_exports(&[("m", src, false)], &["m.total"]);
    let rt = Runtime::with_config(
        Module::from_bytes(&bytes).unwrap(),
        PoolConfig {
            threads: 1,
            waiting: 0,
            ..PoolConfig::default()
        },
    );
    for _ in 0..2 {
        let limits = CallLimits {
            steps: 110,
            ..CallLimits::default()
        };
        assert!(matches!(
            rt.call_with("m.total", &[], limits),
            Err(CallError::StepLimit(_))
        ));
        assert_eq!(rt.call("m.total", &[]).unwrap(), Value::Int(6320));
    }
    let mut raw = drip_code::decode(&bytes).unwrap();
    let first = &mut raw.funcs[raw.states[0].first as usize];
    first.code.truncate(1);
    first.code[0].op = drip_code::Op::Stop;
    rt.replace_bytes(&drip_code::encode(&raw)).unwrap();
    assert!(matches!(rt.call("m.total", &[]), Err(CallError::Bug(_))));
}

#[test]
fn rejects_missing_exports_and_a_callee_returning_for_the_wrapper() {
    let bytes = compile_exports(
        &[("m", "pub fn echo(x: int) -> int { x }", false)],
        &["m.echo"],
    );
    let rt = Runtime::from_bytes(&bytes).unwrap();
    let mut raw = drip_code::decode(&bytes).unwrap();
    let wrapper = raw.starts[raw.exports[0].start as usize].func as usize;
    raw.funcs.push(raw.funcs[wrapper].clone());
    assert!(rt.replace_bytes(&drip_code::encode(&raw)).is_err());
    raw.exports.clear();
    assert!(rt.replace_bytes(&drip_code::encode(&raw)).is_err());
    assert_eq!(rt.version(), 1);
    assert_eq!(rt.call("m.echo", &[Value::Int(5)]).unwrap(), Value::Int(5));
}

#[test]
fn bounds_logs_and_rust_results_for_small_calls() {
    let src = r#"
pub fn repeat(s: text) -> nil {
  for i in 0..50 { log(s) }
}
pub fn echo(items: [int]) -> [int] { items }
"#;
    let bytes = compile_exports(&[("m", src, false)], &["m.repeat", "m.echo"]);
    let rt = Runtime::from_bytes(&bytes).unwrap();
    let limits = CallLimits {
        memory: 32 << 10,
        ..CallLimits::default()
    };
    let out = rt
        .call_with_logs("m.repeat", &[Value::Text("x".repeat(1024))], limits)
        .unwrap();
    assert!(out.logs.len() < 5);
    assert_eq!(out.logs.len() + out.dropped_logs, 50);
    let args = [Value::List(vec![Value::Int(1); 1000])];
    assert!(matches!(
        rt.call_with("m.echo", &args, limits),
        Err(CallError::MemoryLimit(_))
    ));
    assert_eq!(rt.call("m.echo", &args).unwrap(), args[0]);
}

#[test]
fn ignored_arguments_still_use_the_copy_budget() {
    let src = "pub fn length(items: [int]) -> int { items.len }";
    let bytes = compile_exports(&[("m", src, false)], &["m.length"]);
    let rt = Runtime::from_bytes(&bytes).unwrap();
    let args = [Value::List(vec![Value::Int(4); 10])];
    let limits = CallLimits {
        copies: 9,
        ..CallLimits::default()
    };
    assert!(matches!(
        rt.call_with("m.length", &args, limits),
        Err(CallError::StepLimit(_))
    ));
    assert_eq!(rt.call("m.length", &args).unwrap(), Value::Int(10));
}

#[test]
fn a_deep_schema_does_not_recurse_without_a_limit() {
    use drip_code::{Effect, Exported, Func, Ins, Is, Op, Shape, Start, Type};
    let mut raw = drip_code::Module::default();
    raw.types.push(Type::Int);
    raw.shapes.push(Shape {
        slots: vec![0],
        is: Is::Plain("int".into()),
    });
    let last = 4096;
    for i in 1..=last {
        raw.types.push(Type::List(i - 1));
        raw.shapes.push(Shape {
            slots: vec![i],
            is: Is::List(i - 1),
        });
    }
    raw.effects.push(Effect {
        name: "worker.gave".into(),
        tells: false,
        inputs: vec![last],
        results: vec![],
    });
    raw.starts.push(Start {
        name: "export:m.echo".into(),
        func: 0,
        after: false,
        every: false,
    });
    let ins = |op, a| Ins {
        op,
        a,
        b: 0,
        c: 0,
        k: 0,
    };
    raw.funcs.push(Func {
        inputs: 1,
        lent: vec![false],
        results: vec![],
        regs: vec![last, last],
        code: vec![ins(Op::Take, 1), ins(Op::Ask, 0), ins(Op::Ret, 0)],
        pauses: true,
        sets: false,
        inside: false,
    });
    raw.exports.push(Exported {
        name: "m.echo".into(),
        start: 0,
        inputs: vec![("x".into(), last)],
        result: Some(last),
        error: None,
    });
    let module = Module::from_bytes(&drip_code::encode(&raw)).unwrap();
    assert_eq!(module.functions().len(), 1);
    let rt = Runtime::new(module);
    assert!(matches!(
        rt.call("m.echo", &[Value::List(vec![])]),
        Err(CallError::DepthLimit(_))
    ));
}
