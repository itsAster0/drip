//! What a view with a handler costs in an app with many other ones: `cargo run --release -p drip-compiler --example crowd`.
//! Each other view has a state and a button of its own. Nothing of them is on the screens that are measured, but on the last one, `Rest`,
//! which has them all.

use drip_code::Module;
use drip_code::border::{APP, Interpreter};
use drip_compiler::typed::App;
use drip_compiler::{Source, build, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::profile::{self, Total};
use drip_vm::{Limits, Vm};
use std::fmt::Write;
use std::time::Instant;

const LIMITS: Limits = Limits {
    steps: 100_000_000,
    depth: 1000,
    copies: 100_000_000,
    bytes: 1 << 28,
    event: 1 << 20,
};
/// Views that come with one tap.
const SHOWN: usize = 100;
const ROUNDS: usize = 40;

/// Bytes that the process has in memory.
fn held() -> i64 {
    let all = std::fs::read_to_string("/proc/self/statm").expect("Linux");
    let pages = all.split(' ').nth(1).and_then(|it| it.parse::<i64>().ok());
    pages.expect("a number") * 4096
}

struct Quiet;
impl Outside for Quiet {
    fn say(&mut self, _: Out) {}
}

fn source(others: usize) -> String {
    let mut out = String::new();
    for i in 0..others {
        writeln!(
            out,
            "view Other{i}() {{\n  state open = false\n  button(\"Other {i}\") {{ open = !open }}\n}}"
        )
        .unwrap();
    }
    for part in 0..others.div_ceil(50) {
        writeln!(out, "view Part{part}() {{\n  column {{").unwrap();
        for i in (part * 50)..others.min(part * 50 + 50) {
            writeln!(out, "    Other{i}()").unwrap();
        }
        out += "  }\n}\n";
    }
    out += "screen Rest() {\n  column {\n    button(\"Back\") { back() }\n";
    for part in 0..others.div_ceil(50) {
        writeln!(out, "    Part{part}()").unwrap();
    }
    out += "  }\n}\n";
    out += r#"
state picked = 0
state many = false
state rows = made()
fn made() -> [int] {
  var all: [int] = []
  for n in 0..2000 { all.push(n) }
  return all
}
view Row(n: int) {
  state open = false
  row {
    text("Row {n}")
    button("Open {n}") { open = !open }
    button("Pick {n}") { picked = n }
  }
}
screen Home() {
  column {
    button("Show") { many = !many }
    button("Rest") { go(Rest()) }
    button("Rows") { open(Rows()) }
    if many { for n in 0..100 { Row(n) } }
  }
}
screen Rows() { list(rows) { n => Row(n) } }
fn main() { open(Home()) }
"#;
    out
}

fn app(text: &str) -> App {
    let checked = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    let shown = checked
        .errors
        .iter()
        .map(|it| it.show_in(&[("main", text)]));
    let shown: String = shown.collect();
    checked.app.unwrap_or_else(|| panic!("{shown}"))
}

struct Phone {
    live: Live<Vm>,
    window: Window,
}

impl Phone {
    fn draw(&mut self) {
        let bytes = self
            .live
            .present(&mut Quiet, &mut Letters)
            .expect("it can be drawn");
        self.window.apply(&bytes).expect("good bytes");
    }

    /// The µs until the bytes are there, the ones of the script in it, and the bytes that it made.
    fn does(&mut self, events: &[Vec<u8>]) -> [f64; 3] {
        let before: Total = profile::total();
        let start = Instant::now();
        for event in events {
            self.live.deliver(&mut Quiet, event).expect("a good event");
        }
        let bytes = self
            .live
            .present(&mut Quiet, &mut Letters)
            .expect("it can be drawn");
        let time = start.elapsed().as_secs_f64() * 1e6;
        self.window.apply(&bytes).expect("good bytes");
        let after = profile::total();
        [
            time,
            (after.time - before.time).as_secs_f64() * 1e6,
            (after.made - before.made) as f64,
        ]
    }

    fn tap(&mut self, what: &str) -> [f64; 3] {
        let tap = self
            .window
            .press(what, "", |node| self.live.views.parent(node));
        self.does(&[tap.unwrap_or_else(|| panic!("no {what}: {:?}", self.window.texts()))])
    }

    fn scroll(&mut self, to: i32) -> [f64; 3] {
        let mut nodes = self.window.screen.nodes.iter_mut();
        let (id, node) = nodes.find(|it| it.1.scroll.is_some()).expect("a list");
        node.scrolled[1] = to;
        let mut bytes = vec![4];
        bytes.extend(id.to_le_bytes());
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(to.to_le_bytes());
        self.does(&[bytes])
    }
}

fn middle(all: &[[f64; 3]]) -> [f64; 3] {
    [0, 1, 2].map(|at| {
        let mut all: Vec<f64> = all.iter().map(|it| it[at]).collect();
        all.sort_by(f64::total_cmp);
        all[all.len() / 2]
    })
}

/// The bytes of a module by part: names, functions, everything.
fn parts(module: &Module) -> [usize; 4] {
    let whole = drip_code::encode(module).len();
    let mut less = module.clone();
    less.records.iter_mut().for_each(|it| it.name.clear());
    let records = whole - drip_code::encode(&less).len();
    let code: usize = module.funcs.iter().map(|it| it.code.len() * 8).sum();
    let regs: usize = module.funcs.iter().map(|it| it.regs.len() * 2).sum();
    [whole, code, regs, records]
}

fn main() {
    println!(
        "| Other views | Module | Code | Registers | Names of records | Fields | Show {SHOWN}: µs | script | made | Tap: µs | script | made | Scroll 200 steps: µs each | script | made in all | held after | All others on one screen: µs | script | Tap there: µs | script |"
    );
    let only = std::env::args()
        .nth(1)
        .map(|it| it.parse::<usize>().expect("a number"));
    for others in [0, 10, 30, 60, 120, 240, 500, 2000] {
        if only.is_some_and(|it| it != others) {
            continue;
        }
        let text = source(others);
        let app = app(&text);
        let at = |name: &str| {
            app.decls
                .iter()
                .position(|decl| decl.name == name && decl.file == 0)
        };
        let wanted = [at("main").expect("main")];
        let built = build(&app, &wanted).unwrap_or_else(|it| panic!("{it:?}"));
        for run in &built.runs {
            if let Err(why) = &run.func {
                panic!("{why:?}")
            }
        }
        let [whole, code, regs, records] = parts(&built.module);
        let fields = built
            .module
            .records
            .iter()
            .map(|it| it.fields.len())
            .max()
            .unwrap_or(0);
        profile::start(false);
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut Quiet);
        live.deliver(&mut Quiet, &Window::begins())
            .expect("a window");
        let starts: Vec<u32> = built
            .runs
            .iter()
            .map(|it| live.vm.name(&it.start))
            .collect();
        live.event(&mut Quiet, APP, starts[0], vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
        };
        phone.draw();
        let (mut shows, mut taps) = (vec![], vec![]);
        for round in 0..ROUNDS {
            let show = phone.tap("Show");
            let one = phone.tap("Open 7");
            let two = phone.tap("Pick 9");
            phone.tap("Show");
            while phone.live.clean(100_000) {}
            if round > 3 {
                shows.push(show);
                taps.extend([one, two]);
            }
        }
        let (mut rests, mut there) = (vec![], vec![]);
        for round in 0..if others < 500 { ROUNDS } else { 14 } {
            let rest = phone.tap("Rest");
            let tap = (others > 7).then(|| phone.tap("Other 7"));
            phone.tap("Back");
            while phone.live.clean(100_000) {}
            if round > 3 {
                rests.push(rest);
                there.extend(tap);
            }
        }
        phone.tap("Rows");
        let before = held();
        let mut steps = vec![];
        let mut most = 0;
        for step in 1..=200 {
            steps.push(phone.scroll(step * 100));
            phone.live.clean(1_000);
            most = most.max(held());
        }
        let made: f64 = steps.iter().map(|it| it[2]).sum();
        let (show, tap, scroll) = (middle(&shows), middle(&taps), middle(&steps));
        let rest = middle(&rests);
        let there = if there.is_empty() {
            [0.0; 3]
        } else {
            middle(&there)
        };
        println!(
            "| {others} | {whole} | {code} | {regs} | {records} | {fields} | {:.0} | {:.0} | {:.0} | {:.1} | {:.1} | {:.0} | {:.1} | {:.1} | {made:.0} | {} | {:.0} | {:.0} | {:.1} | {:.1} |",
            show[0],
            show[1],
            show[2],
            tap[0],
            tap[1],
            tap[2],
            scroll[0],
            scroll[1],
            most - before,
            rest[0],
            rest[1],
            there[0],
            there[1],
        );
    }
}
