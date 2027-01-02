//! End-to-end tests for `drip plugin` (`list`, `add`, `status`, `sync`), `drip new` integration,
//! legacy git detection, collisions, symlinks, atomicity, colours, completion, and copies of samples.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

fn temp_dir(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("drip-plugin-cmd-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn drip_cmd(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_drip"));
    for k in ["NO_COLOR", "CLICOLOR_FORCE", "CLICOLOR"] {
        cmd.env_remove(k);
    }
    cmd.current_dir(dir).args(args);
    cmd
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out: Output = drip_cmd(dir, args).output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[track_caller]
fn good(dir: &Path, args: &[&str]) -> String {
    let (code, out, err) = run(dir, args);
    assert_eq!(code, 0, "{args:?} failed:\nstdout:\n{out}\nstderr:\n{err}");
    out
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".DS_Store" || name == ".git" || name == "out" || name == ".keys" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            copy_dir_all(&from, &to);
        } else if from.is_file() {
            fs::copy(&from, &to).unwrap();
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn list_add_dependencies_requirements_and_status() {
    let dir = temp_dir("add-status");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();

    // Bare `drip plugin` lists all shipped plugins.
    let list = good(&dir, &["plugin"]);
    for name in [
        "http",
        "json",
        "table",
        "background",
        "outbox",
        "pdf",
        "switches",
        "counts",
        "place",
    ] {
        assert!(
            list.contains(&format!("  {name} ")),
            "{name} missing:\n{list}"
        );
    }

    // `--try` previews `http` without writing anything.
    let preview = good(&dir, &["plugin", "add", "http", "--try"]);
    assert!(
        preview.contains("Would add: http, lines, pictures"),
        "{preview}"
    );
    assert!(preview.contains("Needs a new APK"), "{preview}");
    assert!(preview.contains("This was only a try"), "{preview}");
    assert!(!dir.join("plugins").exists());
    assert!(!dir.join("drip.plugins").exists());

    // `drip plugin add http` copies http, http_android, lines, pictures and reports requirements.
    let added = good(&dir, &["plugin", "add", "http"]);
    assert!(added.contains("Added http, lines, pictures"), "{added}");
    assert!(added.contains("needs Http(\"example.com\")"), "{added}");
    assert!(added.contains("android.permission.INTERNET"), "{added}");
    assert!(added.contains("Needs a new APK"), "{added}");
    assert!(dir.join("plugins/http.drip").is_file());
    assert!(
        dir.join("plugins/http_android/native/HttpAnswer.kt")
            .is_file()
    );
    assert!(dir.join("plugins/lines.drip").is_file());
    assert!(dir.join("plugins/pictures.drip").is_file());
    assert!(dir.join("drip.plugins").is_file());

    // `drip plugin add table` brings table, table_android, table_pretend AND dependency json.
    let added_table = good(&dir, &["plugin", "add", "table"]);
    assert!(added_table.contains("json"), "{added_table}");
    assert!(dir.join("plugins/table.drip").is_file());
    assert!(
        dir.join("plugins/table_android/native/TableAnswer.kt")
            .is_file()
    );
    assert!(dir.join("plugins/table_pretend.drip").is_file());
    assert!(dir.join("plugins/json.drip").is_file());

    // `drip plugin add outbox` brings background and background_android.
    good(&dir, &["plugin", "add", "outbox"]);
    assert!(dir.join("plugins/outbox.drip").is_file());
    assert!(dir.join("plugins/background.drip").is_file());
    assert!(
        dir.join("plugins/background_android/native/JobsAnswer.kt")
            .is_file()
    );

    // Adding a companion or typo gives helpful guidance.
    let (code, _, err) = run(&dir, &["plugin", "add", "http_android"]);
    assert_eq!(code, 1);
    assert!(err.contains("is part of `http`"), "{err}");
    let (code, _, err) = run(&dir, &["plugin", "add", "htpp"]);
    assert_eq!(code, 1);
    assert!(err.contains("did you mean `http`"), "{err}");

    // Status shows everything `same`, and custom plugin as `own`.
    fs::write(
        dir.join("plugins/custom.drip"),
        "pub fn hi() -> int { 1 }\n",
    )
    .unwrap();
    let st = good(&dir, &["plugin", "status"]);
    assert!(st.contains("http") && st.contains("same"), "{st}");
    assert!(st.contains("custom") && st.contains("own"), "{st}");

    // Running from a subdirectory finds the app root cleanly.
    fs::create_dir_all(dir.join("screens")).unwrap();
    let sub_st = good(&dir.join("screens"), &["plugin", "status", "http"]);
    assert!(
        sub_st.contains("http") && sub_st.contains("same"),
        "{sub_st}"
    );

    // Editing a plugin file flips its status to `changed`, and `sync --yes` leaves it untouched.
    let edited = format!(
        "{}// app tweak\n",
        fs::read_to_string(dir.join("plugins/json.drip")).unwrap()
    );
    fs::write(dir.join("plugins/json.drip"), &edited).unwrap();
    let st = good(&dir, &["plugin", "status", "json"]);
    assert!(
        st.contains("changed") && st.contains("plugins/json.drip"),
        "{st}"
    );
    let synced = good(&dir, &["plugin", "sync", "json", "--yes"]);
    assert!(synced.contains("Keeping `json` as-is"), "{synced}");
    assert_eq!(
        fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
        edited
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Whoever copies one into an app has a check of the format there. `plugin.drip` is no script.
#[test]
fn every_plugin_is_formatted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let mut files = vec![];
    let mut folders = vec![root];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|it| it == "drip")
                && path.file_name().is_some_and(|it| it != "plugin.drip")
            {
                files.push(path);
            }
        }
    }
    assert!(files.len() > 20, "{files:?}");
    let done = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args(["fmt", "--check"])
        .args(&files)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    );
}

