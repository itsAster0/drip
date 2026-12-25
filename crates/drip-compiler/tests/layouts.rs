//! Layouts that a plugin brings. `docs/open.md` says what holds for them.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use std::fmt::Write;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// The layouts of the engine as a plugin, and two others.
const BOXES: &str = include_str!("boxes.drip");

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
    stops: Vec<String>,
}

/// The window of a phone that is so wide, and maybe reads from right to left.
fn window(width: i32, right_to_left: bool) -> Vec<u8> {
    let mut bytes = Window::sized(width);
    *bytes.last_mut().unwrap() = u8::from(right_to_left);
    bytes
}

/// What is wrong with this app, or the app.
fn checked(text: &str) -> Result<drip_compiler::typed::App, String> {
    let source = |name, text, plugin| Source { name, text, plugin };
    let sources = [source("main", text, false), source("boxes", BOXES, true)];
    let checked = check(&sources);
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

impl Phone {
    fn new(text: &str) -> Phone {
        Phone::with(text, &window(400, false))
    }

    fn with(text: &str, window: &[u8]) -> Phone {
        let app = checked(text).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let stops = (0..).map_while(|at| built.stop(at)).map(str::to_owned);
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, window).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
            stops: stops.collect(),
        };
        phone.draw();
        phone
    }

    /// Gives how often a layout was asked.
    fn draw(&mut self) -> usize {
        let before = self.live.views.arranges;
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        self.live.views.arranges - before
    }

    fn press(&mut self, what: &str) -> usize {
        let parent = |node| self.live.views.parent(node);
        let tap = self.window.press(what, "", parent).expect(what);
        self.live.deliver(&mut self.said, &tap).unwrap();
        self.draw()
    }

    /// The bugs since the last time that somebody asked.
    fn bugs(&mut self) -> Vec<String> {
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        let count = self.said.0.drain(..).filter(bug).count();
        let last = self.live.vm.failure().map(|(_, it)| match it.bug {
            Bug::Stop(number) => self.stops[number as usize].clone(),
            bug => format!("{bug:?}"),
        });
        vec![last.unwrap_or_default(); count]
    }

    /// Each text and each box that can be seen, with its place.
    fn places(&self) -> Vec<(String, [i32; 4])> {
        let parts = self.window.parts().into_iter();
        parts
            .map(|it| (it.text.map_or(it.kind, |it| it.1), it.place))
            .collect()
    }

    fn place(&self, what: &str) -> [i32; 4] {
        let places = self.places();
        let found = places.iter().find(|it| it.0 == what);
        found
            .unwrap_or_else(|| panic!("{what} isn't in {places:?}"))
            .1
    }
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// Writes the same parts twice: with the layouts of the engine, and with those of the plugin.
fn random_part(rng: &mut Rng, depth: usize, left: &mut usize, ours: &mut String, own: &mut String) {
    *left = left.saturating_sub(1);
    let sizes = ["fit", "fit", "fit", ".fill", ".part(0.5)", "120", "37.5"];
    let (width, height) = (rng.pick(&sizes), rng.pick(&sizes));
    if depth == 0 || rng.below(3) == 0 {
        let part = match rng.below(6) {
            0 => "space()".to_owned(),
            1 => format!(
                "box(fill: .accent, width: {}, height: {}) {{ }}",
                10 + rng.below(90),
                5 + rng.below(40)
            ),
            2 => format!(
                "text(\"{}\", width: .fill)",
                rng.pick(&["a", "some words that fill"])
            ),
            _ => {
                let words = (0..1 + rng.below(9))
                    .map(|_| rng.pick(&["a", "word", "lengthy", "extraordinary"]));
                format!("text(\"{}\")", words.collect::<Vec<_>>().join(" "))
            }
        };
        writeln!(ours, "{part}").unwrap();
        writeln!(own, "{part}").unwrap();
        return;
    }
    let kind = rng.below(4);
    let (name, other) = [
        ("column", "col"),
        ("row", "line"),
        ("stack", "pile"),
        ("grid", "cells"),
    ][kind];
    let columns = if kind == 3 {
        format!("{}, ", 1 + rng.below(4))
    } else {
        String::new()
    };
    let (gap, pad) = (rng.below(4) * 5, rng.below(3) * 7);
    let aligns = ["start", "center", "end", "stretch", "baseline"];
    let align = rng.pick(if kind == 1 { &aligns } else { &aligns[..4] });
    let justify = rng.pick(&["start", "center", "end", "between"]);
    let mut looks = format!("gap: {gap}, pad: {pad}, justify: .{justify}");
    let mut inputs = format!(
        "gap: {gap}, pad: {pad}, justify: .{}{}",
        justify[..1].to_uppercase(),
        &justify[1..]
    );
    // Without it, each has its usual one.
    if rng.below(2) == 0 {
        write!(looks, ", align: .{align}").unwrap();
        write!(
            inputs,
            ", align: .{}{}",
            align[..1].to_uppercase(),
            &align[1..]
        )
        .unwrap();
    }
    for (look, input, size) in [("width", "wide", width), ("height", "tall", height)] {
        if size != "fit" {
            write!(looks, ", {look}: {size}").unwrap();
            let size = match size {
                ".fill" => ".Fill".to_owned(),
                ".part(0.5)" => ".Part(0.5)".to_owned(),
                size => format!(".Points({size})"),
            };
            write!(inputs, ", {input}: {size}").unwrap();
        }
    }
    writeln!(ours, "{name}({columns}{looks}) {{").unwrap();
    writeln!(own, "boxes.{other}({columns}{inputs}) {{").unwrap();
    for _ in 0..1 + rng.below(5) {
        if *left > 0 {
            random_part(rng, depth - 1, left, ours, own);
        }
    }
    writeln!(ours, "}}").unwrap();
    writeln!(own, "}}").unwrap();
}

