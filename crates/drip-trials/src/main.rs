//! Five trials in Drip, in Luau and in plain Rust. `trials/run` gets Luau and starts this.
//! `drip-trials <the luau program>`

mod engine;
mod plain;
mod programs;

use programs::Sum;
use std::collections::HashMap;
use std::hint::black_box;
use std::process::Command;
use std::time::Instant;

const ROUNDS: usize = 5;
const RUNS: usize = 101;
/// How often one run of the Drip `fields` adds everything up, beyond the first time.
const SUMS: i64 = 20;

/// In µs, with the answer of the last run.
#[derive(Clone, Copy)]
struct Timed {
    time: f64,
    answer: f64,
}

fn median(mut run: impl FnMut() -> f64) -> Timed {
    let mut answer = 0.0;
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            answer = black_box(run());
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    times.sort_by(f64::total_cmp);
    Timed {
        time: times[RUNS / 2],
        answer,
    }
}

type Round = HashMap<String, Timed>;

fn named<const N: usize>(all: [(&str, Timed); N]) -> Round {
    all.map(|(name, timed)| (name.to_string(), timed)).into()
}

fn drip() -> Round {
    let whole = |module, n| {
        let mut run = engine::load(module);
        median(|| run(n) as i64 as f64)
    };
    let mut decimals = engine::load(programs::decimals());
    // The records are made in the same run, so their time is taken off.
    let fields = |how| {
        let once = whole(programs::fields(how), 1);
        let more = whole(programs::fields(how), 1 + SUMS);
        assert_eq!(once.answer, more.answer);
        Timed {
            time: (more.time - once.time) / SUMS as f64,
            answer: more.answer,
        }
    };
    named([
        ("calls", whole(programs::calls(), 27)),
        ("loop", whole(programs::whole(), 1_000_000)),
        ("sort", whole(programs::sort(), 400)),
        ("decimals", median(|| f64::from_bits(decimals(1_000_000)))),
        ("fields", fields(Sum::Each)),
        ("fields by place", fields(Sum::Place)),
        ("fields in one instruction", fields(Sum::Whole)),
    ])
}

fn rust() -> Round {
    let mut list = Vec::new();
    let cards = plain::cards();
    named([
        ("calls", median(|| plain::calls(black_box(27)) as f64)),
        ("loop", median(|| plain::whole(black_box(1_000_000)) as f64)),
        (
            "sort",
            median(|| plain::sort(&mut list, black_box(400)) as f64),
        ),
        ("decimals", median(|| plain::decimals(black_box(1_000_000)))),
        ("fields", median(|| plain::fields(black_box(&cards)) as f64)),
    ])
}

/// Each line of the program is a name, a time, `us` and an answer.
fn luau(program: &str, native: bool) -> Round {
    let mut command = Command::new(program);
    if native {
        command.arg("--codegen");
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../trials/native.luau");
    let out = command.arg(script).output().expect("can't start luau");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "luau failed: {text}");
    text.lines()
        .map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [name, time, "us", answer] = words[..] else {
                panic!("not a result: {line}")
            };
            let number = |word: &str| word.parse().expect("not a number");
            let timed = Timed {
                time: number(time),
                answer: number(answer),
            };
            (name.to_string(), timed)
        })
        .collect()
}

fn main() {
    let program = std::env::args().nth(1).expect("drip-trials <luau>");
    let mut rounds: [Vec<Round>; 4] = Default::default();
    // One after the other, so that a slow moment of the machine doesn't hit only one of them.
    for _ in 0..ROUNDS {
        rounds[0].push(drip());
        rounds[1].push(luau(&program, false));
        rounds[2].push(luau(&program, true));
        rounds[3].push(rust());
    }

    println!(
        "In µs, best of {ROUNDS} rounds, each the median of {RUNS} runs. Every answer was the same.\n"
    );
    println!(
        "| Trial | Drip | Luau interpreter | Luau native | Plain Rust | Drip / Luau interpreter | Drip / Rust |"
    );
    println!("|---|---|---|---|---|---|---|");
    let trials = ["calls", "loop", "sort", "decimals", "fields"];
    // Drip has more ways to do the last one, and the others have only the loop.
    for name in trials
        .into_iter()
        .chain(["fields by place", "fields in one instruction"])
    {
        let theirs = if name.starts_with("fields") {
            "fields"
        } else {
            name
        };
        let right = rounds[3][0][theirs].answer;
        let best = rounds.each_ref().map(|side| {
            let times = side.iter().map(|round| {
                let timed = round.get(name).unwrap_or_else(|| &round[theirs]);
                assert_eq!(timed.answer, right, "{name} gave another answer");
                timed.time
            });
            times.fold(f64::INFINITY, f64::min)
        });
        let [ours, interpreter, native, rust] = best;
        println!(
            "| {name} | {ours:.1} | {interpreter:.1} | {native:.1} | {rust:.1} | {:.2} | {:.1} |",
            ours / interpreter,
            ours / rust
        );
    }
}
