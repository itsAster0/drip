//! What the bookkeeping costs by itself. Nothing is interpreted here.

use drip_code::border::{APP, Cell, Code, Engine, Interpreter, Kept, Rest, Row, Start, Value};
use drip_code::views::{Draws, Held};
use drip_code::{Checked, Module, check};
use drip_engine::live::{Live, Out, Outside};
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
    /// The number of each task, its function, and how often it ran
    tasks: Vec<(u64, u32, u32)>,
}

impl Draws for Fields {
    fn begin_held(&mut self, _: u64, _: u64, _: u32, _: u64, _: &[Held], _: Vec<Value>) -> bool {
        unreachable!()
    }
    fn alike(&self, _: Held, _: Held) -> bool {
        unreachable!()
    }
    fn items(&self, _: Held, _: &mut dyn FnMut(Held, u64)) {
        unreachable!()
    }
    fn copied(&self, _: Held, _: &mut dyn FnMut(Cell)) -> Option<Value> {
        unreachable!()
    }
}

impl Interpreter for Fields {
    fn load(&mut self, _: u64, _: Checked) -> Code {
        let start = |name| Start {
            name,
            kind: 0,
            inputs: 0,
            after: false,
            every: false,
        };
        Code {
            starts: (NOTHING..=WAITS).map(start).collect(),
            sources: vec![],
            ..Code::default()
        }
    }

    fn open(&mut self, _: u64, _: u64, _: u32, _: u64, _: &mut impl Engine) -> bool {
        true
    }

    fn begin(&mut self, task: u64, _: u64, start: u32, _: u64, _: Vec<Value>) -> bool {
        self.tasks.push((task, start, 0));
        true
    }

    fn run(&mut self, task: u64, _: &mut u64, engine: &mut impl Engine) -> Rest {
        let found = self.tasks.iter_mut().rev().find(|t| t.0 == task);
        let (_, func, runs) = found.expect("it began");
        *runs += 1;
        match (*runs, *func) {
            (2, _) => return Rest::Undo,
            (3, _) => return Rest::Stopped,
            _ => {}
        }
        let (cells, writes) = match *func {
            TAP | LIKE => (10, 10),
            SAME => (1, 10_000),
            MANY => (10_000, 10_000),
            _ => (1, 0),
        };
        for n in 0..writes {
            let row = n % cells;
            let value = &mut self.values[row as usize];
            engine.changes(Cell::Field { column: 0, row }, *value, None);
            *value = task + u64::from(n);
        }
        match *func {
            LIKE | WAITS => Rest::Ask { effect: 0 },
            _ => Rest::Done,
        }
    }

    fn set(&mut self, cell: Cell, old: u64) {
        if let Cell::Field { row, .. } = cell {
            self.values[row as usize] = old;
        }
    }

    fn free(&mut self, task: u64) {
        let at = self.tasks.iter().rposition(|t| t.0 == task);
        self.tasks.remove(at.expect("it began"));
    }

    fn inside(&self, _: u64) -> Vec<u64> {
        Vec::new()
    }

    fn asked(&self, _: u64) -> Vec<Value> {
        Vec::new()
    }

    fn asked_packed(&self, _: u64, _: usize) -> Result<drip_code::pack::Packed, drip_code::Bug> {
        unreachable!()
    }

    fn answer(&mut self, _: u64, _: Vec<Value>) -> bool {
        true
    }

    fn answer_packed(&mut self, _: u64, _: drip_code::pack::Packed) -> bool {
        unreachable!()
    }

    // The engine asks for the names it knows itself when it starts. There are none here.
    fn name(&mut self, _: &str) -> u32 {
        u32::MAX
    }
    fn text(&self, _: u32) -> &str {
        ""
    }

    // Nothing here comes to these.
    fn answer_held(&mut self, _: u64, _: Held) -> bool {
        unreachable!()
    }
    fn unload(&mut self, _: u64) {
        unreachable!()
    }
    fn fill(&mut self, _: &mut impl Engine) -> usize {
        unreachable!()
    }
    fn close(&mut self, _: u64) {
        unreachable!()
    }
    fn forget(&mut self, _: u64, _: u32) {
        unreachable!()
    }
    fn key_values(&self, _: u64) -> Vec<Value> {
        unreachable!()
    }
    fn row_values(&self, _: Row) -> Option<Vec<Value>> {
        unreachable!()
    }
    fn record(&self, _: u32) -> u32 {
        unreachable!()
    }
    fn default_value(&mut self, _: u64, _: u32, _: &mut impl Engine) -> Option<Vec<Value>> {
        unreachable!()
    }
    fn turn(&mut self, _: u64, _: u32, _: &Kept, _: &mut impl Engine) -> Option<Kept> {
        unreachable!()
    }
    fn state_values(&self, _: u64, _: u32) -> Option<Vec<Value>> {
        unreachable!()
    }
    fn begin_single(&mut self, _: u64, _: u64) {
        unreachable!()
    }
    fn begin_part(&mut self, _: u64, _: u64, _: u32) {
        unreachable!()
    }
    fn opened(&mut self, _: u64, _: u64) {
        unreachable!()
    }
    fn same(&self, _: u64, _: u64) -> bool {
        unreachable!()
    }
    fn pass(&mut self, _: u64, _: u64) {
        unreachable!()
    }
    fn failed(&self, _: u64) -> bool {
        unreachable!()
    }
    fn join(&mut self, _: &[Option<u64>], _: u64) {
        unreachable!()
    }
    fn clean(&mut self, _: usize, _: &impl Engine) -> bool {
        unreachable!()
    }
}

/// Remembers the last call.
struct Phone(u64);

impl Outside for Phone {
    fn say(&mut self, out: Out) {
        if let Out::Start { call, .. } = black_box(out) {
            self.0 = call;
        }
    }
}

/// An app where ten other tasks wait.
fn app() -> (Live<Fields>, Phone) {
    let fields = Fields {
        values: vec![0; 10_000],
        tasks: Vec::new(),
    };
    let mut phone = Phone(0);
    let module = check(Module::default()).expect("an empty module");
    let mut live = Live::new(fields, module, None, &mut phone);
    for _ in 0..10 {
        live.event(&mut phone, APP, WAITS, Vec::new());
    }
    (live, phone)
}

pub fn taps(count: u64) {
    let (mut live, mut phone) = app();
    for _ in 0..count {
        live.event(&mut phone, APP, TAP, Vec::new());
    }
}

fn measure(name: &str, func: u32, count: u64, parts: u64) {
    let (mut live, mut phone) = app();
    let mut best = f64::MAX;
    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..count {
            live.event(&mut phone, APP, black_box(func), Vec::new());
            if func == LIKE {
                let call = phone.0;
                live.answer(&mut phone, call, Vec::new());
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
