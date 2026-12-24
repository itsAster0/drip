//! Everything that `drip explain` shows is true: the wrong example gives this code and no other, the right one builds.

use drip_compiler::{Source, Texts, build, check_and_make, translate, untranslated};
use std::collections::BTreeSet;

#[path = "../src/live.rs"]
mod live;
#[path = "../src/maker.rs"]
mod maker;

const CODES: &str = include_str!("../src/codes.txt");

const OTHERS: [(&str, &str, bool); 5] = [
    (
        "http",
        include_str!("../../drip-compiler/tests/plugins/http.drip"),
        true,
    ),
    (
        "alerts",
        include_str!("../../drip-compiler/tests/plugins/alerts.drip"),
        true,
    ),
    (
        "push",
        include_str!("../../drip-compiler/tests/plugins/push.drip"),
        true,
    ),
    (
        "background",
        include_str!("../../drip-compiler/tests/plugins/background.drip"),
        true,
    ),
    (
        "bus",
        include_str!("../../drip-compiler/tests/plugins/bus.drip"),
        false,
    ),
];

/// The codes of what is wrong, each one once.
fn codes(example: &str) -> BTreeSet<String> {
    let mut sources: Vec<Source> = OTHERS
        .iter()
        .map(|&(name, text, plugin)| Source { name, text, plugin })
        .collect();
    let example = format!("app\n{example}");
    let mut texts = vec![];
    for part in example.split(">>> ") {
        let (name, text) = part.split_once('\n').unwrap();
        if let Some(language) = name.strip_suffix(" texts") {
            texts.push(Texts { language, text });
            continue;
        }
        let (name, plugin) = name
            .strip_suffix(" plugin")
            .map_or((name, false), |name| (name, true));
        let (name, text) = (name.to_string().leak(), text.to_string().leak());
        sources.push(Source { name, text, plugin });
    }
    let mut checked = check_and_make(&sources, &maker::run);
    let mut codes: BTreeSet<String> = checked
        .errors
        .iter()
        .map(|it| it.code.to_string())
        .collect();
    if let Some(app) = &mut checked.app {
        codes.extend(translate(app, &texts).iter().map(|it| it.code.to_string()));
        // Nobody else has to mark a text.
        if example.contains("Save(run") {
            codes.extend(untranslated(app).iter().map(|it| it.code.to_string()));
        }
    }
    // Some mistakes only show when it has to run.
    if let Some(app) = &checked.app
        && let Some(main) = app.decls.iter().position(|decl| decl.name == "main")
    {
        let built = build(app, &[main]);
        let errors = match &built {
            Ok(built) => built.runs[0].func.as_ref().err(),
            Err(errors) => Some(errors),
        };
        codes.extend(errors.into_iter().flatten().map(|it| it.code.to_string()));
    }
    codes
}

/// `T3 .. T257` stands for all the names between them.
fn written_out(example: &str) -> String {
    let Some((before, after)) = example.split_once(" .. T") else {
        return example.to_string();
    };
    let digits = |text: &str| text.chars().take_while(char::is_ascii_digit).count();
    let (last, rest) = after.split_at(digits(after));
    let (before, first) = before.rsplit_once('T').unwrap();
    let all = first.parse().unwrap()..=last.parse::<usize>().unwrap();
    let names: Vec<String> = all.map(|at| format!("T{at}")).collect();
    format!("{before}{}{rest}", names.join(", "))
}

#[test]
fn every_example_is_what_it_says() {
    let mut without = vec![];
    for entry in CODES.split("=== ").skip(1) {
        let code = entry.split(' ').next().unwrap();
        let Some((_, examples)) = entry.split_once("--- wrong\n") else {
            without.push(code);
            continue;
        };
        let (wrong, right) = examples.split_once("--- right\n").unwrap();
        let wrong = written_out(wrong);
        assert_eq!(codes(&wrong), BTreeSet::from([code.to_string()]), "{wrong}");
        assert_eq!(codes(right), BTreeSet::new(), "{code}: {right}");
    }
    // A mistake of the compiler has no example: one that is known gets repaired.
    assert_eq!(without, ["E102"]);
}

#[test]
fn every_code_is_explained() {
    let mut used = BTreeSet::new();
    let mut folders = vec![concat!(env!("CARGO_MANIFEST_DIR"), "/../drip-compiler/src").into()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir::<std::path::PathBuf>(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = std::fs::read_to_string(path).unwrap();
            let quoted = text.split('"').filter(|it| {
                let number = it.strip_prefix(['E', 'W']);
                number.is_some_and(|it| (2..=3).contains(&it.len()) && it.parse::<u16>().is_ok())
            });
            used.extend(quoted.map(str::to_string));
        }
    }
    let explained: BTreeSet<String> = CODES
        .lines()
        .filter_map(|line| line.strip_prefix("=== ")?.split(' ').next())
        .map(str::to_string)
        .collect();
    assert_eq!(used, explained);
}
