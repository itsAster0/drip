//! Saved values from the source to the files and back, also from one release to the next.

use drip_code::border::{APP, Interpreter};
use drip_compiler::typed::{self, DeclKind};
use drip_compiler::{Built, GAVE, Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{Saved, ToyVault};
use drip_vm::{Limits, Vm};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// A folder of a phone, gone at the end.
struct Disk(PathBuf);

impl Disk {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "drip-kept-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        Disk(folder)
    }

    fn bytes(&self) -> Vec<u8> {
        std::fs::read(self.0.join("saved")).unwrap()
    }

    fn has(&self, text: &str) -> bool {
        let bytes = self.bytes();
        bytes.windows(text.len()).any(|it| it == text.as_bytes())
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// An app on a phone. Each function without inputs is something that the user does.
struct App {
    built: Built<'static>,
    app: &'static typed::App,
    live: Live<Vm>,
    /// The states that got their first value, because what the phone kept doesn't fit.
    lost: Vec<String>,
}

impl App {
    fn start(text: &str, disk: &Disk) -> Self {
        Self::on(text, &disk.0, 1)
    }

    fn on(text: &str, folder: &Path, phone: u64) -> Self {
        let source = Source {
            name: "main",
            text,
            plugin: false,
        };
        let checked = check(&[source]);
        let shown = checked.errors.iter();
        let shown: String = shown.map(|it| it.show_in(&[("main", text)])).collect();
        let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
        // Each test starts a few.
        let app: &'static typed::App = Box::leak(app.into());
        let plain = |decl: &typed::Decl| {
            let start = matches!(&decl.kind, DeclKind::Fn(it) if it.inputs.is_empty() && it.generics.is_empty());
            decl.file == 0 && start && decl.scope.is_none()
        };
        let wanted: Vec<usize> = (0..app.decls.len())
            .filter(|&id| plain(&app.decls[id]))
            .collect();
        let built = build_to_run(app, &wanted).unwrap_or_else(|all| panic!("{text}\n{all:?}"));
        for run in &built.runs {
            assert!(run.func.is_ok(), "{text}\n{:?}", run.func);
        }
        let mut said = Said::default();
        let saved = Saved::open(folder, ToyVault::new(phone)).unwrap();
        let live = Live::new(
            Vm::empty(LIMITS),
            built.module.clone(),
            Some(saved),
            &mut said,
        );
        assert!(!said.0.contains(&Out::BadFirst), "{text}");
        let mut new = App {
            built,
            app,
            live,
            lost: vec![],
        };
        new.hear(&said);
        new
    }

    fn hear(&mut self, said: &Said) {
        for out in &said.0 {
            match out {
                Out::NoFit { state, .. } => self.lost.push(self.live.vm.text(*state).into()),
                Out::NotSaved(why) => panic!("{why:?}"),
                _ => {}
            }
        }
    }

    /// Runs a function, and shows what it gives.
    fn does(&mut self, name: &str) -> String {
        let mut runs = self.built.runs.iter();
        let run = runs.find(|run| self.app.decls[run.decl].name == name);
        let run = run.unwrap_or_else(|| panic!("there is no {name}"));
        let (decl, start) = (run.decl, self.live.vm.name(&run.start));
        let mut said = Said::default();
        self.live.event(&mut said, APP, start, vec![]);
        self.hear(&said);
        let gave = said.0.into_iter().find_map(|out| match out {
            Out::Start {
                call,
                effect,
                inputs,
            } if self.live.vm.text(effect) == GAVE => Some((call, inputs)),
            _ => None,
        });
        let Some((call, results)) = gave else {
            panic!("{name} ended with {:?}", self.live.vm.failure());
        };
        let mut said = Said::default();
        self.live.answer(&mut said, call, vec![]);
        self.hear(&said);
        let shown = self.built.show(decl, &results);
        shown.unwrap_or_else(|why| format!("error {why}"))
    }

    /// The user closes the app.
    fn stop(mut self) {
        self.live.saved().unwrap().flush().unwrap();
    }
}

const ALL: &str = "\
type CourseId = new text
type Box<T> { it: T, more: [T] = [] }
type Course { id: CourseId, name: text, seen: bool = false, next: Course? = nil, tags: [Tag] = [] }
enum Day { Monday, Tuesday, Friday }
enum Trouble { Late \"too late\", Lost \"it is lost\" }
enum Tag { None, Some(it: int), Both(a: text, b: num?), Wide(a: int, b: int, c: int, d: int, e: int, f: int, g: Course), Tree(of: [Tag]) }
enum Seven { No, Yes(a: int, b: int, c: int, d: int, e: int, f: int) }
saved count = 0
saved part = 0.5
saved dark = false
saved name = \"\"
saved wait = 1s
saved id = CourseId(\"none\")
saved maybe: int? = nil
saved word: text? = nil
saved day = Day.Monday
saved tag = Tag.None
saved seven: Seven? = nil
saved trouble: Trouble? = nil
saved all: [Course] = []
saved by_id: [CourseId: Course] = [:]
saved by_day: [Day: int] = [:]
saved by_trouble: [Trouble: text] = [:]
saved tags: [Tag] = []
saved longs: Box<duration> = Box { it: 1s }
saved ints: Box<int> = Box { it: 1 }
saved secret: private text? = nil
fn set() {
  let a = Course { id: CourseId(\"a\"), name: \"Maths\", tags: [.Some(3), .None, .Both(\"x\", 1.5)] }
  let b = Course { id: CourseId(\"b\"), name: \"Physics\", seen: true, next: a }
  a.next = b
  count = 7
  part = 1.25
  dark = true
  name = \"ä two\"
  wait = 3m
  id = a.id
  maybe = 4
  word = \"word\"
  day = .Friday
  tag = .Wide(1, 2, 3, 4, 5, 6, b)
  seven = .Yes(1, 2, 3, 4, 5, 6)
  trouble = .Lost
  all = [a, b, a]
  by_id = [a.id: a, b.id: b]
  by_day = [.Tuesday: 2, .Friday: 5]
  by_trouble = [.Lost: \"x\"]
  tags = [.Tree([.Some(1), .Tree([])]), .Both(\"y\", nil)]
  longs = Box { it: 2h, more: [1ms] }
  ints = Box { it: 2, more: [5, 6] }
  secret = \"abc-secret\"
}
fn numbers() -> text { \"{count} {part} {dark} {name} {maybe ?? 0} {word ?? \"-\"}\" }
fn times() -> Box<[duration]> { Box { it: [wait, longs.it], more: [longs.more] } }
fn the_id() -> CourseId { id }
fn days() -> [Day: int] { by_day }
fn a_day() -> Day { day }
fn a_tag() -> int { match tag { .Wide(a, b, c, d, e, f, g) => if g.name == \"Physics\" { a + f } else { 0 }, _ => -1 } }
fn a_seven() -> Seven? { seven }
fn a_trouble() -> Trouble? { trouble }
fn troubles() -> [Trouble: text] { by_trouble }
fn by_ids() -> text { if let it = by_id[CourseId(\"b\")] { it.name } else { \"-\" } }
fn names() -> [text] { all.map(it => it.name) }
fn first_tags() -> [Tag] { if all.len > 0 { all[0].tags } else { [] } }
fn around() -> bool {
  if all.len < 3 { return false }
  let a = all[0]
  let b = all[1]
  return a == all[2] && a.next == b && b.next == a && b.seen
}
fn more_tags() -> [Tag] { tags }
fn some_ints() -> [[int]] { [[ints.it], ints.more] }
fn is_secret() -> bool { if secret == \"abc-secret\" { true } else { false } }
";

const SHOWN: [&str; 16] = [
    "by_ids",
    "numbers",
    "times",
    "the_id",
    "days",
    "a_day",
    "a_tag",
    "a_seven",
    "a_trouble",
    "troubles",
    "names",
    "first_tags",
    "around",
    "more_tags",
    "some_ints",
    "is_secret",
];

#[test]
fn every_type_comes_back() {
    let disk = Disk::new();
    let mut app = App::start(ALL, &disk);
    let first = SHOWN.map(|name| app.does(name));
    app.does("set");
    let set = SHOWN.map(|name| app.does(name));
    assert_eq!(set[1], "\"7 1.25 true ä two 4 word\"");
    assert_eq!((&*set[6], &*set[12], &*set[15]), ("7", "true", "true"));
    for (at, name) in SHOWN.iter().enumerate() {
        assert_ne!(first[at], set[at], "{name}");
    }
    app.stop();
    assert!(disk.has("Physics") && !disk.has("abc-secret"));
    let mut app = App::start(ALL, &disk);
    assert_eq!(SHOWN.map(|name| app.does(name)), set);
    assert!(app.lost.is_empty());
}
