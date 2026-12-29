//! What is in a module and how long an app takes to start with it:
//! `cargo run --release -p drip --example module -- <module>`. `drip build` writes one.
//!
//! The start is reading, checking, loading, `main` and the first screen, on this computer and without plugins.
//! So it compares two versions of a module, and doesn't say how long a phone takes.

use drip_code::border::{APP, Interpreter};
use drip_code::{Checked, Op, check, decode};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use std::collections::HashMap;
use std::time::Instant;

const LIMITS: Limits = Limits {
    steps: 100_000_000,
    depth: 1000,
    copies: 100_000_000,
    bytes: 1 << 28,
    event: 1 << 24,
};
const ROUNDS: usize = 41;

struct Quiet;

impl Outside for Quiet {
    fn say(&mut self, _: Out) {}
}

/// The middle one of many runs, in ms.
fn middle(mut run: impl FnMut() -> f64) -> f64 {
    let mut all: Vec<f64> = (0..ROUNDS).map(|_| run()).collect();
    all.sort_by(f64::total_cmp);
    all[ROUNDS / 2]
}

fn since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

fn main() {
    let path = std::env::args().nth(1).expect("the path of a module");
    let bytes = std::fs::read(path).expect("a file");
    let read = || -> Checked {
        let module = decode(&bytes).unwrap_or_else(|_| panic!("it can't be read"));
        check(module).unwrap_or_else(|it| panic!("{}", it.why))
    };
    let module = read();
    let code = || module.funcs.iter().flat_map(|func| &func.code);
    let all = code().count();
    let regs: usize = module.funcs.iter().map(|it| it.regs.len()).sum();
    let texts: usize = module.texts.iter().map(String::len).sum();
    println!(
        "bytes {}, functions {}, instructions {all}, registers {regs}, texts {} with {texts} bytes, records {}, states {}, effects {}",
        bytes.len(),
        module.funcs.len(),
        module.texts.len(),
        module.records.len(),
        module.states.len(),
        module.effects.len(),
    );
    let mut each: HashMap<String, usize> = HashMap::new();
    code().for_each(|ins| *each.entry(format!("{:?}", ins.op)).or_default() += 1);
    let mut each: Vec<_> = each.into_iter().collect();
    each.sort_by_key(|it| std::cmp::Reverse(it.1));
    let share = |many: usize| many as f64 * 100.0 / all as f64;
    let constants = |op| {
        matches!(
            op,
            Op::Int | Op::IntK | Op::Num | Op::Bool | Op::Text | Op::Nil | Op::NoRow
        )
    };
    let moves = |op| matches!(op, Op::Move | Op::Take | Op::Lend);
    println!(
        "constants {:.1}%, moves {:.1}%",
        share(code().filter(|it| constants(it.op)).count()),
        share(code().filter(|it| moves(it.op)).count()),
    );
    for (name, many) in each.iter().take(24) {
        print!("{name} {many} ({:.1}%), ", share(*many));
    }
    println!();
    let reads = middle(|| {
        let start = Instant::now();
        std::hint::black_box(read());
        since(start)
    });
    let mut texts = vec![];
    let starts = middle(|| {
        let (module, name) = (module.clone(), module.starts[0].name.clone());
        let start = Instant::now();
        let mut live = Live::new(Vm::empty(LIMITS), module, None, &mut Quiet);
        live.deliver(&mut Quiet, &Window::begins())
            .expect("a window");
        let main = live.vm.name(&name);
        live.event(&mut Quiet, APP, main, vec![]);
        let drawn = live
            .present(&mut Quiet, &mut Letters)
            .expect("it can be drawn");
        let time = since(start);
        let mut window = Window::default();
        window.apply(&drawn).expect("good bytes");
        texts = window.texts();
        time
    });
    println!("read and checked in {reads:.2} ms, then loaded, started and drawn in {starts:.2} ms");
    let only_read = middle(|| {
        let start = Instant::now();
        std::hint::black_box(decode(&bytes).ok());
        since(start)
    });
    let loads = middle(|| {
        let module = module.clone();
        let start = Instant::now();
        let live = Live::new(Vm::empty(LIMITS), module, None, &mut Quiet);
        let time = since(start);
        drop(live);
        time
    });
    println!("of these, only to read {only_read:.2} ms, and only to load {loads:.2} ms");
    println!(
        "the first screen has {} texts: {:?}",
        texts.len(),
        texts.iter().take(6).collect::<Vec<_>>()
    );
}
