//! Random loops over records, numbers and ranges, each run one row at a time and many at a time. Both have to give the same, also the same bug at
//! the same place, whatever the body does. `random.rs` compares whole programs with a second way to work them out, but its loops only have
//! whole numbers in them.

use drip_code::Bug;
use drip_compiler::{Source, build, check};
use drip_fuzz::Rng;
use drip_vm::{Failure, Limits, Vm};
use std::fmt::Write;

const BEGIN: &str = r#"
type Owner { key id: int, likes: int, rate: num }
type Row { key id: int, n: int, m: int, x: num, ok: bool, name: text, by: Owner, next: Row? }

fn owners() -> [Owner] {
  var all: [Owner] = []
  for i in 0..7 { all.push(Owner { id: i, likes: i * 5 % 11 - 3, rate: (i * 3 % 8) / 4 }) }
  return all
}

fn rows(count: int) -> [Row] {
  let by = owners()
  let names = ["", "tea", "a cup of tea", "tée", "Milk and bread for the week"]
  var all: [Row] = []
  var last: Row? = nil
  for i in 0..count {
    let row = Row {
      id: i
      n: i * 37 % 101 - 20
      m: i % 6
      x: (i * 29 % 64 - 20) / 8
      ok: i * i % 3 == 1
      name: names[i * 3 % 5]
      by: by[i * 4 % 7]
      next: last
    }
    all.push(row)
    if i % 4 != 1 { last = row }
  }
  return all
}
"#;

/// Writes a body. Everything in it is read or set by the names that `START` and the head of the loop have.
struct Bodies {
    rng: Rng,
    /// What the head of the loop gives: a record with its place, a whole number, a decimal.
    over: usize,
    /// How many names there are from `let`.
    lets: usize,
    /// Some numbers are close to the largest or the smallest one.
    large: bool,
}

const LARGE: [&str; 4] = [
    "9223372036854775000",
    "4611686018427387904",
    "(0 - 9223372036854775000)",
    "281474976710656",
];

impl Bodies {
    fn int(&mut self, deep: usize) -> String {
        let row = self.over < 3;
        let ends = [
            "a",
            "b",
            "at",
            "at",
            "most",
            "r.n",
            "r.m",
            "r.id",
            "r.by.likes",
            "r.n",
            "r.by.id",
        ];
        if self.large && self.rng.percent(12) {
            return self.rng.pick(&LARGE).into();
        }
        if deep == 0 || self.rng.percent(25) {
            return match self.rng.below(10) {
                0..=2 => (self.rng.below(12) as i64 - 3).to_string(),
                3 if self.lets > 0 => format!("v{}", self.rng.below(self.lets)),
                _ => self
                    .rng
                    .pick(&ends[..if row { ends.len() } else { 5 }])
                    .into(),
            };
        }
        let one = self.int(deep - 1);
        match self.rng.below(12) {
            0..=2 => format!("({one} + {})", self.int(deep - 1)),
            3..=4 => format!("({one} - {})", self.int(deep - 1)),
            5..=6 => format!("({one} * {})", self.rng.below(9)),
            7 => format!("({one} * {})", self.int(0)),
            8..=9 => format!("({one} % {})", 1 + self.rng.below(9)),
            // Sometimes there is no such item.
            10 => format!("some[{one} % {}]", self.rng.pick(&[5, 7, 7, 7, 8])),
            _ => format!(
                "(if {} {{ {one} }} else {{ {} }})",
                self.bool(deep - 1),
                self.int(deep - 1)
            ),
        }
    }

    fn num(&mut self, deep: usize) -> String {
        if deep == 0 || self.rng.percent(25) {
            let ends = ["x", "z", "0.5", "-1.25", "3.0", "r.x", "r.by.rate", "r.x"];
            return self
                .rng
                .pick(&ends[..if self.over < 3 { 8 } else { 5 }])
                .into();
        }
        let one = self.num(deep - 1);
        match self.rng.below(6) {
            0..=1 => format!("({one} + {})", self.num(deep - 1)),
            2 => format!("({one} - {})", self.num(deep - 1)),
            3 => format!("({one} * {})", self.num(deep - 1)),
            4 => format!("({one} / {})", self.num(0)),
            _ => format!("({} * 0.25)", self.int(deep - 1)),
        }
    }

