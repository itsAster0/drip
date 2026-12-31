//! `drip new`: the app that it makes is without a mistake, every plugin that it brings can be used, and nobody loses a file.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// An empty folder outside of any repository, because cargo's own one is in that of Drip.
fn place(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("drip-new-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn drip(folder: &Path, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let out = command.current_dir(folder).args(args).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code().unwrap(), said)
}

#[track_caller]
fn good(folder: &Path, args: &[&str]) -> String {
    let (code, said) = drip(folder, args);
    assert_eq!(code, 0, "{args:?}: {said}");
    said
}

/// All files below a folder, without those of git.
fn files(folder: &Path) -> Vec<PathBuf> {
    let mut all = vec![];
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && !path.ends_with(".git") {
            all.extend(files(&path));
        } else if path.is_file() {
            all.push(path);
        }
    }
    all.sort();
    all
}

const MANIFEST: &str = "android/AndroidManifest.xml";

#[test]
fn a_new_app_has_no_mistake() {
    let place = place("good");
    let said = good(&place, &["new", "my-app"]);
    assert!(
        said.starts_with("Made my-app: My app, com.example.my_app\n"),
        "{said}"
    );
    assert!(
        said.contains("\n  cd my-app\n") && said.contains("mise run apk"),
        "{said}"
    );
    let app = place.join("my-app");
    assert_eq!(
        good(&app, &["check", "main.drip"]),
        "1 file checked, no mistakes\n"
    );
    assert!(good(&app, &["test", "main.drip"]).ends_with("1 test: 1 passed\n"));
    let said = good(&app, &["check", "--ui", "main.drip"]);
    assert!(said.ends_with("nothing found\n"), "{said}");
    assert!(good(&app, &["show", "main.drip"]).contains("\"My app\""));
    let all = files(&app);
    for file in all
        .iter()
        .filter(|it| it.extension().is_some_and(|it| it == "drip"))
    {
        if !file.ends_with("plugin.drip") {
            assert_eq!(good(&app, &["fmt", "--check", file.to_str().unwrap()]), "");
        }
    }
    // Android and Kotlin want the same package, and nothing is left of the template's own names.
    let read = |name: &str| fs::read_to_string(app.join(name)).unwrap();
    assert!(read(MANIFEST).contains("package=\"com.example.my_app\""));
    assert!(read("android/Main.kt").starts_with("package com.example.my_app\n"));
    for file in &all {
        assert!(
            !fs::read_to_string(file)
                .unwrap()
                .contains("com.example.app"),
            "{file:?}"
        );
    }
    let commit = read("drip.commit");
    let commit = commit.trim();
    let (_, version) = drip(&app, &["--version"]);
    assert!(
        version.contains(commit) || commit == "origin/main",
        "{version}{commit}"
    );
    fs::remove_dir_all(place).unwrap();
}

/// Uses each plugin that comes along. A test below looks that none is missing here.
const USES: &str = r#"use http
use json
use lines
use pictures
needs Http("example.com")
needs Lines("example.com")
needs Pictures("example.com")

type Item { key id: int, name: text }

saved source items: [Item] = connected { to => follow(to) }
source logo: Image = Pictures.load("/logo.png")

fn fetch_items() -> [Item]! {
  let page = Http.get("/items") else fail
  let all: [Item] = json.decode(page.body) else fail
  return all
}

fn follow(to: Connected<[Item]>) -> nil! {
  return Lines.open("/changes") { line =>
    while true {
      Lines.next(line) else fail
      let new = fetch_items() else fail
      to.give(new)
    }
  }
}

screen Home() {
  column {
    page(items) { all => list(all) { it => text(it.name) } }
    page(logo) { it => image(it, "Logo", width: 40, height: 40) }
  }
}

fn main() { open(Home()) }
"#;

