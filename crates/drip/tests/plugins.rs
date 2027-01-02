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
    assert!(good(&["test", "main.drip"]).ends_with("9 tests: 9 passed\n"));
    assert!(good(&["test", "plugins/links.drip"]).ends_with("2 tests: 2 passed\n"));
    assert!(good(&["test", "plugins/html.drip"]).ends_with("7 tests: 7 passed\n"));
    // Calls that have to arrive, and one that must not be sent twice.
    assert!(good(&["test", "notes.drip"]).ends_with("7 tests: 7 passed\n"));
    assert!(good(&["test", "once.drip"]).ends_with("3 tests: 3 passed\n"));
    assert_eq!(
        good(&["check", "main.drip"]),
        "18 files checked, no mistakes\n"
    );
}

#[test]
fn every_effect_has_its_code_and_its_permission() {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("phone-plugins");
    let _ = fs::remove_dir_all(&out);
    let to = out.to_str().unwrap();
    let said = good(&["native", "main.drip", to, "AndroidManifest.xml"]);
    assert!(said.ends_with("10 effects, 1 native view\n"), "{said}");
    let plugins = fs::read_to_string(out.join("kotlin/Plugins.kt")).unwrap();
    for class in [
        "http_android.HttpAnswer",
        "http_android.LinesAnswer",
        "http_android.PicturesAnswer",
        "http_android.PicturesBase64Answer",
        "background_android.JobsAnswer",
        "os.OsAnswer",
        "links_android.LinksAnswer",
        "downloads_android.DownloadsAnswer",
        "downloads_android.FilesAnswer",
        "share_android.ShareAnswer",
    ] {
        assert!(plugins.contains(class), "{plugins}");
    }

    // The app's own manifest has none of what the plugins bring themselves.
    let (well, said) = drip(&["release", "main.drip", "AndroidManifest.xml", "--try"]);
    let brought = "RECEIVE_BOOT_COMPLETED, plugin.background_android.JobsService, plugin.background_android.Moments";
    assert!(!well && said.contains(brought), "{said}");
    let whole = out.join("AndroidManifest.xml");
    let said = good(&["release", "main.drip", whole.to_str().unwrap(), "--try"]);
    assert!(!said.contains("nothing in its scripts uses it"), "{said}");
    let manifest = fs::read_to_string(&whole).unwrap();
    assert!(
        manifest.contains("android:authorities=\"drip.phone.downloads\""),
        "{manifest}"
    );
    for line in [
        "android.permission.INTERNET",
        "android.permission.RECEIVE_BOOT_COMPLETED",
        "android.permission.POST_NOTIFICATIONS",
        "android.permission.POST_PROMOTED_NOTIFICATIONS",
        "plugin.notices_android.NoticesBoot",
        "plugin.os.Waking",
        "plugin.links_android.OwnLinks",
        "android.permission.WRITE_EXTERNAL_STORAGE",
        "plugin.downloads_android.LoadsService",
        "plugin.downloads_android.Shelf",
        "plugin.share_android.SharedFiles",
    ] {
        let bare = out.join("bare.xml");
        fs::write(&bare, manifest.replace(line, "something.else")).unwrap();
        let (well, said) = drip(&["release", "main.drip", bare.to_str().unwrap(), "--try"]);
        assert!(!well && said.contains(line), "{said}");
    }
}
