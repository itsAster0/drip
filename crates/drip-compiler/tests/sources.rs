//! Sources: what they do in a test without a screen, and how they get old while one shows them.

use drip_compiler::typed::DeclKind;
use drip_compiler::{Looked, Source, Why, build_to_run, check};
use drip_vm::Limits;
use live::Outcome;

#[path = "../../drip/src/live.rs"]
mod live;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[test]
fn everything_passes() {
    let text = include_str!("sources.drip");
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let own = |it: &&drip_compiler::Error| it.file < files.len();
    assert!(
        checked.errors.iter().all(|it| own(&it)),
        "{:?}",
        checked.errors
    );
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
    let tests: Vec<usize> = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Test(_)))
        .collect();
    assert!(tests.len() > 15);
    let mut built = build_to_run(&app, &tests).unwrap_or_else(|errors| panic!("{errors:?}"));
    let mut wrong = vec![];
    for (at, id) in tests.into_iter().enumerate() {
        let name = &app.decls[id].name;
        if let Err(errors) = &built.runs[at].func {
            wrong.push(format!("{name}: {errors:?}"));
            continue;
        }
        let start = built.runs[at].start.clone();
        match live::run(
            built.module.clone(),
            &start,
            LIMITS,
            &mut live::MadeUp { left: 100_000 },
        ) {
            Outcome::Gave(results) => {
                if let Some((place, why)) = built.failed(id, &results) {
                    let line = text[..place.span.start].lines().count();
                    let why = match why {
                        Why::Error(error) => error,
                        Why::Check(halves) => match &halves[0].looked {
                            Looked::Sides(left, right) => format!("{left}, not {right}"),
                            _ => "false".into(),
                        },
                    };
                    wrong.push(format!("{name}: line {line}: {why}"));
                }
            }
            Outcome::Bug(failure) => wrong.push(format!("{name}: {:?}", failure.bug)),
            Outcome::Needs(effect) => wrong.push(format!("{name}: needs {effect}")),
            _ => wrong.push(format!("{name}: stopped")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `answer(of, ..)` would be for all inputs at once. It's refused, and says what to write.
#[test]
fn one_answer_for_all_inputs_says_so() {
    let text = "source of(n: int): [int] = load(n)\nfn load(n: int) -> [int]! {\n  wait(1s)\n  return [n]\n}\ntest \"all\" { answer(of, []) }";
    let app = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    let app = app.app.unwrap_or_else(|| panic!("{:?}", app.errors));
    let test = (app.decls.iter())
        .position(|it| matches!(it.kind, DeclKind::Test(_)))
        .unwrap();
    let built = build_to_run(&app, &[test]).unwrap_or_else(|errors| panic!("{errors:?}"));
    let Err(errors) = &built.runs[0].func else {
        panic!("it ran");
    };
    let shown = errors[0].show_in(&[("main", text)]);
    assert!(shown.contains("One answer for all inputs"), "{shown}");
    assert!(shown.contains("answer(seats(1), ..)"), "{shown}");
}

/// Runs the first test of a script.
fn runs(text: &str) {
    let checked = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let app = checked.app.unwrap();
    let test = (app.decls.iter())
        .position(|it| matches!(it.kind, DeclKind::Test(_)))
        .unwrap();
    let mut built = build_to_run(&app, &[test]).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(built.runs[0].func.is_ok(), "{:?}", built.runs[0].func);
    let start = built.runs[0].start.clone();
    match live::run(
        built.module.clone(),
        &start,
        LIMITS,
        &mut live::MadeUp { left: 100_000 },
    ) {
        Outcome::Gave(results) => {
            if let Some((place, _)) = built.failed(test, &results) {
                panic!("test failed at {:?}", place.span);
            }
        }
        Outcome::Bug(failure) => panic!("bug: {:?}", failure.bug),
        Outcome::Needs(effect) => panic!("needs {effect}"),
        _ => panic!("stopped"),
    }
}

#[test]
fn let_binds_a_source_in_a_screen_page_and_button() {
    let text = r#"
state fetches = 0
source classes(id: text): [text] = load(id)
fn load(id: text) -> [text]! {
  fetches += 1
  return ["{id}:{fetches}"]
}

screen Week(id: text) {
  let week = classes(id)
  let again = week
  page(week) { items =>
    text(items.join(","))
    button("Refresh") { again.refresh() }
  }
}

test "screen binds source with let" {
  open(Week("tue"))
  wait(1ms)
  check(shows("tue:1"))
  press("Refresh")
  wait(1ms)
  check(shows("tue:2"))
}
"#;
    runs(text);
}

#[test]
fn a_list_of_a_source_with_a_name_of_its_own_can_be_worked_out() {
    let text = r#"
type Day { key id: int, parts: [int] }
state days = [Day { id: 1, parts: [1, 2] }]
state many = 1
source all: [Day] = fetch()
source some(n: int): [Day] = few(n)
fn fetch() -> [Day]! { return days }
fn few(n: int) -> [Day]! { return days.filter(it => it.id <= n) }

view Said(n: int, error: Error?) { text("Said {n} {error == nil}") }

scope Trip(id: int) {
  source own: [Day] = few(id)
}

screen One(trip: Trip) {
  let a = all
  let b = a
  let c = some(many)
  let d = trip.own
  Said(a.value.sum(it => it.parts.len), a.error)
  text("b {b.value.sum(it => it.parts.len)}")
  text("c {c.value.sum(it => it.parts.len + a.value.len)}")
  text("d {d.value.sum(it => it.parts.len)}")
  for day in a.value.filter(it => it.id < 9) { text("day {day.id} of {a.value.count(it => it.id > 0)}") }
  button("Add") {
    days.push(Day { id: 2, parts: [3] })
    a.refresh()
    c.refresh()
    many = 2
  }
}

test "each name follows its source" {
  open(One(Trip.open(1)))
  wait(1ms)
  check(shows("Said 2 true") && shows("b 2") && shows("c 3") && shows("d 2") && shows("day 1 of 1"))
  press("Add")
  wait(1ms)
  check(shows("Said 3 true") && shows("b 3") && shows("c 7") && shows("d 2") && shows("day 2 of 2"))
}
"#;
    runs(text);
}
