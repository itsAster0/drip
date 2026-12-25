//! The five example apps in `samples/` check cleanly, pass their own tests, render in `drip show`,
//! and keep copied plugins byte-for-byte identical to the originals.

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
fn copied_plugins_match_originals() {
    let pairs = [
        ("plugins/json.drip", "samples/news/plugins/json.drip"),
        ("plugins/form.drip", "samples/shop/plugins/form.drip"),
        (
            "samples/phone/plugins/http.drip",
            "samples/news/plugins/http.drip",
        ),
        (
            "samples/phone/plugins/pictures.drip",
            "samples/news/plugins/pictures.drip",
        ),
        (
            "samples/phone/plugins/http_android/http_android.drip",
            "samples/news/plugins/http_android/http_android.drip",
        ),
        (
            "samples/phone/plugins/http_android/plugin.drip",
            "samples/news/plugins/http_android/plugin.drip",
        ),
        (
            "samples/phone/plugins/http_android/native/HttpAnswer.kt",
            "samples/news/plugins/http_android/native/HttpAnswer.kt",
        ),
        (
            "samples/phone/plugins/http_android/native/PicturesAnswer.kt",
            "samples/news/plugins/http_android/native/PicturesAnswer.kt",
        ),
        (
            "samples/phone/plugins/http_android/native/Asks.kt",
            "samples/news/plugins/http_android/native/Asks.kt",
        ),
        (
            "samples/phone/plugins/http_android/native/Cookies.kt",
            "samples/news/plugins/http_android/native/Cookies.kt",
        ),
    ];
    for (original, copy) in pairs {
        let a = fs::read(root().join("../..").join(original)).unwrap();
        let b = fs::read(root().join("../..").join(copy)).unwrap();
        assert_eq!(a, b, "{copy} differs from {original}");
    }
}
