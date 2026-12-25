//! The plugins of `samples/phone`, as a repository of its own would have them: only `drip` looks at them.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

fn drip(args: &[&str]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/phone");
    let out = command.current_dir(folder).args(args).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.success(), said)
}

fn good(args: &[&str]) -> String {
    let (good, said) = drip(args);
    assert!(good, "{args:?}: {said}");
    said
}

#[test]
fn the_app_and_its_plugins_pass_their_own_tests() {
    assert!(good(&["test", "main.drip"]).ends_with("3 tests: 3 passed\n"));
    assert!(good(&["test", "plugins/html.drip"]).ends_with("5 tests: 5 passed\n"));
    assert_eq!(
        good(&["check", "main.drip"]),
        "8 files checked, no mistakes\n"
    );
}

#[test]
fn every_effect_has_its_code_and_its_permission() {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("phone-plugins");
    let _ = fs::remove_dir_all(&out);
    let said = good(&["native", "main.drip", out.to_str().unwrap()]);
    assert!(said.ends_with("4 effects, 0 native views\n"), "{said}");
    let plugins = fs::read_to_string(out.join("kotlin/Plugins.kt")).unwrap();
    for class in [
        "http_android.HttpAnswer",
        "http_android.LinesAnswer",
        "http_android.PicturesAnswer",
        "share_android.ShareAnswer",
    ] {
        assert!(plugins.contains(class), "{plugins}");
    }

    good(&["release", "main.drip", "AndroidManifest.xml", "--try"]);
    let manifest = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/phone/AndroidManifest.xml"
    ));
    let line = "android.permission.INTERNET";
    let without: Vec<String> = manifest.unwrap().lines().map(String::from).collect();
    let without: Vec<String> = without
        .into_iter()
        .filter(|it| !it.contains(line))
        .collect();
    let bare = out.join("AndroidManifest.xml");
    fs::write(&bare, without.join("\n")).unwrap();
    let (good, said) = drip(&["release", "main.drip", bare.to_str().unwrap(), "--try"]);
    assert!(!good && said.contains(line), "{said}");
}
