//! The plugins in `plugins/`, each in a small app: what a person does, and what the app gets. The tests are in the apps.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

/// All tests of this app, which are so many. Its files and the plugins are copied into a folder of their own.
fn passes(app: &str, files: &[&str], plugins: &[&str], count: usize) {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("shipped-{app}"));
    let _ = fs::remove_dir_all(&folder);
    let copy = |from: &Path, to: &str| {
        let to = folder.join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(from, to).unwrap();
    };
    for file in files {
        copy(&own.join("tests/shipped").join(app).join(file), file);
    }
    let plugins = plugins.iter().map(|it| format!("plugins/{it}.drip"));
    let plugins: Vec<String> = plugins.collect();
    for plugin in &plugins {
        copy(&own.join("../..").join(plugin), plugin);
    }

    let drip = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
        let out = command.current_dir(&folder).args(args).output().unwrap();
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(out.status.success(), "{args:?}: {said}");
        said
    };
    let said = drip(&["check", "app.drip"]);
    assert!(said.ends_with("no mistakes\n"), "{said}");
    let said = drip(&["test", "app.drip"]);
    let all = format!("{count} tests: {count} passed\n");
    assert!(said.ends_with(&all), "{said}");
    for file in plugins.iter().map(String::as_str).chain(["app.drip"]) {
        assert_eq!(drip(&["fmt", file, "--check"]), "");
    }
}

#[test]
fn relative_time_reads_naturally() {
    passes("ago", &["app.drip"], &["ago"], 2);
}

#[test]
fn the_ago_plugin_passes_its_own_tests() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(own)
        .args(["test", "plugins/ago.drip"])
        .output()
        .unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(said.ends_with("4 tests: 4 passed\n"), "{said}");
}

#[test]
fn a_form_does_what_a_person_expects() {
    passes("forms", &["app.drip", "texts/de.txt"], &["form"], 11);
}

#[test]
fn calls_wait_for_each_other_and_come_again() {
    passes("flow", &["app.drip"], &["flow"], 7);
}

#[test]
fn a_copy_is_edited_and_put_back() {
    passes("editing", &["app.drip"], &["edit"], 8);
}

#[test]
fn a_table_keeps_records_and_reads_what_is_seen() {
    let plugins = ["table", "table_pretend", "json"];
    passes("tables", &["app.drip"], &plugins, 11);
}

#[test]
fn a_notice_remembers_who_wiped_it() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(own)
        .args(["test", "plugins/notices.drip"])
        .output()
        .unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(said.ends_with("6 tests: 6 passed\n"), "{said}");
}

/// What only the plugin itself sees, such as how much it keeps.
#[test]
fn a_table_forgets_lists_that_are_gone() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let out = command
        .current_dir(own)
        .args(["test", "plugins/table.drip"]);
    let out = out.output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(said.ends_with("3 tests: 3 passed\n"), "{said}");
}

#[test]
fn a_table_says_why_a_type_does_not_fit() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shipped-refused");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("plugins")).unwrap();
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    for name in ["table.drip", "json.drip"] {
        fs::copy(own.join(name), folder.join("plugins").join(name)).unwrap();
    }
    let cases = [
        ("{ name: text }", "needs a `key`"),
        ("{ key at: num }", "has to be an `int` or a `text`"),
        (
            "{ key at: int, pin: private text }",
            "`pin`: a `private` field",
        ),
        (
            "{ key at: int, all: [private text] }",
            "`all`: a `private` field",
        ),
        (
            "{ key at: int, picture: Image }",
            "`picture`: a table can't hold a `Image`",
        ),
    ];
    for (fields, why) in cases {
        let app = format!(
            "use table\nuse table.of(Thing) as things\ntype Thing {fields}\nfn main() {{ }}\n\
             fn all() -> [Thing]! {{\n  let all = things.find() else fail\n  return all\n}}\n"
        );
        fs::write(folder.join("app.drip"), app).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
        let out = command.current_dir(&folder).args(["check", "app.drip"]);
        let out = out.output().unwrap();
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(
            !out.status.success() && said.contains(why),
            "{fields}: {said}"
        );
    }
}

#[test]
fn a_view_is_drawn_off_the_screen() {
    passes("still", &["app.drip"], &[], 5);
}

#[test]
fn sharing_sends_text_and_files() {
    passes(
        "sharing",
        &["app.drip", "pictures/photo.png"],
        &["share"],
        3,
    );
}

#[test]
fn a_widget_shows_its_scenes() {
    passes("widgets", &["app.drip"], &["widgets"], 4);
}

#[test]
fn a_picture_becomes_a_pdf_document() {
    passes("pdf", &["app.drip"], &["pdf"], 3);
}
