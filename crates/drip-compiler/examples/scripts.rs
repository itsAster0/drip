//! How long the scripts in `trials/speed` take, next to the same work in Rust, and what a tap on their screens takes.
//! `cargo run --release -p drip-compiler --example scripts` measures. With `code <function>` it shows the instructions of one instead.
//! The first column is without the improvements in `src/improve`, so one run shows what they give. With `without known branch` it's only
//! without these.

use drip_code::Checked;
use drip_code::border::{APP, Interpreter};
use drip_compiler::improve::{ALL, Improvement, without};
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Built, Source, build, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use std::collections::HashMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

const LIST: &str = include_str!("../../../trials/speed/list.drip");
const VIEWS: &str = include_str!("../../../trials/speed/views.drip");

const ROWS: i64 = 10_000;
/// The middle one of these counts.
const ROUNDS: usize = 12;
/// A round takes at least so long, and then gives the time for one.
const LONG: Duration = Duration::from_millis(15);

const LIMITS: Limits = Limits {
    steps: 100_000_000,
    depth: 1000,
    copies: 100_000_000,
    bytes: 1 << 28,
    event: 1 << 20,
};

struct Quiet;

impl Outside for Quiet {
    fn say(&mut self, _: Out) {}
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

/// All functions of the file, and the number of each in the module.
fn module(app: &App) -> (Built<'_>, HashMap<String, usize>) {
    let wanted: Vec<usize> = (0..app.decls.len())
        .filter(|&id| app.decls[id].file == 0 && matches!(app.decls[id].kind, DeclKind::Fn(_)))
        .collect();
    let built = build(app, &wanted).unwrap_or_else(|errors| panic!("{errors:?}"));
    let named = built.runs.iter().map(|run| {
        let func = run
            .func
            .as_ref()
            .unwrap_or_else(|errors| panic!("{errors:?}"));
        (app.decls[run.decl].name.clone(), *func)
    });
    let named = named.collect();
    (built, named)
}

fn show(module: &Checked, func: usize) {
    let of = &module.funcs[func];
    println!(
        "function {func}: {} inputs, {} registers",
        of.inputs,
        of.regs.len()
    );
    for (at, ins) in of.code.iter().enumerate() {
        println!(
            "{at:>4} {:?} a{} b{} c{} k{}",
            ins.op, ins.a, ins.b, ins.c, ins.k
        );
    }
}

/// One number for what was measured, so that nothing is left out and both sides can be compared.
type Run<'a> = Box<dyn FnMut() -> u64 + 'a>;

/// The middle time of each in µs. They take turns, so that a slow moment of the computer hits all of them.
fn measure(runs: &mut [Run]) -> Vec<f64> {
    let times: Vec<u32> = runs
        .iter_mut()
        .map(|run| {
            black_box(run());
            let start = Instant::now();
            black_box(run());
            let once = start.elapsed().max(Duration::from_nanos(50));
            (LONG.as_nanos() / once.as_nanos()).clamp(1, 100_000) as u32
        })
        .collect();
    let mut all = vec![vec![]; runs.len()];
    for _ in 0..ROUNDS {
        for ((run, &times), all) in runs.iter_mut().zip(&times).zip(&mut all) {
            let start = Instant::now();
            for _ in 0..times {
                black_box(run());
            }
            all.push(start.elapsed().as_secs_f64() * 1e6 / f64::from(times));
        }
    }
    all.iter_mut().map(|all| middle(all)).collect()
}

fn middle(all: &mut [f64]) -> f64 {
    all.sort_by(f64::total_cmp);
    (all[(all.len() - 1) / 2] + all[all.len() / 2]) / 2.0
}

struct Expense {
    name: String,
    shop: String,
    amount: f64,
    paid: bool,
    day: i64,
}

fn many(n: i64) -> Vec<Expense> {
    const NAMES: [&str; 8] = [
        "Coffee", "Train", "Lunch", "Books", "Printing", "Cinema", "Laundry", "Phone",
    ];
    const SHOPS: [&str; 5] = ["Station", "Harbour", "Market", "Library", "Corner"];
    let mut x = 7;
    let next = |_| {
        x = (x * 1103 + 12345) % 65537;
        Expense {
            name: format!("{} {x}", NAMES[x % 8]),
            shop: SHOPS[x % 5].into(),
            amount: x as f64 / 100.0,
            paid: x % 3 == 0,
            day: x as i64 % 365,
        }
    };
    (0..n).map(next).collect()
}

fn sorted<'a>(all: &'a [Expense], by: impl Fn(&Expense, &Expense) -> std::cmp::Ordering) -> u64 {
    let mut all: Vec<&'a Expense> = all.iter().collect();
    all.sort_by(|a, b| by(a, b));
    black_box(&all).len() as u64
}