#[test]
fn older_and_both_via_record_and_sync_flags() {
    let dir = temp_dir("older-both");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "json", "http"]);

    // Simulate that `json` was copied from an older Drip (change both disk & recorded base hash to an older file).
    let old_json = "// older json\n";
    let old_hash = drip_engine::release::sha256(old_json.as_bytes()).to_string();
    fs::write(dir.join("plugins/json.drip"), old_json).unwrap();
    let rec = fs::read_to_string(dir.join("drip.plugins")).unwrap();
    let mut new_rec = String::new();
    for line in rec.lines() {
        if line.trim_start().starts_with("json.drip ") {
            new_rec.push_str(&format!("  json.drip {old_hash}\n"));
        } else {
            new_rec.push_str(line);
            new_rec.push('\n');
        }
    }
    fs::write(dir.join("drip.plugins"), &new_rec).unwrap();

    // Status sees `json` as `older`.
    let st = good(&dir, &["plugin", "status", "json"]);
    assert!(st.contains("older"), "{st}");

    // `sync --try` previews pure-Drip update without writing.
    let preview = good(&dir, &["plugin", "sync", "json", "--try"]);
    assert!(
        preview.contains("No native plugin files changed")
            && preview.contains("drip release --try"),
        "{preview}"
    );
    assert!(preview.contains("This was only a try"), "{preview}");
    assert_eq!(
        fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
        old_json
    );

    // `sync` without `--yes` in non-TTY stops cleanly.
    let (code, _, err) = run(&dir, &["plugin", "sync", "json"]);
    assert_eq!(code, 1);
    assert!(err.contains("add `--yes`"), "{err}");

    // `sync --yes` updates `json` cleanly.
    let out = good(&dir, &["plugin", "sync", "json", "--yes"]);
    assert!(out.contains("Synced json"), "{out}");
    assert_eq!(
        fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
        include_str!("../../../plugins/json.drip")
    );

    // Now simulate `both` on `http` (base hash is fake old hash, disk has app edit, Drip has current).
    fs::write(dir.join("plugins/http.drip"), "// app custom http\n").unwrap();
    let rec = fs::read_to_string(dir.join("drip.plugins")).unwrap();
    let mut edited_rec = String::new();
    for line in rec.lines() {
        if line.trim_start().starts_with("http.drip ") {
            edited_rec.push_str(&format!("  http.drip {old_hash}\n"));
        } else {
            edited_rec.push_str(line);
            edited_rec.push('\n');
        }
    }
    fs::write(dir.join("drip.plugins"), edited_rec).unwrap();
    let st = good(&dir, &["plugin", "status", "http"]);
    assert!(st.contains("both"), "{st}");
    let (code, _, err) = run(&dir, &["plugin", "sync", "http", "--yes"]);
    assert_eq!(code, 1);
    assert!(err.contains("Refusing to overwrite"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.join("plugins/http.drip")).unwrap(),
        "// app custom http\n"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn untracked_copies_prove_origin_from_git_or_say_unknown_honestly() {
    // 1. Without any Drip git checkout, an untracked modified copy must say `unknown` and never guess.
    let plain = temp_dir("untracked-unknown");
    fs::create_dir_all(plain.join("plugins")).unwrap();
    fs::write(plain.join("main.drip"), "fn main() { }\n").unwrap();
    fs::write(
        plain.join("plugins/json.drip"),
        "// hand copied mystery version\n",
    )
    .unwrap();

    let st = good(&plain, &["plugin", "status"]);
    assert!(st.contains("unknown"), "{st}");
    assert!(st.contains("origin cannot be proven"), "{st}");
    // `sync --yes` refuses to overwrite an unknown copy.
    let (code, _, err) = run(&plain, &["plugin", "sync", "--yes"]);
    assert_eq!(code, 1);
    assert!(err.contains("Refusing to overwrite"), "{err}");
    assert_eq!(
        fs::read_to_string(plain.join("plugins/json.drip")).unwrap(),
        "// hand copied mystery version\n"
    );

    // 2. With a local `.drip` git checkout that contains the older version, `status` proves `older`!
    let with_git = temp_dir("untracked-git");
    fs::create_dir_all(with_git.join("plugins")).unwrap();
    fs::write(with_git.join("main.drip"), "fn main() { }\n").unwrap();

    let dot_drip = with_git.join(".drip");
    fs::create_dir_all(dot_drip.join("crates/drip")).unwrap();
    fs::create_dir_all(dot_drip.join("plugins")).unwrap();
    fs::write(
        dot_drip.join("crates/drip/Cargo.toml"),
        "[package]\nname = \"drip\"\n",
    )
    .unwrap();
    let old_json = "// json from old drip commit\n";
    fs::write(dot_drip.join("plugins/json.drip"), old_json).unwrap();
    git(&dot_drip, &["init", "--quiet"]);
    git(&dot_drip, &["config", "user.name", "Test"]);
    git(&dot_drip, &["config", "user.email", "test@example.com"]);
    git(&dot_drip, &["add", "."]);
    git(&dot_drip, &["commit", "--quiet", "-m", "old drip"]);
    let old_commit = git(&dot_drip, &["rev-parse", "HEAD"]);
    fs::write(
        dot_drip.join("plugins/json.drip"),
        include_str!("../../../plugins/json.drip"),
    )
    .unwrap();
    git(&dot_drip, &["add", "."]);
    git(&dot_drip, &["commit", "--quiet", "-m", "new drip"]);

    // Hand-copy the old json.drip into the app without `drip.plugins`.
    fs::write(with_git.join("plugins/json.drip"), old_json).unwrap();
    let st = good(&with_git, &["plugin", "status"]);
    assert!(st.contains("older"), "{st}");
    assert!(st.contains(&old_commit[..8]), "{st}");

    // And if the app itself committed that old copy in git and then edited it, `status` proves `both`!
    git(&with_git, &["init", "--quiet"]);
    git(&with_git, &["config", "user.name", "Test"]);
    git(&with_git, &["config", "user.email", "test@example.com"]);
    git(&with_git, &["add", "main.drip", "plugins/json.drip"]);
    git(
        &with_git,
        &["commit", "--quiet", "-m", "copied from old drip"],
    );
    fs::write(
        with_git.join("plugins/json.drip"),
        "// json from old drip commit\n// app edit\n",
    )
    .unwrap();

    let st2 = good(&with_git, &["plugin", "status"]);
    assert!(st2.contains("both"), "{st2}");
    assert!(st2.contains(&old_commit[..8]), "{st2}");

    let _ = fs::remove_dir_all(&plain);
    let _ = fs::remove_dir_all(&with_git);
}

#[test]
fn collisions_symlinks_traversal_and_drip_commit_warning() {
    // 1. App file with the same name as a plugin is refused.
    let dir = temp_dir("safety");
    fs::create_dir_all(dir.join("screens")).unwrap();
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    fs::write(
        dir.join("screens/http.drip"),
        "pub fn mine() -> int { 1 }\n",
    )
    .unwrap();
    let (code, _, err) = run(&dir, &["plugin", "add", "http"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("screens/http.drip") && err.contains("hides"),
        "{err}"
    );
    assert!(!dir.join("plugins").exists());
    fs::remove_file(dir.join("screens/http.drip")).unwrap();

    // 2. Existing untracked differing plugin file is refused by `add`.
    fs::create_dir_all(dir.join("plugins")).unwrap();
    fs::write(dir.join("plugins/json.drip"), "// my own json\n").unwrap();
    let (code, _, err) = run(&dir, &["plugin", "add", "json"]);
    assert_eq!(code, 1);
    assert!(err.contains("untracked files that differ"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.join("plugins/json.drip")).unwrap(),
        "// my own json\n"
    );
    fs::remove_file(dir.join("plugins/json.drip")).unwrap();

    // 3. Invalid plugin names and path traversal in `drip.plugins` are refused.
    let (code, _, err) = run(&dir, &["plugin", "add", "../escape"]);
    assert_eq!(code, 1);
    assert!(err.contains("not a valid plugin name"), "{err}");

    let fake_hash = "0".repeat(64);
    fs::write(
        dir.join("drip.plugins"),
        format!("version 1\nplugin json unknown\n  ../main.drip {fake_hash}\n"),
    )
    .unwrap();
    let (code, _, err) = run(&dir, &["plugin", "status"]);
    assert_eq!(code, 1);
    assert!(err.contains("outside"), "{err}");
    fs::remove_file(dir.join("drip.plugins")).unwrap();

    // 4. Symlinks are refused everywhere (plugins/, drip.plugins, and inside a plugin folder).
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = temp_dir("outside");
        fs::write(outside.join("secret.txt"), "top secret").unwrap();

        // Symlinked `drip.plugins`
        symlink(outside.join("secret.txt"), dir.join("drip.plugins")).unwrap();
        let (code, _, err) = run(&dir, &["plugin", "status"]);
        assert_eq!(code, 1);
        assert!(err.contains("symlink"), "{err}");
        fs::remove_file(dir.join("drip.plugins")).unwrap();

        // Symlinked `plugins/`
        fs::remove_dir_all(dir.join("plugins")).unwrap();
        symlink(&outside, dir.join("plugins")).unwrap();
        let (code, _, err) = run(&dir, &["plugin", "add", "json"]);
        assert_eq!(code, 1);
        assert!(err.contains("symlink"), "{err}");
        fs::remove_file(dir.join("plugins")).unwrap();

        // Symlink inside a plugin folder
        good(&dir, &["plugin", "add", "http"]);
        symlink(
            outside.join("secret.txt"),
            dir.join("plugins/http_android/native/link.kt"),
        )
        .unwrap();
        let (code, _, err) = run(&dir, &["plugin", "status"]);
        assert_eq!(code, 1);
        assert!(err.contains("symlink"), "{err}");
        fs::remove_file(dir.join("plugins/http_android/native/link.kt")).unwrap();

        let _ = fs::remove_dir_all(&outside);
    }

    // 5. `drip.commit` mismatch prints a warning when built from git.
    let (_, version, _) = run(&dir, &["--version"]);
    if !version.contains("built without git") {
        fs::write(
            dir.join("drip.commit"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        let st = good(&dir, &["plugin", "status"]);
        assert!(st.contains("warning:") && st.contains("01234567"), "{st}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_failure_mid_write_leaves_nothing_half_written() {
    let dir = temp_dir("atomic");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    // `form.drip` is ~30 KB, so `ulimit -f 12` (~6 KB) forces EFBIG mid-write.
    let script = "trap '' XFSZ; ulimit -f 12; exec \"$0\" plugin add form";
    let out = Command::new("sh")
        .args(["-c", script, env!("CARGO_BIN_EXE_drip")])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(!dir.join("plugins").exists(), "plugins/ should not exist");
    assert!(
        !dir.join("drip.plugins").exists(),
        "drip.plugins should not exist"
    );
    // No temp staging directory left behind.
    let left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["main.drip"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn drip_new_uses_plugin_system_and_completions_and_colours_work() {
    let place = temp_dir("new-and-cli");
    good(&place, &["new", "my-app"]);
    let app = place.join("my-app");
    assert!(app.join("drip.plugins").is_file());

    let st = good(&app, &["plugin", "status"]);
    for name in ["http", "json", "lines", "pictures"] {
        assert!(st.contains(name) && st.contains("same"), "{name} in:\n{st}");
    }

    // Colours preserve every word.
    let plain = good(&app, &["plugin", "status"]);
    let mut cmd = drip_cmd(&app, &["plugin", "status"]);
    cmd.env("CLICOLOR_FORCE", "1");
    let coloured = String::from_utf8(cmd.output().unwrap().stdout).unwrap();
    assert!(
        coloured.contains('\x1b'),
        "expected ANSI colours:\n{coloured:?}"
    );
    assert_eq!(anstream::adapter::strip_str(&coloured).to_string(), plain);

    // Help works for `plugin` and every nested subcommand.
    for sub in ["add", "status", "sync"] {
        let help = good(&app, &["plugin", sub, "--help"]);
        assert!(
            help.contains(&format!("Usage: drip plugin {sub}")),
            "{help}"
        );
        assert_eq!(good(&app, &["plugin", sub, "-h"]), help);
    }

    // Tab completion offers subcommands, catalog plugins, and installed plugins.
    let subs = good(&app, &["__complete", "fish", "drip plugin "]);
    for sub in ["add", "status", "sync"] {
        assert!(subs.contains(&format!("{sub}\t")), "{subs}");
    }
    let add_tab = good(&app, &["__complete", "fish", "drip plugin add ta"]);
    assert!(add_tab.contains("table\t"), "{add_tab}");
    let sync_tab = good(&app, &["__complete", "fish", "drip plugin sync h"]);
    assert!(sync_tab.contains("http\t"), "{sync_tab}");

    let _ = fs::remove_dir_all(&place);
}

#[test]
fn works_on_copies_of_all_samples() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = temp_dir("sample-copies");
    for (sample, main_file) in [
        ("news", "main.drip"),
        ("phone", "main.drip"),
        ("shop", "main.drip"),
        ("trial", "speed.drip"),
        ("weather", "main.drip"),
    ] {
        let copy = scratch.join(sample);
        copy_dir_all(&repo.join("samples").join(sample), &copy);

        // Before `drip.plugins` exists, every copied plugin matches this Drip byte-for-byte.
        let st = good(&copy, &["plugin", "status"]);
        assert!(st.contains("same"), "{sample} status:\n{st}");
        assert!(
            !st.contains("unknown") && !st.contains("older"),
            "{sample} status:\n{st}"
        );

        // `drip plugin sync --yes` records them in `drip.plugins` without altering any plugin file.
        good(&copy, &["plugin", "sync", "--yes"]);
        assert!(copy.join("drip.plugins").is_file());
        let st2 = good(&copy, &["plugin", "status"]);
        assert!(!st2.contains("not recorded"), "{sample} after sync:\n{st2}");

        // The copied sample still checks and passes its tests cleanly.
        good(&copy, &["check", main_file]);
        good(&copy, &["test", main_file]);
    }
    let _ = fs::remove_dir_all(&scratch);
}

#[test]
fn deleted_plugin_can_be_readded_forgotten_or_restored_as_dependency() {
    let dir = temp_dir("gone-plugin");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "json"]);

    // User deletes all files of `json` by hand while `drip.plugins` still lists it.
    fs::remove_file(dir.join("plugins/json.drip")).unwrap();
    let st = good(&dir, &["plugin", "status"]);
    assert!(st.contains("json") && st.contains("gone"), "{st}");

    // `add` restores it cleanly.
    good(&dir, &["plugin", "add", "json"]);
    assert!(dir.join("plugins/json.drip").is_file());
    assert!(good(&dir, &["plugin", "status", "json"]).contains("same"));

    // Delete again and run `sync --yes`: nothing else depends on `json`, so `drip.plugins` drops it.
    fs::remove_file(dir.join("plugins/json.drip")).unwrap();
    let out = good(&dir, &["plugin", "sync", "--yes"]);
    assert!(out.contains("Remove `json` from drip.plugins"), "{out}");
    assert!(
        !fs::read_to_string(dir.join("drip.plugins"))
            .unwrap()
            .contains("plugin json")
    );

    // Install `table` (which depends on `json`), then delete `plugins/json.drip`: `sync` restores it as a missing dependency!
    good(&dir, &["plugin", "add", "table"]);
    fs::remove_file(dir.join("plugins/json.drip")).unwrap();
    let out = good(&dir, &["plugin", "sync", "--yes"]);
    assert!(out.contains("Add missing dependency `json`"), "{out}");
    assert!(dir.join("plugins/json.drip").is_file());
    assert!(good(&dir, &["plugin", "status", "json"]).contains("same"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn halfway_killed_add_finishes_cleanly_and_non_app_dir_is_refused() {
    // 1. Halfway-killed `add`: `plugins/http.drip` exists matching Drip, rest missing, no `drip.plugins`.
    let dir = temp_dir("halfway-add");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    fs::create_dir_all(dir.join("plugins")).unwrap();
    fs::write(
        dir.join("plugins/http.drip"),
        include_str!("../../../plugins/http.drip"),
    )
    .unwrap();
    let st = good(&dir, &["plugin", "status"]);
    assert!(st.contains("incomplete copy"), "{st}");
    good(&dir, &["plugin", "add", "http"]);
    assert!(
        dir.join("plugins/http_android/native/HttpAnswer.kt")
            .is_file()
    );
    assert!(dir.join("plugins/lines.drip").is_file());
    assert!(dir.join("plugins/pictures.drip").is_file());
    assert!(good(&dir, &["plugin", "status", "http"]).contains("same"));
    let _ = fs::remove_dir_all(&dir);

    // 2. `drip plugin add` outside any app folder is refused (even if a bare `plugins/` dir exists).
    let non_app = temp_dir("non-app");
    let (code, _, err) = run(&non_app, &["plugin", "add", "json"]);
    assert_eq!(code, 1);
    assert!(err.contains("Not inside a Drip app"), "{err}");
    assert!(!non_app.join("plugins").exists());

    fs::create_dir_all(non_app.join("plugins")).unwrap();
    let (code, _, err) = run(&non_app, &["plugin", "add", "json"]);
    assert_eq!(code, 1);
    assert!(err.contains("Not inside a Drip app"), "{err}");
    assert!(!non_app.join("plugins/json.drip").exists());
    let _ = fs::remove_dir_all(&non_app);
}

#[test]
fn status_with_many_untracked_plugins_and_tab_completion_stay_fast() {
    let dir = temp_dir("fast-untracked");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    fs::create_dir_all(dir.join("plugins")).unwrap();

    // Build a local `.drip` git repo with 15 plugins across two commits.
    let dot_drip = dir.join(".drip");
    fs::create_dir_all(dot_drip.join("crates/drip")).unwrap();
    fs::create_dir_all(dot_drip.join("plugins")).unwrap();
    fs::write(
        dot_drip.join("crates/drip/Cargo.toml"),
        "[package]\nname = \"drip\"\n",
    )
    .unwrap();
    let names = [
        "background",
        "counts",
        "design",
        "downloads",
        "edit",
        "form",
        "frames",
        "html",
        "http",
        "json",
        "lines",
        "links",
        "notices",
        "outbox",
        "place",
    ];
    for name in names {
        let old = format!("// old {name}\n");
        fs::write(dot_drip.join(format!("plugins/{name}.drip")), &old).unwrap();
        fs::write(dir.join(format!("plugins/{name}.drip")), &old).unwrap();
    }
    git(&dot_drip, &["init", "--quiet"]);
    git(&dot_drip, &["config", "user.name", "Test"]);
    git(&dot_drip, &["config", "user.email", "test@example.com"]);
    git(&dot_drip, &["add", "."]);
    git(&dot_drip, &["commit", "--quiet", "-m", "v1"]);
    let old_commit = git(&dot_drip, &["rev-parse", "HEAD"]);
    for n in 2..=12 {
        fs::write(
            dot_drip.join("plugins/json.drip"),
            format!("// json v{n}\n"),
        )
        .unwrap();
        git(&dot_drip, &["add", "."]);
        git(&dot_drip, &["commit", "--quiet", "-m", &format!("v{n}")]);
    }

    let start = std::time::Instant::now();
    let st = good(&dir, &["plugin", "status"]);
    let elapsed = start.elapsed();
    for name in names {
        assert!(st.contains(name), "{name} missing:\n{st}");
    }
    assert!(st.contains(&old_commit[..8]), "{st}");
    assert!(
        elapsed.as_secs_f64() < 1.0,
        "15 untracked plugins took {:.2}s",
        elapsed.as_secs_f64()
    );

    // Tab completion never invokes git: passes even with PATH empty (no `git` binary).
    let mut cmd = drip_cmd(&dir, &["__complete", "fish", "drip plugin status j"]);
    cmd.env("PATH", "");
    let out = cmd.output().unwrap();
    assert!(out.status.success());
    let tab = String::from_utf8(out.stdout).unwrap();
    assert!(tab.contains("json\t"), "{tab}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clipboard_on_the_phone_and_in_tests() {
    let dir = temp_dir("clipboard");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    assert!(good(&dir, &["plugin"]).contains("clipboard"));
    good(&dir, &["plugin", "add", "clipboard"]);
    let native = || {
        good(&dir, &["native", "main.drip", "out"]);
        fs::read_to_string(dir.join("out/kotlin/files")).unwrap()
    };
    assert!(!native().contains("OsAnswer"));
    fs::write(
        dir.join("main.drip"),
        format!(
            "use clipboard\n{home}
             test \"paste\" {{
               let before = Clipboard.read() else fail
               check(before == nil)
               let tell = Clipboard.copy(\"hi\", secret: true) else fail
               check(tell)
               let after = Clipboard.read() else fail
               check(after == \"hi\")
             }}"
        ),
    )
    .unwrap();
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
    assert!(native().contains("OsAnswer.kt"));
}

#[test]
fn apps_open_only_when_used() {
    let dir = temp_dir("apps");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    assert!(good(&dir, &["plugin"]).contains("apps"));
    good(&dir, &["plugin", "add", "apps"]);
    let native = || {
        good(&dir, &["native", "main.drip", "out"]);
        fs::read_to_string(dir.join("out/kotlin/files")).unwrap()
    };
    assert!(!native().contains("OsAnswer"));
    fs::write(
        dir.join("main.drip"),
        format!(
            "use apps\n{home}
             test \"other apps\" {{
               Apps.browser(\"https://in.example\") else fail
               Apps.mail(\"hi@in.example\", \"Hi\", \"Meet me\") else fail
               Apps.dial(\"5550100\") else fail
               Apps.map(\"City Hall\") else fail
               check(calls(Apps.map) == 1)
             }}"
        ),
    )
    .unwrap();
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
    assert!(native().contains("OsAnswer.kt"));
    let manifest = fs::read_to_string(dir.join("out/AndroidManifest.xml")).unwrap();
    assert!(!manifest.contains("CALL_PHONE") && !manifest.contains("QUERY_ALL_PACKAGES"));
}

#[test]
fn sensors_test_answers_and_ships_only_when_used() {
    let dir = temp_dir("sensors");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    assert!(good(&dir, &["plugin"]).contains("sensors"));
    let added = good(&dir, &["plugin", "add", "sensors"]);
    assert!(added.contains("ACTIVITY_RECOGNITION"), "{added}");
    assert!(dir.join("plugins/sensors_android/plugin.drip").is_file());
    let native = |source: &str| {
        fs::write(dir.join("main.drip"), source).unwrap();
        good(&dir, &["native", "main.drip", "out"]);
        fs::read_to_string(dir.join("out/kotlin/files")).unwrap()
    };
    assert!(!native(home).contains("SensorsAnswer"));
    let app = r#"use sensors
state lux = 0.0
state covered = false
state hpa = 0.0
state roll = 0.0
state pitch = 0.0
state shakes = 0
state bearing = 0.0
state count = 0
screen Home() {
  on Sensors.light { v => lux = v }
  on Sensors.near { v => covered = v }
  on Sensors.pressure { v => hpa = v }
  on Sensors.roll { r => roll = r }
  on Sensors.pitch { p => pitch = p }
  on Sensors.shaken { shakes += 1 }
  on Sensors.heading { d => bearing = d }
  on Sensors.steps { s => count += s.count }
  text("Hi")
}
fn main() { open(Home()) }
test "sensors stand-in and events" {
  check(!Sensors.has(.Light) && !Sensors.has(.Tilt) && !Sensors.has(.Shake) && !Sensors.has(.Heading) && !Sensors.has(.Near) && !Sensors.has(.Pressure) && !Sensors.has(.Steps))
  check(Sensors.total_steps() == nil)
  answer(Sensors.has, true)
  check(Sensors.has(.Light) && Sensors.has(.Steps))
  let total = sensors.StepTotal { count: 42, since: Clock.now() }
  answer(Sensors.total_steps, total)
  check(Sensors.total_steps() == total)
  open(Home())
  happen(Sensors.light, 80.0)
  happen(Sensors.near, true)
  happen(Sensors.pressure, 1012.5)
  happen(Sensors.roll, 12.5)
  happen(Sensors.pitch, -4.0)
  happen(Sensors.shaken)
  happen(Sensors.heading, 180.5)
  happen(Sensors.steps, sensors.Steps { count: 3, at: Clock.now() })
  check(lux == 80.0 && covered && hpa == 1012.5 && roll == 12.5 && pitch == -4.0 && shakes == 1 && bearing == 180.5 && count == 3)
}"#;
    let files = native(app);
    assert!(files.contains("SensorsAnswer.kt"), "{files}");
    let plugins_kt = fs::read_to_string(dir.join("out/kotlin/Plugins.kt")).unwrap();
    assert!(
        !plugins_kt.contains("ACTIVITY_RECOGNITION"),
        "apps without allow_steps must not prompt for ACTIVITY_RECOGNITION:\n{plugins_kt}"
    );
    let plain_manifest = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.example.sensors\">\n  <application />\n</manifest>\n";
    fs::write(dir.join("AndroidManifest.xml"), plain_manifest).unwrap();
    good(&dir, &["keys", "main.drip", "--no-passphrase"]);
    good(
        &dir,
        &["release", "main.drip", "AndroidManifest.xml", "--try"],
    );
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);

    // Calling Sensors.allow_steps() requires ACTIVITY_RECOGNITION in the manifest and fails .Denied in tests by default.
    let with_steps = format!(
        "{}\nfn ask_steps() -> bool {{\n  Sensors.allow_steps() else {{ return false }}\n  return true\n}}\ntest \"steps grant defaults to denied\" {{\n  check(!ask_steps())\n  answer(Sensors.allow_steps, nil)\n  check(ask_steps())\n}}\n",
        app.replace(
            "text(\"Hi\")",
            "button(\"Allow\") { Sensors.allow_steps() else { return } }\n  text(\"Hi\")"
        )
    );
    let files2 = native(&with_steps);
    assert!(files2.contains("SensorsAnswer.kt"), "{files2}");
    let (code, out, err) = run(
        &dir,
        &["release", "main.drip", "AndroidManifest.xml", "--try"],
    );
    let said = format!("{out}{err}");
    assert_ne!(code, 0, "release without ACTIVITY_RECOGNITION must fail");
    assert!(said.contains("ACTIVITY_RECOGNITION"), "{said}");
    let steps_manifest = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.example.sensors\">\n  <uses-permission android:name=\"android.permission.ACTIVITY_RECOGNITION\" />\n  <application />\n</manifest>\n";
    fs::write(dir.join("AndroidManifest.xml"), steps_manifest).unwrap();
    good(
        &dir,
        &["release", "main.drip", "AndroidManifest.xml", "--try"],
    );
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
}

#[test]
fn audio_has_a_player_for_tests_and_ships_only_when_used() {
    let dir = temp_dir("audio");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    good(&dir, &["plugin", "add", "audio"]);
    good(&dir, &["plugin", "add", "pick"]);
    let manifest = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.example.audio\">\n  <application />\n</manifest>\n";
    fs::write(dir.join("AndroidManifest.xml"), manifest).unwrap();
    let native = |source: &str| {
        fs::write(dir.join("main.drip"), source).unwrap();
        good(&dir, &["native", "main.drip", "out", "AndroidManifest.xml"]);
        (
            fs::read_to_string(dir.join("out/kotlin/files")).unwrap(),
            fs::read_to_string(dir.join("out/AndroidManifest.xml")).unwrap(),
        )
    };
    let (files, manifest) = native(home);
    assert!(!files.contains("audio_android"), "{files}");
    assert!(
        !manifest.contains("AudioService") && !manifest.contains("uses-permission"),
        "{manifest}"
    );

    let app = r#"use audio
use pick
state elapsed = 0s
state problem = ""
on Audio.changed { p => elapsed = p.at }
screen Home() {
  text("At {elapsed / 1s} {problem}")
  button("Choose") {
    let chosen = Pick.file(["audio/*"]) else { return }
    if let it = chosen {
      Audio.file(it.image, title: "Arrival", by: "Lee", how: audio.Playback { duck: true, keep: true }, artwork: it.image) else err {
        problem = if err == .Denied { "denied" } else { "broken" }
        return
      }
      Audio.append(it.image, title: "Next", artwork: it.image) else { return }
    }
  }
  button("Pause") { Audio.pause() else { return } }
  button("Go on") { Audio.resume() else { return } }
  button("Faster") { Audio.speed(1.5) else { return } }
  button("Forward") { Audio.seek(Audio.now().at + 30s) else { return } }
  button("End") { Audio.stop() else { return } }
}
fn main() { open(Home()) }
fn one() -> pick.Chosen { pick.Chosen { name: "a", mime: "audio/wav", size: 1, image: picture("a.png") } }
test "one after the other, with the clock of the test" {
  audio.lasts(1m)
  answer(Pick.file, one())
  open(Home())
  press("Choose")
  Clock.move(10s)
  let one = Audio.now()
  check(one.state == .Playing && one.at == 10s && one.length == 1m && one.index == 0)
  press("Pause")
  Clock.move(1h)
  check(Audio.now().state == .Paused && Audio.now().at == 10s)
  press("Go on")
  press("Faster")
  Clock.move(10s)
  check(Audio.now().at == 25s && Audio.now().speed == 1.5)
  press("Forward")
  Clock.move(10s)
  check(Audio.now().index == 1 && Audio.now().at == 10s)
  Clock.move(1m)
  check(Audio.now().state == .Ended && Audio.now().at == 1m)
}
test "nothing plays after the end" {
  answer(Pick.file, one())
  open(Home())
  press("Choose")
  Clock.move(1h)
  check(Audio.now().at == 1h && Audio.now().length == nil)
  press("End")
  check(Audio.now().state == .Idle && Audio.now().at == 0s)
  check(!event { Audio.resume() else undo })
}
test "at most 100 wait" {
  answer(Pick.file, one())
  open(Home())
  press("Choose")
  let more = event {
    for i in 0..99 { Audio.append(picture("a.png")) else undo }
  }
  check(more)
  check(!event { Audio.append(picture("a.png")) else undo })
}
test "the phone says no, and tells how far it is" {
  answer(Audio.file, fail(.Denied))
  answer(Pick.file, one())
  open(Home())
  press("Choose")
  check(shows("denied"))
  happen(Audio.changed, audio.Position { at: 3s, length: nil, speed: 1.5, index: 0, state: .Paused })
  check(elapsed == 3s)
}"#;
    fs::create_dir_all(dir.join("pictures")).unwrap();
    fs::write(dir.join("pictures/a.png"), "x").unwrap();
    let (files, manifest) = native(app);
    assert!(
        files.contains("AudioAnswer.kt")
            && files.contains("AudioService.kt")
            && files.contains("MediaButtonReceiver.kt")
    );
    for what in [
        "plugin.audio_android.AudioService",
        "android:foregroundServiceType=\"mediaPlayback\"",
        "plugin.audio_android.MediaButtonReceiver",
        "android.intent.action.MEDIA_BUTTON",
        "android.permission.FOREGROUND_SERVICE\"",
        "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK",
        "android.permission.WAKE_LOCK",
    ] {
        assert!(manifest.contains(what), "no {what}:\n{manifest}");
    }
    assert!(!manifest.contains("POST_NOTIFICATIONS") && !manifest.contains("INTERNET"));
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
    // The web is in the same list, and alone needs the right for it.
    let web = r#"use audio
needs AudioWeb("talk.example")
screen Home() {
  button("Listen") {
    AudioWeb.play("/one.ogg", title: "One", by: "Lee", how: audio.Playback { duck: true }, artwork: picture("a.png")) else { return }
    AudioWeb.append("https://talk.example/two.ogg", artwork: picture("a.png")) else { return }
  }
}
fn main() { open(Home()) }
test "two talks" {
  audio.lasts(10m)
  open(Home())
  press("Listen")
  Clock.move(11m)
  check(Audio.now().index == 1 && Audio.now().at == 1m)
}"#;
    native(web);
    good(&dir, &["test", "main.drip"]);
    let (code, out, err) = run(
        &dir,
        &["release", "main.drip", "out/AndroidManifest.xml", "--try"],
    );
    let said = format!("{out}{err}");
    assert!(code != 0 && said.contains("INTERNET"), "{said}");
    native(app);
    // An app that lost the service from its manifest would never play anything.
    let (code, out, err) = run(
        &dir,
        &["release", "main.drip", "AndroidManifest.xml", "--try"],
    );
    let said = format!("{out}{err}");
    assert!(code != 0 && said.contains("AudioService"), "{said}");
}

#[test]
fn network_and_battery_change_in_views_and_answer_jobs() {
    let dir = temp_dir("power");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    let list = good(&dir, &["plugin"]);
    for name in ["network", "battery", "http"] {
        assert!(list.contains(name));
        good(&dir, &["plugin", "add", name]);
    }
    let native = |source: &str| {
        fs::write(dir.join("main.drip"), source).unwrap();
        good(&dir, &["native", "main.drip", "out"]);
        fs::read_to_string(dir.join("out/kotlin/files")).unwrap()
    };
    let manifest = || fs::read_to_string(dir.join("out/AndroidManifest.xml")).unwrap();
    let none = native(home);
    assert!(!manifest().contains("uses-permission"));
    assert!(!none.contains("OsAnswer"));
    let battery = native(&format!("use battery\n{home}"));
    assert!(battery.contains("OsAnswer"));
    assert!(!manifest().contains("uses-permission"));
    let both = native(
        r#"use network
use battery
screen Other() { text("Other") }
screen Home() {
  button("Next") { go(Other()) }
  network.watch()
  if network.offline() { text("No connection") }
  if battery.now().saving { text("Saving") }
}
fn main() { open(Home()) }
test "go offline and come back" {
  open(Home())
  check(network.now().status == .Unknown && !shows("No connection"))
  happen(Network.changed, network.Connection { status: .Online, metered: true })
  check(network.now().metered)
  happen(Network.changed, network.Connection { status: .Limited, metered: true })
  let retry = Network.check()
  check(retry.status == .Limited && shows("No connection"))
  happen(Network.changed, network.Connection { status: .None, metered: false })
  let down = Network.read()
  check(down.status == .None && shows("No connection"))
  happen(Network.changed, network.Connection { status: .Online, metered: false })
  check(network.now().status == .Online && !network.now().metered && !shows("No connection"))
  battery.becomes(battery.Charge { percent: 10, charging: false, saving: true })
  let low = Battery.read()
  check(low.percent == 10 && !low.charging && battery.now().saving && shows("Saving"))
}"#,
    );
    assert_eq!(manifest().matches("uses-permission").count(), 1);
    assert!(manifest().contains("android.permission.ACCESS_NETWORK_STATE"));
    assert!(both.contains("OsAnswer") && !both.contains("network_android"));
    good(&dir, &["test", "main.drip"]);
    fs::write(
        dir.join("app.drip"),
        "use network\nsettings network { mode: .Accurate\n interval: 5s }",
    )
    .unwrap();
    let source = fs::read_to_string(dir.join("main.drip")).unwrap();
    let configured = source.replace(
        "use network",
        "use network\nuse http\nneeds Http(\"in.example\")\non App.active { network.ask_with(() => { Http.get(\"/status\") else fail }) }",
    );
    let configured = configured
        + r#"
test "only check while showing the view" {
  open(Home())
  Clock.move(5s)
  check(calls(Network.check) == 1)
  press("Next")
  Clock.move(10s)
  check(calls(Network.check) == 1)
}"#;
    native(&configured);
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
}

#[test]
fn unlock_only_in_apps_that_use_it() {
    let dir = temp_dir("unlock");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    assert!(good(&dir, &["plugin"]).contains("unlock"));
    good(&dir, &["plugin", "add", "unlock"]);
    let native = || {
        good(&dir, &["native", "main.drip", "out"]);
        fs::read_to_string(dir.join("out/kotlin/files")).unwrap()
    };
    let permission = || {
        fs::read_to_string(dir.join("out/AndroidManifest.xml"))
            .unwrap()
            .contains("android.permission.USE_BIOMETRIC")
    };
    assert!(!native().contains("OsAnswer"));
    assert!(!permission());
    fs::write(
        dir.join("main.drip"),
        format!(
            "use unlock\n{home}
             test \"locked\" {{
               let ready = Unlock.ready() else fail
               check(ready)
               let ok = Unlock.ask(\"Read notes\") else fail
               check(ok == false)
             }}"
        ),
    )
    .unwrap();
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
    let files = native();
    assert!(files.contains("OsAnswer.kt") && !files.contains("unlock_android"));
    assert!(permission());
}

#[test]
fn sockets_stand_in_sim_and_only_when_used() {
    let dir = temp_dir("sockets");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    fs::write(dir.join("main.drip"), home).unwrap();
    assert!(good(&dir, &["plugin"]).contains("sockets"));
    good(&dir, &["plugin", "add", "sockets"]);
    let native = || {
        good(&dir, &["native", "main.drip", "out"]);
        fs::read_to_string(dir.join("out/kotlin/files")).unwrap()
    };
    assert!(!native().contains("SocketsAnswer"));
    fs::write(
        dir.join("main.drip"),
        r#"use sockets
needs Sockets("chat.example.com")

saved source messages: [text] = connected { to => follow(to) }

fn follow(to: Connected<[text]>) -> nil! {
  return Sockets.open("/chat") { socket =>
    Sockets.send(socket, "join") else fail
    to.give(messages.value)
    while true {
      let news = Sockets.next(socket) else fail
      var all = messages.value
      for one in news { all.push(one) }
      to.give(all)
    }
  }
}

screen Chat() {
  if messages.is_old { text("Not connected") }
  for it in messages.value { text(it) }
}

fn main() { open(Chat()) }

test "web socket receives, drops and reconnects" {
  open(Chat())
  check(sockets.sent() == ["join"])
  sockets.receive("hello")
  check(shows("hello"))
  sockets.drop()
  check(shows("Not connected") && shows("hello"))
  Clock.move(2s)
  check(sockets.sent() == ["join", "join"])
  sockets.receive("back")
  check(shows("back") && !shows("Not connected"))
}
"#,
    )
    .unwrap();
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "3", "--seed", "1"]);
    let files = native();
    assert!(files.contains("SocketsAnswer.kt"));
    assert!(files.contains("Frames.kt"));
}

#[test]
fn http_upload_and_put_work_with_pick_privacy_settings_test_and_sim() {
    let dir = temp_dir("http-upload");
    fs::write(
        dir.join("app.drip"),
        "settings http { upload: 10 MB  send_wait: 3m }\n",
    )
    .unwrap();
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "http", "pick"]);

    fs::write(
        dir.join("main.drip"),
        r#"use http
use pick
needs Http("files.example.com")

screen Receipt() {
  state chosen: pick.Chosen? = nil
  state note = ""
  state error: text? = nil
  state sent = false

  column {
    button("Choose") {
      let one = Pick.photo(max_side: 1600, max_size: 500000) else err {
        error = err.message
        return
      }
      if let photo = one {
        chosen = photo
        error = nil
      }
    }
    if let photo = chosen {
      image(photo.image, about: "Receipt")
      button("Send") {
        send_receipt(photo, note) else err {
          error = err.message
          return
        }
        sent = true
        error = nil
      }
    }
    if let why = error {
      text(why)
      if let photo = chosen {
        button("Try again") {
          send_receipt(photo, note) else err {
            error = err.message
            return
          }
          sent = true
          error = nil
        }
      }
    }
    if sent { text("Sent") }
  }
}

fn send_receipt(photo: pick.Chosen, note: text) -> nil! {
  let part = http.Part { field: "receipt", name: photo.name, mime: photo.mime, file: photo.image }
  let page = Http.upload("/receipts", [part], form: ["note": note]) else fail
  if page.status != 200 { fail("Server says {page.status}") }
}

fn put_document(doc: pick.Chosen) -> int! {
  let page = Http.put("/signed/doc", doc.image, doc.mime) else fail
  return page.status
}

fn main() { open(Receipt()) }

state saw_url = ""
state saw_files: private [http.Part] = []
state saw_note: private text = ""
state saw_put_mime = ""
state saw_put_file: private Image? = nil

fn on_upload(url: text, files: private [http.Part], form: private [text: text]) -> http.Page! {
  saw_url = url
  saw_files = files
  saw_note = form["note"] ?? ""
  return http.Page { body: "ok", status: 200 }
}

fn on_put(url: text, file: private Image, mime: text) -> http.Page! {
  saw_put_mime = mime
  saw_put_file = file
  return http.Page { body: "", status: if url == "/signed/doc" { 200 } else { 400 } }
}

test "upload inspects files and form, retries after failure" {
  let sample = pick.Chosen { name: "lunch.jpg", mime: "image/jpeg", size: 12000, image: picture("lunch.jpg") }
  answer(Pick.photo, sample)
  answer(Http.upload, fail(.TimedOut))
  open(Receipt())
  press("Choose")
  press("Send")
  check(shows("Try again"))
  answer(Http.upload, on_upload)
  press("Try again")
  check(shows("Sent") && saw_url == "/receipts")
  check(saw_files.len == 1 && saw_files[0].field == "receipt" && saw_files[0].name == "lunch.jpg" && saw_files[0].mime == "image/jpeg")
  check(saw_files[0].file == sample.image && saw_note == "")
}

test "put sends a single picked PDF" {
  let pdf = pick.Chosen { name: "form.pdf", mime: "application/pdf", size: 8000, image: picture("form.pdf") }
  answer(Pick.file, pdf)
  answer(Http.put, on_put)
  let doc = Pick.file(["application/pdf"]) else fail
  let one = doc else {
    check(false)
    return
  }
  let status = put_document(one) else fail
  check(status == 200 && saw_put_mime == "application/pdf" && saw_put_file == pdf.image)
}
"#,
    )
    .unwrap();

    good(&dir, &["check", "main.drip"]);
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "3", "--seed", "1"]);

    // `drip show` omits the path of a private picked image.
    let shown = good(&dir, &["show", "main.drip", "upload inspects files"]);
    assert!(
        shown.contains("image") && !shown.contains("lunch.jpg"),
        "{shown}"
    );

    // `drip native` generates Part, Http.upload, Http.put and INTERNET permission.
    good(&dir, &["native", "main.drip", "out"]);
    let http_kt = fs::read_to_string(dir.join("out/kotlin/http.kt")).unwrap();
    assert!(http_kt.contains("data class Part("), "{http_kt}");
    assert!(http_kt.contains("fun upload("), "{http_kt}");
    assert!(http_kt.contains("fun put("), "{http_kt}");

    // Private image from pick cannot be placed in a non-private state.
    let leak_dir = temp_dir("http-upload-leak");
    fs::write(leak_dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&leak_dir, &["plugin", "add", "pick"]);
    fs::write(
        leak_dir.join("main.drip"),
        "use pick\nscreen Bad() {\n  state preview: Image? = nil\n  button(\"Go\") {\n    let one = Pick.photo() else { return }\n    if let photo = one { preview = photo.image }\n  }\n}\nfn main() { open(Bad()) }\n",
    )
    .unwrap();
    let (code, out, err) = run(&leak_dir, &["check", "main.drip"]);
    let said = format!("{out}{err}");
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("E090") && said.contains("private"), "{said}");

    // Out-of-range `upload` setting is rejected at build time.
    fs::write(dir.join("app.drip"), "settings http { upload: 200 MB }\n").unwrap();
    let (code, out, err) = run(&dir, &["check", "main.drip"]);
    let said = format!("{out}{err}");
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("128 MB") || said.contains("upload"), "{said}");
}

