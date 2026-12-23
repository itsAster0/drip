//! How long 1,000 lines take. `cargo test --release --test speed -- --nocapture` shows the times.

use drip_compiler::{Source, check};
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
            "fn" | "let" | "type" | "view" | "screen" | "state" | "saved"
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
        out += &word;
        if names.contains(&word.as_str()) {
            out += &number.to_string();
        }
        word.clear();
        out.push(c);
    }
    out
}

fn time(what: &str, sources: &[Source], lines: usize) {
    let mut times = vec![];
    for _ in 0..15 {
        let start = Instant::now();
        let checked = check(sources);
        times.push(start.elapsed());
        let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
        let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        assert_eq!(shown, "");
    }
    times.sort();
    println!(
        "{what}, {lines} lines: {:?}, the slowest {:?}",
        times[7], times[14]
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
