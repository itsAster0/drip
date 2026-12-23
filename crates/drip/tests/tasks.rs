//! The starter projects of `trials/tasks`. Each one builds and passes its own test, does the wrong thing that its task names,
//! and passes the hidden checks after a small change.

use std::path::PathBuf;
use std::process::Command;

/// Runs the tests of one file, and gives whether they passed and what was printed.
fn test(name: &str, code: &str) -> (bool, String) {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("tasks");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), code).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(["test", name])
        .current_dir(&folder)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].map(|bytes| String::from_utf8(bytes).unwrap());
    (out.status.success(), text.concat())
}

/// `changes` are what an agent should find. `wrong` is how many hidden tests fail without them.
fn task(name: &str, wrong: usize, changes: &[(&str, &str)]) {
    let read = |folder: &str| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../trials/tasks");
        let code = std::fs::read_to_string(format!("{root}/{folder}/{name}.drip")).unwrap();
        assert_eq!(
            drip_compiler::format(&code).unwrap(),
            code,
            "{folder}/{name}"
        );
        code
    };
    let (starter, hidden) = (read("starters"), read("checks"));
    let (good, text) = test(&format!("{name}-starter.drip"), &starter);
    assert!(good, "{text}");

    let (good, text) = test(
        &format!("{name}-before.drip"),
        &format!("{starter}\n{hidden}"),
    );
    assert!(!good, "{text}");
    let failed = text
        .lines()
        .filter(|line| line.starts_with("failed: "))
        .count();
    assert_eq!(failed, wrong, "{text}");

    let mut repaired = starter;
    for (from, to) in changes {
        assert_eq!(repaired.matches(from).count(), 1, "{from}");
        repaired = repaired.replace(from, to);
    }
    let (good, text) = test(
        &format!("{name}-after.drip"),
        &format!("{repaired}\n{hidden}"),
    );
    assert!(good, "{text}");
}

#[test]
fn preview() {
    let change = "if let first = courses.get(0) { draft[0] = Course { ..first, name } }";
    task("preview", 2, &[("draft[0].name = name", change)]);
}

#[test]
fn reason() {
    let change = "fail(err, \"Couldn't load your marks\")";
    task("reason", 2, &[("fail(err.message)", change)]);
}

#[test]
fn labs() {
    let call = "sessions(course.attended, course.counted, course.total, course.lab)";
    let named = "sessions(\n    course.attended\n    total: course.total\n    counted: course.counted\n    lab: course.lab\n  )";
    let held = ("div(counted, size)", "div(counted + size - 1, size)");
    let waiting = "div(total - counted, size)";
    let up = "div(total - counted + size - 1, size)";
    task("labs", 3, &[(call, named), held, (waiting, up)]);
}

#[test]
fn grade() {
    let from = "let grade = grade_of(all, id) else";
    let to =
        "let found = all.find(id) else { return \"Not enrolled\" }\n  let grade = found.grade else";
    task("grade", 1, &[(from, to)]);
}
