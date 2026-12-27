//! The command line itself: its help, its colours, what Tab offers, and the hint for an older `drip`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

fn place(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("line-{name}"));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    for (name, text) in files {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    folder
}

fn drip(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let own = ["NO_COLOR", "CLICOLOR_FORCE", "CLICOLOR"];
    for name in own {
        command.env_remove(name);
    }
    command.current_dir(folder).args(args);
    command
}

fn texts(out: Output) -> (i32, String, String) {
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        out.status.code().unwrap(),
        text(out.stdout),
        text(out.stderr),
    )
}

fn run(folder: &Path, args: &[&str]) -> (i32, String, String) {
    texts(drip(folder, args).output().unwrap())
}

#[test]
fn help_is_there_for_everything() {
    let here = Path::new(".");
    let (code, out, overview) = run(here, &[]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(overview.lines().all(|it| it.len() <= 100), "{overview}");
    for args in [&["help"][..], &["--help"], &["-h"]] {
        assert_eq!(run(here, args), (0, overview.clone(), String::new()));
    }
    let commands = overview.lines().filter_map(|it| it.strip_prefix("  "));
    let commands: Vec<&str> = commands.filter_map(|it| it.split(' ').next()).collect();
    assert!(commands.len() > 25, "{commands:?}");
    for command in commands {
        let (code, page, _) = run(here, &["help", command]);
        assert_eq!(code, 0);
        assert!(page.contains(&format!("\nUsage: drip {command}")), "{page}");
        assert!(
            !page.contains("[default: usual]") && page.lines().all(|it| it.chars().count() <= 100),
            "{page}"
        );
        for flag in ["--help", "-h"] {
            assert_eq!(run(here, &[command, flag]).1, page);
        }
    }
    // It never goes to all phones and then to some, so it doesn't offer that.
    assert!(!run(here, &["help", "rollback"]).1.contains("--share"));
}

#[test]
fn a_mistake_in_a_command_names_the_nearest() {
    for (args, near) in [
        (&["tset", "a.drip"][..], "'test'"),
        (&["chanel"], "'channel'"),
        (&["help", "realease"], "'release'"),
        (&["check", "--jsn", "a.drip"], "'--json'"),
        (&["release", "a.drip", "b.xml", "--shar", "5"], "'--share'"),
    ] {
        let (code, out, said) = run(Path::new("."), args);
        assert_eq!((code, out.as_str()), (2, ""));
        let tip = said.lines().find(|it| it.starts_with("  tip: "));
        assert!(tip.is_some_and(|it| it.ends_with(near)), "{said}");
        assert!(said.lines().count() < 10, "{said}");
    }
}

const BAD: &str = "fn main() -> int { totl(2) }\n";

#[test]
fn colours_are_only_for_people() {
    let folder = place("colours", &[("a.drip", BAD)]);
    let plain = run(&folder, &["check", "a.drip"]);
    assert!(
        !plain.1.contains('\x1b') && plain.1.contains("E006"),
        "{}",
        plain.1
    );
    let forced = |args: &[&str], no_color: bool| {
        let mut command = drip(&folder, args);
        command.env("CLICOLOR_FORCE", "1");
        if no_color {
            command.env("NO_COLOR", "1");
        }
        texts(command.output().unwrap())
    };
    // The same words, with colours.
    let (_, colourful, _) = forced(&["check", "a.drip"], false);
    assert!(
        colourful.contains("\x1b[1m\x1b[31mE006\x1b[0m"),
        "{colourful:?}"
    );
    assert_eq!(
        anstream::adapter::strip_str(&colourful).to_string(),
        plain.1
    );
    assert_eq!(forced(&["check", "a.drip"], true), plain);
    // What programs read never has one.
    let json = run(&folder, &["check", "a.drip", "--json"]);
    assert_eq!(forced(&["check", "a.drip", "--json"], false), json);
    for args in [&["completions", "zsh"][..], &["__complete", "zsh", "drip "]] {
        assert!(!forced(args, false).1.contains('\x1b'));
    }
}

const APP: &str = "saved taps = 0
fn main() { }
test \"a tap counts\" { check(taps == 0) }
test \"it's 1:1 for $5\" { check(taps == 0) }
fn follow(on: bool) { Updates.join(if on { \"beta\" } else { nil }) }
";

/// What Tab offers at the end of a line, one for each line.
fn tab(folder: &Path, shell: &str, line: &str) -> String {
    let (code, out, err) = run(folder, &["__complete", shell, line]);
    assert_eq!((code, err.as_str()), (0, ""), "{line}");
    out
}

#[test]
fn tab_knows_the_project() {
    let folder = place(
        "tab",
        &[
            ("main.drip", APP),
            (
                "broken.drip",
                "test \"half\" { check(\ntest \"whole\" { }\n",
            ),
            ("notes.txt", ""),
            ("screens/stops.drip", ""),
            ("plugins/http.drip", ""),
            ("plugins/http_android/plugin.drip", ""),
            ("android/AndroidManifest.xml", ""),
            (
                "android/Main.kt",
                "Updates(this, server, channel = \"main\")",
            ),
        ],
    );
    let values = |line: &str| {
        let all = tab(&folder, "fish", line);
        let values = all
            .lines()
            .map(|it| it.split('\t').next().unwrap().to_string());
        values.collect::<Vec<_>>()
    };
    assert_eq!(values("drip te"), ["texts", "test"]);
    assert_eq!(
        values("drip check "),
        [
            "broken.drip",
            "main.drip",
            "android/",
            "plugins/",
            "screens/"
        ]
    );
    assert_eq!(
        values("drip check plugins/"),
        ["plugins/http.drip", "plugins/http_android/"]
    );
    assert_eq!(values("drip check plugins/http_android/"), [""; 0]);
    assert_eq!(
        values("drip native main.drip out android/"),
        ["android/AndroidManifest.xml"]
    );
    let tests = ["a tap counts", "it's 1:1 for $5"];
    for command in ["show", "profile", "sim", "look screen"] {
        assert_eq!(values(&format!("drip {command} main.drip ")), tests);
    }
    assert_eq!(
        values("drip test main.drip a"),
        ["a tap counts", "android/"]
    );
    assert_eq!(values("drip test . a"), ["a tap counts", "android/"]);
    assert_eq!(values("drip test main.drip \"a t"), ["a tap counts"]);
    assert_eq!(values("drip explain e04")[0], "e040");
    assert!(values("drip guide s").contains(&"switches".into()));
    // One that only has native code has nothing to say, and a file can be in any folder of the app.
    assert_eq!(values("drip docs http"), ["http"]);
    assert_eq!(values("drip docs st"), ["stops"]);
    assert_eq!(values("drip channel main.drip "), ["beta", "main"]);
    assert_eq!(values("drip check --u"), ["--ui"]);
    assert_eq!(
        values("drip build main.drip out --target android-a"),
        ["android-arm64", "android-arm32"]
    );
    // A shell reads this as text, so nothing may go wrong loudly.
    for line in [
        "",
        "drip nothing ",
        "drip show none.drip ",
        "drip show broken.drip ",
        "drip check none/",
        "drip \"",
        "drip \\",
    ] {
        tab(&folder, "zsh", line);
    }
    assert_eq!(
        run(&folder, &["__complete"]),
        (0, String::new(), String::new())
    );
    assert_eq!(run(&folder, &["__complete", "tcsh", "drip "]).1, "");
}

/// The script in a real shell. Zsh and fish are tried by hand, because not every computer has them.
#[test]
fn bash_gets_whole_words() {
    let folder = place("bash", &[("main.drip", APP), ("a b.drip", APP)]);
    let words = |line: &str, last: &str| {
        let script = r#"
            drip() { "$DRIP" "$@"; }; source <(drip completions bash)
            COMP_LINE=$1; COMP_POINT=${#COMP_LINE}
            _drip drip "$2" 2>&1; printf '%s\n' "${COMPREPLY[@]}""#;
        let mut command = Command::new("bash");
        command.args(["-c", script, "bash", line, last]);
        command
            .env("DRIP", env!("CARGO_BIN_EXE_drip"))
            .current_dir(&folder);
        texts(command.output().unwrap()).1
    };
    assert_eq!(words("drip check a", "a"), "a\\ b.drip\n");
    assert_eq!(
        words("drip show main.drip a\\ t", "a\\ t"),
        "a\\ tap\\ counts\n"
    );
    assert_eq!(words("drip show main.drip \"a t", "a t"), "a tap counts\n");
    assert_eq!(
        words("drip show main.drip it", "it"),
        "it\\'s\\ 1:1\\ for\\ \\$5\n"
    );
    // Bash begins a new word after `:`, and replaces only that.
    assert_eq!(
        words("drip show main.drip it\\'s\\ 1:", ""),
        "1\\ for\\ \\$5\n"
    );
}

#[test]
fn a_hint_has_a_reason() {
    let new = "gadget Clock { }\n";
    let good = "fn main() { }\n";
    let other = "0123456789abcdef0123456789abcdef01234567\n";
    let folder = place(
        "older",
        &[
            ("new.drip", new),
            ("typo.drip", "scren Home() { }\n"),
            ("inside.drip", "print(\"a\")\n"),
            ("other/drip.commit", other),
            ("other/mise.toml", "[tasks.drip-install]\n"),
            ("other/app/good.drip", good),
            ("other/app/new.drip", new),
            ("main/drip.commit", "origin/main\n"),
            ("main/good.drip", good),
        ],
    );
    let says = |file: &str| run(&folder, &["check", file]).2;
    let said = says("new.drip");
    assert!(said.contains("doesn't know the word `gadget`"), "{said}");
    for none in ["typo.drip", "inside.drip", "main/good.drip"] {
        assert_eq!(says(none), "", "{none}");
    }
    let (_, version, _) = run(&folder, &["--version"]);
    if version.contains("built without git") {
        return;
    }
    for file in ["other/app/good.drip", "other/app/new.drip"] {
        let said = says(file);
        assert!(said.contains("wants 01234567 in drip.commit"), "{said}");
        assert!(said.contains("run `mise run drip-install` in "), "{said}");
        assert_eq!(said.matches("Fix:").count(), 1, "{said}");
    }
    // Neither a program that reads JSON nor Tab gets it.
    assert_eq!(
        run(&folder, &["check", "--json", "other/app/good.drip"]).2,
        ""
    );
    let commit = version.split(['(', ',']).nth(1).unwrap();
    fs::write(folder.join("other/drip.commit"), commit).unwrap();
    assert_eq!(says("other/app/good.drip"), "");
    // The same commit has the same words, so this one is a mistake.
    assert_eq!(says("other/app/new.drip"), "");
}

#[test]
fn drip_test_takes_a_part_of_a_name() {
    let folder = place("names", &[("main.drip", APP)]);
    let (code, out, _) = run(&folder, &["test", "main.drip", "tap"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "passed: a tap counts\n1 test: 1 passed\n")
    );
    let (code, out, err) = run(&folder, &["test", "main.drip", "nobody"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "No test has \"nobody\" in its name. There are:\n  a tap counts\n  it's 1:1 for $5\n"
    );
    assert_eq!(run(&folder, &["test", "tap"]).0, 1);
}
