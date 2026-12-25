//! The five example apps in `samples/` check cleanly, pass their own tests, and render in `drip show`.

use std::path::Path;
use std::process::Command;

fn run(app: &str, args: &[&str]) -> (bool, String) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(app);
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
        ("news", "4 tests: 4 passed\n", "heading \"News\""),
        ("habits", "3 tests: 3 passed\n", "heading \"Habits\""),
        ("timer", "3 tests: 3 passed\n", "heading \"Round timer\""),
        ("shop", "2 tests: 2 passed\n", "heading \"Roastery Shop\""),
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
