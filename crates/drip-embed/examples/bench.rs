//! Measures throughput (calls/s) and latency of a small Drip parser called via `drip-embed`.
//! Run with: `cargo run --release -p drip-embed --example bench`

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row, Value as VmValue};
use drip_code::views::Hears;
use drip_compiler::{Built, GAVE, Source, Stopped, build_exports, check_and_make};
use drip_embed::{Module, PoolConfig, Runtime, Value};
use drip_vm::{Limits, Vm};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Instant;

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

const PARSER: &str = r#"
pub type Row {
  account: text
  amount: int
  day: date
}

pub fn parse_csv(raw: text) -> [Row]! {
  var out: [Row] = []
  for line, i in raw.split("\n") {
    let trimmed = line.trim()
    if trimmed == "" { continue }
    let parts = trimmed.split(",")
    if parts.len != 3 { fail("line {i + 1}: expected 3 fields") }
    let amount = parts[1].trim().int() else { fail("line {i + 1}: bad amount") }
    let day = parts[2].trim().date() else { fail("line {i + 1}: bad date") }
    out.push(Row { account: parts[0].trim(), amount: amount, day: day })
  }
  return out
}
"#;

fn main() {
    let srcs = [Source {
        name: "ledger",
        text: PARSER,
        plugin: false,
    }];
    let checked = check_and_make(&srcs, &run_maker);
    let app = checked.app.expect("parser checks");
    let id = (0..app.decls.len())
        .find(|&i| app.path(i) == "ledger.parse_csv")
        .unwrap();
    let built = build_exports(&app, &[id]).expect("exports build");
    let bytes = drip_code::encode(&built.module);
    let module = Module::from_bytes(&bytes).expect("module loads");

    let sample = (0..20)
        .map(|i| format!("acct-{i:03}, {}, 2026-12-{:02}", 100 + i * 17, (i % 28) + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let input = Value::from(sample);

    let cpus = thread::available_parallelism().map_or(1, usize::from);
    println!("module size: {} bytes, cpus: {cpus}", bytes.len());

    for (workers, callers, per_caller) in [
        (1, 1, 5_000),
        (4, 4, 5_000),
        (cpus.min(8), cpus.min(8), 5_000),
        (cpus.min(8), cpus.min(8) * 2, 2_500),
    ] {
        let rt = Arc::new(Runtime::with_config(
            module.clone(),
            PoolConfig {
                threads: workers,
                waiting: 256,
                memory: 128 << 20,
                ..PoolConfig::default()
            },
        ));
        // Warm up workers.
        for _ in 0..workers * 2 {
            let v = rt
                .call("ledger.parse_csv", std::slice::from_ref(&input))
                .unwrap();
            assert_eq!(v.as_list().unwrap().len(), 20);
        }

        let barrier = Arc::new(Barrier::new(callers + 1));
        let mut handles = Vec::with_capacity(callers);
        for _ in 0..callers {
            let rt = rt.clone();
            let input = input.clone();
            let b = barrier.clone();
            handles.push(thread::spawn(move || {
                b.wait();
                let start = Instant::now();
                for _ in 0..per_caller {
                    let v = rt
                        .call("ledger.parse_csv", std::slice::from_ref(&input))
                        .unwrap();
                    debug_assert_eq!(v.as_list().unwrap().len(), 20);
                }
                start.elapsed()
            }));
        }
        let began = Instant::now();
        barrier.wait();
        let caller_seconds: f64 = handles
            .into_iter()
            .map(|h| h.join().unwrap().as_secs_f64())
            .sum();
        let elapsed = began.elapsed();
        let total = callers * per_caller;
        let per_sec = total as f64 / elapsed.as_secs_f64();
        let avg_us = caller_seconds * 1e6 / total as f64;
        println!(
            "workers={workers} callers={callers} calls={total} elapsed={:.3}s throughput={:.0} calls/s avg={:.1}us/call",
            elapsed.as_secs_f64(),
            per_sec,
            avg_us
        );
    }
}
