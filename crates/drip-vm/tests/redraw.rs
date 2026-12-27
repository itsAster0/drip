//! A tap on one row of a list with 1,000: once it's warm, it makes no call to the system's allocator until the bytes for the renderer
//! are ready. Only a cleanup may still do that now and then.
//! `cargo test --release -p drip-vm --test redraw -- --nocapture` also shows how long a tap takes.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

struct Counted;

thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    CALLS.set(CALLS.get() + 1);
}

// SAFETY: passes everything on to the system's allocator.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the rules of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller keeps the rules of `dealloc`.
        unsafe { System.dealloc(block, layout) }
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the rules of `realloc`.
        unsafe { System.realloc(block, layout, size) }
    }
}

#[global_allocator]
static GLOBAL: Counted = Counted;

const COURSES: &str = r#"
type Course { name: text, held: int, pinned: bool = false }
fn made() -> [Course] {
  var all: [Course] = []
  for n in 0..1000 { all.push(Course { name: "Course {n}", held: n }) }
  return all
}
state courses = made()
view CourseRow(course: Course) {
  card {
    text(course.name, .title)
    row(gap: 8) {
      text("{course.held} classes")
      button(if course.pinned { "Unpin" } else { "Pin" }) { course.pinned = !course.pinned }
    }
  }
}
screen Courses() {
  text("{courses.len} courses")
  list(courses) { course => CourseRow(course) }
}
fn main() { go(Courses()) }
"#;

/// Counts only how often something ended, because a list of all that was said would grow.
struct Quiet;

impl Outside for Quiet {
    fn say(&mut self, _: Out) {}
}

fn limits() -> Limits {
    Limits {
        steps: 10_000_000,
        depth: 1000,
        copies: 10_000_000,
        bytes: 1 << 26,
        event: 1 << 20,
    }
}

#[test]
fn a_warm_redraw_of_one_row_asks_the_system_for_nothing() {
    let checked = check(&[Source {
        name: "main",
        text: COURSES,
        plugin: false,
    }]);
    let app = checked.app.expect("no mistakes");
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let built = build(&app, &[main.unwrap()]).unwrap_or_else(|errors| panic!("{errors:?}"));
    let mut live = Live::new(Vm::empty(limits()), built.module, None, &mut Quiet);
    live.deliver(&mut Quiet, &Window::begins()).unwrap();
    let start = live.vm.name(&built.runs[0].start);
    live.event(&mut Quiet, APP, start, vec![]);
    let bytes = live.present(&mut Quiet, &mut Letters).unwrap();
    let mut window = Window::default();
    window.apply(&bytes).unwrap();
    let tap = window.press("Pin", "Course 3", |node| live.views.parent(node));
    let tap = tap.expect("a button in that row");

    // How many of the taps asked for memory, and how long each took, the quickest first.
    let mut taps = |n: usize| {
        let (mut asked, drawn) = (0, live.views.drawn);
        let mut times = Vec::with_capacity(n);
        for _ in 0..n {
            let (calls, start) = (CALLS.get(), Instant::now());
            live.deliver(&mut Quiet, &tap).unwrap();
            let bytes = live.present(&mut Quiet, &mut Letters).unwrap();
            assert!(bytes.len() > 1);
            live.reuse(bytes);
            times.push(start.elapsed());
            asked += usize::from(CALLS.get() > calls);
        }
        assert_eq!(live.views.drawn - drawn, n, "only that row is drawn");
        times.sort();
        (asked, times)
    };
    let (cold, _) = taps(1_000);
    let (warm, times) = taps(20_000);
    println!("taps that asked for memory: {cold} of the first 1000, {warm} of the next 20000");
    println!(
        "a tap: {:?}, 1 of 100 over {:?}, longest {:?}",
        times[10_000], times[19_800], times[19_999]
    );
    assert!(cold > 0, "nothing was counted");
    // A cleanup asks when a table has more in it than ever before, or when it stops at a place in the code for the first time.
    assert!(warm <= 20, "{warm} of 20000 taps asked for memory");
}

const PAGES: &str = r#"
type Course { name: text, held: int }
state courses = [Course { name: "Math", held: 12 }, Course { name: "Art", held: 8 }]
screen Detail(course: Course) {
  card {
    text(course.name, .title)
    text("{course.held} classes")
    button("Back") { back() }
  }
}
screen Courses() {
  for course in courses {
    card {
      text(course.name, .title)
      button("Open") { go(Detail(course)) }
    }
  }
}
fn main() { open(Courses()) }
"#;

#[test]
fn opening_a_page_that_uses_no_over() {
    let checked = check(&[Source {
        name: "main",
        text: PAGES,
        plugin: false,
    }]);
    let app = checked.app.expect("no mistakes");
    let main = app.decls.iter().position(|decl| decl.name == "main");
    let built = build(&app, &[main.unwrap()]).unwrap_or_else(|errors| panic!("{errors:?}"));
    let mut live = Live::new(Vm::empty(limits()), built.module, None, &mut Quiet);
    live.deliver(&mut Quiet, &Window::begins()).unwrap();
    let start = live.vm.name(&built.runs[0].start);
    live.event(&mut Quiet, APP, start, vec![]);
    let bytes = live.present(&mut Quiet, &mut Letters).unwrap();
    let mut window = Window::default();
    window.apply(&bytes).unwrap();

    let mut measure = |n: usize| {
        let mut times = Vec::with_capacity(n);
        for _ in 0..n {
            let open_tap = window
                .press("Open", "Math", |node| live.views.parent(node))
                .expect("Open button");
            let start = Instant::now();
            live.deliver(&mut Quiet, &open_tap).unwrap();
            let bytes = live.present(&mut Quiet, &mut Letters).unwrap();
            times.push(start.elapsed());
            assert!(bytes.len() > 1);
            window.apply(&bytes).unwrap();
            live.reuse(bytes);
            // Back to Courses so the next iteration opens Detail anew.
            live.deliver(&mut Quiet, &[8]).unwrap();
            let bytes = live.present(&mut Quiet, &mut Letters).unwrap();
            window.apply(&bytes).unwrap();
            live.reuse(bytes);
        }
        times.sort();
        times
    };
    let _ = measure(500);
    let times = measure(5_000);
    println!(
        "open a page: {:?}, 1 of 100 over {:?}, longest {:?}",
        times[2_500], times[4_950], times[4_999]
    );
}