#[test]
fn http_and_downloads_accept_http_engine_setting_and_per_call_override() {
    let dir = temp_dir("http-engine-settings");
    fs::write(
        dir.join("app.drip"),
        "settings http { http_engine: true }\nsettings downloads { http_engine: true }\n",
    )
    .unwrap();
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "http", "downloads"]);

    fs::write(
        dir.join("main.drip"),
        r#"use http
use downloads
needs Http("portal.example.com")
needs Downloads("portal.example.com")

fn fetch() -> http.Page! {
  let a = Http.get("/page") else fail
  let b = Http.get("/fallback", http_engine: false) else fail
  return if b.status == 200 { b } else { a }
}

fn save() -> nil! {
  Downloads.start("/file.pdf", "file", "File") else fail
  Downloads.start("/plain.pdf", "plain", "Plain", limits: downloads.Limits { http_engine: false }) else fail
}

fn main() { }

test "http and downloads run with http_engine enabled" {
  answer(Http.get, http.Page { body: "ok", status: 200 })
  let page = fetch() else fail
  check(page.body == "ok")
  save() else fail
  check(downloads.becomes("file", .Done))
}
"#,
    )
    .unwrap();

    good(&dir, &["check", "main.drip"]);
    good(&dir, &["test", "main.drip"]);

    let settings_out = good(&dir, &["settings", "main.drip"]);
    assert!(
        settings_out.contains("http_engine") && settings_out.contains("true"),
        "{settings_out}"
    );

    good(&dir, &["native", "main.drip", "out"]);
    let http_kt = fs::read_to_string(dir.join("out/kotlin/http.kt")).unwrap();
    assert!(http_kt.contains("http_engine: Boolean"), "{http_kt}");
    let downloads_kt = fs::read_to_string(dir.join("out/kotlin/downloads.kt")).unwrap();
    assert!(
        downloads_kt.contains("val http_engine: Boolean"),
        "{downloads_kt}"
    );
    assert!(
        downloads_kt.contains("val foreground: Boolean"),
        "{downloads_kt}"
    );
}

