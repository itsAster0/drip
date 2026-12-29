//! What is reached is the same for every part of the compiler, also when something can't run yet.

use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, build, build_to_run, check};

fn app(text: &str) -> App {
    let checked = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    let shown = checked.errors.iter().map(|it| it.show("main", text));
    let shown: String = shown.collect();
    checked.app.unwrap_or_else(|| panic!("{shown}"))
}

/// The tests of this app in order, each with the code of the first reason why it can't run.
fn tests(text: &str) -> Vec<Option<String>> {
    let app = app(text);
    let tests = app.decls.iter().enumerate();
    let tests = tests.filter(|(_, decl)| matches!(decl.kind, DeclKind::Test(_)));
    let wanted: Vec<usize> = tests.map(|(id, _)| id).collect();
    for build in [build, build_to_run] {
        let built = build(&app, &wanted).unwrap_or_else(|all| panic!("{all:?}"));
        let why =
            |run: &drip_compiler::Run| run.func.as_ref().err().map(|all| all[0].code.to_string());
        let all: Vec<_> = built.runs.iter().map(why).collect();
        assert!(all.iter().any(Option::is_none), "{all:?}");
    }
    let built = build_to_run(&app, &wanted).unwrap();
    let why = |run: &drip_compiler::Run| run.func.as_ref().err().map(|all| all[0].code.to_string());
    built.runs.iter().map(why).collect()
}

/// A screen that can't run yet, and what the test before the good one uses first.
const BAD: &str = r#"
behavior Pull() {
  let drag = drag(.Upright)
  look { move_down: if drag.y > 0 { drag.y } else { 0 } }
}
view Pulled() {
  column {
    Pull()
    text("pulled")
  }
}
"#;

#[test]
fn a_source_that_a_bad_test_uses_first_still_runs_in_a_good_one() {
    let all = tests(&format!(
        r#"{BAD}
state heard = 0
type Row {{ key id: int }}
fn load() -> [Row]! {{ [Row {{ id: 1 }}, Row {{ id: 2 }}] }}
source rows: [Row] = load()
on rows.changed {{ heard += 1 }}
screen Bad() {{ text("{{rows.value.len}}")  Pulled() }}
screen Good() {{ text("{{rows.value.len}}") }}
test "bad" {{ open(Bad()) }}
test "good" {{ open(Good())  check(shows("2")) }}
"#
    ));
    assert_eq!(all, [Some("E100".into()), None]);
}

#[test]
fn a_saved_value_that_a_bad_test_uses_first_still_runs_in_a_good_one() {
    let all = tests(&format!(
        r#"{BAD}
type Row {{ id: int, name: text = words() }}
fn words() -> text {{ "none" }}
saved row = Row {{ id: 1 }}
screen Bad() {{ text(row.name)  Pulled() }}
screen Good() {{ text(row.name) }}
test "bad" {{ open(Bad()) }}
test "good" {{ open(Good())  check(shows("none")) }}
"#
    ));
    assert_eq!(all, [Some("E100".into()), None]);
}
