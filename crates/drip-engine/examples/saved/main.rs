//! What saving costs the engine's thread, with a list of records and the real interpreter.
//! `cargo run --release -p drip-engine --example saved`

mod items;

use drip_code::border::{APP, Interpreter, Value};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{Folders, Saved, ToyVault};
use drip_vm::{Limits, Vm};
use std::path::Path;
use std::time::Instant;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 200,
    copies: 10_000_000,
    bytes: 64 << 20,
    event: 1 << 20,
};

struct Phone;

impl Outside for Phone {
    fn say(&mut self, out: Out) {
        let good = matches!(
            out,
            Out::Began { .. }
                | Out::Ended {
                    end: drip_engine::live::End::Done,
                    ..
                }
        );
        assert!(good, "{out:?}");
    }
}

fn open(folder: &Path) -> Live<Vm> {
    let saved = Saved::open(&Folders::one(folder), ToyVault::default()).expect("it opens");
    Live::new(Vm::empty(LIMITS), items::module(), Some(saved), &mut Phone)
}

/// The middle one of many times, in microseconds.
fn time(times: usize, mut what: impl FnMut(usize)) -> f64 {
    let mut all: Vec<f64> = (0..times)
        .map(|n| {
            let start = Instant::now();
            what(n);
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    all.sort_by(f64::total_cmp);
    all[times / 2]
}

fn main() {
    println!("microseconds   tap    add  remove  start");
    for count in [10, 1_000, 10_000] {
        let folder = std::env::temp_dir().join(format!("drip-saved-{}", std::process::id()));
        std::fs::create_dir(&folder).expect("a new folder");
        let mut live = open(&folder);
        let mut event = |name: &str, n: usize| {
            let start = live.vm.name(name);
            live.event(&mut Phone, APP, start, vec![Value::Int(n as i64)]);
        };
        event("fill", count);
        let tap = time(501, |n| event("tap", n * 7919 % count));
        let add = time(101, |_| event("fill", 1));
        let remove = time(101, |n| event("remove", n * 7919 % count));
        live.saved()
            .expect("it's there")
            .flush()
            .expect("it's written");
        drop(live);
        // Ending the app isn't part of it.
        let mut ended = Vec::new();
        let start = time(21, |_| ended.push(open(&folder)));
        drop(ended);
        println!("{count:12} {tap:5.1} {add:6.1} {remove:7.1} {start:6.0}");
        std::fs::remove_dir_all(&folder).expect("it's there");
    }
}