#[test]
fn downloads_foreground_setting_merges_manifest_only_when_opted_in() {
    let dir = temp_dir("downloads-foreground");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "downloads"]);
    fs::write(
        dir.join("AndroidManifest.xml"),
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"com.example.dl\">\n\
           <uses-sdk android:minSdkVersion=\"26\" />\n\
           <uses-permission android:name=\"android.permission.INTERNET\" />\n\
           <application>\n\
             <activity android:name=\".Main\" android:exported=\"true\" />\n\
           </application>\n\
         </manifest>\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.drip"),
        r#"use downloads
needs Downloads("files.example.com")

fn fetch() -> nil! {
  Downloads.start("/notes.pdf", "notes", "Notes") else fail
}

fn main() { }

test "default foreground setting works" {
  fetch() else fail
  check(downloads.becomes("notes", .Done))
}
"#,
    )
    .unwrap();

    good(&dir, &["check", "main.drip"]);
    good(&dir, &["test", "main.drip"]);
    good(
        &dir,
        &["native", "main.drip", "out_default", "AndroidManifest.xml"],
    );
    let default_manifest = fs::read_to_string(dir.join("out_default/AndroidManifest.xml")).unwrap();
    assert!(
        !default_manifest.contains("FOREGROUND_SERVICE_DATA_SYNC")
            && !default_manifest.contains("LoadsForegroundService"),
        "{default_manifest}"
    );
    good(
        &dir,
        &[
            "release",
            "main.drip",
            "out_default/AndroidManifest.xml",
            "--try",
        ],
    );

    // Enabling `foreground: true` merges the foreground service and permissions, and `drip release` enforces them.
    fs::write(
        dir.join("app.drip"),
        "settings downloads { foreground: true }\n",
    )
    .unwrap();
    good(&dir, &["check", "main.drip"]);
    good(
        &dir,
        &["native", "main.drip", "out_fg", "AndroidManifest.xml"],
    );
    let fg_manifest = fs::read_to_string(dir.join("out_fg/AndroidManifest.xml")).unwrap();
    assert!(
        fg_manifest.contains("android.permission.FOREGROUND_SERVICE")
            && fg_manifest.contains("android.permission.FOREGROUND_SERVICE_DATA_SYNC")
            && fg_manifest.contains("plugin.downloads_android.LoadsForegroundService")
            && fg_manifest.contains("android:foregroundServiceType=\"dataSync\""),
        "{fg_manifest}"
    );
    good(
        &dir,
        &[
            "release",
            "main.drip",
            "out_fg/AndroidManifest.xml",
            "--try",
        ],
    );
    let (code, out, err) = run(
        &dir,
        &[
            "release",
            "main.drip",
            "out_default/AndroidManifest.xml",
            "--try",
        ],
    );
    let said = format!("{out}{err}");
    assert!(
        code != 0
            && said.contains("LoadsForegroundService")
            && said.contains("FOREGROUND_SERVICE_DATA_SYNC"),
        "{said}"
    );
}

