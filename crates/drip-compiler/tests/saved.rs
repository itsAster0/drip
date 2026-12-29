//! Saved values from the source to the files and back, also from one release to the next.

use drip_code::border::{APP, Interpreter};
use drip_compiler::typed::{self, DeclKind};
use drip_compiler::{Built, GAVE, Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{Folders, Opened, Saved, ToyVault, Vault};
use drip_vm::{Limits, Vm};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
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

    fn copy(&self) -> Self {
        let new = Disk::new();
        for file in std::fs::read_dir(&self.0).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), new.0.join(file.file_name())).unwrap();
        }
        new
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

fn checked(text: &str) -> typed::App {
    let source = Source {
        name: "main",
        text,
        plugin: false,
    };
    let checked = check(&[source]);
    let shown = checked.errors.iter();
    let shown: String = shown.map(|it| it.show_in(&[("main", text)])).collect();
    checked.app.unwrap_or_else(|| panic!("{shown}"))
}

fn built<'a>(app: &'a typed::App, text: &str) -> Rc<RefCell<Built<'a>>> {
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
    Rc::new(RefCell::new(built))
}

/// An app on a phone. Each function without inputs is something that the user does.
struct App<'a> {
    built: Rc<RefCell<Built<'a>>>,
    app: &'a typed::App,
    live: Live<Vm>,
    /// The states that got their first value, because what the phone kept doesn't fit.
    lost: Vec<String>,
    /// Those where what makes the value from the old one has a bug.
    bugs: Vec<String>,
}

impl App<'static> {
    fn start(text: &str, disk: &Disk) -> Self {
        Self::on(text, &disk.0, 1)
    }

    /// Each test starts a few, so these can stay until its end.
    fn build(text: &str) -> (&'static typed::App, Rc<RefCell<Built<'static>>>) {
        let app: &'static typed::App = Box::leak(checked(text).into());
        (app, built(app, text))
    }

    fn on(text: &str, folder: &Path, phone: u64) -> Self {
        Self::with(text, folder, ToyVault::new(phone))
    }

    fn with(text: &str, folder: &Path, vault: impl Vault) -> Self {
        let (app, built) = Self::build(text);
        Self::of(app, &built, text, folder, vault)
    }

    /// A new release comes while the app runs.
    fn update(&mut self, text: &str) {
        let (app, built) = Self::build(text);
        let mut said = Said::default();
        self.live
            .load(&mut said, built.borrow().module.clone(), true);
        assert!(said.0.iter().any(|out| matches!(out, Out::Loaded { .. })));
        assert!(!said.0.contains(&Out::BadFirst), "{text}");
        (self.app, self.built) = (app, built);
        self.hear(&said);
    }
}

impl<'a> App<'a> {
    fn of(
        app: &'a typed::App,
        built: &Rc<RefCell<Built<'a>>>,
        text: &str,
        folder: &Path,
        vault: impl Vault,
    ) -> Self {
        let mut said = Said::default();
        let saved = Saved::open(&Folders::one(folder), vault).unwrap();
        let live = Live::new(
            Vm::empty(LIMITS),
            built.borrow().module.clone(),
            Some(saved),
            &mut said,
        );
        assert!(!said.0.contains(&Out::BadFirst), "{text}");
        let mut new = App {
            built: built.clone(),
            app,
            live,
            lost: vec![],
            bugs: vec![],
        };
        new.hear(&said);
        new
    }

    fn hear(&mut self, said: &Said) {
        for out in &said.0 {
            match out {
                Out::NoFit { state, .. } => self.lost.push(self.live.vm.text(*state).into()),
                Out::BadTurn { state, .. } => {
                    self.bugs.push(self.live.vm.text(*state).into());
                }
                Out::NotSaved(why) => panic!("{why:?}"),
                _ => {}
            }
        }
    }