fn scripts(off: &[Improvement]) {
    let app = app(LIST);
    let both = [without(off, || module(&app)), module(&app)];
    let list = many(ROWS);
    let all = &list;
    let has = |it: &Expense, words: &str| it.name.contains(words) || it.shop.contains(words);
    let bits = |n: f64| n.to_bits();
    // The name of the function, whether it gives a list, and the same in Rust.
    let work: Vec<(&str, bool, Run)> = vec![
        (
            "total",
            false,
            Box::new(|| bits(all.iter().map(|it| it.amount).sum::<f64>() + 0.0)),
        ),
        (
            "still_open",
            false,
            Box::new(|| {
                let open: Vec<&Expense> = all.iter().filter(|it| !it.paid).collect();
                bits(black_box(open).iter().map(|it| it.amount).sum::<f64>() + 0.0)
            }),
        ),
        (
            "count_open",
            false,
            Box::new(|| all.iter().filter(|it| !it.paid).count() as u64),
        ),
        (
            "late",
            false,
            Box::new(|| all.iter().filter(|it| it.day > 300 && !it.paid).count() as u64),
        ),
        (
            "largest",
            false,
            Box::new(|| bits(all.iter().map(|it| it.amount).fold(0.0, f64::max))),
        ),
        (
            "remainders",
            false,
            Box::new(|| (0..all.len() as i64).map(|i| i.rem_euclid(7)).sum::<i64>() as u64),
        ),
        (
            "search",
            true,
            Box::new(|| {
                all.iter()
                    .filter(|it| has(it, "ee 1"))
                    .collect::<Vec<_>>()
                    .len() as u64
            }),
        ),
        (
            "by_day",
            true,
            Box::new(|| sorted(all, |a, b| a.day.cmp(&b.day))),
        ),
        (
            "by_amount",
            true,
            Box::new(|| sorted(all, |a, b| a.amount.total_cmp(&b.amount))),
        ),
        (
            "by_name",
            true,
            Box::new(|| sorted(all, |a, b| a.name.cmp(&b.name))),
        ),
        (
            "by_shop",
            true,
            Box::new(|| {
                let mut sums: HashMap<&str, f64> = HashMap::new();
                all.iter()
                    .for_each(|it| *sums.entry(&it.shop).or_default() += it.amount);
                black_box(sums).len() as u64
            }),
        ),
    ];
    // One of each for every function, so that none finds the memory of another.
    let mut vms: Vec<[Vm; 2]> = work
        .iter()
        .map(|_| {
            both.each_ref()
                .map(|(built, named)| filled(built, named["many"]))
        })
        .collect();
    let mut runs: Vec<Run> = vec![];
    let mut names = vec![];
    for ((name, is_list, mut rust), vms) in work.into_iter().zip(&mut vms) {
        names.push(name);
        for (vm, (_, named)) in vms.iter_mut().zip(&both) {
            let func = named[name];
            let value = vm.run(func, &[vm.slot(0)]).expect("no bug")[0];
            if !is_list {
                assert_eq!(value, rust(), "{name}");
            }
            runs.push(Box::new(move || {
                vm.run(func, &[vm.slot(0)]).expect("no bug")[0]
            }));
        }
        runs.push(rust);
    }
    let times = measure(&mut runs);
    println!(
        "| {ROWS} rows | Before µs | Now µs | Rust µs | Now against Rust |\n|---|---|---|---|---|"
    );
    for (name, times) in names.iter().zip(times.chunks(3)) {
        let &[before, now, rust] = times else {
            unreachable!("three of each")
        };
        println!(
            "| `{name}` | {before:.1} | {now:.1} | {rust:.1} | {:.1} |",
            now / rust
        );
    }
}