#[test]
fn sockets_deflate_and_binary_frames_work_in_test_and_codegen() {
    let dir = temp_dir("sockets-binary-deflate");
    fs::write(
        dir.join("app.drip"),
        "settings sockets { deflate: false }\n",
    )
    .unwrap();
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "sockets"]);
    fs::write(
        dir.join("main.drip"),
        r#"use sockets
needs Sockets("chat.example.com")

saved source log: [text] = connected { to => run(to) }

fn run(to: Connected<[text]>) -> nil! {
  return Sockets.open("/bin", deflate: true) { socket =>
    Sockets.send(socket, "hi") else fail
    Sockets.send_binary(socket, "AQID") else fail
    to.give(log.value)
    while true {
      let events = Sockets.next_event(socket) else fail
      var all = log.value
      for ev in events {
        match ev {
          .Message(t) => all.push("T:{t}")
          .Binary(b) => all.push("B:{b}")
          _ => { }
        }
      }
      to.give(all)
    }
  }
}

fn try_bad() -> text {
  Sockets.open("/check") { s =>
    Sockets.send_binary(s, "not!b64") else fail
  } else err {
    return err.message
  }
  return ""
}

screen Feed() {
  for it in log.value { text(it) }
}

fn main() { open(Feed()) }

test "sockets exchanges text and binary events and rejects bad base64" {
  open(Feed())
  check(sockets.sent() == ["hi"])
  check(sockets.sent_binary() == ["AQID"])
  check(sockets.sent_events() == [sockets.Event.Message("hi"), sockets.Event.Binary("AQID")])
  sockets.receive("hello")
  sockets.receive_binary("BAUG")
  check(shows("T:hello") && shows("B:BAUG"))
  check(try_bad() == "Invalid base64 data")
}
"#,
    )
    .unwrap();

    good(&dir, &["check", "main.drip"]);
    good(&dir, &["test", "main.drip"]);
    good(&dir, &["sim", "main.drip", "--runs", "2", "--seed", "1"]);
    good(&dir, &["native", "main.drip", "out"]);
    let sockets_kt = fs::read_to_string(dir.join("out/kotlin/sockets.kt")).unwrap();
    assert!(sockets_kt.contains("deflate: Boolean"), "{sockets_kt}");
    assert!(
        sockets_kt.contains("fun send_binary(") && sockets_kt.contains("fun next_event("),
        "{sockets_kt}"
    );
    assert!(
        sockets_kt.contains("sealed interface Event")
            && sockets_kt.contains("data class Message(")
            && sockets_kt.contains("data class Binary("),
        "{sockets_kt}"
    );
}

