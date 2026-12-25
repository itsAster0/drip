//! Functions that are values, from the source to the screen.

mod phone;

use drip_code::border::{APP, Interpreter};
use drip_code::{Bug, Module};
use drip_engine::live::{Live, Out};
use drip_engine::window::{Letters, Window};
use drip_vm::Vm;
use phone::{App, BEGIN, LIMITS, Said, module};
use std::fmt::Write;

struct Phone {
    app: App,
    window: Window,
}

impl Phone {
    fn start(text: &str, screen: &str) -> Phone {
        let mut app = App::new(text, None, BEGIN);
        app.does(|live, out| live.deliver(out, &Window::begins()).unwrap());
        app.call(screen);
        let window = Window::default();
        let mut phone = Phone { app, window };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let mut block = vec![];
        self.app
            .does(|live, out| block = live.present(out, &mut Letters).unwrap());
        self.window.apply(&block).unwrap();
        while self.app.live.clean(1000) {}
    }

    fn press(&mut self, what: &str) {
        let live = &self.app.live;
        let event = self.window.press(what, "", |node| live.views.parent(node));
        let event = event.unwrap_or_else(|| panic!("no {what}: {:?}", self.texts()));
        self.app
            .does(|live, out| live.deliver(out, &event).unwrap());
        self.draw();
    }

    fn texts(&self) -> Vec<String> {
        self.window.texts().into_iter().map(|it| it.1).collect()
    }
}

/// Home is drawn again for each number, and gives `Row` a function that it made anew. Only what that took along can say that it's another one.
#[test]
fn a_view_that_gets_the_same_function_isnt_drawn_again() {
    let app = |given: &str| {
        format!(
            "state total = 0
state picked = 0
fn pick(n: int) {{ picked = n }}
fn drop_all() {{ picked = 0 }}
view Row(n: int, go: () -> nil) {{ button(\"Row {{n}}\") {{ go() }} }}
screen Home() {{
  column {{
    text(\"{{total}} and {{picked}}\")
    button(\"Add\") {{ total += 1 }}
    for n in 1..6 {{ {given} }}
  }}
}}
fn home() {{ open(Home()) }}
"
        )
    };
    let draws = |given: &str| {
        let mut phone = Phone::start(&app(given), "home");
        let before = phone.app.live.views.drawn;
        for n in 1..=4 {
            phone.press("Add");
            assert_eq!(phone.texts()[0], format!("{n} and 0"));
        }
        let drawn = phone.app.live.views.drawn - before;
        // The one from before still does what it says.
        phone.press("Row 3");
        (drawn, phone.texts()[0].clone())
    };
    // Only Home, once for each tap.
    let three = |drawn| (drawn, "4 and 3".to_string());
    assert_eq!(draws("Row(n, () => pick(n))"), three(4));
    assert_eq!(draws("Row(n, drop_all)"), (4, "4 and 0".into()));
    assert_eq!(
        draws("Row(n, if n == 3 { () => pick(n) } else { drop_all })"),
        three(4)
    );
    // Four times Home and all of its five rows, because `total` is in the function.
    let total = "{ let old = total  Row(n, () => pick(n + old - old)) }";
    assert_eq!(draws(&format!("if true {total}")), three(24));
    // Another function for one row each time
    let other = "Row(n, if n == total { drop_all } else { () => pick(n) })";
    assert_eq!(draws(other).0, 4 + 1 + 2 + 2 + 2);
}

/// Each has a state and a button of its own. One such app had more functions of one type than a function had registers.
#[test]
fn an_app_with_2000_views_that_can_be_tapped() {
    let mut text = String::new();
    for n in 0..2000 {
        let view = format!(
            "view V{n}() {{\n  state taps = 0\n  button(\"V{n} has {{taps}}\") {{ taps += 1 }}\n}}\n"
        );
        text += &view;
    }
    for part in 0..40 {
        writeln!(text, "screen S{part}() {{\n  column {{").unwrap();
        for n in part * 50..part * 50 + 50 {
            writeln!(text, "    V{n}()").unwrap();
        }
        writeln!(text, "  }}\n}}\nfn s{part}() {{ open(S{part}()) }}").unwrap();
    }
    let mut phone = Phone::start(&text, "s0");
    for part in [0, 17, 39] {
        phone.app.call(&format!("s{part}"));
        phone.draw();
        assert_eq!(phone.texts().len(), 50);
        for n in [part * 50, part * 50 + 31] {
            phone.press(&format!("V{n} has 0"));
            phone.press(&format!("V{n} has 1"));
            assert!(phone.texts().contains(&format!("V{n} has 2")));
        }
        let old = phone.texts();
        assert_eq!(old.iter().filter(|it| it.ends_with("has 0")).count(), 48);
    }
}

const FIRST: &str = "state last = 0
fn next() -> int {
  last += 1
  return last
}
fn one() -> int { 1 }
fn sum(f: () -> int, times: int) -> int { if times == 0 { 0 } else { f() + sum(f, times - 1) } }
state n = sum(one, 2)
screen Home() {
  column {
    text(\"{n} and {last}\")
    button(\"Next\") { n = sum(next, 2) }
  }
}
fn home() { open(Home()) }
";

/// The check of the source never lets a first value change something. In a damaged module it can try, and then it's a bug like any other: it's
/// told, the state is zero, and the app goes on.
#[test]
fn a_damaged_first_value_is_a_bug_and_no_end() {
    let mut phone = Phone::start(FIRST, "home");
    assert_eq!(phone.texts()[0], "2 and 0");
    phone.press("Next");
    assert_eq!(phone.texts()[0], "3 and 2");

    let (module, starts) = module(FIRST);
    let mut damaged = Module::clone(&module);
    let does = |func: u32| module.funcs[func as usize].does();
    let mut changed = 0;
    let ints = damaged
        .values
        .iter_mut()
        .filter(|of| !of.results.is_empty());
    for of in ints {
        let Some(loud) = of.cases.iter().copied().find(|it| does(it.func)) else {
            continue;
        };
        for case in of.cases.iter_mut().filter(|it| !does(it.func)) {
            *case = loud;
            changed += 1;
        }
    }
    assert_eq!(changed, 1);
    let damaged = drip_code::check(damaged).expect("only the source would tell");
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(LIMITS), damaged, None, &mut said);
    let bad = said.0.iter().filter(|out| **out == Out::BadFirst);
    assert_eq!(bad.count(), 1);
    let (_, failure) = live.vm.failure().expect("it's told");
    assert_eq!(failure.bug, Bug::NoRecord);

    let mut window = Window::default();
    let start = live.vm.name(&starts["home"]);
    live.deliver(&mut said, &Window::begins()).unwrap();
    live.event(&mut said, APP, start, vec![]);
    let mut draws = |live: &mut Live<Vm>| {
        let block = live.present(&mut Said::default(), &mut Letters).unwrap();
        window.apply(&block).unwrap();
        let next = window.press("Next", "", |node| live.views.parent(node));
        (window.texts()[0].1.clone(), next.expect("a button"))
    };
    let (text, next) = draws(&mut live);
    assert_eq!(text, "0 and 0");
    live.deliver(&mut said, &next).unwrap();
    assert_eq!(draws(&mut live).0, "3 and 2");
}
