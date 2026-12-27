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

const HELPERS: [(&str, &str); 4] = [
    ("shown", include_str!("plugins/shown.drip")),
    ("pane", include_str!("plugins/pane.drip")),
    (
        "links",
        include_str!("../../../samples/phone/plugins/links.drip"),
    ),
    ("sample", include_str!("plugins/sample.drip")),
];

/// The files of a program: the app, and then each after a line `>>> name`, or `>>> name plugin`.
/// The plugins in `HELPERS` are there for each that uses them.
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
    for (name, helper) in HELPERS {
        let used = [format!("use {name}\n"), format!("use {name}.")];
        if used.iter().any(|it| text.contains(it)) {
            all.push(Source {
                name,
                text: helper,
                plugin: true,
            });
        }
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
        Outcome::Stopped | Outcome::TooLong(_) => "stopped".into(),
        Outcome::Needs(effect) => format!("needs {effect}"),
    }
}

#[test]
fn programs() {
    each_program("made.txt", include_str!("made.txt"));
}

#[test]
fn programs_with_names() {
    each_program("names.txt", include_str!("names.txt"));
}

/// Programs, each with what it gives or what is wrong with it.
fn each_program(file: &str, all: &str) {
    let write = std::env::var_os("DRIP_WRITE").is_some();
    let (mut wrong, mut new) = (String::new(), String::new());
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
        let file = format!("{}/tests/{file}", env!("CARGO_MANIFEST_DIR"));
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

#[test]
fn names_are_the_same_each_time_whatever_the_order_of_the_files() {
    let app = Source {
        name: "app",
        text: "use pane.of(Outing) as outing\nuse sample.of(outing.Draft) as drafts\nuse other\ntype Outing { place: text }\nfn main() -> text { \"{drafts.one(1).place}{other.name()}\" }",
        plugin: false,
    };
    let other = Source {
        name: "other",
        text: "use sample.of(Mark) as marks\ntype Mark { name: text }\npub fn name() -> text { marks.one(2).name }",
        plugin: false,
    };
    let helper = |at: usize| Source {
        name: HELPERS[at].0,
        text: HELPERS[at].1,
        plugin: true,
    };
    let code = |sources: &[Source]| {
        let checked = check_and_make(sources, &maker::run);
        assert!(checked.app.is_some());
        let mut all: Vec<_> = checked
            .made
            .into_iter()
            .map(|it| (it.name, it.text))
            .collect();
        all.sort();
        all
    };
    let first = code(&[app, other, helper(1), helper(3)]);
    assert_eq!(first.len(), 3);
    assert_eq!(first, code(&[app, other, helper(1), helper(3)]));
    assert_eq!(first, code(&[helper(3), other, helper(1), app]));
    // The names alone, without something that runs what writes them, are one message each.
    let errors = check(&[app, other, helper(1), helper(3)]).errors;
    let messages: Vec<&str> = errors.iter().map(|it| &*it.message).collect();
    let want = ["outing", "drafts", "marks"].map(|it| format!("Nothing made `{it}` here"));
    assert_eq!(messages, want);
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

/// Chunked `made by` batches (>64 types) still report refusals and bugs in later chunks.
#[test]
fn batch_made_by_reports_refusal_and_bug_in_later_chunk() {
    let mut app = String::from("use many\n");
    for i in 0..66 {
        app += &format!("type R{i} {{ v: int }}\n");
    }
    app += "type Refuse { v: int }\ntype Boom { v: int }\nfn main() -> int {\n  var s = 0\n";
    for i in 0..66 {
        app += &format!("  s += many.val(R{i} {{ v: {i} }})\n");
    }
    app += "  s += many.val(Refuse { v: 1 })\n  s += many.val(Boom { v: 2 })\n  return s\n}\n";
    app += ">>> many plugin\npub fn val<T>(x: T) -> int made by make_val\nfn make_val(of: Shape) -> text! {\n  if of.name == \"app.Refuse\" { fail(\"refused in chunk 2\") }\n  if of.name == \"app.Boom\" { let xs: [int] = []\n    return \"{xs[1]}\" }\n  return \"x.v\"\n}\n";
    let checked = made(&app);
    assert!(checked.app.is_none());
    let text = show(&app, &checked, &checked.errors);
    assert!(text.contains("refused in chunk 2"), "{text}");
    assert!(
        text.contains("There is no item at this place of a list"),
        "{text}"
    );
    assert_eq!(
        checked
            .made
            .iter()
            .filter(|it| it.text.contains("x.v"))
            .count(),
        66,
        "valid types across both chunks are still made"
    );
}

/// Intermediate `made by` rounds still catch errors in generated bodies, and editing a record in another file invalidates cached code.
#[test]
fn intermediate_made_round_reports_errors_and_edit_invalidates_cache() {
    // Round 1 generated body has a type error AND calls a Round 2 `made by` function.
    let broken = "use bad\ntype Inner { v: int }\ntype Outer { inner: Inner }\nfn main() -> int { bad.f(Outer { inner: Inner { v: 1 } }) }\n>>> bad plugin\npub fn f<T>(x: T) -> int made by make_f\nfn make_f(of: Shape) -> text! {\n  if of.name == \"app.Outer\" { return \"let n = bad.f(x.inner)\\nreturn \\\"not an int\\\"\" }\n  fail(\"round 2 refused\")\n}\n";
    let checked = made(broken);
    assert!(checked.app.is_none());
    let text = show(broken, &checked, &checked.errors);
    assert!(
        text.contains("E010"),
        "Round 1 type error must not be hidden: {text}"
    );

    // First check succeeds; editing `Inner` in another file to add a private field must invalidate the cache and report E090.
    let v1 = "use shown\nuse other\ntype Outer { inner: other.Inner }\nfn main() -> text { shown.show(Outer { inner: other.Inner { label: \"ok\" } }) }\n>>> other\npub type Inner { label: text }\n";
    let ok = made(v1);
    assert!(ok.app.is_some(), "{}", show(v1, &ok, &ok.errors));

    let v2 = "use shown\nuse other\ntype Outer { inner: other.Inner }\nfn main() -> text { shown.show(Outer { inner: other.Inner { label: \"ok\" } }) }\n>>> other\npub type Inner { label: private text }\n";
    let edited = made(v2);
    assert!(
        edited.app.is_none(),
        "edit in other file must invalidate generated code"
    );
    let text = show(v2, &edited, &edited.errors);
    assert!(text.contains("E090"), "{text}");
}

/// What the plugin `asks` needs, and nothing else, whichever way its code came to be.
#[test]
fn what_was_made_reaches_only_the_hosts_of_its_plugin() {
    let text = "use asks
use asks.of(Mark) as marks
type Mark { name: text }
fn main() -> text {
  let first = asks.load(Mark { name: \"a\" }) else err { return err.message }
  let second = marks.load() else err { return err.message }
  return \"{first}{second}\"
}
>>> asks plugin
use http
needs http.Http(\"b.com\")
needs http.Http(\"a.com\")
pub fn load<T>(of: T) -> text! made by loads
fn loads(shape: Shape) -> text { \"let page = http.Http.get(\\\"https://a.com/\\\") else fail\\nreturn page.body\" }
pub fn of(shape: Shape) -> text { \"pub fn load() -> text! \\{\\nlet page = http.Http.get(\\\"https://b.com/\\\") else fail\\nreturn page.body\\n}\" }
>>> http plugin
pub type Page { body: text }
pub effect Http(host: text) { get(url: text) -> Page! }";
    let checked = made(text);
    let shown = show(text, &checked, &checked.errors);
    let app = checked.app.as_ref().unwrap_or_else(|| panic!("{shown}"));
    let main = app.decls.iter().position(|it| it.name == "main").unwrap();
    let built = build(app, &[main]).unwrap_or_else(|all| panic!("{}", show(text, &checked, &all)));
    let asks = built.asks();
    assert_eq!(asks.len(), 2);
    for ask in asks {
        assert_eq!(
            (&*ask.name, ask.hosts),
            ("http.Http.get", vec!["a.com".into(), "b.com".into()])
        );
    }
    // The engine looks at the name in the module.
    let names = built.module.effects.iter().map(|it| &*it.name);
    let names: Vec<&str> = names.filter(|it| it.starts_with("http.")).collect();
    assert_eq!(names, ["http.Http.get a.com b.com"]);
    let mut other = [drip_code::border::Value::Text("https://evil.com/".into())];
    assert!(drip_code::needs::allow(names[0], &mut other).is_err());
}