/// The interface is enough for each layout that the engine has: every place is the same to the pixel.
#[test]
fn those_of_the_engine_as_a_plugin() {
    let seeds = 480;
    let some = |from: u64| {
        let (mut all, mut asked) = (0, 0);
        for seed in (from..seeds).step_by(4) {
            let mut rng = Rng(seed);
            let (mut ours, mut own) = (String::new(), String::new());
            for _ in 0..3 {
                random_part(
                    &mut rng,
                    4,
                    &mut (1 + seed as usize / 30),
                    &mut ours,
                    &mut own,
                );
            }
            let app = |body: &str| {
                format!("use boxes\nscreen Home() {{\n{body}}}\nfn main() {{ go(Home()) }}\n")
            };
            let (ours, own) = (app(&ours), app(&own));
            let window = window([400, 333, 700][rng.below(3)], rng.below(2) == 0);
            let one = Phone::with(&ours, &window);
            let mut other = Phone::with(&own, &window);
            assert_eq!(other.bugs(), [""; 0], "seed {seed}\n{own}");
            let (one, two) = (one.places(), other.places());
            for (one, two) in one.iter().zip(&two) {
                assert_eq!(one, two, "seed {seed}\n{ours}");
            }
            assert_eq!(one.len(), two.len(), "seed {seed}");
            all += one.len();
            asked += other.live.views.arranges;
        }
        (all, asked)
    };
    let found = std::thread::scope(|scope| {
        let all: Vec<_> = (0..4).map(|from| scope.spawn(move || some(from))).collect();
        all.into_iter()
            .map(|it| it.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (all, asked) = found
        .iter()
        .fold((0, 0), |sum, it| (sum.0 + it.0, sum.1 + it.1));
    assert!(
        all > 1000 && asked > 1000,
        "too little was compared: {all} parts, {asked} times asked"
    );
}

const BRICKS: &str = r#"
use boxes
state tall = 40
state columns = 2
state words = "one"
screen Home() {
  text(words)
  button("Other words") { words = "two" }
  button("Taller") { tall = 60 }
  button("Three") { columns = 3 }
  boxes.masonry(columns, gap: 10) {
    box(height: tall) { text("a") }
    box(height: 20) { text("b") }
    box(height: 30) { text("c") }
    box(height: 30) { text("d") }
  }
}
fn main() { go(Home()) }
"#;

#[test]
fn it_is_asked_only_when_something_about_it_changed() {
    let mut phone = Phone::new(BRICKS);
    assert_eq!(phone.place("b")[0], 205);
    assert_eq!(phone.place("d")[1] - phone.place("b")[1], 30);
    assert_eq!(phone.draw(), 0);
    // Something else on the screen, and the same screen drawn again.
    assert_eq!(phone.press("Other words"), 0);
    // Only how tall it is has changed, so the widths are known.
    let c = phone.place("c")[1];
    assert_eq!(phone.press("Taller"), 1);
    assert_eq!(phone.place("c")[1], c + 20);
    // Another function, so everything.
    assert!(phone.press("Three") > 1);
    assert_eq!(phone.place("d")[0], 0);
    assert_eq!(phone.bugs(), [""; 0]);
}

#[test]
fn from_right_to_left_without_a_word_about_it() {
    let phone = Phone::with(BRICKS, &window(400, true));
    let (a, b) = (phone.place("a"), phone.place("b"));
    assert!(a[0] > b[0], "{a:?} {b:?}");
    assert_eq!(b[0] + b[2], 195);
}

/// It follows a state and the fields of a record without being drawn again.
#[test]
fn what_it_reads_counts_too() {
    let mut phone = Phone::new(
        r#"
type Lesson { name: text, from: int }
state lessons = [Lesson { name: "Maths", from: 8 }, Lesson { name: "Physics", from: 10 }]
state hour = 20
view Day(all: [Lesson]) {
  arranged(
    area => Placed { parts: area.parts.map(it => Place { at: 0, size: it.wants }) }
    area => Placed { parts: all.map(it => Place { at: (it.from - 8) * hour, size: hour }) }
  ) { for it in all { text(it.name) } }
}
screen Home() {
  button("Later") { lessons[1].from = 11 }
  button("Larger") { hour = 50 }
  Day(lessons)
}
fn main() { go(Home()) }
"#,
    );
    let from = |phone: &Phone| phone.place("Physics")[1] - phone.place("Maths")[1];
    assert_eq!(from(&phone), 40);
    let drawn = phone.live.views.drawn;
    assert!(phone.press("Later") > 0);
    assert_eq!(from(&phone), 60);
    assert!(phone.press("Larger") > 0);
    assert_eq!(from(&phone), 150);
    assert_eq!(phone.live.views.drawn, drawn);
    assert_eq!(phone.bugs(), [""; 0]);
}

/// Whatever goes wrong in a layout, all its parts can be seen, the rest works, and the developer hears of it.
#[test]
fn one_that_goes_wrong_is_a_column() {
    let bad = [
        (
            "Placed { parts: [] }",
            "This layout has to give one `Place` for each part, in their order",
        ),
        (
            "Placed { parts: area.parts.map(it => Place { at: 0 / 0.0, size: 1 }) }",
            "This layout gave a place that is no number",
        ),
        (
            "Placed { parts: [Place { at: 0, size: [1.0][area.parts.len] }] }",
            "Range",
        ),
        ("endless(area)", "Time"),
    ];
    for (body, why) in bad {
        for down in [false, true] {
            let good = "Placed { parts: area.parts.map(it => Place { at: 0, size: it.wants }) }";
            let (across, other) = if down { (good, body) } else { (body, good) };
            let mut phone = Phone::new(&format!(
                r#"
state count = 0
fn endless(area: Area) -> Placed {{
  var n = 0
  while true {{ n = 1 - n }}
  return Placed {{ parts: [] }}
}}
screen Home() {{
  button("More") {{ count += 1 }}
  arranged(area => {across}, area => {other}) {{
    text("first {{count}}")
    text("second")
  }}
  text("after")
}}
fn main() {{ go(Home()) }}
"#
            ));
            let bugs = phone.bugs();
            assert_eq!(bugs, [why], "{body} {down}");
            let tops = ["first 0", "second", "after"].map(|it| phone.place(it));
            assert!(
                tops[0][1] < tops[1][1] && tops[1][1] < tops[2][1],
                "{tops:?}"
            );
            assert!(tops.iter().all(|it| it[0] == 0 && it[2] > 0), "{tops:?}");
            // It's tried again when something in it changed, but not for ever.
            for _ in 0..9 {
                phone.press("More");
            }
            assert_eq!(phone.bugs().len(), 2, "{body} {down}");
            assert!(phone.place("first 9")[1] < phone.place("second")[1]);
        }
    }
}

/// One mistake doesn't last longer than what caused it.
#[test]
fn it_goes_on_after_a_bug() {
    let mut phone = Phone::new(
        r#"
use boxes
state columns = 0
screen Home() {
  button("Two") { columns = 2 }
  boxes.masonry(columns) { text("a")  text("b") }
}
fn main() { go(Home()) }
"#,
    );
    assert!(!phone.bugs().is_empty());
    assert_eq!(phone.place("a")[0], phone.place("b")[0]);
    phone.press("Two");
    assert_eq!(phone.bugs(), [""; 0]);
    assert_eq!(phone.place("a")[1], phone.place("b")[1]);
}

#[test]
fn it_only_works_something_out() {
    let app = |body: &str| {
        let good = "Placed { parts: [] }";
        checked(&format!(
            "state asked = 0\nscreen Home() {{\n  arranged(area => {{\n    {body}\n    return {good}\n  }}, area => {good}) {{ }}\n}}\nfn main() {{ go(Home()) }}\n"
        ))
    };
    assert!(app("let all = asked").is_ok());
    let error = |body| app(body).err().expect(body);
    let changes = error("asked += 1");
    assert!(
        changes.contains("E052") && changes.contains("main:4"),
        "{changes}"
    );
    let pauses = error("wait(1s)");
    assert!(pauses.contains("E050"), "{pauses}");
}

/// `cargo test --release -p drip-compiler --test layouts -- --ignored --nocapture speed`
#[test]
#[ignore = "a measurement"]
fn speed() {
    use std::time::Instant;
    let app = |grid: &str| {
        format!(
            r#"
use boxes
state other = 0
state tall = 20
state side = 5
view All() {{
  {grid} {{
    for i in 0..1000 {{ let high = if i == 500 {{ tall }} else {{ 10 + i % 7 }}  box(height: high) {{ }} }}
  }}
}}
fn simple(area: Area) -> Placed {{ Placed {{ parts: area.parts.map(it => Place {{ at: 0, size: it.wants }}) }} }}
screen Home() {{
  button("Other {{other}}") {{ other += 1 }}
  button("Taller") {{ tall += 1 }}
  button("Wider") {{ side = 15 - side }}
  column(pad: side) {{
    All()
  }}
}}
fn main() {{ go(Home()) }}
"#
        )
    };
    for (name, grid) in [
        ("the grid of the engine", "grid(4, gap: 8)"),
        ("one from a plugin", "boxes.cells(4, gap: 8)"),
        ("the least that a layout can do", "arranged(simple, simple)"),
    ] {
        let mut phone = Phone::new(&app(grid));
        let mut best = |what: &str| {
            let (mut least, mut asked) = (f64::MAX, 0);
            for i in 0..60 {
                let what = what.replace("{}", &i.to_string());
                let parent = |node| phone.live.views.parent(node);
                let tap = phone.window.press(&what, "", parent).unwrap();
                phone.live.deliver(&mut phone.said, &tap).unwrap();
                let (start, before) = (Instant::now(), phone.live.views.arranges);
                let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
                least = least.min(start.elapsed().as_secs_f64() * 1e6);
                asked = phone.live.views.arranges - before;
                phone.window.apply(&bytes).unwrap();
            }
            format!("{least:.0} µs, asked {asked} times")
        };
        println!(
            "1,000 parts in {name}: something else {}; one is taller {}; another width {}",
            best("Other {}"),
            best("Taller"),
            best("Wider")
        );
    }
}
