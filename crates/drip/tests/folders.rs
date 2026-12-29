//! A small app with files on both sides of its entry point.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("folders-{name}"));
        let _ = fs::remove_dir_all(&root);
        let app = Self(root);
        app.write("main.drip", "use week\nfn main() -> int { week.days() }\n");
        app.write("timetable/week.drip", "use otp\npub fn days() -> int { otp.number() }\ntest \"days\" { check(days() == 7) }\n");
        app.write(
            "login/form/otp.drip",
            "use common\npub fn number() -> int { common.size }\n",
        );
        app.write(
            "common.drip",
            "pub let size = 7\ntest \"size\" { check(size == 7) }\n",
        );
        app
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(&self, from: &str, args: &[&str], good: bool) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_drip"))
            .current_dir(self.0.join(from))
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.success(), good, "{args:?}: {said}");
        said
    }
}

#[test]
fn files_can_use_each_other_across_folders() {
    let app = Project::new("use");
    app.write("plugins/otp.drip", "let = 1");
    app.write(
        "plugins/clock/clock.drip",
        "use common\npub let n = common.size\n",
    );
    app.run("", &["check", "plugins/clock/clock.drip"], true);
    assert_eq!(app.run("", &["run", "main.drip"], true), "7\n");
    assert!(
        app.run("timetable", &["test", "week.drip"], true)
            .contains("1 passed")
    );
    assert!(
        app.run("", &["test", "timetable/week.drip", "common.drip"], true)
            .contains("2 passed")
    );
    let files = ["timetable/week.drip", "main.drip", "login/form/otp.drip"];
    for cmd in ["fmt", "check"] {
        app.run("", &[&[cmd][..], &files].concat(), true);
    }
    assert!(app.run("", &["docs", "otp"], true).contains("number"));
    app.write("login/form/otp.drip", "let = 1");
    let said = app.run("", &["check", "main.drip"], false);
    assert!(said.contains("login/form/otp.drip:1:"), "{said}");
}

#[test]
fn only_one_file_can_have_a_name_even_if_unused() {
    let app = Project::new("duplicates");
    app.write("spare/otp.drip", "");
    for file in ["main.drip", "common.drip"] {
        let said = app.run("", &["check", file], false);
        for part in ["login/form/otp.drip", "spare/otp.drip", "rename"] {
            assert!(said.contains(part), "{said}");
        }
    }
}

#[test]
fn the_search_stays_in_the_app() {
    let app = Project::new("bounds");
    app.write("out/project/main.drip", "");
    app.write("inside/app.drip", "");
    app.write(".gitignore", "/generated/\n");
    for dir in [
        ".drip",
        "login/.copy",
        "release",
        "texts",
        "plugins/a",
        "native",
        "inside",
        "out/project",
        "generated",
    ] {
        app.write(&format!("{dir}/otp.drip"), "let = 1");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&app.0, app.0.join("loop")).unwrap();
        std::os::unix::fs::symlink("../common.drip", app.0.join("login/common.drip")).unwrap();
    }
    app.run("", &["check", "main.drip"], true);
    app.run("", &["check", "out/project/otp.drip"], false);
    app.write("repo/.git", "gitdir: elsewhere");
    app.write("repo/src/single.drip", "use common\n");
    assert!(
        app.run("repo/src", &["check", "single.drip"], false)
            .contains("E002")
    );
    app.write("repo/src/single.drip", "let n = 1\n");
    app.run("repo/src", &["check", "single.drip"], true);
}

#[test]
fn a_misspelt_use_finds_an_unreached_file() {
    let app = Project::new("fix");
    app.write("main.drip", "use weke\nfn main() -> int { weke.days() }\n");
    let said = app.run("", &["check", "main.drip"], false);
    assert!(
        said.contains("E002") && said.contains("use week") && said.contains("timetable/week.drip"),
        "{said}"
    );
    app.run("", &["fix", "main.drip"], true);
    assert_eq!(app.run("", &["run", "main.drip"], true), "7\n");
}

#[test]
fn a_nested_test_uses_the_settings_and_texts_at_the_top() {
    let app = Project::new("settings");
    let file = "timetable/week.drip";
    app.write("ui.txt", "wrong\n");
    app.write("sim.txt", "wrong\n");
    assert!(
        app.run("", &["check", "--ui", file], false)
            .contains("ui.txt:1")
    );
    assert!(app.run("", &["sim", file], false).contains("sim.txt:1"));
    app.write(file, "fn heading() -> text { tr(\"Week\") }\n");
    app.run("", &["texts", file, "hi"], true);
    assert!(
        fs::read_to_string(app.0.join("texts/hi.txt"))
            .unwrap()
            .contains("Week")
    );
}