    fn bool(&mut self, deep: usize) -> String {
        let row = self.over < 3;
        match self.rng.below(if deep == 0 { 7 } else { 11 }) {
            0 => "f".into(),
            1 if row => "r.ok".into(),
            2 if row => format!(
                "r.name.has(\"{}\")",
                self.rng.pick(&["tea", "é", "", "bread for", "nothing"])
            ),
            3 if row => format!("(r.name == {})", self.rng.pick(&["t", "\"tea\"", "\"\""])),
            4 => {
                let of = self.rng.pick(&["<", "<=", ">", "=="]);
                format!("({} {of} {})", self.num(deep.min(1)), self.num(0))
            }
            1..=3 | 5 | 6 => {
                let of = self.rng.pick(&["<", "<=", ">", ">=", "==", "!="]);
                format!("({} {of} {})", self.int(deep.min(1)), self.int(0))
            }
            7 => format!("!{}", self.bool(deep - 1)),
            8 | 9 => format!("({} && {})", self.bool(deep - 1), self.bool(deep - 1)),
            _ => format!("({} || {})", self.bool(deep - 1), self.bool(deep - 1)),
        }
    }

    fn body(&mut self, deep: usize, out: &mut String) {
        let lets = self.lets;
        for _ in 0..1 + self.rng.below(4) {
            self.statement(deep, out);
        }
        self.lets = lets;
    }

    fn statement(&mut self, deep: usize, out: &mut String) {
        let row = self.over < 3;
        let of = self.rng.pick(&["a", "a", "b"]);
        let line = match self.rng.below(if deep == 0 { 15 } else { 21 }) {
            0..=3 => format!(
                "{of} {} {}",
                self.rng.pick(&["+=", "+=", "-="]),
                self.int(2)
            ),
            4 => format!("{of} += {}", self.rng.pick(&["1", "1", "7"])),
            5 => format!(
                "{} {} {}",
                self.rng.pick(&["x", "z"]),
                self.rng.pick(&["+=", "-="]),
                self.num(2)
            ),
            6 => format!("{of} = {}", self.int(2)),
            7 => format!("{} = {}", self.rng.pick(&["x", "z"]), self.num(1)),
            8 => format!("f = {}", self.bool(1)),
            9 if row => "t = r.name".into(),
            // A second place for the list, so the next change copies it.
            10 if self.rng.percent(40) => {
                format!(
                    "ints.push({})
held = ints",
                    self.int(1)
                )
            }
            10 => format!("ints.push({})", self.int(1)),
            11 => format!("nums.push({})", self.num(1)),
            12 if row => "picked.push(r)".into(),
            12 => format!("if {} > most {{ most = {} }}", self.int(0), self.int(0)),
            13 => {
                let value = self.int(2);
                let line = format!("let v{} = {value}", self.lets);
                self.lets += 1;
                line
            }
            14 if self.rng.percent(30) => format!("some[at % 7] = {}", self.int(1)),
            14 if row => "names.push(r.name)".into(),
            20 => {
                let leave = self.rng.pick(&["break", "continue", "continue"]);
                format!("if {} {{ {leave} }}", self.bool(1))
            }
            9 | 14 => return,
            _ => {
                let mut line = format!("if {} {{\n", self.bool(2));
                self.body(deep - 1, &mut line);
                if self.rng.percent(50) {
                    line += "} else {\n";
                    self.body(deep - 1, &mut line);
                }
                line + "}"
            }
        };
        writeln!(out, "{line}").unwrap();
    }
}

fn program(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let over = rng.below(6);
    let count = rng.pick(&[0, 5, 23, 24, 40, 90, 300, 600]);
    let large = rng.percent(15);
    let first = if large { rng.pick(&LARGE) } else { "0" };
    let mut bodies = Bodies {
        rng,
        over,
        lets: 0,
        large,
    };
    let head = match over {
        0 | 1 => "for r, at in all",
        // Not one after the other in memory any more.
        2 => "for r, at in all.sort(.n)",
        3 => "for n, at in all.map(.m)",
        4 => "for at in 0..count",
        _ => "for at in 3 - count..count * 2 - 7",
    };
    let mut loops = String::new();
    // The second one begins with what the first one left.
    for _ in 0..1 + bodies.rng.below(2) {
        let mut body = String::new();
        bodies.body(2, &mut body);
        writeln!(loops, "  {head} {{\n{body}  }}").unwrap();
    }
    format!(
        "{BEGIN}
fn main() -> text {{
  let count = {count}
  let all = rows(count)
  var some = [4, -1, 0, 3, 100, 2, 9]
  var a = {first}
  var b = 5
  var most = 2
  var x = 0.0
  var z = 1.5
  var f = false
  var t = \"tea\"
  var ints: [int] = []
  var held: [int] = []
  var nums: [num] = []
  var names: [text] = []
  var picked: [Row] = []
{loops}
  let last = \"{{some.map(n => \"{{n}}\").join(\",\")}} {{names.join(\",\")}} {{picked.map(r => \"{{r.id}}\").join(\",\")}}\"
  return \"{{held.len}} {{a}} {{b}} {{most}} {{x}} {{z}} {{f}} {{t}} {{ints.map(n => \"{{n}}\").join(\",\")}} {{nums.map(n => \"{{n}}\").join(\",\")}} {{last}}\"
}}
"
    )
}

