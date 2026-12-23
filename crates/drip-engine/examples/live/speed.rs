//! What the bookkeeping costs by itself. Nothing is interpreted here.

use drip_engine::live::{APP, Cell, Code, End, Func, Live, Out, Outside, Rest, Running, With};
use std::hint::black_box;
use std::time::Instant;

const NOTHING: u32 = 0;
/// Writes ten fields and ends.
const TAP: u32 = 1;
/// Writes ten fields, waits, and fails with `else undo`.
const LIKE: u32 = 2;
/// Writes the same field 10,000 times.
const SAME: u32 = 3;
/// Writes 10,000 fields.
const MANY: u32 = 4;
/// Only waits.
const WAITS: u32 = 5;

struct Fields {
    values: Vec<u64>,
    call: u64,
}

impl Fields {
    fn write(&mut self, task: &mut Running, row: u32, value: u64) {
        let cell = Cell::Field { column: 0, row };
        task.changes(cell, self.values[row as usize]);
        self.values[row as usize] = value;
    }
}

impl Outside for Fields {
    fn run(&mut self, task: &mut Running, with: With) -> Rest {
        let func = task.func();
        let (cells, writes) = match func {
            TAP | LIKE => (10, 10),
            SAME => (1, 10_000),
            MANY => (10_000, 10_000),
            _ => (1, 0),
        };
        match with {
            With::Start(input) => {
                for n in 0..writes {
                    self.write(task, n % cells, input + u64::from(n));
                }
                if func == LIKE || func == WAITS {
                    Rest::Call {
                        effect: 0,
                        input: 0,
                    }
                } else {
                    Rest::End(End::Done(0))
                }
            }
            With::Answer(value) => Rest::End(End::Done(value)),
            With::Failed => Rest::End(End::Undone),
            With::Parts => unreachable!("no function here has parts"),
        }
    }

    fn part(&mut self, _: u64, _: u32, _: u64) {}

    fn set(&mut self, cell: Cell, value: u64) {
        if let Cell::Field { row, .. } = cell {
            self.values[row as usize] = value;
        }
    }

    fn same(&self, _: u32, a: u64, b: u64) -> bool {
        a == b
    }

    fn forget(&mut self, _: u64, _: u32) {}

    fn unload(&mut self, _: u64) {}

    fn say(&mut self, out: Out) {
        if let Out::Start { call, .. } = black_box(out) {
            self.call = call;
        }
    }
}

/// An app where ten other tasks wait.
fn app() -> (Live, Fields) {
    let funcs = (NOTHING..=WAITS).map(|name| Func { name, input: 0 });
    let mut live = Live::new(Code {
        states: Vec::new(),
        funcs: funcs.collect(),
    });
    let mut fields = Fields {
        values: vec![0; 10_000],
        call: 0,
    };
    for _ in 0..10 {
        live.event(&mut fields, APP, WAITS, 0);
    }
    (live, fields)
}

pub fn taps(count: u64) {
    let (mut live, mut fields) = app();
    for n in 0..count {
        live.event(&mut fields, APP, TAP, n);
    }
}

fn measure(name: &str, func: u32, count: u64, parts: u64) {
    let (mut live, mut fields) = app();
    let mut best = f64::MAX;
    for _ in 0..7 {
        let start = Instant::now();
        for n in 0..count {
            live.event(&mut fields, APP, black_box(func), n);
            if func == LIKE {
                let call = fields.call;
                live.answer(&mut fields, call, None);
            }
        }
        best = best.min(start.elapsed().as_nanos() as f64 / (count * parts) as f64);
    }
    println!("{best:7.1} ns  {name}");
}

pub fn print() {
    measure("a task that starts and ends", NOTHING, 1_000_000, 1);
    measure("a tap that writes ten fields", TAP, 1_000_000, 1);
    measure("ten fields, a pause, and `else undo`", LIKE, 500_000, 1);
    measure("one write, to the same field again", SAME, 500, 10_000);
    measure("one write, each to another field", MANY, 500, 10_000);
}
