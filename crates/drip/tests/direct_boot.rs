//! Direct Boot (`LOCKED_BOOT_COMPLETED`) and battery-exemption helper checks for `background` and `notices`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy_tree(from: &Path, to: &Path) {
    if from.is_file() {
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(from, to).unwrap();
        return;
    }
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        copy_tree(&entry.path(), &to.join(entry.file_name()));
    }
}

fn run_drip(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.success(), said)
}

#[test]
fn background_and_notices_support_direct_boot_and_battery_helper() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("direct-boot-app");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("plugins")).unwrap();
    let plugins = root().join("plugins");
    for name in [
        "background.drip",
        "background_android",
        "notices.drip",
        "notices_android",
        "os",
    ] {
        copy_tree(&plugins.join(name), &dir.join("plugins").join(name));
    }

    fs::write(
        dir.join("AndroidManifest.xml"),
        r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="com.example.boot">
  <application android:label="Boot" />
</manifest>
"#,
    )
    .unwrap();

    fs::write(
        dir.join("main.drip"),
        r#"use background
use notices

let alarms = notices.Channel { id: "alarms", title: "Alarms" }

saved ran = 0
state free = false

job BootAlarm(at: 7h, direct_boot: true) {
  ran += 1
  Notices.show(notices.Notice {
    name: "wake"
    news: "day-{ran}"
    channel: alarms
    title: "Alarm"
    body: "Time to wake up"
    direct_boot: true
  }) else { return }
}

job NormalSync(every: 1h) { ran += 10 }

fn ask_battery() {
  free = Jobs.ignoring_battery()
  if !free { Jobs.open_battery_settings() }
}

screen Home() {
  text("ran {ran} free {free}")
  button("Battery") { ask_battery() }
}

fn main() { open(Home()) }

test "direct_boot jobs, battery helper, and direct_boot notices work in tests" {
  check(BootAlarm.direct_boot && !NormalSync.direct_boot)
  check(!Jobs.ignoring_battery())
  ask_battery()
  check(!free && calls(Jobs.open_battery_settings) == 1)
  answer(Jobs.ignoring_battery, true)
  ask_battery()
  check(free && calls(Jobs.open_battery_settings) == 1)
  Jobs.plan(BootAlarm.name, at: Clock.now() + 5m)
  Clock.move(5m)
  check(ran == 1 && Notices.there().map(.title) == ["Alarm"])
}
"#,
    )
    .unwrap();

    let (ok, said) = run_drip(&dir, &["check", "main.drip"]);
    assert!(ok, "drip check failed: {said}");
    let (ok, said) = run_drip(&dir, &["test", "main.drip"]);
    assert!(
        ok && said.ends_with("1 test: 1 passed\n"),
        "drip test: {said}"
    );

    let out = dir.join("native");
    let (ok, said) = run_drip(
        &dir,
        &[
            "native",
            "main.drip",
            out.to_str().unwrap(),
            "AndroidManifest.xml",
        ],
    );
    assert!(ok, "drip native failed: {said}");

    // Generated Kotlin interface matches JobsAnswer.kt overrides.
    let bg_kt = fs::read_to_string(out.join("kotlin/background.kt")).unwrap();
    assert!(
        bg_kt.contains("fun ignoring_battery(call: Call<Boolean>)"),
        "{bg_kt}"
    );
    assert!(bg_kt.contains("fun open_battery_settings()"), "{bg_kt}");

    let files = fs::read_to_string(out.join("kotlin/files")).unwrap();
    assert!(files.contains("NoticesBoot.kt"), "{files}");
    assert!(files.contains("JobsAnswer.kt"), "{files}");

    // Merged manifest includes Direct Boot receivers and LOCKED_BOOT_COMPLETED, and never the restricted battery permission.
    let manifest = fs::read_to_string(out.join("AndroidManifest.xml")).unwrap();
    for want in [
        "plugin.background_android.Moments",
        "plugin.notices_android.NoticesBoot",
        "android:directBootAware=\"true\"",
        "android.intent.action.LOCKED_BOOT_COMPLETED",
        "android.intent.action.BOOT_COMPLETED",
        "android.intent.action.USER_UNLOCKED",
        "android.permission.RECEIVE_BOOT_COMPLETED",
    ] {
        assert!(manifest.contains(want), "missing `{want}` in:\n{manifest}");
    }
    assert!(
        !manifest.contains("REQUEST_IGNORE_BATTERY_OPTIMIZATIONS"),
        "restricted permission must not be declared:\n{manifest}"
    );
    // Both receivers have directBootAware="true".
    assert_eq!(
        manifest.matches("android:directBootAware=\"true\"").count(),
        2,
        "{manifest}"
    );

    // Formatting check on the modified plugin Drip files.
    for file in [
        "plugins/background.drip",
        "plugins/notices.drip",
        "plugins/notices_android/notices_android.drip",
    ] {
        let (ok, said) = run_drip(&root(), &["fmt", file, "--check"]);
        assert!(ok && said.is_empty(), "fmt check for {file}: {said}");
    }
}

#[test]
fn notices_direct_boot_still_blocks_private_title_and_body() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("direct-boot-privacy");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("plugins")).unwrap();
    let plugins = root().join("plugins");
    for name in ["notices.drip", "notices_android", "os"] {
        copy_tree(&plugins.join(name), &dir.join("plugins").join(name));
    }
    fs::write(
        dir.join("main.drip"),
        r#"use notices

let c = notices.Channel { id: "c", title: "C" }

fn bad(pin: private text) {
  Notices.show(notices.Notice {
    name: "x"
    news: "1"
    channel: c
    title: "Code"
    body: pin
    direct_boot: true
  }) else { return }
}

fn main() { }
"#,
    )
    .unwrap();
    let (ok, said) = run_drip(&dir, &["check", "main.drip"]);
    assert!(
        !ok && said.contains("private"),
        "expected privacy error: {said}"
    );
}

#[test]
fn samples_phone_plugins_stay_in_sync_with_root_plugins() {
    let root = root();
    let pairs = [
        "background.drip",
        "background_android/background_android.drip",
        "background_android/plugin.drip",
        "background_android/native/AndroidManifest.xml",
        "background_android/native/JobsAnswer.kt",
        "background_android/native/JobsService.kt",
        "background_android/native/Plans.kt",
        "notices.drip",
        "notices_android/notices_android.drip",
        "notices_android/plugin.drip",
        "notices_android/native/AndroidManifest.xml",
        "notices_android/native/NoticesBoot.kt",
    ];
    for rel in pairs {
        let a = fs::read(root.join("plugins").join(rel))
            .unwrap_or_else(|e| panic!("plugins/{rel}: {e}"));
        let b = fs::read(root.join("samples/phone/plugins").join(rel))
            .unwrap_or_else(|e| panic!("samples/phone/plugins/{rel}: {e}"));
        assert_eq!(
            a, b,
            "samples/phone/plugins/{rel} drifted from plugins/{rel}"
        );
    }
}
