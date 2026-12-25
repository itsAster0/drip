//! Damaged and random source is refused, but never stops the checker, `fix`, `at` or the build.

use drip_compiler::typed::{App, DeclKind};
use drip_compiler::{Source, at, build_to_run, check, check_and_make, fix, warnings};
use drip_vm::Limits;

// How a run ends doesn't matter here.
#[expect(dead_code)]
#[path = "../../drip/src/live.rs"]
mod live;
#[path = "../../drip/src/maker.rs"]
mod maker;

struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }
}

/// The programs of the rules and the examples.
fn samples() -> Vec<&'static str> {
    let mut samples: Vec<&str> = include_str!("rules.txt")
        .split("\n--- ")
        .filter_map(|part| part.strip_prefix("good\n").or(part.strip_prefix("bad\n")))
        .collect();
    assert!(samples.len() > 200);
    samples.push(include_str!("../../../docs/examples/attendance.drip"));
    samples.push(include_str!("../../../docs/examples/signin.drip"));
    samples.push(include_str!("events.drip"));
    // Of what a plugin adds names to, only the app itself is damaged.
    let named = include_str!("names.txt").split("\n=== ").skip(1);
    let named = named.filter_map(|it| it.split_once("\n--- ")?.0.split_once('\n'));
    let named: Vec<&str> = named
        .filter(|it| !it.1.contains(">>> "))
        .map(|it| it.1)
        .collect();
    assert!(named.len() > 10);
    let warned = include_str!("warnings.txt").split("\n=== ").skip(1);
    let warned = warned.filter_map(|it| it.split_once("\n--- ")?.0.split_once('\n'));
    let warned: Vec<&str> = warned
        // One that never ends takes its whole time in each round.
        .filter(|it| it.1.contains("use careful") && !it.1.contains("endless"))
        .filter(|it| !it.1.contains(">>> "))
        .map(|it| it.1)
        .collect();
    assert!(warned.len() >= 5);
    samples.extend(warned.iter().cycle().take(40));
    // More of them than there are, or few would be tried.
    samples.extend(named.iter().cycle().take(60));
    samples
}

/// Everything the tool does with a file. It has to end, and the places in its messages have to exist.
fn try_all(text: &str, random: &mut Random) {
    let source = |name, text, plugin| Source { name, text, plugin };
    let sources = [
        source("app", text, false),
        source("http", include_str!("plugins/http.drip"), true),
        source("bus", include_str!("plugins/bus.drip"), false),
        source("vtop", include_str!("plugins/vtop.drip"), false),
        source("pane", include_str!("plugins/pane.drip"), true),
        source(
            "links",
            include_str!("../../../samples/phone/plugins/links.drip"),
            true,
        ),
        source("sample", include_str!("plugins/sample.drip"), true),
        source("careful", include_str!("plugins/careful.drip"), true),
    ];
    let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
    let checked = check(&sources);
    for error in &checked.errors {
        error.show_in(&files);
    }
    let wrong = checked.errors.iter().any(|error| !error.warning);
    assert_eq!(checked.app.is_none(), wrong);
    if checked.errors.iter().any(|error| !error.edits.is_empty()) {
        fix(&sources, &[], &maker::run);
    }
    if let Some(app) = &checked.app {
        build_all(app, &files);
    }
    if text.contains(" as ") {
        let checked = check_and_make(&sources, &maker::run);
        let made = checked.made.iter().map(|it| (&*it.name, &*it.text));
        let all: Vec<(&str, &str)> = files.iter().copied().chain(made).collect();
        for error in &checked.errors {
            error.show_in(&all);
        }
        let wrong = checked.errors.iter().any(|error| !error.warning);
        assert_eq!(checked.app.is_none(), wrong);
        if let Some(app) = &checked.app {
            build_all(app, &all);
        }
    }
    if text.contains("careful") {
        let checked = check_and_make(&sources, &maker::run);
        if let Some(app) = &checked.app {
            for error in warnings(app, &sources, &checked.made, &[], &maker::run) {
                assert!(error.warning && error.file == 0, "{}", error.message);
                error.show_in(&files);
            }
            fix(&sources, &[], &maker::run);
        }
    }
    let mut place = random.below(text.len() + 1);
    while !text.is_char_boundary(place) {
        place -= 1;
    }
    at(&sources, 0, place, &maker::run);
}

/// Every function and test of an app without mistakes makes a module, or says why it can't. What has no inputs also runs.
fn build_all(app: &App, files: &[(&str, &str)]) {
    let wanted: Vec<usize> = (0..app.decls.len())
        .filter(|&id| match &app.decls[id].kind {
            DeclKind::Fn(function) => {
                app.decls[id].file < files.len() && function.generics.is_empty()
            }
            DeclKind::Test(_) => true,
            _ => false,
        })
        .collect();
    let built = build_to_run(app, &wanted).unwrap_or_else(|errors| {
        let errors: String = errors.iter().map(|it| it.show_in(files)).collect();
        panic!("no module: {errors}")
    });
    for run in &built.runs {
        match &run.func {
            Ok(_) if run.start.starts_with("run ") => {
                let limits = Limits {
                    steps: 1000,
                    depth: 50,
                    copies: 1000,
                    bytes: 1 << 16,
                    event: 1 << 13,
                };
                // A bug is fine, and so is running out of steps.
                let mut time = live::MadeUp { left: 100 };
                let _ = live::run(built.module.clone(), &run.start, limits, &mut time);
            }
            Ok(_) => {}
            Err(errors) => {
                assert!(!errors.is_empty());
                for error in errors {
                    let shown = error.show_in(files);
                    assert_ne!(error.code, "E102", "{shown}");
                }
            }
        }
    }
}

