//! Screens from the source to the renderer for tests. `docs/views.md` says what happens on the way.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use live::{MadeUp, Outcome};

#[path = "../../drip/src/live.rs"]
mod live;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

const TEXT: &str = include_str!("screens.drip");

fn app(text: &str) -> App {
    let checked = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    let shown: String = checked
        .errors
        .iter()
        .map(|it| it.show_in(&[("main", text)]))
        .collect();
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
            Outcome::TooLong => "too long".into(),
            Outcome::Needs(effect) => format!("needs {effect}"),
        };
        let want = match name.as_str() {
            "what is not there can not be pressed" => {
                "Nothing on the screen that can be pressed shows this text"
            }
            "a bug while drawing fails the test" => "Range",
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
        let app = app(text);
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let vm = Vm::empty(LIMITS);
        let mut live = Live::new(vm, built.module.clone(), None, &mut said);
        live.deliver(&mut said, &Window::begins()).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let window = Window::default();
        let mut phone = Phone { live, window, said };
        phone.draw();
        phone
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

    fn scroll(&mut self, to: i32) -> usize {
        let mut nodes = self.window.screen.nodes.iter();
        let (id, _) = nodes.find(|it| it.1.scroll.is_some()).unwrap();
        let mut bytes = vec![4];
        bytes.extend(id.to_le_bytes());
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(to.to_le_bytes());
        self.live.deliver(&mut self.said, &bytes).unwrap();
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
    // A few rows further are there already.
    assert_eq!(phone.scroll(10_010), 0);
    phone.scroll(0);
    assert!(phone.has("About Course 5"));
}
