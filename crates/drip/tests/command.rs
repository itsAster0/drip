use std::path::PathBuf;
use std::process::Command;

/// Runs `drip` in a folder of its own that has these files.
fn drip(test: &str, files: &[(&str, &str)], args: &[&str]) -> (PathBuf, i32, String) {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&folder).unwrap();
    for (name, source) in files {
        std::fs::write(folder.join(name), source).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(args)
        .current_dir(&folder)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr]
        .map(|bytes| String::from_utf8(bytes).unwrap())
        .concat();
    (folder, out.status.code().unwrap(), text)
}

const GOOD: &str = "let a = 1\n";
const UGLY: &str = "let   a=1";
const BAD: &str = "let = 1\n";

#[test]
fn fmt_writes_only_what_changes() {
    let files = [("good.drip", GOOD), ("ugly.drip", UGLY), ("bad.drip", BAD)];
    let (folder, code, text) = drip(
        "fmt",
        &files,
        &["fmt", "good.drip", "ugly.drip", "bad.drip"],
    );
    assert_eq!(code, 1);
    assert!(
        text.starts_with("Formatted ugly.drip\nbad.drip:1:5: "),
        "{text}"
    );
    let read = |name| std::fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(
        [read("good.drip"), read("ugly.drip"), read("bad.drip")],
        [GOOD, GOOD, BAD]
    );
}

#[test]
fn fmt_check_changes_nothing() {
    let files = [("good.drip", GOOD), ("ugly.drip", UGLY)];
    let (folder, code, text) = drip(
        "fmt-check",
        &files,
        &["fmt", "good.drip", "ugly.drip", "--check"],
    );
    assert_eq!((code, text.as_str()), (1, "ugly.drip isn't formatted\n"));
    assert_eq!(
        std::fs::read_to_string(folder.join("ugly.drip")).unwrap(),
        UGLY
    );
    assert_eq!(
        drip("fmt-check", &files, &["fmt", "--check", "good.drip"]).1,
        0
    );
}

#[test]
fn check_says_what_it_does_not_check() {
    let files = [("good.drip", GOOD), ("bad.drip", BAD)];
    let (_, code, text) = drip("check", &files, &["check", "good.drip"]);
    assert_eq!(code, 0);
    assert!(
        text.contains("Types and names aren't checked yet"),
        "{text}"
    );
    let (_, code, text) = drip(
        "check",
        &files,
        &["check", "good.drip", "bad.drip", "none.drip"],
    );
    assert_eq!(code, 1);
    assert!(
        text.contains("bad.drip:1:5: ") && text.contains("none.drip: "),
        "{text}"
    );
}

#[test]
fn a_wrong_command_shows_how_to_use_it() {
    for args in [
        &[][..],
        &["fmt"],
        &["run", "a.drip"],
        &["check", "--check", "a.drip"],
    ] {
        let (_, code, text) = drip("usage", &[], args);
        assert_eq!(code, 2);
        assert!(text.contains("drip fmt <files> [--check]"), "{text}");
    }
}
