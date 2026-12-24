//! How long 1,000 lines take, from the source to a module that was accepted. `cargo test --release --test speed -- --nocapture` shows the times.

use drip_compiler::typed::DeclKind;
use drip_compiler::{Source, build, check};
use std::time::Instant;

const EXAMPLE: &str = include_str!("../../../docs/examples/attendance.drip");

/// The example with other names for what it declares, so that many copies fit in one file.
fn copy(number: usize) -> String {
    let mut out = String::new();
    let mut names = vec![];
    for line in EXAMPLE.lines() {
        let line = line.strip_prefix("pub ").unwrap_or(line);
        let (kind, rest) = line.split_once(' ').unwrap_or_default();
        if matches!(
            kind,
            "fn" | "let" | "type" | "enum" | "view" | "screen" | "state" | "saved"
        ) {
            names.push(
                rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap(),
            );
        }
    }
    let mut word = String::new();
    for c in EXAMPLE.chars().chain(['\n']) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        // `.main` is a look, also when the file has a `main`.
        let own = !out.ends_with('.') && names.contains(&word.as_str());
        out += &word;
        if own {
            out += &number.to_string();
        }
        word.clear();
        out.push(c);
    }
    out
}

fn time(what: &str, sources: &[Source], lines: usize) {
    let mut times = vec![];
    let mut code = 0;
    for _ in 0..15 {
        let start = Instant::now();
        let checked = check(sources);
        let middle = start.elapsed();
        if let Some(app) = &checked.app {
            // All that can run, and not only what the tests use.
            let wanted: Vec<usize> = (0..app.decls.len())
                .filter(|&id| match &app.decls[id].kind {
                    DeclKind::Fn(function) => {
                        app.decls[id].file < sources.len() && function.generics.is_empty()
                    }
                    DeclKind::Test(_) => true,
                    _ => false,
                })
                .collect();
            let built = build(app, &wanted).unwrap_or_else(|_| panic!("there is no module"));
            code = built.module.funcs.iter().map(|func| func.code.len()).sum();
        }
        times.push((start.elapsed(), middle));
        let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
        let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        assert_eq!(shown, "");
    }
    times.sort();
    println!(
        "{what}, {lines} lines: {:?}, of which {:?} for the check, the slowest {:?}. {code} instructions",
        times[7].0, times[7].1, times[14].0
    );
}

#[test]
fn a_thousand_lines() {
    let vtop = Source {
        name: "vtop",
        text: include_str!("plugins/vtop.drip"),
        plugin: false,
    };
    let http = Source {
        name: "http",
        text: include_str!("plugins/http.drip"),
        plugin: true,
    };
    let app = |name, text| Source {
        name,
        text,
        plugin: false,
    };
    let lines = EXAMPLE.lines().count();
    let copies = 1000 / lines + 1;

    let uses: Vec<&str> = EXAMPLE
        .lines()
        .filter(|it| it.starts_with("use "))
        .collect();
    let mut long = uses.join("\n") + "\n";
    for number in 0..copies {
        for line in copy(number).lines().filter(|it| !it.starts_with("use ")) {
            long += line;
            long.push('\n');
        }
    }
    time(
        "Only the example",
        &[app("app", EXAMPLE), vtop, http],
        lines,
    );
    time(
        "One file",
        &[app("app", &long), vtop, http],
        long.lines().count(),
    );

    let names: Vec<String> = (0..copies).map(|number| format!("app{number}")).collect();
    let mut many: Vec<Source> = names.iter().map(|name| app(name, EXAMPLE)).collect();
    many.extend([vtop, http]);
    time("Several files", &many, lines * copies);
}