/// An interpreter whose first slot holds the rows.
fn filled(built: &Built, many: usize) -> Vm {
    let mut vm = Vm::new(built.module.clone(), LIMITS);
    let made = vm.run(many, &[ROWS as u64]).expect("no bug")[0];
    let slot = vm.add_slot(built.module.funcs[many].results[0]);
    vm.set_slot(slot, made).expect("there is room");
    vm
}

/// A tap, or what is typed into the first field, until the bytes for the renderer are there. `taps` go on in a circle, so at its end
/// everything has to be as it was at the start.
fn screen(off: &[Improvement], text: &str, name: &str, taps: &[(&str, Option<&str>)]) {
    let app = app(text);
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let wanted = [main.expect("it has one")];
    let build = || build(&app, &wanted).unwrap_or_else(|it| panic!("{it:?}"));
    let mut phones = [without(off, build), build()].map(Phone::new);
    let mut times = vec![[vec![], vec![]]; taps.len()];
    for round in 0..=ROUNDS {
        for (&(what, typed), times) in taps.iter().zip(&mut times) {
            for (phone, times) in phones.iter_mut().zip(times) {
                let time = phone.does(what, typed);
                // The first round makes room.
                if round > 0 {
                    times.push(time);
                }
            }
        }
    }
    println!("\n| {name}: µs until the bytes for the renderer | Before | Now |\n|---|---|---|");
    for ((what, typed), [before, now]) in taps.iter().zip(&mut times) {
        let what = match typed {
            None => format!("a tap on {what}"),
            Some(typed) => format!("typing \"{typed}\" into {what}"),
        };
        println!("| {what} | {:.0} | {:.0} |", middle(before), middle(now));
    }
}

struct Phone {
    live: Live<Vm>,
    window: Window,
}

impl Phone {
    fn new(built: Built) -> Phone {
        let mut live = Live::new(Vm::empty(LIMITS), built.module, None, &mut Quiet);
        let begins = Window::begins();
        live.deliver(&mut Quiet, &begins).expect("a window");
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut Quiet, APP, start, vec![]);
        let bytes = live.present(&mut Quiet, &mut Letters);
        let mut window = Window::default();
        let bytes = bytes.expect("it can be drawn");
        window.apply(&bytes).expect("good bytes");
        Phone { live, window }
    }

    fn does(&mut self, what: &str, typed: Option<&str>) -> f64 {
        let parent = |node| self.live.views.parent(node);
        let events = match typed {
            None => self.window.press(what, "", parent).map(|it| vec![it]),
            Some(typed) => self.window.write(typed, "", parent),
        };
        let events = events.unwrap_or_else(|| panic!("no {what} on the screen"));
        let start = Instant::now();
        for event in &events {
            self.live.deliver(&mut Quiet, event).expect("a good event");
        }
        let bytes = self.live.present(&mut Quiet, &mut Letters);
        let time = start.elapsed().as_secs_f64() * 1e6;
        let bytes = bytes.expect("it can be drawn");
        self.window.apply(&bytes).expect("good bytes");
        time
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [code, name] = &*args
        && code == "code"
    {
        for text in [LIST, VIEWS] {
            let app = app(text);
            let (built, named) = module(&app);
            if let Some(&func) = named.get(name) {
                show(&built.module, func);
                for ins in &built.module.funcs[func].code {
                    if ins.op == drip_code::Op::Call && ins.k as usize != func {
                        show(&built.module, ins.k as usize);
                    }
                }
            }
        }
        return;
    }
    let named = |it: &Improvement| args.contains(&format!("{it:?}").to_lowercase());
    let off: Vec<Improvement> = match args.first() {
        Some(_) => ALL.into_iter().filter(named).collect(),
        None => ALL.to_vec(),
    };
    scripts(&off);
    let book = [
        ("Amount", None),
        ("Name", None),
        ("Pick", None),
        ("Open", None),
        ("Open", None),
        ("Search", Some("Coffee")),
        ("Pick", None),
        ("Search", Some("")),
        ("Day", None),
    ];
    screen(&off, LIST, "10,000 rows, sorted and searched", &book);
    let term = [
        ("Tick", None),
        ("Rename", None),
        ("Attend", None),
        ("Note", Some("abc")),
        ("Note", Some("")),
    ];
    screen(&off, VIEWS, "8 courses of 6,000 classes", &term);
}
