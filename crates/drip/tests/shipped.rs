//! The plugins in `plugins/`, each in a small app: what a person does, and what the app gets. The tests are in the apps.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

/// All tests of this app, which are so many. Its files and the plugin are copied into a folder of their own.
fn passes(app: &str, files: &[&str], plugin: &str, count: usize) {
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
    let plugin = format!("plugins/{plugin}.drip");
    copy(&own.join("../..").join(&plugin), &plugin);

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
    for file in ["app.drip", &plugin] {
        assert_eq!(drip(&["fmt", file, "--check"]), "");
    }
}

#[test]
fn a_form_does_what_a_person_expects() {
    passes("forms", &["app.drip", "texts/de.txt"], "form", 11);
}

#[test]
fn a_copy_is_edited_and_put_back() {
    passes("editing", &["app.drip"], "edit", 8);
}
