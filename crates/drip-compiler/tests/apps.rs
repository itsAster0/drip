//! Whole apps of several files: the examples pass.

use drip_compiler::{Source, check};

/// Stand-ins for the plugins, and for the files that the examples leave out.
const OTHERS: [(&str, &str, bool); 4] = [
    ("http", include_str!("plugins/http.drip"), true),
    ("captcha", include_str!("plugins/captcha.drip"), true),
    ("vtop", include_str!("plugins/vtop.drip"), false),
    ("vtop_pages", include_str!("plugins/vtop_pages.drip"), false),
];

fn errors(name: &str, text: &str) -> String {
    let mut sources = vec![Source {
        name,
        text,
        plugin: false,
    }];
    for (name, text, plugin) in OTHERS {
        sources.push(Source { name, text, plugin });
    }
    let files: Vec<(&str, &str)> = sources
        .iter()
        .map(|source| (source.name, source.text))
        .collect();
    let errors = check(&sources).errors;
    errors
        .iter()
        .map(|error| error.show_in(&files) + "\n")
        .collect()
}

#[test]
fn the_examples_pass() {
    let attendance = include_str!("../../../docs/examples/attendance.drip");
    let signin = include_str!("../../../docs/examples/signin.drip");
    for (name, text) in [("attendance", attendance), ("signin", signin)] {
        let errors = errors(name, text);
        assert!(errors.is_empty(), "{errors}");
    }
}