/// How a program ended with all steps and memory, and what stopped it with less.
#[derive(Default)]
struct Ends {
    good: usize,
    /// It copied too many items.
    copies: usize,
    memory: usize,
}

fn try_one(seed: u64, ends: &mut Ends) {
    let text = program(seed);
    let checked = check(&[Source {
        name: "main",
        text: &text,
        plugin: false,
    }]);
    let files = [("main", &*text)];
    let wrong: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    let app = checked.app.unwrap_or_else(|| panic!("{text}\n{wrong}"));
    let main = app.decls.iter().position(|it| it.name == "main").unwrap();
    let built = build(&app, &[main]).unwrap_or_else(|_| panic!("{text}\ndoesn't build"));
    let func = *built.runs[0]
        .func
        .as_ref()
        .unwrap_or_else(|_| panic!("{text}\ndoesn't build"));
    let result = built.module.funcs[func].results[0];
    // The same with `least` rows on at a time as one by one, or it says how both ended.
    let same = |limits: Limits, all: &[usize]| {
        let run = |least| -> Result<String, Failure> {
            let mut vm = Vm::new(built.module.clone(), limits);
            vm.many_from(least);
            vm.run(func, &[]).map(|values| vm.show(values[0], result))
        };
        let want = run(None);
        for &least in all {
            let got = run(Some(least));
            let Limits {
                steps,
                copies,
                bytes,
                ..
            } = limits;
            assert!(
                got == want,
                "{text}\nseed {seed}, {steps} steps, {copies} copies, {bytes} bytes, from {least} rows on\none by one {want:?}\nmany       {got:?}"
            );
        }
        want.map_err(|failure| failure.bug)
    };
    let enough = Limits {
        steps: 10_000_000,
        depth: 100,
        copies: 100_000_000,
        bytes: 1 << 26,
        event: 1 << 20,
    };
    ends.good += usize::from(same(enough, &[1, 2, 24]).is_ok());
    // It can run out of each of these at every row.
    let mut rng = Rng::new(seed);
    let steps = 200 + rng.below(6000) as u64;
    let _ = same(Limits { steps, ..enough }, &[1, 24]);
    let copies = rng.below(3000) as u64;
    let end = same(Limits { copies, ..enough }, &[1, 24]);
    ends.copies += usize::from(end == Err(Bug::Copies));
    // Little room for an event, so that most of it counts.
    let (bytes, event) = (20_000 + rng.below(120_000), 1 << 10);
    let end = same(
        Limits {
            bytes,
            event,
            ..enough
        },
        &[1, 24],
    );
    ends.memory += usize::from(end == Err(Bug::Memory));
}

fn try_many(first: u64) {
    let mut ends = Ends::default();
    (first..first + 700).for_each(|seed| try_one(seed, &mut ends));
    let Ends {
        good,
        copies,
        memory,
    } = ends;
    println!(
        "{good} of 700 end without a bug, {copies} copy too much, {memory} need too much memory"
    );
    assert!((350..690).contains(&good));
    assert!(copies > 20 && memory > 50);
}

#[test]
fn many_rows_give_what_one_by_one_gives_1() {
    try_many(0);
}

#[test]
fn many_rows_give_what_one_by_one_gives_2() {
    try_many(1_000_000);
}

/// For a change to how loops run: `cargo test --release -p drip-compiler --test loops -- --ignored`
#[test]
#[ignore]
fn many_more() {
    let threads = std::thread::available_parallelism().unwrap().get() as u64;
    let each = 200_000 / threads;
    let tries = |at: u64| {
        let first = 10_000_000 + at * each;
        let wrong = (first..first + each).filter_map(|seed| {
            let wrong = std::panic::catch_unwind(|| try_one(seed, &mut Ends::default())).err()?;
            Some(wrong.downcast().map_or("?".into(), |it: Box<String>| *it))
        });
        wrong.collect::<Vec<String>>()
    };
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..threads)
            .map(|at| scope.spawn(move || tries(at)))
            .collect();
        all.into_iter().flat_map(|it| it.join().unwrap()).collect()
    });
    let shortest = wrong.iter().min_by_key(|it| it.len());
    assert!(
        wrong.is_empty(),
        "{} are wrong. The shortest:\n{}",
        wrong.len(),
        shortest.unwrap()
    );
}