fn split(text: &str) -> Vec<&str> {
    let mut words = vec![];
    let mut start = 0;
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut last = ' ';
    for (at, c) in text.char_indices() {
        if at > start && !(is_word(c) && is_word(last)) {
            words.push(&text[start..at]);
            start = at;
        }
        last = c;
    }
    words.push(&text[start..]);
    words
}

/// Words in the place of others, so that much of it can still be read and only means something else.
fn damage(seed: u64, rounds: usize) {
    let mut random = Random(seed);
    let samples = samples();
    let words: Vec<Vec<&str>> = samples.iter().map(|text| split(text)).collect();
    for _ in 0..rounds {
        let mut text = words[random.below(words.len())].clone();
        // Half of the new words come from the same file, where they mean something.
        let same = text.clone();
        for _ in 0..=random.below(4) {
            let other = &words[random.below(words.len())];
            let other = if random.below(2) == 0 { &same } else { other };
            let new = other[random.below(other.len())];
            let at = random.below(text.len());
            match random.below(5) {
                0 => drop(text.remove(at)),
                1 => text.insert(at, new),
                _ => text[at] = new,
            }
            if text.is_empty() {
                break;
            }
        }
        let text = text.concat();
        // The seed alone says little when something goes wrong.
        let result = std::panic::catch_unwind(|| try_all(&text, &mut Random(seed)));
        assert!(result.is_ok(), "this stops the tool:\n{text}");
    }
}

#[test]
fn damaged_source_1() {
    damage(0x9e37_79b9_7f4a_7c15, 500);
}

#[test]
fn damaged_source_2() {
    damage(0x2545_f491_4f6c_dd1d, 500);
}

#[test]
fn damaged_source_3() {
    damage(0x1234_5678_9abc_def1, 500);
}

#[test]
fn deep_and_long_source() {
    let many = 3000;
    let mut random = Random(7);
    let calls: String = (0..many)
        .map(|at| format!("fn f{at}() -> int {{ f{}() }}\n", at + 1))
        .collect();
    let types: String = (0..many)
        .map(|at| format!("type T{at} {{ inside: T{}, list: [T{at}] }}\n", at + 1))
        .collect();
    let lets: String = (0..many)
        .map(|at| format!("let a{at} = a{} + 1\n", at + 1))
        .collect();
    let nested: String = (0..many)
        .map(|at| {
            format!(
                "let a{at} = {}a{}{}\n",
                "(".repeat(50),
                at + 1,
                ")".repeat(50)
            )
        })
        .collect();
    let blocks: String = (0..many)
        .map(|at| {
            let (open, close) = ("if true { ".repeat(25), " } else { 1 }".repeat(25));
            format!("let a{at} = {open}a{}{close}\n", at + 1)
        })
        .collect();
    let new: String = (0..many)
        .map(|at| format!("type T{at} = new T{}\n", at + 1))
        .collect();
    let lists: String = (0..many)
        .map(|at| format!("let a{} = [a{at}]\n", at + 1))
        .collect();
    let pair = "type Pair<T> { a: T, b: T }\nfn two<T>(x: T) -> Pair<T> { Pair { a: x, b: x } }\n";
    let both =
        "type Both<T, U> { a: T, b: U }\nfn same<T>(x: T) -> Both<T, T> { Both { a: x, b: x } }\n";
    let doubled: String = (0..50)
        .map(|at| format!("let a{} = Both {{ a: a{at}, b: a{at} }}\n", at + 1))
        .collect();
    let inside = |name: &str| {
        format!(
            "fn f() {{ let x = {}1{} }}\n",
            format!("{name}(").repeat(50),
            ")".repeat(50)
        )
    };
    for text in [
        format!("{both}let a0 = 1\n{doubled}"),
        format!("{both}{}", inside("same")),
        format!("{pair}{}", inside("two")),
        "type A = new B\ntype B = new A\nfn f(a: A) -> text { \"{a}\" }\n".into(),
        "type A { b: B }\ntype B { a: A }\nsaved all: [A] = []\n".into(),
        format!("{new}type T{many} = new int\nlet a: [T0: int] = [:]\n"),
        format!("let a0 = 1\n{lists}saved b = a{many}\n"),
        format!("fn f() -> int {{ 1{} }}", " + 1".repeat(many)),
        format!("fn f(x: text) -> text {{ x{} }}", ".trim()".repeat(many)),
        format!("fn f() -> int {{ {}1{} }}", "(".repeat(60), ")".repeat(60)),
        format!("fn f() {{ {}{} }}", "if true { ".repeat(60), "}".repeat(60)),
        format!("fn f(x: {}int{}) {{ }}", "[".repeat(60), "]".repeat(60)),
        format!("let a = {}{}", "[".repeat(60), "]".repeat(60)),
        format!("{calls}fn f{many}() -> int {{ 1 }}\nscreen Home() {{ text(\"{{f0()}}\") }}\n"),
        format!("{types}type T{many} {{ a: int }}\nsaved all: [T0] = []\n"),
        format!("{lets}let a{many} = 1\n"),
        format!("{nested}let a{many} = 1\n"),
        format!("{blocks}let a{many} = 1\n"),
        "fn same<T>(a: T) -> [T] { same([a]).get(0) ?? [] }".into(),
    ] {
        try_all(&text, &mut random);
    }
}
