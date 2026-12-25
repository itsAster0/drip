//! The five example apps in `samples/` check cleanly, pass their own tests, render in `drip show`,
//! and keep copied plugins byte-for-byte identical to the originals.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn run(app: &str, args: &[&str]) -> (bool, String) {
    let folder = root().join("../../samples").join(app);
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.success(), said)
}

#[test]
fn five_sample_apps_check_test_and_show() {
    let apps = [
        ("expenses", "4 tests: 4 passed\n", "heading \"Expenses\""),
        ("news", "5 tests: 5 passed\n", "heading \"News\""),
        ("habits", "4 tests: 4 passed\n", "heading \"Habits\""),
        ("timer", "4 tests: 4 passed\n", "heading \"Round timer\""),
        ("shop", "3 tests: 3 passed\n", "heading \"Roastery Shop\""),
    ];
    for (app, tests_end, shown_part) in apps {
        let (ok, check) = run(app, &["check", "main.drip"]);
        assert!(ok, "{app} check failed:\n{check}");
        assert!(
            check.contains("no mistakes") && !check.contains("warning"),
            "{app} check had warnings:\n{check}"
        );

        let (ok, test) = run(app, &["test", "main.drip"]);
        assert!(ok && test.ends_with(tests_end), "{app} test:\n{test}");

        let (ok, show) = run(app, &["show", "main.drip"]);
        assert!(ok && show.contains(shown_part), "{app} show:\n{show}");
    }
}

#[test]
fn the_scripts_of_the_speed_test_work() {
    let (ok, said) = run("trial", &["check", "speed.drip"]);
    assert!(ok && !said.contains("warning"), "{said}");
    let (ok, said) = run("trial", &["test", "speed.drip"]);
    assert!(ok && said.ends_with("1 test: 1 passed\n"), "{said}");
}

/// Each sample has its own copies of the plugins that it uses, as an app would. A new file of the original has to come along too.
#[test]
fn copied_plugins_match_originals() {
    fn files(folder: &Path, inside: &str, all: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(folder.join(inside)).unwrap() {
            let entry = entry.unwrap();
            let path = format!("{inside}/{}", entry.file_name().display());
            if entry.file_type().unwrap().is_dir() {
                files(folder, &path, all);
            } else {
                all.insert(path.clone(), fs::read(folder.join(&path)).unwrap());
            }
        }
    }
    let top = root().join("../..");
    for (original, copy) in [
        ("plugins/json.drip", "samples/news/plugins/json.drip"),
        ("plugins/json.drip", "samples/trial/plugins/json.drip"),
        ("plugins/form.drip", "samples/shop/plugins/form.drip"),
        (
            "samples/phone/plugins/http.drip",
            "samples/news/plugins/http.drip",
        ),
        (
            "samples/phone/plugins/lines.drip",
            "samples/news/plugins/lines.drip",
        ),
        (
            "samples/phone/plugins/pictures.drip",
            "samples/news/plugins/pictures.drip",
        ),
    ] {
        let read = |path: &str| fs::read(top.join(path)).unwrap();
        assert!(
            read(original) == read(copy),
            "{copy} differs from {original}"
        );
    }
    let of = |app: &str| {
        let mut all = BTreeMap::new();
        files(
            &top.join(format!("samples/{app}/plugins")),
            "http_android",
            &mut all,
        );
        all
    };
    let (original, copy) = (of("phone"), of("news"));
    assert!(original.keys().eq(copy.keys()), "other files");
    for (path, text) in original {
        assert!(text == copy[&path], "{path} differs");
    }
}