#[test]
fn http_post_json_and_request_enforce_privacy_and_generate_kotlin_bindings() {
    let dir = temp_dir("http-post-json-request");
    fs::write(dir.join("main.drip"), "fn main() { }\n").unwrap();
    good(&dir, &["plugin", "add", "http", "json"]);

    fs::write(
        dir.join("main.drip"),
        r#"use http
use json
needs Http("api.example.com")

type Payload { token: private text, count: int }

fn send(secret: private text) -> http.Page! {
  let raw = json.encode(Payload { token: secret, count: 1 })
  return Http.post_json("/items", raw, http_engine: true)
}

fn exchange(code: private text) -> private text! {
  let res = Http.request(
    "/oauth/token",
    method: "POST",
    body: code,
    content_type: "application/json",
    extract_private: ["access_token"],
    http_engine: true
  ) else fail
  return res.secrets["access_token"] ?? ""
}

fn read_mail() -> private text! {
  let res = Http.request("/mail/1", private_body: true) else fail
  return res.secret_body
}

fn main() { }

test "post_json and request work with answer stand-ins" {
  answer(Http.post_json, (url, body) => http.Page { body: "{url}:ok", status: 201 })
  answer(Http.request, (url, method) => http.PrivatePage {
    status: 200,
    body: "\{\"ok\":true}",
    secret_body: "private-mail",
    secrets: ["access_token": "tok-1"]
  })
  let p = send("s3cr3t") else fail
  check(p.status == 201 && p.body == "/items:ok")
  let tok = exchange("code-1") else fail
  check(tok == "tok-1")
  let mail = read_mail() else fail
  check(mail == "private-mail")
}
"#,
    )
    .unwrap();

    good(&dir, &["check", "main.drip"]);
    good(&dir, &["test", "main.drip"]);

    good(&dir, &["native", "main.drip", "out"]);
    let http_kt = fs::read_to_string(dir.join("out/kotlin/http.kt")).unwrap();
    assert!(http_kt.contains("data class PrivatePage("), "{http_kt}");
    assert!(http_kt.contains("fun post_json("), "{http_kt}");
    assert!(http_kt.contains("fun request("), "{http_kt}");
    assert!(
        http_kt.contains("extract_private: List<String>"),
        "{http_kt}"
    );
    assert!(http_kt.contains("private_body: Boolean"), "{http_kt}");

    // Trying to log `secret_body` or `secrets` from `PrivatePage` must be rejected by the compiler.
    let leak_body = temp_dir("http-private-body-leak");
    fs::write(leak_body.join("main.drip"), "fn main() { }\n").unwrap();
    good(&leak_body, &["plugin", "add", "http"]);
    fs::write(
        leak_body.join("main.drip"),
        "use http\nneeds Http(\"api.example.com\")\nfn bad() -> nil! {\n  let res = Http.request(\"/mail\", private_body: true) else fail\n  log(res.secret_body)\n}\nfn main() { }\n",
    )
    .unwrap();
    let (code, out, err) = run(&leak_body, &["check", "main.drip"]);
    let said = format!("{out}{err}");
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("private"), "{said}");

    let leak_secrets = temp_dir("http-secrets-leak");
    fs::write(leak_secrets.join("main.drip"), "fn main() { }\n").unwrap();
    good(&leak_secrets, &["plugin", "add", "http"]);
    fs::write(
        leak_secrets.join("main.drip"),
        "use http\nneeds Http(\"api.example.com\")\nfn bad() -> nil! {\n  let res = Http.request(\"/tok\", extract_private: [\"access_token\"]) else fail\n  log(res.secrets[\"access_token\"] ?? \"\")\n}\nfn main() { }\n",
    )
    .unwrap();
    let (code, out, err) = run(&leak_secrets, &["check", "main.drip"]);
    let said = format!("{out}{err}");
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("private"), "{said}");
}
