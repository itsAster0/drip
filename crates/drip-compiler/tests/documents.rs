//! The spec and the examples decide the syntax, so all of their code has to be readable.

use drip_compiler::{format, read, read_fragment};

const SPEC: &str = include_str!("../../../docs/spec.md");
const ATTENDANCE: &str = include_str!("../../../docs/examples/attendance.drip");
const SIGNIN: &str = include_str!("../../../docs/examples/signin.drip");

/// Every block of code in the spec, with the line it starts on.
fn blocks() -> Vec<(usize, String)> {
    let mut blocks = vec![];
    let mut open: Option<(usize, String)> = None;
    for (at, line) in SPEC.lines().enumerate() {
        if line.starts_with("```") {
            match open.take() {
                Some(block) => blocks.push(block),
                None => open = Some((at + 2, String::new())),
            }
        } else if let Some((_, code)) = &mut open {
            code.push_str(line);
            code.push('\n');
        }
    }
    blocks
}

#[test]
fn examples_can_be_read() {
    for (file, source) in [("attendance.drip", ATTENDANCE), ("signin.drip", SIGNIN)] {
        let shown: String = read(source)
            .errors
            .iter()
            .map(|error| error.show(file, source))
            .collect();
        assert_eq!(shown, "");
    }
}

#[test]
fn examples_are_formatted() {
    for source in [ATTENDANCE, SIGNIN] {
        let formatted = format(source).unwrap();
        for (line, (left, right)) in source.lines().zip(formatted.lines()).enumerate() {
            // The formatter puts one space before a comment that stands alone behind code.
            let code = |line: &str| {
                line.split("//")
                    .map(|part| part.trim_end().to_string())
                    .collect::<Vec<_>>()
            };
            assert_eq!(code(left), code(right), "line {}", line + 1);
        }
        assert_eq!(source.lines().count(), formatted.lines().count());
    }
}

/// Blocks of the spec that break its own rules, with what is wrong in them.
///
/// `span` isn't one of the 42 words but a function, so it needs its brackets: `span("read page") { .. }`.
const WRONG: [(&str, &str); 1] = [(
    "span \"read page\"",
    "7:6: The statement ends before a text",
)];

#[test]
fn the_code_in_the_spec_can_be_read() {
    let blocks = blocks();
    assert_eq!(blocks.len(), 23);
    let mut shown = String::new();
    for (line, code) in &blocks {
        let errors = read_fragment(code).errors;
        let wrong = WRONG.iter().find(|(start, _)| code.contains(start));
        if let Some((_, message)) = wrong {
            let all: Vec<_> = errors.iter().map(|error| error.show("", code)).collect();
            assert!(
                all.len() == 1 && all[0].starts_with(&format!(":{message}")),
                "{all:?}"
            );
            continue;
        }
        for error in errors {
            shown += &error.show(&format!("spec.md, block at {line}"), code);
        }
    }
    assert_eq!(shown, "");
}

#[test]
fn whole_files_in_the_spec_can_be_formatted() {
    let mut files = 0;
    for (line, code) in blocks() {
        let Ok(once) = format(&code) else { continue };
        files += 1;
        assert_eq!(format(&once).unwrap(), once, "spec.md, block at {line}");
    }
    assert!(files >= 12, "only {files} files");
}