#[test]
fn every_plugin_of_a_new_app_can_be_used() {
    let place = place("plugins");
    good(&place, &["new", "app", "--package", "org.example.plugins"]);
    let app = place.join("app");
    fs::write(app.join("main.drip"), USES).unwrap();
    let said = good(&app, &["check", "main.drip"]);
    let plugins = app.join("plugins");
    let names: BTreeSet<String> = fs::read_dir(&plugins)
        .unwrap()
        .map(|it| {
            it.unwrap()
                .path()
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .into()
        })
        .collect();
    let count = names.len() + 1;
    assert_eq!(
        said,
        format!("{count} files checked, no mistakes\n"),
        "{names:?}"
    );

    // The build of the APK gets the code of all of them, and a manifest with what they need.
    good(&app, &["native", "main.drip", "out/native", MANIFEST]);
    let code = fs::read_to_string(app.join("out/native/kotlin/files")).unwrap();
    for file in files(&plugins) {
        if file.extension().is_some_and(|it| it == "kt") {
            let name = file.file_name().unwrap().to_str().unwrap();
            assert!(code.contains(name), "{name} isn't in\n{code}");
        }
    }
    good(&app, &["build", "main.drip", "out/app"]);
    let manifest = "out/native/AndroidManifest.xml";
    good(&app, &["release", "main.drip", manifest, "--try"]);
    fs::remove_dir_all(place).unwrap();
}

#[test]
fn a_folder_with_files_stays_as_it_is() {
    let place = place("full");
    fs::write(place.join("notes.txt"), "mine").unwrap();
    for folder in [".", "notes.txt", "notes.txt/app"] {
        let (code, said) = drip(&place, &["new", folder]);
        assert_eq!(code, 1, "{said}");
        assert_eq!(files(&place), [place.join("notes.txt")]);
    }
    // One that is empty is fine, also this one.
    let empty = place.join("My Garden 2");
    fs::create_dir(&empty).unwrap();
    let said = good(&empty, &["new", "."]);
    assert!(
        said.starts_with("Made .: My Garden 2, com.example.my_garden_2\n"),
        "{said}"
    );
    assert!(!said.contains("  cd "), "{said}");
    fs::remove_dir_all(place).unwrap();
}

#[test]
fn a_wrong_name_makes_nothing() {
    let place = place("wrong");
    for (option, value, why) in [
        ("--package", "app", "at least two parts"),
        ("--package", "com.my-app", "more than letters from a to z"),
        ("--package", "com.2go", "begins with a letter"),
        ("--package", "com.in.app", "a word of Java or Kotlin"),
        ("--name", " ", "at least one letter"),
    ] {
        let (code, said) = drip(&place, &["new", "app", option, value]);
        assert!(code == 2 && said.contains(why), "{value}: {said}");
    }
    assert!(files(&place).is_empty() && !place.join("app").exists());
    fs::remove_dir_all(place).unwrap();
}

/// No file may get larger than a few kB here, so that writing the largest one fails after others are there.
#[cfg(unix)]
#[test]
fn a_failure_in_the_middle_leaves_nothing() {
    let place = place("fails");
    let run = |folder: &str| {
        let script = "trap '' XFSZ; ulimit -f 12; exec \"$0\" new \"$1\"";
        let mut command = Command::new("sh");
        let command = command.args(["-c", script, env!("CARGO_BIN_EXE_drip"), folder]);
        let out = command.current_dir(&place).output().unwrap();
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.code(), Some(1), "{said}");
        assert!(said.starts_with(folder), "{said}");
    };
    run("some/where/app");
    assert!(!place.join("some").exists());
    fs::create_dir(place.join("empty")).unwrap();
    run("empty");
    assert_eq!(fs::read_dir(place.join("empty")).unwrap().count(), 0);
    fs::remove_dir_all(place).unwrap();
}

#[test]
fn git_never_sees_the_keys() {
    let git = |folder: &Path, args: &[&str]| {
        let out = Command::new("git")
            .current_dir(folder)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let place = place("git");
    good(&place, &["new", "app"]);
    let app = place.join("app");
    assert!(app.join(".git").is_dir());
    good(&app, &["keys", "main.drip", "--no-passphrase"]);
    assert!(app.join(".keys/release.pem").is_file());
    fs::write(app.join("app.apk"), "").unwrap();
    let seen = git(&app, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(
        seen.contains("?? main.drip") && seen.contains("?? drip.commit"),
        "{seen}"
    );
    assert!(!seen.contains(".keys") && !seen.contains(".apk"), "{seen}");
    // It has no commit, and an app in a repository gets none of its own.
    assert_eq!(git(&app, &["log", "--oneline"]), "");
    good(&app, &["new", "second"]);
    assert!(!app.join("second/.git").exists());
    fs::remove_dir_all(place).unwrap();
}
