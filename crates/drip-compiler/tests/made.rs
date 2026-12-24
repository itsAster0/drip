//! Functions that are made from a type: which are made, what they do, and what is said when something is wrong.

use drip_compiler::{
    Checked, Error, Source, build, build_to_run, check, check_and_make, typed::DeclKind,
};
use drip_vm::Limits;
use live::Outcome;

#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// The files of a program: the app, and then each after a line `>>> name`, or `>>> name plugin`.
/// The plugin `shown` is there for each that uses it.
fn sources(text: &str) -> Vec<Source<'_>> {
    let mut parts = text.split("\n>>> ");
    let first = parts.next().unwrap();
    // `// my-app.drip` in the first line is another name for it.
    let name = first.lines().next().unwrap().strip_prefix("// ");
    let mut all = vec![Source {
        name: name
            .and_then(|it| it.strip_suffix(".drip"))
            .unwrap_or("app"),
        text: first,
        plugin: false,
    }];
    for part in parts {
        let (name, text) = part.split_once('\n').unwrap();
        let plugin = name.ends_with(" plugin");
        let name = name.trim_end_matches(" plugin");
        all.push(Source { name, text, plugin });
    }
    if text.contains("use shown\n") {
        all.push(Source {
            name: "shown",
            text: include_str!("plugins/shown.drip"),
            plugin: true,
        });
    }
    all
}

fn made(text: &str) -> Checked {
    check_and_make(&sources(text), &maker::run)
}

fn show(text: &str, checked: &Checked, errors: &[Error]) -> String {
    let sources = sources(text);
    let mut files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    files.extend(checked.made.iter().map(|it| (&*it.name, &*it.text)));
    errors.iter().map(|it| it.show_in(&files)).collect()
}

/// What `main` gives, or what is wrong.
fn run(text: &str) -> String {
    let checked = made(text);
    let Some(app) = &checked.app else {
        return show(text, &checked, &checked.errors);
    };
    let main =
        |it: &drip_compiler::typed::Decl| it.name == "main" && matches!(it.kind, DeclKind::Fn(_));
    let main = app.decls.iter().position(main).unwrap();
    let mut built = match build_to_run(app, &[main]) {
        Ok(built) => built,
        Err(errors) => return show(text, &checked, &errors),
    };
    if let Err(errors) = &built.runs[0].func {
        return show(text, &checked, errors);
    }
    let mut time = live::MadeUp { left: 1000 };
    let start = built.runs[0].start.clone();
    match live::run(built.module.clone(), &start, LIMITS, &mut time) {
        Outcome::Bug(failure) => format!("bug {:?}", failure.bug),
        Outcome::Gave(results) => built
            .show(main, &results)
            .unwrap_or_else(|it| format!("error {it}")),
        Outcome::Stopped | Outcome::TooLong => "stopped".into(),
        Outcome::Needs(effect) => format!("needs {effect}"),
    }
}

/// Programs, each after a line `// = ` with what it gives or what is wrong with it.
#[test]
fn programs() {
    let write = std::env::var_os("DRIP_WRITE").is_some();
    let (mut wrong, mut new) = (String::new(), String::new());
    let all = include_str!("made.txt");
    let (head, all) = all.split_once("\n=== ").unwrap();
    for case in all.split("\n=== ") {
        let (program, want) = case.split_once("\n--- gives\n").unwrap();
        let (_, text) = program.split_once('\n').unwrap();
        let got = run(text);
        new += &format!("\n=== {program}\n--- gives\n{}\n", got.trim_end());
        if got.trim_end() != want.trim_end() {
            wrong += &format!("{program}\ngave {got}\nnot  {want}\n\n");
        }
    }
    if write {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/made.txt");
        std::fs::write(file, format!("{head}{new}")).unwrap();
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn each_type_is_made_once_and_the_same_each_time() {
    let text = "use shown
type Mark { name: text, all: [Mark] }
fn a() -> text { shown.show(Mark { name: \"a\", all: [] }) }
fn b(marks: [Mark]) -> text { shown.show(marks) }
fn both<T>(x: T) -> private text { \"{shown.show(x)}{shown.show([x])}\" }
fn main() -> private text { \"{a()}{b([])}{both(1)}{both(2)}{both(Mark { name: \"\", all: [] })}{both(3s)}\" }";
    let once = made(text);
    let mut names: Vec<&str> = once.made.iter().map(|it| &*it.name).collect();
    names.sort_unstable();
    let want = [
        "shown.show<[app.Mark]>",
        "shown.show<[duration]>",
        "shown.show<[int]>",
        "shown.show<app.Mark>",
        "shown.show<duration>",
        "shown.show<int>",
        "shown.show<text>",
    ];
    assert_eq!(names, want, "{}", show(text, &once, &once.errors));
    let bytes = |checked: &Checked| {
        let app = checked.app.as_ref().unwrap();
        let main = app.decls.iter().position(|it| it.name == "main").unwrap();
        drip_code::encode(
            &build(app, &[main])
                .unwrap_or_else(|_| panic!("no module"))
                .module,
        )
    };
    for _ in 0..3 {
        let again = made(text);
        let code = |it: &Checked| -> Vec<(String, String)> {
            it.made
                .iter()
                .map(|it| (it.name.clone(), it.text.clone()))
                .collect()
        };
        assert_eq!(code(&once), code(&again));
        assert!(bytes(&once) == bytes(&again));
    }
}

/// Without something that runs it, the check still finds all other mistakes, and the build says what is missing.
#[test]
fn nothing_is_made_without_something_that_runs_it() {
    let text = "use shown\nfn main() -> text { shown.show(1) }";
    let app = check(&sources(text)).app.unwrap();
    let main = app.decls.iter().position(|it| it.name == "main").unwrap();
    let built = build(&app, &[main]).unwrap_or_else(|_| panic!("no module"));
    let errors = built.runs[0].func.as_ref().unwrap_err();
    assert_eq!(errors[0].message, "Nothing made `show` for this type");
}
