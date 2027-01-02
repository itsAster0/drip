//! Screens from the source to the renderer for tests. `docs/views.md` says what happens on the way.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::improve::{Improvement, without};
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build_to_run, check_and_make};
use drip_engine::layout::{
    Along, Changes, Color, Content, Enter, InputKind, Purpose, Shown, WINDOW, hears,
};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::values::{Reader, put_all};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use live::{MadeUp, Outcome};

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

const TEXT: &str = include_str!("screens.drip");

fn app(text: &str) -> App {
    app_with(text, None)
}

fn app_with(text: &str, plugin: Option<(&str, &str)>) -> App {
    let mut sources = vec![Source {
        name: "main",
        text,
        plugin: false,
    }];
    sources.extend(plugin.map(|(name, text)| Source {
        name,
        text,
        plugin: true,
    }));
    let checked = check_and_make(&sources, &maker::run);
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let errors = checked.errors.iter();
    let shown: String = errors.map(|it| it.show_in(&files)).collect();
    checked.app.unwrap_or_else(|| panic!("{shown}"))
}

#[test]
fn every_test_ends_as_it_says() {
    let app = app(TEXT);
    let tests: Vec<usize> = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Test(_)))
        .collect();
    let mut built = build_to_run(&app, &tests).unwrap_or_else(|errors| panic!("{errors:?}"));
    let mut wrong = String::new();
    for (at, &id) in tests.iter().enumerate() {
        let name = &app.decls[id].name;
        if let Err(errors) = &built.runs[at].func {
            wrong += &format!("{name}: {errors:?}\n");
            continue;
        }
        let start = &built.runs[at].start;
        let time = &mut MadeUp { left: 1000 };
        let end = match live::run(built.module.clone(), start, LIMITS, time) {
            Outcome::Gave(results) => match built.failed(id, &results) {
                None => "passed".into(),
                Some((place, _)) => {
                    let line = TEXT[..place.span.start].lines().count();
                    format!("line {line} is false")
                }
            },
            Outcome::Bug(failure) => match failure.bug {
                Bug::Stop(number) => built.stop(number).unwrap_or("").into(),
                bug => format!("{bug:?}"),
            },
            Outcome::Stopped => "stopped".into(),
            Outcome::TooLong(_) => "too long".into(),
            Outcome::Needs(effect) => format!("needs {effect}"),
        };
        let want = match name.as_str() {
            "what is not there can not be pressed"
            | "a checkbox that is off takes no tap"
            | "a button that is off takes no tap"
            | "a panel blocks pressing the page below" => {
                "Nothing on the screen that can be pressed shows this text"
            }
            "a bug while drawing fails the test" => "Range",
            "a field that is off takes nothing" => {
                "There is no such field on the screen to write into"
            }
            _ => "passed",
        };
        if end != want {
            wrong += &format!("{name}: {end}\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// An app that runs, with what a person sees of it.
struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
}

impl Phone {
    /// Calls `main` of this app.
    fn new(text: &str) -> Phone {
        Phone::of(app(text))
    }

    fn of(app: App) -> Phone {
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let vm = Vm::empty(LIMITS);
        let mut live = Live::new(vm, built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &Window::begins()).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        // It waits for whoever runs it to take its result.
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let window = Window::default();
        let mut phone = Phone { live, window, said };
        phone.draw();
        phone
    }

    /// Loads another version of the app, as an update does while it runs.
    fn update(&mut self, text: &str) {
        let app = app(text);
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let module = built.unwrap_or_else(|errors| panic!("{errors:?}")).module;
        self.live.load(&mut self.said, module, false);
        let later = self.said.0.iter().any(|out| matches!(out, Out::Later));
        assert!(!later, "it waits for the next start");
        self.draw();
    }

    /// Gives how many views were drawn.
    fn draw(&mut self) -> usize {
        let before = self.live.views.drawn;
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        assert!(
            !self.said.0.iter().any(bug),
            "{:?}",
            self.live.vm.failures()
        );
        self.live.views.drawn - before
    }

    /// Whether a text is there that is exactly this.
    fn has(&self, what: &str) -> bool {
        let screen = self.window.screen.to_string();
        screen.contains(&format!(" {what:?} size"))
    }

    fn press(&mut self, what: &str, by: &str) -> usize {
        let tap = self
            .window
            .press(what, by, |node| self.live.views.parent(node));
        let tap = tap.expect(what);
        self.live.deliver(&mut self.said, &tap).unwrap();
        self.draw()
    }

    /// Types into the field that is closest to `by`, which has the focus then.
    fn write(&mut self, what: &str, by: &str) {
        let parent = |node| self.live.views.parent(node);
        for event in self.window.write(what, by, parent).expect(by) {
            self.live.deliver(&mut self.said, &event).unwrap();
        }
        self.draw();
    }

    /// The same for a view that a bug can leave empty.
    fn press_with_bugs(&mut self, what: &str) {
        let tap = self.window.press(what, "", |_| None).expect(what);
        self.live.deliver(&mut self.said, &tap).unwrap();
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
    }

    /// Answers each `wait`.
    fn goes_on(&mut self) {
        let waits = |out: &Out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        };
        let calls: Vec<u64> = self.said.0.iter().filter_map(waits).collect();
        for call in calls {
            self.live.answer(&mut self.said, call, vec![]);
        }
        self.draw();
    }

    fn scroll(&mut self, to: i32) -> usize {
        let mut nodes = self.window.screen.nodes.iter_mut();
        let (&id, node) = nodes.find(|it| it.1.scroll.is_some()).unwrap();
        let (across, _, _, inside) = node.scroll.unwrap();
        let axis = usize::from(!across);
        let range = (inside[axis] - node.place[2 + axis]).max(0);
        let clamped = to.clamp(0, range);
        // The renderer has moved already when the engine hears of it.
        node.scrolled[axis] = clamped;
        let mut passed = Vec::new();
        for (which, (place, past)) in node.marks.iter_mut().enumerate() {
            let now = if *place == 0 {
                clamped > 0
            } else {
                clamped >= *place
            };
            if now != *past {
                *past = now;
                let mut ev = vec![18];
                ev.extend(id.to_le_bytes());
                ev.extend((which as u16).to_le_bytes());
                ev.push(u8::from(now));
                passed.push(ev);
            }
        }
        let mut bytes = vec![4];
        bytes.extend(id.to_le_bytes());
        bytes.extend((if across { clamped } else { 0 }).to_le_bytes());
        bytes.extend((if across { 0 } else { clamped }).to_le_bytes());
        self.live.deliver(&mut self.said, &bytes).unwrap();
        for ev in passed {
            self.live.deliver(&mut self.said, &ev).unwrap();
        }
        self.draw()
    }

    /// Simulates `ScrollPart.settle()` checking marks after layout/threshold/return changes.
    fn settle_marks(&mut self) -> usize {
        let mut passed = Vec::new();
        for (&id, node) in &mut self.window.screen.nodes {
            let Some((across, ..)) = node.scroll else {
                continue;
            };
            let pos = node.scrolled[usize::from(!across)];
            for (which, (place, past)) in node.marks.iter_mut().enumerate() {
                let now = if *place == 0 { pos > 0 } else { pos >= *place };
                if now != *past {
                    *past = now;
                    let mut ev = vec![18];
                    ev.extend(id.to_le_bytes());
                    ev.extend((which as u16).to_le_bytes());
                    ev.push(u8::from(now));
                    passed.push(ev);
                }
            }
        }
        if passed.is_empty() {
            return 0;
        }
        for ev in passed {
            self.live.deliver(&mut self.said, &ev).unwrap();
        }
        self.draw()
    }
}

/// 1,000 courses, of which about 30 are near what can be seen.
const MANY: &str = r#"
type Course { name: text, seats: int }
fn made() -> [Course] {
  var all: [Course] = []
  for n in 0..1000 { all.push(Course { name: "Course {n}", seats: n }) }
  return all
}
state courses = made()
view CourseRow(course: Course) {
  state open = false
  row {
    text(course.name)
    text("{course.seats} seats")
    button("Take") { course.seats -= 1 }
    button("More") { open = !open }
  }
  if open { text("About {course.name}") }
}
screen Courses() {
  text("{courses.len} courses")
  button("Drop") { courses.remove(3) }
  list(courses) { course => CourseRow(course) }
}
fn main() { go(Courses()) }
"#;

#[test]
fn only_the_changed_row_is_drawn_again() {
    let mut phone = Phone::new(MANY);
    let all = phone.live.views.drawn;
    // The screen and its view, and for each row that is near the row and its view.
    assert!((40..200).contains(&all), "{all}");
    assert_eq!(phone.draw(), 0);
    assert!(phone.has("7 seats"));
    assert_eq!(phone.press("Take", "Course 7"), 1);
    assert!(phone.has("6 seats"));
    assert!(!phone.has("7 seats"));
    assert_eq!(phone.press("More", "Course 5"), 1);
    assert!(phone.has("About Course 5"));
}

#[test]
fn a_row_that_goes_draws_no_other_one() {
    let mut phone = Phone::new(MANY);
    // The screen, because it shows how many there are, and the row that comes in at the end with its view.
    assert!(phone.press("Drop", "") <= 3);
    assert!(phone.has("999 courses"));
    assert!(!phone.has("Course 3"));
    assert!(phone.has("Course 4"));
}

#[test]
fn a_row_far_away_keeps_its_state() {
    let mut phone = Phone::new(MANY);
    phone.press("More", "Course 5");
    phone.scroll(10_000);
    assert!(!phone.has("Course 5"));
    // Scrolling draws each row once, when it comes near: the row and its view. One is at least as tall as its text.
    let drawn: usize = (1..=20).map(|step| phone.scroll(10_000 + step * 10)).sum();
    assert!(drawn <= 2 * (200 / 20), "{drawn}");
    phone.scroll(0);
    assert!(phone.has("About Course 5"));
}

const LOOKS: &str = r#"
theme Base {
  colors { page: #F0F0F0  card: #FFFFFF  ink: #101010  accent: #2B6CFF }
  dark { page: #000001  ink: #F2F3F5 }
  space { small: 8  large: 16 }
  corners { card: 16 }
  fonts { body: font("Sans", 16)  title: font("Sans", 20, bold: true) }
}
theme Night from Base {
  colors { page: #000010  ink: #EEEEEE }
}
theme Paper from Base {
  colors { card: #FBF6E9 }
  corners { card: 0 }
  fonts { title: font("Serif", 30) }
  look card { border: 1 }
}
look card { fill: .card  corners: .card  pad: .large }
look card.loud { fill: .accent  ink: #FF0000 }
look text.title { font: .title }
look button.main { fill: .accent  pressed { scale: 0.5 } }
view Inside() { text("deep") }
screen Home() {
  card {
    text("Plain")
    text("Title", .title)
    Inside()
  }
  card(.loud, pad: 2) { text("Loud")  Inside() }
  themed(Paper) { card { text("Paper", .title) } }
  button("Night", .main) { Theme.use(Night) }
  button("Paper") { Theme.use(Paper) }
}
fn main() { go(Home()) }
"#;

/// The one scroll that is there.
fn scrolled(phone: &Phone) -> i32 {
    let mut nodes = phone.window.screen.nodes.values();
    nodes.find(|it| it.scroll.is_some()).unwrap().scrolled[1]
}

#[test]
fn back_comes_to_the_same_place() {
    let text = MANY.replace(
        "text(\"{course.seats} seats\")",
        "button(\"Show {course.seats}\") { go(Other()) }",
    ) + "screen Other() { button(\"Close\") { back() } }";
    let mut phone = Phone::new(&text);
    phone.scroll(10_000);
    let before = phone.window.screen.to_string();
    let row = before.split("says=\"Show ").nth(20).unwrap();
    let row = format!("Show {}", row.split('"').next().unwrap());
    phone.press(&row, "");
    assert!(!phone.has("Take"));
    phone.press("Close", "");
    assert_eq!(phone.window.screen.to_string(), before);
    assert_eq!(scrolled(&phone), 10_000);
}

#[test]
fn what_a_tap_told_goes_on_when_its_screen_closes() {
    let sync = r#"
pub effect Sync { note() }
pub state sent = 0
answer Sync { note() { wait(1s)  sent += 1 } }
"#;
    let main = r#"
use sync
screen Home() { text("{sync.sent} sent")  button("Open") { go(Other()) } }
screen Other() { button("Do") { Sync.note()  back() } }
fn main() { go(Home()) }
"#;
    let mut phone = Phone::of(app_with(main, Some(("sync", sync))));
    phone.press("Open", "");
    phone.press("Do", "");
    assert!(phone.has("0 sent"));
    phone.goes_on();
    assert!(phone.has("1 sent"));
}

/// It counts on from the time that it is now.
#[test]
fn a_clock_that_was_set_back_does_not_keep_a_toast() {
    let mut phone = Phone::new(
        r#"
screen Home() { button("Say") { toast("Saved") } }
fn main() { go(Home()) }
"#,
    );
    phone.live.tick(&mut phone.said, 3_600_000);
    phone.press("Say", "");
    phone.live.tick(&mut phone.said, 2_000);
    phone.draw();
    assert!(phone.has("Saved"));
    phone.live.tick(&mut phone.said, 6_000);
    phone.draw();
    assert!(!phone.has("Saved"));
}

#[test]
fn a_view_with_a_bug_is_empty() {
    let mut phone = Phone::new(
        r#"
state n = 0
view Broken() { text("One {[1, 2][n]}") }
screen Home() {
  text("Above")
  Broken()
  button("More") { n += 1 }
}
fn main() { go(Home()) }
"#,
    );
    assert!(phone.has("One 1"));
    phone.press("More", "");
    assert!(phone.has("One 2"));
    let tap = phone.window.press("More", "", |_| None).unwrap();
    phone.live.deliver(&mut phone.said, &tap).unwrap();
    let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
    phone.window.apply(&bytes).unwrap();
    let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
    assert!(phone.said.0.iter().any(bug));
    assert!(phone.has("Above") && !phone.window.shows("One"));
}

#[test]
fn a_view_in_itself_ends() {
    let phone = Phone::new(
        r#"
view Deep(n: int) {
  text("Level {n}")
  Deep(n + 1)
  Deep(n + 2)
}
screen Home() { Deep(0) }
fn main() { go(Home()) }
"#,
    );
    assert!(phone.has("Level 90"));
}

/// What the native views on the screen got, by the class with its plugin before it.
fn natives(phone: &Phone) -> Vec<(u32, String, Vec<Value>)> {
    let nodes = phone.window.screen.nodes.iter();
    let phones = nodes.filter_map(|(id, node)| match &node.content {
        Some(Content::Phone { name, data }) => {
            let mut left = Reader::new(data, 0);
            let all = left.all(0).unwrap();
            assert_eq!(left.at, data.len());
            Some((*id, name.clone(), all))
        }
        _ => None,
    });
    phones.collect()
}

/// A native view calls a function that it got.
fn call(phone: &mut Phone, node: u32, function: &Value, inputs: &[Value]) {
    let Value::Int(function) = function else {
        panic!("{function:?} is no function");
    };
    let mut bytes = vec![17];
    bytes.extend(node.to_le_bytes());
    bytes.extend(function.to_le_bytes());
    put_all(&mut bytes, inputs);
    phone.live.deliver(&mut phone.said, &bytes).unwrap();
}

fn text_value(text: &str) -> Value {
    Value::Text(text.into())
}

/// A script changes a record, and the native view that has it hears of it, although no script ever read the field for it.
#[test]
fn a_native_view_gets_values() {
    let main = r#"
use maps
state town = maps.Town { name: "Vellore", at: [12.9, 79.1] }
state far: int? = nil
state other = 0
screen Home() {
  text("{other}")
  maps.show(town, far)
  button("Rename") { maps.rename(town) }
  button("Far") { far = 3 }
  button("Other") { other += 1 }
}
fn main() { go(Home()) }
"#;
    let maps = r#"
pub type Town { name: text, at: [num] }
pub fn rename(town: Town) { town.name = "Chennai" }
pub view show(town: Town, far: int?) {
  phone("Map", town: town, name: "{town.at.len} numbers", far: far, note: if far == nil { nil } else { "far" }, height: 100)
}
"#;
    let mut phone = Phone::of(app_with(main, Some(("maps", maps))));
    let map = |name: &str, far: [Value; 2], note: Value| {
        let at = [12.9, 79.1].map(Value::Num).to_vec();
        let town = Value::Record(vec![text_value(name), Value::List(at)]);
        let [there, far] = far;
        vec![town, text_value("2 numbers"), there, far, note]
    };
    let shown = |phone: &Phone| {
        let [(_, name, all)] = &natives(phone)[..] else {
            panic!("one native view");
        };
        assert_eq!(name, "maps.Map");
        all.clone()
    };
    let none = || [Value::Bool(false), Value::Int(0)];
    assert_eq!(shown(&phone), map("Vellore", none(), Value::Nil));
    phone.press("Rename", "");
    assert_eq!(shown(&phone), map("Chennai", none(), Value::Nil));
    phone.press("Far", "");
    let far = [Value::Bool(true), Value::Int(3)];
    assert_eq!(shown(&phone), map("Chennai", far, text_value("far")));
    // What isn't for it draws only the screen, and nothing goes to the renderer for the native view.
    phone.press("Other", "");
    let before = phone.live.present(&mut phone.said, &mut Letters).unwrap();
    assert!(!before.windows(8).any(|it| it == b"maps.Map"));
}

/// A function works as long as the script gives the same one. After that, and when the view is gone, it does nothing.
#[test]
fn a_native_view_calls_functions() {
    let main = r#"
use maps
state said: [text] = []
state turn = 1
state open = true
screen Home() {
  text(said.join(", "))
  if open {
    maps.show("{turn}", (town, zoom) => said.push("{turn} {town.name} {zoom ?? 0}")) { open = false }
  }
  button("Turn") { turn += 1 }
}
fn main() { go(Home()) }
"#;
    let maps = r#"
pub type Town { name: text }
pub view show(words: text, moved: (Town, int?) -> nil, close: () -> nil) {
  let start = words
  phone("Map", words: words, moved: moved, tell: () => { log(start) }, close: close)
}
"#;
    let mut phone = Phone::of(app_with(main, Some(("maps", maps))));
    let town = || {
        let far = Value::Record(vec![Value::Bool(true), Value::Int(7)]);
        [Value::Record(vec![text_value("Vellore")]), far]
    };
    let (node, _, first) = natives(&phone).remove(0);
    call(&mut phone, node, &first[1], &town());
    call(&mut phone, node, &first[1], &town());
    phone.draw();
    assert!(phone.has("1 Vellore 7, 1 Vellore 7"));
    // The screen was drawn again, and the functions are still the same.
    assert_eq!(natives(&phone)[0].2, first);

    phone.press("Turn", "");
    let (_, _, second) = natives(&phone).remove(0);
    assert_eq!((&second[0], &second[1]), (&text_value("2"), &first[1]));
    // This one took something along that is another one now.
    assert_ne!(second[2], first[2]);
    let count = phone.said.0.len();
    call(&mut phone, node, &first[2], &[]);
    assert_eq!(phone.said.0.len(), count);
    call(&mut phone, node, &second[2], &[]);
    let log = |out: &Out| matches!(out, Out::Log { text } if text == "2");
    assert!(phone.said.0[count..].iter().any(log));

    call(&mut phone, node, &second[3], &[]);
    phone.draw();
    assert_eq!(natives(&phone), []);
    let count = phone.said.0.len();
    call(&mut phone, node, &second[1], &town());
    assert_eq!(phone.said.0.len(), count);
}

/// A screen that was covered makes its views again, and a native view there is heard as before.
#[test]
fn a_native_view_is_heard_after_coming_back() {
    let main = r#"
use maps
state count = 0
screen Home() {
  text("count {count}")
  maps.show(() => { count += 1 })
  button("Next") { go(Other()) }
}
screen Other() { text("Other") }
fn main() { go(Home()) }
"#;
    let maps = r#"
pub view show(moved: () -> nil) { phone("Map", moved: moved) }
"#;
    let mut phone = Phone::of(app_with(main, Some(("maps", maps))));
    let (first, _, all) = natives(&phone).remove(0);
    call(&mut phone, first, &all[0], &[]);
    phone.draw();
    assert!(phone.has("count 1"));
    for turn in 2..5 {
        phone.press("Next", "");
        assert_eq!(natives(&phone), []);
        // Covered, it says nothing, also under the number that it had.
        call(&mut phone, first, &all[0], &[]);
        phone.back();
        let (node, _, all) = natives(&phone).remove(0);
        call(&mut phone, node, &all[0], &[]);
        phone.draw();
        assert!(phone.has(&format!("count {turn}")));
    }
}

/// The box of a `sized` is a new one after another screen lay over it, and its size isn't known before the layout. What is in it waits
/// for that, and keeps its state.
#[test]
fn a_sized_comes_back_after_another_screen() {
    let main = r#"
state count = 0
view Inner(name: text) {
  state own = 0
  text("{name} {count} {own}")
  button("Bump {name}") { own += 1 }
}
view Days() {
  sized(width: .fill, height: 200) { wide, _ =>
    Inner("outer")
    sized(width: .fill, height: 80) { _, _ => Inner("inner") }
  }
}
screen Home() {
  Days()
  button("Next") { go(Other()) }
}
screen Other() {
  text("Other")
  button("Count") { count += 1 }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::of(app(main));
    assert!(phone.has("outer 0 0") && phone.has("inner 0 0"));
    for turn in 1..4 {
        phone.press("Bump outer", "");
        phone.press("Bump inner", "");
        assert!(phone.has(&format!("inner {} {turn}", turn - 1)));
        phone.press("Next", "");
        assert!(!phone.has(&format!("inner {} {turn}", turn - 1)));
        // What it reads changes while nobody sees it.
        phone.press("Count", "");
        phone.back();
        assert!(phone.has(&format!("outer {turn} {turn}")));
        assert!(phone.has(&format!("inner {turn} {turn}")));
    }
}

/// The same for the page of a pager that was too far away to be there.
#[test]
fn a_sized_comes_back_with_its_page() {
    let main = r#"
state at = 0
view Day(n: int) {
  state own = 0
  sized(width: .fill, height: 100) { wide, _ =>
    text("Day {n} {own}")
    button("Bump {n}") { own += 1 }
  }
}
screen Home() {
  pager((0..30).map(it => it), at, new => { at = new }, height: 300) { n => Day(n) }
  button("Far") { at = 20 }
  button("Near") { at = 0 }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::of(app(main));
    phone.press("Bump 0", "");
    assert!(phone.has("Day 0 1"));
    for _ in 0..2 {
        phone.press("Far", "");
        phone.stands(None);
        assert!(phone.has("Day 20 0") && !phone.has("Day 0 1"));
        phone.press("Near", "");
        phone.stands(None);
        assert!(phone.has("Day 0 1"));
    }
}

/// What is inside a native view is like anything else on the screen, and the native view hears nothing of it.
#[test]
fn a_native_view_holds_others() {
    let main = r#"
use maps
state open = true
state n = 0
state tapped = 0
screen Home() {
  if open {
    maps.sheet("{n / 10}", () => { open = false }) {
      text("At {n}")
      button("More") { n += 1 }
      tap { tapped += 1 }
    }
  }
  text("tapped {tapped}")
}
fn main() { go(Home()) }
"#;
    let maps = r#"
pub view sheet(title: text, close: () -> nil, content: view) {
  phone("Sheet", title: title, close: close, pad: 10) { content() }
}
"#;
    let mut phone = Phone::of(app_with(main, Some(("maps", maps))));
    let (node, name, first) = natives(&phone).remove(0);
    assert_eq!(name, "maps.Sheet");
    let shown = |phone: &Phone| phone.window.screen.nodes[&node].clone();
    let holder = shown(&phone);
    assert_eq!((holder.part, holder.kids.len()), (8, 2));
    // As large as what is in it, with its pad.
    let last = &phone.window.screen.nodes[&holder.kids[1]].place;
    assert_eq!(holder.place[3], last[1] + last[3] + 10);
    phone.press("More", "");
    assert!(phone.has("At 1"));
    let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
    assert!(!bytes.windows(10).any(|it| it == b"maps.Sheet"));
    // A tap beside all that hears one is for the whole.
    let mut tap = vec![1];
    tap.extend(node.to_le_bytes());
    tap.extend([0; 8]);
    phone.live.deliver(&mut phone.said, &tap).unwrap();
    phone.draw();
    assert!(phone.has("tapped 1"));
    call(&mut phone, node, &first[1], &[]);
    phone.draw();
    assert_eq!(natives(&phone), []);
    assert!(!phone.has("At 1"));
}

/// A bug in native code is no bug of the script: a function that gets something else than it takes doesn't run.
#[test]
fn a_function_gets_what_it_takes() {
    let main = r#"
use maps
state at = 0
screen Home() { text("At {at}")  maps.show { it => at = it } }
fn main() { go(Home()) }
"#;
    let maps = r#"pub view show(moved: (int) -> nil) { phone("Map", moved: moved) }"#;
    let mut phone = Phone::of(app_with(main, Some(("maps", maps))));
    let (node, _, all) = natives(&phone).remove(0);
    for wrong in [vec![], vec![text_value("1")], vec![Value::Int(1); 2]] {
        call(&mut phone, node, &all[0], &wrong);
        assert!(matches!(phone.said.0.last(), Some(Out::Refused)));
    }
    call(&mut phone, node, &all[0], &[Value::Int(5)]);
    phone.draw();
    assert!(phone.has("At 5"));
}

#[test]
fn a_button_takes_no_second_tap() {
    let mut phone = Phone::new(
        r#"
state n = 0
screen Home() {
  text("At {n}")
  button("Wait") {
    n += 1
    wait(1s)
  }
}
fn main() { go(Home()) }
"#,
    );
    phone.press("Wait", "");
    phone.press("Wait", "");
    assert!(phone.has("At 1"));
    let call = phone.said.0.iter().find_map(|out| match out {
        Out::Start { call, effect, .. } if phone.live.vm.text(*effect) == "wait" => Some(*call),
        _ => None,
    });
    phone.live.answer(&mut phone.said, call.unwrap(), vec![]);
    phone.press("Wait", "");
    assert!(phone.has("At 2"));
}

/// A picture is the name of its file, whoever keeps that.
#[test]
fn a_picture_of_the_app_and_one_of_a_plugin() {
    let main = r#"
use camera
state photo: Image? = nil
state same = ""
screen Home() {
  if let it = photo { image(it, .small, about: "Ada") }
  image(picture("logo.png"))
  button("Take") {
    photo = Camera.photo() else { return }
    let again = Camera.photo() else { return }
    same = "{photo == again} {again == picture("logo.png")}"
  }
  text(same)
}
look image.small { width: 40  height: 40 }
fn main() { go(Home()) }
"#;
    let camera = "pub effect Camera { photo() -> Image! }";
    let app = app_with(main, Some(("camera", camera)));
    let mut phone = Phone::of(app);
    line(&phone, "pictures/logo.png");
    phone.press("Take", "");
    for _ in 0..2 {
        let asked = phone.said.0.iter().rev().find_map(|out| match out {
            Out::Start { call, effect, .. } if phone.live.vm.text(*effect).ends_with("photo") => {
                Some(*call)
            }
            _ => None,
        });
        let photo = Value::Text("/data/photos/1".into());
        let good = [
            Value::Bool(false),
            Value::Int(0),
            Value::Nil,
            Value::Text("".into()),
            photo,
        ];
        let call = asked.expect("the camera was asked");
        phone.live.answer(&mut phone.said, call, good.into());
        phone.draw();
    }
    let shown = line(&phone, "/data/photos/1");
    assert!(shown.contains("Ada"), "{shown}");
    assert!(phone.has("true false"), "{}", phone.window.screen);
}

/// The line that shows this text, and the one of the box around it.
fn lines(phone: &Phone, text: &str) -> (String, String) {
    let screen = &phone.window.screen;
    let shown = screen.to_string();
    let lines: Vec<&str> = shown.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains(&format!(" {text:?} size")));
    let at = at.unwrap_or_else(|| panic!("no {text}\n{shown}"));
    let depth = |line: &str| line.len() - line.trim_start().len();
    let mut around = lines[..at].iter().rev();
    let around = around.find(|line| depth(line) < depth(lines[at])).unwrap();
    // Without the place, and with colours instead of their places in the table.
    let clean = |line: &str| {
        let words = line.split_whitespace().skip(3).map(|word| {
            let place = word.split_once('=').and_then(|(name, place)| {
                let is_color = ["fill", "color"].contains(&name);
                let place = place.parse::<usize>().ok().filter(|_| is_color)?;
                Some(format!("{name}=#{:08x}", screen.colors[place]))
            });
            place.unwrap_or_else(|| word.to_owned())
        });
        words.collect::<Vec<_>>().join(" ")
    };
    (clean(lines[at]), clean(around))
}

#[test]
fn a_look_counts_in_its_order() {
    let phone = Phone::new(LOOKS);
    let of = |text, line: &str, around: &str| {
        assert_eq!(lines(&phone, text), (line.to_owned(), around.to_owned()));
    };
    let card = "fill=#ffffffff corners=16";
    of("Plain", "\"Plain\" size=16 color=#ff101010", card);
    of(
        "Title",
        "\"Title\" size=20 weight=700 color=#ff101010",
        card,
    );
    // The name comes before the plain look, and `ink` goes down.
    let red = "\"Loud\" size=16 color=#ffff0000";
    of("Loud", red, "fill=#ff2b6cff corners=16");
    of(
        "Paper",
        "\"Paper\" size=30 color=#ff101010",
        "fill=#fffbf6e9 border=1",
    );
    let shown = phone.window.screen.to_string();
    // Also into another view.
    let deep: Vec<&str> = shown.lines().filter(|it| it.contains("\"deep\"")).collect();
    assert!(
        !deep[0].contains("#ffff0000") && deep[1].contains("#ffff0000"),
        "{shown}"
    );
    let button = shown
        .lines()
        .find(|it| it.contains("says=\"Night\""))
        .unwrap();
    assert!(button.contains("pressed"), "{shown}");
}

#[test]
fn another_theme_runs_no_script() {
    let mut phone = Phone::new(LOOKS);
    let nodes = phone.window.screen.to_string();
    let changes = phone.window.screen.changes;
    assert_eq!(phone.press("Night", ""), 0);
    // Only the table of colours, because these are all that this theme changes, and that the page is dark now.
    assert_eq!(phone.window.screen.changes, changes + 2);
    assert_eq!(phone.window.screen.light, Some(false));
    assert_eq!(phone.window.screen.to_string(), nodes);
    assert_eq!(
        lines(&phone, "Plain").0,
        "\"Plain\" size=16 color=#ffeeeeee"
    );

    // This one also has other corners, fonts and looks.
    assert_eq!(phone.press("Paper", "Loud"), 0);
    let (title, card) = lines(&phone, "Title");
    assert_eq!(title, "\"Title\" size=30 color=#ff101010");
    assert_eq!(card, "fill=#fffbf6e9 border=1");
}

#[test]
fn dark_only_sends_colors() {
    let mut phone = Phone::new(LOOKS);
    let changes = phone.window.screen.changes;
    (phone.live)
        .deliver(&mut phone.said, &Window::event(true, false))
        .unwrap();
    assert_eq!(phone.draw(), 0);
    // The colours, and which letters the phone's own bars need.
    assert_eq!(phone.window.screen.changes, changes + 2);
    assert_eq!(phone.window.screen.light, Some(false));
    assert_eq!(
        lines(&phone, "Plain").0,
        "\"Plain\" size=16 color=#fff2f3f5"
    );
}

const BEFORE: &str = r#"
state names = ["Ada", "Bob"]
view Person(name: text) {
  state seen = 0
  row { text("{name} {seen}")  button("See") { seen += 1 } }
}
screen People() {
  text("People")
  list(names) { name => Person(name) }
}
screen Home() {
  state count = 0
  text("count {count}")
  button("Add") { count += 1 }
  button("People") { go(People()) }
}
fn main() { go(Home()) }
"#;

/// Other functions for buttons, another input for a view, another look, and state that is new.
fn after() -> String {
    BEFORE
        .replace("Person(name: text)", "Person(name: text, how: text)")
        .replace("Person(name) }", "Person(name, \"new\") }")
        .replace("{name} {seen}", "{how} {name} {seen}")
        .replace("  text(\"count {count}\")", "  state more = 7\n  button(\"Zero\") { count = 0  more += 1 }\n  text(\"now {count} {more}\")")
        + "look text { pad: 3 }\n"
}

#[test]
fn open_screens_stay_after_an_update() {
    let mut phone = Phone::new(BEFORE);
    phone.press("Add", "");
    phone.press("Add", "");
    phone.press("People", "");
    phone.press("See", "Bob 0");
    assert!(phone.has("Bob 1"));
    phone.update(&after());
    // The state of a view and of a row, with the new source.
    assert!(phone.has("new Bob 1"), "{}", phone.window.screen);
    phone.press("See", "new Bob 1");
    assert!(phone.has("new Bob 2"));
    // The screen below got the new one too, without being there.
    phone.live.deliver(&mut phone.said, &[8]).unwrap();
    phone.draw();
    assert!(phone.has("now 2 7"), "{}", phone.window.screen);
    phone.press("Add", "");
    assert!(phone.has("now 3 7"));
    phone.press("Zero", "");
    assert!(phone.has("now 0 8"));
    assert_eq!(phone.live.versions().count(), 1);
}

#[test]
fn a_screen_that_an_update_took_away_closes() {
    let mut phone = Phone::new(BEFORE);
    phone.press("Add", "");
    phone.press("People", "");
    let gone = BEFORE
        .replace("  button(\"People\") { go(People()) }\n", "")
        .replace(
            "screen People() {\n  text(\"People\")\n  list(names) { name => Person(name) }\n}\n",
            "",
        );
    phone.update(&gone);
    assert!(phone.has("count 1"), "{}", phone.window.screen);
    assert!(!phone.has("People"));
}

#[test]
fn a_screen_opened_by_old_code_shows_the_new_one() {
    let slow = BEFORE.replace("{ go(People()) }", "{ wait(1s)  go(People()) }");
    let mut phone = Phone::new(&slow);
    phone.press("People", "");
    let other = after().replace("{ go(People()) }", "{ wait(1s)  go(People()) }");
    phone.update(&other);
    assert_eq!(phone.live.versions().count(), 2);
    let call = phone.said.0.iter().rev().find_map(|out| match out {
        Out::Start { call, effect, .. } if phone.live.vm.text(*effect) == "wait" => Some(*call),
        _ => None,
    });
    phone.live.answer(&mut phone.said, call.unwrap(), vec![]);
    phone.draw();
    assert!(phone.has("new Bob 0"), "{}", phone.window.screen);
    assert_eq!(phone.live.versions().count(), 1);
}

/// In the background nobody draws the screen that old code opened. So it isn't what keeps a third version there.
#[test]
fn a_screen_that_nobody_drew_keeps_no_version() {
    let slow = |text: &str| text.replace("{ go(People()) }", "{ wait(1s)  go(People()) }");
    let waits = |phone: &Phone| {
        let mut all = phone.said.0.iter().rev();
        let call = all.find_map(|out| match out {
            Out::Start { call, effect, .. } if phone.live.vm.text(*effect) == "wait" => Some(*call),
            _ => None,
        });
        call.unwrap()
    };
    for now in [false, true] {
        let mut phone = Phone::new(&slow(BEFORE));
        phone.press("People", "");
        let first = waits(&phone);
        phone.update(&slow(&after()));
        phone.press("People", "");
        // The old event opens its screen, and one of the new version still waits.
        phone.live.answer(&mut phone.said, first, vec![]);
        assert_eq!(phone.live.versions().count(), 2);
        let last = slow(&after()).replace("\"new\"", "\"last\"");
        let app = app(&last);
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let module = build_to_run(&app, &[main.unwrap()]).unwrap().module;
        phone.live.load(&mut phone.said, module, now);
        assert_eq!(phone.live.versions().count(), 2);
        phone.draw();
        assert!(phone.has("last Bob 0"), "{}", phone.window.screen);
    }
}

/// The second answer has another number of seats for one course.
const SOURCE: &str = r#"
type Course { key id: int, name: text, seats: int }
state answers = 0
state broken = false
fn load() -> [Course]! {
  wait(1s)
  if broken { fail("No network") }
  answers += 1
  var all: [Course] = []
  for n in 0..1000 {
    let seats = if n == 7 { 100 * answers } else { n }
    all.push(Course { id: n, name: "Course {n}", seats })
  }
  return all
}
source courses: [Course] = load()
view CourseRow(course: Course) {
  state open = false
  row { text(course.name)  text("{course.seats} seats")  button("More") { open = !open } }
  if open { text("About {course.name}") }
}
screen Courses() {
  button("Refresh") { courses.refresh() }
  button("Other") { go(Other()) }
  button("Break") { broken = !broken }
  page(courses) { all => list(all) { course => CourseRow(course) } }
}
screen Other() { text("Other") }
fn main() { go(Courses()) }
"#;

impl Phone {
    /// The calls of `wait` that nobody answered or cancelled, which are the fetches.
    fn waits(&self) -> Vec<u64> {
        let mut all = vec![];
        for out in &self.said.0 {
            match out {
                Out::Start { call, effect, .. } if self.live.vm.text(*effect) == "wait" => {
                    all.push(*call);
                }
                Out::Cancel { call } => all.retain(|it| it != call),
                _ => {}
            }
        }
        all
    }

    /// The fetch that runs gets its answer. Gives how many views were drawn.
    fn answer(&mut self) -> usize {
        let [call] = self.waits()[..] else {
            panic!("not one fetch: {:?}", self.waits());
        };
        let is = |out: &Out| matches!(out, Out::Start { call: it, .. } if *it == call);
        self.said.0.retain(|out| !is(out));
        self.live.answer(&mut self.said, call, vec![]);
        self.draw()
    }
}

#[test]
fn a_page_shows_its_source() {
    let mut phone = Phone::new(SOURCE);
    // Showing it began the fetch, in the same frame.
    assert!(phone.has("Loading"), "{}", phone.window.screen);
    assert_eq!(phone.waits().len(), 1);
    phone.answer();
    assert!(!phone.has("Loading"));
    assert!(phone.has("Course 7") && phone.has("100 seats"));
    phone.press("More", "Course 7");
    // It's fresh, so nothing is fetched again.
    assert_eq!(phone.draw(), 0);
    assert!(phone.waits().is_empty());

    // The old value stays while it's fetched again, and nothing is drawn for that.
    assert_eq!(phone.press("Refresh", ""), 0);
    assert!(phone.has("100 seats"));
    // Only the row with other seats, although all 1,000 records were written.
    assert_eq!(phone.answer(), 1);
    assert!(phone.has("200 seats") && !phone.has("100 seats"));
    assert!(phone.has("About Course 7"));
}

#[test]
fn a_page_says_what_went_wrong() {
    let text = SOURCE.replace("broken = false", "broken = true");
    let mut phone = Phone::new(&text);
    phone.answer();
    assert!(phone.has("No network") && phone.has("Try again"));
    assert!(!phone.has("Loading"));
    phone.press("Try again", "");
    assert!(phone.has("No network") && phone.has("Loading"));
    phone.press("Break", "");
    phone.answer();
    assert!(phone.has("Course 7") && !phone.has("No network"));

    // With an old value, both are there.
    phone.press("Break", "");
    phone.press("Refresh", "");
    phone.answer();
    assert!(phone.has("No network") && phone.has("Course 7"));
}

#[test]
fn a_source_that_no_open_screen_shows_is_not_fetched() {
    let mut phone = Phone::new(SOURCE);
    phone.press("Other", "");
    // The screen below is still open.
    assert_eq!(phone.waits().len(), 1);
    phone.answer();
    phone.live.deliver(&mut phone.said, &[8]).unwrap();
    phone.draw();
    assert!(phone.has("100 seats"));

    let instead = SOURCE.replace("go(Other())", "open(Other())");
    let mut phone = Phone::new(&instead);
    assert_eq!(phone.waits().len(), 1);
    phone.press("Other", "");
    assert!(phone.waits().is_empty());
}

impl Phone {
    fn tick(&mut self, now: i64) -> usize {
        self.live.tick(&mut self.said, now);
        self.draw()
    }

    /// A finger on a node: 0 begins, 1 moves, 2 ends, 3 something else took it. `by` is how far it went since it began.
    fn drag(&mut self, node: u32, state: u8, by: [f32; 2]) {
        self.drag_full(node, state, by, [0.0, 0.0], [0.0, 0.0]);
    }

    fn drag_full(&mut self, node: u32, state: u8, by: [f32; 2], speed: [f32; 2], from: [f32; 2]) {
        let mut bytes = vec![3];
        bytes.extend(node.to_le_bytes());
        bytes.push(state);
        for number in [by[0], by[1], speed[0], speed[1], from[0], from[1]] {
            bytes.extend(number.to_le_bytes());
        }
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.draw();
    }

    /// The only node that hears one of these.
    fn hearing(&self, bits: u16) -> u32 {
        let nodes = self.window.screen.nodes.iter();
        let found: Vec<u32> = nodes
            .filter(|it| it.1.hears & bits != 0)
            .map(|it| *it.0)
            .collect();
        assert_eq!(found.len(), 1, "{}", self.window.screen);
        found[0]
    }

    /// The phone's own way back.
    fn back(&mut self) -> usize {
        self.live.deliver(&mut self.said, &[8]).unwrap();
        self.draw()
    }
}

#[test]
fn a_covered_screen_starts_no_fetch() {
    let text = SOURCE.replace("= load()", "= load() fresh for 5s");
    let mut phone = Phone::new(&text);
    phone.answer();
    phone.press("Other", "");
    phone.tick(60_000);
    assert!(phone.waits().is_empty());
    // Coming back shows the old value and fetches a new one.
    phone.back();
    assert!(phone.has("100 seats"));
    assert_eq!(phone.waits().len(), 1);
    phone.answer();
    assert!(phone.has("200 seats"));

    // The same for one that failed, which is tried again when it's seen.
    phone.press("Break", "");
    phone.press("Refresh", "");
    phone.press("Other", "");
    phone.answer();
    phone.tick(600_000);
    assert!(phone.waits().is_empty());
    phone.back();
    assert_eq!(phone.waits().len(), 1);
}

#[test]
fn a_field_keeps_what_is_typed_while_its_block_runs() {
    let text = r#"
state query = ""
screen Search() {
  text("query {query}")
  input(value: query, autofocus: true) { new =>
    wait(1s)
    query = new
  }
}
look input { focused { border: 3 } }
fn main() { go(Search()) }
"#;
    let mut phone = Phone::new(text);
    let field = phone.window.screen.focus;
    assert_ne!(field, 0, "the field took the focus");
    let mut focus = vec![7];
    focus.extend(field.to_le_bytes());
    focus.push(1);
    assert!(!phone.window.screen.to_string().contains("border=3"));
    phone.live.deliver(&mut phone.said, &focus).unwrap();
    phone.draw();
    assert!(phone.window.screen.to_string().contains("border=3"));

    phone.write("ab", "");
    assert!(phone.window.shows("ab") && phone.has("query "));
    phone.answer();
    assert!(phone.window.shows("ab") && phone.has("query ab"));
}

/// `leave` runs when the focus goes, `autofocus` that becomes true later brings it, and a screen reader says `about`.
#[test]
fn a_field_knows_when_the_user_goes_on() {
    let text = r#"
state left = ""
state first = false
screen Names() {
  column {
    input(value: "a", about: "First name", autofocus: first, leave: () => { left = "{left}a" }) { _ => }
    input(value: "b", about: "Last name", hint: "as in the passport", leave: () => { left = "{left}b" }) { _ => }
    text("left {left}")
    button("First") { first = !first }
    button("Remove", about: "Remove the last name") { }
  }
}
fn main() { open(Names()) }
"#;
    let mut phone = Phone::new(text);
    assert_eq!(phone.window.screen.focus, 0, "nobody asked for the focus");
    phone.write("x", "a");
    assert!(phone.has("left "), "{}", phone.window.screen);
    phone.write("y", "a");
    assert!(phone.has("left "), "it's still there");
    phone.write("z", "b");
    assert!(phone.has("left a"), "{}", phone.window.screen);
    let last = phone.window.screen.focus;
    phone.press("First", "");
    let now = phone.window.screen.focus;
    assert!(now != last && now != 0, "{}", phone.window.screen);
    // It stays where the user goes, also when the view is drawn again.
    phone.write("z", "b");
    phone.press("First", "");
    assert_eq!(phone.window.screen.focus, last);
    phone.press("First", "");
    assert_eq!(phone.window.screen.focus, now);

    let said: Vec<String> = phone.window.parts().into_iter().map(|it| it.says).collect();
    for name in ["First name", "Last name", "Remove the last name"] {
        assert!(said.iter().any(|it| it == name), "{said:?}");
    }
}

/// The form of `plugins/form.drip` in a language that is written from right to left: the engine turns each row around.
#[test]
fn a_form_can_go_from_right_to_left() {
    let text = r#"
use form.of(Trip) as trip
type Trip { place: text, begins: time, rule place != "", "Where to?" }
state draft = trip.draft()
screen Plan() { trip.Form(draft) { _ => } }
fn main() { open(Plan()) }
"#;
    let form = include_str!("../../../plugins/form.drip");
    let mut phone = Phone::of(app_with(text, Some(("form", form))));
    phone.press("Save", "");
    assert!(phone.has("Where to?"), "{}", phone.window.screen);
    let left = |phone: &Phone, what: &str| {
        let part = phone.window.parts().into_iter().rev();
        let mut around = part.filter(|it| it.text.as_ref().is_some_and(|it| it.1 == what));
        around.next().expect(what).place[0]
    };
    let places = |phone: &Phone| ["Choose a day", "Choose a time"].map(|it| left(phone, it));
    let [day, time] = places(&phone);
    assert!(day == 0 && day < time, "{}", phone.window.screen);
    let mut event = Window::begins();
    event[39] = 1;
    phone.live.deliver(&mut phone.said, &event).unwrap();
    phone.draw();
    let [day, time] = places(&phone);
    assert!(day == 400 - 120 && time < day, "{}", phone.window.screen);
}

/// The phone gets how a box is while a finger is on it with its look, and only when it's another one.
#[test]
fn a_press_changes_corners_place_and_turn() {
    let text = r#"
look card.moves { corners: 4  move_x: 1  pressed { corners: 8  move_x: 3  move_y: 2  rotate: 5 } }
look card.stays { corners: 4  move_x: 1  opacity: 0.5  pressed { corners: 4  move_x: 1 } }
look card.fades { corners: 4  move_x: 1  pressed { opacity: 0.5 } }
screen Home() {
  card(.moves) { text("moves") }
  card(.stays) { text("stays") }
  card(.fades) { text("fades") }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    let looks = |phone: &Phone| -> Vec<_> {
        let nodes = phone.window.screen.nodes.values();
        let mut boxes: Vec<_> = nodes
            .filter(|it| it.look.corners == [4.0; 4])
            .map(|it| (it.place[1], it.look.clone()))
            .collect();
        boxes.sort_by_key(|it| it.0);
        boxes.into_iter().map(|it| it.1).collect()
    };
    for mirror in [1.0, -1.0] {
        let [moves, stays, fades] = &looks(&phone)[..] else {
            panic!("{}", phone.window.screen)
        };
        let press = moves.pressed.as_ref().unwrap();
        assert_eq!(moves.shift, [mirror, 0.0]);
        assert_eq!(press.corners, [8.0; 4]);
        assert_eq!(press.shift, [3.0 * mirror, 2.0]);
        assert_eq!(press.turn, 5.0);
        assert_eq!(stays.pressed, None);
        let press = fades.pressed.as_ref().unwrap();
        assert_eq!((press.opacity, press.corners), (0.5, [4.0; 4]));
        assert_eq!(press.shift, fades.shift);

        let mut event = Window::begins();
        event[39] = 1;
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw();
    }
}

#[test]
fn the_way_back_answers_nothing() {
    let text = r#"
state answer = "none"
screen Home() {
  text("answer {answer}")
  button("Ask") { answer = ask(Sure()) ?? "left" }
}
screen Sure() -> text { button("Yes") { back("yes") } }
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    phone.press("Ask", "");
    assert_eq!(phone.live.tasks().count(), 1);
    phone.back();
    assert!(phone.has("answer left"));
    assert_eq!(phone.live.tasks().count(), 0);

    // A new version where the question has another answer: the old one can't be taken.
    phone.press("Ask", "");
    let other = text
        .replace("-> text", "-> int")
        .replace("back(\"yes\")", "back(1)");
    let other = other.replace("ask(Sure()) ?? \"left\"", "\"{ask(Sure()) ?? 0}\"");
    phone.update(&other);
    phone.press("Yes", "");
    assert!(phone.has("answer left"));
    phone.press("Ask", "");
    phone.press("Yes", "");
    assert!(phone.has("answer 1"));
}

/// What the app said to the one who builds it, in order. Spans are shown with the number of their task.
fn log(phone: &Phone) -> Vec<String> {
    let mut all = vec![];
    for out in &phone.said.0 {
        match out {
            Out::Log { text } => all.push(text.clone()),
            Out::SpanBegan { task, name } => all.push(format!("{name} begins in {task}")),
            Out::SpanEnded { task } => all.push(format!("one ends in {task}")),
            Out::Ended { task, end } if *end != End::Done => all.push(format!("{task} {end:?}")),
            _ => {}
        }
    }
    all
}

#[test]
fn a_log_stays_when_its_event_does_not() {
    let text = r#"
state count = first()
state shown = 0
fn first() -> int { log("first value")  return 1 }
fn load() -> int! { wait(1s)  fail("no") }
fn work(n: int) -> int! { log("part {n}")  wait(1s)  log("part {n} is done")  return n }
screen Home() {
  log("drawn with {shown}")
  let sum = span("adding") { count + shown }
  text("sum {sum}")
  button("Show") { shown += 1  log("tapped") }
  button("Undo") {
    span("undone") { shown += 1  log("before undo")  load() else undo }
  }
  button("Both") {
    span("both") { let a, b = together(work(1), work(2)) else { return } }
    log("both are done")
  }
  button("Bug") {
    shown += 1
    log("before the bug")
    let none: [int] = []
    shown = none[3]
  }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    let said = log(&phone);
    assert_eq!(said[..2], ["first value", "drawn with 0"]);
    let number = |line: &str| line.rsplit(' ').next().unwrap().to_owned();
    let task = number(&said[2]);
    assert_eq!(
        said[2..],
        [
            format!("adding begins in {task}"),
            format!("one ends in {task}")
        ]
    );

    phone.said.0.clear();
    phone.press("Show", "");
    let said = log(&phone);
    assert_eq!(said[..2], ["tapped", "drawn with 1"]);

    // What it changed went back, and what it said didn't. The span ends with its task.
    phone.said.0.clear();
    phone.press("Undo", "");
    phone.goes_on();
    let said = log(&phone);
    let task = number(&said[0]);
    assert_eq!(
        [&said[..3], &said[5..7]].concat(),
        [
            format!("undone begins in {task}"),
            "before undo".into(),
            "drawn with 2".into(),
            format!("{task} Undone"),
            "drawn with 1".into(),
        ]
    );
    assert!(phone.has("sum 2"));

    // Both parts run inside the span of the task that waits for them.
    phone.said.0.clear();
    phone.press("Both", "");
    phone.goes_on();
    let said = log(&phone);
    let task = number(&said[0]);
    let want = [
        &format!("both begins in {task}"),
        "part 1",
        "part 2",
        "part 1 is done",
        "part 2 is done",
        &format!("one ends in {task}"),
        "both are done",
    ];
    assert_eq!(said, want);

    phone.said.0.clear();
    let tap = phone
        .window
        .press("Bug", "", |node| phone.live.views.parent(node));
    phone.live.deliver(&mut phone.said, &tap.unwrap()).unwrap();
    let said = log(&phone);
    assert_eq!(said[0], "before the bug");
    assert!(said[1].ends_with(" Bug"), "{said:?}");
}

/// Each row shows a source of its own, and there are more of them than are kept without a screen.
const SEATS: &str = r#"
source seats(of: int): int = load(of)
fn load(of: int) -> int! { wait(1s)  return of * 10 }
screen Rows() {
  button("Cover") { go(Over()) }
  list([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49]) { n =>
    page(seats(n)) { free => text("{n} has {free}") }
  }
}
screen Over() { text("Over") }
fn main() { go(Rows()) }
"#;

#[test]
fn each_row_shows_the_source_for_its_inputs() {
    let mut phone = Phone::new(SEATS);
    let waits = phone.waits();
    assert!((33..=50).contains(&waits.len()), "{}", waits.len());
    phone.said.0.clear();
    for call in waits {
        phone.live.answer(&mut phone.said, call, vec![]);
    }
    phone.draw();
    assert!(
        phone.has("0 has 0") && phone.has("7 has 70"),
        "{}",
        phone.window.screen
    );

    // Under another screen, all of them stay, although there are more than are kept without a screen.
    phone.press("Cover", "");
    assert!(phone.has("Over"));
    phone.back();
    assert!(phone.has("0 has 0") && phone.has("7 has 70"));
    assert!(phone.waits().is_empty());
}

const KIT: &str = r#"
type Prefs { loud: bool = false, off: bool = true, amount: num = 0.5, asking: bool = false, columns: int = 2 }
state prefs = Prefs { }
look Note { fill: #112233 }
look Note.wide { width: .fill }
look toggle.track { selected { fill: #00AA00 } }
view Note(words: text) { text(words) }
screen Parts() {
  toggle(prefs.loud, "Loud") { on => prefs.loud = on }
  slider(prefs.amount, from: 0, to: 10) { new => prefs.amount = new }
  text("amount {prefs.amount}")
  button("Ask") { prefs.asking = true }
  button("Send", disabled: prefs.off) { prefs.off = true }
  button("Allow") {
    prefs.off = false
    prefs.columns = 1
  }
  Note("plain")
  Note("wide", .wide)
  icon("bell", about: "Alarms")
  grid(prefs.columns) {
    text("left")
    text("right")
  }
  dialog(prefs.asking, () => { prefs.asking = false }) { text("Really?") }
}
fn main() { go(Parts()) }
"#;

/// The first line of the screen with this in it.
fn line(phone: &Phone, what: &str) -> String {
    let shown = phone.window.screen.to_string();
    let line = shown.lines().find(|it| it.contains(what));
    line.unwrap_or_else(|| panic!("no {what}\n{shown}"))
        .to_owned()
}

#[test]
fn a_switch_says_that_it_is_on() {
    let mut phone = Phone::new(KIT);
    let green = "fill=#ff00aa00";
    assert!(!phone.window.screen.to_string().contains(green));
    let before = line(&phone, "role=switch");
    phone.press("Loud", "");
    assert_ne!(line(&phone, "role=switch"), before);
    // The look is for a smaller part of it.
    line(&phone, green);
}

#[test]
fn a_slider_grows_to_the_left_where_reading_does() {
    let mut phone = Phone::new(KIT);
    let mut window = Window::begins();
    window[39] = 1;
    phone.live.deliver(&mut phone.said, &window).unwrap();
    phone.draw();
    let mut nodes = phone.window.screen.nodes.iter();
    let slides = |it: &(&u32, &Shown)| it.1.hears & hears::DRAG_ACROSS != 0;
    let (&id, node) = nodes.find(slides).expect("a slider");
    let width = node.place[2] as f32;
    phone.drag(id, 0, [0.0, 0.0]);
    phone.drag(id, 1, [-width * 0.25, 0.0]);
    assert!(phone.has("amount 3"), "{}", phone.window.screen);
}

#[test]
fn letters_grow_but_not_in_a_symbol() {
    let mut phone = Phone::new(
        r#"
screen Letters() {
  checkbox(true, "Agree") { on => close(on) }
  avatar("Ada Lovelace")
  box(width: 100, height: 40) { text("Wide") }
}
fn close(on: bool) { return }
fn main() { go(Letters()) }
"#,
    );
    let size = |phone: &Phone, what: &str| {
        let content = phone.window.screen.nodes[&node_of(phone, what)]
            .content
            .as_ref();
        let Some(Content::Text(text)) = content else {
            unreachable!("it was found by its text");
        };
        text.pieces[0].style.size
    };
    let sizes = |phone: &Phone| ["Agree", "Wide", "✓", "AL"].map(|it| size(phone, it));
    assert_eq!(sizes(&phone), [16.0, 16.0, 13.0, 16.0]);
    let mut window = Window::begins();
    window[13..17].copy_from_slice(&2.0f32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &window).unwrap();
    phone.draw();
    assert_eq!(sizes(&phone), [32.0, 32.0, 13.0, 16.0]);
}

#[test]
fn a_finger_moves_a_slider() {
    let mut phone = Phone::new(KIT);
    let mut nodes = phone.window.screen.nodes.iter();
    let (&id, node) = nodes
        .find(|it| it.1.hears & hears::DRAG_ACROSS != 0)
        .expect("a slider");
    let width = node.place[2] as f32;
    let drag = |phone: &mut Phone, state: u8, by: f32| phone.drag(id, state, [by, 0.0]);
    assert!(phone.has("amount 0.5"));
    drag(&mut phone, 0, 0.0);
    drag(&mut phone, 1, width * 0.25);
    assert!(phone.has("amount 3"), "{}", phone.window.screen);
    // How far it went since it began counts, and it stops at the end.
    drag(&mut phone, 1, width * 0.5);
    assert!(phone.has("amount 5.5"), "{}", phone.window.screen);
    drag(&mut phone, 2, width * 5.0);
    assert!(phone.has("amount 10"), "{}", phone.window.screen);
    drag(&mut phone, 0, 0.0);
    drag(&mut phone, 1, -width * 0.5);
    assert!(phone.has("amount 5"), "{}", phone.window.screen);
    // Something else took the finger.
    drag(&mut phone, 3, 0.0);
    assert!(phone.has("amount 10"), "{}", phone.window.screen);
}

#[test]
fn a_dialog_lies_over_the_screen() {
    let mut phone = Phone::new(KIT);
    phone.press("Ask", "");
    let shown = phone.window.screen.nodes.iter();
    let top = shown.filter(|it| it.1.parent == Some(WINDOW));
    let place: Vec<_> = top.map(|it| it.1.place).collect();
    assert_eq!(place, [[0, 0, 400, 800]; 2], "{}", phone.window.screen);
    assert!(phone.has("Really?") && phone.has("amount 0.5"));
    // A screen reader hears that nothing behind it can be reached.
    let mut nodes = phone.window.screen.nodes.values();
    assert!(nodes.any(|it| it.says.state == 32));
    // The phone's back closes the dialog and not the screen.
    phone.back();
    assert!(!phone.has("Really?") && phone.has("amount 0.5"));
    // So does a tap next to it, and one on it doesn't.
    phone.press("Ask", "");
    phone.press("Really?", "");
    assert!(phone.has("Really?"));
    let over = phone
        .live
        .views
        .parent(phone.live.views.parent(node_of(&phone, "Really?")).unwrap());
    let mut bytes = vec![1];
    bytes.extend(over.unwrap().to_le_bytes());
    bytes.extend([0; 8]);
    phone.live.deliver(&mut phone.said, &bytes).unwrap();
    phone.draw();
    assert!(!phone.has("Really?"));
}

#[test]
fn a_field_says_what_it_is_for() {
    let phone = Phone::new(
        r#"
        state name = ""
        fn go_in() { name = "in" }
        screen Home() {
          input(value: name, hint: "Name", purpose: .UserName) { new => name = new }
          input(value: name, hint: "Off", disabled: true, enter: .Next) { new => name = new }
          input(value: name, hint: "Password", secret: true, purpose: .Password, submit: go_in) { new => name = new }
          input(value: name, hint: "Pin", keyboard: .Number, secret: true, most: 4, enter: .Go, submit: go_in) { new => name = new }
          input(value: name, hint: "Message", capitals: true, corrects: false) { new => name = new }
        }
        fn main() { open(Home()) }
        "#,
    );
    let fields = phone.window.screen.nodes.values();
    let mut fields: Vec<_> = fields
        .filter_map(|it| match &it.content {
            Some(Content::Input(input)) => Some((it.place[1], input.clone())),
            _ => None,
        })
        .collect();
    fields.sort_by_key(|it| it.0);
    let of: Vec<_> = fields
        .iter()
        .map(|(_, it)| (it.kind, it.purpose, it.bits, it.most, it.enter))
        .collect();
    // The renderer sees both the requested action and whether the field can take focus.
    assert!(!fields[1].1.on);
    // The keyboard learns no name and no password. A field with a `submit` doesn't lead to the next one.
    assert_eq!(
        of,
        [
            (InputKind::Text, Purpose::UserName, 2, 0, Enter::Auto),
            (InputKind::Text, Purpose::Any, 0, 0, Enter::Next),
            (InputKind::Text, Purpose::Password, 3, 0, Enter::Done),
            (InputKind::Number, Purpose::Any, 1, 4, Enter::Go),
            (InputKind::Text, Purpose::Any, 6, 0, Enter::Auto),
        ]
    );
}

const MOVES: &str = r#"
state count = 0
state at = 0
state asks = false
fn lean(t: num) -> num { 40 * t * (1 - t) }
screen Home() {
  let where = scrolled()
  box(opacity: where.follow([0: 1, 120: 0]), rotate: 15) { text("Title") }
  box(scale: steps(400ms, [0: 0, 60: 1.2, 100: 1], again: count)) { text("{count}") }
  box(rotate: over(600ms, lean, repeat: true), move_x: 8) { text("Bell") }
  button("More") { count += 1 }
  button("Open") { asks = true }
  Inside(where)
  pager([10, 20, 30], at, new => { at = new }) { it => text("Page {it}") }
  text("at {at}")
  sheet(asks, () => { asks = false }) { text("A sheet") }
}
view Inside(where: Scrolled) {
  scroll(scroll: where) { text("Below") }
}
fn main() { open(Home()) }
"#;

/// The box around the node with this text.
fn around(phone: &Phone, what: &str) -> Shown {
    let screen = &phone.window.screen;
    let mut at = screen.nodes[&node_of(phone, what)].parent.unwrap();
    while screen.nodes[&at].follows.is_empty() && screen.nodes[&at].rest.is_none() {
        at = screen.nodes[&at]
            .parent
            .unwrap_or_else(|| panic!("{screen}"));
    }
    screen.nodes[&at].clone()
}

#[test]
fn a_track_follows_zero_until_a_scroll_uses_it_and_again_when_it_goes() {
    let mut phone = Phone::new(
        r#"
screen Home() {
  state shown = false
  let where = scrolled()
  column {
    box(opacity: where.follow([-100: 0, 100: 1])) { text("Title") }
    button("Toggle") { shown = !shown }
    if shown { scroll(height: 100, scroll: where) { space(500) } }
  }
}
fn main() { open(Home()) }
"#,
    );
    let at_zero = |phone: &Phone| {
        let title = around(phone, "Title");
        assert_eq!(title.follows[0].points, [[0.0, 0.5]]);
    };
    at_zero(&phone);
    phone.press("Toggle", "");
    let title = around(&phone, "Title");
    assert!(matches!(title.follows[0].along, Along::Scroll(_)));
    assert_eq!(title.follows[0].points, [[-100.0, 0.0], [100.0, 1.0]]);
    phone.press("Toggle", "");
    at_zero(&phone);
}

#[test]
fn what_moves_goes_to_the_renderer_as_points() {
    let mut phone = Phone::new(MOVES);
    let title = around(&phone, "Title");
    let below = phone.window.screen.nodes.iter();
    let scrolls = below.filter(|it| it.1.scroll.is_some_and(|it| !it.0));
    let [scroll] = scrolls.map(|it| *it.0).collect::<Vec<_>>()[..] else {
        panic!("{}", phone.window.screen);
    };
    // It's told in another view, and comes later.
    assert_eq!(title.follows[0].along, Along::Scroll(scroll));
    assert_eq!(title.follows[0].points, [[0.0, 1.0], [120.0, 0.0]]);
    assert_eq!(title.look.turn, 15.0);
    let count = around(&phone, "0");
    assert_eq!(count.follows[0].what, Changes::Scale);
    assert_eq!(count.follows[0].along, Along::Time(0));
    assert_eq!(
        count.follows[0].points,
        [[0.0, 0.0], [240.0, 1.2], [400.0, 1.0]]
    );
    let bell = around(&phone, "Bell");
    let points = &bell.follows[0].points;
    assert_eq!((points.len(), points[32]), (65, [300.0, 10.0]));
    assert!(bell.follows[0].again && bell.look.shift == [8.0, 0.0]);

    // The same track isn't sent again, and with another number it begins again.
    phone.press("More", "");
    assert_eq!(around(&phone, "1").follows[0].along, Along::Time(1));
    assert_eq!(around(&phone, "Bell").follows, bell.follows);
}

fn rests(phone: &mut Phone, what: &str, place: u16) {
    let screen = &phone.window.screen;
    let mut at = node_of(phone, what);
    while screen.nodes[&at].rest.is_none() {
        at = screen.nodes[&at].parent.expect("something that rests");
    }
    // The renderer is there already, and is told nothing about it.
    let node = phone.window.screen.nodes.get_mut(&at).unwrap();
    node.rest.as_mut().unwrap().1 = place;
    let mut event = vec![11];
    event.extend(at.to_le_bytes());
    event.extend(place.to_le_bytes());
    phone.live.deliver(&mut phone.said, &event).unwrap();
    phone.draw();
}

#[test]
fn a_tick_travels_with_the_places() {
    let source = MOVES.replace("at, new => { at = new }", "tick: count == 0");
    let mut phone = Phone::new(&source);
    assert!(around(&phone, "Page 10").tick);
    rests(&mut phone, "Page 10", 1);
    phone.press("More", "");
    let pager = around(&phone, "Page 10");
    assert!(!pager.tick);
    assert_eq!(pager.rest.unwrap().1, 1);

    assert!(!around(&Phone::new(PULLS), "One").tick);
    for args in ["tick: true", "place: 320, tick: true"] {
        let source = PULLS.replace("640])", &format!("640], {args})"));
        assert!(around(&Phone::new(&source), "One").tick);
    }
}

#[test]
fn pagers_and_drags_share_the_motion_table() {
    use drip_engine::layout::Motion;
    assert_eq!(around(&Phone::new(MOVES), "Page 10").settle, 0);
    for value in ["250ms", "spring(300, damping: 0.9)", "0ms"] {
        let pager = MOVES.replace(
            "at, new => { at = new })",
            &format!("at, new => {{ at = new }}, settle: {value})"),
        );
        let drag = PULLS.replace("640])", &format!("640], tick: true, settle: {value})"));
        for (source, label) in [(pager, "Page 10"), (drag, "One")] {
            let phone = Phone::new(&source);
            let node = around(&phone, label);
            assert_eq!(node.tick, label == "One");
            let motion = &phone.window.screen.motions[usize::from(node.settle) - 1];
            match motion {
                Motion::Time { ms, .. } => assert_eq!(format!("{ms}ms"), value),
                Motion::Spring { stiffness, damping } => {
                    assert!(value.starts_with("spring"));
                    assert_eq!(*stiffness, 300.0);
                    assert!((*damping - 1.8 * 300f32.sqrt()).abs() < 0.001);
                }
            }
        }
    }
}

#[test]
fn a_pager_leaves_room_for_its_neighbours() {
    let source = MOVES.replace(
        "at, new => { at = new })",
        "at, new => { at = new }, peek: 24, gap: 12)",
    );
    let mut phone = Phone::new(&source);
    let pager = around(&phone, "Page 10");
    assert_eq!(pager.rest, Some((vec![0.0, 340.0, 680.0], 0)));
    let mut rtl = Window::begins();
    rtl[39] = 1;
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    assert_eq!(around(&phone, "Page 10").rest.unwrap().1, 2);
    rests(&mut phone, "Page 10", 1);
    assert!(phone.has("at 1"));

    let alone = Phone::new(&source.replace("[10, 20, 30]", "[10]"));
    let node = &alone.window.screen.nodes[&node_of(&alone, "Page 10")];
    assert_eq!(node.place[0], 0);
    assert_eq!(node.place[2], 400);
}

const TURNED: &str = r#"
state at = 0
state said = ""
state opened = ""
view Day(n: int) {
  state count = 0
  on open { opened = "{opened} {n}" }
  if n == 3 { on back { said = "back" } }
  scroll(height: .fill) {
    button("Add {n}") { count += 1 }
    text("Day {n} has {count}")
    box(height: 5000) { text("Below {n}") }
  }
}
screen Home() {
  row { for to in [0, 1, 5, 25] { button("To {to}") { at = to } } }
  text("said {said}")
  text("opened{opened}")
  pager((0..30).map(it => it), at, new => { at = new }, height: 300) { n => Day(n) }
}
fn main() { open(Home()) }
"#;

impl Phone {
    /// Which days are in the tree.
    fn days(&self) -> Vec<usize> {
        let there = |n: &usize| self.has(&format!("Below {n}"));
        (0..30).filter(there).collect()
    }

    /// The pager has come to its page, or to this one.
    fn stands(&mut self, place: Option<u16>) {
        let mut nodes = self.window.screen.nodes.iter();
        let (id, rest) = nodes
            .find_map(|(id, it)| Some((*id, it.rest.clone().filter(|_| it.scroll.is_some())?)))
            .unwrap();
        let place = place.unwrap_or(rest.1);
        let event = [&[20][..], &id.to_le_bytes(), &place.to_le_bytes()].concat();
        self.live.deliver(&mut self.said, &event).unwrap();
        self.draw();
    }
}

#[test]
fn a_pager_with_a_height_makes_only_the_pages_near_it() {
    let mut phone = Phone::new(TURNED);
    assert_eq!(phone.days(), [0, 1]);
    rests(&mut phone, "Below 0", 1);
    assert_eq!(phone.days(), [0, 1, 2]);
    // What the finger left can still be seen, until it stands.
    rests(&mut phone, "Below 1", 2);
    assert_eq!(phone.days(), [0, 1, 2, 3]);
    phone.stands(None);
    assert_eq!(phone.days(), [1, 2, 3]);
    // Each began once, when it was first there.
    assert!(phone.has("opened 0 1 2 3"), "{}", phone.window.screen);
    // The height can come from a view around it, and it can come and go.
    let source = TURNED
        .replace("  pager(", "  Days(height: if tall { .fill } else { .Content })\n}\nstate tall = true\nview Days() {\n  pager(")
        .replace(", height: 300)", ")")
        .replace("  text(\"said", "  button(\"Tall\") { tall = !tall }\n  text(\"said");
    let mut phone = Phone::new(&source);
    assert_eq!(phone.days(), [0, 1]);
    phone.press("Tall", "");
    assert_eq!(phone.days().len(), 30);
    phone.press("Tall", "");
    assert_eq!(phone.days(), [0, 1]);
    // Without a height the tallest one counts, so all are there.
    let phone = Phone::new(&TURNED.replace(", height: 300)", ")"));
    assert_eq!(phone.days().len(), 30);
}

#[test]
fn a_page_fills_the_pager_and_a_short_one_is_in_its_middle() {
    let source = r#"
        screen Home() {
          pager([1, 2, 3], height: 300) { n =>
            if n == 1 { box(height: .fill, fill: #112233) { text("Full") } }
            if n == 2 { box(fill: #112233) { text("Short") } }
            if n == 3 { box(height: 200, fill: #112233) { text("Tall") } }
          }
        }
        fn main() { open(Home()) }
    "#;
    // How far down the box around this text begins, and how tall it is.
    let around = |phone: &Phone, what: &str| {
        let nodes = &phone.window.screen.nodes;
        let mut at = nodes[&node_of(phone, what)].parent;
        let tall = nodes[&at.unwrap()].place[3];
        let mut down = 0;
        while let Some(id) = at {
            down += nodes[&id].place[1];
            at = nodes[&id].parent;
        }
        [down, tall]
    };
    let phone = Phone::new(source);
    assert_eq!(around(&phone, "Full"), [0, 300], "{}", phone.window.screen);
    assert_eq!(around(&phone, "Short"), [140, 20]);
    // Without a height it's as tall as the tallest page.
    let phone = Phone::new(&source.replace(", height: 300)", ")"));
    assert_eq!(around(&phone, "Full"), [0, 200], "{}", phone.window.screen);
    assert_eq!(around(&phone, "Short"), [90, 20]);
    assert_eq!(around(&phone, "Tall"), [0, 200]);
}

#[test]
fn a_jump_makes_the_pages_on_its_way() {
    let mut phone = Phone::new(TURNED);
    phone.press("To 5", "");
    assert_eq!(phone.days(), [0, 1, 2, 3, 4, 5, 6]);
    // The end of a turn before that says nothing about this one.
    phone.stands(Some(0));
    assert_eq!(phone.days(), [0, 1, 2, 3, 4, 5, 6]);
    phone.stands(None);
    assert_eq!(phone.days(), [4, 5, 6]);
    // A long one begins close to its goal, and what the others hold isn't made.
    phone.press("To 25", "");
    assert_eq!(phone.days(), (17..=26).collect::<Vec<_>>());
    phone.stands(None);
    assert_eq!(phone.days(), [24, 25, 26]);
    phone.press("To 0", "");
    assert_eq!(phone.days(), (0..=8).collect::<Vec<_>>());
    // Back in the middle of it.
    phone.press("To 5", "");
    phone.stands(None);
    assert_eq!(phone.days(), [4, 5, 6]);
    // A finger that never lets it stand doesn't fill the tree.
    for n in 6..25 {
        rests(&mut phone, &format!("Below {}", n - 1), n);
    }
    assert_eq!(phone.days(), (16..=25).collect::<Vec<_>>());
}

#[test]
fn a_page_that_was_away_is_as_it_was() {
    let mut phone = Phone::new(TURNED);
    phone.press("Add 0", "");
    let scroll = |phone: &Phone| {
        let nodes = &phone.window.screen.nodes;
        let mut at = node_of(phone, "Below 0");
        while !nodes[&at].scroll.is_some_and(|it| !it.0) {
            at = nodes[&at].parent.unwrap();
        }
        at
    };
    let id = scroll(&phone);
    let event = [
        &[4][..],
        &id.to_le_bytes(),
        &0i32.to_le_bytes(),
        &350i32.to_le_bytes(),
    ]
    .concat();
    phone.live.deliver(&mut phone.said, &event).unwrap();
    phone.press("To 25", "");
    phone.stands(None);
    assert!(!phone.has("Day 0 has 1"));
    phone.press("To 0", "");
    phone.stands(None);
    assert!(phone.has("Day 0 has 1"), "{}", phone.window.screen);
    assert_eq!(phone.window.screen.nodes[&scroll(&phone)].scrolled[1], 350);
    // It didn't begin a second time.
    let opened = phone.window.screen.to_string();
    assert!(!opened.contains("opened 0 1 0") && opened.matches("opened 0 ").count() == 1);
    // A renderer that begins again gets only what can be seen.
    phone.press("To 5", "");
    phone.live.begin_again();
    phone.window = Window::default();
    let begins = Window::begins();
    phone.live.deliver(&mut phone.said, &begins).unwrap();
    phone.draw();
    assert_eq!(phone.days(), [4, 5, 6]);
}

#[test]
fn a_page_that_is_away_hears_no_back() {
    let mut phone = Phone::new(TURNED);
    let back = |phone: &mut Phone| {
        phone.live.deliver(&mut phone.said, &[8]).unwrap();
        phone.draw();
    };
    // Day 3 is made on the way and then away again.
    phone.press("To 5", "");
    phone.press("To 25", "");
    phone.stands(None);
    assert!(!phone.window.screen.takes_back);
    phone.press("To 1", "");
    phone.press("To 5", "");
    rests(&mut phone, "Below 5", 3);
    assert!(phone.window.screen.takes_back);
    back(&mut phone);
    assert!(phone.has("said back"), "{}", phone.window.screen);
}

#[test]
fn a_shared_part_flies_from_the_page_that_is_left() {
    // Only the open page has keys, and what loses its key is another part.
    let source = r#"
        state at = 0
        view Part(key: text) {
          for _ in [key] { box(shared: key, transition: 300ms, width: 40, height: 40) { } }
        }
        view Day(n: int, open: bool) {
          column(width: .fill, height: .fill) {
            text("Below {n}")
            Part(if open { "a" } else { "" })
            Part(if open { "b" } else { "" })
          }
        }
        screen Home() {
          row { for to in [0, 1, 5, 25] { button("To {to}") { at = to } } }
          pager((0..30).map(it => it), at, new => { at = new }, height: 300) { n => Day(n, open: n == at) }
        }
        fn main() { open(Home()) }
    "#;
    let mut phone = Phone::new(source);
    let moves = Window::event(false, true);
    phone.live.deliver(&mut phone.said, &moves).unwrap();
    phone.draw();
    // Beside it, a few pages on, and so far away that the one that is left isn't there any more. Each page is new or was away.
    for to in [1, 5, 25, 0, 25, 5, 0] {
        phone.press(&format!("To {to}"), "");
        assert_eq!(phone.window.screen.shared.len(), 2, "to {to}");
        phone.stands(None);
    }
}

/// `gap` stands between full-width pages without `peek`; with `peek` it keeps the room for neighbours as it was.
#[test]
fn a_pager_gap_stands_between_pages_without_peek() {
    let source = MOVES.replace(
        "at, new => { at = new })",
        "at, new => { at = new }, gap: 12)",
    );
    let place = |phone: &Phone, what: &str| {
        phone
            .window
            .parts()
            .into_iter()
            .rev()
            .find(|it| it.text.as_ref().is_some_and(|it| it.1 == what))
            .unwrap()
            .place
    };
    let mut phone = Phone::new(&source);
    let pager = around(&phone, "Page 10");
    assert_eq!(pager.rest, Some((vec![0.0, 412.0, 824.0], 0)));
    let first = place(&phone, "Page 10");
    assert_eq!((first[0], first[2]), (0, 400));
    let last = place(&phone, "Page 30");
    assert_eq!((last[0], last[2]), (824, 400));
    // From right to left the pages keep their places, with the last at the start.
    let mut rtl = Window::begins();
    rtl[39] = 1;
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    let pager = around(&phone, "Page 10");
    assert_eq!(pager.rest, Some((vec![0.0, 412.0, 824.0], 2)));
    // A lone page is as wide as the pager and has one place.
    let alone = Phone::new(&source.replace("[10, 20, 30]", "[10]"));
    assert_eq!(around(&alone, "Page 10").rest, Some((vec![0.0], 0)));
    let page = place(&alone, "Page 10");
    assert_eq!((page[0], page[2]), (0, 400));
    // With `peek`, the page width and places stay the same.
    let source = MOVES.replace(
        "at, new => { at = new })",
        "at, new => { at = new }, peek: 24, gap: 12)",
    );
    let phone = Phone::new(&source);
    let pager = around(&phone, "Page 10");
    assert_eq!(pager.rest, Some((vec![0.0, 340.0, 680.0], 0)));
    let page = place(&phone, "Page 10");
    assert_eq!((page[0], page[2]), (36, 328));
}

#[test]
fn a_pager_with_a_height_makes_pages_near_a_gap() {
    let source = TURNED.replace(", height: 300)", ", height: 300, gap: 12)");
    let mut phone = Phone::new(&source);
    assert_eq!(phone.days(), [0, 1]);
    rests(&mut phone, "Below 0", 1);
    assert_eq!(phone.days(), [0, 1, 2]);
    rests(&mut phone, "Below 1", 2);
    assert_eq!(phone.days(), [0, 1, 2, 3]);
    phone.stands(None);
    assert_eq!(phone.days(), [1, 2, 3]);
}

#[test]
fn pages_that_peek_have_one_more_beside_them() {
    let source = TURNED.replace(", height: 300)", ", height: 300, peek: 24, gap: 12)");
    let mut phone = Phone::new(&source);
    assert_eq!(phone.days(), [0, 1, 2]);
    rests(&mut phone, "Below 0", 2);
    phone.stands(None);
    assert_eq!(phone.days(), [0, 1, 2, 3, 4]);
}

#[test]
fn a_pager_can_settle_on_the_same_page_before_turning() {
    let mut phone = Phone::new(MOVES);
    rests(&mut phone, "Page 10", 0);
    assert!(phone.has("at 0"));
    rests(&mut phone, "Page 10", 1);
    assert!(phone.has("at 1"));
}

#[test]
fn a_pager_says_where_it_is() {
    let mut phone = Phone::new(MOVES);
    let pager = around(&phone, "Page 10");
    assert_eq!(pager.rest, Some((vec![0.0, 400.0, 800.0], 0)));
    // It is told once where it came to rest, and no script runs before that.
    let drawn = phone.live.views.drawn;
    rests(&mut phone, "Page 10", 2);
    assert!(phone.has("at 2"));
    // The screen that has the number, and the pager that gets it.
    assert_eq!(phone.live.views.drawn, drawn + 2);
    // Drawing something else leaves it there.
    phone.press("More", "");
    assert!(phone.has("at 2"));
}

#[test]
fn a_finger_pulls_a_sheet_away() {
    let mut phone = Phone::new(MOVES);
    phone.press("Open", "");
    let sheet = around(&phone, "A sheet");
    let (places, at) = sheet.rest.clone().unwrap();
    assert_eq!((places, at), (vec![0.0, sheet.place[3] as f32], 0));
    assert_eq!(
        sheet.hears,
        hears::TAP | hears::DRAG_DOWN | hears::AFTER_SCROLLS
    );
    // Back where it was.
    rests(&mut phone, "A sheet", 0);
    assert!(phone.has("A sheet"));
    rests(&mut phone, "A sheet", 1);
    assert!(!phone.has("A sheet"), "{}", phone.window.screen);

    // One that doesn't close comes back.
    let stays = MOVES.replace("() => { asks = false }", "() => { count += 1 }");
    let mut phone = Phone::new(&stays);
    phone.press("Open", "");
    rests(&mut phone, "A sheet", 1);
    assert!(phone.has("1"));
    assert_eq!(around(&phone, "A sheet").rest.unwrap().1, 0);
}

const PULLS: &str = r#"
state said = ""
behavior Pull(name: text) {
  let drag = drag(.Down, rest: [0, 320, 640])
  look { move_y: drag.y  opacity: drag.follow([0: 1, 640: 0.6]) }
  on drag.end { place => said = "{name} at {place} and {drag.y}" }
}
behavior Swipe() {
  let drag = drag(.Across)
  look { move_x: drag.x  rotate: drag.x }
  on drag.end { by => said = "went {by}" }
}
screen Home() {
  card {
    Pull("first")
    text("One")
  }
  card {
    Pull("second")
    text("Two")
  }
  card {
    Swipe()
    text("Three")
  }
  button("More") { said = "more" }
  text("said {said}")
}
fn main() { open(Home()) }
"#;

#[test]
fn a_part_follows_its_finger_without_a_script() {
    let mut phone = Phone::new(PULLS);
    let of = |phone: &Phone, what: &str| {
        let mut at = node_of(phone, what);
        while phone.window.screen.nodes[&at].follows.is_empty() {
            at = phone.window.screen.nodes[&at].parent.unwrap();
        }
        at
    };
    let (one, two, three) = (of(&phone, "One"), of(&phone, "Two"), of(&phone, "Three"));
    // Each card follows its own finger, though both have the same behaviour.
    for card in [one, two] {
        let shown = &phone.window.screen.nodes[&card];
        assert!(
            shown
                .follows
                .iter()
                .all(|it| it.along == Along::FingerDown(card))
        );
        let faded = shown.follows.iter().find(|it| it.what == Changes::Opacity);
        assert_eq!(faded.unwrap().points, [[0.0, 1.0], [640.0, 0.6]]);
        assert_eq!(shown.rest, Some((vec![0.0, 320.0, 640.0], 0)));
        assert_eq!(shown.hears, hears::DRAG_DOWN | hears::AFTER_SCROLLS);
    }
    assert!(
        phone.window.screen.nodes[&three]
            .follows
            .iter()
            .all(|it| it.along == Along::FingerAcross(three))
    );
    assert_eq!(phone.window.screen.nodes[&three].hears, hears::DRAG_ACROSS);

    // The finger moves, and nothing is drawn.
    let drawn = phone.live.views.drawn;
    phone.drag(two, 0, [0.0, 0.0]);
    phone.drag(two, 1, [0.0, 200.0]);
    phone.drag(two, 2, [0.0, 300.0]);
    assert_eq!(phone.live.views.drawn, drawn);
    assert!(phone.has("said "));
    rests(&mut phone, "Two", 1);
    assert!(
        phone.has("said second at 320 and 320"),
        "{}",
        phone.window.screen
    );
    // Drawing something else leaves it there.
    phone.press("More", "");
    assert_eq!(phone.window.screen.nodes[&two].rest.as_ref().unwrap().1, 1);
    // Without places the end is where the finger was.
    phone.drag(three, 0, [0.0, 0.0]);
    phone.drag(three, 2, [50.0, 0.0]);
    assert!(phone.has("said went 50"), "{}", phone.window.screen);
}

/// Otherwise a tap that is meant for a tab would hit the toast.
#[test]
fn a_toast_stands_above_a_bar() {
    let mut phone = Phone::new(
        r#"
        state at = 0
        state bar = true
        screen Home() {
          column(height: .fill, width: .fill) {
            column(height: .fill) {
              button("Save") { toast("Saved") }
              button("Without") { bar = false }
            }
            if bar { tab_bar(["One", "Two"], at) { new => at = new } }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let window = |keyboard: i32| {
        let mut event = Window::begins();
        // After the size, the unit, the font and four edges, of which the last is what the phone's bar takes.
        event[29..33].copy_from_slice(&24i32.to_le_bytes());
        event[33..37].copy_from_slice(&keyboard.to_le_bytes());
        event
    };
    let edges = |phone: &Phone, what: &str| {
        let mut at = Some(node_of(phone, what));
        let height = phone.window.screen.nodes[&at.unwrap()].place[3];
        let mut top = 0;
        while let Some(id) = at {
            top += phone.window.screen.nodes[&id].place[1];
            at = phone.window.screen.nodes[&id].parent;
        }
        (top, top + height)
    };
    phone.live.deliver(&mut phone.said, &window(0)).unwrap();
    phone.press("Save", "");
    let (toast, tabs) = (edges(&phone, "Saved"), edges(&phone, "One"));
    assert!(tabs.1 <= 800 - 24, "{}", phone.window.screen);
    assert!(toast.1 < tabs.0, "{}", phone.window.screen);
    // The keyboard pushes both up.
    phone.live.deliver(&mut phone.said, &window(300)).unwrap();
    phone.draw();
    let (toast, tabs) = (edges(&phone, "Saved"), edges(&phone, "One"));
    assert!(toast.1 < tabs.0 && tabs.1 <= 500, "{}", phone.window.screen);
    // Without a bar it goes to the bottom.
    phone.live.deliver(&mut phone.said, &window(0)).unwrap();
    phone.press("Without", "");
    let toast = edges(&phone, "Saved");
    assert!((700..776).contains(&toast.1), "{}", phone.window.screen);
}

/// As with a `dialog`, the theme that counts then says of which parts it's made.
#[test]
fn a_theme_builds_the_toast_anew() {
    let mut phone = Phone::new(
        r#"
        theme Base { }
        theme Loud from Base {
          view toast_shown(message: text) {
            row(.toast) { says(.None, message, live: true)  text("({message})") }
          }
        }
        state loud = false
        screen Home() {
          button("Save") { toast("Saved") }
          button("Loud") { Theme.use(Loud) }
        }
        fn main() { open(Home()) }
        "#,
    );
    phone.press("Save", "");
    assert!(phone.has("Saved") && !phone.has("(Saved)"));
    phone.press("Loud", "");
    phone.press("Save", "");
    assert!(phone.has("(Saved)"), "{}", phone.window.screen);
    let said = phone
        .window
        .screen
        .nodes
        .values()
        .any(|it| it.says.label == "Saved");
    assert!(said, "{}", phone.window.screen);
}

/// Below its button, above it at the bottom, at the other end near an edge, and never behind the keyboard or a bar.
#[test]
fn a_popover_lies_next_to_the_part_before_it() {
    let mut phone = Phone::new(
        r#"
        state shown = 0
        fn close() { shown = 0 }
        view More(at: int, name: text) {
          button(name) { shown = at }
          popover(shown == at, close) {
            text("About {name}")
            button("Good {name}") { close() }
          }
        }
        screen Home() {
          column(height: .fill, width: .fill, justify: .between) {
            row(width: .fill, justify: .between) {
              More(1, "a")
              text("title")
              More(2, "b")
            }
            scroll(height: 200) {
              space(300)
              More(3, "c")
              space(300)
            }
            More(4, "d")
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let window = |edges: [i32; 5], right_to_left: bool| {
        let mut event = Window::begins();
        for (at, edge) in edges.iter().enumerate() {
            event[17 + 4 * at..21 + 4 * at].copy_from_slice(&edge.to_le_bytes());
        }
        event[39] = right_to_left.into();
        event
    };
    // Left, top, right and bottom of what holds this text and takes taps.
    let place = |phone: &Phone, what: &str| {
        let part = phone.window.parts().into_iter().rev();
        let mut around = part.filter(|it| it.text.as_ref().is_some_and(|it| it.1 == what));
        let [x, y, width, height] = around.next().expect(what).place;
        [x, y, x + width, y + height]
    };
    let panel = |phone: &Phone| {
        let screen = &phone.window.screen;
        let over = *screen.nodes[&0].kids.last().unwrap();
        let [x, y, width, height] = screen.nodes[&screen.nodes[&over].kids[0]].place;
        [x, y, x + width, y + height]
    };
    for right_to_left in [false, true] {
        let edges = [0, 30, 0, 24, 0];
        let event = window(edges, right_to_left);
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw();
        // The first button is at the start, and the second one at the end.
        let (first, second) = if right_to_left {
            ("b", "a")
        } else {
            ("a", "b")
        };
        phone.press(first, "");
        let (own, button) = (panel(&phone), place(&phone, first));
        assert_eq!(own[1], button[3] + 4, "{}", phone.window.screen);
        assert_eq!(own[0], button[0].max(8), "{}", phone.window.screen);
        phone.press(&format!("Good {first}"), "");
        phone.press(second, "");
        let (own, button) = (panel(&phone), place(&phone, second));
        assert_eq!(own[1], button[3] + 4, "{}", phone.window.screen);
        assert_eq!(own[2], button[2].min(400 - 8), "{}", phone.window.screen);
        phone.press(&format!("Good {second}"), "");
        // There is no room below it.
        phone.press("d", "");
        let (own, button) = (panel(&phone), place(&phone, "d"));
        assert_eq!(own[3], button[1] - 4, "{}", phone.window.screen);
        // The keyboard comes. The page gets shorter, and the button goes up with it.
        let event = window([0, 30, 0, 24, 400], right_to_left);
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw();
        let (own, button) = (panel(&phone), place(&phone, "d"));
        assert!(button[3] <= 400, "{}", phone.window.screen);
        assert_eq!(own[3], button[1] - 4, "{}", phone.window.screen);
        // With hardly any room, all of it can still be seen.
        let event = window([0, 30, 0, 24, 620], right_to_left);
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw();
        let own = panel(&phone);
        assert!(
            own[1] >= 38 && own[3] <= 180 - 8,
            "{own:?} {}",
            phone.window.screen
        );
        phone.press("Good d", "");
        let event = window(edges, right_to_left);
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw();
    }
    // In a scroll, it's where the renderer says that this is.
    let mut nodes = phone.window.screen.nodes.iter();
    let scroll = *nodes.find(|it| it.1.scroll.is_some()).unwrap().0;
    let mut event = vec![4];
    for number in [scroll as i32, 0, 200] {
        event.extend(number.to_le_bytes());
    }
    phone.live.deliver(&mut phone.said, &event).unwrap();
    phone.window.screen.nodes.get_mut(&scroll).unwrap().scrolled = [0, 200];
    phone.press("c", "");
    let (own, button) = (panel(&phone), place(&phone, "c"));
    assert_eq!(own[1], button[3] + 4, "{}", phone.window.screen);
}

/// `edge` and `offset` move the distances from the edges and from the part, for a popover and for `above(beside: true)`.
#[test]
fn a_popover_keeps_the_distances_it_is_told() {
    for opener in [
        "popover(shown, close, edge: 24, offset: 12) { text(\"Body\") }",
        "if shown { above(close, beside: true, edge: 24, offset: 12) { box { tap { }  text(\"Body\") } } }",
    ] {
        let mut phone = Phone::new(&format!(
            r#"
            state shown = false
            fn close() {{ shown = false }}
            screen Home() {{
              column(width: .fill, height: .fill) {{
                button("Open") {{ shown = true }}
                {opener}
              }}
            }}
            fn main() {{ open(Home()) }}
            "#
        ));
        phone.press("Open", "");
        let place = |phone: &Phone, what: &str| {
            let part = phone.window.parts().into_iter().rev();
            let mut around = part.filter(|it| it.text.as_ref().is_some_and(|it| it.1 == what));
            let [x, y, width, height] = around.next().expect(what).place;
            [x, y, x + width, y + height]
        };
        let panel = |phone: &Phone| {
            let screen = &phone.window.screen;
            let over = *screen.nodes[&0].kids.last().unwrap();
            let [x, y, width, height] = screen.nodes[&screen.nodes[&over].kids[0]].place;
            [x, y, x + width, y + height]
        };
        let (own, button) = (panel(&phone), place(&phone, "Open"));
        assert_eq!(own[1], button[3] + 12, "{opener}\n{}", phone.window.screen);
        assert_eq!(own[0], 24, "{opener}\n{}", phone.window.screen);
    }
}

/// The words go to what gets the finger.
#[test]
fn a_tooltip_belongs_to_the_button_inside() {
    let mut phone = Phone::new(
        r#"
        state gone = 0
        state words = "Remove"
        screen Home() {
          tooltip(words) { box { tap { gone += 1 }  icon("bin") } }
          tooltip("Signal") { icon("bars") }
          text("{gone} gone")
          button("Undo") { words = "Remove again" }
        }
        fn main() { open(Home()) }
        "#,
    );
    let tips = |phone: &Phone| {
        let nodes = phone.window.screen.nodes.values();
        let tips = nodes.filter(|it| !it.tip.is_empty());
        let mut tips: Vec<_> = tips.map(|it| (it.tip.clone(), it.hears)).collect();
        tips.sort();
        tips
    };
    assert_eq!(tips(&phone), [("Remove".into(), 1), ("Signal".into(), 0)]);
    // A button with only an icon has no other name.
    phone.press("Remove", "");
    phone.press("Undo", "");
    assert_eq!(tips(&phone)[0], ("Remove again".into(), 1));
    phone.press("Remove again", "");
    assert!(phone.window.shows("2 gone"));
}

/// The node with this text.
fn node_of(phone: &Phone, what: &str) -> u32 {
    let mut nodes = phone.window.screen.nodes.iter();
    let is = |node: &Shown| match &node.content {
        Some(Content::Text(it)) => it.pieces.iter().map(|it| &*it.text).collect::<String>() == what,
        _ => false,
    };
    *nodes.find(|it| is(it.1)).expect("a text").0
}

#[test]
fn a_look_for_a_view_of_ones_own() {
    let mut phone = Phone::new(KIT);
    let (_, plain) = lines(&phone, "plain");
    assert_eq!(plain, "fill=#ff112233");
    let width = |phone: &Phone, text| {
        let parent = phone.window.screen.nodes[&node_of(phone, text)].parent;
        phone.window.screen.nodes[&parent.unwrap()].place[2]
    };
    assert_eq!(width(&phone, "wide"), 400);
    // Nothing hears a tap on the button that is off.
    let hears = |phone: &Phone| line(phone, "says=\"Send\"").contains("hears");
    assert!(!hears(&phone), "{}", phone.window.screen);
    let top = |phone: &Phone, text| {
        let node = &phone.window.screen.nodes[&node_of(phone, text)];
        node.place[1]
    };
    assert_eq!(top(&phone, "left"), top(&phone, "right"));
    phone.press("Allow", "");
    assert!(hears(&phone), "{}", phone.window.screen);
    // Another number of columns, in the same grid.
    assert!(top(&phone, "left") < top(&phone, "right"));
    line(&phone, "icons/bell.png");
}

const MOVING: &str = r#"
state names = ["Ada", "Bob", "Cid"]
state open = false
state notes = 0
look card.note { enter: .Fade  exit: .Grow  transition: 300ms }
look box.row { enter: .Slide  exit: .Slide }
screen Home() {
  button("Note") { notes += 1 }
  button("Clear") { notes = 0 }
  button("Less") { names = names.filter { it => it != "Bob" } }
  button("More") { names.push("Dan") }
  if notes > 0 { card(.note) { text("note {notes}") } }
  list(names) { name => box(.row) { text(name) } }
}
fn main() { go(Home()) }
"#;

impl Phone {
    /// The same app on a phone that has motion.
    fn moving(text: &str) -> Phone {
        let mut phone = Phone::new(text);
        let window = Window::event(false, true);
        phone.live.deliver(&mut phone.said, &window).unwrap();
        phone.draw();
        phone
    }
}

/// A row that gets another place is the same row there: its state, its field, and nothing is drawn again.
#[test]
fn a_row_that_moves_is_not_made_again() {
    let mut phone = Phone::new(
        r#"
        type Stop { key id: int, name: text }
        fn some(from: int, to: int) -> [Stop] {
          var all: [Stop] = []
          for i in from..to { all.push(Stop { id: i, name: "stop {i}" }) }
          return all
        }
        state stops = some(1, 31)
        look card.row { transition: 300ms  height: 40  pad: 0 }
        view Row(stop: Stop) {
          state taps = 0
          card(.row) {
            button("{stop.name} has {taps}") { taps += 1 }
          }
        }
        fn move(from: int, to: int) {
          let one = stops[from]
          stops.remove(from)
          stops.insert(to, one)
        }
        screen Home() {
          row {
            button("up") { move(5, 1) }
            button("down") { move(0, 4) }
            button("away") { move(2, 25) }
            button("back") { move(25, 0) }
            button("turn") { stops = stops.reverse() }
            button("other") { stops = [stops[1], Stop { id: 90, name: "new" }, stops[0], stops[4], stops[3]] }
          }
          list(stops) { stop => Row(stop) }
        }
        fn main() { open(Home()) }
        "#,
    );
    // The names of the rows from top to bottom, and the node of each button.
    let rows = |phone: &Phone| {
        let all = phone.window.parts().into_iter().filter(|it| !it.away);
        let named = all.filter_map(|it| Some((it.text.clone()?.1, it.node, it.place[1])));
        let mut rows: Vec<_> = named.filter(|it| it.0.contains(" has ")).collect();
        rows.sort_by_key(|it| it.2);
        rows.dedup_by(|a, b| a.0 == b.0);
        rows
    };
    let names = |phone: &Phone, count: usize| {
        let names = rows(phone).into_iter().map(|it| it.0.replace("stop ", ""));
        let names: Vec<_> = names.take(count).collect();
        names.join(", ")
    };
    phone.press("stop 6 has 0", "");
    assert_eq!(names(&phone, 3), "1 has 0, 2 has 0, 3 has 0");
    let drawn = |phone: &mut Phone, what: &str| {
        let before: std::collections::HashMap<_, _> =
            rows(phone).into_iter().map(|it| (it.0, it.1)).collect();
        let (seen, drawn) = (before.len(), phone.press(what, ""));
        let now = rows(phone);
        let kept = now.iter().filter(|it| before.get(&it.0) == Some(&it.1));
        (seen - kept.count(), drawn)
    };
    // The screen itself is drawn, because it reads the list. All rows that could be seen are the same nodes, and none is drawn.
    assert_eq!(drawn(&mut phone, "up"), (0, 1), "{}", phone.window.screen);
    assert_eq!(
        names(&phone, 7),
        "1 has 0, 6 has 1, 2 has 0, 3 has 0, 4 has 0, 5 has 0, 7 has 0"
    );
    assert_eq!(drawn(&mut phone, "down"), (0, 1));
    assert_eq!(
        names(&phone, 6),
        "6 has 1, 2 has 0, 3 has 0, 4 has 0, 1 has 0, 5 has 0"
    );
    // One that goes where nobody can see it is taken out, and comes back with its state.
    phone.press("stop 3 has 0", "");
    drawn(&mut phone, "away");
    assert!(!names(&phone, 30).contains("3 has 1"));
    drawn(&mut phone, "back");
    assert_eq!(names(&phone, 4), "3 has 1, 6 has 1, 2 has 0, 4 has 0");
    drawn(&mut phone, "turn");
    drawn(&mut phone, "turn");
    assert_eq!(names(&phone, 4), "3 has 1, 6 has 1, 2 has 0, 4 has 0");
    // With one that comes and many that go.
    drawn(&mut phone, "other");
    assert_eq!(
        names(&phone, 9),
        "6 has 1, new has 0, 3 has 1, 1 has 0, 4 has 0"
    );
}

#[test]
fn a_fill_can_run_into_another_colour() {
    let phone = Phone::new(
        r#"
        look card.hero { fill: #112233  gradient: #445566  gradient_angle: 90 }
        screen Home() {
          card(.hero) { text("a") }
          card(gradient: .accent) { text("b") }
        }
        fn main() { open(Home()) }
        "#,
    );
    let screen = phone.window.screen.to_string();
    assert!(
        screen.contains("fill=#ff112233 gradient=#ff445566"),
        "{screen}"
    );
}

/// A field, a button that the Tab key reached, and what is around them.
#[test]
fn a_look_can_depend_on_the_focus() {
    let mut phone = Phone::new(
        r#"
        look row.search { focused { border: 2 } }
        look button { focused { border: 3 } }
        look card.item { focused { border: 4 } }
        look column.page { focused { border: 5 } }
        look input { border: 1  focused { border: 6 } }
        state name = ""
        view Inside() { button("Far") { log("far") } }
        screen Home() {
          column(.page) {
            row(.search) {
              text("Find")
              input(value: name) { new => name = new }
            }
            card(.item) {
              tap { log("card") }
              button("Near") { log("near") }
              Inside()
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let borders = |phone: &Phone| {
        let screen = &phone.window.screen;
        let mut borders: Vec<i32> = screen
            .nodes
            .values()
            .map(|it| it.look.border as i32)
            .collect();
        borders.retain(|it| *it > 1);
        borders.sort();
        borders
    };
    let find = |phone: &Phone, what: &dyn Fn(&Shown) -> bool| {
        let mut nodes = phone.window.screen.nodes.iter();
        *nodes.find(|it| what(it.1)).unwrap().0
    };
    let focus = |phone: &mut Phone, node: u32, on: bool| {
        let mut event = vec![7];
        event.extend(node.to_le_bytes());
        event.push(on.into());
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw()
    };
    assert_eq!(borders(&phone), []);
    let field = find(&phone, &|it| matches!(it.content, Some(Content::Input(_))));
    focus(&mut phone, field, true);
    assert_eq!(borders(&phone), [2, 5, 6]);
    let button =
        |phone: &Phone, what: &str| find(phone, &|it| it.hears != 0 && it.says.label == what);
    // The next one has it before the last one lost it. A card with a tap of its own isn't meant, and a button in it is.
    let far = button(&phone, "Far");
    focus(&mut phone, far, true);
    focus(&mut phone, field, false);
    assert_eq!(borders(&phone), [3]);
    focus(&mut phone, far, false);
    assert_eq!(borders(&phone), []);
}

/// Each theme can build a view in its own way, with its own state. The rest of the screen stays.
#[test]
fn a_theme_can_build_a_view() {
    let mut phone = Phone::new(
        r#"
        theme Base { colors { page: #FFFFFF  ink: #000000 } }
        theme Paper from Base {
          view Bar(name: text) {
            state taps = 10
            button("paper {name} {taps}") { taps += 1 }
          }
          view Both<T>(item: T, shown: (T) -> text) { text("paper of {shown(item)}") }
        }
        theme Old from Paper { colors { page: #EEEEEE } }
        theme Plainer from Base {
          view Bar(name: text) { text("plainer {name}") }
        }
        view Bar(name: text) {
          state taps = 0
          button("bar {name} {taps}") { taps += 1 }
        }
        view Both<T>(item: T, shown: (T) -> text) { text("both {shown(item)}") }
        view Beside() {
          state taps = 0
          button("beside {taps}") { taps += 1 }
        }
        state name = "one"
        state inside = true
        screen Home() {
          text("first")
          Bar(name)
          Beside()
          Both(7) { n => "{n + 1}" }
          Both("a") { a => a }
          themed(if inside { Plainer } else { Base }) { Bar("inside") }
          row {
            button("=paper") { Theme.use(Paper) }
            button("=old") { Theme.use(Old) }
            button("=base") { Theme.use(Base) }
            button("=other") { inside = false }
            button("=two") { name = "two" }
          }
          list([1]) { n => Bar("row {n}") }
        }
        fn main() { open(Home()) }
        "#,
    );
    let texts = |phone: &Phone| {
        let all = phone.window.parts().into_iter().filter(|it| !it.away);
        let named = all.filter_map(|it| Some((it.place[1], it.text.clone()?.1)));
        let mut named: Vec<_> = named.filter(|it| !it.1.starts_with('=')).collect();
        named.sort_by_key(|it| it.0);
        named.dedup();
        let named: Vec<_> = named.into_iter().map(|it| it.1).collect();
        named.join(", ")
    };
    phone.press("bar one 0", "");
    phone.press("beside 0", "");
    assert_eq!(
        texts(&phone),
        "first, bar one 1, beside 1, both 8, both a, plainer inside, bar row 1 0"
    );
    phone.press("=paper", "");
    assert_eq!(
        texts(&phone),
        "first, paper one 10, beside 1, paper of 8, paper of a, plainer inside, paper row 1 10"
    );
    phone.press("paper one 10", "");
    phone.press("=two", "");
    // Made from the one that builds it, and so it's the same view with its state.
    phone.press("=old", "");
    phone.press("=other", "");
    assert_eq!(
        texts(&phone),
        "first, paper two 11, beside 1, paper of 8, paper of a, bar inside 0, paper row 1 10"
    );
    phone.press("=base", "");
    assert_eq!(
        texts(&phone),
        "first, bar two 0, beside 1, both 8, both a, bar inside 0, bar row 1 0"
    );
}

/// A theme that the user made: it's saved, sent and read again, and never stops the app.
#[test]
fn a_theme_can_be_changed_and_saved() {
    let mut phone = Phone::new(
        r#"
        theme Base {
          colors { page: #FFFFFF  ink: #000000  accent: #0000AA }
          dark { page: #111111 }
          space { small: 8 }
          corners { card: 10 }
          fonts { body: font("Sans", 16) }
        }
        look box.item { fill: .accent  pad: .small  corners: .card }
        look box.fixed { fill: #123456  pad: 8  corners: 10 }
        theme Paper from Base { colors { accent: #00BB00 } }
        saved mine: Theme = Base
        state same = false
        fn put(theme: Theme) {
          mine = theme
          mine.use()
        }
        view Items() {
          box(.item) { text("item") }
          box(.fixed) { text("fixed") }
        }
        screen Home() {
          Items()
          themed(mine.with(font_scale: 2)) { Items() }
          row {
            button("=red") { put(Base.with(colors: ["accent": #FF0000], space_scale: 2)) }
            button("=more") { put(mine.with(corner_scale: 1.5, space_scale: 0.5, dark: ["page": #222222])) }
            button("=paper") { put(Paper) }
            button("=bad") { Theme.use(Theme("main.Gone\nlight accent=658188\nlight no name=1\nspace=-3\nfonts=nan\nwhat")) }
            button("=grow") { put(mine.with(font_scale: 1.01, space_scale: 1)) }
            button("=back") { put(Base) }
            button("=same") { same = mine == Base.with(space_scale: 2).with(space_scale: 0.5) }
            button("equal {same}") { }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // Of each box with a look: its colour, its corners, and how much room is around its text. Then the size of the letters.
    let boxes = |phone: &Phone| {
        let screen = &phone.window.screen;
        let color = |color: Color| match color {
            Color::Is(color) => color & 0xff_ffff,
            Color::Named(at) => screen.colors[at as usize] & 0xff_ffff,
            Color::Shader(idx) => match screen.paints[idx as usize].fallback {
                Color::Is(color) => color & 0xff_ffff,
                Color::Named(at) => screen.colors[at as usize] & 0xff_ffff,
                _ => 0,
            },
            Color::None => 0,
        };
        let mut all = vec![];
        for part in phone.window.parts() {
            let Some((_, text)) = part.text.clone() else {
                continue;
            };
            if text.starts_with('=') || text.starts_with("equal") {
                continue;
            }
            let around = &screen.nodes[&screen.nodes[&part.node].parent.unwrap()];
            let inside = &screen.nodes[&part.node];
            all.push(format!(
                "{text} {:06x} {} {} {}",
                color(around.look.fill),
                around.look.corners[0],
                inside.place[0],
                inside.place[3]
            ));
        }
        all.join(", ")
    };
    // The second two are in a theme with letters twice as large.
    let all = |item: &str, size: i32, below: &str| {
        format!(
            "item {item} {size}, fixed 123456 10 8 {size}, item {below} {}, fixed 123456 10 8 {0}",
            size + 20
        )
    };
    assert_eq!(boxes(&phone), all("0000aa 10 8", 20, "0000aa 10 8"));
    phone.press("=red", "");
    assert_eq!(boxes(&phone), all("ff0000 10 16", 20, "ff0000 10 16"));
    // On top of the last changes. Only what has a name in the theme changes.
    phone.press("=more", "");
    assert_eq!(boxes(&phone), all("ff0000 15 8", 20, "ff0000 15 8"));
    phone.press("=paper", "");
    assert_eq!(boxes(&phone), all("00bb00 10 8", 20, "00bb00 10 8"));
    // One from a theme that isn't there any more begins with the first one, and what makes no sense does nothing.
    phone.press("=bad", "");
    assert_eq!(boxes(&phone), all("0a0b0c 10 0", 20, "00bb00 10 8"));
    phone.press("=back", "");
    phone.press("=same", "");
    phone.press("equal true", "");
    let colors = phone.window.screen.colors.len();
    for _ in 0..200 {
        phone.press("=grow", "");
    }
    // 1.01 to the power of 200 is 7.3, so letters of 16 have grown to 117, and the line around them to 147.
    assert!(boxes(&phone).starts_with("item 0000aa 10 8 147, "));
    // Nothing is left of those that were only there for a moment.
    let more = phone.window.screen.colors.len() - colors;
    assert!(more < 60, "{more}");
}

#[test]
fn a_part_that_is_gone_moves_out_first() {
    let mut phone = Phone::moving(MOVING);
    let nodes = phone.window.screen.nodes.len();
    let changes = phone.window.screen.changes;
    phone.press("Note", "");
    assert!(phone.window.shows("note 1"));
    let first = phone.window.screen.changes - changes;
    // Changing it isn't coming again.
    phone.press("Note", "");
    assert!(phone.window.shows("note 2"));
    assert!(phone.window.screen.changes - changes < first + 3);

    phone.press("Clear", "");
    assert!(phone.window.shows("note 2"));
    assert_eq!(phone.live.next_tick(), Some(1_300));
    // Another one can come meanwhile.
    phone.press("Note", "");
    assert!(phone.window.shows("note 1") && phone.window.shows("note 2"));
    phone.tick(1_300);
    assert!(phone.window.shows("note 1") && !phone.window.shows("note 2"));
    phone.press("Clear", "");
    phone.tick(1_600);
    assert_eq!(phone.window.screen.nodes.len(), nodes);

    // Without motion it's gone at once.
    let mut phone = Phone::new(MOVING);
    phone.press("Note", "");
    phone.press("Clear", "");
    assert!(!phone.window.shows("note 1"));
}

#[test]
fn a_row_moves_out_when_its_item_is_gone() {
    let mut phone = Phone::moving(MOVING);
    phone.press("Less", "");
    assert!(phone.window.shows("Bob"));
    phone.tick(1_200);
    assert!(!phone.window.shows("Bob") && phone.window.shows("Cid"));
    phone.press("More", "");
    assert!(phone.window.shows("Dan"));
}

/// Behaviours, and what else a view does besides drawing.
const BEHAVIORS: &str = r#"
effect Push {
  name(is: text) -> nil
  on opened: text
}
type Saw { opened: int = 0, ticks: int = 0, told: text = "", taps: text = "", ended: num = 0, gone: bool = false, off: bool = false, bare: bool = false, name: text = "a" }
state saw = Saw { }

behavior Swipe(away: () -> nil) {
  let drag = drag(.Across)
  state far = false
  look { fill: if far { #00AA00 } else { #112233 }  corners: 7 }
  on drag.moved { far = abs(drag.x) > 120 }
  on drag.end { by =>
    saw.ended = by
    if abs(drag.x) > 120 { away() }
  }
}
behavior Lift(called: text) {
  let drag = drag(.Down)
  tap { saw.taps = "{saw.taps}{called}" }
  on drag.end { by => saw.ended = by }
  look { border: 3 }
}
behavior Hits(called: text) { tap { saw.taps = "{saw.taps}{called}" } }
behavior Counts() {
  on open { saw.opened += 1 }
  on every(10s) { saw.ticks += 1 }
  on Push.opened { what => saw.told = "{saw.told}{what}" }
  on change(saw.name) { Push.name("now {saw.name}") }
  on change(saw.name, after: 300ms) { Push.name("late {saw.name}") }
}
screen Other() { button("Close") { back() } }
screen Home() {
  if !saw.gone {
    card(corners: 2) {
      if !saw.bare { Swipe { saw.gone = true } }
      Lift("x")
      Hits("y")
      Counts()
      tap { saw.taps = "{saw.taps}z" }
      text("Card")
    }
  }
  row {
    says(.Button, "Dim", disabled: saw.off)
    Lift("d")
  }
  text("opened {saw.opened} ticks {saw.ticks} told {saw.told}")
  text("taps {saw.taps} ended {saw.ended}")
  button("Off") { saw.off = true }
  button("Bare") { saw.bare = true }
  button("Gone") { saw.gone = true }
  button("Rename") { saw.name = "{saw.name}b" }
  button("Other") { go(Other()) }
}
fn main() { go(Home()) }
"#;

#[test]
fn a_behavior_changes_the_part_around_it() {
    let mut phone = Phone::new(BEHAVIORS);
    let card = phone.hearing(hears::DRAG_ACROSS);
    let shown = |phone: &Phone| {
        let shown = phone.window.screen.to_string();
        let mut lines = shown.lines().map(str::to_owned);
        lines.find(|it| it.contains("border=3")).expect("the card")
    };
    // What is written in the view counts before what a behaviour says.
    let line = shown(&phone);
    assert!(
        line.contains("fill=#ff112233") && line.contains("corners=2"),
        "{line}"
    );
    phone.drag(card, 0, [0.0; 2]);
    phone.drag(card, 1, [130.0, 0.0]);
    assert!(shown(&phone).contains("fill=#ff00aa00"));
    phone.drag(card, 1, [20.0, 0.0]);
    assert!(shown(&phone).contains("fill=#ff112233"));
    phone.drag(card, 2, [20.0, 0.0]);
    assert!(phone.has("Card") && phone.has("taps  ended 20"));
    // Something else took the finger, so it's back where it began.
    phone.drag(card, 0, [0.0; 2]);
    phone.drag(card, 1, [130.0, 0.0]);
    phone.drag(card, 3, [130.0, 0.0]);
    assert!(phone.has("Card") && phone.has("taps  ended 0"));
    // The look goes with the behaviour, and the others stay.
    phone.press("Bare", "");
    let line = shown(&phone);
    assert!(!line.contains("fill=#ff112233"), "{line}");
    let node = &phone.window.screen.nodes[&card];
    assert_eq!(node.hears, hears::TAP | hears::DRAG_DOWN);
}

#[test]
fn a_swipe_takes_a_card_away() {
    let mut phone = Phone::new(BEHAVIORS);
    let card = phone.hearing(hears::DRAG_ACROSS);
    phone.drag(card, 0, [0.0; 2]);
    phone.drag(card, 2, [-200.0, 0.0]);
    assert!(!phone.has("Card") && phone.has("taps  ended -200"));
}

#[test]
fn all_behaviors_of_a_part_hear_a_tap() {
    let mut phone = Phone::new(BEHAVIORS);
    phone.press("Card", "");
    // In the order in which they are written.
    assert!(phone.has("taps xyz ended 0"), "{}", phone.window.screen);
    // A part that is off takes nothing, also not for a behaviour.
    phone.press("Off", "");
    let mut nodes = phone.window.screen.nodes.values();
    let dim = nodes.find(|it| it.says.label == "Dim");
    assert_eq!(dim.expect("the row").hears, 0);
}

#[test]
fn an_on_in_a_view_runs_as_long_as_the_view_is_there() {
    let mut phone = Phone::new(BEHAVIORS);
    let sends = |phone: &mut Phone, what: &str| {
        let value = Some(Value::Text(what.into()));
        phone.live.sent(&mut phone.said, "main.Push.opened", value);
        phone.draw();
    };
    // `on open` runs once and not for each drawing.
    assert!(phone.has("opened 1 ticks 0 told "));
    sends(&mut phone, "p");
    assert!(phone.has("opened 1 ticks 0 told p"));
    assert_eq!(phone.live.next_tick(), Some(11_000));
    phone.tick(11_000);
    assert!(phone.has("opened 1 ticks 1 told p"));
    // It keeps its rhythm, and what it missed is over.
    phone.tick(21_500);
    assert_eq!(phone.live.next_tick(), Some(31_000));
    phone.tick(65_000);
    assert!(phone.has("opened 1 ticks 3 told p"));
    // Under another screen no time runs, but nothing that was sent gets lost.
    phone.press("Other", "");
    assert_eq!(phone.live.next_tick(), None);
    sends(&mut phone, "q");
    phone.press("Close", "");
    assert!(phone.has("opened 1 ticks 3 told pq"));
    phone.press("Gone", "");
    sends(&mut phone, "r");
    phone.tick(900_000);
    assert!(phone.has("opened 1 ticks 3 told pq"));
    assert_eq!(phone.live.next_tick(), None);
}

#[test]
fn an_on_change_in_a_view_hears_the_next_value() {
    let mut phone = Phone::new(BEHAVIORS);
    // Each call of the effect since the last time, which is over at once.
    let named = |phone: &mut Phone| {
        let mut names = vec![];
        for out in std::mem::take(&mut phone.said.0) {
            if let Out::Start { call, inputs, .. } = out {
                if let [Value::Text(name)] = &*inputs {
                    names.push(name.clone());
                }
                phone.live.answer(&mut phone.said, call, vec![]);
            }
        }
        names
    };
    // Not for the first one, because nothing changed.
    assert!(named(&mut phone).is_empty());
    phone.press("Rename", "");
    assert_eq!(named(&mut phone), ["now ab"]);
    // The one with `after` waits until the value stayed the same for that long.
    phone.tick(1_200);
    phone.press("Rename", "");
    assert_eq!(named(&mut phone), ["now abb"]);
    phone.tick(1_400);
    assert!(named(&mut phone).is_empty());
    phone.tick(1_500);
    assert_eq!(named(&mut phone), ["late abb"]);
}

#[test]
fn a_view_with_an_on_goes_on_after_an_update() {
    let mut phone = Phone::new(BEHAVIORS);
    phone.update(&BEHAVIORS.replace("{saw.told}{what}", "{saw.told}+{what}"));
    let value = Some(Value::Text("n".into()));
    phone.live.sent(&mut phone.said, "main.Push.opened", value);
    phone.draw();
    // It's the same view, so it doesn't open again.
    assert!(
        phone.has("opened 1 ticks 0 told +n"),
        "{}",
        phone.window.screen
    );
}

#[test]
fn a_wide_window_has_other_looks_and_no_less_state() {
    let before = "look card.side { width: 100  wide { width: 300 } }\nscreen A() {\n  state open = false\n  \
        card(.side) { text(\"Side\") }\n  button(\"Open\") { open = true }\n  if open { text(\"Opened\") }\n}\nfn main() { go(A()) }";
    let mut phone = Phone::new(before);
    let side = |phone: &Phone| {
        let mut nodes = phone.window.screen.nodes.values();
        nodes.any(|it| it.place[2] == 300)
    };
    phone.press("Open", "");
    assert!(!side(&phone));
    let resize = |phone: &mut Phone, width| {
        let event = Window::sized(width);
        phone.live.deliver(&mut phone.said, &event).unwrap();
        phone.draw()
    };
    // Only looks, so no view runs again.
    assert_eq!(resize(&mut phone, 600), 0);
    assert!(side(&phone) && phone.has("Opened"));
    // A new version that asks for it knows at once, although the window has the same size.
    phone.update(&before.replace("if open {", "if App.wide { text(\"Wide\") }\n  if open {"));
    assert!(phone.has("Wide") && phone.has("Opened"));
    assert!(resize(&mut phone, 599) > 0);
    assert!(!phone.has("Wide") && !side(&phone) && phone.has("Opened"));
    // Another height, such as that of a keyboard, tells the app nothing.
    assert_eq!(resize(&mut phone, 500), 0);
}

#[test]
fn a_view_that_draws_nothing_takes_no_gap() {
    let phone = Phone::new(
        r#"
view Note(text_of: text) { if text_of != "" { text(text_of) } }
screen Home() {
  column(gap: 10) {
    text("one")
    text("two")
    Note("")
    if false { text("never") }
    text("three")
    box { Note("") }
    text("four")
  }
  list(["a", "", "b", "c"], gap: 10) { it => Note(it) }
}
fn main() { go(Home()) }
"#,
    );
    let top = |text| phone.window.screen.nodes[&node_of(&phone, text)].place[1];
    let step = top("two") - top("one");
    assert_eq!(top("three") - top("two"), step, "{}", phone.window.screen);
    // An empty box is a part, and so is each row of a list.
    assert_eq!(top("four") - top("three"), step + 10);
    assert_eq!(top("b") - top("a"), top("c") - top("b") + 10);
}

const TAPS: &str = r#"
state outer = 0
state inner = 0
screen Home() {
  card {
    tap { outer += 1 }
    text("Card")
    text("Off")
    box {
      tap {
        inner += 1
        wait(1s)
      }
      text("Name")
    }
    toggle(true, "Alarms") { on => outer += 10 }
  }
  text("{outer} and {inner}")
}
fn main() { go(Home()) }
"#;

#[test]
fn only_the_inner_tap_runs_and_not_twice_at_once() {
    let mut phone = Phone::new(TAPS);
    phone.press("Card", "");
    assert!(phone.has("1 and 0"));
    phone.press("Name", "");
    assert!(phone.has("1 and 1"));
    // Its event still waits.
    phone.press("Name", "");
    assert!(phone.has("1 and 1"));
    phone.goes_on();
    phone.press("Name", "");
    assert!(phone.has("1 and 2"));
    phone.press("Alarms", "");
    assert!(phone.has("11 and 2"));
}

/// Each way in which an answer that a view keeps can depend on something.
const KEPT: &str = r#"
type Item { key id: int, name: text, size: int, done: bool }
enum By { Size, Name, Near(int) }

state items: [Item] = []
state words = ""
state by: By = .Size
state least = 0
state taps = 0
state chosen: Item? = nil

fn load() -> [Item]! { wait(1s)  return items }
source fetched: [Item] = load()

fn found(all: [Item], words: text) -> [Item] {
  if words == "" { return all }
  return all.filter(it => it.name.has(words))
}
fn ordered(all: [Item], by: By) -> [Item] {
  match by {
    .Size => all.sort(.size)
    .Name => all.sort(.name)
    .Near(n) => all.sort(it => max(it.size - n, n - it.size))
  }
}
fn names(all: [Item]) -> text {
  var out = ""
  for it in all { out = "{out}{it.name}{it.size} " }
  return out
}

view Sum(all: [Item], least: int, size: (Item) -> int) {
  state more = 0
  button("Raise") { more += 1 }
  text("Sum {all.filter(it => it.size >= least + more).sum(it => size(it))}")
}
fn place_of(all: [Item], size: int) -> int {
  for it, at in all { if it.size > size { return at } }
  return 0
}
// Each `var` gets its first value from long work, and then maybe another one.
view Changes(all: [Item]) {
  state turn = 0
  button("Turn") { turn += 1 }
  var at = place_of(all, least)
  if turn % 3 == 0 { at = 0 }
  for it, place in all { if it.id == turn { at = place } }
  let rest: [Item] = if let it = all.get(at) { all.filter(other => other.size < it.size) } else { [] }
  text("At {at} {names(rest)}")
  var some = all.filter(it => it.done)
  if turn % 2 == 0 { some.push(Item { id: -100, name: "new", size: turn, done: true }) }
  text("Some {names(some)}")
  var groups = [all, items]
  let one = groups.get(turn % 2) ?? []
  groups = [[], []]
  text("One {names(one)}")
}
view About(item: Item?) {
  let same = items.filter(it => item != nil && it.size == item.size)
  text("Like it {names(same)}")
}
screen Home() {
  let all = items
  let shown = ordered(found(all, words), by)
  let few: [Item] = if taps % 3 == 0 { [] } else { shown.filter(it => it.done) }
  text("Taps {taps}")
  text("Shown {names(shown)}")
  text("Few {few.len} {names(few)}")
  if taps % 2 == 0 {
    let open = shown.filter(it => !it.done)
    text("Open {names(open)} {open.count(it => it.size > least)}")
  }
  Sum(all, least) { it => it.size + least }
  Sum(shown.filter(it => it.done), 0) { it => it.size }
  About(chosen)
  Changes(shown)
  page(fetched) { got => text("Got {names(got.filter(it => it.size > least))}") }
  text("Fetched {fetched.value.count(it => it.done)}")
  let named = fetched
  let again = named
  text("Named {named.value.count(it => it.done)} {again.value.count(it => it.size > least)}")
  button("Tap") { taps += 1 }
  button("Least") { least = (least + 3) % 10 }
  button("Words") { words = if words == "" { "b" } else if words == "b" { "zz" } else { "" } }
  button("By") {
    by = match by { .Size => By.Name, .Name => By.Near(least), .Near(n) => if n == 0 { By.Size } else { By.Near(n - 1) } }
  }
  button("Grow") { if items.len > 0 { items[taps % items.len].size += 4 } }
  button("Done") { if items.len > 0 { items[least % items.len].done = !items[least % items.len].done } }
  button("Name") { if items.len > 0 { items[0].name = "{items[0].name}b" } }
  button("Add") { items.push(Item { id: items.len + taps * 100, name: "a{taps}", size: taps % 7, done: false }) }
  button("Drop") { if items.len > 0 { items.remove(taps % items.len) } }
  button("Choose") { chosen = if items.len > 0 { items[taps % items.len] } else { nil } }
  button("Fetch") { fetched.refresh() }
}
fn main() {
  for i in 0..9 { items.push(Item { id: 0 - i, name: "{["ab", "b", "c"][i % 3]}{i}", size: i * 5 % 8, done: i % 2 == 0 }) }
  go(Home())
}
"#;

/// Work that comes from a `var` goes by the value that this has there.
#[test]
fn a_kept_answer_follows_a_var() {
    let mut phone = Phone::new(
        r#"
state chosen = ""
fn first(all: [int]) -> int {
  for one, at in all { if one > 5 { return at } }
  return 0
}
view Page(all: [int], groups: [[int]]) {
  var at = first(all)
  if chosen == "Old" { at = 0 }
  let few = groups.get(at) ?? []
  text("Sum {few.sum(it => it)}")
  var more = all.filter(it => it > 5)
  if chosen == "Old" { more.push(100) }
  text("More {more.sum(it => it)}")
  var turned = 0
  let one = groups.get(turned) ?? []
  turned = 1
  text("One {one.sum(it => it)} {turned}")
}
screen Home() {
  Page([1, 8], [[1, 2], [10, 20]])
  button("Old") { chosen = "Old" }
  button("New") { chosen = "New" }
}
fn main() { go(Home()) }
"#,
    );
    for (button, all) in [
        ("New", ["Sum 30", "More 8", "One 3 1"]),
        ("Old", ["Sum 3", "More 108", "One 3 1"]),
        ("New", ["Sum 30", "More 8", "One 3 1"]),
    ] {
        phone.press(button, "");
        for it in all {
            assert!(
                phone.has(it),
                "{it} after {button}: {}",
                phone.window.screen
            );
        }
    }
}

/// Nobody can see on a screen whether a view kept an answer.
#[test]
fn a_kept_answer_shows_what_a_new_one_would() {
    let mut phones = [
        Phone::new(KEPT),
        without(&[Improvement::Kept], || Phone::new(KEPT)),
    ];
    let mut n = 11_u32;
    let mut done = vec![];
    let buttons = [
        "Tap", "Least", "Words", "By", "Grow", "Done", "Name", "Add", "Drop", "Choose", "Fetch",
        "Raise", "Turn",
    ];
    for _ in 0..1500 {
        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let button = buttons[(n >> 16) as usize % buttons.len()];
        done.push(button);
        for phone in &mut phones {
            phone.press(button, "");
            // Every third time the fetch gets its answer.
            if n >> 28 < 5 && phone.waits().len() == 1 {
                phone.answer();
            }
        }
        let [one, other] = phones.each_ref().map(|phone| {
            let texts = phone.window.texts().into_iter();
            texts.map(|it| it.1).collect::<Vec<_>>()
        });
        assert_eq!(one, other, "after {done:?}");
        let [one, other] = phones.each_ref().map(|phone| phone.waits().len());
        assert_eq!(one, other, "after {done:?}");
    }
}

/// A drawing doesn't have to come to an answer: an `if` goes the other way, or a bug comes before it. When what it read changes then, it has
/// to be worked out again all the same.
const AWAY: &str = r#"
type Item { key id: int, size: int }
enum Way { Here, There, Nowhere }
state items: [Item] = []
state most = 9
state way: Way = .Here
state at = 0

fn sum_of(all: [Item], most: int) -> int {
  var sum = 0
  for it in all { if it.size < most { sum += it.size } }
  return sum
}
fn small(all: [Item], most: int) -> [Item] { all.filter(it => it.size < most) }

// Each of these reads nothing of the items on one of its ways.
view Turns() {
  if way == .Here { text("If {sum_of(items, 100)}") }
  match way {
    .Here => text("Match {sum_of(items, most)}")
    .There => text("There {small(items, most).len} {small(items, most).sort(.size).sum(it => it.size)}")
    .Nowhere => text("Nowhere")
  }
}
view Inside() {
  // The one inside is only reached when the one around it is worked out.
  if way == .Nowhere { text("Nothing") } else {
    text("Around {sum_of(if way == .There { items } else { small(items, 5) }, most)}")
  }
  let shown: [Item] = if way == .Here { small(items, most) } else { [] }
  text("Shown {shown.len} {sum_of(shown, 100)}")
}
view Before() {
  text("Bug {[1, 2, 3][at]}")
  text("After {sum_of(items, 8)}")
}
view Between() {
  if way == .Here { text("First {sum_of(items, 7)}") }
  text("Bug {[4, 5, 6][at]}")
  if way != .There { text("Last {small(items, most).sort(it => 0 - it.size).len}") }
}
screen Home() {
  Turns()
  Inside()
  Before()
  Between()
  button("Here") { way = .Here }
  button("There") { way = .There }
  button("Nowhere") { way = .Nowhere }
  button("At") { at = (at + 1) % 4 }
  button("Most") { most = most % 9 + 2 }
  button("Add") { items.push(Item { id: items.len, size: items.len * 3 % 10 }) }
  button("Grow") { if items.len > 0 { items[0].size += 1 } }
  button("Clear") { items = [] }
}
fn main() {
  for i in 0..3 { items.push(Item { id: i, size: i + 1 }) }
  go(Home())
}
"#;

#[test]
fn an_answer_that_no_drawing_came_to_is_not_an_old_one() {
    let mut phone = Phone::new(
        r#"
state show = true
state all = [3, 1, 2]
fn sum_of(all: [int]) -> int {
  var sum = 0
  for n in all { sum += n }
  return sum
}
screen Home() {
  button("Toggle") { show = !show }
  button("More") { all.push(5) }
  if show { text("Sum {sum_of(all)}") }
}
fn main() { go(Home()) }
"#,
    );
    assert!(phone.has("Sum 6"));
    for it in ["Toggle", "More", "Toggle"] {
        phone.press(it, "");
    }
    assert!(phone.has("Sum 11"), "{}", phone.window.screen);

    // A bug before it, and what it read changes while nothing is shown.
    let mut phone = Phone::new(AWAY);
    assert!(phone.has("First 6") && phone.has("After 6"));
    for it in ["At", "At", "At", "Add", "Add", "At"] {
        phone.press_with_bugs(it);
    }
    let all = ["Bug 1", "After 8", "First 8"];
    assert!(
        all.iter().all(|it| phone.has(it)),
        "{}",
        phone.window.screen
    );
}

#[test]
fn what_comes_and_goes_shows_what_a_new_answer_would() {
    let mut phones = [
        Phone::new(AWAY),
        without(&[Improvement::Kept], || Phone::new(AWAY)),
    ];
    let mut n = 5_u32;
    let mut done = vec![];
    let buttons = [
        "Here", "There", "Nowhere", "At", "At", "Most", "Add", "Add", "Grow", "Clear",
    ];
    for _ in 0..3000 {
        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let button = buttons[(n >> 16) as usize % buttons.len()];
        done.push(button);
        let [one, other] = phones.each_mut().map(|phone| {
            phone.press_with_bugs(button);
            let texts = phone.window.texts().into_iter();
            texts.map(|it| it.1).collect::<Vec<_>>()
        });
        assert_eq!(one, other, "after {done:?}");
    }
}

/// The list of an answer that was let go doesn't stay in memory until somebody comes back to it.
#[test]
fn an_answer_that_is_let_go_leaves_the_memory() {
    let text = AWAY.replace("0..3", "0..1000");
    let mut phone = Phone::new(&text);
    let built = app(&text);
    let main = built.decls.iter().position(|decl| decl.name == "main");
    let built = build_to_run(&built, &[main.unwrap()]).unwrap();
    // All states of the first version, in the order of the module.
    let mut firsts = vec![];
    let mut next = 0;
    for state in &built.module.states {
        firsts.push(next);
        next += built.module.funcs[state.first as usize].results.len() as u32;
    }
    let lists = |phone: &mut Phone| {
        let scopes: Vec<u64> = phone.live.scopes().map(|it| it.0).collect();
        let scopes = scopes.into_iter().chain([APP]);
        let all = scopes.flat_map(|scope| firsts.iter().map(move |&first| (scope, first)));
        let values = all.filter_map(|(scope, first)| phone.live.vm.state_values(scope, first));
        let long = values.flatten().filter(|it| match it {
            Value::List(items) => items.len() > 1,
            _ => false,
        });
        long.count()
    };
    let begins = lists(&mut phone);
    phone.press("There", "");
    let there = lists(&mut phone);
    if cfg!(debug_assertions) && std::env::var_os("DRIP_OFF").is_none() {
        assert!(begins > 2 && there > begins, "{begins} {there}");
    }
    // Nothing on the screen comes from the lists of `There` now.
    phone.press("Nowhere", "");
    phone.press("Clear", "");
    assert_eq!(lists(&mut phone), 0);
}

/// The same place in the next version can work something else out, also when the answer has the same type.
#[test]
fn a_kept_answer_goes_with_its_version() {
    let text = r#"
state all = [3, 1, 2]
state n = 0
screen Home() {
  text("Tap {n}")
  text("Answer {all.sum(it => it * 10)}")
  button("More") { n += 1 }
}
fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(text);
    assert!(phone.has("Answer 60"));
    phone.press("More", "");
    assert!(phone.has("Tap 1") && phone.has("Answer 60"));
    phone.update(&text.replace("it * 10", "it * 100"));
    assert!(phone.has("Tap 1") && phone.has("Answer 600"));
    // One that keeps none, and then the first one again.
    phone.update(&text.replace("all.sum(it => it * 10)", "all[0]"));
    assert!(phone.has("Answer 3"), "{}", phone.window.screen);
    phone.update(text);
    assert!(phone.has("Answer 60"));
    // Another type.
    phone.update(&text.replace("sum(it => it * 10)", "count(it => it > 1) == 2"));
    assert!(phone.has("Answer true"));
}

/// Work that ends in a bug leaves no answer, and the one from before counts only for what it came from.
#[test]
fn a_bug_leaves_no_answer() {
    let mut phone = Phone::new(
        r#"
state all = [3, 1, 2]
state n = 0
view Sum(n: int) {
  let by = n
  text("Read {all.sum(it => [1, 2, 3][n] * it)}")
  text("Given {all.sum(it => [1, 2, 3][by] * it)}")
}
screen Home() {
  Sum(n)
  button("Next") { n = (n + 1) % 4 }
  button("Last") { n = 2 }
  button("Add") { all.push(1) }
}
fn main() { go(Home()) }
"#,
    );
    let mut press = |what: &str| {
        phone.press_with_bugs(what);
        let texts = phone.window.texts().into_iter().map(|it| it.1);
        texts
            .filter(|it| it.starts_with("Read") || it.starts_with("Given"))
            .collect::<Vec<String>>()
    };
    assert_eq!(press("Next"), ["Read 12", "Given 12"]);
    assert_eq!(press("Next"), ["Read 18", "Given 18"]);
    assert!(press("Next").is_empty());
    assert_eq!(press("Last"), ["Read 18", "Given 18"]);
    assert!(press("Next").is_empty());
    // What it read changes while nothing is shown.
    assert!(press("Add").is_empty());
    assert_eq!(press("Last"), ["Read 21", "Given 21"]);
    assert_eq!(press("Add"), ["Read 24", "Given 24"]);
}

const LINKS: &str = r#"
state said = "nothing"
state items = ["Milk", "Bread"]
state off = false
behavior Swipe(name: text, away: () -> nil) {
  let drag = drag(.Across)
  action(name) { away() }
  on drag.end { far => if abs(far) > 120 { away() } }
}
screen Home() {
  paragraph(font: .title, lines: 3) {
    text("Read the ")
    link("terms") { said = "terms" }
    text(" and ")
    link("rules") { said = "rules" }
    for part in ["!", "?"] { text(part, bold: true, fill: .line) }
  }
  text(said)
  link("Help") { said = "help" }
  box {
    says(.None, disabled: off)
    link("Off") { said = "off" }
  }
  button("Turn off") { off = true }
  for item in items {
    card {
      if item != said { Swipe("Remove {item}") { items = items.filter(it => it != item) } }
      text(item)
      button("Keep {item}") { said = item }
    }
  }
}
fn main() { go(Home()) }
"#;

#[test]
fn a_paragraph_is_one_text_with_links() {
    let mut phone = Phone::new(LINKS);
    let line = line(&phone, "Read the terms and rules!?");
    let links = " link=\"terms\" link=\"rules\"";
    assert!(line.contains(" size=20") && line.ends_with(links), "{line}");
    let id = node_of(&phone, "Read the terms and rules!?");
    let Some(Content::Text(text)) = &phone.window.screen.nodes[&id].content else {
        panic!("it's a text");
    };
    let numbers: Vec<u16> = text.pieces.iter().map(|it| it.link).collect();
    assert_eq!((numbers, text.lines), (vec![0, 1, 0, 2, 0, 0], 3));
    let (link, last) = (&text.pieces[1].style, &text.pieces[5].style);
    assert!(link.lines == 1 && link.color != text.style.color);
    assert!(last.weight == 700 && last.behind != Color::None);
    assert!(phone.window.shows("the terms and"));
    // Only what shows the answer is another text.
    phone.press("rules", "");
    assert!(phone.has("rules"));
    phone.press("terms", "");
    assert!(phone.has("terms"));
    phone.press("Help", "");
    assert!(phone.has("help"));
    // A number that no link has does nothing.
    let mut event = vec![12];
    event.extend(id.to_le_bytes());
    for number in [0u16, 3, u16::MAX] {
        event.truncate(5);
        event.extend(number.to_le_bytes());
        phone.live.deliver(&mut phone.said, &event).unwrap();
    }
    phone.press("Off", "");
    assert!(phone.has("off"));
    phone.press("Help", "");
    phone.press("Turn off", "");
    phone.press("Off", "");
    assert!(phone.has("help"));
}

#[test]
fn an_action_is_another_way_than_a_swipe() {
    let mut phone = Phone::new(LINKS);
    let offers = |phone: &Phone| -> Vec<String> {
        let nodes = phone.window.screen.nodes.values();
        nodes.flat_map(|it| it.offers.clone()).collect()
    };
    assert_eq!(offers(&phone).len(), 2);
    // The behaviour is gone, and with it what it offers.
    phone.press("Keep Bread", "");
    assert_eq!(offers(&phone), ["Remove Milk"]);
    phone.press("Remove Milk", "");
    assert!(!phone.has("Milk") && phone.has("Bread"));
    assert!(offers(&phone).is_empty());
    phone.press("Help", "");
    assert_eq!(offers(&phone), ["Remove Bread"]);
}

const DAYS: &str = r#"
type Row { name: text, day: bool }
state rows = made()
state busy = false
state asked = 0
fn made() -> [Row] {
  var all: [Row] = []
  for n in 0..500 { all.push(Row { name: if n % 25 == 0 { "Day {n}" } else { "Class {n}" }, day: n % 25 == 0 }) }
  return all
}
screen Home() {
  pull_to_refresh(busy, () => { asked += 1  busy = asked != 2 }) {
    list(rows, stays: row => row.day) { row => text(row.name) }
  }
  button("Done") { busy = false }
  button("In the background") { busy = true }
  text("asked {asked}")
}
fn main() { open(Home()) }
"#;

#[test]
fn a_header_is_there_as_long_as_its_rows() {
    let mut phone = Phone::new(DAYS);
    let day = |phone: &Phone, what: &str| {
        let row = phone.window.screen.nodes[&node_of(phone, what)].parent;
        let row = &phone.window.screen.nodes[&row.unwrap()];
        (row.follows.len(), row.look.fill != Color::None)
    };
    assert_eq!(day(&phone, "Day 0"), (1, true));
    phone.scroll(5_000);
    assert!(phone.has("Class 251") && !phone.has("Class 226") && phone.has("Day 225"));
    assert_eq!(day(&phone, "Day 225"), (1, true));
    assert!(!phone.has("Day 200"));
}

#[test]
fn a_pull_stays_down_until_what_it_asked_for_is_there() {
    let mut phone = Phone::new(DAYS);
    let page = |phone: &Phone| {
        let mut nodes = phone.window.screen.nodes.iter();
        let (id, node) = nodes.find(|it| it.1.rest.is_some()).unwrap();
        (*id, node.rest.clone().unwrap())
    };
    let (id, rest) = page(&phone);
    assert_eq!(rest, (vec![0.0, 72.0], 0));
    // Nobody pulled, so nothing moves.
    phone.press("In the background", "");
    assert_eq!(page(&phone).1.1, 0);
    phone.press("Done", "");
    let pull = |phone: &mut Phone, place: u16| {
        let mut bytes = vec![11];
        bytes.extend(id.to_le_bytes());
        bytes.extend(place.to_le_bytes());
        let node = phone.window.screen.nodes.get_mut(&id).unwrap();
        node.rest.as_mut().unwrap().1 = place;
        phone.live.deliver(&mut phone.said, &bytes).unwrap();
        phone.draw();
    };
    pull(&mut phone, 1);
    assert!(phone.has("asked 1"));
    assert_eq!(page(&phone).1.1, 1);
    phone.press("Done", "");
    assert_eq!(page(&phone).1.1, 0);
    // This one is over at once.
    pull(&mut phone, 1);
    assert!(phone.has("asked 2"));
    assert_eq!(page(&phone).1.1, 0);
    // For a screen reader and a test.
    phone.press("Refresh", "");
    assert!(phone.has("asked 3"));
    assert_eq!(page(&phone).1.1, 1);
}

const SIGNS: &str = r#"
state said = ""
state rows: [int] = []
fn sign_in() -> int! { wait(1s)  fail("no") }
screen Home() {
  button("Sign in", disabled: busy("sign in")) {
    let ran = exclusive("sign in") {
      sign_in() else err {
        said = "{said}{err.message} "
        return
      }
    }
    said = "{said}{ran} "
  }
  button("New code") {
    if !exclusive("sign in", () => { said = "{said}code " }) { said = "{said}not now " }
  }
  button("Bug") {
    exclusive("sign in") {
      wait(1s)
      said = "{rows[3]}"
    }
  }
  button("Another") { exclusive("other", () => { wait(1s) }) }
  button("Page") { go(Page()) }
  text("busy {busy("sign in")} {busy("other")}")
  text("said {said}")
}
screen Page() {
  on open { exclusive("sign in", () => { wait(1s) }) }
  text("busy {busy("sign in")}")
}
fn main() { open(Home()) }
"#;

#[test]
fn two_exclusives_with_one_name_never_run_together() {
    let mut phone = Phone::new(SIGNS);
    assert!(phone.has("busy false false"));
    phone.press("Sign in", "");
    assert!(phone.has("busy true false") && line(&phone, "Sign in").contains("disabled"));
    phone.press("New code", "");
    phone.press("Another", "");
    assert!(phone.has("said not now ") && phone.has("busy true true"));
    // It lets go after a failure too.
    phone.goes_on();
    assert!(phone.has("said not now no true ") && phone.has("busy false false"));
    phone.press("New code", "");
    assert!(phone.has("said not now no true code "));
}

#[test]
fn an_exclusive_lets_go_when_its_event_ends_in_the_middle() {
    let mut phone = Phone::new(SIGNS);
    // The page is gone, and with it what it did.
    phone.press("Page", "");
    assert!(phone.has("busy true"));
    phone.live.deliver(&mut phone.said, &[8]).unwrap();
    phone.draw();
    assert!(phone.has("busy false false"));

    phone.press("Bug", "");
    assert!(phone.has("busy true false"));
    let mut waits = phone.said.0.iter().filter_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    let call = waits.next_back().unwrap();
    phone.said.0.clear();
    phone.live.answer(&mut phone.said, call, vec![]);
    let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
    assert!(phone.said.0.iter().any(bug));
    phone.said.0.clear();
    phone.draw();
    assert!(phone.has("busy false false"));
}

const GESTURES: &str = r#"
state said = ""
state stars = 0
behavior Swipe() {
  let drag = drag(.Across, rest: [0, 100])
  action("Aside") { said = "aside" }
  look { move_x: drag.x }
  on drag.end { place => said = "{said}goes to {place} " }
  on drag.rested { place => said = "{said}is at {place} " }
}
screen Home() {
  state n = 0
  button("More") { n += 1 }
  text("n {n}")
  card {
    Swipe()
    text("Pull me")
  }
  box(width: 200) {
    says(.None, "Stars")
    tap_at { spot => stars = ceil(5 * spot.x / spot.width) }
    text("five stars")
  }
  text("stars {stars} {said}")
  button("Next") { go(Second()) }
}
screen Second() {
  text("Second page")
  button("Third") { go(Third()) }
}
screen Third() { text("Third page") }
fn main() { open(Home()) }
"#;

/// The box around this text that hears something.
fn hearing(phone: &Phone, what: &str) -> u32 {
    let mut at = node_of(phone, what);
    while phone.window.screen.nodes[&at].hears == 0 {
        at = phone.window.screen.nodes[&at].parent.unwrap();
    }
    at
}

#[test]
fn a_tap_says_where_it_was() {
    let mut phone = Phone::new(GESTURES);
    let stars = hearing(&phone, "five stars");
    for (x, want) in [(130.0f32, "stars 4 "), (10.0, "stars 1 ")] {
        let mut bytes = vec![1];
        bytes.extend(stars.to_le_bytes());
        bytes.extend(x.to_le_bytes());
        bytes.extend(3f32.to_le_bytes());
        phone.live.deliver(&mut phone.said, &bytes).unwrap();
        phone.draw();
        assert!(phone.has(want), "{}", phone.window.screen);
    }
    // In the middle.
    phone.press("Stars", "");
    assert!(phone.has("stars 3 "));
}

#[test]
fn a_part_says_when_it_has_come_to_rest() {
    let mut phone = Phone::new(GESTURES);
    let card = hearing(&phone, "Pull me");
    let mut bytes = vec![11];
    bytes.extend(card.to_le_bytes());
    bytes.extend([1, 0]);
    phone.live.deliver(&mut phone.said, &bytes).unwrap();
    phone.draw();
    assert!(phone.has("stars 0 goes to 100 "));
    let mut bytes = vec![15];
    bytes.extend(card.to_le_bytes());
    phone.live.deliver(&mut phone.said, &bytes).unwrap();
    phone.draw();
    assert!(phone.has("stars 0 goes to 100 is at 100 "));
}

#[test]
fn the_back_gesture_shows_the_page_below() {
    let mut phone = Phone::new(GESTURES);
    let send = |phone: &mut Phone, bytes: &[u8]| {
        phone.live.deliver(&mut phone.said, bytes).unwrap();
        phone.draw()
    };
    // The first page has none below it.
    send(&mut phone, &[14, 1, 0]);
    assert_eq!(phone.window.screen.nodes[&WINDOW].kids.len(), 1);
    phone.press("More", "");
    phone.press("Next", "");
    assert!(!phone.has("n 1"));
    let pages = |phone: &Phone| phone.window.screen.nodes[&WINDOW].kids.clone();
    let top = pages(&phone)[0];

    // Given up, everything is as before.
    assert!(send(&mut phone, &[14, 1, 0]) > 0);
    assert!(phone.has("n 1") && phone.has("Second page"));
    assert_eq!((pages(&phone).len(), pages(&phone)[1]), (2, top));
    let page = &phone.window.screen.nodes[&top];
    assert!(page.follows.len() == 2 && page.follows.iter().all(|it| it.along == Along::Back));
    assert!(page.look.cut_off);
    send(&mut phone, &[14, 0, 0]);
    assert!(!phone.has("n 1") && pages(&phone) == [top]);
    let page = &phone.window.screen.nodes[&top];
    assert!(page.follows.is_empty() && !page.look.cut_off);

    // From the right it goes to the left. When the user goes through with it, the page below is there already.
    send(&mut phone, &[14, 1, 1]);
    let aside = &phone.window.screen.nodes[&top].follows[1];
    assert!(aside.points[1][1] < 0.0);
    let below = pages(&phone)[0];
    assert_eq!(send(&mut phone, &[8]), 0);
    assert!(phone.has("n 1") && pages(&phone)[0] == below);
}

#[test]
fn two_fingers_make_it_larger_and_it_stays_so() {
    let mut phone = Phone::new(
        r#"
        state n = 0
        screen Home() {
          button("More") { n += 1 }
          zoom(most: 5) { text("Map {n}") }
        }
        fn main() { open(Home()) }
        "#,
    );
    let zoomed = |phone: &Phone| {
        let mut nodes = phone.window.screen.nodes.iter();
        let (id, node) = nodes.find(|it| it.1.zoom[0] > 1.0).expect("a zoom");
        // The renderer scales its only child.
        assert!(node.kids.len() == 1 && phone.window.screen.nodes[&node.kids[0]].part == 1);
        assert!(node.look.cut_off);
        (*id, node.zoom)
    };
    let (id, zoom) = zoomed(&phone);
    assert_eq!(zoom, [5.0, 1.0]);
    let mut bytes = vec![16];
    bytes.extend(id.to_le_bytes());
    bytes.extend(3f32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &bytes).unwrap();
    // The renderer knows it, so nothing is sent back.
    phone.press("More", "");
    assert!(phone.has("Map 1"));
    assert_eq!(zoomed(&phone).1, [5.0, 1.0]);
    // Another renderer hears of it.
    phone.live.begin_again();
    phone.window = Window::default();
    phone
        .live
        .deliver(&mut phone.said, &Window::begins())
        .unwrap();
    phone.draw();
    assert_eq!(zoomed(&phone).1, [5.0, 3.0]);
}

#[test]
fn screen_over_dialog_keeps_page_below_and_answers() {
    let mut phone = Phone::new(
        r#"
        state answer = "none"
        screen Sure() -> bool over dialog {
          text("Remove all?")
          button("Yes") { back(true) }
          button("No") { back(false) }
        }
        screen Home() {
          text("Page {answer}")
          button("Ask") {
            let yes = ask(Sure()) else { return }
            answer = if yes { "yes" } else { "no" }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    assert!(phone.has("Page none"));
    phone.press("Ask", "");
    assert!(phone.has("Page none"));
    assert!(phone.has("Remove all?"));
    phone.press("Yes", "");
    assert!(phone.has("Page yes"));
    assert!(!phone.has("Remove all?"));
}

#[test]
fn over_works_with_sheet_menu_go_state_saved_ons_and_formats_cleanly() {
    let source = r#"state chosen = ""
state seen_open = 0

screen Pick(title: text) -> text over sheet {
  state draft = "first"
  saved kept = 0
  on open { seen_open += 1 }
  on change(draft) { log("changed {draft}") }

  text(title)
  text("Draft {draft} {kept}")
  button("Bump") {
    draft = "next"
    kept += 1
  }
  button("Done") { back(draft) }
}

screen Info() over menu {
  text("Quick actions")
  button("Close") { back() }
}

screen Home() {
  text("Home {chosen} {seen_open}")
  button("Open sheet") {
    let got = ask(Pick("Choose")) else { return }
    chosen = got
  }
  button("Open menu") { go(Info()) }
}

fn main() { open(Home()) }
"#;
    let formatted = drip_compiler::format(source).unwrap();
    assert_eq!(formatted, source);
    assert_eq!(drip_compiler::format(&formatted).unwrap(), formatted);

    let mut phone = Phone::new(source);
    phone.press("Open sheet", "");
    assert!(phone.has("Home  1"));
    assert!(phone.has("Choose"));
    assert!(phone.has("Draft first 0"));
    phone.press("Bump", "");
    assert!(phone.has("Draft next 1"));
    assert!(
        phone
            .said
            .0
            .iter()
            .any(|out| matches!(out, Out::Log { text } if text == "changed next"))
    );
    phone.press("Done", "");
    assert!(phone.has("Home next 1"));
    assert!(!phone.has("Choose"));

    // Reopening with the same key keeps `saved`, resets `state`.
    phone.press("Open sheet", "");
    assert!(phone.has("Draft first 1"));
    phone.press("Done", "");
    assert!(phone.has("Home first 2"));

    // `go` opens an `over menu` screen over the page too.
    phone.press("Open menu", "");
    assert!(phone.has("Home first 2"));
    assert!(phone.has("Quick actions"));
    phone.press("Close", "");
    assert!(!phone.has("Quick actions"));
}

#[test]
fn custom_panel_with_own_shade_place_size_look_motion_finger_and_dialog_look_override() {
    let mut phone = Phone::moving(
        r#"
        theme Base {
          colors { shade: #102030 }
          dark { shade: #04080C }
        }
        state answer = "none"
        behavior PullDown(close: () -> nil) {
          let drag = drag(.Down, rest: [0, 260])
          action("Close") { close() }
          look { move_y: drag.y }
          on drag.end { at => if at > 0 { close() } }
        }
        look CustomPanel.box {
          fill: .card
          width: 240
          corners: 20
          pad: 16
          enter: .Slide
          exit: .Slide
          transition: 250ms
        }
        view CustomPanel(open: bool, close: () -> nil, body: view) {
          if open {
            above(close, fill: .shade, shade: 0.5, pad: 24, align: .end, justify: .end) {
              column(.box) {
                tap { }
                PullDown(close)
                body()
              }
            }
          }
        }
        view ClearPanel(open: bool, close: () -> nil, body: view) {
          if open {
            above(close, shade: 0, justify: .center, pad: 16) {
              card { tap { }  body() }
            }
          }
        }
        look dialog.panel { corners: 8 }
        screen AskCustom() -> text over CustomPanel {
          text("Custom body")
          button("Pick") { back("picked") }
        }
        screen AskClear() -> bool over ClearPanel {
          text("Clear body")
          button("Ok") { back(true) }
        }
        screen AskDialog() -> bool over dialog {
          text("Styled dialog")
          button("Ok") { back(true) }
        }
        screen Home() {
          text("Answer {answer}")
          button("Custom") {
            let got = ask(AskCustom()) else {
              answer = "nil"
              return
            }
            answer = got
          }
          button("Clear") {
            let got = ask(AskClear()) else { return }
            answer = "{got}"
          }
          button("Dialog") {
            let got = ask(AskDialog()) else { return }
            answer = "{got}"
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // Custom panel: tinted 50% shade, 240 wide, right/bottom placed, 20 corners, custom drag.
    phone.press("Custom", "");
    let over_id = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    let over = &phone.window.screen.nodes[&over_id];
    assert_eq!(over.says.state, 32);
    assert_eq!(over.look.fill, Color::Is(0x8010_2030));
    // Switching to dark mode updates the themed shade tint while preserving alpha.
    phone
        .live
        .deliver(&mut phone.said, &Window::event(true, true))
        .unwrap();
    phone.draw();
    let over_dark = &phone.window.screen.nodes[&over_id];
    assert_eq!(over_dark.look.fill, Color::Is(0x8004_080C));
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();
    let panel_id = phone.window.screen.nodes[&over_id].kids[0];
    let panel = &phone.window.screen.nodes[&panel_id];
    assert_eq!(panel.place[2], 240);
    assert_eq!(panel.place[0], 400 - 24 - 240);
    assert_eq!(panel.look.corners, [20.0; 4]);
    assert_eq!(panel.rest, Some((vec![0.0, 260.0], 0)));
    // Tapping inside does not close.
    phone.press("Custom body", "");
    assert!(phone.has("Custom body"));
    // Pulling down to rest 1 closes with nil, and exit motion runs for 250ms.
    rests(&mut phone, "Custom body", 1);
    assert!(phone.has("Answer nil"));
    assert_eq!(phone.live.next_tick(), Some(1_250));
    phone.tick(1_250);
    assert!(!phone.has("Custom body"));

    // Clear panel (`shade: 0`) leaves fill as Color::None.
    phone.press("Clear", "");
    let clear_id = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    assert_eq!(phone.window.screen.nodes[&clear_id].look.fill, Color::None);
    phone.press("Ok", "");
    phone.tick(1_500);
    assert!(phone.has("Answer true"));

    // One-line `look dialog.panel { corners: 8 }` applies to `over dialog`.
    phone.press("Dialog", "");
    let dlg_over = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    let dlg_panel = phone.window.screen.nodes[&dlg_over].kids[0];
    assert_eq!(phone.window.screen.nodes[&dlg_panel].look.corners, [8.0; 4]);
    phone.press("Ok", "");
    phone.tick(1_500);
}

#[test]
fn over_keeps_page_below_live_blocks_taps_and_pauses_auto_fetches() {
    let mut phone = Phone::new(
        r#"
        state seats = 100
        state note = ""
        state live_count = 0
        fn load() -> int! {
          wait(1s)
          seats += 100
          return seats
        }
        source count: int = load() fresh for 5s
        screen Ask() -> bool over dialog {
          text("Confirm?")
          button("Bump below") { live_count += 1 }
          button("Yes") { back(true) }
        }
        screen Home() {
          page(count) { n => text("{n} seats") }
          text("live {live_count}")
          input(value: note, hint: "Note") { v => note = v }
          button("Page action") { live_count += 10 }
          button("Open") {
            let yes = ask(Ask()) else { return }
            if yes { live_count += 0 }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // Initial fetch finishes -> 200 seats.
    phone.answer();
    assert!(phone.has("200 seats"));

    // Open dialog over Home.
    phone.press("Open", "");
    assert!(phone.has("200 seats") && phone.has("live 0") && phone.has("Confirm?"));
    // Screen reader boundary (`OVER` = 32) lies on top of the page.
    let top = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    assert_eq!(phone.window.screen.nodes[&top].says.state, 32);

    // Page below takes no taps and no typing while the panel is open.
    assert!(
        phone
            .window
            .press("Page action", "", |n| phone.live.views.parent(n))
            .is_none()
    );
    assert!(
        phone
            .window
            .write("hi", "Note", |n| phone.live.views.parent(n))
            .is_none()
    );

    // Page below still updates live when state changes.
    phone.press("Bump below", "");
    assert!(phone.has("live 1") && phone.has("Confirm?"));

    // Covered page starts no automatic fetch even after `fresh for 5s` passes.
    phone.tick(60_000);
    assert!(phone.waits().is_empty());

    // Closing the panel starts the stale fetch right away.
    phone.press("Yes", "");
    assert!(!phone.has("Confirm?"));
    assert_eq!(phone.waits().len(), 1);
    // Reopening a panel while that fetch is already running lets it finish and update the page below.
    phone.press("Open", "");
    phone.answer();
    assert!(phone.has("300 seats") && phone.has("Confirm?"));
}

#[test]
fn over_dismissal_nesting_page_cover_and_back_gesture() {
    let mut phone = Phone::new(
        r#"
        state log_out = "init"
        fn ask_first() -> text! { ask(First()) ?? "" }
        fn stop_soon() -> int! {
          wait(1s)
          fail("done")
        }
        screen FullPage() {
          text("Full page")
          button("Leave full") { back() }
        }
        screen Second() -> text over sheet {
          text("Second sheet")
          button("Pick two") { back("two") }
        }
        screen First() -> text over dialog {
          text("First dialog")
          button("More") {
            let sub = ask(Second()) else {
              log_out = "sub nil"
              return
            }
            back(sub)
          }
          button("Open full") { go(FullPage()) }
          button("Pick one") { back("one") }
        }
        screen SheetAsk() -> bool over sheet {
          text("Pull me")
          button("Accept") { back(true) }
        }
        screen Home() {
          text("Home {log_out}")
          button("Dialog") {
            let got = ask(First()) else {
              log_out = "nil"
              return
            }
            log_out = got
          }
          button("Sheet") {
            let got = ask(SheetAsk()) else {
              log_out = "sheet nil"
              return
            }
            log_out = "{got}"
          }
          button("Race") {
            let first, stopped = together(ask_first(), stop_soon()) else {
              log_out = "raced"
              return
            }
            if first != "" && stopped > 0 { log_out = "done" }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // 1. Tap outside (on the scrim) closes with nil.
    phone.press("Dialog", "");
    assert!(phone.has("First dialog"));
    let over = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    let mut tap_scrim = vec![1];
    tap_scrim.extend(over.to_le_bytes());
    tap_scrim.extend([0; 8]);
    phone.live.deliver(&mut phone.said, &tap_scrim).unwrap();
    phone.draw();
    assert!(phone.has("Home nil") && !phone.has("First dialog"));

    // 2. Back gesture cancelled leaves panel open and does not peek; back finishes with nil.
    phone.press("Dialog", "");
    phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
    phone.draw();
    assert!(phone.has("First dialog"));
    let page = phone.window.screen.nodes[&WINDOW].kids[0];
    assert!(phone.window.screen.nodes[&page].follows.is_empty());
    phone.live.deliver(&mut phone.said, &[14, 0, 0]).unwrap();
    phone.draw();
    assert!(phone.has("First dialog"));
    phone.back();
    assert!(phone.has("Home nil") && !phone.has("First dialog"));

    // 3. Pulling a sheet away closes with nil.
    phone.press("Sheet", "");
    assert!(phone.has("Pull me"));
    rests(&mut phone, "Pull me", 1);
    assert!(phone.has("Home sheet nil") && !phone.has("Pull me"));

    // 4. When nobody waits any more (`together` fails), the panel closes automatically.
    phone.press("Race", "");
    assert!(phone.has("First dialog"));
    phone.answer();
    assert!(phone.has("Home raced") && !phone.has("First dialog"));

    // 5. Panel over panel: all 3 drawn in order, only top reachable, back closes top first.
    phone.press("Dialog", "");
    phone.press("More", "");
    assert!(phone.has("Home raced") && phone.has("First dialog") && phone.has("Second sheet"));
    assert_eq!(phone.window.screen.nodes[&WINDOW].kids.len(), 3);
    assert!(
        phone
            .window
            .press("Pick one", "", |n| phone.live.views.parent(n))
            .is_none()
    );
    phone.back();
    assert!(phone.has("Home sub nil") && phone.has("First dialog") && !phone.has("Second sheet"));

    // 6. Page opened from a panel covers all; predictive back reveals page + panel below it.
    phone.press("Open full", "");
    assert!(phone.has("Full page") && !phone.has("First dialog") && !phone.has("Home sub nil"));
    // Start back gesture: Home + First reappear under FullPage, with FullPage last (on top).
    phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
    phone.draw();
    assert!(phone.has("Full page") && phone.has("First dialog") && phone.has("Home sub nil"));
    let kids = &phone.window.screen.nodes[&WINDOW].kids;
    let full_root = *kids.last().unwrap();
    assert!(!phone.window.screen.nodes[&full_root].follows.is_empty());
    // Cancel back gesture: Home + First go back to sleep.
    phone.live.deliver(&mut phone.said, &[14, 0, 0]).unwrap();
    phone.draw();
    assert!(phone.has("Full page") && !phone.has("First dialog") && !phone.has("Home sub nil"));
    // Close FullPage: Home + First come back and First can still answer Home.
    phone.back();
    assert!(phone.has("Home sub nil") && phone.has("First dialog") && !phone.has("Full page"));
    phone.press("Pick one", "");
    assert!(phone.has("Home one") && !phone.has("First dialog"));
}

#[test]
fn over_panel_enters_and_exits_with_motion_and_respects_less_motion() {
    let source = r#"
        state result = "waiting"
        screen Sure() -> bool over dialog {
          text("Confirm action")
          button("Yes") { back(true) }
        }
        screen Home() {
          text("State {result}")
          button("Ask") {
            let yes = ask(Sure()) else { return }
            result = if yes { "done" } else { "no" }
          }
          button("Tap after") { result = "tapped" }
        }
        fn main() { open(Home()) }
    "#;
    let mut phone = Phone::moving(source);
    let base_nodes = phone.window.screen.nodes.len();
    phone.press("Ask", "");
    assert!(phone.has("Confirm action"));
    assert!(!phone.window.screen.motions.is_empty());

    // Closing with `back(true)` answers immediately while the dialog exits over 200ms.
    phone.press("Yes", "");
    assert!(phone.has("State done"));
    assert!(phone.has("Confirm action"));
    assert_eq!(phone.live.next_tick(), Some(1_200));
    // Exiting overlay no longer blocks taps on the page below.
    let exiting = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    assert_eq!(phone.window.screen.nodes[&exiting].hears, 0);
    phone.press("Tap after", "");
    assert!(phone.has("State tapped"));
    phone.tick(1_200);
    assert!(!phone.has("Confirm action"));
    assert_eq!(phone.window.screen.nodes.len(), base_nodes);

    // With `less_motion` (as in tests), closing drops it at once with no exit timer.
    let mut still = Phone::new(source);
    still.press("Ask", "");
    still.press("Yes", "");
    assert!(still.has("State done") && !still.has("Confirm action"));
    assert_eq!(still.live.next_tick(), None);
}

/// The shade of an `above` fades by itself while what lies in it keeps its opacity and moves by its own exit.
#[test]
fn the_shade_of_above_fades_alone_and_the_body_keeps_its_own_motion() {
    let source = r#"
        state sheet_open = false
        state dialog_open = false
        state plain_open = false
        fn close() { sheet_open = false  dialog_open = false  plain_open = false }
        screen Home() {
          button("Sheet") { sheet_open = true }
          sheet(sheet_open, close) { text("Sheet body") }
          button("Dialog") { dialog_open = true }
          dialog(dialog_open, close) { text("Dialog body") }
          button("Plain") { plain_open = true }
          if plain_open {
            above(close, shade: 0.4) {
              box(pad: 16) {
                tap { }
                text("Plain body")
              }
            }
          }
        }
        fn main() { open(Home()) }
    "#;
    // A sheet slides down with its opacity kept; only the shade's fill goes clear.
    let mut phone = Phone::moving(source);
    phone.press("Sheet", "");
    phone.back();
    let root = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    let panel = phone.window.screen.nodes[&root].kids[0];
    let above = &phone.window.screen.nodes[&root];
    assert_eq!(above.look.opacity, 1.0);
    assert_eq!(above.look.fill, Color::Is(0));
    let slide = &phone.window.screen.nodes[&panel];
    assert_eq!(slide.look.opacity, 1.0);
    let y = slide.place[1];
    phone.tick(1_200);
    assert!(!phone.has("Sheet body"));
    let _ = y;

    // A dialog grows out with its own fade and scale.
    phone.press("Dialog", "");
    phone.back();
    let root = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    let panel = phone.window.screen.nodes[&root].kids[0];
    assert_eq!(phone.window.screen.nodes[&root].look.opacity, 1.0);
    assert_eq!(phone.window.screen.nodes[&root].look.fill, Color::Is(0));
    assert_eq!(phone.window.screen.nodes[&panel].look.opacity, 0.0);
    phone.tick(1_500);

    // A body without its own exit stays until the shade has gone, then leaves with it.
    phone.press("Plain", "");
    phone.back();
    let root = *phone.window.screen.nodes[&WINDOW].kids.last().unwrap();
    let body = phone.window.screen.nodes[&root].kids[0];
    assert_eq!(phone.window.screen.nodes[&root].look.opacity, 1.0);
    assert_eq!(phone.window.screen.nodes[&root].look.fill, Color::Is(0));
    assert_eq!(phone.window.screen.nodes[&body].look.opacity, 1.0);
    phone.tick(1_700);
    assert!(!phone.has("Plain body"));
}

#[test]
fn over_survives_ota_update_and_panel_page_switch() {
    let v1 = r#"
        state answer = "none"
        screen Sure(name: text) -> bool over dialog {
          state step = 0
          text("Old {name} {step}")
          button("Step") { step += 1 }
          button("Yes") { back(true) }
        }
        screen Home() {
          text("Page {answer}")
          button("Ask") {
            let yes = ask(Sure("trip")) else {
              answer = "nil"
              return
            }
            answer = if yes { "yes" } else { "no" }
          }
        }
        fn main() { open(Home()) }
    "#;
    let mut phone = Phone::new(v1);
    phone.press("Ask", "");
    phone.press("Step", "");
    assert!(phone.has("Page none") && phone.has("Old trip 1"));

    // OTA update while dialog is open keeps Home below, dialog state, and pending ask caller.
    let v2 = v1.replace("Old {name}", "New {name}");
    phone.update(&v2);
    assert!(phone.has("Page none") && phone.has("New trip 1"));

    // OTA update changing the screen from panel to full page hides Home below.
    let v3 = v2.replace("-> bool over dialog", "-> bool");
    phone.update(&v3);
    assert!(!phone.has("Page none") && phone.has("New trip 1"));

    // OTA update changing it back to `over dialog` brings Home below back and still answers.
    phone.update(&v2);
    assert!(phone.has("Page none") && phone.has("New trip 1"));
    phone.press("Yes", "");
    assert!(phone.has("Page yes") && !phone.has("New trip 1"));
    // Once the v1 task that called `ask` finishes, only the newest version remains.
    assert_eq!(phone.live.versions().count(), 1);

    // OTA update removing an open panel closes it and answers nil.
    phone.press("Ask", "");
    assert!(phone.has("New trip 0"));
    let v4 = r#"
        state answer = "none"
        screen Home() {
          text("Page {answer}")
        }
        fn main() { open(Home()) }
    "#;
    phone.update(v4);
    assert!(phone.has("Page nil") && !phone.has("New trip 0"));
}

#[test]
fn over_requires_screen_over_capability_only_when_used() {
    assert!(drip_engine::live::own_effects().any(|e| e == "screen.over"));

    let asks_of = |code: &str| {
        let app = app(code);
        let main = app.decls.iter().position(|d| d.name == "main").unwrap();
        let built = build_to_run(&app, &[main]).unwrap();
        built.asks().into_iter().map(|a| a.name).collect::<Vec<_>>()
    };

    let page_only = asks_of(
        r#"
        screen Sure() -> bool { button("Yes") { back(true) } }
        screen Home() { button("Ask") { let _x = ask(Sure()) } }
        fn main() { open(Home()) }
        "#,
    );
    assert!(
        !page_only.iter().any(|n| n == "screen.over"),
        "{page_only:?}"
    );

    let with_over = asks_of(
        r#"
        screen Sure() -> bool over dialog { button("Yes") { back(true) } }
        screen Home() { button("Ask") { let _x = ask(Sure()) } }
        fn main() { open(Home()) }
        "#,
    );
    assert!(
        with_over.iter().any(|n| n == "screen.over"),
        "{with_over:?}"
    );
}

#[test]
fn pad_for_the_sides_mirrors_and_transitions() {
    let mut phone = Phone::moving(
        r#"
        theme Base {
          space { small: 8  medium: 12  large: 20 }
        }
        look box.card {
          pad_x: .medium
          pad_y: .small
          selected { pad_start: .large }
        }
        look box.top_only { pad_top: 10 }
        state on = false
        screen Home() {
          button("Toggle") { on = !on }
          button("Grow") { Base.with(space_scale: 2).use() }
          box(.card, width: 200, fill: #FFFFFF) {
            says(.Tab, on:)
            box(width: .fill, height: 20, fill: #111111, transition: 200ms) { text("inside") }
          }
          box(.card, pad_top: 0, width: 200, fill: #FFFFFF) {
            box(width: .fill, height: 20, fill: #111111) { text("flat_top") }
          }
          box(.top_only, pad: 4, width: 200, fill: #FFFFFF) {
            box(width: .fill, height: 20, fill: #111111) { text("all_four") }
          }
          box(pad_start: 6, pad_end: 18, pad_top: 4, pad_bottom: 10, width: 200, fill: #FFFFFF) {
            box(width: .fill, height: 20, fill: #111111) { text("four") }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // Insets `[left, right, top, bottom]` of the box holding this label inside its padded parent.
    let insets = |phone: &Phone, label: &str| {
        let nodes = &phone.window.screen.nodes;
        let text_id = phone
            .window
            .parts()
            .into_iter()
            .find_map(|it| it.text.filter(|t| t.1 == label).map(|t| t.0))
            .expect(label);
        let inner_id = nodes[&text_id].parent.unwrap();
        let outer_id = nodes[&inner_id].parent.unwrap();
        let inner = nodes[&inner_id].place;
        let outer = nodes[&outer_id].place;
        [
            inner[0],
            outer[2] - inner[0] - inner[2],
            inner[1],
            outer[3] - inner[1] - inner[3],
        ]
    };

    assert_eq!(insets(&phone, "inside"), [12, 12, 8, 8]);
    assert_eq!(insets(&phone, "flat_top"), [12, 12, 0, 8]);
    assert_eq!(insets(&phone, "all_four"), [4, 4, 4, 4]);
    assert_eq!(insets(&phone, "four"), [6, 18, 4, 10]);

    // `selected { pad_start: .large }` changes only the start side, and the child moves with its transition.
    let before = phone.window.screen.motions.len();
    phone.press("Toggle", "");
    assert_eq!(insets(&phone, "inside"), [20, 12, 8, 8]);
    assert!(phone.window.screen.motions.len() >= before && !phone.window.screen.motions.is_empty());

    // Right-to-left mirrors start and end.
    let mut rtl = Window::begins();
    rtl[39] = 1;
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    assert_eq!(insets(&phone, "inside"), [12, 20, 8, 8]);
    assert_eq!(insets(&phone, "four"), [18, 6, 4, 10]);

    // Theme space scale scales named spaces, not literal numbers.
    phone.press("Grow", "");
    assert_eq!(insets(&phone, "inside"), [24, 40, 16, 16]);
    assert_eq!(insets(&phone, "flat_top"), [24, 24, 0, 16]);
    assert_eq!(insets(&phone, "four"), [18, 6, 4, 10]);
}

#[test]
fn corners_for_each_corner_mirror_and_override() {
    let mut phone = Phone::moving(
        r#"
        theme Base {
          corners { small: 4  card: 16  large: 24 }
        }
        look box.group_top {
          corners: .small
          corners_top: .card
          selected { corners_top_start: .large }
        }
        look box.top_only { corners_top: 14 }
        state on = false
        screen Home() {
          button("Toggle") { on = !on }
          button("Grow") { Base.with(corner_scale: 2).use() }
          box(.group_top, fill: #FFFFFF) {
            says(.Tab, on:)
            text("first")
          }
          box(.group_top, corners_bottom: 0, fill: #FFFFFF) { text("flat_bottom") }
          box(.top_only, corners: 6, fill: #FFFFFF) { text("all_four") }
          box(corners_start: 10, corners_end: 2, fill: #FFFFFF) { text("sides") }
          box(corners_top_start: 2, corners_top_end: 6, corners_bottom_end: 10, corners_bottom_start: 14, fill: #FFFFFF) {
            text("four")
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // `[top-left, top-right, bottom-right, bottom-left]` of the box holding this label.
    let corners_of = |phone: &Phone, label: &str| {
        let nodes = &phone.window.screen.nodes;
        let text_id = phone
            .window
            .parts()
            .into_iter()
            .find_map(|it| it.text.filter(|t| t.1 == label).map(|t| t.0))
            .expect(label);
        let box_id = nodes[&text_id].parent.unwrap();
        nodes[&box_id].look.corners
    };

    assert_eq!(corners_of(&phone, "first"), [16.0, 16.0, 4.0, 4.0]);
    assert_eq!(corners_of(&phone, "flat_bottom"), [16.0, 16.0, 0.0, 0.0]);
    assert_eq!(corners_of(&phone, "all_four"), [6.0, 6.0, 6.0, 6.0]);
    assert_eq!(corners_of(&phone, "sides"), [10.0, 2.0, 2.0, 10.0]);
    assert_eq!(corners_of(&phone, "four"), [2.0, 6.0, 10.0, 14.0]);

    // `selected { corners_top_start: .large }` changes only the start-top corner.
    phone.press("Toggle", "");
    assert_eq!(corners_of(&phone, "first"), [24.0, 16.0, 4.0, 4.0]);

    // Right-to-left mirrors start and end corners (`[te, ts, bs, be]`).
    let mut rtl = Window::begins();
    rtl[39] = 1;
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    assert_eq!(corners_of(&phone, "first"), [16.0, 24.0, 4.0, 4.0]);
    assert_eq!(corners_of(&phone, "sides"), [2.0, 10.0, 10.0, 2.0]);
    assert_eq!(corners_of(&phone, "four"), [6.0, 2.0, 14.0, 10.0]);

    // Theme corner scale scales named corners, not literal numbers.
    phone.press("Grow", "");
    assert_eq!(corners_of(&phone, "first"), [32.0, 48.0, 8.0, 8.0]);
    assert_eq!(corners_of(&phone, "flat_bottom"), [32.0, 32.0, 0.0, 0.0]);
    assert_eq!(corners_of(&phone, "four"), [6.0, 2.0, 14.0, 10.0]);
}

#[test]
fn image_takes_corners_from_input_and_theme() {
    let mut phone = Phone::new(
        r#"
        theme Base {
          corners { thumb: 16 }
        }
        look image.thumb { corners: .thumb }
        screen Home() {
          button("Grow") { Base.with(corner_scale: 2).use() }
          image(picture("logo.png"), corners: 12, width: 64, height: 64)
          image(picture("badge.png"), .thumb, width: 64, height: 64)
          image(picture("card.png"), corners_top: 12, corners_bottom_start: 8)
          icon("star", corners_end: 4)
        }
        fn main() { open(Home()) }
        "#,
    );
    let corner_of = |phone: &Phone, path: &str| {
        phone
            .window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Image {
                    source, corners, ..
                }) if source == path => Some(*corners),
                _ => None,
            })
            .expect(path)
    };
    assert_eq!(corner_of(&phone, "pictures/logo.png"), [12.0; 4]);
    assert_eq!(corner_of(&phone, "pictures/badge.png"), [16.0; 4]);
    phone.press("Grow", "");
    assert_eq!(corner_of(&phone, "pictures/logo.png"), [12.0; 4]);
    assert_eq!(corner_of(&phone, "pictures/badge.png"), [32.0; 4]);
    assert_eq!(
        corner_of(&phone, "pictures/card.png"),
        [12.0, 12.0, 0.0, 8.0]
    );
    assert_eq!(corner_of(&phone, "icons/star.png"), [0.0, 4.0, 4.0, 0.0]);
    let mut rtl = Window::begins();
    rtl[39] = 1;
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    assert_eq!(
        corner_of(&phone, "pictures/card.png"),
        [12.0, 12.0, 8.0, 0.0]
    );
    assert_eq!(corner_of(&phone, "icons/star.png"), [4.0, 0.0, 0.0, 4.0]);
}

#[test]
fn spring_transitions_work_in_looks_parts_themes_if_and_exit() {
    use drip_engine::layout::Motion;

    let mut phone = Phone::moving(
        r#"
        theme Base {
          colors { page: #FFFFFF  card: #EEEEEE  ink: #111111  accent: #1F5AE0 }
          look card.slot { transition: spring(240, damping: 0.75) }
        }
        theme Bouncy from Base {
          look card.slot { transition: spring(400, damping: 0.6) }
        }
        look card.note { enter: .Fade  exit: .Grow  transition: spring() }
        look box.cond {
          transition: spring(300, damping: 1)
          less_motion { transition: 0ms }
        }
        state shown = true
        state fast = false
        state bad_k = 0.0
        state bad_d = -2.0
        state rows = ["A", "B", "C"]
        screen Home() {
          let chosen = if fast { 150ms } else { spring(250, damping: 0.9) }
          let flip = if fast { spring(250, damping: 0.9) } else { 150ms }
          button("Toggle") { shown = !shown }
          button("Fast") { fast = !fast }
          button("Theme") { Theme.use(Bouncy.with(colors: ["accent": #112233])) }
          button("NaN") {
            bad_k = 0.0 / 0.0
            bad_d = 1.0 / 0.0
          }
          button("Swap") { rows = ["C", "A", "B"] }
          if shown { card(.note) { text("Note") } }
          card(.slot) { text("Slot") }
          box(.cond, transition: chosen) { text("Cond") }
          box(transition: flip) { text("Flip") }
          box(transition: spring(bad_k, damping: bad_d)) { text("Safe") }
          list(rows) { name => box(transition: spring()) { text(name) } }
        }
        fn main() { open(Home()) }
        "#,
    );
    let motions = &phone.window.screen.motions;
    let has_spring = |motions: &[Motion], k: f32, ratio: f32| {
        let want_c = 2.0 * ratio * k.sqrt();
        motions.iter().any(|m| match *m {
            Motion::Spring { stiffness, damping } => {
                (stiffness - k).abs() < 0.01 && (damping - want_c).abs() < 0.01
            }
            _ => false,
        })
    };
    // Default spring (300, 0.8), theme Base spring (240, 0.75), part `if` spring (250, 0.9), and safe fallback for bad_k/bad_d (300, 0.8).
    assert!(has_spring(motions, 300.0, 0.8), "{motions:?}");
    assert!(has_spring(motions, 240.0, 0.75), "{motions:?}");
    assert!(has_spring(motions, 250.0, 0.9), "{motions:?}");

    // Switching to a user theme (`Bouncy.with(..)`) inherits Bouncy's spring (400, 0.6).
    phone.press("Theme", "");
    assert!(
        has_spring(&phone.window.screen.motions, 400.0, 0.6),
        "{:?}",
        phone.window.screen.motions
    );

    // Toggling `if` switches to timed 150ms.
    phone.press("Fast", "");
    assert!(
        phone
            .window
            .screen
            .motions
            .iter()
            .any(|m| matches!(*m, Motion::Time { ms, .. } if (ms - 150.0).abs() < 0.1)),
        "{:?}",
        phone.window.screen.motions
    );

    // Runtime NaN / Inf fall back to safe defaults without error.
    phone.press("NaN", "");
    assert!(phone.has("Safe"));

    // List rows can move with a spring.
    phone.press("Swap", "");
    assert!(phone.has("C"));

    // Exit with default spring stays until settling time (506ms from t=1000), then is removed.
    assert!(phone.has("Note"));
    phone.press("Toggle", "");
    assert!(phone.has("Note"));
    assert_eq!(phone.live.next_tick(), Some(1_506));
    phone.live.tick(&mut phone.said, 1_505);
    phone.draw();
    assert!(phone.has("Note"));
    phone.live.tick(&mut phone.said, 1_506);
    phone.draw();
    assert!(!phone.has("Note"));
    assert_eq!(phone.live.next_tick(), None);

    // With `less_motion`, `enter` and `exit` happen at once.
    let still = Window::event(false, false);
    phone.live.deliver(&mut phone.said, &still).unwrap();
    phone.draw();
    phone.press("Toggle", "");
    assert!(phone.has("Note"));
    phone.press("Toggle", "");
    assert!(!phone.has("Note"));
    assert_eq!(phone.live.next_tick(), None);
}

#[test]
fn bad_spring_values_fail_at_build_time() {
    for (code, want) in [
        ("look card { transition: spring(0) }", "E070"),
        ("look card { transition: spring(-100) }", "E070"),
        ("look card { transition: spring(300, damping: 0) }", "E070"),
        (
            "look card { transition: spring(300, damping: -0.5) }",
            "E070",
        ),
        ("look card { transition: spring(0.0 / 0.0) }", "E070"),
        ("look card { transition: spring(1.0 / 0.0) }", "E070"),
        ("look card { transition: .Spring(0, 0.8) }", "E070"),
        ("look card { transition: spring(\"fast\") }", "E010"),
        (
            "look card { transition: spring(300, damping: true) }",
            "E010",
        ),
        ("look card { transition: 300 }", "E010"),
    ] {
        let checked = drip_compiler::check(&[Source {
            name: "app",
            text: code,
            plugin: false,
        }]);
        assert!(
            checked.errors.iter().any(|e| e.code == want),
            "{code}: expected {want}, got {:?}",
            checked.errors
        );
    }
}

#[test]
fn clip_cuts_off_children_in_look_state_roller_and_width_transition() {
    let mut phone = Phone::new(
        r#"
        state digit = 0
        state wide = false
        state on = false

        look box.framed {
          clip: true
          corners: 12
        }
        look box.dynamic {
          selected { clip: true }
        }

        screen Home() {
          button("Next") { digit += 1 }
          button("Wide") { wide = !wide }
          button("Select") { on = !on }

          // 1. Digit roller: fixed-size clipped box around a shifting column.
          box(width: 40, height: 52, clip: true) {
            column(move_y: -52 * digit, transition: 400ms) {
              for n in 0..10 {
                box(height: 52) { text("d{n}") }
              }
            }
          }

          // 2. Narrow box with width transition: direct text wraps, fixed inner width stays one line.
          box(width: if wide { 160 } else { 40 }, clip: true, transition: 200ms) {
            text("Wrap me across lines")
          }
          box(width: if wide { 160 } else { 40 }, clip: true, transition: 200ms) {
            box(width: 160) { text("Cut without wrapping") }
          }

          // 3. Look, inline override, selected state, and zoom staying cut regardless of clip.
          box(.framed, width: 80, height: 30) { text("framed") }
          box(.framed, clip: false, width: 80, height: 30) { text("unframed") }
          box(.dynamic, width: 80, height: 30) {
            says(.Tab, on: on)
            text("dynamic")
          }
          zoom(3, clip: false) { text("zoomed") }
        }

        fn main() { open(Home()) }
        "#,
    );

    let text_node = |phone: &Phone, label: &str| {
        phone
            .window
            .parts()
            .into_iter()
            .find_map(|part| {
                part.text
                    .filter(|(_, words)| words == label)
                    .map(|(id, _)| id)
            })
            .expect(label)
    };
    let parent_of = |phone: &Phone, child: u32| {
        phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| node.kids.contains(&child).then_some(id))
            .expect("parent")
    };

    let place_of = |phone: &Phone, id: u32| phone.window.screen.nodes[&id].place;

    // Digit roller: outer box is 40x52 with cut_off, inner column is 520 tall (shown from frame 1 because of `transition`) and shifts down.
    let d0 = text_node(&phone, "d0");
    let d0_box = parent_of(&phone, d0);
    let roller_col = parent_of(&phone, d0_box);
    let roller_box = parent_of(&phone, roller_col);
    assert!(phone.window.screen.nodes[&roller_box].look.cut_off);
    assert_eq!(&place_of(&phone, roller_box)[2..], &[40, 52]);
    assert_eq!(place_of(&phone, roller_col)[3], 520);
    assert_eq!(phone.window.screen.nodes[&roller_col].look.shift[1], 0.0);

    phone.press("Next", "");
    assert_eq!(phone.window.screen.nodes[&roller_col].look.shift[1], -52.0);
    assert!(!phone.window.screen.motions.is_empty());

    // Direct text in a 40-wide clipped box wraps (taller than at width 160);
    // fixed-width inner box keeps the text at width 160 and single-line height.
    let wrapped_narrow = place_of(&phone, text_node(&phone, "Wrap me across lines"));
    let clipped_text_narrow = text_node(&phone, "Cut without wrapping");
    let clipped_inner_narrow = parent_of(&phone, clipped_text_narrow);
    let clipped_outer_narrow = parent_of(&phone, clipped_inner_narrow);
    assert!(
        phone.window.screen.nodes[&clipped_outer_narrow]
            .look
            .cut_off
    );
    assert_eq!(place_of(&phone, clipped_outer_narrow)[2], 40);
    assert_eq!(place_of(&phone, clipped_inner_narrow)[2], 160);
    let clipped_narrow_h = place_of(&phone, clipped_text_narrow)[3];

    phone.press("Wide", "");
    let wrapped_wide = place_of(&phone, text_node(&phone, "Wrap me across lines"));
    let clipped_wide_h = place_of(&phone, text_node(&phone, "Cut without wrapping"))[3];
    assert!(
        wrapped_narrow[3] > wrapped_wide[3],
        "direct text wrapped at 40: narrow={wrapped_narrow:?} wide={wrapped_wide:?}"
    );
    assert_eq!(clipped_narrow_h, clipped_wide_h);

    // Look, override, selected state, and zoom.
    let framed_box = parent_of(&phone, text_node(&phone, "framed"));
    assert!(phone.window.screen.nodes[&framed_box].look.cut_off);
    assert_eq!(
        phone.window.screen.nodes[&framed_box].look.corners,
        [12.0; 4]
    );

    // `unframed` overrides `clip: false`, keeping `corners: 12` from `.framed`.
    let unframed_box = parent_of(&phone, text_node(&phone, "unframed"));
    assert!(!phone.window.screen.nodes[&unframed_box].look.cut_off);
    assert_eq!(
        phone.window.screen.nodes[&unframed_box].look.corners,
        [12.0; 4]
    );

    let dynamic_box = parent_of(&phone, text_node(&phone, "dynamic"));
    assert!(!phone.window.screen.nodes[&dynamic_box].look.cut_off);
    phone.press("Select", "");
    assert!(phone.window.screen.nodes[&dynamic_box].look.cut_off);

    let zoom_inner = parent_of(&phone, text_node(&phone, "zoomed"));
    let zoom_box = parent_of(&phone, zoom_inner);
    assert!(phone.window.screen.nodes[&zoom_box].look.cut_off);
}

#[test]
fn moving_look_fields_take_plain_numbers_in_if_match_and_or_else() {
    let mut phone = Phone::new(
        r#"
enum Pose { Flat, Tilted, Spin }
state dim = true
state pose = Pose.Flat
state custom: Moving? = nil

screen Home() {
  column {
    box(
      opacity: if dim { 0.6 } else { 1 },
      scale: if dim { 0.9 } else { 1 },
      move_x: if dim { -12 } else { 0 },
      move_y: custom ?? if dim { 8.5 } else { 0 },
      rotate: match pose { .Flat => 0, .Tilted => 45.5, .Spin => steps(200ms, [0: 0, 100: 90]) },
    ) {
      text("target")
    }
    button("Flip") { dim = !dim }
    button("Tilt") { pose = .Tilted }
    button("Custom") { custom = .Is(24) }
  }
}

fn main() { go(Home()) }
"#,
    );

    let target = |phone: &Phone| {
        let text_id = phone
            .window
            .texts()
            .into_iter()
            .find_map(|(id, text)| (text == "target").then_some(id))
            .expect("target text");
        let box_id = phone.window.screen.nodes[&text_id].parent.expect("parent");
        phone.window.screen.nodes[&box_id].look.clone()
    };

    let look = target(&phone);
    assert!((look.opacity - 0.6).abs() < 0.001, "{}", look.opacity);
    assert!((look.scale - 0.9).abs() < 0.001, "{}", look.scale);
    assert_eq!(look.shift, [-12.0, 8.5]);
    assert_eq!(look.turn, 0.0);

    phone.press("Flip", "");
    phone.press("Tilt", "");
    let look = target(&phone);
    assert!((look.opacity - 1.0).abs() < 0.001, "{}", look.opacity);
    assert!((look.scale - 1.0).abs() < 0.001, "{}", look.scale);
    assert_eq!(look.shift, [0.0, 0.0]);
    assert!((look.turn - 45.5).abs() < 0.001, "{}", look.turn);

    phone.press("Custom", "");
    let look = target(&phone);
    assert_eq!(look.shift, [0.0, 24.0]);
}

#[test]
fn for_loop_finds_items_by_key_and_keeps_state_saved_and_focus() {
    let mut phone = Phone::new(
        r#"
        type Item { key id: text, name: text }
        state items = [
          Item { id: "a", name: "Alpha" }
          Item { id: "b", name: "Beta" }
          Item { id: "c", name: "Gamma" }
        ]
        view Row(item: Item) {
          state taps = 0
          saved note = ""
          box(transition: 200ms) {
            button("{item.name}:{taps}") { taps += 1 }
            input(value: note, hint: "Note {item.id}") { new => note = new }
          }
        }
        fn prepend(first: Item, rest: [Item]) -> [Item] {
          var out = [first]
          for one in rest { out.push(one) }
          return out
        }
        screen Home() {
          column {
            button("Prepend") { items = prepend(Item { id: "z", name: "Zeta" }, items) }
            button("DropA") { items = items.filter(it => it.id != "a") }
            button("Swap") { items = [items[1], items[0]] }
            for item in items { Row(item) }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let node_of = |phone: &Phone, label: &str| {
        phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| match &node.content {
                Some(Content::Text(p)) if p.pieces.iter().any(|it| it.text == label) => Some(id),
                _ => None,
            })
            .expect(label)
    };
    let field_of = |phone: &Phone, hint: &str| {
        phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| match &node.content {
                Some(Content::Input(input)) if input.hint == hint => Some(id),
                _ => None,
            })
            .expect(hint)
    };

    // Tap Alpha and Beta, focus Beta's field and write into it.
    phone.press("Alpha:0", "");
    phone.press("Beta:0", "");
    assert!(phone.has("Alpha:1") && phone.has("Beta:1"));
    let beta_node = node_of(&phone, "Beta:1");
    let beta_field = field_of(&phone, "Note b");
    // Focus Beta's field (event 7 = focus).
    let mut focus_bytes = vec![7];
    focus_bytes.extend(beta_field.to_le_bytes());
    focus_bytes.push(1);
    phone.live.deliver(&mut phone.said, &focus_bytes).unwrap();
    phone.write("hello", "Note b");
    // Verify `saved note` was written and focus was not lost on prepend/drop/swap.
    let note_of = |phone: &Phone, id: drip_engine::layout::Id| match &phone.window.screen.nodes[&id]
        .content
    {
        Some(Content::Input(input)) => input.value.clone(),
        _ => panic!("not an input"),
    };
    assert_eq!(note_of(&phone, beta_field), "hello");

    // Prepend Zeta: Alpha and Beta keep their state, saved value, node ID and field node ID.
    let drawn_before = phone.live.views.drawn;
    phone.press("Prepend", "");
    assert!(phone.has("Zeta:0") && phone.has("Alpha:1") && phone.has("Beta:1"));
    assert_eq!(node_of(&phone, "Beta:1"), beta_node);
    assert_eq!(field_of(&phone, "Note b"), beta_field);
    assert_eq!(note_of(&phone, beta_field), "hello");
    // Only Home + new Row("z") were drawn (existing rows were not redrawn).
    assert_eq!(phone.live.views.drawn - drawn_before, 2);

    // Drop Alpha: Zeta and Beta keep their state and Beta keeps its node.
    phone.press("DropA", "");
    assert!(!phone.has("Alpha:1") && phone.has("Beta:1"));
    assert_eq!(node_of(&phone, "Beta:1"), beta_node);
    assert_eq!(field_of(&phone, "Note b"), beta_field);
    assert_eq!(note_of(&phone, beta_field), "hello");

    // Swap first two (Zeta and Beta): Beta keeps its node and state.
    phone.press("Swap", "");
    assert!(phone.has("Beta:1") && phone.has("Zeta:0"));
    assert_eq!(node_of(&phone, "Beta:1"), beta_node);
    assert_eq!(note_of(&phone, beta_field), "hello");
}

#[test]
fn for_loop_duplicates_nested_if_unkeyed_and_canvas() {
    let mut phone = Phone::new(
        r#"
        type Plain { label: text }
        state tags = ["a", "b", "a"]
        state groups = [1, 2]
        state show_extra = false
        state plains = [Plain { label: "one" }, Plain { label: "two" }]
        view Tag(name: text) {
          state n = 0
          button("{name}:{n}") { n += 1 }
        }
        view Cell(g: int, i: int) {
          state hits = 0
          button("c{g}-{i}:{hits}") { hits += 1 }
        }
        view PlainRow(p: Plain) {
          state c = 0
          button("p-{p.label}:{c}") { c += 1 }
        }
        fn prepend_plain(first: Plain, rest: [Plain]) -> [Plain] {
          var out = [first]
          for one in rest { out.push(one) }
          return out
        }
        screen Home() {
          column {
            button("DropB") { tags = ["a", "a"] }
            button("PrependGroup") { groups = [0, 1, 2] }
            button("ToggleExtra") { show_extra = !show_extra }
            button("PrependPlain") { plains = prepend_plain(Plain { label: "zero" }, plains) }
            for t in tags {
              if t == "b" && !show_extra { text("skip") }
              Tag(t)
            }
            for g in groups {
              row {
                for i in 0..2 {
                  if i == 0 || show_extra { Cell(g, i) }
                }
              }
            }
            for p in plains { PlainRow(p) }
            canvas("box", width: 40, height: 40) { w, h =>
              var out: [Figure] = []
              for g in groups { out.push(rect(g * 4, 0, 2, h, fill: .accent)) }
              return out
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // Tap second "a" (index 2) and cell c1-0 and plain "one".
    phone.press("c1-0:0", "");
    phone.press("p-one:0", "");
    assert!(phone.has("c1-0:1") && phone.has("p-one:1"));

    // Prepend group 0: nested keyed `for` keeps c1-0's state!
    phone.press("PrependGroup", "");
    assert!(phone.has("c0-0:0") && phone.has("c1-0:1") && phone.has("c2-0:0"));

    // Toggle `if` inside nested `for`: c1-0 keeps its state while c1-1 appears.
    phone.press("ToggleExtra", "");
    assert!(phone.has("c1-0:1") && phone.has("c1-1:0"));

    // Unkeyed record `Plain` stays by place: prepending shifts slot 0's state (c=1) onto "zero".
    phone.press("PrependPlain", "");
    assert!(phone.has("p-zero:1") && phone.has("p-one:0"));

    // Duplicate keys match by order: drop "b" between the two "a"s.
    phone.press("DropB", "");
    assert!(!phone.has("b:0"));
}

#[test]
fn for_loop_100_items_unchanged_and_front_insert_cost() {
    let mut phone = Phone::new(
        r#"
        type Row { key id: int, name: text }
        fn make() -> [Row] {
          var out: [Row] = []
          for i in 1..101 { out.push(Row { id: i, name: "R{i}" }) }
          return out
        }
        state rows = make()
        state tick = 0
        view Item(r: Row) {
          box { text(r.name) }
        }
        fn prepend_row(first: Row, rest: [Row]) -> [Row] {
          var out = [first]
          for one in rest { out.push(one) }
          return out
        }
        screen Home() {
          column {
            button("Tick") { tick += 1 }
            button("Front") { rows = prepend_row(Row { id: 0, name: "R0" }, rows) }
            text("t={tick}")
            for r in rows { Item(r) }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let d0 = phone.live.views.drawn;
    phone.press("Tick", "");
    // Only Home redrawn; all 100 unchanged Item views skipped.
    assert_eq!(phone.live.views.drawn - d0, 1);

    let d1 = phone.live.views.drawn;
    phone.press("Front", "");
    // Only Home + the 1 new Item(0) drawn; all 100 existing Item views kept.
    assert_eq!(phone.live.views.drawn - d1, 2);
}

#[test]
fn for_loop_break_continue_in_handlers_and_expressions_keeps_parents() {
    let mut phone = Phone::new(
        r#"
        enum Step { Stop, Go(v: int) }
        fn step_of(n: int) -> Step {
          if n == 2 { return .Stop }
          return .Go(n)
        }
        fn maybe_text(n: int) -> text? {
          if n == 2 { return nil }
          return "v{n}"
        }
        fn checked(n: int) -> int! {
          if n == 2 { fail("stop") }
          return n
        }
        state mode = 0
        state items = [1, 2, 3]
        view Badge(name: text) {
          state hits = 0
          button("{name}:{hits}") { hits += 1 }
        }
        screen Home() {
          column {
            button("Next") { mode += 1 }
            button("Prepend") { items = [0, 1, 2, 3] }
            // Case 0: break in `let .. else`
            // Case 1: continue in `let .. else`
            // Case 2: break in assignment `= .. else`
            // Case 3: continue in assignment `= .. else`
            // Case 4: break in `together(..) else`
            // Case 5: continue in `together(..) else`
            // Case 6: break in `match` inside `let`
            // Case 7: continue in `match` inside `let`
            // Case 8: break in `if` inside `let`
            // Case 9: continue in `if` inside `let`
            // Case 10: break in `if` as call input
            // Case 11: continue in `if` as call input
            column {
              text("inside_col")
              if mode == 0 {
                for n in items {
                  let s = maybe_text(n) else { break }
                  text("m0-{s}")
                }
              } else if mode == 1 {
                for n in items {
                  let s = maybe_text(n) else { continue }
                  text("m1-{s}")
                }
              } else if mode == 2 {
                for n in items {
                  var s = ""
                  s = maybe_text(n) else { break }
                  text("m2-{s}")
                }
              } else if mode == 3 {
                for n in items {
                  var s = ""
                  s = maybe_text(n) else { continue }
                  text("m3-{s}")
                }
              } else if mode == 4 {
                for n in items {
                  let a, b = together(checked(n), checked(n)) else { break }
                  text("m4-{a}-{b}")
                }
              } else if mode == 5 {
                for n in items {
                  let a, b = together(checked(n), checked(n)) else { continue }
                  text("m5-{a}-{b}")
                }
              } else if mode == 6 {
                for n in items {
                  let s = match step_of(n) { .Stop => { break }, .Go(v) => "ok{v}" }
                  text("m6-{s}")
                }
              } else if mode == 7 {
                for n in items {
                  let s = match step_of(n) { .Stop => { continue }, .Go(v) => "ok{v}" }
                  text("m7-{s}")
                }
              } else if mode == 8 {
                for n in items {
                  let s = if n == 2 { break } else { "ok{n}" }
                  text("m8-{s}")
                }
              } else if mode == 9 {
                for n in items {
                  let s = if n == 2 { continue } else { "ok{n}" }
                  text("m9-{s}")
                }
              } else if mode == 10 {
                for n in items {
                  text(if n == 2 { break } else { "m10-{n}" })
                }
              } else {
                for n in items {
                  text(if n == 2 { continue } else { "m11-{n}" })
                }
              }
              text("after_loop")
            }
            text("after_holder")
            // A loop whose only drawn view is inside a `let .. else` handler must still be keyed.
            for n in items {
              let found = maybe_text(n) else {
                Badge("fb{n}")
                continue
              }
              if found == "" { continue }
            }
            // A loop whose only drawn view is inside a `while` must still be keyed.
            for n in items {
              var k = 0
              while k < 1 {
                if n == 2 { Badge("wh{n}") }
                k += 1
              }
            }
            // A `return` inside a button handler inside a `for` in a `column` leaves only the handler.
            column {
              for n in items {
                button("ret-{n}") {
                  if n == 2 { return }
                }
              }
              text("after_ret_loop")
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let node_of = |phone: &Phone, label: &str| {
        phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, node)| match &node.content {
                Some(Content::Text(p)) if p.pieces.iter().any(|it| it.text == label) => Some(id),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    };

    for m in 0..=11 {
        let inside_col = node_of(&phone, "inside_col");
        let after_loop = node_of(&phone, "after_loop");
        let after_holder = node_of(&phone, "after_holder");
        let col_node = phone.live.views.parent(inside_col).unwrap();
        let outer_node = phone.live.views.parent(col_node).unwrap();
        assert_eq!(
            phone.live.views.parent(after_loop),
            Some(col_node),
            "mode {m}: after_loop must be a direct child of the inner column, not trapped inside the last item"
        );
        assert_eq!(
            phone.live.views.parent(after_holder),
            Some(outer_node),
            "mode {m}: after_holder must be a direct child of the outer column"
        );
        if m % 2 == 0 {
            // break stops before item 3
            assert!(!phone.has(&format!("m{m}-v3")) && !phone.has(&format!("m{m}-ok3")));
        } else {
            // continue skips item 2 and draws item 3
            assert!(
                phone.has(&format!("m{m}-v3"))
                    || phone.has(&format!("m{m}-3-3"))
                    || phone.has(&format!("m{m}-ok3"))
                    || phone.has("m11-3"),
                "mode {m} should draw item 3"
            );
        }
        if m < 11 {
            phone.press("Next", "");
        }
    }

    // Handler-drawn Badge("fb2") and while-drawn Badge("wh2") must keep their state when item 0 is prepended.
    phone.press("fb2:0", "");
    phone.press("wh2:0", "");
    assert!(phone.has("fb2:1") && phone.has("wh2:1"));
    phone.press("Prepend", "");
    assert!(phone.has("fb2:1") && phone.has("wh2:1"));

    // `return` directly inside a `for` in a `column` is rejected at check time.
    let bad = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen Home() { column { for x in [1, 2] { if x == 2 { return }  text(\"{x}\") } } }",
        plugin: false,
    }]);
    assert!(
        bad.errors.iter().any(|e| e.code == "E044"),
        "{:?}",
        bad.errors
    );
}

#[test]
fn shared_timetable_week_next_class_tomorrow_rapid_and_scrolled() {
    let source = r#"
        type Class { key id: text, day: int, start: int, end: int, name: text, room: text, tone: Color }
        let classes = [
          Class { id: "mon1", day: 0, start: 540, end: 590, name: "Operating Systems", room: "423", tone: #E2DFFF }
          Class { id: "mon2", day: 0, start: 600, end: 650, name: "Data Structures", room: "210", tone: #BEF7D6 }
          Class { id: "mon3", day: 0, start: 840, end: 940, name: "Computer Networks", room: "305", tone: #B9F3F6 }
          Class { id: "tue1", day: 1, start: 600, end: 650, name: "Probability and Statistics", room: "118", tone: #FFDFD1 }
          Class { id: "tue2", day: 1, start: 840, end: 890, name: "Operating Systems", room: "423", tone: #E2DFFF }
          Class { id: "wed1", day: 2, start: 480, end: 580, name: "Computer Networks", room: "305", tone: #B9F3F6 }
          Class { id: "thu1", day: 3, start: 540, end: 590, name: "Data Structures", room: "210", tone: #BEF7D6 }
        ]
        state day = 0
        state week = false
        state on_top = "mon1"
        state opened = ""
        screen Main() {
          scroll(width: .fill, height: .fill, fill: #FBF9F9) {
            column(width: .fill, pad: 16, gap: 12) {
              row(gap: 8) {
                button("Week") { week = !week }
                button("Tomorrow") { day = (day + 1) % 4 }
                button("Next class") { on_top = if on_top == "mon1" { "mon2" } else { "mon1" } }
              }
              if !week { Top() }
              if week { Week() } else { Day() }
            }
          }
        }
        view Top() {
          for one in classes {
            if one.id == on_top {
              box(shared: one.id, transition: 400ms, width: .fill, height: 180, corners: 36, pad: 20, fill: one.tone) {
                text(one.name, font: font("Sans", 24, bold: true))
                text("Room {one.room}")
              }
            }
          }
        }
        view Day() {
          column(width: .fill, gap: 8) {
            for one in classes.filter(it => it.day == day && it.id != on_top) {
              box(shared: one.id, transition: 400ms, width: .fill, corners: 20, pad: 14, fill: one.tone) {
                tap { opened = if opened == one.id { "" } else { one.id } }
                text(one.name)
                text("Room {one.room}")
                if opened == one.id { box(enter: .fade, exit: .fade) { text("Prof. Somebody, slot A1") } }
              }
            }
          }
        }
        view Week() {
          arranged(across, down) {
            for one in classes {
              box(shared: one.id, transition: 400ms, corners: 12, pad: 4, fill: one.tone) {
                tap {
                  day = one.day
                  week = false
                }
                text(one.room)
              }
            }
          }
        }
        fn across(area: Area) -> Placed {
          let wide = (area.room ?? 360) / 7
          return Placed { parts: classes.map(it => Place { at: it.day * wide, size: wide - 4 }) }
        }
        fn down(area: Area) -> Placed {
          return Placed { parts: classes.map(it => Place { at: (it.start - 480) * 0.8, size: (it.end - it.start) * 0.8 - 3 }) }
        }
        fn main() { open(Main()) }
    "#;
    let mut phone = Phone::new(source);
    // Turn motion on so `SHARE` changes are emitted.
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();

    // 1. "Week": mon1 (from Top!), mon2, mon3 all pair (3 flights); tue1/tue2/wed1/thu1 arrive normally.
    phone.press("Week", "");
    assert_eq!(phone.window.screen.shared.len(), 3);
    assert!(phone.has("118"));

    // 2. "Week" 3x quickly: every toggle pairs the 3 Monday classes cleanly without error.
    for _ in 0..3 {
        phone.press("Week", "");
        assert_eq!(phone.window.screen.shared.len(), 3);
    }
    // We toggled 1 + 3 = 4 times -> back in Day view.
    assert!(phone.has("Operating Systems"));

    // 3. "Next class": mon1 flies from Top back to Day row, mon2 flies from Day row to Top (2 crossing flights).
    phone.press("Next class", "");
    assert_eq!(phone.window.screen.shared.len(), 2);

    // 4. "Tomorrow": switches to day 1 (tue1, tue2) while Top still holds mon2 -> nothing shared.
    phone.press("Tomorrow", "");
    assert_eq!(phone.window.screen.shared.len(), 0);
    assert!(phone.has("Probability and Statistics"));

    // 5. After scrolling the page, "Week" still pairs shared cards cleanly (mon2 in Top + tue1 + tue2 = 3 flights).
    phone.scroll(120);
    phone.press("Week", "");
    assert_eq!(phone.window.screen.shared.len(), 3);
}

#[test]
fn shared_duplicates_less_motion_and_type_checks() {
    // Duplicate key logs once in dev mode, neither part disappears, first one pairs.
    let mut phone = Phone::new(
        r#"
        state flipped = false
        view Pill(label: text) { text(label) }
        screen Home() {
          column {
            button("Flip") { flipped = !flipped }
            if !flipped {
              box(shared: "same", width: 80, height: 30) { text("First") }
              box(shared: "same", width: 80, height: 30) { text("Second") }
            } else {
              Pill("After", shared: "same")
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    phone.live.views.warn_shared = true;
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();
    assert!(phone.has("First") && phone.has("Second"));
    let warnings = || {
        phone
            .said
            .0
            .iter()
            .filter(|out| matches!(out, Out::Log { text } if text.contains("share the key")))
            .count()
    };
    assert_eq!(warnings(), 1);
    // Flip: first "same" pairs with user view Pill("After", shared: "same")!
    phone.press("Flip", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("After"));

    // `less_motion` jumps at once (no `share` emitted).
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, false))
        .unwrap();
    phone.draw();
    phone.press("Flip", "");
    assert_eq!(phone.window.screen.shared.len(), 0);

    // Compiler errors for non-box parts and invalid key types.
    let bad_part = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen Home() { text(\"hi\", shared: \"a\") }",
        plugin: false,
    }]);
    assert!(
        bad_part.errors.iter().any(|e| {
            e.message.contains("shared")
                && e.fix.as_deref().is_some_and(|f| f.contains("box(shared:"))
        }),
        "{:?}",
        bad_part.errors
    );
    let bad_type = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen Home() { box(shared: true) { text(\"hi\") } }",
        plugin: false,
    }]);
    assert!(
        bad_type.errors.iter().any(|e| e.message.contains("shared")),
        "{:?}",
        bad_type.errors
    );
    // Valid with int and new-type keys.
    let good_keys = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "type Id = new text\nscreen Home() { column { box(shared: 1) { text(\"a\") }  box(shared: Id(\"k\")) { text(\"b\") } } }",
        plugin: false,
    }]);
    assert!(good_keys.errors.is_empty(), "{:?}", good_keys.errors);
}

#[test]
fn above_flights_works_on_boxes_and_views_and_guards_with_shared_above() {
    let mut phone = Phone::new(
        r#"
        state pin = true
        view Header() { text("Header") }
        screen Home() {
          column {
            if has shared.above {
              Header(above_flights: true)
              row(above_flights: pin) { text("Dynamic") }
              box(above_flights: false) { text("Off") }
              button("Toggle") { pin = !pin }
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let above_count = |p: &Phone| {
        p.window
            .screen
            .nodes
            .values()
            .filter(|n| n.above_flights)
            .count()
    };
    // Both Header (user view wrapper box) and Dynamic row have above_flights: true; Off has false.
    assert_eq!(above_count(&phone), 2);
    // Toggling dynamic bool turns off `above_flights` on the Dynamic row.
    phone.press("Toggle", "");
    assert_eq!(above_count(&phone), 1);
    phone.press("Toggle", "");
    assert_eq!(above_count(&phone), 2);

    // Invalid on non-box part `text`: clear error suggesting `box(above_flights: true)`.
    let bad_part = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen Home() { text(\"hi\", above_flights: true) }",
        plugin: false,
    }]);
    assert!(
        bad_part.errors.iter().any(|e| {
            e.message.contains("above_flights")
                && e.fix
                    .as_deref()
                    .is_some_and(|f| f.contains("box(above_flights: true)"))
        }),
        "{:?}",
        bad_part.errors
    );
    // Invalid non-bool value.
    let bad_type = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen Home() { box(above_flights: \"yes\") { text(\"hi\") } }",
        plugin: false,
    }]);
    assert!(!bad_type.errors.is_empty());
    // Invalid on `key`.
    let bad_key = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen Home() { key(1, above_flights: true) { text(\"hi\") } }",
        plugin: false,
    }]);
    assert!(!bad_key.errors.is_empty());
    // Not a `Look` field: `has look.above_flights` is refused.
    let bad_look_cap = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "fn main() -> bool { has look.above_flights }",
        plugin: false,
    }]);
    assert!(!bad_look_cap.errors.is_empty());

    // Capability tracking: static `false` needs no `look above_flights`, while `true` and dynamic do.
    let used_of = |src: &str| {
        let checked = drip_compiler::check(&[drip_compiler::Source {
            name: "app",
            text: src,
            plugin: false,
        }]);
        let app = checked
            .app
            .unwrap_or_else(|| panic!("{:?}", checked.errors));
        let main = app.decls.iter().position(|d| d.name == "main").unwrap();
        let built = drip_compiler::build_to_run(&app, &[main]).unwrap();
        drip_code::can::Can::used(&built.module)
    };
    let cap = drip_code::can::Can::Look(drip_code::told::field::ABOVE_FLIGHTS, 0, None);
    assert!(
        !used_of(
            "screen H() { box(above_flights: false) { text(\"a\") } }\nfn main() { open(H()) }"
        )
        .contains(&cap)
    );
    assert!(
        used_of("screen H() { box(above_flights: true) { text(\"a\") } }\nfn main() { open(H()) }")
            .contains(&cap)
    );
    assert!(used_of("state on = false\nscreen H() { box(above_flights: on) { text(\"a\") } }\nfn main() { open(H()) }").contains(&cap));
}

#[test]
fn on_scroll_past_fires_once_and_handles_threshold_shrink_and_return() {
    let mut phone = Phone::new(
        r#"
        state folded = false
        state fires = 0
        state moved = false
        state mark = 120
        state tall = 2000
        screen Other() {
          column {
            text("Other screen")
            button("Back") { back() }
          }
        }
        screen Home() {
          let where = scrolled()
          on where.past(mark) { up =>
            folded = up
            fires += 1
          }
          on where.past(0) { up => moved = up }
          column(width: .fill, height: .fill) {
            row {
              button("Raise") { mark = 200 }
              button("Lower") { mark = 100 }
              button("Shrink") { tall = 400 }
              button("Go") { go(Other()) }
            }
            text("folded={folded} fires={fires} moved={moved}")
            scroll(width: .fill, height: .fill, scroll: where) {
              box(width: .fill, height: tall) { text("Tall body") }
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    assert!(phone.has("folded=false fires=0 moved=false"));
    // Scroll below 120: `past(0)` fires once, `past(120)` does not.
    phone.scroll(50);
    assert!(phone.has("folded=false fires=0 moved=true"));
    // Scroll further but still below 120: neither fires again (zero per-frame calls).
    phone.scroll(119);
    assert!(phone.has("folded=false fires=0 moved=true"));
    // Cross 120: fires once!
    phone.scroll(150);
    assert!(phone.has("folded=true fires=1 moved=true"));
    // Scroll further past 120: never fires again!
    phone.scroll(180);
    assert!(phone.has("folded=true fires=1 moved=true"));

    // Threshold changes while past it: lowering to 100 stays past (no extra fire).
    phone.press("Lower", "");
    phone.settle_marks();
    assert!(phone.has("folded=true fires=1 moved=true"));

    // Raising threshold to 200 while at 180 crosses back -> fires once with `false`!
    phone.press("Raise", "");
    phone.settle_marks();
    assert!(phone.has("folded=false fires=2 moved=true"));

    // Scroll past 200 -> fires once with `true`.
    phone.scroll(250);
    assert!(phone.has("folded=true fires=3 moved=true"));

    // List/content shrinks so scroll clamps to 0 -> settles and fires once with `false`!
    phone.press("Shrink", "");
    phone.settle_marks();
    assert!(phone.has("folded=false fires=4 moved=false"));

    // Now test returning from another screen: scroll past 200 first on tall content.
    // Re-open fresh at 250 with `go(Other())` then `back()`.
    let mut phone2 = Phone::new(
        r#"
        state folded = false
        state fires = 0
        screen Other() { button("Back") { back() } }
        screen Home() {
          let where = scrolled()
          on where.past(120) { up =>
            folded = up
            fires += 1
          }
          column(width: .fill, height: .fill) {
            button("Go") { go(Other()) }
            text("folded={folded} fires={fires}")
            scroll(width: .fill, height: .fill, scroll: where) {
              box(width: .fill, height: 2000) { text("Tall") }
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    phone2.scroll(200);
    assert!(phone2.has("folded=true fires=1"));
    phone2.press("Go", "");
    phone2.press("Back", "");
    // Returning above the mark must not fire it again.
    phone2.settle_marks();
    assert!(phone2.has("folded=true fires=1"));
}

#[test]
fn shared_scoped_to_one_screen_works_with_above_and_drops_exiting_parent_ghost() {
    // 1. Page <-> above panel on the same screen pairs; duplicate across page + above warns once.
    // 2. Navigating to another screen with the same key does NOT pair across screens yet.
    // 3. A paired child inside a parent with `exit: .fade` is dropped even when `motion == 0`.
    let mut phone = Phone::new(
        r#"
        state open_panel = false
        state dup_panel = false
        state move_child = false
        screen Home() {
          column {
            button("Panel") { open_panel = !open_panel }
            button("Dup") { dup_panel = !dup_panel }
            button("Child") { move_child = !move_child }
            button("Other") { go(Other()) }
            if !open_panel {
              box(shared: "card", transition: 300ms, width: 100, height: 40) { text("In page") }
            }
            if !move_child {
              box(exit: .fade, transition: 300ms) {
                box(shared: "inner", transition: 0ms, width: 80, height: 30) { text("Old inner") }
              }
            } else {
              box(shared: "inner", transition: 0ms, width: 120, height: 40) { text("New inner") }
            }
          }
          if open_panel || dup_panel {
            above(() => {
              open_panel = false
              dup_panel = false
            }, shade: 0.4) {
              column {
                box(shared: "card", transition: 300ms, width: 200, height: 120) { text("In panel") }
                button("Close") {
                  open_panel = false
                  dup_panel = false
                }
              }
            }
          }
        }
        screen Other() {
          column {
            box(shared: "card", transition: 300ms, width: 220, height: 100) { text("On other") }
            button("Back") { back() }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    phone.live.views.warn_shared = true;
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();

    // Duplicate across page + above panel logs once.
    phone.press("Dup", "");
    let warnings = phone
        .said
        .0
        .iter()
        .filter(|out| matches!(out, Out::Log { text } if text.contains("share the key")))
        .count();
    assert_eq!(
        warnings, 1,
        "duplicate across page and above panel must warn"
    );
    phone.press("Close", "");

    // Page -> above panel pairs, and above panel -> page pairs back.
    phone.press("Panel", "");
    assert_eq!(
        phone.window.screen.shared.len(),
        1,
        "page -> above must pair"
    );
    assert!(phone.has("In panel"));
    phone.press("Close", "");
    assert_eq!(
        phone.window.screen.shared.len(),
        1,
        "above -> page must pair"
    );
    assert!(phone.has("In page"));

    // Navigating to Other() with the same `shared: "card"` key pairs across screens, and back() pairs back!
    phone.press("Other", "");
    assert_eq!(
        phone.window.screen.shared.len(),
        1,
        "Home -> Other must pair matching shared key"
    );
    assert_eq!(phone.window.screen.shared[0].3, 0, "plain go uses along=0");
    assert!(phone.has("On other"));
    assert!(
        !phone.has("In page"),
        "departing shared box must be dropped from fading page immediately"
    );
    phone.press("Back", "");
    assert_eq!(
        phone.window.screen.shared.len(),
        1,
        "Other -> Home must pair back"
    );
    assert_eq!(phone.window.screen.shared[0].3, 0);
    assert!(phone.has("In page"));
    assert!(!phone.has("On other"));
    // Advance clock past the 200ms page fade so Home is alone again.
    phone.live.tick(&mut phone.said, 1_300);
    phone.draw();

    // Paired child with `transition: 0ms` inside a parent with `exit: .fade` must leave no old ghost!
    phone.press("Child", "");
    assert_eq!(phone.window.screen.shared.len(), 0);
    assert!(phone.has("New inner"));
    assert!(
        !phone.has("Old inner"),
        "old paired child must be dropped from exiting parent even when motion == 0"
    );
}

#[test]
fn covered_scrolls_and_pager_return_in_the_first_back_frame() {
    for mirrored in [false, true] {
        let mut phone = Phone::new(
            r#"
        state short = false
        screen Home() {
          column(width: .fill) {
            button("Go") { go(Other()) }
            scroll(width: 200, height: 200) {
              column(width: 200) {
                Inside()
                box(height: if short { 160 } else { 1000 }) { text("End") }
              }
            }
            pager([1, 2, 3]) { item => text("Page {item}") }
          }
        }
        view Inside() {
          scroll(width: 200, height: 100, across: true) {
            box(width: 1000, height: 100) { text("Wide") }
          }
        }
        screen Other() {
          button("Shorten") { short = true }
        }
        fn main() { open(Home()) }
        "#,
        );
        let mut window = Window::begins();
        window[39] = u8::from(mirrored);
        phone.live.deliver(&mut phone.said, &window).unwrap();
        phone.draw();
        rests(&mut phone, "Page 1", 2);
        let scroll = |phone: &Phone, across: bool| {
            phone
                .window
                .screen
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.rest.is_none() && node.scroll.is_some_and(|it| it.0 == across)
                })
                .map(|(&id, _)| id)
                .unwrap()
        };
        for (across, x, y) in [(false, 0i32, 350i32), (true, 177, 0)] {
            let id = scroll(&phone, across);
            let mut event = vec![4];
            event.extend(id.to_le_bytes());
            event.extend(x.to_le_bytes());
            event.extend(y.to_le_bytes());
            phone.live.deliver(&mut phone.said, &event).unwrap();
        }
        phone.press("Go", "");
        let check = |phone: &Phone, y| {
            assert_eq!(
                phone.window.screen.nodes[&scroll(phone, false)].scrolled[1],
                y
            );
            assert_eq!(
                phone.window.screen.nodes[&scroll(phone, true)].scrolled[0],
                177
            );
            assert_eq!(around(phone, "Page 1").rest.unwrap().1, 2);
        };
        phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
        phone.draw();
        check(&phone, 350);
        phone.live.deliver(&mut phone.said, &[14, 0, 0]).unwrap();
        phone.draw();
        phone.press("Shorten", "");
        phone.back();
        check(&phone, 60);
    }
}

#[test]
fn shared_between_screens_go_back_open_tabs_dialogs_twice_two_gos_and_interrupts() {
    let mut phone = Phone::new(
        r#"
        state items = ["a", "b"]
        screen Home() {
          column(width: .fill, height: .fill) {
            row {
              button("GoA") { go(Detail("a")) }
              button("GoNoMatch") { go(Plain()) }
              button("OpenTab") { open(TabTwo()) }
              button("AskDlg") { go(OverDlg()) }
              button("TwoGos") {
                go(Middle())
                go(Detail("a"))
              }
            }
            for k in items {
              box(shared: k, transition: 300ms, width: 120, height: 48) { text("Row {k}") }
            }
          }
        }
        screen Detail(k: text) {
          column(width: .fill, height: .fill) {
            box(shared: k, transition: 300ms, width: 320, height: 180) { text("Detail {k}") }
            button("Back") { back() }
            button("RemoveAndBack") {
              items = ["b"]
              back()
            }
            button("Again") { go(Detail(k)) }
            button("TabSwap") {
              back()
              go(TabTwo())
            }
          }
        }
        screen Middle() {
          column(width: .fill, height: .fill) {
            box(shared: "a", transition: 300ms, width: 200, height: 90) { text("Middle a") }
            button("Back") { back() }
          }
        }
        screen Plain() {
          column(width: .fill, height: .fill) {
            text("Plain page")
            button("Back") { back() }
          }
        }
        screen TabTwo() {
          column(width: .fill, height: .fill) {
            box(shared: "a", transition: 300ms, width: 180, height: 80) { text("TabTwo a") }
            button("BackHome") { open(Home()) }
          }
        }
        screen OverDlg() over dialog {
          column {
            box(shared: "a", transition: 300ms, width: 160, height: 60) { text("Dlg a") }
            button("CloseDlg") { back() }
            button("GoFromDlg") { go(Detail("a")) }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    let mut now = 1_000;
    let mut advance = |phone: &mut Phone| {
        now += 300;
        phone.live.tick(&mut phone.said, now);
        phone.draw();
    };
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();

    // 1. No key on both sides: Home -> Plain drops Home immediately (1 window child, no fade, no share).
    phone.press("GoNoMatch", "");
    assert!(phone.window.screen.shared.is_empty());
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
    phone.press("Back", "");
    assert!(phone.window.screen.shared.is_empty());
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // 2. go(Detail("a")): pairs a, keeps fading Home above Detail with HIDDEN|DISABLED says (24), drops `from`.
    phone.press("GoA", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert_eq!(phone.window.screen.shared[0].3, 0);
    let win_kids = &phone.window.screen.nodes[&0].kids;
    assert_eq!(win_kids.len(), 2, "arriving Detail + fading Home");
    let fading_home = &phone.window.screen.nodes[&win_kids[1]];
    assert_eq!(fading_home.says.state, 24, "fading page is hidden+disabled");
    assert!(!phone.has("Row a"), "from node dropped immediately");
    assert!(phone.has("Detail a"));

    // 3. Interrupted mid-flight: press Back before 200ms fade ends -> drops stale fading Home, pairs Detail -> Home!
    phone.press("Back", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert_eq!(
        phone.window.screen.nodes[&0].kids.len(),
        2,
        "stale fading Home dropped; only arriving Home + fading Detail remain"
    );
    assert!(phone.has("Row a"));
    assert!(!phone.has("Detail a"));
    advance(&mut phone);
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // 4. Screen opened twice: Home -> Detail("a") -> Detail("a") -> Back -> Back.
    phone.press("GoA", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    phone.press("Again", "");
    assert_eq!(
        phone.window.screen.shared.len(),
        1,
        "second instance of Detail pairs with first instance"
    );
    phone.press("Back", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    phone.press("Back", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    advance(&mut phone);

    // 5. Dialog over Home: opening and closing OverDlg does NOT pair with Home; GoFromDlg pairs Home -> Detail!
    phone.press("AskDlg", "");
    assert!(
        phone.window.screen.shared.is_empty(),
        "dialog over page must not pair with base page"
    );
    phone.press("CloseDlg", "");
    assert!(
        phone.window.screen.shared.is_empty(),
        "closing dialog must not pair with base page"
    );
    phone.press("AskDlg", "");
    let home_row_a = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| {
            n.kids
                .iter()
                .any(|k| {
                    phone.window.screen.nodes[k]
                        .content
                        .as_ref()
                        .is_some_and(|c| format!("{c:?}").contains("Row a"))
                })
                .then_some(id)
        })
        .expect("Row a on Home");
    phone.press("GoFromDlg", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert_eq!(
        phone.window.screen.shared[0].1, home_row_a,
        "GoFromDlg pairs from Home's box, not dialog's box"
    );
    // Android 14 KEYCODE_BACK sends backs(true) before back(): waking OverDlg below Detail
    // must not steal Event::Back from Detail, and Detail -> Home still pairs.
    phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
    phone.draw();
    phone.back();
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("Dlg a"), "OverDlg must stay after Detail closes");
    assert!(!phone.has("Detail a"), "Detail must close on Back");
    phone.press("CloseDlg", "");
    advance(&mut phone);

    // 6. Two `go` in one block: Home -> (Middle, Detail) pairs Home directly with Detail; Back pairs Detail -> Middle.
    phone.press("TwoGos", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("Detail a"));
    phone.press("Back", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("Middle a"));
    phone.press("Back", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("Row a"));
    advance(&mut phone);

    // 7. `open` and tab switch (`back(); go(...)`): both pair across screens.
    phone.press("OpenTab", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("TabTwo a"));
    phone.press("BackHome", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("Row a"));
    phone.press("GoA", "");
    phone.press("TabSwap", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    assert!(phone.has("TabTwo a"));
    phone.press("BackHome", "");
    advance(&mut phone);

    // 8. Script removes partner row below before back(): no flight, no fade.
    phone.press("GoA", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    advance(&mut phone);
    phone.press("RemoveAndBack", "");
    assert!(
        phone.window.screen.shared.is_empty(),
        "removed partner row must not fly"
    );
    assert_eq!(
        phone.window.screen.nodes[&0].kids.len(),
        1,
        "without partner, departing page drops immediately"
    );
}

#[test]
fn shared_between_screens_skips_offscreen_and_less_motion() {
    let mut phone = Phone::new(
        r#"
        screen Home() {
          column(width: .fill, height: .fill) {
            row {
              button("GoFar") { go(Detail("far")) }
              button("GoNear") { go(Detail("near")) }
            }
            scroll(width: .fill, height: .fill) {
              column(width: .fill) {
                box(shared: "near", transition: 300ms, width: 120, height: 60) { text("Near") }
                box(width: .fill, height: 2000) { text("Spacer") }
                box(shared: "far", transition: 300ms, width: 120, height: 60) { text("Far") }
              }
            }
          }
        }
        screen Detail(k: text) {
          column(width: .fill, height: .fill) {
            box(shared: k, transition: 300ms, width: 300, height: 160) { text("Detail {k}") }
            button("Back") { back() }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();

    // "far" is at y > 2000 (completely below 800px window): neither go nor back pairs it!
    phone.press("GoFar", "");
    assert!(
        phone.window.screen.shared.is_empty(),
        "offscreen departing partner must not fly"
    );
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
    phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
    phone.draw();
    assert!(phone.window.screen.shared.is_empty());
    phone.live.deliver(&mut phone.said, &[14, 0, 0]).unwrap();
    phone.draw();
    phone.press("Back", "");
    assert!(
        phone.window.screen.shared.is_empty(),
        "offscreen arriving partner must not fly"
    );
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // "near" is visible: pairs on go and back when less_motion is false.
    phone.press("GoNear", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    phone.press("Back", "");
    assert_eq!(phone.window.screen.shared.len(), 1);
    phone.live.tick(&mut phone.said, 1_300);
    phone.draw();

    // With less_motion = true: no flight and no page fade.
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, false))
        .unwrap();
    phone.draw();
    phone.press("GoNear", "");
    assert!(phone.window.screen.shared.is_empty());
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
    phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
    phone.draw();
    assert!(phone.window.screen.shared.is_empty());
    phone.live.deliver(&mut phone.said, &[14, 0, 0]).unwrap();
    phone.draw();
    phone.press("Back", "");
    assert!(phone.window.screen.shared.is_empty());
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
}

#[test]
fn shared_back_gesture_cancels_restarts_and_hands_over_live_pairs() {
    let mut phone = Phone::new(
        r#"
        state row = true
        state top = true
        screen Home() {
          column {
            button("Go") { go(Detail()) }
            if row {
              box(shared: "a", transition: 300ms, width: 80, height: 40) { text("First") }
              box(shared: "a", transition: 300ms, width: 80, height: 40) { text("Second") }
            }
            box(shared: "b", transition: 0ms, width: 80, height: 40) { text("Still") }
            box(shared: "c", transition: 300ms, width: 80, height: 40) { text("Unpaired") }
          }
        }
        screen Detail() {
          column {
            button("Next") { go(Detail()) }
            button("Dialog") { go(Ask()) }
            button("Row") { row = !row }
            button("Top") { top = !top }
            if top {
              box(shared: "a", transition: 300ms, width: 100, height: 60) { text("Top part") }
            }
            box(shared: "b", transition: 0ms, width: 80, height: 40) { text("Still here") }
          }
        }
        screen Ask() over dialog {
          box(shared: "a", transition: 300ms, width: 80, height: 40) { text("Question") }
        }
        fn main() { open(Home()) }
        "#,
    );
    let peek = |p: &mut Phone, on: u8| {
        p.live.deliver(&mut p.said, &[14, on, 1]).unwrap();
        p.draw();
    };
    let pair = |p: &Phone| {
        let &[(to, from, motion, 1)] = p.window.screen.shared.as_slice() else {
            panic!("expected one live pair: {:?}", p.window.screen.shared);
        };
        assert!(motion > 0);
        (to, from, motion, 0)
    };
    let mut event = Window::event(false, true);
    event[39] = 1;
    phone.live.deliver(&mut phone.said, &event).unwrap();
    phone.draw();
    phone.press("Go", "");
    let landing = phone.window.screen.shared[0].0;
    peek(&mut phone, 1);
    assert_eq!(pair(&phone).1, landing);
    phone.draw();
    assert!(phone.window.screen.shared.is_empty());
    peek(&mut phone, 0);
    assert!(phone.window.screen.shared.is_empty());
    assert!(!phone.has("First"));
    phone.press("Dialog", "");
    peek(&mut phone, 1);
    assert!(phone.window.screen.shared.is_empty());
    phone.back();
    phone.press("Next", "");
    peek(&mut phone, 1);
    let handover = pair(&phone);
    phone.back();
    assert_eq!(phone.window.screen.shared, [handover]);
    peek(&mut phone, 1);
    let first = pair(&phone);
    assert_eq!(first.1, handover.0);
    phone.press("Row", "");
    assert!(phone.window.screen.shared.is_empty());
    assert!(!phone.window.screen.nodes.contains_key(&first.0));
    phone.press("Row", "");
    let second = pair(&phone);
    assert_eq!(second.1, first.1);
    phone.press("Top", "");
    assert!(phone.window.screen.shared.is_empty());
    phone.press("Top", "");
    let third = pair(&phone);
    assert_eq!(third.0, second.0);
    phone.back();
    assert_eq!(phone.window.screen.shared, [third]);
    phone.press("Go", "");
    peek(&mut phone, 1);
    pair(&phone);
    phone.press("Row", "");
    phone.back();
    assert!(phone.window.screen.shared.is_empty());
}

#[test]
fn scroll_show_list_unbuilt_varying_heights_and_first_draw() {
    let mut phone = Phone::new(
        r#"
        type Class { key id: text, title: text, tall: int }
        fn classes() -> [Class] {
          var out: [Class] = []
          for i in 0..80 {
            let tall = if i % 3 == 0 { 140 } else if i % 3 == 1 { 50 } else { 90 }
            out.push(Class { id: "c{i}", title: "Class {i}", tall })
          }
          return out
        }
        state day = classes()
        screen Timetable() {
          let where = scrolled()
          on open { where.show("c50", at: .Center) }
          column(width: .fill, height: .fill) {
            row {
              button("Top") { where.show("c0", at: .Start) }
              button("Now") { where.show("c50", at: .Center) }
              button("Last") { where.show("c79", at: .End) }
              button("Missing") { where.show("nope") }
            }
            list(day, width: .fill, height: .fill, scroll: where) { c =>
              box(width: .fill, height: c.tall) { text(c.title) }
            }
          }
        }
        fn main() { open(Timetable()) }
        "#,
    );
    phone.live.views.warn_scroll = true;
    // First draw opened directly at c50 without moving (c50 is visible, c0 is not).
    assert!(
        phone.window.shows("Class 50"),
        "c50 should be visible on first draw"
    );
    assert!(
        !phone.window.shows("Class 0"),
        "c0 should not be visible on first draw"
    );
    let scroll_node = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.scroll.is_some())
        .map(|(&id, _)| id)
        .unwrap();
    let y_open = phone.window.screen.nodes[&scroll_node].scrolled[1];
    assert!(
        y_open > 2000,
        "should have scrolled far down to c50, got {y_open}"
    );

    // Jump to c0 at Start -> offset 0, c0 visible.
    phone.press("Top", "");
    assert_eq!(phone.window.screen.nodes[&scroll_node].scrolled[1], 0);
    assert!(phone.window.shows("Class 0"));
    assert!(!phone.window.shows("Class 50"));

    // Jump to c79 at End -> c79 visible at the bottom.
    phone.press("Last", "");
    assert!(phone.window.shows("Class 79"));
    assert!(!phone.window.shows("Class 0"));

    // Jump back to c50 at Center -> c50 visible near the middle of the scroll viewport.
    phone.press("Now", "");
    assert!(phone.window.shows("Class 50"));
    let parts = phone.window.parts();
    let sc = parts.iter().find(|p| p.node == scroll_node).unwrap();
    let c50 = parts
        .iter()
        .find(|p| p.text.as_ref().is_some_and(|t| t.1 == "Class 50"))
        .unwrap();
    let sc_mid = sc.place[1] + sc.place[3] / 2;
    let c50_mid = c50.place[1] + c50.place[3] / 2;
    assert!(
        (c50_mid - sc_mid).abs() <= 60,
        "c50 should be centered: sc={:?} c50={:?}",
        sc.place,
        c50.place
    );

    // Missing key does nothing and logs once in dev mode.
    let before_y = phone.window.screen.nodes[&scroll_node].scrolled[1];
    phone.press("Missing", "");
    phone.press("Missing", "");
    assert_eq!(
        phone.window.screen.nodes[&scroll_node].scrolled[1],
        before_y
    );
    let warns = phone
        .said
        .0
        .iter()
        .filter(|out| matches!(out, Out::Log { text } if text.contains("no part with mark")))
        .count();
    assert_eq!(warns, 1, "missing key should warn once in dev mode");
}

#[test]
fn scroll_show_nested_sideways_rtl_keyboard_and_undo() {
    let mut phone = Phone::new(
        r#"
        fn fail_after(where: Scrolled) -> int! {
          wait(1s)
          where.show(40)
          fail("boom")
        }
        screen Nest() {
          let outer = scrolled()
          let inner = scrolled()
          column(width: .fill, height: .fill) {
            row {
              button("Outer") { outer.show("item-15", at: .Center) }
              button("Side") { inner.show("chip-12", at: .Start) }
              button("Deep") { outer.show("chip-12", at: .Center) }
              button("Undo") { fail_after(outer) else undo }
            }
            scroll(width: .fill, height: .fill, scroll: outer) {
              column(width: .fill) {
                for i in 0..20 {
                  box(width: .fill, height: 100, mark: "item-{i}") { text("Item {i}") }
                }
                scroll(across: true, width: .fill, height: 80, scroll: inner) {
                  row {
                    for c in 0..20 {
                      box(width: 90, height: 60, mark: "chip-{c}") { text("Chip {c}") }
                    }
                  }
                }
                for i in 20..45 {
                  box(width: .fill, height: 100, mark: i) { text("Row {i}") }
                }
              }
            }
          }
        }
        fn main() { open(Nest()) }
        "#,
    );
    // `visible` respects scroll clipping on plain `scroll`.
    assert!(phone.window.visible("Item 0"));
    assert!(!phone.window.visible("Item 15"));
    assert!(!phone.window.visible("Chip 12"));

    // Undo cancels `scroll.show`.
    phone.press("Undo", "");
    phone.goes_on();
    assert!(phone.window.visible("Item 0"));
    assert!(!phone.window.visible("Row 40"));

    // Outer scroll to marked item.
    phone.press("Outer", "");
    assert!(phone.window.visible("Item 15"));
    assert!(!phone.window.visible("Item 0"));

    // Outer scroll to a mark inside an inner sideways scroll aligns BOTH scrolls!
    phone.press("Deep", "");
    assert!(phone.window.visible("Chip 12"));

    // Sideways scroll directly in RTL aligns from reading start.
    let mut rtl = Window::event(false, false);
    rtl[39] = 1; // right_to_left = true
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    phone.press("Side", "");
    assert!(phone.window.visible("Chip 12"));

    // Keyboard open shrinks usable viewport; `.End` keeps target above keyboard.
    let mut kbd = Window::event(false, false);
    // keyboard height = 350 (bytes 33..37 of window event).
    kbd[33..37].copy_from_slice(&350i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &kbd).unwrap();
    phone.draw();
    phone.press("Outer", "");
    assert!(phone.window.visible("Item 15"));
}

#[test]
fn scroll_show_private_key_and_type_checks() {
    // Bad `mark:` and `show` types are refused at compile time.
    let bad_mark = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "view V() { box(mark: true) { text(\"x\") } }\n",
        plugin: false,
    }]);
    assert!(!bad_mark.errors.is_empty());
    let bad_show = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen S() { let w = scrolled()\n  button(\"Go\") { w.show(true) } }\n",
        plugin: false,
    }]);
    assert!(!bad_show.errors.is_empty());
    let bad_in_draw = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "screen S() { let w = scrolled()\n  w.show(\"a\")\n  text(\"hi\") }\n",
        plugin: false,
    }]);
    assert!(!bad_in_draw.errors.is_empty());
    // `new` types of `text` and `int` work for both `mark:` and `show`.
    let good_new = drip_compiler::check(&[drip_compiler::Source {
        name: "app",
        text: "type SlotId = new text\ntype RowNum = new int\nscreen S(id: SlotId, n: RowNum) {\n  let w = scrolled()\n  on open { w.show(id, at: .Center) }\n  button(\"N\") { w.show(n, at: .End) }\n  scroll(scroll: w) { column { text(\"a\", mark: id)  box(mark: n) { text(\"b\") } } }\n}\nfn main() { open(S(SlotId(\"s1\"), RowNum(2))) }\n",
        plugin: false,
    }]);
    assert!(good_new.errors.is_empty(), "{:?}", good_new.errors);

    // A missing private key warns without leaking its value.
    let mut phone = Phone::new(
        r#"
        state secret: private text = "top-secret-42"
        screen S() {
          let w = scrolled()
          column {
            button("Go") { w.show(secret) }
            scroll(scroll: w) { box(mark: "other") { text("Other") } }
          }
        }
        fn main() { open(S()) }
        "#,
    );
    phone.live.views.warn_scroll = true;
    phone.press("Go", "");
    assert!(phone.said.0.iter().any(|out| matches!(out, Out::Log { text } if text.contains("private key") && !text.contains("top-secret-42"))));
}

/// `on where.first` gives the key of the first row that is seen, only when that row changes.
#[test]
fn the_first_visible_row_of_a_list_keys_its_scroll() {
    let mut phone = Phone::new(
        r#"
        type Slot { key id: text, title: text }

        fn slots() -> [Slot] {
          var all: [Slot] = []
          for i in 0..40 { all.push(Slot { id: "s{i}", title: "Row {i}" }) }
          return all
        }
        state all_slots = slots()
        screen Home() {
          state first = ""
          state calls = 0
          let where = scrolled()
          on where.first { key =>
            calls += 1
            if let one = key {
              first = if one.is_text { one.text } else { "{one.number}" }
            } else {
              first = ""
            }
          }
          column(width: .fill, height: .fill) {
            button("Jump") { where.show("s20", at: .Start) }
            button("Top") { where.show("s0", at: .Start) }
            text("first {first} calls {calls}")
            list(all_slots, height: 300, scroll: where) { slot => box(height: 90) { text(slot.title) } }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    assert!(phone.has("first s0 calls 1"), "{}", phone.window.screen);
    // A small scroll that stays in the first row changes no key.
    for to in [10, 20, 30] {
        phone.scroll(to);
        assert!(
            phone.has("first s0 calls 1"),
            "to {to}\n{}",
            phone.window.screen
        );
    }
    // Once the row changes, it tells once.
    phone.scroll(100);
    assert!(phone.has("first s1 calls 2"), "{}", phone.window.screen);
    phone.press("Jump", "");
    assert!(phone.has("first s20 calls 3"), "{}", phone.window.screen);
    phone.press("Top", "");
    assert!(phone.has("first s0 calls 4"), "{}", phone.window.screen);
}

#[test]
fn the_first_visible_part_of_a_scroll_gives_its_int_key() {
    let mut phone = Phone::new(
        r#"
        screen Home() {
          state first = 0
          state calls = 0
          let where = scrolled()
          on where.first { key =>
            calls += 1
            if let one = key { first = one.number }
          }
          column(width: .fill, height: .fill) {
            button("Jump") { where.show(2) }
            text("first {first} calls {calls}")
            scroll(height: 100, scroll: where) {
              for i in 0..6 { box(height: 90, mark: i) { text("Row {i}") } }
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    assert!(phone.has("first 0 calls 1"), "{}", phone.window.screen);
    phone.press("Jump", "");
    assert!(phone.has("first 2 calls 2"), "{}", phone.window.screen);
}

#[test]
fn scroll_show_clears_list_seek_on_begin_again_and_resize() {
    let mut phone = Phone::new(
        r#"
        type Class { key id: text, title: text, tall: int }
        fn classes() -> [Class] {
          var out: [Class] = []
          for i in 0..80 {
            let tall = if i % 3 == 0 { 160 } else if i % 3 == 1 { 48 } else { 96 }
            out.push(Class { id: "c{i}", title: "Class {i}", tall })
          }
          return out
        }
        state day = classes()
        screen Day() {
          let where = scrolled()
          column(width: .fill, height: .fill) {
            button("Last") { where.show("c79", at: .End) }
            list(day, width: .fill, height: .fill, scroll: where) { c =>
              box(width: .fill, height: c.tall) { text(c.title) }
            }
          }
        }
        fn main() { open(Day()) }
        "#,
    );
    let scroll_node = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, node)| node.scroll.is_some().then_some(id))
        .unwrap();

    // 1. Show unbuilt target -> finger stops mid-glide -> begin_again + rotated window -> no Refine, list stays.
    phone.press("Last", "");
    assert!(
        phone
            .window
            .screen
            .scroll_to
            .iter()
            .any(|&(id, _, way)| id == scroll_node && way == 1),
        "expected smooth scroll_to, got {:?}",
        phone.window.screen.scroll_to
    );
    let mut finger = vec![4u8];
    finger.extend(scroll_node.to_le_bytes());
    finger.extend(0i32.to_le_bytes());
    finger.extend(1200i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &finger).unwrap();
    phone.live.begin_again();
    let mut rotated = Window::event(false, false);
    rotated[1..5].copy_from_slice(&800i32.to_le_bytes());
    rotated[5..9].copy_from_slice(&400i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &rotated).unwrap();
    phone.window = Window {
        screen: drip_engine::layout::Screen::default(),
        height: 400,
        ..Window::default()
    };
    phone.draw();
    assert!(
        phone
            .window
            .screen
            .scroll_to
            .iter()
            .all(|&(_, _, way)| way == 0),
        "no smooth or refine scroll after rotation: {:?}",
        phone.window.screen.scroll_to
    );
    assert_eq!(phone.window.screen.nodes[&scroll_node].scrolled[1], 1200);
    phone.draw();
    assert!(phone.window.screen.scroll_to.is_empty());
    assert_eq!(phone.window.screen.nodes[&scroll_node].scrolled[1], 1200);

    // 2. Show unbuilt target -> finger stops -> window size changes in place (no begin_again) -> no Refine.
    phone.press("Last", "");
    assert!(
        phone
            .window
            .screen
            .scroll_to
            .iter()
            .any(|&(id, _, way)| id == scroll_node && way == 1)
    );
    let mut finger2 = vec![4u8];
    finger2.extend(scroll_node.to_le_bytes());
    finger2.extend(0i32.to_le_bytes());
    finger2.extend(1500i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &finger2).unwrap();
    let mut resized = Window::event(false, false);
    resized[1..5].copy_from_slice(&400i32.to_le_bytes());
    resized[5..9].copy_from_slice(&500i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &resized).unwrap();
    phone.window.height = 500;
    phone.draw();
    assert!(
        phone
            .window
            .screen
            .scroll_to
            .iter()
            .all(|&(_, _, way)| way != 2),
        "resize must end seek without refine: {:?}",
        phone.window.screen.scroll_to
    );

    // 3. Show unbuilt target -> finger stops -> begin_again with same window size -> no Refine, stays at 900.
    phone.press("Last", "");
    assert!(
        phone
            .window
            .screen
            .scroll_to
            .iter()
            .any(|&(id, _, way)| id == scroll_node && way == 1)
    );
    let mut finger3 = vec![4u8];
    finger3.extend(scroll_node.to_le_bytes());
    finger3.extend(0i32.to_le_bytes());
    finger3.extend(900i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &finger3).unwrap();
    phone.live.begin_again();
    phone.live.deliver(&mut phone.said, &resized).unwrap();
    phone.window = Window {
        screen: drip_engine::layout::Screen::default(),
        height: 500,
        ..Window::default()
    };
    phone.draw();
    assert!(
        phone
            .window
            .screen
            .scroll_to
            .iter()
            .all(|&(_, _, way)| way == 0),
        "begin_again must end seek without refine: {:?}",
        phone.window.screen.scroll_to
    );
    assert_eq!(phone.window.screen.nodes[&scroll_node].scrolled[1], 900);
}

#[test]
fn scroll_show_sideways_week_opens_on_first_block_ltr_rtl_and_nested() {
    fn open_first_block(text: &str, rtl: bool) -> Phone {
        let app = app(text);
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]).unwrap_or_else(|e| panic!("{e:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let vm = Vm::empty(LIMITS);
        let mut live = Live::new(vm, built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        let mut ev = Window::event(false, false);
        if rtl {
            ev[39] = 1;
        }
        live.deliver(&mut said, &ev).unwrap();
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
        };
        phone.draw();
        phone
    }

    let plain = r#"
        screen Week() {
          let where = scrolled()
          on open { where.show("thu", at: .Start) }
          scroll(across: true, scroll: where) {
            row {
              column(width: 240, mark: "mon") { text("Mon") }
              column(width: 240, mark: "tue") { text("Tue") }
              column(width: 240, mark: "wed") { text("Wed") }
              column(width: 240, mark: "thu") { text("Thu") }
              column(width: 240, mark: "fri") { text("Fri") }
              column(width: 240, mark: "sat") { text("Sat") }
              column(width: 240, mark: "sun") { text("Sun") }
            }
          }
        }
        fn main() { open(Week()) }
    "#;

    let nested = r#"
        screen WeekNested() {
          let where = scrolled()
          on open { where.show("thu", at: .Start) }
          scroll(width: .fill, height: .fill) {
            column(width: .fill) {
              box(width: .fill, height: 80) { text("Header") }
              scroll(across: true, scroll: where) {
                row {
                  column(width: 240, mark: "mon") { text("Mon") }
                  column(width: 240, mark: "tue") { text("Tue") }
                  column(width: 240, mark: "wed") { text("Wed") }
                  column(width: 240, mark: "thu") { text("Thu") }
                  column(width: 240, mark: "fri") { text("Fri") }
                  column(width: 240, mark: "sat") { text("Sat") }
                  column(width: 240, mark: "sun") { text("Sun") }
                }
              }
              box(width: .fill, height: 900) { text("Footer") }
            }
          }
        }
        fn main() { open(WeekNested()) }
    "#;

    for (label, source, rtl) in [
        ("plain LTR", plain, false),
        ("plain RTL", plain, true),
        ("nested LTR", nested, false),
        ("nested RTL", nested, true),
    ] {
        let phone = open_first_block(source, rtl);
        let side_scroll = phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, n)| matches!(n.scroll, Some((true, ..))).then_some(id))
            .unwrap_or_else(|| panic!("{label}: sideways scroll missing"));
        let cmds: Vec<_> = phone
            .window
            .screen
            .scroll_to
            .iter()
            .copied()
            .filter(|&(id, ..)| id == side_scroll)
            .collect();
        assert_eq!(
            cmds.len(),
            1,
            "{label}: expected one SCROLL_TO in the very first block, got {cmds:?}"
        );
        let (_, to, way) = cmds[0];
        assert_eq!(
            way, 0,
            "{label}: first block must use way 0 (jump), got {way}"
        );
        let want_x = if rtl { 1680 - 400 - 720 } else { 720 };
        assert_eq!(to, [want_x, 0], "{label}: wrong first-block scroll offset");
        assert!(phone.window.visible("Thu"), "{label}: Thu must be visible");
        assert!(
            !phone.window.visible("Mon"),
            "{label}: Mon must be scrolled off"
        );
        let parts = phone.window.parts();
        let sc = parts.iter().find(|p| p.node == side_scroll).unwrap();
        let thu = parts
            .iter()
            .find(|p| p.text.as_ref().is_some_and(|t| t.1 == "Thu"))
            .unwrap();
        if rtl {
            assert_eq!(
                thu.place[0] + thu.place[2],
                sc.place[0] + sc.place[2],
                "{label}: Thu should align at right edge in RTL: thu={:?} sc={:?}",
                thu.place,
                sc.place
            );
        } else {
            assert_eq!(
                thu.place[0], sc.place[0],
                "{label}: Thu should align at left edge in LTR: thu={:?} sc={:?}",
                thu.place, sc.place
            );
        }
    }
}

#[test]
fn display_size_scales_phones_and_handles_rotation_split_fold() {
    fn win(width: i32, height: i32, unit: f32, font_scale: f32, short_side: i32) -> Vec<u8> {
        let mut ev = vec![9u8];
        ev.extend(width.to_le_bytes());
        ev.extend(height.to_le_bytes());
        ev.extend(unit.to_le_bytes());
        ev.extend(font_scale.to_le_bytes());
        ev.extend([0i32; 5].into_iter().flat_map(i32::to_le_bytes));
        ev.extend([0u8; 3]);
        ev.extend(short_side.to_le_bytes());
        ev
    }

    fn open_with(app_drip: Option<&str>, main_drip: &str, window_event: &[u8]) -> (Phone, Vec<u8>) {
        let mut sources = vec![Source {
            name: "main",
            text: main_drip,
            plugin: false,
        }];
        if let Some(cfg) = app_drip {
            sources.push(Source {
                name: "app",
                text: cfg,
                plugin: false,
            });
        }
        let checked = check_and_make(&sources, &maker::run);
        let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
        let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
        let main = app
            .decls
            .iter()
            .position(|decl| decl.name == "main")
            .unwrap();
        let built = build_to_run(&app, &[main]).unwrap_or_else(|e| panic!("{e:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let vm = Vm::empty(LIMITS);
        let mut live = Live::new(vm, built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, window_event).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let bytes = live.present(&mut said, &mut Letters).unwrap();
        let mut window = Window::default();
        window.apply(&bytes).unwrap();
        (Phone { live, window, said }, bytes)
    }

    fn probe_box_width(phone: &Phone) -> i32 {
        let text_id = phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, n)| {
                matches!(
                    &n.content,
                    Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == "Probe")
                )
                .then_some(id)
            })
            .unwrap();
        let box_id = phone.window.screen.nodes[&text_id].parent.unwrap();
        phone.window.screen.nodes[&box_id].place[2]
    }

    fn probe_text_px(phone: &Phone) -> f32 {
        phone
            .window
            .screen
            .nodes
            .values()
            .find_map(|n| match &n.content {
                Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == "Probe") => {
                    Some(p.pieces[0].style.size)
                }
                _ => None,
            })
            .unwrap()
    }

    // 1. Display.use(.Medium) in main() takes effect on frame 1 (zero flash), preserves physical letter size.
    // Narrow 360dp phone (1080x2400 @ 3.0 density, fontScale 2.0): factor = 360/412 = 0.8738 (within +-15%).
    let source = r#"
        fn fail_after() -> int! {
          wait(1s)
          Display.use(.Large)
          fail("nope")
        }
        screen Probe() {
          column(width: .fill) {
            box(width: 100, height: 40) { text("Probe") }
            button("Phone") { Display.use(.Phone) }
            button("Compact") { Display.use(.Compact) }
            button("Large") { Display.use(.Large) }
            button("Undo") { fail_after() else undo }
          }
        }
        fn main() {
          Display.use(.Medium)
          open(Probe())
        }
    "#;
    let ev = win(1080, 2400, 3.0, 2.0, 1080);
    let (mut phone, _) = open_with(None, source, &ev);
    let expected_unit = 3.0 * (360.0 / 412.0);
    let expected_font = 2.0 * (3.0 / expected_unit);
    let [got_u, got_f] = phone.window.screen.scale.expect("scale emitted in frame 1");
    assert!(
        (got_u - expected_unit).abs() < 1e-4,
        "{got_u} vs {expected_unit}"
    );
    assert!(
        (got_f - expected_font).abs() < 1e-4,
        "{got_f} vs {expected_font}"
    );
    assert!((probe_box_width(&phone) - (100.0 * expected_unit).round() as i32).abs() <= 1);
    // Default body text is 16 units * raw_unit * raw_font_scale = 16 * 3.0 * 2.0 = 96 px.
    assert!(
        (probe_text_px(&phone) - 96.0).abs() < 0.05,
        "{}",
        probe_text_px(&phone)
    );

    // 2. Rotation keeps the exact same scale (short_side stays 1080).
    phone
        .live
        .deliver(&mut phone.said, &win(2400, 1080, 3.0, 2.0, 1080))
        .unwrap();
    phone.draw();
    assert!((probe_box_width(&phone) - (100.0 * expected_unit).round() as i32).abs() <= 1);

    // 3. Split-screen (narrow window 540x2400, physical display short_side still 1080) keeps the same scale!
    phone
        .live
        .deliver(&mut phone.said, &win(540, 2400, 3.0, 2.0, 1080))
        .unwrap();
    phone.draw();
    assert!((probe_box_width(&phone) - (100.0 * expected_unit).round() as i32).abs() <= 1);

    // 4. Unfolding to tablet (short_side 2160 @ 3.0 -> 720dp >= 600dp) turns display scaling OFF!
    phone
        .live
        .deliver(&mut phone.said, &win(2160, 2400, 3.0, 2.0, 2160))
        .unwrap();
    phone.draw();
    assert_eq!(phone.window.screen.scale, Some([3.0, 2.0]));
    assert_eq!(probe_box_width(&phone), 300);

    // Folding back to phone re-enables display scaling.
    phone.live.deliver(&mut phone.said, &ev).unwrap();
    phone.draw();
    assert!((probe_box_width(&phone) - (100.0 * expected_unit).round() as i32).abs() <= 1);

    // 5. `else undo` rolls back Display.use(.Large).
    phone.press("Undo", "");
    phone.goes_on();
    assert!((probe_box_width(&phone) - (100.0 * expected_unit).round() as i32).abs() <= 1);

    // 6. Runtime Display.use(.Phone) restores raw phone density; Display.use(.Large) scales to 372.
    phone.press("Phone", "");
    assert_eq!(phone.window.screen.scale, Some([3.0, 2.0]));
    assert_eq!(probe_box_width(&phone), 300);
    assert!((probe_text_px(&phone) - 96.0).abs() < 0.05);

    phone.press("Large", "");
    let large_unit: f32 = 3.0 * (360.0 / 372.0);
    assert!((probe_box_width(&phone) - (100.0 * large_unit).round() as i32).abs() <= 1);
    assert!((probe_text_px(&phone) - 96.0).abs() < 0.05);

    // 7. Dense 320dp phone clamps at default +-15% (factor 0.85), and app.drip `display width` + `display limit` work.
    let (dense, _) = open_with(
        Some("display width 412\ndisplay limit 15%\n"),
        "screen P() { box(width: 100, height: 40) { text(\"Probe\") } }\nfn main() { open(P()) }\n",
        &win(1080, 2400, 3.375, 2.0, 1080), // 320dp
    );
    let clamped_unit: f32 = 3.375 * 0.85;
    assert!((probe_box_width(&dense) - (100.0 * clamped_unit).round() as i32).abs() <= 1);
    assert!((probe_text_px(&dense) - 16.0 * 3.375 * 2.0).abs() < 0.1);

    // Another size can make a phone on its side wide. 1650 pixels are 550 units on this one and 647 with `.Compact`.
    let side = win(1650, 1080, 3.0, 1.0, 1080);
    let shows = |phone: &Phone, wanted: &str| {
        phone.window.screen.nodes.values().any(|n| {
            matches!(&n.content, Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == wanted))
        })
    };
    let (mut lies, _) = open_with(
        None,
        r#"
        screen Probe() {
          column {
            text(if App.wide { "is wide" } else { "is narrow" })
            button("Phone") { Display.use(.Phone) }
            button("Compact") { Display.use(.Compact) }
          }
        }
        fn main() { open(Probe()) }
        "#,
        &side,
    );
    assert!(shows(&lies, "is narrow"));
    lies.press("Compact", "");
    assert!(shows(&lies, "is wide"));
    lies.press("Phone", "");
    assert!(shows(&lies, "is narrow"));

    // `on change` can't set a size, so no app turns its own back and forth for ever.
    let turns = drip_compiler::check(&[Source {
        name: "main",
        text: "screen P() {\n  on change(App.wide) { Display.use(.Compact) }\n  text(\"hi\")\n}\nfn main() { open(P()) }\n",
        plugin: false,
    }]);
    assert!(turns.errors.iter().any(|it| it.code == "E053"));

    // 8. Calling Display.use while drawing is refused at compile time.
    let bad_draw = drip_compiler::check(&[Source {
        name: "app",
        text: "view V() { Display.use(.Medium)\n  text(\"hi\") }\n",
        plugin: false,
    }]);
    assert!(!bad_draw.errors.is_empty());

    // 9. Out-of-range `display width` / `display limit` in app.drip are refused.
    let bad_width = drip_compiler::check(&[
        Source {
            name: "app",
            text: "display width 200\n",
            plugin: false,
        },
        Source {
            name: "main",
            text: "fn main() {}\n",
            plugin: false,
        },
    ]);
    assert!(!bad_width.errors.is_empty());
    let bad_limit = drip_compiler::check(&[
        Source {
            name: "app",
            text: "display limit 40%\n",
            plugin: false,
        },
        Source {
            name: "main",
            text: "fn main() {}\n",
            plugin: false,
        },
    ]);
    assert!(!bad_limit.errors.is_empty());
}

#[test]
fn scroll_show_wins_over_remembered_scroll_on_return() {
    let mut phone = Phone::new(
        r#"
        screen Other() -> text? {
          column {
            button("Jump15") { back("item-15") }
            button("Cancel") { back(nil) }
          }
        }
        screen Home() {
          let where = scrolled()
          column(width: .fill) {
            button("Pick") {
              if let picked = ask(Other()) {
                where.show(picked, at: .Start)
              }
            }
            scroll(width: 200, height: 200, scroll: where) {
              column(width: 200) {
                for i in 0..20 {
                  box(width: 200, height: 100, mark: "item-{i}") { text("Item {i}") }
                }
              }
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    // Scroll down to 350, open Other, cancel -> remembered place 350 comes back.
    phone.scroll(350);
    phone.press("Pick", "");
    phone.press("Cancel", "");
    let scroll_node = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| n.scroll.is_some().then_some(id))
        .unwrap();
    assert_eq!(phone.window.screen.nodes[&scroll_node].scrolled, [0, 350]);

    // Open Other again, return with Jump15 -> `where.show` in the same block wins over remembered 350.
    phone.press("Pick", "");
    phone.press("Jump15", "");
    let scroll_node = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| n.scroll.is_some().then_some(id))
        .unwrap();
    let cmds: Vec<_> = phone
        .window
        .screen
        .scroll_to
        .iter()
        .copied()
        .filter(|&(id, ..)| id == scroll_node)
        .collect();
    assert_eq!(
        cmds,
        vec![(scroll_node, [0, 1500], 0)],
        "show must supersede remembered scroll in the same block"
    );
    assert_eq!(phone.window.screen.nodes[&scroll_node].scrolled, [0, 1500]);
    assert!(phone.window.visible("Item 15"));
    assert!(!phone.window.visible("Item 3"));
}

#[test]
fn shared_flight_lands_in_sideways_scroll_opened_to_later_column() {
    let mut phone = Phone::new(
        r#"
        screen Home() {
          column(width: .fill, height: .fill) {
            box(width: 200, height: 100, shared: "thu-card", transition: 250ms) {
              text("Thursday")
            }
            button("WithShow") { go(Week(true)) }
            button("NoShow") { go(Week(false)) }
          }
        }
        screen Week(jump: bool) {
          let where = scrolled()
          on open {
            if jump { where.show("thu", at: .Start) }
          }
          scroll(across: true, scroll: where) {
            row {
              column(width: 240, mark: "mon") { text("Mon") }
              column(width: 240, mark: "tue") { text("Tue") }
              column(width: 240, mark: "wed") { text("Wed") }
              column(width: 240, mark: "thu") {
                box(width: 200, height: 100, shared: "thu-card", transition: 250ms) {
                  text("Thursday")
                }
              }
              column(width: 240, mark: "fri") { text("Fri") }
              column(width: 240, mark: "sat") { text("Sat") }
              column(width: 240, mark: "sun") { text("Sun") }
            }
          }
        }
        fn main() { open(Home()) }
        "#,
    );
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();
    let from_text = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| {
            matches!(
                &n.content,
                Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == "Thursday")
            )
            .then_some(id)
        })
        .unwrap();
    let from_box = phone.window.screen.nodes[&from_text].parent.unwrap();

    // Without `where.show`, Thursday at x = 720 is out of sight, so no shared flight pairs.
    phone.press("NoShow", "");
    assert!(
        phone.window.screen.shared.is_empty(),
        "off-screen arriving card must not fly: {:?}",
        phone.window.screen.shared
    );
    phone.back();
    let from_text2 = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| {
            matches!(
                &n.content,
                Some(Content::Text(p)) if p.pieces.first().is_some_and(|it| it.text == "Thursday")
            )
            .then_some(id)
        })
        .unwrap();
    let from_box2 = phone.window.screen.nodes[&from_text2].parent.unwrap();
    assert_ne!(from_box, 0);

    // With `on open { where.show("thu", at: .Start) }`, the first block jumps to x = 720 AND flies `thu-card` straight into it.
    phone.press("WithShow", "");
    let side_scroll = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| matches!(n.scroll, Some((true, ..))).then_some(id))
        .unwrap();
    assert_eq!(
        phone.window.screen.scroll_to,
        vec![(side_scroll, [720, 0], 0)]
    );
    assert_eq!(
        phone.window.screen.shared.len(),
        1,
        "expected shared flight into Thursday column, got {:?}",
        phone.window.screen.shared
    );
    let (to_box, paired_from, motion, along) = phone.window.screen.shared[0];
    assert_eq!(paired_from, from_box2);
    assert_ne!(motion, 0);
    assert_eq!(along, 0);
    assert!(phone.window.visible("Thursday"));
    assert!(!phone.window.visible("Mon"));
    assert!(phone.window.screen.nodes.contains_key(&to_box));
}

#[test]
fn screen_look_checks_allowed_fields_states_and_targets() {
    let check_src = |text: &str| {
        drip_compiler::check(&[Source {
            name: "main",
            text,
            plugin: false,
        }])
    };
    let good = r#"
theme Base {
  look screen {
    enter: .Slide
    transition: 250ms
    wide { enter: .Fade  transition: spring(300, damping: 0.9) }
    dark { transition: 200ms }
    less_motion { enter: .None }
  }
  look Detail { enter: .Grow }
}
look Instant { enter: .None }
screen Home() { text("Home") }
screen Detail() { text("Detail") }
screen Instant() { text("Instant") }
fn main() { open(Home()) }
"#;
    let checked = check_src(good);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);

    for (bad, expect) in [
        (
            "look screen { exit: .Fade }\nscreen Home() { text(\"A\") }",
            "`back` plays `enter` in reverse",
        ),
        (
            "look screen { pad: 8 }\nscreen Home() { text(\"A\") }",
            "A screen look can't set `pad`",
        ),
        (
            "look screen { pressed { enter: .Fade } }\nscreen Home() { text(\"A\") }",
            "A screen has no `pressed` state",
        ),
        (
            "look screen.fast { enter: .Fade }\nscreen Home() { text(\"A\") }",
            "A screen has no named looks",
        ),
        (
            "look Home.fast { enter: .Fade }\nscreen Home() { text(\"A\") }",
            "The screen `Home` has no named looks",
        ),
        (
            "look Ask { enter: .Fade }\nscreen Ask() over dialog { text(\"A\") }",
            "opens over `dialog`",
        ),
        (
            "look screen { transition: spring(0) }\nscreen Home() { text(\"A\") }",
            "above 0",
        ),
    ] {
        let checked = check_src(bad);
        let all: Vec<String> = checked
            .errors
            .iter()
            .map(|e| format!("{} {} {:?}", e.code, e.message, e.fix))
            .collect();
        assert!(
            all.iter().any(|s| s.contains(expect)),
            "expected `{expect}` in {all:?} for:\n{bad}"
        );
    }
}

#[test]
fn whole_screen_transitions_ways_overrides_theme_switch_and_rtl() {
    let mut phone = Phone::new(
        r#"
theme Base {
  look screen { enter: .Slide  transition: 300ms }
  look FadeOne { enter: .Fade }
  look GrowOne { enter: .Grow  transition: spring(200, damping: 0.9) }
  look Instant { enter: .None }
}
theme Quick from Base {
  look screen { enter: .Fade  transition: 150ms }
}
screen Home() {
  column(width: .fill, height: .fill) {
    button("Slide") { go(SlideOne()) }
    button("Fade") { go(FadeOne()) }
    button("Grow") { go(GrowOne()) }
    button("Instant") { go(Instant()) }
    button("Quick") { Quick.use() }
    button("Tab") { open(TabTwo()) }
    button("Dlg") { go(OverDlg()) }
    button("TwoGo") {
      go(FadeOne())
      go(GrowOne())
    }
  }
}
screen SlideOne() {
  column(width: .fill, height: .fill) {
    text("SlideOne")
    button("Next") { go(FadeOne()) }
    button("Back") { back() }
  }
}
screen FadeOne() {
  column(width: .fill, height: .fill) {
    text("FadeOne")
    button("Back") { back() }
  }
}
screen GrowOne() {
  column(width: .fill, height: .fill) {
    text("GrowOne")
    button("Back") { back() }
  }
}
screen Instant() {
  column(width: .fill, height: .fill) {
    text("Instant")
    button("Back") { back() }
  }
}
screen TabTwo() {
  column(width: .fill, height: .fill) {
    text("TabTwo")
    button("HomeTab") { open(Home()) }
  }
}
screen OverDlg() over dialog {
  column {
    text("Dialog")
    button("Close") { back() }
    button("DlgGo") { go(SlideOne()) }
  }
}
fn main() { open(Home()) }
"#,
    );
    let mut now = 1_000i64;
    let settle_all = |p: &mut Phone, now: &mut i64| {
        *now += 3_000;
        p.live.tick(&mut p.said, *now);
        p.draw();
    };
    // Enable animations (less_motion = false) in LTR.
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.live.tick(&mut phone.said, now);
    phone.draw();
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // 1. Slide forward: Home holds at index 0 (hidden+disabled), SlideOne enters on top at index 1.
    let home_root = phone.window.screen.nodes[&0].kids[0];
    phone.press("Slide", "");
    let kids = phone.window.screen.nodes[&0].kids.clone();
    assert_eq!(kids.len(), 2, "holding page + entering page");
    assert_eq!(kids[0], home_root, "old page holds underneath");
    let slide_root = kids[1];
    assert_eq!(
        phone.window.screen.nodes[&home_root].says.state, 24,
        "holding page is hidden and disabled for fingers and screen readers"
    );
    assert_eq!(phone.window.screen.nodes[&slide_root].says.state, 0);
    // Engine clock schedules drop at 300 ms; zero work before then.
    assert_eq!(phone.live.next_tick(), Some(now + 300));
    now += 300;
    phone.live.tick(&mut phone.said, now);
    phone.draw();
    assert_eq!(phone.window.screen.nodes[&0].kids, [slide_root]);

    // 2. Slide back: Home is revealed at index 0, SlideOne exits on top at index 1 to +width (LTR).
    phone.press("Back", "");
    let kids = phone.window.screen.nodes[&0].kids.clone();
    assert_eq!(kids.len(), 2);
    assert_eq!(kids[1], slide_root, "departing page exits on top");
    assert_eq!(phone.window.screen.nodes[&slide_root].says.state, 24);
    assert_eq!(
        phone.window.screen.nodes[&slide_root].place[0], 400,
        "slides out to reading end (+width in LTR)"
    );
    settle_all(&mut phone, &mut now);
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // 3. Per-screen Fade inherits 300ms transition from `look screen`; Back fades out to opacity 0.
    phone.press("Fade", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 2);
    assert_eq!(phone.live.next_tick(), Some(now + 300));
    let fade_root = phone.window.screen.nodes[&0].kids[1];
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    assert_eq!(phone.window.screen.nodes[&0].kids[1], fade_root);
    assert_eq!(phone.window.screen.nodes[&fade_root].look.opacity, 0.0);
    settle_all(&mut phone, &mut now);

    // 4. Per-screen Grow with spring: Back shrinks to 0.8 and fades to 0, using spring settling time.
    phone.press("Grow", "");
    let grow_root = phone.window.screen.nodes[&0].kids[1];
    let spring_end = phone.live.next_tick().expect("spring timer");
    assert!(
        spring_end > now + 300 && spring_end < now + 2_000,
        "{spring_end}"
    );
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    assert_eq!(phone.window.screen.nodes[&grow_root].look.opacity, 0.0);
    assert!((phone.window.screen.nodes[&grow_root].look.scale - 0.8).abs() < 0.01);
    settle_all(&mut phone, &mut now);

    // 5. Per-screen Instant (`.None`): switches at once on both go and back.
    phone.press("Instant", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
    phone.press("Back", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // 6. `open` for tabs switches at once even when `look screen` is `.Slide`.
    phone.press("Tab", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
    phone.press("HomeTab", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);

    // 7. Dialog over page: open/close does not slide Home; `DlgGo` slides SlideOne over Home.
    let home_before_dlg = phone.window.screen.nodes[&0].kids[0];
    phone.press("Dlg", "");
    assert_eq!(phone.window.screen.nodes[&0].kids[0], home_before_dlg);
    phone.press("Close", "");
    settle_all(&mut phone, &mut now);
    assert_eq!(phone.window.screen.nodes[&0].kids, [home_before_dlg]);
    phone.press("Dlg", "");
    phone.press("DlgGo", "");
    assert!(phone.has("SlideOne"));
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    settle_all(&mut phone, &mut now);
    phone.press("Close", "");
    settle_all(&mut phone, &mut now);

    // 8. Interruptions: `back` mid-enter drops older holding page immediately; second `go` mid-enter drops older holding page; TwoGo skips middle.
    phone.press("Slide", "");
    let mid_home = phone.window.screen.nodes[&0].kids[0];
    let mid_slide = phone.window.screen.nodes[&0].kids[1];
    phone.press("Back", "");
    assert!(
        !phone.window.screen.nodes.contains_key(&mid_home),
        "older holding page dropped immediately on mid-enter back"
    );
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 2);
    assert_eq!(phone.window.screen.nodes[&0].kids[1], mid_slide);
    // Start a fresh `go` while `mid_slide` is still exiting -> `mid_slide` drops immediately.
    phone.press("Slide", "");
    assert!(!phone.window.screen.nodes.contains_key(&mid_slide));
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 2);
    // Rapid second `go` while entering -> older holding page drops immediately.
    let hold_1 = phone.window.screen.nodes[&0].kids[0];
    phone.press("Next", "");
    assert!(!phone.window.screen.nodes.contains_key(&hold_1));
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 2);
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    settle_all(&mut phone, &mut now);

    // TwoGo in one block: skips FadeOne, runs GrowOne's spring directly from Home.
    phone.press("TwoGo", "");
    assert!(phone.has("GrowOne"));
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 2);
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    settle_all(&mut phone, &mut now);

    // 9. Right-to-left: Slide exits to -width (-400).
    let mut rtl = Window::event(false, true);
    rtl[39] = 1;
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    phone.press("Slide", "");
    let rtl_slide = phone.window.screen.nodes[&0].kids[1];
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    assert_eq!(
        phone.window.screen.nodes[&rtl_slide].place[0], -400,
        "slides out to reading end (-width in RTL)"
    );
    settle_all(&mut phone, &mut now);

    // 10. Back gesture on Slide and Grow: clears gesture FOLLOW on commit and plays reverse; mid-enter peek drops older holding page.
    phone.press("Slide", "");
    let hold_before_peek = phone.window.screen.nodes[&0].kids[0];
    let peek_slide = phone.window.screen.nodes[&0].kids[1];
    phone.live.deliver(&mut phone.said, &[14, 1, 0]).unwrap();
    phone.draw();
    assert!(!phone.window.screen.nodes.contains_key(&hold_before_peek));
    assert!(!phone.window.screen.nodes[&peek_slide].follows.is_empty());
    phone.back();
    assert!(
        phone.window.screen.nodes[&peek_slide].follows.is_empty(),
        "back gesture commit clears FOLLOW before Slide exit"
    );
    assert_eq!(phone.window.screen.nodes[&peek_slide].place[0], -400);
    settle_all(&mut phone, &mut now);

    // 11. Theme.use switches `look screen` to Quick (Fade 150ms).
    phone.press("Quick", "");
    phone.press("Slide", "");
    let quick_slide = phone.window.screen.nodes[&0].kids[1];
    assert_eq!(phone.live.next_tick(), Some(now + 150));
    settle_all(&mut phone, &mut now);
    phone.press("Back", "");
    assert_eq!(phone.window.screen.nodes[&quick_slide].look.opacity, 0.0);
    settle_all(&mut phone, &mut now);

    // 12. Turning the phone (window resize) mid-transition drops leaving pages immediately.
    phone.press("Slide", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 2);
    let mut wide = Window::event(false, true);
    wide[1..5].copy_from_slice(&800i32.to_le_bytes());
    wide[5..9].copy_from_slice(&400i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &wide).unwrap();
    phone.draw();
    assert_eq!(
        phone.window.screen.nodes[&0].kids.len(),
        1,
        "resize mid-transition drops leaving page"
    );

    // 13. Remove animations (`less_motion = true`): jumps at once.
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, false))
        .unwrap();
    phone.draw();
    phone.press("Back", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
    phone.press("Grow", "");
    assert_eq!(phone.window.screen.nodes[&0].kids.len(), 1);
}

#[test]
fn screen_transition_fits_flights_and_costs_nothing_when_unset() {
    // Unset: plain screen switch emits zero motions and keeps zero leaving pages.
    let mut plain = Phone::new(
        r#"
screen A() { button("Go") { go(B()) } }
screen B() { button("Back") { back() } }
fn main() { open(A()) }
"#,
    );
    plain
        .live
        .deliver(&mut plain.said, &Window::event(false, true))
        .unwrap();
    plain.draw();
    plain.press("Go", "");
    assert!(
        plain.window.screen.motions.is_empty(),
        "unset screen look must not add motions on plain switch"
    );
    assert_eq!(plain.window.screen.nodes[&0].kids.len(), 1);

    // With shared part + `look screen { enter: .Slide  transition: 420ms }`:
    // flight wins over slide and departing page fades over 420ms instead of 200ms.
    let mut flying = Phone::new(
        r#"
look screen { enter: .Slide  transition: 420ms }
screen Home() {
  column(width: .fill, height: .fill) {
    box(shared: "hero", transition: 420ms, width: 120, height: 60) {
      tap { go(Detail()) }
      text("Open")
    }
  }
}
screen Detail() {
  column(width: .fill, height: .fill) {
    box(shared: "hero", transition: 420ms, width: 300, height: 180) {
      text("Hero")
    }
    button("Back") { back() }
  }
}
fn main() { open(Home()) }
"#,
    );
    flying
        .live
        .deliver(&mut flying.said, &Window::event(false, true))
        .unwrap();
    flying.live.tick(&mut flying.said, 1_000);
    flying.draw();
    let home_root = flying.window.screen.nodes[&0].kids[0];
    flying.press("Open", "");
    assert_eq!(flying.window.screen.shared.len(), 1);
    assert_eq!(
        flying.window.screen.nodes[&0].kids[1], home_root,
        "with flight, departing page fades on top rather than holding underneath a slide"
    );
    assert_eq!(flying.window.screen.nodes[&home_root].look.opacity, 0.0);
    assert_eq!(flying.live.next_tick(), Some(1_420));
}

#[test]
fn opacity_on_text_and_canvas_works_without_extra_parts() {
    let mut phone = Phone::new(
        r#"
state dim = false
screen Home() {
  let track = scrolled()
  column(width: .fill, height: .fill) {
    text("Plain")
    text("Static", opacity: 0.4)
    text("Fading", opacity: if dim { 0.2 } else { 1.0 }, transition: 200ms)
    text("Following", opacity: track.follow([0: 1, 100: 0]))
    canvas("fading", width: 100, height: 40, opacity: if dim { 0.3 } else { 0.8 }, transition: 200ms) {
      w, h => [rect(0, 0, w, h, fill: .accent)]
    }
    canvas("following", width: 100, height: 40, opacity: track.follow([0: 1, 100: 0])) {
      w, h => [rect(0, 0, w, h, fill: .accent)]
    }
    scroll(scroll: track, height: 100) {
      box(height: 400) { text("Inside") }
    }
    button("Toggle") { dim = !dim }
  }
}
fn main() { open(Home()) }
"#,
    );
    phone
        .live
        .deliver(&mut phone.said, &Window::event(false, true))
        .unwrap();
    phone.draw();

    let find_text = |phone: &Phone, words: &str| {
        phone
            .window
            .screen
            .nodes
            .values()
            .find(|n| {
                n.part == 2
                    && matches!(&n.content, Some(drip_engine::layout::Content::Text(p)) if p.pieces.iter().map(|it| it.text.as_str()).collect::<String>() == words)
            })
            .cloned()
            .unwrap_or_else(|| panic!("missing text {words}"))
    };
    let canvases: Vec<_> = phone
        .window
        .screen
        .nodes
        .values()
        .filter(|n| n.part == 4)
        .cloned()
        .collect();
    assert_eq!(canvases.len(), 2);

    let plain = find_text(&phone, "Plain");
    let static_t = find_text(&phone, "Static");
    let fading_t = find_text(&phone, "Fading");
    let following_t = find_text(&phone, "Following");
    // All four texts share the same direct parent column: no extra wrapper box.
    assert_eq!(plain.parent, static_t.parent);
    assert_eq!(plain.parent, fading_t.parent);
    assert_eq!(plain.parent, following_t.parent);
    assert_eq!(plain.look.opacity, 1.0);
    assert!(plain.follows.is_empty());
    assert_eq!(static_t.look.opacity, 0.4);
    assert_eq!(fading_t.look.opacity, 1.0);
    assert_eq!(following_t.follows.len(), 1);
    assert!(canvases.iter().any(|c| (c.look.opacity - 0.8).abs() < 1e-6));
    assert!(canvases.iter().any(|c| c.follows.len() == 1));

    phone.press("Toggle", "");
    assert_eq!(find_text(&phone, "Fading").look.opacity, 0.2);
    let canvases: Vec<_> = phone
        .window
        .screen
        .nodes
        .values()
        .filter(|n| n.part == 4)
        .cloned()
        .collect();
    assert!(canvases.iter().any(|c| (c.look.opacity - 0.3).abs() < 1e-6));
}

#[test]
fn drag_axes_mask_inactive_axis_and_both_gives_distance() {
    let mut phone = Phone::new(
        r#"
state log = ""

behavior Across() {
  let d = drag(.Across)
  action("A") { }
  look { move_x: d.x }
  on d.moved { log = "a:{round(d.x)},{round(d.y)}" }
  on d.end { far => log = "ae:{round(d.x)},{round(d.y)},{round(far)}" }
}

behavior Down() {
  let d = drag(.Down)
  action("D") { }
  look { move_y: d.y }
  on d.moved { log = "d:{round(d.x)},{round(d.y)}" }
  on d.end { far => log = "de:{round(d.x)},{round(d.y)},{round(far)}" }
}

behavior Free() {
  let d = drag(.Both)
  action("F") { }
  look { move_x: d.x  move_y: d.y }
  on d.moved { log = "b:{round(d.x)},{round(d.y)}" }
  on d.end { dist => log = "be:{round(d.x)},{round(d.y)},{round(dist)}" }
}

behavior DynamicBoth(way: Way) {
  let d = drag(way, rest: [0, 100])
  action("Dyn") { }
  look { move_x: d.x  move_y: d.y }
  on d.end { dist => log = "dy:{round(d.x)},{round(d.y)},{round(dist)}" }
}

screen Home() {
  column {
    text(log)
    card { Across()  text("AcrossCard") }
    card { Down()  text("DownCard") }
    card { Free()  text("FreeCard") }
    card { DynamicBoth(.Both)  text("DynCard") }
  }
}

fn main() { open(Home()) }
"#,
    );

    let of = |phone: &Phone, label: &str| {
        let mut at = phone
            .window
            .parts()
            .into_iter()
            .find_map(|part| {
                part.text
                    .filter(|(_, words)| words == label)
                    .map(|(id, _)| id)
            })
            .expect(label);
        while phone.window.screen.nodes[&at].follows.is_empty() {
            at = phone.window.screen.nodes[&at].parent.unwrap();
        }
        at
    };
    let across = of(&phone, "AcrossCard");
    let down = of(&phone, "DownCard");
    let free = of(&phone, "FreeCard");
    let dyn_both = of(&phone, "DynCard");

    assert_eq!(phone.window.screen.nodes[&across].hears, hears::DRAG_ACROSS);
    assert_eq!(phone.window.screen.nodes[&down].hears, hears::DRAG_DOWN);
    assert_eq!(
        phone.window.screen.nodes[&free].hears,
        hears::DRAG_ACROSS | hears::DRAG_DOWN
    );
    // Dynamic `.Both` with `rest` safely ignores `rest` (no AFTER_SCROLLS, no rest places).
    assert_eq!(
        phone.window.screen.nodes[&dyn_both].hears,
        hears::DRAG_ACROSS | hears::DRAG_DOWN
    );
    assert!(phone.window.screen.nodes[&dyn_both].rest.is_none());

    // `.Across` zeroes `y` even on a diagonal event.
    phone.drag(across, 0, [0.0, 0.0]);
    phone.drag(across, 1, [40.0, 25.0]);
    assert!(phone.has("a:40,0"), "{}", phone.window.screen);
    phone.drag(across, 2, [40.0, 25.0]);
    assert!(phone.has("ae:40,0,40"), "{}", phone.window.screen);

    // `.Down` zeroes `x` even on a diagonal event.
    phone.drag(down, 0, [0.0, 0.0]);
    phone.drag(down, 1, [18.0, 50.0]);
    assert!(phone.has("d:0,50"), "{}", phone.window.screen);
    phone.drag(down, 2, [18.0, 50.0]);
    assert!(phone.has("de:0,50,50"), "{}", phone.window.screen);

    // `.Both` keeps both `x` and `y` and gives Euclidean distance (3-4-5 triangle -> 50) in `end`.
    phone.drag(free, 0, [0.0, 0.0]);
    phone.drag(free, 1, [30.0, 40.0]);
    assert!(phone.has("b:30,40"), "{}", phone.window.screen);
    phone.drag(free, 2, [30.0, 40.0]);
    assert!(phone.has("be:30,40,50"), "{}", phone.window.screen);

    // TakenAway on `.Both` resets to 0, 0, distance 0.
    phone.drag(free, 0, [0.0, 0.0]);
    phone.drag(free, 1, [15.0, 20.0]);
    phone.drag(free, 3, [15.0, 20.0]);
    assert!(phone.has("be:0,0,0"), "{}", phone.window.screen);

    // Dynamic `.Both` also delivers both axes and distance.
    phone.drag(dyn_both, 0, [0.0, 0.0]);
    phone.drag(dyn_both, 2, [60.0, 80.0]);
    assert!(phone.has("dy:60,80,100"), "{}", phone.window.screen);
}

#[test]
fn drag_place_picks_exact_or_closest_rest_and_defaults_to_first() {
    let mut phone = Phone::new(
        r#"
state wanted: num? = nil
state ended = -1

behavior Sheet(p: num?) {
  let d = drag(.Down, rest: [10, 72, 200], place: p)
  action("Sheet") { }
  look { move_y: d.y }
  on d.end { at => ended = round(at) }
}

screen Home() {
  column {
    text("ended {ended}")
    button("Exact72") { wanted = 72 }
    button("Near200") { wanted = 160 }
    button("Tie") { wanted = 41 }
    button("Nil") { wanted = nil }
    card { Sheet(wanted)  text("Panel") }
  }
}

fn main() { open(Home()) }
"#,
    );

    let panel_at = |phone: &Phone| around(phone, "Panel").rest.as_ref().unwrap().1;
    // Default `place: nil` starts at the first rest place (index 0 -> 10).
    assert_eq!(panel_at(&phone), 0);

    // Exact match `72` -> index 1.
    phone.press("Exact72", "");
    assert_eq!(panel_at(&phone), 1);

    // Closest match `160` -> closer to 200 (gap 40) than 72 (gap 88) -> index 2.
    phone.press("Near200", "");
    assert_eq!(panel_at(&phone), 2);

    // Exact tie `41` between 10 (gap 31) and 72 (gap 31) -> first one (index 0).
    phone.press("Tie", "");
    assert_eq!(panel_at(&phone), 0);

    // Finger moves to index 2 (200), script keeps `wanted = 41` (index 0), so after `on drag.end` it settles back to 0.
    rests(&mut phone, "Panel", 2);
    assert!(phone.has("ended 200"));
    assert_eq!(panel_at(&phone), 0);

    // Clearing `place` back to `nil` lets the finger move it without snapping back.
    phone.press("Nil", "");
    rests(&mut phone, "Panel", 1);
    assert!(phone.has("ended 72"));
}

#[test]
fn key_resets_state_on_open_and_drops_old_while_unchanged_keeps_it() {
    let mut phone = Phone::new(
        r#"
type UserId = new int
enum Tab { First, Second }
type Item { key id: int, label: text }

state opens = 0
state ticks = 0
state noise = 0
state current = UserId(1)
state tab = Tab.First
state nested_inner = "a"

view Counter(tag: text) {
  state n = 0
  on open { opens += 1 }
  on every(10s) { ticks += 1 }
  row {
    text("{tag}:{n}")
    button("Inc {tag}") { n += 1 }
  }
}

screen Home() {
  let item = Item { id: current.raw, label: "item" }
  column {
    text("meta {opens} {ticks} {noise}")
    button("Noise") { noise += 1 }
    button("SwitchUser") { current = UserId(2) }
    button("SwitchTab") { tab = .Second }
    button("SwitchInner") { nested_inner = "b" }
    key(current) {
      Counter("one")
      Counter("two")
    }
    key(tab) {
      key(nested_inner) {
        Counter("nest")
      }
    }
    key(item) {
      text("rec {item.id}")
    }
  }
}

fn main() { open(Home()) }
"#,
    );

    let text_node = |phone: &Phone, label: &str| {
        phone
            .window
            .parts()
            .into_iter()
            .find_map(|part| {
                part.text
                    .filter(|(_, words)| words == label)
                    .map(|(id, _)| id)
            })
            .unwrap_or_else(|| panic!("missing text {label}"))
    };

    // Layout transparency: `rec 1` sits directly under the `column`, with no extra wrapper box for `key`.
    let meta_parent = phone.window.screen.nodes[&text_node(&phone, "meta 3 0 0")].parent;
    let rec_parent = phone.window.screen.nodes[&text_node(&phone, "rec 1")].parent;
    assert_eq!(meta_parent, rec_parent);

    // Three Counter instances opened once each (`one`, `two`, `nest`).
    assert!(phone.has("one:0") && phone.has("two:0") && phone.has("nest:0"));
    assert!(phone.has("meta 3 0 0"));

    // Bump states inside keyed views.
    phone.press("Inc one", "");
    phone.press("Inc two", "");
    phone.press("Inc nest", "");
    assert!(phone.has("one:1") && phone.has("two:1") && phone.has("nest:1"));

    // Unrelated redraw with unchanged keys preserves state, node identity, and does not re-fire `on open`.
    let one_node_before = text_node(&phone, "one:1");
    phone.press("Noise", "");
    assert!(phone.has("meta 3 0 1"));
    assert!(phone.has("one:1") && phone.has("two:1") && phone.has("nest:1"));
    assert_eq!(text_node(&phone, "one:1"), one_node_before);

    // Changing `current` resets BOTH `one` and `two` (new states, new nodes, two new `on open`s), leaves `nest` untouched,
    // and drops old `on every(10s)` handlers so only 3 live counters tick (not 5!).
    phone.press("SwitchUser", "");
    assert!(phone.has("one:0") && phone.has("two:0") && phone.has("nest:1"));
    assert!(phone.has("rec 2"));
    assert!(phone.has("meta 5 0 1"), "{}", phone.window.screen);
    assert_ne!(text_node(&phone, "one:0"), one_node_before);

    phone.tick(11_000);
    assert!(phone.has("meta 5 3 1"), "{}", phone.window.screen);

    // Changing inner nested key resets `nest` alone.
    phone.press("SwitchInner", "");
    assert!(phone.has("nest:0"));
    assert!(phone.has("meta 6 3 1"), "{}", phone.window.screen);

    // Changing outer nested enum key resets `nest` again.
    phone.press("Inc nest", "");
    assert!(phone.has("nest:1"));
    phone.press("SwitchTab", "");
    assert!(phone.has("nest:0"));
    assert!(phone.has("meta 7 3 1"), "{}", phone.window.screen);
}

#[test]
fn key_inside_for_resets_only_that_row() {
    let mut phone = Phone::new(
        r#"
type RowItem { key id: int, name: text, rev: int }
state items = [
  RowItem { id: 1, name: "A", rev: 0 }
  RowItem { id: 2, name: "B", rev: 0 }
]

view RowBox(name: text) {
  state taps = 0
  row {
    text("{name}={taps}")
    button("Tap {name}") { taps += 1 }
  }
}

screen Home() {
  column {
    button("Reset B") { items[1].rev += 1 }
    for item in items {
      key(item.rev) {
        RowBox(item.name)
      }
    }
  }
}

fn main() { open(Home()) }
"#,
    );

    phone.press("Tap A", "");
    phone.press("Tap B", "");
    assert!(phone.has("A=1") && phone.has("B=1"));

    // Bumping `rev` on row B resets only row B; row A keeps its state.
    phone.press("Reset B", "");
    assert!(
        phone.has("A=1") && phone.has("B=0"),
        "{}",
        phone.window.screen
    );
}

#[test]
fn key_plays_exit_motion_and_keeps_saved_as_before() {
    // 1. Exit motion on key change, just like `if`.
    let mut phone = Phone::moving(
        r#"
state phase = 1

screen Home() {
  column {
    button("Next") { phase += 1 }
    key(phase) {
      box(exit: .Fade, transition: 300ms) {
        text("phase {phase}")
      }
    }
  }
}

fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("phase 1"));
    phone.press("Next", "");
    // While exiting, both old and new are present until the exit motion finishes.
    assert!(
        phone.window.shows("phase 1") && phone.window.shows("phase 2"),
        "{}",
        phone.window.screen
    );
    assert!(phone.live.next_tick().is_some());
    phone.tick(1_300);
    assert!(
        !phone.window.shows("phase 1") && phone.window.shows("phase 2"),
        "{}",
        phone.window.screen
    );

    // 2. `saved` inside a keyed view stays keyed by the view's own `key` input, while transient `state` resets.
    let mut phone = Phone::new(
        r#"
state round = 0
state doc = "alpha"

view Editor(key id: text) {
  state local = 0
  saved kept = 0
  column {
    text("{id}:{local}:{kept}")
    button("Bump") {
      local += 1
      kept += 1
    }
  }
}

screen Home() {
  column {
    button("NewRound") { round += 1 }
    button("Beta") { doc = "beta" }
    button("Alpha") { doc = "alpha" }
    key(round) {
      Editor(doc)
    }
  }
}

fn main() { open(Home()) }
"#,
    );
    assert!(phone.has("alpha:0:0"));
    phone.press("Bump", "");
    assert!(phone.has("alpha:1:1"));

    // Changing `round` resets transient `local`, while `saved kept` for `"alpha"` stays 1!
    phone.press("NewRound", "");
    assert!(phone.has("alpha:0:1"), "{}", phone.window.screen);

    // Switching `doc` to `"beta"` starts `"beta"`'s saved state at 0, and switching back restores `"alpha"`'s saved 1.
    phone.press("Beta", "");
    assert!(phone.has("beta:0:0"), "{}", phone.window.screen);
    phone.press("Alpha", "");
    assert!(phone.has("alpha:0:1"), "{}", phone.window.screen);
}

#[test]
fn drag_reports_origin_and_release_speed_and_mirrors_in_rtl() {
    let source = r#"
state log_move = ""
state log_end = ""
state log_rest = ""

behavior FreeDrag() {
  let d = drag(.Both)
  action("Reset") { log_end = "" }
  on d.began { log_move = "b:{round(d.from_x)},{round(d.from_y)}:{round(d.speed_x)},{round(d.speed_y)}" }
  on d.moved { log_move = "m:{round(d.from_x)},{round(d.from_y)}:{round(d.speed_x)},{round(d.speed_y)}" }
  on d.end { log_end = "e:{round(d.from_x)},{round(d.from_y)}:{round(d.speed_x)},{round(d.speed_y)}" }
}

behavior RestDrag() {
  let d = drag(.Across, rest: [0, 100])
  action("Reset") { log_rest = "" }
  on d.end { at => log_rest = "r:{round(at)}:{round(d.from_x)},{round(d.from_y)}:{round(d.speed_x)},{round(d.speed_y)}" }
}

screen Home() {
  column {
    text(log_move)
    text(log_end)
    text(log_rest)
    box(width: 200, height: 100) {
      text("Free")
      FreeDrag()
    }
    box(width: 200, height: 100) {
      text("Rest")
      RestDrag()
    }
  }
}

fn main() { go(Home()) }
"#;
    let mut phone = Phone::new(source);
    let free = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.hears == (hears::DRAG_ACROSS | hears::DRAG_DOWN))
        .map(|(&id, _)| id)
        .unwrap();
    let rest = phone
        .window
        .screen
        .nodes
        .iter()
        .find(|(_, n)| n.hears == (hears::DRAG_ACROSS | hears::AFTER_SCROLLS))
        .map(|(&id, _)| id)
        .unwrap();

    // Before release, speed is always 0 even if non-zero speed bytes arrive.
    phone.drag_full(free, 0, [0.0, 0.0], [500.0, 600.0], [40.0, 25.0]);
    assert!(phone.has("b:40,25:0,0"), "{}", phone.window.screen);
    phone.drag_full(free, 1, [30.0, 20.0], [800.0, -400.0], [40.0, 25.0]);
    assert!(phone.has("m:40,25:0,0"), "{}", phone.window.screen);
    // On release, speed is in units/s (unit == 1 here) and clamped at 50_000.
    phone.drag_full(free, 2, [30.0, 20.0], [1200.0, -90000.0], [40.0, 25.0]);
    assert!(phone.has("e:40,25:1200,-50000"), "{}", phone.window.screen);
    // Taken away reports 0 speed.
    phone.drag_full(free, 0, [0.0, 0.0], [0.0, 0.0], [10.0, 15.0]);
    phone.drag_full(free, 3, [10.0, 10.0], [900.0, 900.0], [10.0, 15.0]);
    assert!(phone.has("e:10,15:0,0"), "{}", phone.window.screen);

    // Drag with rest carries origin and release speed into `on drag.end` (and projects speed_y = 0 for .Across).
    phone.drag_full(rest, 0, [0.0, 0.0], [0.0, 0.0], [30.0, 50.0]);
    phone.drag_full(rest, 2, [80.0, 0.0], [750.0, 999.0], [30.0, 50.0]);
    let mut rests = vec![11u8];
    rests.extend(rest.to_le_bytes());
    rests.extend(1u16.to_le_bytes());
    phone.live.deliver(&mut phone.said, &rests).unwrap();
    phone.draw();
    assert!(phone.has("r:100:30,50:750,0"), "{}", phone.window.screen);

    // In right-to-left (mirrored), from_x mirrors across width (200 - 40 = 160) and speed_x negates.
    let mut rtl = Window::begins();
    rtl[39] = 1; // right_to_left = true
    phone.live.deliver(&mut phone.said, &rtl).unwrap();
    phone.draw();
    phone.drag_full(free, 0, [0.0, 0.0], [0.0, 0.0], [40.0, 25.0]);
    phone.drag_full(free, 2, [-30.0, 20.0], [-600.0, 300.0], [40.0, 25.0]);
    assert!(phone.has("e:160,25:600,300"), "{}", phone.window.screen);
}

#[test]
fn a_zoom_hears_its_scale_when_it_rests_and_goes_to_another() {
    let mut phone = Phone::new(
        r#"
screen Home() {
  state at = 1.0
  state heard = 0
  column(pad: 16, gap: 12) {
    text("at {at} heard {heard}")
    box(width: 200, height: 200) {
      zoom(most: 4, at: at, set: next => { at = next  heard += 1 }) {
        box(width: 200, height: 200) { text("Map") }
      }
    }
    button("Set") { at = 3 }
    button("Too big") { at = 9 }
  }
}
fn main() { go(Home()) }
"#,
    );
    let id = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, node)| (node.zoom[0] == 4.0).then_some(id))
        .expect("a zoom");
    assert_eq!(phone.window.screen.nodes[&id].zoom, [4.0, 1.0]);
    assert!(phone.has("at 1 heard 0"));
    let mut event = vec![16];
    event.extend(id.to_le_bytes());
    event.extend(2.5f32.to_bits().to_le_bytes());
    phone.live.deliver(&mut phone.said, &event).unwrap();
    phone.draw();
    assert!(phone.has("at 2.5 heard 1"), "{}", phone.window.screen);
    phone.press("Set", "");
    assert!(phone.has("at 3 heard 1"));
    assert_eq!(phone.window.screen.nodes[&id].zoom, [4.0, 3.0]);
    phone.press("Too big", "");
    assert_eq!(phone.window.screen.nodes[&id].zoom, [4.0, 4.0]);
}

#[test]
fn source_state_looks_without_fetching_and_follows_updates() {
    let mut phone = Phone::new(
        r#"
state fetches = 0
source news: text = load()
fn load() -> text! {
  wait(1s)
  fetches += 1
  return "one"
}
screen Home() {
  column {
    text("state {news.state.loading} {news.state.updated != nil} {fetches}")
    button("Refresh") { news.refresh() }
  }
}
fn main() { go(Home()) }
"#,
    );
    assert!(phone.has("state false false 0"), "{}", phone.window.screen);
    assert!(
        phone.waits().is_empty(),
        "looking at its state must not fetch"
    );
    phone.press("Refresh", "");
    assert!(phone.has("state true false 0"), "{}", phone.window.screen);
    assert_eq!(phone.waits().len(), 1);
    phone.answer();
    assert!(phone.has("state false true 1"), "{}", phone.window.screen);
}

#[test]
fn a_source_without_state_reads_has_no_quiet_states_and_the_same_bytes() {
    let base = r#"
source news: text = load()
fn load() -> text! {
  wait(1s)
  return "one"
}
screen Home() {
  text("value {news.value != nil}")
}
fn main() { go(Home()) }
"#;
    let build = |text: &str| {
        let app = app(text);
        let main = app
            .decls
            .iter()
            .position(|it| it.name == "main" && matches!(it.kind, DeclKind::Fn(_)))
            .expect("main");
        let built = build_to_run(&app, &[main]).unwrap_or_else(|errors| panic!("{errors:?}"));
        let bytes = drip_code::encode(&built.module);
        (built.module, bytes)
    };
    let (module, bytes) = build(base);
    assert!(module.sources[0].seen_updated.is_none());
    assert!(module.sources[0].seen_loading.is_none());
    let quiet = |name: &str| name.ends_with(" state updated") || name.ends_with(" state loading");
    assert!(
        !module.states.iter().any(|it| quiet(&it.name)),
        "{:?}",
        module.states
    );
    // A function that is not built and reads `.state` adds nothing, so the module has the same bytes.
    let unused = format!("{base}\nfn unused() -> bool {{ news.state.loading }}\n");
    let (unused_module, unused_bytes) = build(&unused);
    assert_eq!(bytes, unused_bytes);
    assert_eq!(module.sources, unused_module.sources);
    // Built code that reads `.state`, also through a name, gets both quiet states.
    for read in [
        r#"text("state {news.state.loading}")"#,
        r#"let one = news
  text("state {one.state.loading}")"#,
    ] {
        let source = base.replace(r#"text("value {news.value != nil}")"#, read);
        let (module, _) = build(&source);
        assert!(module.sources[0].seen_updated.is_some());
        assert!(module.sources[0].seen_loading.is_some());
        let names: Vec<_> = module
            .states
            .iter()
            .filter(|it| quiet(&it.name))
            .map(|it| &*it.name)
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }
}

#[test]
fn scroll_clip_cross_sets_and_toggles_flag_on_scroll_nodes() {
    let mut phone = Phone::new(
        r#"
state clip = false
screen Home() {
  column(width: .fill, height: .fill) {
    button("Toggle") { clip = !clip }
    scroll(across: true, width: .fill, height: 60) {
      box(width: 600, height: 40) { text("default") }
    }
    scroll(across: true, clip_cross: clip, width: .fill, height: 60) {
      box(width: 600, height: 40) { text("dynamic") }
    }
    scroll(clip_cross: false, width: .fill, height: 100) {
      box(width: 100, height: 400) { text("upright") }
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    let scrolls = |phone: &Phone| -> Vec<(bool, bool)> {
        phone
            .window
            .screen
            .nodes
            .values()
            .filter_map(|n| {
                n.scroll
                    .map(|(across, clip_cross, _, _)| (across, clip_cross))
            })
            .collect()
    };
    assert_eq!(
        scrolls(&phone),
        vec![(true, true), (true, false), (false, false)]
    );
    phone.press("Toggle", "");
    assert_eq!(
        scrolls(&phone),
        vec![(true, true), (true, true), (false, false)]
    );
}

#[test]
fn scroll_bars_sets_default_false_and_toggles_on_scroll_and_list() {
    let mut phone = Phone::new(
        r#"
state shown = false
screen Home() {
  column(width: .fill, height: .fill) {
    button("Toggle") { shown = !shown }
    scroll(height: 60, width: .fill) { box(height: 300) { text("plain") } }
    scroll(height: 60, width: .fill, bars: shown) { box(height: 300) { text("dynamic") } }
    scroll(height: 60, width: .fill, bars: true) { box(height: 300) { text("always") } }
    list([1, 2, 3], height: 60, width: .fill, bars: shown) { n => box(height: 40) { text("{n}") } }
    list([1, 2, 3], height: 60, width: .fill, bars: false) { n => box(height: 40) { text("off {n}") } }
  }
}
fn main() { open(Home()) }
"#,
    );
    let bars = |phone: &Phone| -> Vec<(bool, bool, bool)> {
        phone
            .window
            .screen
            .nodes
            .values()
            .filter_map(|n| {
                n.scroll
                    .map(|(across, clip_cross, bars, _)| (across, clip_cross, bars))
            })
            .collect()
    };
    assert_eq!(
        bars(&phone),
        vec![
            (false, true, false),
            (false, true, false),
            (false, true, true),
            (false, true, false),
            (false, true, false),
        ]
    );
    phone.press("Toggle", "");
    assert_eq!(
        bars(&phone),
        vec![
            (false, true, false),
            (false, true, true),
            (false, true, true),
            (false, true, true),
            (false, true, false),
        ]
    );
    phone.press("Toggle", "");
    assert_eq!(
        bars(&phone),
        vec![
            (false, true, false),
            (false, true, false),
            (false, true, true),
            (false, true, false),
            (false, true, false),
        ]
    );
}

#[test]
fn scroll_show_inset_applies_to_scroll_sideways_rtl_and_list() {
    // 1. Plain vertical scroll: Start, End, Center, clamped at 0 and max_scroll.
    let mut phone = Phone::new(
        r#"
screen Home() {
  let where = scrolled()
  column(width: .fill, height: .fill) {
    row(height: 50) {
      button("Start") { where.show("r10", at: .Start, inset: 40) }
      button("End") { where.show("r10", at: .End, inset: 40) }
      button("Zero") { where.show("r0", at: .Start, inset: 40) }
      button("Last") { where.show("r19", at: .End, inset: 40) }
    }
    scroll(width: .fill, height: 400, scroll: where) {
      column(width: .fill) {
        for i in 0..20 {
          box(width: .fill, height: 100, mark: "r{i}") { text("Row {i}") }
        }
      }
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    let scroll_y = |phone: &Phone| {
        phone
            .window
            .screen
            .nodes
            .values()
            .find(|n| n.scroll.is_some())
            .unwrap()
            .scrolled[1]
    };
    // unit = 2.0 -> each row is 200px, viewport 800px (wait: window is 400x800 at unit=1.0).
    // At unit = 1.0: each row = 100px, viewport = 400px, inside = 2000px, max_scroll = 1600px.
    // r10 starts at y = 1000, len = 100. inset = 40.
    // Start: 1000 - 40 = 960.
    phone.press("Start", "");
    assert_eq!(scroll_y(&phone), 960);
    // End: 1000 + 100 - (400 - 40) = 740.
    phone.press("End", "");
    assert_eq!(scroll_y(&phone), 740);
    // Clamped at 0.
    phone.press("Zero", "");
    assert_eq!(scroll_y(&phone), 0);
    // Clamped at max_scroll = 1600.
    phone.press("Last", "");
    assert_eq!(scroll_y(&phone), 1600);

    // 2. Sideways scroll in LTR and RTL.
    let side_src = r#"
screen Home() {
  let side = scrolled()
  on open { side.show("c5", at: .Start, inset: 30) }
  column(width: .fill, height: .fill) {
    scroll(across: true, width: 300, height: 80, scroll: side) {
      row {
        for i in 0..12 {
          box(width: 100, height: 60, mark: "c{i}") { text("C{i}") }
        }
      }
    }
  }
}
fn main() { open(Home()) }
"#;
    let open_rtl = |text: &str, rtl: bool| -> Phone {
        let app = app(text);
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]).unwrap_or_else(|e| panic!("{e:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let vm = Vm::empty(LIMITS);
        let mut live = Live::new(vm, built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        let mut ev = Window::event(false, false);
        if rtl {
            ev[39] = 1;
        }
        live.deliver(&mut said, &ev).unwrap();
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
        };
        phone.draw();
        phone
    };
    let ltr = open_rtl(side_src, false);
    let side_ltr = ltr
        .window
        .screen
        .nodes
        .values()
        .find(|n| matches!(n.scroll, Some((true, ..))))
        .unwrap();
    // c5 starts at 500, inset = 30 -> logical x = 470.
    assert_eq!(side_ltr.scrolled[0], 470);

    let rtl = open_rtl(side_src, true);
    let side_rtl = rtl
        .window
        .screen
        .nodes
        .values()
        .find(|n| matches!(n.scroll, Some((true, ..))))
        .unwrap();
    // inside = 1200, view = 300, furthest = 900. logical x = 470 -> physical x = 900 - 470 = 430.
    assert_eq!(side_rtl.scrolled[0], 430);

    // 3. List with unbuilt varying-height rows (first draw jump AND smooth refine).
    let mut list_phone = Phone::new(
        r#"
type Item { key id: text, h: int }
fn items() -> [Item] {
  var out: [Item] = []
  for i in 0..60 {
    let h = if i % 2 == 0 { 80 } else { 120 }
    out.push(Item { id: "i{i}", h })
  }
  return out
}
state rows = items()
screen Home() {
  let ls = scrolled()
  on open { ls.show("i20", at: .Start, inset: 50) }
  column(width: .fill, height: .fill) {
    button("Go40") { ls.show("i40", at: .Start, inset: 50) }
    list(rows, width: .fill, height: 500, scroll: ls) { item =>
      box(width: .fill, height: item.h) { text(item.id) }
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    let row_screen_y = |phone: &Phone, label: &str| -> i32 {
        let sc_id = phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, n)| n.scroll.map(|_| id))
            .unwrap();
        let sc = &phone.window.screen.nodes[&sc_id];
        let text_id = phone
            .window
            .screen
            .nodes
            .iter()
            .find_map(|(&id, n)| match &n.content {
                Some(drip_engine::layout::Content::Text(p))
                    if p.pieces
                        .iter()
                        .map(|it| it.text.as_str())
                        .collect::<String>()
                        == label =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("row {label} not built"));
        let mut y = 0;
        let mut cur = text_id;
        while cur != sc_id {
            let n = &phone.window.screen.nodes[&cur];
            y += n.place[1];
            cur = n.parent.unwrap();
        }
        y - sc.scrolled[1]
    };
    // First-draw jump: i20 lands 50px below the top of the list viewport!
    assert_eq!(row_screen_y(&list_phone, "i20"), 50);

    // Smooth glide to unbuilt row i40: simulate renderer stepping through scrolled events until refine settles.
    list_phone.press("Go40", "");
    for _ in 0..8 {
        let to = list_phone.window.screen.scroll_to.last().map(|it| it.1[1]);
        let Some(target_y) = to else { break };
        list_phone.scroll(target_y);
    }
    assert_eq!(row_screen_y(&list_phone, "i40"), 50);
}