    /// Runs a function, and shows what it gives.
    fn does(&mut self, name: &str) -> String {
        let built = self.built.borrow();
        let mut runs = built.runs.iter();
        let run = runs.find(|run| self.app.decls[run.decl].name == name);
        let run = run.unwrap_or_else(|| panic!("there is no {name}"));
        let (decl, start) = (run.decl, self.live.vm.name(&run.start));
        drop(built);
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
        let shown = self.built.borrow_mut().show(decl, &results);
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
saved gaps: [int?] = []
saved words: [int: text?] = [:]
saved holes: [Course?] = []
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
  gaps = [nil, 3, nil]
  words = [1: nil, 2: \"two\"]
  holes = [nil, b]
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
fn some_gaps() -> [int?] { gaps }
fn some_words() -> [int: text?] { words }
fn some_holes() -> text { holes.map(it => it?.name ?? \"-\").join(\",\") }
fn is_secret() -> bool { if secret == \"abc-secret\" { true } else { false } }
";

const SHOWN: [&str; 19] = [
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
    "some_gaps",
    "some_words",
    "some_holes",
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
    assert_eq!(
        set[16..],
        ["[nil, 3, nil]", "[1: nil, 2: \"two\"]", "\"-,Physics\""]
    );
    for (at, name) in SHOWN.iter().enumerate() {
        assert_ne!(first[at], set[at], "{name}");
    }
    app.stop();
    assert!(disk.has("Physics") && !disk.has("abc-secret"));
    let mut app = App::start(ALL, &disk);
    assert_eq!(SHOWN.map(|name| app.does(name)), set);
    assert!(app.lost.is_empty());
}

const OLD: &str = "\
type Note = new text
type Item { id: int, name: text, gone: [Note] = [], next: Item? = nil }
enum Mood { Good, Bad(why: text) }
saved items: [Item] = []
saved mood = Mood.Good
saved size = 1
saved note = Note(\"\")
fn set() {
  let first = Item { id: 1, name: \"one\", gone: [Note(\"x\")] }
  items = [first, Item { id: 2, name: \"two\", next: first }]
  mood = .Bad(\"rain\")
  size = 5
  note = Note(\"n\")
}
fn shown() -> [Item] { items }
fn others() -> text { \"{size} {match mood { .Good => \"good\", .Bad(why) => why }}\" }
fn the_note() -> Note { note }
";

/// A field more, whose default needs others, and one less.
const NEW: &str = "\
type Note = new text
type Tag { name: text }
type Item { name: text, stars: int = most(), tags: [Tag] = [Tag { name: START }], id: int, next: Item? = nil }
enum Mood { Good, Bad(why: text) }
let START = \"new\"
let sizes = [1, 3, 2]
state extra = 7
fn most() -> int { sizes.len + extra - 7 }
saved items: [Item] = []
saved mood = Mood.Good
saved size = 1
saved note = Note(\"\")
fn shown() -> [Item] { items }
fn others() -> text { \"{size} {match mood { .Good => \"good\", .Bad(why) => why }}\" }
fn add() { items.push(Item { id: 3, name: \"three\" }) }
fn apart() -> bool { items[0].tags[0] != items[1].tags[0] }
fn the_note() -> Note { note }
";

const OLD_ITEMS: &str = "[Item { id: 1, name: \"one\", gone: [Note(\"x\")], next: nil }, \
    Item { id: 2, name: \"two\", gone: [], next: Item { id: 1, name: \"one\", gone: [Note(\"x\")], next: nil } }]";
const NEW_ITEMS: &str = "[Item { name: \"one\", stars: 3, tags: [Tag { name: \"new\" }], id: 1, next: nil }, \
    Item { name: \"two\", stars: 3, tags: [Tag { name: \"new\" }], id: 2, next: \
    Item { name: \"one\", stars: 3, tags: [Tag { name: \"new\" }], id: 1, next: nil } }]";

#[test]
fn an_update_adds_and_removes_fields() {
    for running in [false, true] {
        let disk = Disk::new();
        let mut app = App::start(OLD, &disk);
        app.does("set");
        assert_eq!(app.does("shown"), OLD_ITEMS);
        if running {
            app.update(NEW);
        } else {
            app.stop();
            app = App::start(NEW, &disk);
        }
        assert_eq!(app.does("shown"), NEW_ITEMS);
        assert_eq!(app.does("others"), "\"5 rain\"");
        assert_eq!(app.does("apart"), "true");
        app.stop();
        // Nothing was set, so the older release still finds all of it.
        let mut app = App::start(OLD, &disk);
        assert_eq!(app.does("shown"), OLD_ITEMS);
        app.stop();
        let mut app = App::start(NEW, &disk);
        app.does("add");
        app.stop();
        let mut app = App::start(NEW, &disk);
        let three =
            "Item { name: \"three\", stars: 3, tags: [Tag { name: \"new\" }], id: 3, next: nil }";
        let all = format!("{}, {three}]", NEW_ITEMS.trim_end_matches(']'));
        // The end of `NEW_ITEMS` has a bracket inside a record.
        assert_eq!(app.does("shown"), all);
        assert!(app.lost.is_empty());
        app.stop();
        let mut app = App::start(OLD, &disk);
        assert!(
            app.does("shown")
                .ends_with("Item { id: 3, name: \"three\", gone: [], next: nil }]")
        );
    }
}

/// What was saved stays when a type becomes a `value type`, and also the other way.
#[test]
fn a_type_becomes_a_value_type() {
    let with = |word: &str| {
        format!(
            "\
{word} Point {{ x: num, y: num }}
type Pin {{ key id: int, at: Point }}
saved home: Point? = nil
saved pins: [Pin] = []
fn set() {{ home = Point {{ x: 1, y: 2.5 }}  pins = [Pin {{ id: 1, at: home ?? Point {{ x: 0, y: 0 }} }}] }}
fn shown() -> [Pin] {{ pins }}
fn same() -> bool {{ if let it = home {{ it == pins[0].at && it == Point {{ x: 1, y: 2.5 }} }} else {{ false }} }}
"
        )
    };
    let disk = Disk::new();
    let mut app = App::start(&with("type"), &disk);
    app.does("set");
    let shown = app.does("shown");
    assert!(shown.contains("2.5"), "{shown}");
    assert_eq!(app.does("same"), "false");
    app.stop();
    let value = with("value type");
    let mut app = App::start(&value, &disk);
    assert_eq!(
        (app.does("shown"), &*app.does("same")),
        (shown.clone(), "true")
    );
    app.update(&with("type"));
    assert_eq!(
        (app.does("shown"), &*app.does("same")),
        (shown.clone(), "false")
    );
    app.update(&value);
    assert_eq!((app.does("shown"), &*app.does("same")), (shown, "true"));
    assert!(app.lost.is_empty());
}

/// The value is under its new name after one start, though nobody set it. So a later release needs the old name no more.
#[test]
fn a_new_name_takes_the_value_along() {
    let old = "\
saved weekly = false
saved names: [text] = []
saved size = 1
fn set() { weekly = true  names = [\"a\", \"b\"] }
fn small() { size = 1 }
";
    let both = "\
enum View { Day, Week }
type Row { name: text }
state shown = if weekly { View.Week } else { View.Day }
saved view = shown
saved again = view
saved weekly = false
saved names: [text] = []
saved size = 1
saved width = size
scope Account(key id: int) { saved rows: [Row] = names.map(it => Row { name: it }) }
fn it() -> text { \"{match view { .Day => 1, .Week => 7 }} {match again { .Day => 1, .Week => 7 }} {width}\" }
fn day() { view = .Day }
fn rows() -> text { Account.open(1).rows.map(it => it.name).join(\",\") }
";
    let new = "\
enum View { Day, Week }
type Row { name: text }
saved view = View.Day
saved again = View.Day
saved width = 5
scope Account(key id: int) { saved rows: [Row] = [] }
fn it() -> text { \"{match view { .Day => 1, .Week => 7 }} {match again { .Day => 1, .Week => 7 }} {width}\" }
fn rows() -> text { Account.open(1).rows.map(it => it.name).join(\",\") }
fn others() -> text { Account.open(2).rows.map(it => it.name).join(\",\") }
";
    for running in [false, true] {
        let disk = Disk::new();
        let mut app = App::start(old, &disk);
        app.does("set");
        if running {
            app.update(both);
        } else {
            app.stop();
            app = App::start(both, &disk);
        }
        app.does("rows");
        app.stop();
        let mut app = App::start(new, &disk);
        // Nobody ever set `size`, so `width` isn't bound to what that began with.
        assert_eq!(app.does("it"), "\"7 7 5\"");
        assert_eq!(app.does("rows"), "\"a,b\"");
        // This one wasn't open while the old name was there.
        assert_eq!(app.does("others"), "\"\"");
        app.stop();
    }

    // What was set under the new name stays, whatever the old one holds.
    let disk = Disk::new();
    let mut app = App::start(old, &disk);
    app.does("set");
    app.stop();
    let mut app = App::start(both, &disk);
    app.does("day");
    app.stop();
    let mut app = App::start(both, &disk);
    assert_eq!(app.does("it"), "\"1 7 1\"");
    app.stop();
    // One that doesn't fit any more is left for the older release.
    let other = "saved view = weekly\nsaved weekly = false\nfn it() -> bool { view }\n";
    let app = App::start(other, &disk);
    assert_eq!(app.lost, ["main.view"]);
    app.stop();
    let mut app = App::start(both, &disk);
    assert_eq!(app.does("it"), "\"1 7 1\"");
}

const FIRST: &str = "\
type Row { name: text }
saved weekly = 1
saved names: [Row] = []
scope User(key id: int) {
  saved rows: [Row] = []
}
scope Part(key at: int) in User { saved size = 0 }
fn set() {
  weekly = 2
  names = [Row { name: \"a\" }, Row { name: \"b\" }]
  let user = User.open(1)
  user.rows = [Row { name: \"mine\" }]
  Part.open(7).size = 5
  User.open(2).rows = [Row { name: \"second\" }]
}
fn number() -> int { weekly }
fn three() { weekly = 3 }
";

const RENAMED: &str = "\
type Row { name: text }
saved per_week = 0 was weekly
saved all: [Row] = [] was names
scope Account(key id: int) was User {
  saved lines: [Row] = [] was rows
}
scope Term(key at: int) in Account was Part { saved width = 9 was size }
fn number() -> int { per_week }
fn four() { per_week = 4 }
fn shown() -> text { all.map(it => it.name).join(\",\") }
fn add() { all.push(Row { name: \"c\" }) }
fn first() -> text { Account.open(1).lines.map(it => it.name).join(\",\") }
fn second() -> text { Account.open(2).lines.map(it => it.name).join(\",\") }
fn width() -> int {
  let account = Account.open(1)
  return Term.open(7).width
}
fn forget() { Account.forget(1) }
";

/// Every kind of name, over a start and while the app runs. The older release finds its own values as they were.
#[test]
fn what_was_under_an_old_name_goes_on_under_the_new_one() {
    let old = FIRST;
    for running in [false, true] {
        let disk = Disk::new();
        let mut app = App::start(old, &disk);
        app.does("set");
        if running {
            app.update(RENAMED);
        } else {
            app.stop();
            app = App::start(RENAMED, &disk);
        }
        assert_eq!(app.does("number"), "2");
        assert_eq!(app.does("shown"), "\"a,b\"");
        assert_eq!(app.does("first"), "\"mine\"");
        assert_eq!(app.does("width"), "5");
        app.does("add");
        app.does("four");
        app.stop();
        // Without the `was`, only what was open has moved.
        let without = RENAMED.replace(" was weekly", "").replace(" was names", "");
        let without = without.replace(" was User", "").replace(" was rows", "");
        let without = without.replace(" was Part", "").replace(" was size", "");
        let later = disk.copy();
        let mut app = App::start(&without, &later);
        assert_eq!(app.does("number"), "4");
        assert_eq!(app.does("shown"), "\"a,b,c\"");
        assert_eq!(app.does("first"), "\"mine\"");
        assert_eq!(app.does("width"), "5");
        assert_eq!(app.does("second"), "\"\"");
        app.stop();

        // The release before comes back, and then the new one again. What it has under its own name wins.
        let mut app = App::start(old, &disk);
        assert_eq!(app.does("number"), "2");
        app.does("three");
        app.stop();
        let mut app = App::start(RENAMED, &disk);
        assert_eq!(app.does("number"), "4");
        // Opened for the first time long after.
        assert_eq!(app.does("second"), "\"second\"");
        app.does("first");
        app.does("forget");
        assert_eq!(app.does("first"), "\"\"");
        assert_eq!(app.does("width"), "9");
        app.stop();
        assert!(!disk.has("mine") && disk.has("second"));
    }
}

/// Nothing is written for a value that nobody set, and one of another type stays where it is.
#[test]
fn an_old_name_with_nothing_that_fits_changes_nothing() {
    let disk = Disk::new();
    App::start(
        "saved weekly = 1\nfn it() -> int { weekly }\nfn set() { weekly = 2 }\n",
        &disk,
    )
    .stop();
    let mut app = App::start(
        "saved per_week = 5 was weekly\nfn it() -> int { per_week }\n",
        &disk,
    );
    assert_eq!(app.does("it"), "5");
    app.stop();
    let mut app = App::start(
        "saved per_week = 6 was weekly\nfn it() -> int { per_week }\n",
        &disk,
    );
    assert_eq!(app.does("it"), "6");
    app.stop();
    let old = "saved weekly = 1\nfn it() -> int { weekly }\nfn set() { weekly = 2 }\n";
    let mut app = App::start(old, &disk);
    app.does("set");
    app.stop();
    let app = App::start(
        "saved per_week = true was weekly\nfn it() -> bool { per_week }\n",
        &disk,
    );
    assert_eq!(app.lost, ["main.per_week"]);
    app.stop();
    let mut app = App::start(old, &disk);
    assert_eq!(app.does("it"), "2");
}

/// From a phone with the first name, and from one with the second.
#[test]
fn a_name_can_change_twice() {
    let text = |name: &str, was: &str| {
        format!("saved {name} = 0{was}\nfn it() -> int {{ {name} }}\nfn add() {{ {name} += 1 }}\n")
    };
    let (a, b, c) = (text("a", ""), text("b", " was a"), text("c", " was b, a"));
    for between in [false, true] {
        let disk = Disk::new();
        let mut app = App::start(&a, &disk);
        app.does("add");
        app.stop();
        if between {
            let mut app = App::start(&b, &disk);
            app.does("add");
            app.stop();
        }
        let mut app = App::start(&c, &disk);
        assert_eq!(app.does("it"), if between { "2" } else { "1" });
        app.stop();
    }
    // One that is worked out from a value with a new name.
    let disk = Disk::new();
    let mut app = App::start(&a, &disk);
    app.does("add");
    app.stop();
    App::start(
        "saved b = 0 was a\nsaved is_some = b > 0\nfn it() -> bool { is_some }\n",
        &disk,
    )
    .stop();
    let mut app = App::start(
        "saved is_some = false\nfn it() -> bool { is_some }\n",
        &disk,
    );
    assert_eq!(app.does("it"), "true");
}

/// It's sealed under the new name, and what wasn't private under the old one is sealed there too.
#[test]
fn a_private_value_with_a_new_name_stays_sealed() {
    for before in ["private text", "text"] {
        let disk = Disk::new();
        let old = format!("saved token: {before} = \"\"\nfn set() {{ token = \"abc-secret\" }}\n");
        let mut app = App::start(&old, &disk);
        app.does("set");
        app.stop();
        assert_eq!(disk.has("abc-secret"), before == "text");
        let new = "saved pass: private text = \"\" was token\nfn is_it() -> bool { if pass == \"abc-secret\" { true } else { false } }\n";
        let mut app = App::start(new, &disk);
        assert_eq!(app.does("is_it"), "true");
        app.stop();
        assert!(!disk.has("abc-secret"));
        let last = new.replace(" was token", "");
        let mut app = App::start(&last, &disk);
        assert_eq!(app.does("is_it"), "true");
    }
}

/// The same setting in three releases, each with another type.
const SHAPES: [&str; 3] = [
    "\
saved dark = false
fn set() { dark = true }
fn it() -> text { \"{dark}\" }
",
    "\
enum Theme { Light, Dark, Black }
saved theme: Theme = .Light was dark: bool => if dark { .Dark } else { .Light }
fn set() { theme = .Black }
fn it() -> Theme { theme }
",
    "\
enum Theme { Light, Dark, Black }
type Look { theme: Theme, size: int }
saved look = Look { theme: .Light, size: 1 }
    was theme: Theme => Look { theme: theme, size: 2 }, dark: bool => { let size = 3  return Look { theme: from(dark), size: size } }
fn from(dark: bool) -> Theme { if dark { .Dark } else { .Light } }
fn set() { look.size = 9 }
fn it() -> text { \"{match look.theme { .Light => \"light\", .Dark => \"dark\", .Black => \"black\" }} {look.size}\" }
",
];

/// From each release to each later one, over a start and while the app runs. Every older one finds its own value after that.
#[test]
fn a_value_gets_another_type_from_the_old_one() {
    let first = ["\"false\"", ".Light", "\"light 1\""];
    let set = ["\"true\"", ".Black", "\"black 9\""];
    for running in [false, true] {
        for (from, to, made) in [(0, 1, ".Dark"), (0, 2, "\"dark 3\""), (1, 2, "\"black 2\"")] {
            let disk = Disk::new();
            let mut app = App::start(SHAPES[from], &disk);
            assert_eq!(app.does("it"), first[from]);
            app.does("set");
            if running {
                app.update(SHAPES[to]);
            } else {
                app.stop();
                app = App::start(SHAPES[to], &disk);
            }
            assert_eq!(app.does("it"), made);
            app.stop();
            // It's made once, and stays without the `was`.
            let later = disk.copy();
            let without: String = SHAPES[to]
                .lines()
                .map(|line| {
                    let line = line.split(" was ").next().unwrap();
                    format!("{line}\n")
                })
                .collect();
            let mut app = App::start(&without, &later);
            assert_eq!(app.does("it"), made);
            app.stop();

            let mut app = App::start(SHAPES[from], &disk);
            assert_eq!(app.does("it"), set[from], "it finds its own value");
            app.stop();
            let mut app = App::start(SHAPES[to], &disk);
            app.does("set");
            app.stop();
            let mut app = App::start(SHAPES[from], &disk);
            app.does("set");
            assert_eq!(app.does("it"), set[from]);
            app.stop();
            let mut app = App::start(SHAPES[to], &disk);
            let own = app.does("it");
            assert!(
                own == ".Black" || own.ends_with("9\""),
                "each has its own: {own}"
            );
            app.stop();
        }
    }
    // Nobody ever set it, so nothing is made.
    let disk = Disk::new();
    App::start(SHAPES[0], &disk).stop();
    let mut app = App::start(SHAPES[2], &disk);
    assert_eq!(app.does("it"), first[2]);
}

/// The same trips in two releases, and only the second one has a rule. What was saved before stays as it is.
#[test]
fn what_breaks_a_new_rule_stays() {
    let before = "\
type Trip { leave: int, back: int }
saved trip = Trip { leave: 1, back: 2 }
saved trips: [Trip] = []
fn set() {
  trip = Trip { leave: 5, back: 3 }
  trips = [trip, Trip { leave: 1, back: 8 }]
}
fn it() -> text { \"{trip.leave} {trips.map(it => \"{it.back}\").join(\" \")}\" }
";
    let after = "\
type Trip { leave: int, back: int, rule back > leave, \"Come back after you leave\" }
let FIRST = Trip { leave: 1, back: 2 }
saved trip = FIRST
saved trips: [Trip] = []
fn set() { trip = FIRST }
fn it() -> text { \"{trip.leave} {trips.map(it => \"{it.back}\").join(\" \")}\" }
fn moved(by: int) -> text {
  let other = Trip { ..trip, back: trip.back + by } else err { return err.message }
  trip = other
  return \"{trip.back}\"
}
fn too_little() -> text { moved(1) }
fn enough() -> text { moved(9) }
";
    for running in [false, true] {
        let disk = Disk::new();
        let mut app = App::start(before, &disk);
        app.does("set");
        if running {
            app.update(after);
        } else {
            app.stop();
            app = App::start(after, &disk);
        }
        assert_eq!(app.does("it"), "\"5 3 8\"");
        assert_eq!(app.does("too_little"), "\"Come back after you leave\"");
        assert_eq!(app.does("enough"), "\"12\"");
        app.stop();
        let mut app = App::start(after, &disk);
        assert_eq!(app.does("it"), "\"5 3 8\"");
        assert_eq!(app.does("too_little"), "\"13\"");
    }
}

const PEOPLE: &str = "\
type Person { name: text, next: Person? = nil, tags: [text] = [] }
saved people: [Person] = []
scope Account(key id: int) {
  saved pass: private text = \"\"
  saved sizes: [int] = []
}
fn set() {
  let a = Person { name: \"Ada L\", tags: [\"x\", \"y\"] }
  let b = Person { name: \"Bob M\", next: a }
  a.next = b
  people = [a, b, a]
  let account = Account.open(1)
  account.pass = \"abc-secret\"
  account.sizes = [1, 2, 3]
  Account.open(2).sizes = [4]
}
fn it() -> text { people.map(it => it.name).join(\",\") }
fn first() -> int { Account.open(1).sizes.len }
";

/// The good name goes to the new type, and the old one stands next to it under another name.
const PERSONS: &str = "\
type OldPerson { name: text, next: OldPerson? = nil, tags: [text] = [], more: int = 4 }
type Person { first: text, last: text, old: OldPerson }
type Login { pass: private text, more: int }
let SPACE = \" \"
saved persons: [Person] = [] was people: [OldPerson] => people.map(it => to_person(it))
scope User(key id: int) was Account {
  saved login: Login? = nil was pass: private text => Login { pass: pass, more: 1 }
  saved(in: .cache) total = 0.5 was sizes: [int] => { var all = 0  for n in sizes { all += n }  return all * 1.0 }
}
fn to_person(old: OldPerson) -> Person {
  let parts = old.name.split(SPACE)
  return Person { first: parts[0], last: parts[1], old: old }
}
fn it() -> text { persons.map(it => \"{it.last} {it.first} {it.old.more} {it.old.tags.len}\").join(\",\") }
fn same() -> bool {
  let a = persons[0].old
  let b = persons[1].old
  return a == persons[2].old && a.next == b && b.next == a && persons[0] != persons[2]
}
fn first() -> num { User.open(1).total }
fn second() -> num { User.open(2).total }
fn is_it() -> bool {
  if let login = User.open(1).login { if login.pass == \"abc-secret\" { return login.more == 1 } }
  return false
}
";

/// Records that several lead to, a type with a new name, scopes with one too, a private value and another place.
#[test]
fn everything_can_go_through_a_function_to_another_type() {
    let disk = Disk::new();
    let mut app = App::start(PEOPLE, &disk);
    app.does("set");
    app.stop();
    let mut app = App::start(PERSONS, &disk);
    let people = "\"L Ada 4 2,M Bob 4 0,L Ada 4 2\"";
    assert_eq!(app.does("it"), people);
    assert_eq!(app.does("same"), "true");
    assert_eq!(app.does("first"), "6");
    assert_eq!(app.does("is_it"), "true");
    assert!(app.lost.is_empty() && app.bugs.is_empty());
    app.stop();
    assert!(!disk.has("abc-secret"));
    let mut app = App::start(PERSONS, &disk);
    assert_eq!(app.does("it"), people);
    assert_eq!(app.does("same"), "true");
    // Opened for the first time long after.
    assert_eq!(app.does("second"), "4");
    app.stop();
    let mut app = App::start(PEOPLE, &disk);
    assert_eq!(app.does("it"), "\"Ada L,Bob M,Ada L\"");
    assert_eq!(app.does("first"), "3");
}

/// The app starts, nothing that was there is lost, and the next start or the next release tries again.
#[test]
fn a_bug_in_what_makes_the_new_value_loses_nothing() {
    let old = "saved count = 0\nfn set() { count = 7 }\nfn it() -> int { count }\n";
    let rest = "saved other = 1 was count\nfn it() -> text { share }\nfn others() -> int { other }\nfn set() { share = \"set\" }\n";
    let with = |turn: &str| {
        format!(
            "saved share = \"none\" was count: int => {turn}\n{}",
            rest.replace(" was count", "")
        )
    };
    let bad = [
        with("\"{div(1, count - 7)}\""),
        with("\"{[1, 2][count]}\""),
        with("\"{for_ever(count)}\"") + "fn for_ever(n: int) -> int { for_ever(n + 1) }\n",
        with("{ var n = count  while n > 0 { n = 8 - n }  return \"{n}\" }"),
    ];
    for bad in &bad {
        let disk = Disk::new();
        let mut app = App::start(old, &disk);
        app.does("set");
        app.stop();
        for _ in 0..2 {
            let mut app = App::start(bad, &disk);
            assert_eq!(app.bugs, ["main.share"], "{bad}");
            assert!(app.live.vm.failure().is_some(), "it says where");
            assert_eq!(app.does("it"), "\"none\"");
            assert_eq!(app.does("others"), "1");
            app.stop();
        }
        let back = disk.copy();
        let mut app = App::start(old, &back);
        assert_eq!(app.does("it"), "7");
        app.stop();
        let good = with("\"{count}\"");
        let mended = disk.copy();
        let mut app = App::start(&good, &mended);
        assert_eq!(app.does("it"), "\"7\"");
        app.stop();
        // What the user sets meanwhile counts.
        let mut app = App::start(bad, &disk);
        app.does("set");
        app.stop();
        for text in [bad, &good] {
            let mut app = App::start(text, &disk);
            assert!(app.bugs.is_empty());
            assert_eq!(app.does("it"), "\"set\"");
            app.stop();
        }
    }
}

/// `drip release` refuses such a source. If one comes anyway, the old value stays, and the function never sees it.
#[test]
fn an_old_value_of_another_type_than_the_source_says_is_not_read() {
    let disk = Disk::new();
    let mut app = App::start(PEOPLE, &disk);
    app.does("set");
    app.stop();
    for (from, to) in [
        ("name: text, next", "name: int, next"),
        ("more: int = 4", "more: int"),
        ("tags: [text] = []", "tags: [Person] = []"),
    ] {
        let new = "type OldPerson { name: text, next: OldPerson? = nil, tags: [text] = [], more: int = 4 }
type Person { n: int }
saved count = 5 was people: [OldPerson] => people.len
fn it() -> int { count }\n";
        let mut app = App::start(new, &disk.copy());
        assert_eq!(app.does("it"), "3");
        assert!(new.contains(from));
        let mut app = App::start(&new.replace(from, to), &disk);
        assert_eq!(app.lost, ["main.count"], "{to}");
        assert_eq!(app.does("it"), "5");
        app.stop();
    }
    let mut app = App::start(PEOPLE, &disk);
    assert_eq!(app.does("it"), "\"Ada L,Bob M,Ada L\"");
}

/// Such a release doesn't build: see `docs/release.md`. If one comes anyway, the value starts anew, and nothing else does.
#[test]
fn another_type_is_never_read() {
    let changes = [
        ("Bad(why: text) }", "Bad(why: text), Odd }", "mood"),
        ("Bad(why: text) }", "Bad(why: Note) }", "mood"),
        ("size = 1", "size = 1.0", "size"),
        ("Note = new text", "Note = new int", "items note"),
        ("name: text, gone", "name: text, more: int, gone", "items"),
        ("id: int, ", "id: duration, ", "items"),
        ("type Item {", "type Thing {", "items"),
    ];
    let disk = Disk::new();
    let mut app = App::start(OLD, &disk);
    app.does("set");
    app.stop();
    for (from, to, lost) in changes {
        assert!(OLD.contains(from), "{from}");
        let mut new = OLD.replace(from, to);
        // Only the types count here.
        let set = new.find("fn set()").unwrap()..new.find("fn shown()").unwrap();
        new.replace_range(set, "");
        if to.contains("Thing") {
            new = new.replace("Item", "Thing");
        }
        if to.contains("new int") {
            new = new.replace("Note(\"\")", "Note(0)");
        }
        if to.contains("why: Note") {
            new = new.replace("=> why }", "=> \"?\" }");
        }
        if to.contains("Odd") {
            new = new.replace("=> why }", "=> why, .Odd => \"\" }");
        }
        let app = App::start(&new, &disk);
        let lost: Vec<String> = lost.split(' ').map(|it| format!("main.{it}")).collect();
        let mut found = app.lost.clone();
        found.sort();
        assert_eq!(found, lost, "{to}");
        app.stop();
    }
    let mut app = App::start(OLD, &disk);
    assert_eq!(app.does("shown"), OLD_ITEMS);
    assert_eq!(app.does("others"), "\"5 rain\"");
    assert_eq!(app.does("the_note"), "Note(\"n\")");
}

#[test]
fn what_is_private_is_sealed() {
    let text = "\
type Login { name: text, password: private text }
saved login: Login? = nil
saved plain = \"\"
fn set() {
  login = Login { name: \"the-name\", password: \"the-password\" }
  plain = \"in-sight\"
}
fn name() -> text { if let it = login { it.name } else { \"nobody\" } }
fn plain_text() -> text { plain }
";
    let open = text.replace("private text", "text");
    let disk = Disk::new();
    let mut app = App::start(&open, &disk);
    app.does("set");
    app.stop();
    assert!(disk.has("the-name") && disk.has("the-password"));
    // From the first start of a release where it's private.
    let mut app = App::start(text, &disk);
    assert_eq!(app.does("name"), "\"the-name\"");
    app.stop();
    assert!(!disk.has("the-name") && !disk.has("the-password") && disk.has("in-sight"));
    // The files on another phone.
    let mut app = App::on(text, &disk.0, 2);
    assert_eq!(app.does("name"), "\"nobody\"");
    assert_eq!(app.does("plain_text"), "\"in-sight\"");
}

/// Each start of a release where something became private seals it in the end, whatever else happens.
#[test]
fn what_became_private_never_stays_readable() {
    let old = "\
saved other = \"\"
saved token = \"\"
scope User(key id: text) { saved pin = \"\" }
fn set() {
  token = \"the-token\"
  User.open(\"a\").pin = \"the-pin\"
  User.open(\"b\").pin = \"another-pin\"
  User.close()
}
fn all() -> text { \"{token} {User.open(\"a\").pin} {User.open(\"b\").pin}\" }
";
    let text = "\
saved other = \"\"
saved pass: private text = \"\" was token
scope Account(key id: text) was User { saved code: private text = \"\" was pin }
fn both() {
  Account.open(\"a\")
  for n in 0..14 { other = \"{other}{other}more\" }
}
fn is_code() -> private bool { Account.open(\"a\").code == \"the-pin\" }
fn is_pass() -> private bool { pass == \"the-token\" }
";
    let plain = |disk: &Disk| ["the-token", "the-pin", "another-pin"].map(|it| disk.has(it));
    let start = || {
        let disk = Disk::new();
        let mut app = App::start(old, &disk);
        app.does("set");
        app.stop();
        assert_eq!(plain(&disk), [true; 3]);
        disk
    };
    // The event that opens the account also sets something for which there is no room.
    let disk = start();
    let mut app = App::start(text, &disk);
    app.live.saved().unwrap().set_most(20_000);
    let run = app
        .built
        .borrow()
        .runs
        .iter()
        .position(|run| app.app.decls[run.decl].name == "both");
    let name = app.built.borrow().runs[run.unwrap()].start.clone();
    let name = app.live.vm.name(&name);
    let mut said = Said::default();
    app.live.event(&mut said, APP, name, vec![]);
    assert!(
        said.0.iter().any(|out| matches!(out, Out::NotSaved(_))),
        "{:?}",
        said.0
    );
    app.stop();
    assert_eq!(plain(&disk), [false, false, true]);

    // An account that nobody opens
    let disk = start();
    let mut app = App::start(text, &disk);
    while app.live.clean(1000) {}
    app.stop();
    assert_eq!(plain(&disk), [false; 3]);
    // The old release can still read all of it.
    let mut app = App::start(old, &disk);
    assert_eq!(app.does("all"), "\"the-token the-pin another-pin\"");
    app.stop();

    // A name from before that something has taken the place of in between
    let disk = start();
    let between = "saved pass = \"\" was token\nfn is_pass() -> bool { pass == \"the-token\" }\n";
    let mut app = App::start(between, &disk);
    assert_eq!(app.does("is_pass"), "true");
    app.stop();
    let mut app = App::start(text, &disk);
    while app.live.clean(1000) {}
    app.stop();
    assert_eq!(plain(&disk), [false; 3]);
}

/// The phone's secure store during a bad moment. It seals again soon, but it opens nothing in this start.
struct Shut(ToyVault);

impl Vault for Shut {
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>> {
        self.0.seal(value)
    }

    fn open(&mut self, _: &[u8]) -> Opened {
        Opened::NotNow
    }
}

#[test]
fn a_bad_moment_of_the_secure_store_signs_nobody_out() {
    let text = "\
type Mark { subject: text }
type Login { name: text, password: private text, marks: [Mark] }
saved login: Login? = nil
saved plain = \"\"
scope Account(key number: text) { saved pin: private text = \"\" }
fn marks(count: int) -> [Mark] {
  var all: [Mark] = []
  for n in 0..count { all.push(Mark { subject: \"mark {n}\" }) }
  return all
}
fn set() {
  login = Login { name: \"ada\", password: \"one\", marks: marks(5) }
  Account.open(\"a\").pin = \"1234\"
  Account.open(\"b\").pin = \"5678\"
}
fn set_another() { login = Login { name: \"alan\", password: \"two\", marks: marks(2) } }
fn set_plain() { plain = \"in-sight\" }
fn forget_a() { Account.forget(\"a\") }
fn name() -> text { if let it = login { \"{it.name} {it.marks.len}\" } else { \"nobody\" } }
";
    let disk = Disk::new();
    let shut = || App::with(text, &disk.0, Shut(ToyVault::new(1)));
    let open = || App::on(text, &disk.0, 1);
    let entries = |app: &mut App| app.live.saved().unwrap().under(b"").count();
    let mut app = open();
    app.does("set");
    // The login, five marks and their order, and two pins.
    assert_eq!(entries(&mut app), 9);
    app.stop();

    // The app starts signed out. What it does then leaves the login alone.
    let mut app = shut();
    assert_eq!(app.does("name"), "\"nobody\"");
    app.does("set_plain");
    app.stop();
    let mut app = open();
    assert_eq!(app.does("name"), "\"ada 5\"");
    assert_eq!(entries(&mut app), 10);
    app.stop();

    // Signing in and forgetting count also then, and nothing old is left over.
    let mut app = shut();
    app.does("set_another");
    app.does("forget_a");
    assert_eq!(app.does("name"), "\"alan 2\"");
    app.stop();
    let mut app = open();
    assert_eq!(app.does("name"), "\"alan 2\"");
    assert_eq!(entries(&mut app), 6);
    app.stop();
}

#[test]
fn forgetting_an_account() {
    let text = "\
saved count = 0
scope Account(key number: text) { saved pins: [text] = [] }
scope Term(key id: int) in Account { saved mark = 0 }
fn fill(number: text) {
  let account = Account.open(number)
  account.pins = [\"pin of {number}\"]
  let term = Term.open(3)
  term.mark = 9
  count += 1
}
fn set() {
  fill(\"a\")
  fill(\"b\")
}
fn forget_a() { Account.forget(\"a\") }
fn forget_b() { Account.forget(\"b\") }
fn forget_term() {
  Account.open(\"b\")
  Term.forget(3)
}
fn is_open() -> bool { Account.current != nil }
fn of(number: text) -> text {
  let account = Account.open(number)
  let term = Term.open(3)
  return \"{account.pins.join(\",\")} {term.mark}\"
}
fn a() -> text { of(\"a\") }
fn b() -> text { of(\"b\") }
fn counted() -> int { count }
";
    let disk = Disk::new();
    let mut app = App::start(text, &disk);
    app.does("set");
    assert_eq!(app.does("a"), "\"pin of a 9\"");
    assert_eq!(app.does("b"), "\"pin of b 9\"");
    // `b` is open now, and `a` isn't.
    app.does("forget_a");
    assert_eq!(app.does("is_open"), "true");
    app.stop();
    assert!(!disk.has("pin of a") && disk.has("pin of b"));
    let mut app = App::start(text, &disk);
    assert_eq!(app.does("a"), "\" 0\"");
    app.does("forget_term");
    assert_eq!(app.does("b"), "\"pin of b 0\"");
    app.does("forget_b");
    assert_eq!(app.does("is_open"), "false");
    app.stop();
    assert!(!disk.has("pin of b"));
    let mut app = App::start(text, &disk);
    assert_eq!(app.does("b"), "\" 0\"");
    assert_eq!(app.does("counted"), "2");
}

/// Random types that change from one release to the next. What the new one shows has to be the same as the value written out for its
/// types, with what is gone left out, and the defaults where nothing is written.
mod random {
    use super::{App, Disk, ToyVault, built, checked};
    use std::cell::Cell;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, count: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % count as u64) as usize
        }
    }

    #[derive(Clone, PartialEq, Debug)]
    enum Ty {
        /// By its place in `PLAIN`
        Plain(usize),
        List(Box<Ty>),
        Map(Box<Ty>),
        Maybe(Box<Ty>),
        /// `Box<T>`, which has one record of the module for several of these
        Boxed(Box<Ty>),
        Record(usize),
        Enum(usize),
    }

    /// Each with the values that it can have. Some differ only by name.
    const PLAIN: [(&str, [&str; 3]); 7] = [
        ("int", ["0", "-7", "9000000000"]),
        ("num", ["0.0", "1.5", "-2.25"]),
        ("bool", ["false", "true", "false"]),
        ("text", ["\"\"", "\"a b\"", "\"ä\""]),
        ("duration", ["0s", "3m", "1ms"]),
        ("Id", ["Id(\"\")", "Id(\"x\")", "Id(\"yy\")"]),
        ("Number", ["Number(1)", "Number(-1)", "Number(0)"]),
    ];

    enum Val {
        Plain(usize),
        List(Vec<Val>),
        Maybe(Option<Box<Val>>),
        Boxed(Box<Val>),
        /// The name of each field
        Record(Vec<(String, Val)>),
        Enum(usize, Vec<Val>),
    }

    #[derive(Clone)]
    struct Field {
        name: String,
        ty: Ty,
        /// How it's written
        default: Option<String>,
    }

    #[derive(Clone)]
    struct Program {
        records: Vec<Vec<Field>>,
        enums: Vec<Vec<(String, Vec<Ty>)>>,
        root: Ty,
        /// Of `Box`
        more: bool,
        fields: usize,
    }

    /// `known` is how many records and enums there are so far. The last of them can be inside themselves, in a list.
    fn any_type(rng: &mut Rng, known: (usize, usize), deep: usize, plain: bool) -> Ty {
        let inner = |rng: &mut Rng, plain| any_type(rng, known, deep + 1, plain).into();
        loop {
            return match rng.below(if deep > 2 { 9 } else { 13 }) {
                0..=6 => Ty::Plain(rng.below(PLAIN.len())),
                7 if known.0 > 0 => Ty::Record(rng.below(known.0)),
                8 if known.1 > 0 => Ty::Enum(rng.below(known.1)),
                9 => Ty::List(inner(rng, false)),
                10 => Ty::Map(inner(rng, false)),
                // A list can't have a `T?`.
                11 if plain => Ty::Maybe(inner(rng, false)),
                12 => Ty::Boxed(inner(rng, false)),
                _ => continue,
            };
        }
    }

    impl Program {
        fn random(rng: &mut Rng) -> Self {
            let mut new = Program {
                records: vec![],
                enums: vec![],
                root: Ty::Plain(0),
                more: false,
                fields: 0,
            };
            for at in 0..3 {
                let cases = (0..1 + rng.below(3)).map(|case| {
                    let count = if case == 0 { 0 } else { rng.below(4) };
                    let mut values: Vec<Ty> = (0..count)
                        .map(|_| any_type(rng, (at, at), 1, true))
                        .collect();
                    if case == 2 && rng.below(3) == 0 {
                        values.push(Ty::List(Ty::Enum(at).into()));
                    }
                    (format!("C{case}"), values)
                });
                let cases = cases.collect();
                new.enums.push(cases);
                new.records.push(vec![]);
                for _ in 0..1 + rng.below(4) {
                    new.add_field(at, rng);
                }
                if rng.below(3) == 0 {
                    new.records[at].push(Field {
                        name: "own".into(),
                        ty: Ty::List(Ty::Record(at).into()),
                        default: None,
                    });
                }
            }
            // Mostly one that the others are in.
            let last = [Ty::Record(2), Ty::Enum(2)][rng.below(2)].clone();
            new.root = match rng.below(5) {
                0 => any_type(rng, (3, 3), 0, true),
                1 => Ty::Maybe(last.into()),
                2 => Ty::Map(last.into()),
                3 => Ty::Boxed(last.into()),
                _ => Ty::List(last.into()),
            };
            new
        }

        fn add_field(&mut self, record: usize, rng: &mut Rng) {
            let ty = any_type(rng, (record, record + 1), 0, true);
            let default = (rng.below(3) > 0).then(|| {
                let value = self.value(&ty, rng, 1);
                self.write(&value, &ty, self)
            });
            self.fields += 1;
            let name = format!("f{}", self.fields);
            let at = rng.below(self.records[record].len() + 1);
            self.records[record].insert(at, Field { name, ty, default });
        }

        /// Another release.
        fn changed(&self, rng: &mut Rng) -> Self {
            let mut new = self.clone();
            for _ in 0..rng.below(4) {
                let at = rng.below(3);
                let fields = new.records[at].len();
                match rng.below(12) {
                    0..=2 => new.add_field(at, rng),
                    4 | 5 if fields > 1 => {
                        new.records[at].remove(rng.below(fields));
                    }
                    6 | 7 => new.records[at].reverse(),
                    8 => new.more = true,
                    3 | 9 => {
                        let field = &mut new.records[at][rng.below(fields)];
                        *field = Field {
                            ty: any_type(rng, (at, at), 1, true),
                            default: None,
                            ..field.clone()
                        };
                    }
                    10 => {
                        let name = format!("C{}", new.enums[at].len());
                        new.enums[at].push((name, vec![]));
                    }
                    11 => new.enums[at][0].0 = "Other".into(),
                    _ => {}
                }
            }
            // What a default is made of may be another type now.
            for at in 0..3 {
                for field in 0..new.records[at].len() {
                    let Field { ty, default, .. } = new.records[at][field].clone();
                    if default.is_some() {
                        let value = new.value(&ty, rng, 1);
                        new.records[at][field].default = Some(new.write(&value, &ty, &new));
                    }
                }
            }
            new
        }

        fn value(&self, ty: &Ty, rng: &mut Rng, deep: usize) -> Val {
            let count = if deep > 4 { 0 } else { rng.below(4) };
            match ty {
                Ty::Plain(_) => Val::Plain(rng.below(3)),
                Ty::List(of) | Ty::Map(of) => {
                    Val::List((0..count).map(|_| self.value(of, rng, deep + 1)).collect())
                }
                Ty::Maybe(of) => {
                    let there = rng.below(3) > 0;
                    Val::Maybe(there.then(|| self.value(of, rng, deep + 1).into()))
                }
                Ty::Boxed(of) => Val::Boxed(self.value(of, rng, deep + 1).into()),
                Ty::Record(at) => {
                    let fields = self.records[*at].iter();
                    let all = fields.map(|it| (it.name.clone(), self.value(&it.ty, rng, deep + 1)));
                    Val::Record(all.collect())
                }
                Ty::Enum(at) => {
                    let case = rng.below(self.enums[*at].len());
                    let values = self.enums[*at][case].1.iter();
                    let values = values.map(|ty| self.value(ty, rng, deep + 1)).collect();
                    Val::Enum(case, values)
                }
            }
        }

        /// A value of this program as `new` writes it.
        fn write(&self, value: &Val, ty: &Ty, new: &Program) -> String {
            match (value, ty) {
                (Val::Plain(at), Ty::Plain(ty)) => PLAIN[*ty].1[*at].into(),
                (Val::List(items), Ty::List(of)) => {
                    let items = items.iter().map(|it| self.write(it, of, new));
                    format!("[{}]", items.collect::<Vec<_>>().join(", "))
                }
                (Val::List(items), Ty::Map(_)) if items.is_empty() => "[:]".into(),
                (Val::List(items), Ty::Map(of)) => {
                    let items = items.iter().enumerate();
                    let items =
                        items.map(|(at, it)| format!("\"k{at}\": {}", self.write(it, of, new)));
                    format!("[{}]", items.collect::<Vec<_>>().join(", "))
                }
                (Val::Maybe(None), _) => "nil".into(),
                (Val::Maybe(Some(it)), Ty::Maybe(of)) => self.write(it, of, new),
                (Val::Boxed(it), Ty::Boxed(of)) => {
                    format!("Box {{ it: {} }}", self.write(it, of, new))
                }
                (Val::Record(values), Ty::Record(at)) => {
                    let there = |name: &String| new.records[*at].iter().any(|it| it.name == *name);
                    let fields = values.iter().zip(&self.records[*at]);
                    let fields = fields.filter(|((name, _), _)| there(name));
                    let fields = fields.map(|((name, it), old)| {
                        format!("{name}: {}", self.write(it, &old.ty, new))
                    });
                    format!("R{at} {{ {} }}", fields.collect::<Vec<_>>().join(", "))
                }
                (Val::Enum(case, values), Ty::Enum(at)) => {
                    let (name, types) = &self.enums[*at][*case];
                    let values = values.iter().zip(types);
                    let values: Vec<_> = values.map(|(it, ty)| self.write(it, ty, new)).collect();
                    match values.is_empty() {
                        true => format!("E{at}.{name}"),
                        false => format!("E{at}.{name}({})", values.join(", ")),
                    }
                }
                _ => unreachable!("a value of another type"),
            }
        }

        fn show(&self, ty: &Ty) -> String {
            match ty {
                Ty::Plain(at) => PLAIN[*at].0.into(),
                Ty::List(of) => format!("[{}]", self.show(of)),
                Ty::Map(of) => format!("[text: {}]", self.show(of)),
                Ty::Maybe(of) => format!("{}?", self.show(of)),
                Ty::Boxed(of) => format!("Box<{}>", self.show(of)),
                Ty::Record(at) => format!("R{at}"),
                Ty::Enum(at) => format!("E{at}"),
            }
        }

        /// `wants` is a value for `want` to give.
        fn text(&self, first: &str, wants: &str) -> String {
            let more = if self.more { ", more: [T] = []" } else { "" };
            let mut text = format!(
                "type Id = new text\ntype Number = new int\ntype Box<T> {{ it: T{more} }}\n"
            );
            for (at, cases) in self.enums.iter().enumerate() {
                let cases = cases.iter().map(|(name, values)| {
                    let values: Vec<_> = values
                        .iter()
                        .enumerate()
                        .map(|(at, ty)| format!("v{at}: {}", self.show(ty)))
                        .collect();
                    match values.is_empty() {
                        true => name.clone(),
                        false => format!("{name}({})", values.join(", ")),
                    }
                });
                text += &format!(
                    "enum E{at} {{ {} }}\n",
                    cases.collect::<Vec<_>>().join(", ")
                );
            }
            for (at, fields) in self.records.iter().enumerate() {
                let fields = fields.iter().map(|it| {
                    let default = it.default.iter().map(|it| format!(" = {it}"));
                    format!(
                        "{}: {}{}",
                        it.name,
                        self.show(&it.ty),
                        default.collect::<String>()
                    )
                });
                text += &format!(
                    "type R{at} {{ {} }}\n",
                    fields.collect::<Vec<_>>().join(", ")
                );
            }
            let ty = self.show(&self.root);
            text + &format!(
                "saved kept: {ty} = {first}\nfn want() -> {ty} {{\n  let it: {ty} = {wants}\n  return it\n}}\n\
                 fn set() {{ kept = {wants} }}\nfn shown() -> {ty} {{ kept }}\n"
            )
        }

        /// The rules of "When an update changes them" in `docs/spec.md`.
        fn fits(&self, new: &Program, old_ty: &Ty, ty: &Ty, seen: &mut Vec<Ty>) -> bool {
            match (old_ty, ty) {
                (Ty::Plain(a), Ty::Plain(b)) => a == b,
                (Ty::List(a), Ty::List(b))
                | (Ty::Map(a), Ty::Map(b))
                | (Ty::Maybe(a), Ty::Maybe(b))
                | (Ty::Boxed(a), Ty::Boxed(b)) => self.fits(new, a, b, seen),
                (Ty::Record(a), Ty::Record(b)) | (Ty::Enum(a), Ty::Enum(b)) if a != b => false,
                (Ty::Record(_), Ty::Record(_)) | (Ty::Enum(_), Ty::Enum(_))
                    if seen.contains(ty) =>
                {
                    true
                }
                (Ty::Record(at), Ty::Record(_)) => {
                    seen.push(ty.clone());
                    new.records[*at].iter().all(|field| {
                        let old = self.records[*at].iter().find(|it| it.name == field.name);
                        match old {
                            Some(old) => self.fits(new, &old.ty, &field.ty, seen),
                            None => field.default.is_some(),
                        }
                    })
                }
                (Ty::Enum(at), Ty::Enum(_)) => {
                    seen.push(ty.clone());
                    let (old, new_cases) = (&self.enums[*at], &new.enums[*at]);
                    old.len() == new_cases.len()
                        && old.iter().zip(new_cases).all(|(a, b)| {
                            a.0 == b.0
                                && a.1.len() == b.1.len()
                                && a.1
                                    .iter()
                                    .zip(&b.1)
                                    .all(|(a, b)| self.fits(new, a, b, seen))
                        })
                }
                _ => false,
            }
        }
    }

    fn with_new_name(text: &str, place: &str) -> String {
        let (before, rest) = text.split_once("saved kept:").unwrap();
        let (line, rest) = rest.split_once('\n').unwrap();
        let rest = rest.replace("{ kept }", "{ keeps }");
        let rest = rest.replace("{ kept = ", "{ keeps = ");
        format!("{before}saved{place} keeps:{line} was kept\n{rest}")
    }

    /// Whether the new types fit, and whether they differ. `cuts` counts how often a file was cut.
    fn update(seed: u64, cuts: &Cell<u32>) -> (bool, bool) {
        let mut rng = Rng((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let old = Program::random(&mut rng);
        let new = old.changed(&mut rng);
        let value = old.value(&old.root, &mut rng, 0);
        let first = old.value(&old.root, &mut rng, 3);
        let written = old.write(&value, &old.root, &old);
        let old_text = old.text(&old.write(&first, &old.root, &old), &written);
        let fits = old.fits(&new, &old.root, &new.root, &mut vec![]);
        let own = new.value(&new.root, &mut rng, 0);
        let first = new.write(&new.value(&new.root, &mut rng, 3), &new.root, &new);
        let wants = match fits {
            true => old.write(&value, &old.root, &new),
            false => first.clone(),
        };
        let new_text = new.text(&first, &wants);
        let told = format!("seed {seed}\n{old_text}\n{new_text}");

        let disk = Disk::new();
        // Hundreds of programs, so none of them stays.
        let old_app = checked(&old_text);
        let old_built = built(&old_app, &old_text);
        let start_old = || App::of(&old_app, &old_built, &old_text, &disk.0, ToyVault::new(1));
        let mut app = start_old();
        app.does("set");
        let shown = app.does("shown");
        assert_eq!(shown, app.does("want"), "{told}");
        app.stop();
        let mut app = start_old();
        assert_eq!(app.does("shown"), shown, "{told}");
        app.stop();
        // Every other one has a new name too, and then the value is there twice. Half of those have another place as well.
        let renamed = |text: String| match seed % 8 {
            1 | 5 => with_new_name(&text, ""),
            3 => with_new_name(&text, "(in: .cache)"),
            7 => with_new_name(&text, "(in: .device)"),
            _ => text,
        };
        let new_text = renamed(new_text);
        let new_app = checked(&new_text);
        let new_built = built(&new_app, &new_text);
        let start_new =
            |disk: &Disk| App::of(&new_app, &new_built, &new_text, &disk.0, ToyVault::new(1));
        let before = disk.bytes();
        let mut app = start_new(&disk);
        assert_eq!(app.lost.is_empty(), fits, "{told}");
        assert_eq!(app.does("shown"), app.does("want"), "{told}");
        app.stop();
        let after = disk.bytes();
        if after.len() > before.len() && after.starts_with(&before) {
            // The phone lost power in the middle of that. All of it goes along at the next start, or it's there already.
            let end = before.len() + rng.below(after.len() - before.len());
            let cut = disk.copy();
            std::fs::write(cut.0.join("saved"), &after[..end]).unwrap();
            let mut app = start_new(&cut);
            assert_eq!(app.lost.is_empty(), fits, "{told}");
            assert_eq!(app.does("shown"), app.does("want"), "{told}");
            app.stop();
            cuts.set(cuts.get() + 1);
        }
        // Nobody set it, so the old release finds it as it was.
        let mut app = start_old();
        assert_eq!(app.does("shown"), shown, "{told}");
        app.stop();
        let text = renamed(new.text(&first, &new.write(&own, &new.root, &new)));
        let set_app = checked(&text);
        let set_built = built(&set_app, &text);
        let start_set = || App::of(&set_app, &set_built, &text, &disk.0, ToyVault::new(1));
        let mut app = start_set();
        app.does("set");
        app.stop();
        let mut app = start_set();
        assert_eq!(app.does("shown"), app.does("want"), "{told}");
        assert!(app.lost.is_empty(), "{told}");
        (fits, old_text != new_text)
    }

    #[test]
    fn updates() {
        let part = |from: u64| {
            let (mut counts, cuts) = ([0; 3], Cell::new(0));
            for seed in (from..400).step_by(4) {
                let (fits, differ) = update(seed, &cuts);
                counts[usize::from(fits)] += u32::from(differ);
            }
            counts[2] = cuts.get();
            counts
        };
        let counts = std::thread::scope(|scope| {
            let parts = [0, 1, 2, 3].map(|from| scope.spawn(move || part(from)));
            let parts = parts.map(|part| part.join().expect("its message is above"));
            parts
                .iter()
                .fold([0; 3], |all, it| [0, 1, 2].map(|at| all[at] + it[at]))
        });
        assert!(
            counts[0] > 40 && counts[1] > 100 && counts[2] > 40,
            "{counts:?}"
        );
    }
}
