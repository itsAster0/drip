//! Apps that go too far. Whatever they do, the engine goes on: a part that can't be is left out, and never more than that.

mod on_phone;

use drip_code::check;
use on_phone::{Phone, window};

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
  let drag = drag(.Upright)
  look {{ move_down: drag.y }}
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
            if let Err(why) = on_phone::checked(&app, &[]) {
                let known = [
                    "doesn't go into a `paragraph`",
                    "does nothing in a `scroll`",
                ];
                assert!(known.iter().any(|it| why.contains(it)), "{why}");
                refused += 1;
                continue;
            }
            let mut phone = phone(&app);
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
            phone.press("open");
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