/// `app.drip` has settings for a plugin that only another file uses.
#[test]
fn a_test_of_one_file_takes_the_settings_of_the_whole_app() {
    let app = Project::new("one_file");
    app.write(
        "plugins/lamp.drip",
        "pub settings {\n  /// How many\n  most: int = 3 from 1 to 9\n}\npub fn most() -> int { settings.most }\n",
    );
    app.write("app.drip", "settings lamp { most: 4 }\n");
    app.write("one.drip", "test \"one\" { check(1 == 1) }\n");
    app.run("", &["test", "one.drip"], true);
    app.write(
        "lit.drip",
        "use lamp\ntest \"four\" { check(lamp.most() == 4) }\n",
    );
    app.run("", &["test", "lit.drip"], true);
    // In a whole app, it's a mistake.
    app.write("main.drip", "fn main() { }\n");
    let said = app.run("", &["check", "main.drip"], false);
    assert!(said.contains("Unused plugin `lamp`"), "{said}");
}

#[test]
fn a_plugins_folder_starts_an_app_and_home_stops_the_search() {
    let app = Project::new("home");
    app.write("user/src/single.drip", "use common\n");
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(app.0.join("user/src"))
        .env("HOME", app.0.join("user"))
        .args(["check", "single.drip"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8(out.stdout).unwrap().contains("E002"));
    app.write("user/plugins/clock.drip", "");
    app.write("user/src/common.drip", "");
    app.run("user/src", &["check", "single.drip"], true);
    app.run("", &["check", "main.drip"], true);
}

#[test]
fn docs_in_a_repository_of_standalone_plugins() {
    let app = Project::new("library");
    fs::remove_file(app.0.join("main.drip")).unwrap();
    fs::remove_file(app.0.join("common.drip")).unwrap();
    app.write("plugins/clock.drip", "pub let hours = 24\n");
    app.write("fixtures/one/hidden.drip", "");
    app.write("fixtures/two/hidden.drip", "");
    app.run("", &["docs", "Error"], true);
    assert!(app.run("", &["docs", "clock"], true).contains("hours"));
    app.run("", &["check", "plugins/clock.drip"], true);
    app.run("", &["check", "timetable/week.drip"], false);
}

#[test]
fn drip_test_runs_all_files_of_an_app_with_folders() {
    let app = Project::new("test-all");
    // Unreached helper file with its own test, a nested plugin with a test, and a separate nested app.
    app.write("extra/math.drip", "test \"extra\" { check(2 + 2 == 4) }\n");
    app.write(
        "plugins/clock/clock.drip",
        "pub let hours = 24\ntest \"clock\" { check(hours == 24) }\n",
    );
    app.write("other/main.drip", "test \"other app\" { check(1 == 2) }\n");
    fs::create_dir_all(app.0.join("empty")).unwrap();

    // `.` runs every app file across folders, skipping plugins and nested apps.
    let all = app.run("", &["test", "."], true);
    assert!(
        all.contains("passed: days")
            && all.contains("passed: size")
            && all.contains("passed: extra")
            && !all.contains("clock")
            && !all.contains("other app")
            && all.contains("3 tests: 3 passed"),
        "{all}"
    );

    // A name filter still narrows across all folders.
    let one = app.run("", &["test", ".", "days"], true);
    assert!(
        one.contains("passed: days") && one.contains("1 test: 1 passed"),
        "{one}"
    );

    // A subfolder runs only files inside that subfolder, using the app root.
    let sub = app.run("", &["test", "timetable"], true);
    assert!(
        sub.contains("passed: days") && sub.contains("1 test: 1 passed"),
        "{sub}"
    );
    let inside = app.run("timetable", &["test", "."], true);
    assert!(
        inside.contains("passed: days") && inside.contains("1 test: 1 passed"),
        "{inside}"
    );
    let up = app.run("timetable", &["test", ".."], true);
    assert!(up.contains("3 tests: 3 passed"), "{up}");

    // `plugins` runs plugin tests, and an empty folder fails clearly.
    let plugins = app.run("", &["test", "plugins"], true);
    assert!(
        plugins.contains("passed: clock") && plugins.contains("1 test: 1 passed"),
        "{plugins}"
    );
    let empty = app.run("", &["test", "empty"], false);
    assert!(empty.contains("no `.drip` files"), "{empty}");

    // Duplicate module names still fail cleanly.
    app.write("spare/otp.drip", "");
    let dup = app.run("", &["test", "."], false);
    assert!(dup.contains("rename"), "{dup}");
}
