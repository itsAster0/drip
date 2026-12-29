//! Apps that go too far. Whatever they do, the engine goes on: a part that can't be is left out, and never more than that.

mod on_phone;

use drip_code::border::{Interpreter, Value};
use drip_code::{Ins, Op, check};
use drip_engine::window::Letters;
use on_phone::{Phone, window};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn phone(text: &str) -> Phone {
    Phone::new(text, &[], &window(400, false))
}

/// What scrolls, turns pages or is a text of many pieces takes no taps and drags itself. What is inside still does.
#[test]
fn a_behaviour_in_a_part_that_hears_nothing() {
    let around = [
        "scroll { WHAT  button(\"in\") { taps += 1 } }",
        "scroll(across: true) { WHAT  button(\"in\") { taps += 1 } }",
        "column { paragraph { WHAT  text(\"some\")  link(\"words\") { } }  button(\"in\") { taps += 1 } }",
        "pager([1, 2]) { page => WHAT  button(\"in\") { taps += 1 } }",
        "column { list([1, 2]) { row => WHAT  text(\"{row}\") }  button(\"in\") { taps += 1 } }",
    ];
    let inside = [
        "tap { }",
        "tap { }  tap { }",
        "tap_at { spot => }",
        "Held()",
        "action(\"more\") { }",
        "says(.Button, \"x\")",
        "tap { }  Held()  action(\"more\") { }",
        "Pressed()",
    ];
    let mut refused = 0;
    for part in around {
        for what in inside {
            let screen = part.replace("WHAT", what);
            let app = format!(
                "state taps = 0
behavior Held() {{
  let drag = drag(.Down)
  look {{ move_y: drag.y }}
  action(\"less\") {{ }}
}}
view Pressed() {{ tap {{ }} }}
screen Home() {{
  column {{
    text(\"tapped {{taps}}\")
    {screen}
  }}
}}
fn main() {{ go(Home()) }}
"
            );
            // The build knows most of it.
            let built = match on_phone::built(&app, &[]) {
                Ok(app) => app,
                Err(why) => {
                    let known = [
                        "doesn't go into a `paragraph`",
                        "does nothing in a `scroll`",
                    ];
                    assert!(known.iter().any(|it| why.contains(it)), "{why}");
                    refused += 1;
                    continue;
                }
            };
            let mut phone = Phone::from_app(built, &window(400, false));
            phone.press("in");
            assert!(phone.window.shows("tapped 1"), "{screen}");
            assert!(phone.bugs().is_empty(), "{screen}");
        }
    }
    assert!(
        refused < around.len() * inside.len() / 2,
        "{refused} don't build"
    );
}

/// A dialog whose parts are as deep as they can be, and one more.
#[test]
fn a_dialog_that_is_too_deep() {
    for more in 0..3 {
        for deep in 60..70 {
            let boxes = "box { ".repeat(more) + "text(\"deep\")" + &" }".repeat(more);
            let app = format!(
                "state open = false
view Deep(n: int) {{
  if n == 0 {{ {boxes} }} else {{ box {{ box {{ box {{ Deep(n - 1) }} }} }} }}
}}
fn shut() {{ open = false }}
screen Home() {{
  text(\"home\")
  button(\"open\") {{ open = !open }}
  dialog(open, shut) {{ Deep({deep}) }}
}}
fn main() {{ go(Home()) }}
"
            );
            let mut phone = phone(&app);
            phone.press("open");
            // A dialog that attached blocks taps behind it, so back closes it; one too deep to attach leaves "open" reachable.
            if phone
                .window
                .press("open", "", |node| phone.live.views.parent(node))
                .is_some()
            {
                phone.press("open");
            } else {
                phone.live.deliver(&mut phone.said, &[8]).unwrap();
                phone.draw();
            }
            assert!(phone.window.shows("home"));
        }
    }
}

/// So many parts that no phone has room for them: in one view, and in many small ones.
#[test]
fn more_parts_than_there_is_room_for() {
    let app = "state count = 1
view Many(n: int) {
  for i in 0..n { text(\"\") }
}
screen Home() {
  text(\"home {count}\")
  button(\"one\") { count = 1100000 }
  button(\"less\") { count = 3 }
  column { if count > 0 { Many(count) } }
}
fn main() { go(Home()) }
";
    let mut phone = phone(app);
    phone.press("one");
    assert!(phone.window.shows("home 1100000"));
    phone.press("less");
    assert!(phone.window.shows("home 3"));
    let app = app.replace("Many(count)", "for i in 0..div(count, 100) { Many(100) }");
    let mut phone = self::phone(&app);
    phone.press("one");
    assert!(phone.window.shows("home 1100000"));
    phone.press("less");
    assert!(phone.window.shows("home 3"));
}

/// The last ones aren't drawn, and are when there is room again.
#[test]
fn more_views_than_there_is_room_for() {
    let mut phone = phone(
        "state count = 2
view One(n: int) { text(\"view {n}\") }
screen Home() {
  button(\"many\") { count = 20100 }
  button(\"few\") { count = 3 }
  for i in 0..count { One(i) }
}
fn main() { go(Home()) }
",
    );
    phone.press("many");
    assert!(phone.window.shows("view 19000") && !phone.window.shows("view 20099"));
    phone.press("few");
    assert!(phone.window.shows("view 2") && !phone.window.shows("view 3"));
}

/// Lists that come and go leave nothing behind, also with others in their rows.
#[test]
fn lists_come_and_go() {
    let mut phone = phone(
        "state on = 0
state turns = 0
screen Home() {
  button(\"turn\") { turns += 1 }
  text(\"turn {turns}\")
  list([1, 2]) { row =>
    text(\"outer {row} {turns}\")
    list([row * 10, row * 10 + turns % 2 + 1], height: 100) { it => text(\"inner {it}\") }
  }
  for i in 0..turns % 5 { list([i], height: 20) { it => text(\"other {it}\") } }
}
fn main() { go(Home()) }
",
    );
    for turn in 1..400 {
        phone.press("turn");
        let (inner, other) = (turn % 2 + 1, turn % 5);
        for want in ["outer 2", "inner 10", "inner 20"] {
            assert!(phone.window.shows(want), "{want} after {turn}");
        }
        assert!(
            phone.window.shows(&format!("inner {}", 20 + inner)),
            "{turn}"
        );
        assert_eq!(phone.window.shows("other 0"), other > 0, "{turn}");
    }
    let places = phone.live.views.lists();
    assert!(places < 50, "{places} places for a few lists");
}

/// Every kind of part, some that come and go, and lists in lists.
const ALL: &str = r#"
state turn = 0
state words = ""
fn shut() { turn += 1 }
behavior Held() {
  let drag = drag(.Down, rest: [0, 100])
  look { move_y: drag.y }
  action("less") { turn += 1 }
}
look card.high { fill: #2B6CFF  corners: 4  pad: 8  enter: .fade  exit: .slide }
view Row(n: int) {
  row(gap: 8) {
    text("row {n}")
    if turn % 2 == 0 { button("take {n}") { turn += 1 } }
  }
}
view Inside(n: int) { if n == 0 { text("deep") } else { box { Inside(n - 1) } } }
screen Home() {
  let where = scrolled()
  button("turn") { turn += 1 }
  column(gap: 4, height: 300) {
    scroll(scroll: where) {
      column {
        for n in 0..turn % 4 + 1 { Row(n) }
        paragraph { text("some ")  link("words") { turn += 1 } }
        card(.high) { Held()  text("held")  says(.Button, "a card") }
        box { tap { turn += 1 }  tap_at { spot => turn += 1 }  text("a tap") }
        stack { space()  text("on top")  icon("bell") }
        input(value: words, hint: "words") { new => words = new }
        toggle(turn % 2 == 0, "often") { on => turn += 1 }
        slider(0.5, about: "how much") { new => turn += 1 }
        pager([1, 2, 3], at: turn % 3) { page => text("page {page}") }
        grid(columns: 2) { text("a")  text("b")  text("c") }
        zoom { text("near") }
        tooltip("more") { text("tip") }
        Inside(turn % 7 * 10)
      }
    }
  }
  list([1, 2, 3, 4, 5], stays: n => n % 2 == 0, height: 200) { n =>
    text("item {n} {turn}")
    list([n, n * 10 + turn % 2], height: 40) { it => text("{it}") }
  }
  dialog(turn % 3 == 1, shut) { text("asked")  button("yes") { turn += 1 } }
  popover(turn % 5 == 4, shut) { text("over") }
  sheet(turn % 7 == 6, shut) { Inside(40) }
}
fn main() { go(Home()) }
"#;

/// What a bad module tells can't break the engine: here some parts say that they are others, so all that comes with them is wrong.
#[test]
fn a_module_that_tells_the_wrong_things() {
    let mut names = vec![];
    phone_with(ALL, |names_of| names = names_of.to_vec());
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut wrong = vec![];
    for from in 0..names.len() {
        for to in 0..names.len() {
            if from == to {
                continue;
            }
            let tried = catch_unwind(AssertUnwindSafe(|| {
                let mut phone = phone_with(ALL, |names| names.swap(from, to));
                for _ in 0..3 {
                    go_on(&mut phone);
                }
            }));
            if let Err(why) = tried {
                let why = why.downcast_ref::<String>().cloned();
                wrong.push(format!("{} as {}: {why:?}", names[from], names[to]));
            }
        }
    }
    std::panic::set_hook(quiet);
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// Something that lies over the screen and is as deep as a part can be before it gets there.
#[test]
fn a_module_with_something_deep_over_the_screen() {
    for more in 0..3 {
        for deep in 60..70 {
            let boxes = "box { ".repeat(more) + "text(\"deep\")" + &" }".repeat(more);
            let app = format!(
                "view Deep(n: int) {{
  if n == 0 {{ {boxes} }} else {{ box {{ box {{ box {{ Deep(n - 1) }} }} }} }}
}}
screen Home() {{
  text(\"home\")
  column {{ Deep({deep}) }}
}}
fn main() {{ go(Home()) }}
"
            );
            let phone = phone_with(&app, |names| {
                let column = names.iter_mut().find(|it| *it == "draw.column");
                *column.unwrap() = "draw.above".into();
            });
            assert!(phone.window.shows("home"));
        }
    }
}

/// The rows that stay at the top come in order. Here they don't, some come twice and some aren't there.
#[test]
fn a_module_with_rows_that_stay_in_no_order() {
    let app = "let days = [1, 2, 3, 4, 5, 6, 7, 8]
screen Home() {
  list(days, stays: n => n % 3 == 0) { n => box(height: 150) { text(\"row {n}\") } }
}
fn main() { go(Home()) }
";
    for rows in [
        &[6.0, 1.0][..],
        &[7.0, 7.0, 0.0],
        &[90.0, 3.5, -1.0, f64::NAN],
    ] {
        let mut phone = Phone::with(app, &[], &window(400, false), |module| {
            let mut other = drip_code::Module::clone(&module);
            stay(&mut other, rows);
            check(other).expect("only one loop is different")
        });
        for to in [0, 100, 400, 900, 300, 0] {
            phone.scroll(to);
        }
        assert!(phone.window.shows("row 1"));
    }
}

/// Puts these rows in the place of the loop that finds the ones that stay. It is the only one that makes numbers for a list.
fn stay(module: &mut drip_code::Module, rows: &[f64]) {
    let first = module.nums.len();
    module.nums.extend(rows);
    let (func, push) = module
        .funcs
        .iter_mut()
        .find_map(|func| {
            let is =
                |it: &[Ins]| it[0].op == Op::ToNum && it[1].op == Op::Push && it[1].b == it[0].a;
            let at = func.code.windows(2).position(is)?;
            Some((func, at + 1))
        })
        .expect("the loop");
    let Ins {
        a: list, b: num, ..
    } = func.code[push];
    let new = |it: &Ins| it.op == Op::NewL && it.a == list;
    let from = func.code.iter().position(new).expect("the list") + 1;
    let to = push
        + func.code[push..]
            .iter()
            .position(|it| it.op == Op::Each)
            .expect("its end");
    let ins = |op, a, b, k| Ins { op, a, b, c: 0, k };
    let mut each = (first..first + rows.len())
        .flat_map(|k| [ins(Op::Num, num, 0, k as i32), ins(Op::Push, list, num, 0)]);
    for place in &mut func.code[from..=to] {
        *place = each.next().unwrap_or(ins(Op::Num, num, 0, first as i32));
    }
    assert!(each.next().is_none(), "the loop is too short for them");
}

/// The app with other names for what its views tell.
fn phone_with(text: &str, change: impl FnOnce(&mut Vec<String>)) -> Phone {
    Phone::with(text, &[], &window(400, false), |module| {
        let mut other = drip_code::Module::clone(&module);
        let is = |name: &str| name.starts_with("draw.");
        let at: Vec<usize> = (0..other.effects.len())
            .filter(|&at| is(&other.effects[at].name))
            .collect();
        let mut names = at
            .iter()
            .map(|&at| other.effects[at].name.clone())
            .collect();
        change(&mut names);
        for (at, name) in at.into_iter().zip(names) {
            other.effects[at].name = name;
        }
        check(other).expect("only names are different")
    })
}

/// All that can be tapped is, and what was changed is drawn.
fn go_on(phone: &mut Phone) {
    let start = phone.live.vm.name("shut");
    phone.live.event(
        &mut phone.said,
        drip_code::border::APP,
        start,
        Vec::<Value>::new(),
    );
    let bytes = phone.live.present(&mut phone.said, &mut Letters).unwrap();
    phone.window.apply(&bytes).unwrap();
}
