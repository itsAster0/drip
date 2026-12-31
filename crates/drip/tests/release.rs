//! `drip release` from the scripts to a phone that takes the update. The keys are made here, and the server is a folder.

use drip_code::border::{APP, Interpreter, Value};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::release::{Download, Error, List, Name, Next, Releases, Type, sha256};
use drip_engine::saved::{Folders, Saved, Since, ToyVault};
use drip_vm::Vm;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[path = "release/partial.rs"]
mod partial;

struct Project(PathBuf);

/// What every release says here, except in the tests about git.
const NO_GIT: &str = "Nobody else's releases were looked for, because this folder isn't in git\n";

const HTTP: &str = "pub effect Http(host: text) { get(url: text) -> text! }\n";
const HTTP_ANDROID: &str = "use http\nanswer Http\n";
const CAMERA: &str = "pub effect Camera { scan() -> text!  on code: text }\nanswer Camera\n";
const NEEDS_CAMERA: &str =
    "android {\n  permission: \"android.permission.CAMERA\" for Camera.scan\n  min: 24\n}\n";
const NEEDS_INTERNET: &str =
    "android {\n  permission: \"android.permission.INTERNET\" for Http\n}\n";
const SCRIPT: &str = "use http\nneeds Http(\"a.com\")\nsaved found = \"\"\n\
                      fn main() { found = Http.get(\"/\") else { return } }\n";
/// The same with a scanner, where there is one.
const SCANNER: &str = "use http\nuse camera\nneeds Http(\"a.com\")\nsaved found = \"\"\n\
                       fn main() {\n  if has Camera.scan { found = Camera.scan() else { return } }\n  \
                       else { found = Http.get(\"/typed\") else { return } }\n}\n";

fn manifest(permissions: &[&str]) -> String {
    let lines = permissions.iter();
    let lines: String = lines
        .map(|it| format!("  <uses-permission android:name=\"android.permission.{it}\" />\n"))
        .collect();
    format!(
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.example\">\n  \
         <uses-sdk android:minSdkVersion=\"26\" />\n{lines}</manifest>\n"
    )
}

impl Project {
    /// An app that asks the web, with its keys.
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("release-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        let project = Project(folder);
        project.write("app.drip", SCRIPT);
        project.write("plugins/http.drip", HTTP);
        project.write("plugins/http_android/http_android.drip", HTTP_ANDROID);
        project.write("plugins/http_android/plugin.drip", NEEDS_INTERNET);
        project.write(
            "plugins/http_android/native/HttpAnswer.kt",
            "class HttpAnswer",
        );
        project.write("AndroidManifest.xml", &manifest(&["INTERNET"]));
        assert!(project.drip(&["keys", "app.drip", "--no-passphrase"]).0);
        project
    }

    fn with_camera(&self) {
        self.write("plugins/camera/camera.drip", CAMERA);
        self.write("plugins/camera/plugin.drip", NEEDS_CAMERA);
        self.write("plugins/camera/native/lib.rs", "pub struct CameraAnswer;");
        self.write("AndroidManifest.xml", &manifest(&["INTERNET", "CAMERA"]));
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> Vec<u8> {
        std::fs::read(self.0.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
    }

    fn drip(&self, args: &[&str]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
        // Drip's own repository is around these folders, and none of them is its business.
        let command = command.env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"));
        let out = command.args(args).current_dir(&self.0).output().unwrap();
        let text = [out.stdout, out.stderr].map(|it| String::from_utf8(it).unwrap());
        (out.status.success(), text.concat().replace(NO_GIT, ""))
    }

    fn release(&self) -> String {
        let (good, text) = self.drip(&["release", "app.drip", "AndroidManifest.xml", "--yes"]);
        assert!(good, "{text}");
        text
    }

    fn refused(&self) -> String {
        let (good, text) = self.drip(&["release", "app.drip", "AndroidManifest.xml", "--yes"]);
        assert!(!good, "{text}");
        text
    }

    /// What `--try` says, and that it changes no file.
    fn tried(&self) -> (bool, String) {
        let before = self.files();
        let said = self.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
        assert!(self.files() == before, "it wrote something");
        said
    }

    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let (mut files, mut left) = (vec![], vec![self.0.clone()]);
        while let Some(folder) = left.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    left.push(path);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    files.push((path, bytes));
                }
            }
        }
        files.sort();
        files
    }

    /// Without what git keeps for itself.
    fn files_but_git(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = self.files();
        files.retain(|it| !it.0.starts_with(self.0.join(".git")));
        files
    }

    fn build(&self, number: u32) -> List {
        List::decode(&self.read(&format!("release/builds/{number}.list"))).unwrap()
    }

    /// A phone with this app build. `name` is the folder of what it keeps.
    fn phone(&self, name: &str, build: u32) -> (Releases, Option<List>) {
        let second = self.read(".keys/second.der");
        let verify = Box::new(drip_release::verify);
        let folder = self.0.join(name);
        let (releases, runs) = Releases::start(&folder, self.build(build), second, verify).unwrap();
        (releases, runs.map(|it| it.list))
    }

    /// Looks for an update, as the app's native code does.
    fn look(&self, releases: &mut Releases) -> Result<Next, Error> {
        let (mut download, mut want) = Download::new(releases, None);
        loop {
            let Ok(raw) = std::fs::read(self.0.join("release/server").join(&want.path)) else {
                match download.missing(releases)? {
                    Next::Get(next) => {
                        want = next;
                        continue;
                    }
                    done => return Ok(done),
                }
            };
            let file = if want.path.ends_with(".gz") {
                match drip_server::pack::gunzip(&raw, want.most as usize) {
                    Ok(plain) => plain,
                    Err(_) => match download.missing(releases)? {
                        Next::Get(next) => {
                            want = next;
                            continue;
                        }
                        done => return Ok(done),
                    },
                }
            } else {
                raw
            };
            let from = want.from as usize;
            let to = file.len().min(from + want.most as usize);
            download.piece(releases, want.from, &file[from..to])?;
            match download.ended(releases, None)? {
                Next::Get(next) => want = next,
                done => return Ok(done),
            }
        }
    }

    /// What the module of a release asks for.
    fn asks(&self, list: &List) -> Vec<String> {
        let path = format!("release/server/files/{}", list.files[0].name);
        let module = drip_code::decode(&self.read(&path)).unwrap();
        module.effects.into_iter().map(|it| it.name).collect()
    }
}

/// The lines before the ones that say where the files are.
fn decided(text: &str) -> String {
    let lines = text.lines().filter(|line| !line.starts_with("release/"));
    lines.map(|line| format!("{line}\n")).collect()
}

#[test]
fn only_what_needs_the_store_goes_there() {
    let project = Project::new("ways");
    // Android may already have shipped an APK before the first Drip release.
    let android = manifest(&["INTERNET"]).replace(
        "<manifest ",
        "<manifest android:versionCode=\"2\" android:versionName=\"2.0\" ",
    );
    project.write("AndroidManifest.xml", &android);
    let first = project.release();
    assert_eq!(
        first,
        "Release 1, version 1.0\nThe store needs build 1:\n  no build is in the store yet\n\
         New web addresses that the app may ask:\n  a.com\n\
         release/app goes into the app for the store (Drip build 1, version 1.0). Android takes `versionCode` and `versionName` from the manifest\n"
    );
    assert_eq!(project.read("release/app/version"), b"1.0");
    assert_eq!(
        project.read("release/app/release.list"),
        project.read("release/builds/1.list")
    );
    let build = project.build(1);
    let module = project.read(&format!("release/app/files/{}", build.files[0].name));
    assert_eq!(sha256(&module), build.files[0].name);
    let saved: Vec<_> = build.saved.iter().collect();
    assert_eq!(saved, [(&"app.found".to_string(), &Type::Text)]);
    assert_eq!(
        project.release(),
        "Nothing has changed since the last release\n"
    );

    // Drip code, also with a new address.
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/new\""));
    let text = project.release();
    let starts = "Release 2, version 1.1\nOver the air to build 1: 1 file, ";
    assert!(text.starts_with(starts), "{text}");
    assert!(
        text.contains("bytes\nNo new web addresses\nrelease/server is for the web"),
        "{text}"
    );
    project.write("app.drip", &SCRIPT.replace("a.com", "b.com"));
    let text = project.release();
    assert!(
        text.starts_with("Release 3, version 1.2\nOver the air to build 1: "),
        "{text}"
    );
    assert!(
        text.contains("New web addresses that the app may ask:\n  b.com\n"),
        "{text}"
    );
    // A comment changes nothing, and neither does a page about the plugin.
    project.write(
        "app.drip",
        &format!("// Hello\n{}", SCRIPT.replace("a.com", "b.com")),
    );
    project.write("plugins/http_android/README.md", "Read me");
    assert_eq!(
        project.release(),
        "Nothing has changed since the last release\n"
    );

    // A native half.
    project.write(
        "plugins/http_android/native/HttpAnswer.kt",
        "class HttpAnswer // repaired",
    );
    assert_eq!(
        decided(&project.release()),
        "Release 4, version 2.0\nNothing new for build 1\nThe store needs build 2:\n  \
         the native half of http_android changed\nNo new web addresses\n"
    );
    // A permission alone.
    project.write("AndroidManifest.xml", &manifest(&["INTERNET", "VIBRATE"]));
    let text = decided(&project.release());
    assert!(
        text.contains("build 3:\n  the permission android.permission.VIBRATE is new\n"),
        "{text}"
    );
    let line = "<uses-permission android:name=\"android.permission.VIBRATE\" />";
    let warning = "Warning: the app has the permission android.permission.VIBRATE, and nothing in its scripts uses it";
    assert!(text.contains(warning) && text.contains(line), "{text}");
    // Both ways at once: a repair of the scripts goes to everyone.
    project.write(
        "plugins/http_android/native/HttpAnswer.kt",
        "class HttpAnswer // again",
    );
    project.write("app.drip", SCRIPT);
    let text = decided(&project.release());
    assert!(
        text.starts_with("Release 6, version 4.0\nOver the air to builds 1, 2: "),
        "{text}"
    );
    assert!(text.contains("Over the air to build 3: "), "{text}");
}

#[test]
fn updates_need_the_internet_whatever_the_scripts_do() {
    let project = Project::new("internet");
    project.write("app.drip", "saved a = 1\nfn main() { a += 1 }\n");
    let text = project.release();
    assert!(!text.contains("Warning"), "{text}");
    project.write("AndroidManifest.xml", &manifest(&[]));
    let text = project.release();
    let line = "add this line to AndroidManifest.xml: <uses-permission android:name=\"android.permission.INTERNET\" />";
    assert!(
        text.contains("its phones never get an update") && text.contains(line),
        "{text}"
    );
}

#[test]
fn each_build_gets_the_release_that_fits() {
    let project = Project::new("scanner");
    project.release();
    project.with_camera();
    project.write("app.drip", SCANNER);
    let text = project.release();
    // The old build keeps typing, and the store gets the camera.
    assert!(
        text.starts_with("Release 2, version 2.0\nOver the air to build 1: "),
        "{text}"
    );
    for why in [
        "the native half of camera is new",
        "the effect camera.Camera.scan is new",
        "the event camera.Camera.code is new",
        "the permission android.permission.CAMERA is new",
    ] {
        assert!(text.contains(&format!("\n  {why}\n")), "{text}");
    }
    project.write(
        "app.drip",
        &SCANNER.replace("found = Camera", "found = \"\"  found = Camera"),
    );
    project.write("app.drip", &project_text(&project, "/typed", "/by/hand"));
    let text = project.release();
    assert!(text.contains("Over the air to build 1: 1 file"), "{text}");
    assert!(text.contains("Over the air to build 2: 1 file"), "{text}");
    let (one, two) = (project.build(1).short_name(), project.build(2).short_name());
    assert_ne!(one, two);

    let mut asks = vec![];
    for (name, build) in [("old", 1), ("new", 2)] {
        let (mut phone, runs) = project.phone(name, build);
        assert_eq!(runs, None);
        assert_eq!(project.look(&mut phone), Ok(Next::Ready));
        drop(phone);
        let (mut phone, runs) = project.phone(name, build);
        phone.shown().unwrap();
        assert_eq!(project.look(&mut phone), Ok(Next::Nothing));
        let list = runs.unwrap();
        assert_eq!((list.app.as_str(), list.number), ("in.example", 3));
        asks.push((project.asks(&list), list.permissions.len()));
    }
    assert_eq!(asks[0], (vec!["http.Http.get a.com".to_string()], 1));
    // Its other branch isn't there, and so it reaches no address either. The user has to allow the camera first.
    let mut names = asks[1].clone();
    names.0.sort();
    let wanted = [
        "Permission.ask",
        "Permission.state",
        "Phone.has_screen",
        "camera.Camera.scan",
    ];
    assert_eq!(names, (wanted.map(String::from).to_vec(), 1));

    // The one for the new build is refused by a phone with the old one.
    let (mut phone, _) = project.phone("wrong", 1);
    let wrong = project.read(&format!("release/server/{two}/0.list"));
    let error = phone.offer(&wrong).unwrap_err().to_string();
    assert_eq!(
        error,
        "this app build can't run it: the effect camera.Camera.scan is missing, \
         the permission android.permission.CAMERA is missing"
    );
}

fn project_text(project: &Project, from: &str, to: &str) -> String {
    String::from_utf8(project.read("app.drip"))
        .unwrap()
        .replace(from, to)
}

#[test]
fn what_a_build_lacks_does_not_build() {
    let project = Project::new("lacks");
    project.release();
    project.with_camera();
    project.write("release/gone", "app.found\n");
    let bare = "use camera\nfn main() {\n  Camera.scan() else { return }\n}\n";
    project.write("app.drip", bare);
    assert_eq!(
        project.refused(),
        "app.drip:3:3: `Camera.scan` isn't in build 1 of the app\n  3 |   Camera.scan() else { return }\n    \
         |   ^^^^^^^^^^^^^\n  Fix: write `if has Camera.scan { .. } else { .. }` around it. When nobody uses build 1 \
         any more, take it out of `release/builds`\n  Or: add `--partial`, and build 1 gets the files that it can run\n"
    );
    // Nothing was written, and nobody uses build 1 any more.
    assert!(!project.0.join("release/builds/2.list").exists());
    std::fs::remove_file(project.0.join("release/builds/1.list")).unwrap();
    let text = project.release();
    assert!(text.contains("The store needs build 2"), "{text}");

    // Nobody does it.
    project.write(
        "plugins/camera/camera.drip",
        &CAMERA.replace("answer Camera\n", ""),
    );
    let text = project.refused();
    assert!(
        text.contains("app.drip:3:3: No plugin does the work of `Camera.scan`\n"),
        "{text}"
    );
    assert!(
        text.ends_with("Fix: add a plugin that says `answer Camera`\n"),
        "{text}"
    );
}

#[test]
fn a_permission_is_never_missing_in_silence() {
    let project = Project::new("permission");
    project.release();
    project.with_camera();
    project.write("app.drip", SCANNER);
    project.write("AndroidManifest.xml", &manifest(&["INTERNET"]));
    assert_eq!(
        project.refused(),
        "app.drip:6:32: `Camera.scan` needs the permission android.permission.CAMERA, and the app doesn't have it\n  \
         6 |   if has Camera.scan { found = Camera.scan() else { return } }\n    \
         |                                ^^^^^^^^^^^^^\n  \
         Fix: add this line to AndroidManifest.xml: <uses-permission android:name=\"android.permission.CAMERA\" />\n"
    );
    project.with_camera();
    project.release();

    // Later the camera also wants to hear. The build in the store can scan, but has no permission for that.
    let more = NEEDS_CAMERA.replace(
        "  min",
        "  permission: \"android.permission.RECORD_AUDIO\" for Camera\n  min",
    );
    project.write("plugins/camera/plugin.drip", &more);
    assert!(
        project
            .refused()
            .contains("needs the permission android.permission.RECORD_AUDIO")
    );
    project.write(
        "AndroidManifest.xml",
        &manifest(&["INTERNET", "CAMERA", "RECORD_AUDIO"]),
    );
    let text = project.release();
    let only = "Only with an app from the store for build 2:\n  the permission android.permission.RECORD_AUDIO is missing\n";
    assert!(text.contains(only), "{text}");
    assert!(
        text.contains("  the permission android.permission.RECORD_AUDIO is new\n"),
        "{text}"
    );
    // So its phones find nothing new.
    let (mut phone, _) = project.phone("phone", 2);
    assert_eq!(project.look(&mut phone), Ok(Next::Nothing));
}

/// Each file says what it names of Android, and each build keeps the list that it was made with.
#[test]
fn an_app_says_what_scripts_may_name_of_android() {
    let project = Project::new("android_names");
    project.write(
        "plugins/os/os.drip",
        "pub effect Os(part: text) { tell(step: text) }\npub settings {\n  /// What the app may use.\n  allow: text = \"\" from 0 to 100\n}\nanswer Os\n",
    );
    project.write(
        "plugins/os/native/OsAnswer.kt",
        "package plugin.os\nclass OsAnswer(private val app: App) : Os\n",
    );
    project.write(
        "plugins/os/plugin.drip",
        "android {\n  names: allow\n  always: java.util\n  never: java.lang.Runtime\n}\n",
    );
    let app = |first: &str, steps: &str| {
        let text = format!(
            "use os\n{first}\nscreen Home() {{ button(\"Go\") {{ {steps} }} }}\nfn main() {{ open(Home()) }}\n"
        );
        project.write("app.drip", &text);
    };
    let reload =
        "Os.tell(\"android.webkit.WebView.reload()\")  Os.tell(\"java.util.ArrayList.new()\")";
    app("", reload);
    let refused = project.refused();
    assert!(
        refused.contains("This file doesn't say that it uses `android.webkit.WebView`")
            && refused.contains("Fix: write `needs Os(\"android.webkit.WebView\")` at its top"),
        "{refused}"
    );
    app("needs Os(\"android.webkit\")", reload);
    project.release();
    // Something else of the same package comes over the air.
    let stop = "Os.tell(\"android.webkit.WebView.stopLoading()\")";
    app("needs Os(\"android.webkit\")", stop);
    let text = project.release();
    assert!(!text.contains("Only with an app from the store"), "{text}");
    // Another file says it only for itself.
    let intent = "Os.tell(\"android.content.Intent.new()\")";
    let one = "pub fn one() { Os.tell(\"android.content.Intent.new()\") }\n";
    project.write(
        "plugins/one.drip",
        &format!("use os\nneeds Os(\"android.content.Intent\")\n{one}"),
    );
    app("use one\nneeds Os(\"android.webkit\")", intent);
    let refused = project.refused();
    assert!(
        refused.contains("This file doesn't say that it uses `android.content.Intent`"),
        "{refused}"
    );
    // It needs a new app, and the old one doesn't get what it would refuse.
    app("use one\nneeds Os(\"android.webkit\")", "one.one()");
    let text = project.release();
    assert!(
        text.contains("Only with an app from the store for build 1"),
        "{text}"
    );
    assert!(
        text.contains("the app doesn't allow `android.content.Intent`"),
        "{text}"
    );
    // The app can also allow something in all of its files.
    app("settings os { allow: \"android.webkit\" }", stop);
    project.release();
    // Nothing allows what leads around the list.
    let run = "Os.tell(\"java.lang.Runtime.getRuntime()\")";
    app("settings os { allow: \"all\" }", run);
    let refused = project.refused();
    assert!(
        refused.contains("No script may use `java.lang.Runtime`"),
        "{refused}"
    );
    app("settings os { allow: \"web\" }", stop);
    assert!(
        project
            .refused()
            .contains("`web` in `settings os { allow }` isn't a package or a class of Android")
    );
    // Only a name that is written as a whole can be looked at.
    app("needs Os(\"webkit\")", stop);
    let refused = project.refused();
    assert!(
        refused.contains("`webkit` isn't a package or a class of Android"),
        "{refused}"
    );
}

/// What a script fills in needs a class in the APK, so an older build doesn't get it over the air.
#[test]
fn a_build_has_the_classes_that_scripts_fill_in() {
    let project = Project::new("extends");
    project.write(
        "plugins/os/os.drip",
        "pub enum Value { Whole(int) }\npub type Listener { type: text, with: [Value] = [], also: [text] = [] }\npub effect Os(part: text) { tell(it: Listener) }\npub settings {\n  /// What the app may use.\n  allow: text = \"\" from 0 to 100\n}\nanswer Os\n",
    );
    project.write(
        "plugins/os/native/OsAnswer.kt",
        "package plugin.os\nclass OsAnswer(private val app: App) : Os\n",
    );
    project.write(
        "plugins/os/plugin.drip",
        "android {\n  names: allow\n  always: java.util, java.lang\n  extends: android.webkit.WebViewClient\n}\n",
    );
    let made = |class: &str, also: &str, more: &str| {
        let text = format!(
            "use os\nneeds Os(\"android.webkit\")\n{more}screen Home() {{ button(\"Go\") {{ Os.tell(os.Listener {{ type: \"{class}\"{also} }}) }} }}\nfn main() {{ open(Home()) }}\n"
        );
        project.write("app.drip", &text);
    };
    let app = |class: &str, more: &str| made(class, "", more);
    app("java.lang.Runnable", "");
    project.release();
    // The plugin has this class for every app, and an interface works without one.
    for class in ["android.webkit.WebViewClient", "java.util.Comparator"] {
        app(class, "");
        let text = project.release();
        assert!(!text.contains("Only with an app from the store"), "{text}");
    }
    // This one is in the next build only.
    app("java.util.TimerTask", "");
    let text = project.release();
    assert!(
        text.contains("Only with an app from the store for build 1")
            && text.contains("its APK has no class that extends `java.util.TimerTask`"),
        "{text}"
    );
    // A file that names a class brings it into the build, also when nothing uses it yet. Then an update can.
    let later = "fn later() -> os.Listener { os.Listener { type: \"java.util.TimerTask\" } }\n";
    let _ = std::fs::remove_dir_all(project.0.join("release"));
    app("java.lang.Runnable", later);
    project.release();
    app("java.util.TimerTask", "");
    let text = project.release();
    assert!(!text.contains("for build 1:"), "{text}");
    // Another constructor of a class and an interface besides are something else for the APK.
    let runs = ", also: [\"java.lang.Runnable\"]";
    let steps = ", with: [.Whole(1)]";
    for (class, also, lacks) in [
        (
            "java.util.TimerTask",
            runs,
            "java.util.TimerTask + java.lang.Runnable",
        ),
        ("java.util.Random(long)", steps, "java.util.Random(long)"),
    ] {
        made(class, also, "");
        let text = project.release();
        let why = format!("its APK has no class that extends `{lacks}`");
        assert!(text.contains(&why), "no\n{why}\nin\n{text}");
    }
}

/// The phone's storage, which only old versions of Android ask about.
#[test]
fn a_permission_ends_with_a_version_of_android() {
    let project = Project::new("ends");
    project.release();
    project.with_camera();
    project.write("app.drip", SCANNER);
    let write = "  permission: \"android.permission.WRITE_EXTERNAL_STORAGE\" up_to 28 for Camera.scan\n  min";
    project.write(
        "plugins/camera/plugin.drip",
        &NEEDS_CAMERA.replace("  min", write),
    );
    let refused = project.refused();
    let line = "add this line to AndroidManifest.xml: \
                <uses-permission android:name=\"android.permission.WRITE_EXTERNAL_STORAGE\" android:maxSdkVersion=\"28\" />\n";
    assert!(refused.contains(line), "{refused}");
    let upto = |newest: &str| {
        let all = manifest(&["INTERNET", "CAMERA", "WRITE_EXTERNAL_STORAGE"]);
        let end = format!("STORAGE\" android:maxSdkVersion=\"{newest}\"");
        project.write("AndroidManifest.xml", &all.replace("STORAGE\"", &end));
    };
    upto("27");
    assert!(project.refused().contains(line));
    // The app in the store has it for longer than the plugin needs it, and so an update for that one lacks nothing.
    upto("30");
    let text = project.release();
    assert!(!text.contains("nothing in its scripts uses it"), "{text}");
    let more = SCANNER.replace("found = Camera", "found = \"\"  found = Camera");
    project.write("app.drip", &more);
    let text = project.release();
    assert!(!text.contains("STORAGE"), "{text}");
    // It runs on no phone that asks about it.
    let new = manifest(&["INTERNET", "CAMERA"]).replace("\"26\"", "\"29\"");
    project.write("AndroidManifest.xml", &new);
    let text = project.release();
    assert!(!text.contains("needs the permission"), "{text}");
}

/// The call itself brings Android's question, so it needs a way to hear a no.
#[test]
fn what_the_user_can_refuse_has_to_be_able_to_fail() {
    let project = Project::new("refused");
    project.with_camera();
    let effects = |script: &str| {
        project.write("app.drip", script);
        let (good, said) = project.drip(&["build", "app.drip", "out/app"]);
        assert!(good, "{said}");
        let module = drip_code::decode(&project.read("out/app")).unwrap();
        let names = module.effects.into_iter().map(|it| it.name);
        names.collect::<Vec<String>>()
    };
    let asks = effects(SCANNER);
    for name in ["Permission.ask", "camera.Camera.scan"] {
        assert!(asks.iter().any(|it| it == name), "{asks:?}");
    }
    // The web needs no yes.
    let asks = effects(SCRIPT);
    assert!(asks.iter().all(|it| !it.contains("Permission")), "{asks:?}");

    project.write("app.drip", SCANNER);
    let told = CAMERA.replace("  on code", "  focus(at: int)  on code");
    project.write("plugins/camera/camera.drip", &told);
    let all = NEEDS_CAMERA.replace("Camera.scan", "Camera");
    project.write("plugins/camera/plugin.drip", &all);
    let why = "plugins/camera/plugin.drip: line 2: the user can say no to android.permission.CAMERA, and `Camera.focus` has no way to fail\n  \
               Fix: write a `!` after its result, or `-> nil!` when it has none\n";
    assert_eq!(project.refused(), why);
    assert_eq!(
        project.drip(&["build", "app.drip", "out/app"]),
        (false, why.into())
    );
}

#[test]
fn a_plugin_that_is_not_right_says_why() {
    let project = Project::new("plugin");
    project.with_camera();
    // Nobody hears of it as long as the app doesn't use the plugin.
    project.write("plugins/camera/plugin.drip", "permission: CAMERA\n");
    let (good, said) = project.tried();
    assert!(good, "{said}");
    project.write("app.drip", SCANNER);
    let about = "plugins/camera/plugin.drip";
    project.write(about, &NEEDS_CAMERA.replace("Camera.scan", "Camera.scn"));
    let nothing =
        "plugins/camera/plugin.drip: line 2: the plugin does nothing that is called `Camera.scn`\n";
    assert_eq!(project.refused(), nothing);
    project.write(about, "permission: CAMERA\n");
    assert!(
        project
            .refused()
            .starts_with("plugins/camera/plugin.drip: line 1: ")
    );
    project.write(about, &NEEDS_CAMERA.replace("24", "30"));
    let text = project.refused();
    assert!(
        text.starts_with("The plugin `camera` needs Android 30, and the app also runs on 26\n"),
        "{text}"
    );
    project.write(about, NEEDS_CAMERA);
    std::fs::remove_dir_all(project.0.join("plugins/camera/native")).unwrap();
    assert!(
        project
            .refused()
            .contains("there is no `plugins/camera/native` with its code")
    );
    project.write("AndroidManifest.xml", "<manifest>\n<x>\n</manifest>");
    assert!(
        project
            .refused()
            .starts_with("AndroidManifest.xml: line 1: ")
    );
}

/// Only the plugin that `app.drip` picks counts, with its code and its permissions.
#[test]
fn the_plugin_that_was_picked_does_the_work() {
    let project = Project::new("picked");
    project.write("plugins/http_other/http_other.drip", HTTP_ANDROID);
    let nfc = NEEDS_INTERNET.replace("INTERNET", "NFC");
    project.write("plugins/http_other/plugin.drip", &nfc);
    project.write(
        "plugins/http_other/native/HttpAnswer.kt",
        "class HttpAnswer",
    );
    assert!(project.refused().contains("Two plugins do `Http`"));
    project.write(
        "app.drip",
        &format!("answer Http with http_android\n{SCRIPT}"),
    );
    project.release();
    assert!(
        project
            .build(1)
            .permissions
            .contains("android.permission.INTERNET")
    );
    project.write(
        "app.drip",
        &format!("answer Http with http_other\n{SCRIPT}"),
    );
    assert!(project.refused().contains("android.permission.NFC"));

    // The one that wasn't picked does something else too that the app uses, so its lines for `Http` are only idle.
    project.write("plugins/clip.drip", "pub effect Clip { copy() -> nil }\n");
    project.write(
        "plugins/http_other/http_other.drip",
        "use http\nuse clip\nanswer Http\nanswer Clip\n",
    );
    project.write(
        "plugins/http_other/native/ClipAnswer.kt",
        "class ClipAnswer",
    );
    project.write(
        "app.drip",
        &format!("use clip\nanswer Http with http_android\n{SCRIPT}"),
    );
    project.release();
    project.write(
        "plugins/http_other/plugin.drip",
        &nfc.replace("Http", "Http.got"),
    );
    assert!(
        project
            .refused()
            .contains("nothing that is called `Http.got`")
    );
}

/// A native view is in the app from the store, with the permissions that its plugin asks for it.
#[test]
fn a_native_view_needs_the_store() {
    let project = Project::new("view");
    project.release();
    let map = "pub view Map(place: text) { phone(\"Map\", place: place) }\n";
    let needs = "android {\n  permission: \"android.permission.NFC\" for Map\n}\n";
    project.write("plugins/maps/maps.drip", map);
    project.write("plugins/maps/plugin.drip", needs);
    let shows = |more: &str| {
        let app = SCRIPT.replace("fn main() {", "fn main() {\n  open(Home())\n ");
        let map = "if has maps.Map { maps.Map(\"Vellore\") } else { text(\"Vellore\") }";
        project.write(
            "app.drip",
            &format!("use maps\nscreen Home() {{ {map}  {more} }}\n{app}"),
        );
    };
    shows("");
    assert!(
        project
            .refused()
            .contains("there is no `plugins/maps/native` with its code")
    );
    project.write("plugins/maps/native/Map.kt", "class Map");
    let refused = project.refused();
    let why = "`maps.Map` needs the permission android.permission.NFC";
    assert!(refused.contains(why), "{refused}");
    project.write("AndroidManifest.xml", &manifest(&["INTERNET", "NFC"]));
    // Where the view isn't there yet, the app shows the text.
    let text = decided(&project.release());
    assert!(
        text.contains("Over the air to build 1: ") && text.contains("The store needs build 2:"),
        "{text}"
    );
    // Without a `has`, it would be missing in build 1.
    shows("maps.Map(\"Chennai\")");
    let refused = project.refused();
    assert!(
        refused.contains("The native view `maps.Map` isn't in build 1"),
        "{refused}"
    );
    // An update that gives it something else needs another build too, and `has` tells the two apart.
    shows("");
    let more =
        "pub view Map(place: text) { phone(\"Map\", place: place, pick: () => { return }) }\n";
    project.write("plugins/maps/maps.drip", more);
    let text = decided(&project.release());
    assert!(text.contains("The store needs build 3:"), "{text}");
    // Nobody uses the first build any more, which hasn't the view at all.
    std::fs::remove_file(project.0.join("release/builds/1.list")).unwrap();
    shows("maps.Map(\"Chennai\")");
    let refused = project.refused();
    assert!(
        refused.contains("The native view `maps.Map` in build 2 of the app gets other inputs"),
        "{refused}"
    );
    // So does one that holds other views now.
    shows("");
    let holds = "pub view Map(place: text) {\n  \
                   phone(\"Map\", place: place, pick: () => { return }) { text(place) }\n}\n";
    project.write("plugins/maps/maps.drip", holds);
    let text = decided(&project.release());
    assert!(text.contains("The store needs build 4:"), "{text}");
}

/// An answer in Drip is in the scripts, so an app from before it takes it over the air. An effect that is only told is in the list,
/// because the build has to know it.
#[test]
fn an_answer_in_drip_comes_over_the_air() {
    let project = Project::new("in-drip");
    project.release();
    let track = "pub effect Track { event(name: text) }\n";
    let app = SCRIPT.replace("fn main() {", "fn main() {\n  Track.event(\"opened\")\n ");
    project.write("app.drip", &format!("use track\n{app}"));
    project.write("plugins/track.drip", track);
    let refused = project.refused();
    assert!(
        refused.contains("No plugin does the work of `Track.event`"),
        "{refused}"
    );
    let send = "answer Track { event(name: text) { Http.get(\"/{name}\") else { return } } }\n";
    let needs = "use http\nneeds Http(\"a.com\")\n";
    project.write("plugins/track.drip", &format!("{needs}{track}{send}"));
    let said = project.release();
    assert!(!said.contains("versionCode"), "{said}");
    // The app picks native code instead, and that needs the store.
    project.write(
        "plugins/track_android/track_android.drip",
        "use track\nanswer Track\n",
    );
    project.write(
        "plugins/track_android/native/TrackAnswer.kt",
        "class TrackAnswer",
    );
    let refused = project.refused();
    assert!(
        refused.contains("`Track.event` isn't in build 1"),
        "{refused}"
    );
    let app = app.replace(
        "Track.event(\"opened\")",
        "if has Track.event { Track.event(\"opened\") }",
    );
    project.write("app.drip", &format!("use track\n{app}"));
    let said = project.release();
    assert!(said.contains("versionCode"), "{said}");
    let list = project.build(2);
    let told = |it: &&_| *it == "track.Track.event";
    assert!(
        list.features
            .keys()
            .map(|it| &*it.name)
            .find(told)
            .is_some()
    );
}

/// The list says what native code has to do for a call with a block.
#[test]
fn what_is_opened_for_a_block_is_in_the_list() {
    let project = Project::new("opened");
    let camera = "pub type Session { }\npub effect Camera {\n  open<T>(light: bool, run: (Session) -> T!) -> T!\n  \
                  scan(from: Session) -> text!\n}\nanswer Camera\n";
    project.with_camera();
    project.write("plugins/camera/camera.drip", camera);
    let app = "use camera\nsaved found = \"\"\nfn main() {\n  \
               found = Camera.open(true) { it => Camera.scan(it) } else { return }\n}\n";
    project.write("app.drip", app);
    project.release();
    let list = project.build(1);
    let open = list
        .features
        .iter()
        .find(|it| it.0.name.ends_with("Camera.open"));
    let look = open.expect("the app opens it").1;
    assert_eq!(look.inputs.len(), 1);
    let opened = Type::Named("camera.Session".into()).into();
    let error = Type::Named("Error".into()).into();
    assert_eq!(look.result, Type::Fail(opened, error));
}

#[test]
fn an_app_with_screens_is_released() {
    let project = Project::new("screens");
    let app = |text: &str| {
        format!(
            "use http\nneeds Http(\"a.com\")\nfn main() {{ open(Home()) }}\n\
             screen Home() {{\n  state found = \"\"\n  on every(1m) {{ found = Http.get(\"/\") else {{ return }} }}\n  \
             card {{ Row(found) }}\n  button(\"{text}\") {{ go(Home()) }}\n}}\n\
             view Row(name: text) {{ text(name) }}\non every(5m) {{ toast(\"still here\") }}\n"
        )
    };
    project.write("app.drip", &app("More"));
    let text = project.release();
    assert!(text.contains("The store needs build 1"), "{text}");
    project.write("app.drip", &app("Next"));
    let text = project.release();
    assert!(!text.contains("The store needs"), "{text}");
    // An older engine that can't draw a card gets no release with one.
    let list = project.build(1);
    let own = |name: &str| list.features.keys().any(|it| it.name == name);
    assert!(own("draw.card") && own("every") && !own("view app.Row"));
}

#[test]
fn a_lost_key_is_replaced_with_the_second_one() {
    let project = Project::new("key");
    project.release();
    let second = project.0.join("elsewhere.pem");
    std::fs::rename(project.0.join(".keys/second.pem"), &second).unwrap();
    // Never replaces a key by itself.
    assert!(!project.drip(&["keys", "app.drip", "--no-passphrase"]).0);
    std::fs::remove_file(project.0.join(".keys/release.pem")).unwrap();
    assert!(project.refused().contains("`drip keys app.drip` makes it"));
    let (good, text) = project.drip(&["keys", "app.drip", "--no-passphrase"]);
    assert!(
        good && text.contains("signed with the second key"),
        "{text}"
    );
    assert!(
        project
            .refused()
            .contains("the second key signs this release")
    );
    let args = [
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "elsewhere.pem",
        "--yes",
    ];
    let (good, text) = project.drip(&args);
    assert!(good && text.contains("  the first key is new\n"), "{text}");
    let (good, text) = project.drip(&args);
    assert!(!good && text.contains("isn't needed"), "{text}");

    // The next one is signed with the new key, and an old phone takes both, one after the other.
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/new\""));
    let text = project.release();
    assert!(text.contains("Over the air to builds 1, 2: "), "{text}");
    for number in [2, 3] {
        let (mut phone, _) = project.phone("phone", 1);
        phone.shown().unwrap();
        assert_eq!(project.look(&mut phone), Ok(Next::Ready));
        drop(phone);
        let runs = project.phone("phone", 1).1.unwrap();
        assert_eq!((runs.number, runs.key.turn), (number, 1));
    }
    assert_eq!(Name::read(&sha256(b"a").to_string()), Some(sha256(b"a")));
}

/// Nothing that people saved is lost because of a new name, unless the developer says so.
#[test]
fn a_saved_value_that_is_gone_stops_the_release() {
    let project = Project::new("gone");
    let script = "type Id = new text\nsaved weekly: [Id] = []\nsaved size = 1\n\
                  scope Account(key id: Id) { saved pins: private [int] = [] }\n\
                  fn main() {\n  weekly = []\n  size = 2\n  Account.open(Id(\"a\")).pins = [1]\n}\n";
    project.write("app.drip", script);
    project.release();

    let renamed = script.replace("weekly", "per_week");
    project.write("app.drip", &renamed);
    let why = "\
saved `app.weekly` is gone, so people lose what they have in it. In release 1 it was `[app.Id]`
  `app.per_week` is new and has the same type. If it is the old one, write `was weekly` at the end of its line
  Fix: write it again. Or if all of it may go, add this line to `release/gone`: app.weekly
";
    assert_eq!(project.refused(), why);
    // Of another account, or of none.
    let whole = "app.pins in app.Account(text)";
    for (from, to) in [
        ("Account(key id: Id)", "Account(key id: int)"),
        (
            "scope Account(key id: Id) { saved",
            "scope Account(key id: Id) { state x = 1 }\nscope Other(key id: Id) { saved",
        ),
    ] {
        let to = script.replace(from, to);
        let to = match to.contains("Other") {
            true => to.replace("Account.open", "Other.open"),
            false => to.replace("Id(\"a\")", "1"),
        };
        project.write("app.drip", &to);
        let why = project.refused();
        let line = format!("`release/gone`: {whole}\n");
        assert!(
            why.ends_with(&line) && why.matches("Fix").count() == 1,
            "{why}"
        );
    }

    // It's still in the source, so it isn't gone. Another `new text` as the key finds the same, and so does what isn't private.
    let unused = script.replace("  weekly = []\n", "");
    let unused = unused.replace("type Id", "type Name = new text\ntype Id");
    let unused = unused
        .replace("key id: Id", "key id: Name")
        .replace("Id(\"a\")", "Name(\"a\")");
    project.write("app.drip", &unused.replace("private [int]", "[int]"));
    project.release();

    project.write("app.drip", &renamed);
    project.write("release/gone", "app.weekly\n");
    project.release();
    // Every later one still says that it's meant.
    project.write("app.drip", &renamed.replace("size = 2", "size = 3"));
    project.release();
    project.write("release/gone", "");
    // By now `per_week` isn't new any more.
    let mut lines: Vec<&str> = why.lines().collect();
    lines.remove(1);
    assert_eq!(project.refused().lines().collect::<Vec<_>>(), lines);
    // And the old name can't come back as something else.
    project.write("release/gone", "app.weekly\n");
    project.write("app.drip", &script.replace("weekly: [Id]", "weekly: [int]"));
    let why = project.refused();
    assert!(
        why.contains("saved app.weekly: it has another type, unlike in release 1"),
        "{why}"
    );
}

/// An app that doesn't use a plugin any more loses what the plugin kept, so somebody has to say that this is meant.
#[test]
fn what_an_unused_plugin_saved_does_not_go_in_silence() {
    let project = Project::new("gone-plugin");
    let does = format!("{HTTP_ANDROID}saved asked = 0\non App.active {{ asked += 1 }}\n");
    project.write("plugins/http_android/http_android.drip", &does);
    project.release();
    project.write(
        "app.drip",
        "saved found = \"\"\nfn main() { found = \"a\" }\n",
    );
    let why = project.refused();
    assert!(
        why.starts_with("saved `http_android.asked` is gone") && why.matches("Fix").count() == 1,
        "{why}"
    );
    project.write("release/gone", "http_android.asked\n");
    project.release();
}

/// It's the same for what views and screens keep: by the names of the view and of the value, and by what tells two views apart.
#[test]
fn a_view_with_another_name_stops_the_release_too() {
    let project = Project::new("gone-in-views");
    let script = "type Stop { key id: text, name: text }\n\
                  view Row(stop: Stop) {\n  saved open = false\n  button(stop.name) { open = !open }\n}\n\
                  screen Stops(day: int) {\n  saved filter = \"all\"\n  button(filter) { filter = \"few\" }\n  \
                  Row(Stop { id: \"a\", name: \"Ada\" })\n}\n\
                  fn main() { go(Stops(1)) }\n";
    project.write("app.drip", script);
    project.release();
    // Another place on the screen, and another input of a view that isn't its key.
    let moved = script.replace("  Row(", "  text(\"new\")\n  Row(");
    let moved = moved.replace("Row(stop: Stop", "Row(stop: Stop, count: int = 1");
    project.write("app.drip", &moved);
    project.release();
    let text = script
        .replace("day: int", "day: text")
        .replace("Stops(1)", "Stops(\"1\")");
    let row = "app.Row.open in app.Row saved(text)";
    for (script, whole, said) in [
        (script.replace("Row(", "Line("), row, ""),
        (script.replace("open", "shown"), row, "write `was open`"),
        (text, "app.Stops.filter in app.Stops saved(int)", ""),
    ] {
        project.write("app.drip", &script);
        let why = project.refused();
        let line = format!("`release/gone`: {whole}\n");
        assert!(why.ends_with(&line) && why.contains(said), "{why}");
    }
    let renamed = script.replace("saved open = false", "saved shown = false was open");
    project.write(
        "app.drip",
        &renamed.replace("open = !open", "shown = !shown"),
    );
    project.release();
}

#[test]
fn only_the_first_app_build_can_use_just_public_keys() {
    let project = Project::new("public");
    let keys = drip_release::Keys::new(&project.0);
    let first = keys.first_public().unwrap();
    let second = keys.second_public().unwrap();
    let private = project.0.join(".keys/release.pem");
    let away = project.0.join("away");
    std::fs::rename(&private, &away).unwrap();
    std::fs::remove_file(project.0.join(".keys/second.pem")).unwrap();
    let public = project.0.join(".keys/release.der");
    std::fs::write(&public, b"not a key").unwrap();
    assert!(project.refused().contains("P-256"));
    std::fs::write(&public, &second).unwrap();
    assert!(project.refused().contains("different"));
    std::fs::write(&public, &first).unwrap();
    project.release();
    let inside = project.read("release/app/release.list");
    assert_eq!(inside, project.read("release/builds/1.list"));
    assert_eq!(List::decode(&inside).unwrap().key.public, first);
    assert_eq!(project.read("release/app/second.der"), second);

    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/new\""));
    assert!(project.refused().contains("no key to sign"));
    std::fs::rename(away, private).unwrap();
    assert!(project.release().contains("Over the air to build 1"));
}

/// `--try` says what a release would, also on a computer without the key.
#[test]
fn a_try_says_the_same_and_writes_nothing() {
    let project = Project::new("try");
    let end = "This was only a try: nothing is signed or written\n";
    let no_key = "There is no key to sign with. `drip keys app.drip` makes it\n";
    let keys = project.0.join(".keys");
    let away = project.0.join("away");
    std::fs::rename(&keys, &away).unwrap();
    // Before the first release of all.
    let first = "Release 1, version 1.0\nThe store needs build 1:\n  no build is in the store yet\n\
                 New web addresses that the app may ask:\n  a.com\n";
    assert_eq!(project.tried(), (true, format!("{first}{end}{no_key}")));
    assert_eq!(project.refused(), no_key);
    std::fs::rename(&away, &keys).unwrap();
    assert_eq!(project.tried(), (true, format!("{first}{end}")));
    project.release();

    for script in [
        SCRIPT.to_string(),
        SCRIPT.replace("\"/\"", "\"/new\""),
        SCRIPT.replace("found", "seen"),
        SCRIPT
            .replace("found =", "seen =")
            .replace("\"\"", "\"\" was found"),
    ] {
        project.write("app.drip", &script);
        std::fs::rename(&keys, &away).unwrap();
        let without = project.tried();
        std::fs::rename(&away, &keys).unwrap();
        let (good, said) = project.tried();
        let (really, text) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--yes"]);
        assert_eq!(good, really, "{said}");
        if good {
            assert_eq!(said, decided(&text) + end);
            assert_eq!(without, (good, said + no_key));
        } else {
            assert_eq!(said, text);
            assert!(said.contains("saved `app.found` is gone"), "{said}");
            assert_eq!(without, (good, said));
        }
    }
}

/// The old line of a renamed value may go once everybody has opened a release with both.
#[test]
fn a_saved_value_with_a_new_name_says_when_the_old_one_can_go() {
    let project = Project::new("moved");
    let script = "saved weekly = false\nscope Account(key id: text) { saved pins: [int] = [] }\n\
                  fn main() -> bool {\n  Account.open(\"a\").pins = [1]\n  return weekly\n}\n";
    project.write("app.drip", script);
    project.release();
    let both = "saved show_week = weekly\nsaved weekly = false\n\
                scope Account(key id: text) {\n  saved marks = pins\n  saved pins: [int] = []\n}\n\
                fn main() -> bool {\n  Account.open(\"a\").marks = [1]\n  return show_week\n}\n";
    project.write("app.drip", both);
    project.release();
    project.write("app.drip", &both.replace("[1]", "[2]"));
    project.release();
    let new = both
        .replace("saved weekly = false\n", "")
        .replace("  saved pins: [int] = []\n", "")
        .replace("= weekly", "= false")
        .replace("= pins", ": [int] = []");
    project.write("app.drip", &new);
    let why = "\
saved `app.pins in app.Account(text)` is gone. `app.marks in app.Account(text)` has its value since release 2, so who has opened that release or a later one, with this scope open, has the value there. Who comes from an older one loses it
  Fix: write it again, or name it in a `was`, for as long as people may have a release before 2. After that, add this line to `release/gone`: app.pins in app.Account(text)
saved `app.weekly` is gone. `app.show_week` has its value since release 2, so who has opened that release or a later one has the value there. Who comes from an older one loses it
  Fix: write it again, or name it in a `was`, for as long as people may have a release before 2. After that, add this line to `release/gone`: app.weekly
";
    assert_eq!(project.refused(), why);
    project.write(
        "release/gone",
        "app.pins in app.Account(text)\napp.weekly\n",
    );
    project.release();
}

/// `drip release` knows what each release had, so it says how to take a value along to another type, and when the source has that wrong.
#[test]
fn a_release_takes_a_value_along_to_another_type() {
    let project = Project::new("turned");
    let script = |types: &str, dark: &str, me: &str| {
        format!(
            "enum Theme {{ Light, Dark }}\n{types}\nsaved {dark}\n\
             scope Account(key id: text) {{ saved {me} }}\n\
             fn main() -> int {{\n  let account = Account.open(\"a\")\n  return SHOW\n}}\n"
        )
    };
    let old = script(
        "type Mark { at: int }\ntype Profile { name: text, marks: [Mark] }",
        "dark = false",
        "me: Profile? = nil",
    );
    let shown = |text: &str, show: &str| text.replace("SHOW", show);
    let show = "if dark && account.me != nil { 1 } else { 2 }";
    project.write("app.drip", &shown(&old, show));
    project.release();

    // The same names with other types.
    let types = "type Mark { at: int }\ntype Profile { first: text, marks: [Mark] }";
    let new = script(types, "dark: Theme = .Light", "me: Profile? = nil");
    let show = "if dark == .Dark && account.me != nil { 1 } else { 2 }";
    project.write("app.drip", &shown(&new, show));
    let why = "\
saved app.dark: it has another type, unlike in release 1. Give the new value a new name, and make it from the old one: `was dark: bool => ..`
saved app.me in app.Account(text): app.Profile.first is new and has no default, unlike in release 1. Give the new value a new name, and make it from the old one: `was me: OldProfile? => ..`. `OldProfile` is the type `Profile` as it was, which you write next to the new one
";
    assert_eq!(project.refused(), why);
    assert_eq!(project.tried(), (false, why.into()));

    // New ones that say nothing of the old ones.
    let show = "if theme == .Dark && account.my != nil { 1 } else { 2 }";
    let new = script(types, "theme: Theme = .Light", "my: Profile? = nil");
    project.write("app.drip", &shown(&new, show));
    let why = project.refused();
    for says in [
        "  If a new one with another type takes its place, write `was dark: bool => ..` at the end of its line\n",
        "write `was me: OldProfile? => ..` at the end of its line. `OldProfile` is the type `Profile` as it was, which you write next to the new one\n",
    ] {
        assert!(why.contains(says), "{why}");
    }

    // The old types as the phones have them, and not quite.
    let with = |old: &str, dark: &str| {
        let types = format!(
            "{types}\n{old}\nfn to_profile(old: OldProfile?) -> Profile? {{\n  if let it = old {{ Profile {{ first: it.name, marks: it.marks }} }} else {{ nil }}\n}}"
        );
        let theme = format!("theme: Theme = .Light was dark: {dark}");
        let me = "my: Profile? = nil was me: OldProfile? => to_profile(me)";
        shown(&script(&types, &theme, me), show)
    };
    let right = "type OldProfile { name: text, marks: [Mark] }";
    let is = "bool => if dark { .Dark } else { .Light }";
    project.write(
        "app.drip",
        &with(right, "int => if dark > 0 { .Dark } else { .Light }"),
    );
    let why = project.refused();
    assert_eq!(
        why,
        "saved app.dark: it has another type, unlike in release 1. Say after its old name what it was, and what makes the new value from it: `was dark: bool => ..`\n"
    );
    project.write(
        "app.drip",
        &with(
            "type OldProfile { name: text, age: int, marks: [Mark] }",
            is,
        ),
    );
    let why = project.refused();
    assert!(why.starts_with("saved app.me in app.Account(text): app.OldProfile.age is new and has no default, unlike in release 1. Say"), "{why}");
    project.write("app.drip", &with(right, is));
    let (good, said) = project.tried();
    assert!(good && said.contains("Over the air"), "{said}");
    let text = project.release();
    for says in [
        "Release 2",
        "saved `app.theme` was `app.dark` before release 2. Its `was` has to stay",
        "saved `app.my in app.Account(text)` was `app.me in app.Account(text)` before release 2.",
    ] {
        assert!(text.contains(says), "{text}");
    }

    // Two releases later an old phone still gets it in one step, and the source still can't say it wrong.
    let last = with(right, is)
        .replace("saved theme: Theme = .Light was dark: bool => if dark { .Dark } else { .Light }",
                 "saved size = 1 was theme: Theme => if theme == .Dark { 2 } else { 3 }, dark: bool => if dark { 4 } else { 5 }")
        .replace("theme == .Dark &&", "size == 2 &&");
    project.write("app.drip", &last);
    project.release();
    project.write(
        "app.drip",
        &last.replace(
            "enum Theme { Light, Dark }",
            "enum Theme { Light, Dark, Black }",
        ),
    );
    let why = project.refused();
    assert!(
        why.contains("saved app.theme: ") && why.contains("unlike in release 3"),
        "{why}"
    );
}

/// The old line goes at once, and the release says so when a phone would lose something.
#[test]
fn a_release_takes_a_value_along_to_its_new_name() {
    let project = Project::new("was");
    let script = |head: &str, saved: &str, scope: &str| {
        format!(
            "{head}saved {saved}\nscope {scope} {{ saved pins: [int] = [] }}\n\
             fn main() {{\n  Account.open(\"a\").pins = [1]\n  a = 1\n}}\n"
        )
    };
    let user = |saved: &str| {
        let text = script("", saved, "User(key id: text)");
        text.replace("Account", "User")
    };
    let account =
        |saved: &str, was: &str| script("", saved, &format!("Account(key id: text){was}"));
    project.write("app.drip", &user("a = 0"));
    project.release();
    let named = |text: String, name: &str| text.replace("  a = 1", &format!("  {name} = 1"));

    // The new names, without a word about the old ones.
    project.write("app.drip", &named(account("b = 0", ""), "b"));
    let why = project.refused();
    for says in [
        "`app.b` is new and has the same type. If it is the old one, write `was a` at the end of its line",
        "`app.pins in app.Account(text)` is new and has the same type. If it is the old one, write `was User` before the `{` of `app.Account`",
    ] {
        assert!(why.contains(says), "{why}");
    }
    project.write("app.drip", &named(account("b = 0 was a", " was User"), "b"));
    // It says how long they have to stay, and the same after that.
    let stays = "\
saved `app.b` was `app.a` before release 2. Its `was` has to stay for as long as people may have a release before 2. After that, take it out and add this line to `release/gone`: app.a
saved `app.pins in app.Account(text)` was `app.pins in app.User(text)` before release 2. Its `was` has to stay for as long as people may have a release before 2. After that, take it out and add this line to `release/gone`: app.pins in app.User(text)
";
    let text = project.release();
    assert!(text.contains("Release 2") && text.contains(stays), "{text}");
    let text = project.release();
    assert!(
        text.starts_with("Nothing has changed") && text.ends_with(stays),
        "{text}"
    );

    // Of another type it's no new name.
    project.write(
        "app.drip",
        &named(account("b = false was a", " was User"), "b").replace("= 1\n}", "= true\n}"),
    );
    let why = project.refused();
    assert!(
        why.contains("saved app.a: it has another type, unlike in release 2. Say after its old name what it was, and what makes the new value from it: `was a: int => ..`"),
        "{why}"
    );

    // Once more, but somebody can still have the first one.
    project.write("app.drip", &named(account("c = 0 was b", " was User"), "c"));
    let why = project.refused();
    let says = "saved `app.a` is gone. `app.b` has its value since release 2";
    assert!(
        why.starts_with(says) && why.matches("Fix").count() == 1,
        "{why}"
    );
    project.write(
        "app.drip",
        &named(account("c = 0 was a, b", " was User"), "c"),
    );
    let says = "saved `app.c` was `app.b` after it was `app.a`, so";
    let why = project.refused();
    assert!(
        why.starts_with(says) && why.matches("Fix").count() == 1,
        "{why}"
    );
    project.write(
        "app.drip",
        &named(account("c = 0 was b, a", " was User"), "c"),
    );
    let text = project.release();
    assert!(text.contains("Release 3"), "{text}");
    // Who has release 2 has it under the name of that one.
    for says in [
        "saved `app.c` was `app.b` before release 3.",
        "saved `app.c` was `app.a` before release 2.",
    ] {
        assert!(text.contains(says), "{text}");
    }

    // And when nobody has them any more.
    project.write("app.drip", &named(account("c = 0", ""), "c"));
    let why = project.refused();
    assert_eq!(why.matches("is gone").count(), 3, "{why}");
    assert!(why.contains("saved `app.pins in app.User(text)` is gone. `app.pins in app.Account(text)` has its value since release 2"), "{why}");
    project.write("release/gone", "app.a\napp.b\napp.pins in app.User(text)\n");
    project.release();
}

/// The phone finds the value where the older release left it, so nobody loses anything.
#[test]
fn another_place_is_no_new_name() {
    let project = Project::new("place");
    let script = "saved recent = 1\nfn main() { recent = 2 }\n";
    project.write("app.drip", script);
    project.release();
    for place in ["saved(in: .cache)", "saved(in: .device)", "saved"] {
        project.write("app.drip", &script.replace("saved", place));
        project.release();
    }
    let text = script.replace("saved", "saved(in: .cache)");
    project.write(
        "app.drip",
        &text.replace("1", "\"a\"").replace("2", "\"b\""),
    );
    let why = project.refused();
    assert!(
        why.contains("saved app.recent: it has another type, unlike in release 4"),
        "{why}"
    );
    let text = text.replace("recent", "last");
    project.write("app.drip", &text);
    let why = project.refused();
    assert!(why.contains("saved `app.recent` is gone"), "{why}");
    // Both at once
    project.write("app.drip", &text.replace("= 1", "= 1 was recent"));
    project.release();
}

const COURSES: &str = "use http
needs Http(\"a.com\")
type Course { key id: int, name: text, pinned: bool = false }
saved source courses: [Course] = fetch_all()
saved source marks(course: int): [Course] = fetch_all()
saved source names: [text] = fetch_names()
fn fetch_names() -> [text]! {
  let one = Http.get(\"/\") else fail
  return [one]
}
fn fetch_all() -> [Course]! {
  let one = Http.get(\"/\") else fail
  return [Course { id: 1, name: one }]
}
fn main() {
  courses.refresh()
  marks(1).refresh()
  names.refresh()
  for course in courses.value { course.pinned = true }
}
";

const WEEK: &str = "use http
needs Http(\"a.com\")
type Course { key id: int, name: text, pinned: bool = false }
saved weekly = 1
saved size = 1
saved source marks(course: int): [Course] = fetch_all()
scope Account(key id: text) {
  saved pins: [Course] = []
  saved dark = false
}
fn fetch_all() -> [Course]! {
  let one = Http.get(\"/\") else fail
  return [Course { id: 1, name: one }]
}
fn main() {
  size += 1
  weekly += 1
  let one = Course { id: 1, name: \"b\", pinned: true }
  marks(1).value = [one]
  let account = Account.open(\"a\")
  account.pins = [one]
  account.dark = true
}
";

const LIMITS: drip_vm::Limits = drip_vm::Limits {
    steps: 1 << 20,
    depth: 100,
    copies: 1 << 20,
    bytes: 1 << 20,
    event: 1 << 20,
};

struct Nobody;

impl Outside for Nobody {
    fn say(&mut self, out: Out) {
        assert!(!matches!(out, Out::Refused | Out::NotSaved(_)), "{out:?}");
    }
}

impl Project {
    /// What a phone with this release runs.
    fn module(&self, list: &List) -> drip_code::Checked {
        let path = format!("files/{}", list.files[0].name);
        let module = ["release/server", "release/app"].map(|it| self.0.join(it).join(&path));
        let module = module.iter().find_map(|it| std::fs::read(it).ok()).unwrap();
        drip_code::decode(&module)
            .and_then(drip_code::check)
            .unwrap()
    }

    /// The app starts on a phone with this build, and the user does what `main` does. Gives how many entries the phone has after that for
    /// each of these names.
    fn use_app(&self, build: u32, names: [&str; 5]) -> [usize; 5] {
        let (mut releases, runs) = self.phone("phone", build);
        let list = runs.unwrap_or_else(|| self.build(build));
        let folder = self.0.join("values");
        std::fs::create_dir_all(&folder).unwrap();
        let saved = Saved::open(&Folders::one(&folder), ToyVault::default()).unwrap();
        let mut live = Live::new(
            Vm::empty(LIMITS),
            self.module(&list),
            Some(saved),
            &mut Nobody,
        );
        let main = live.vm.name("app.main()");
        live.event(&mut Nobody, APP, main, vec![]);
        releases.shown().unwrap();
        releases.went_well().unwrap();
        live.remove_gone(releases.gone());
        while live.clean(1000) {}
        let _ = self.look(&mut releases);
        drop(live);
        let saved = Saved::open(&Folders::one(&folder), ToyVault::default()).unwrap();
        names.map(|name| {
            let has = |key: &[u8]| key.windows(name.len()).any(|it| it == name.as_bytes());
            saved.under(b"").filter(|(key, _)| has(key)).count()
        })
    }
}

/// From the line in `release/gone` to the files of a phone, by the names that the compiler, the release and the engine each make.
#[test]
fn what_is_gone_leaves_the_phone_when_nothing_can_need_it() {
    let project = Project::new("leaves");
    project.write("app.drip", WEEK);
    project.release();
    let names = [
        "app.weekly",
        "app.size",
        "app.marks",
        "app.pins",
        "app.dark",
    ];
    // `marks` and `pins` have an entry for the record in it too.
    assert_eq!(project.use_app(1, names), [1, 1, 2, 2, 1]);

    let mut without = WEEK.to_string();
    for line in [
        "saved weekly = 1\n",
        "  weekly += 1\n",
        "saved source marks(course: int): [Course] = fetch_all()\n",
        "  marks(1).value = [one]\n",
        "  saved pins: [Course] = []\n",
        "  account.pins = [one]\n",
    ] {
        assert!(without.contains(line));
        without = without.replace(line, "");
    }
    project.write("app.drip", &without);
    let lines = "app.weekly\napp.marks in app.marks(int)\napp.pins in app.Account(text)\n";
    project.write("release/gone", lines);
    let text = project.release();
    assert!(text.contains("Over the air"), "{text}");
    // This start only looks for the update, and the next one runs it. The app from the store still has the old release inside.
    project.use_app(1, names);
    assert_eq!(project.use_app(1, names), [1, 1, 2, 2, 1]);
    assert_eq!(project.use_app(1, names), [1, 1, 2, 2, 1]);

    // With a new app from the store, nothing can go back to it.
    project.write(
        "plugins/http_android/native/HttpAnswer.kt",
        "class HttpAnswer // 2",
    );
    project.release();
    assert_eq!(project.use_app(2, names), [0, 1, 0, 0, 1]);
}

/// An old name goes by the same rule. One in a scope that hasn't opened yet stays, because its value isn't under the new name.
#[test]
fn an_old_name_leaves_the_phone_once_its_value_has_the_new_one() {
    let project = Project::new("old-names");
    let of_b = "  let other = Account.open(\"b\")\n  other.dark = true\n";
    let first = WEEK.replace("  let account =", &format!("{of_b}  let account ="));
    project.write("app.drip", &first);
    project.release();
    let names = [
        "app.weekly",
        "app.marks",
        "app.dark",
        "app.per_week",
        "app.stars",
    ];
    assert_eq!(project.use_app(1, names), [1, 2, 2, 0, 0]);

    let mut new = WEEK.to_string();
    for (from, to) in [
        ("saved weekly = 1\n", "saved per_week = 1 was weekly\n"),
        ("  weekly += 1\n", "  per_week += 1\n"),
        (
            "marks(course: int): [Course] = fetch_all()",
            "stars(course: int): [Course] = fetch_all() was marks",
        ),
        (
            "  marks(1).value = [one]\n",
            "  if stars(1).value.len != 1 { stars(2).value = [one] }\n",
        ),
        ("dark = false", "night = false was dark"),
        ("account.dark = true", "account.night = !account.night"),
    ] {
        assert!(new.contains(from), "{from}");
        new = new.replace(from, to);
    }
    project.write("app.drip", &new);
    assert!(project.release().contains("Over the air"));
    // This start only looks for the update. The next one has both, for the release inside the app.
    project.use_app(1, names);
    for _ in 0..2 {
        assert_eq!(project.use_app(1, names), [1, 2, 2, 1, 2]);
    }
    // With a new app from the store nothing goes back to that one.
    project.write("plugins/http_android/native/Http.kt", "class Http2");
    project.release();
    assert_eq!(project.use_app(2, names), [0, 0, 1, 1, 2]);
}

/// No fetch gives `pinned`, so nothing could bring it back.
#[test]
fn what_the_app_set_in_a_source_stops_the_release_too() {
    let project = Project::new("own");
    let change = |changes: &[(&str, &str)]| {
        let all = changes.iter().fold(COURSES.to_string(), |text, (a, b)| {
            assert!(text.contains(a), "{a}");
            text.replace(a, b)
        });
        project.write("app.drip", &all);
    };
    change(&[]);
    project.release();
    let saved = project.build(1).saved;
    let names: Vec<&str> = saved.keys().map(|it| &**it).collect();
    assert_eq!(names, ["app.courses", "app.marks in app.marks(int)"]);

    let gone = |name: &str, new: Option<(&str, &str)>| {
        let same = new.map(|(new, fix)| {
            format!("  `{new}` is new and has the same type. If it is the old one, {fix}\n")
        });
        format!(
            "saved `{name}` is gone, so people lose what they have in it. In release 1 it was `[app.Course]`\n{}  \
             Fix: write it again. Or if all of it may go, add this line to `release/gone`: {name}\n",
            same.unwrap_or_default()
        )
    };
    let renamed = [("courses", "lessons")];
    change(&renamed);
    let why = gone(
        "app.courses",
        Some(("app.lessons", "write `was courses` at the end of its line")),
    );
    assert_eq!(project.refused(), why);
    // Not on the phone any more.
    change(&[("saved source courses", "source courses")]);
    assert_eq!(project.refused(), gone("app.courses", None));
    // Other inputs are other places.
    change(&[
        ("marks(course: int)", "marks(course: text)"),
        ("marks(1)", "marks(\"1\")"),
    ]);
    let fix = "give it the name, file and scope that it had";
    let why = gone(names[1], Some(("app.marks in app.marks(text)", fix)));
    assert_eq!(project.refused(), why);
    // Then the old value can't be read, and with it goes what is pinned.
    change(&[("name: text", "name: [text]"), ("name: one", "name: [one]")]);
    let why = project.refused();
    let line = "saved app.courses: app.Course.name has another type, unlike in release 1. Give the new value a new name, and make it from the old one: `was courses: [OldCourse] => ..`. `OldCourse` is the type `Course` as it was, which you write next to the new one";
    assert!(why.contains(line), "{why}");

    // One in which all is fetched changes freely, and a field that is gone needs no word anywhere.
    change(&[
        ("names", "titles"),
        (": [text]", ": [int]"),
        ("-> [text]!", "-> [int]!"),
        ("[one]", "[one.len]"),
    ]);
    project.release();
    change(&[(", pinned: bool = false", ""), ("course.pinned = true", "")]);
    project.release();

    change(&renamed);
    project.write("release/gone", "app.courses\n");
    project.release();
}

#[test]
fn a_bug_on_a_phone_leads_to_its_line() {
    let project = Project::new("lines");
    let script = "saved at = 3\nfn main() {\n  let stops = [1, 2]\n  at = stops[at]\n}\n";
    project.write("app.drip", script);
    project.release();
    let build = project.build(1);
    let lines = format!("release/sent/{}-{}.lines", build.number, build.made_for);
    // A change after the release moves the line, and the file still has the old source.
    project.write("app.drip", &format!("// New\n{script}"));
    let path = format!("release/app/files/{}", build.files[0].name);
    let module = drip_code::decode(&project.read(&path)).unwrap();
    let start = module.starts[0].func as usize;
    let at = module.funcs[start].code.len();
    let shown = (0..at).map(|at| {
        project
            .drip(&["bug", &lines, &format!("Range {start}:{at}")])
            .1
    });
    let shown: Vec<String> = shown.collect();
    let line = |it: &String| it.starts_with("app.drip:4:") && it.contains("at = stops[at]");
    assert!(shown.iter().any(line), "{shown:?}");
    assert!(
        !project.0.join("release/server").exists()
            || !holds(&project.0.join("release/server"), "lines")
    );
    assert!(!holds(&project.0.join("release/app"), "lines"));
}

#[test]
fn a_generated_json_reader_keeps_the_lines_of_the_release_readable() {
    let project = Project::new("json-lines");
    project.write(
        "plugins/json.drip",
        include_str!("../../../plugins/json.drip"),
    );
    project.write(
        "app.drip",
        "use json\nsaved at = 3\nfn main() {\n  let stops: [int] = json.decode(\"[1, 2]\") else { return }\n  at = stops[at]\n}\n",
    );
    project.release();
    let (ok, said) = project.drip(&["bug", "1.0", "Range 0:0"]);
    assert!(ok && said.contains("app.drip:"), "{said}");
}

/// Whether a file with this ending is somewhere below the folder.
fn holds(folder: &Path, ending: &str) -> bool {
    std::fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            holds(&path, ending)
        } else {
            path.extension().is_some_and(|it| it == ending)
        }
    })
}

/// The finished app: what `drip native` wrote, inside a library and inside classes.
fn puts_together(project: &Project) {
    let (good, text) = project.drip(&["native", "app.drip", "out"]);
    assert!(good, "{text}");
    let made = String::from_utf8(project.read("out/made")).unwrap();
    let mark = made.lines().next().unwrap();
    let kotlin = String::from_utf8(project.read("out/kotlin/Plugins.kt")).unwrap();
    assert!(
        kotlin.contains(&format!("override val made = \"{mark}\"\n")),
        "{kotlin}"
    );
    for file in ["arm/libdrip.so", "x86/libdrip.so", "classes2.dex"] {
        project.write(file, &format!("\u{0}code{mark}code\u{0}"));
    }
    project.write("classes.dex", "other classes");
}

const FINISHED: [&str; 4] = [
    "arm/libdrip.so",
    "x86/libdrip.so",
    "classes.dex",
    "classes2.dex",
];

#[test]
fn the_finished_app_can_do_what_its_list_says() {
    let project = Project::new("built");
    let built = |files: &[&str]| {
        let args = ["built", "app.drip", "AndroidManifest.xml"];
        project.drip(&[&args, files].concat())
    };
    let wrong = |why: &str| {
        let (good, text) = built(&FINISHED);
        assert!(!good && text.contains(why), "{text}");
        text
    };
    wrong("There is no app for the store in release yet. `drip release` makes it");
    project.release();
    puts_together(&project);
    let good = "Build 1 can do what its list says: 4 native files, 1 permissions and release 1\n";
    assert_eq!(built(&FINISHED), (true, good.into()));
    assert!(!built(&FINISHED[..2]).0, "nobody looked at the classes");
    assert!(!built(&FINISHED[2..]).0, "nobody looked at a library");

    // Only the scripts have changed. The app for the store stays as it is.
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/new\""));
    project.release();
    puts_together(&project);
    assert_eq!(built(&FINISHED), (true, good.into()));

    // Another library beside the right one, such as from a build before.
    let right = project.read("arm/libdrip.so");
    project.write("arm/libdrip.so", "drip native 0000");
    let text = wrong("arm/libdrip.so: it has other native code than the list of build 1 says");
    assert!(!text.contains("x86") && !text.contains("classes"), "{text}");
    std::fs::write(project.0.join("arm/libdrip.so"), right).unwrap();

    // A native half that has changed is in the app, and not in the list.
    let half = "plugins/http_android/native/HttpAnswer.kt";
    project.write(half, "class HttpAnswer // repaired");
    puts_together(&project);
    let text = wrong("x86/libdrip.so: it has other native code");
    assert!(text.contains("run `drip release` before"), "{text}");
    project.release();
    assert_eq!(
        built(&FINISHED).1,
        "Build 2 can do what its list says: 4 native files, 1 permissions and release 3\n"
    );

    // The scripts can ask for more than the list says, although no native file is another one.
    let more = HTTP.replace(" }", "  size(url: text) -> int! }");
    project.write("plugins/http.drip", &more);
    puts_together(&project);
    wrong("classes.dex: it has other native code");
    project.write("plugins/http.drip", HTTP);
    puts_together(&project);
    assert!(built(&FINISHED).0);

    // The manifest.
    project.write("AndroidManifest.xml", &manifest(&["INTERNET", "VIBRATE"]));
    wrong("the permission android.permission.VIBRATE is here, and not in the app's list");
    project.write("AndroidManifest.xml", &manifest(&[]));
    wrong("the permission android.permission.INTERNET is in the app's list, and not here");
    let other = manifest(&["INTERNET"]).replace("in.example", "in.other");
    project.write("AndroidManifest.xml", &other);
    wrong("the app is in.other, and its list is for in.example");
    project.write("AndroidManifest.xml", &manifest(&["INTERNET"]));
    assert!(built(&FINISHED).0);

    // The release inside the app.
    let file = format!("release/app/files/{}", project.build(2).files[0].name);
    let module = project.read(&file);
    project.write(&file, "x");
    wrong("it's damaged");
    std::fs::write(project.0.join(&file), module).unwrap();
    let old = project.read("release/builds/1.list");
    std::fs::write(project.0.join("release/app/release.list"), old).unwrap();
    wrong("release/app: this isn't the list of build 2, the newest one");
}

#[test]
fn inside_puts_newest_release_into_app_for_same_build() {
    let project = Project::new("inside-flag");
    let inside = || List::decode(&project.read("release/app/release.list")).unwrap();
    let built = || {
        let args = ["built", "app.drip", "AndroidManifest.xml"];
        project.drip(&[&args[..], &FINISHED[..]].concat())
    };
    project.release();
    puts_together(&project);
    assert_eq!(
        built(),
        (
            true,
            "Build 1 can do what its list says: 4 native files, 1 permissions and release 1\n"
                .into()
        )
    );

    // An over-the-air release leaves `release/app` on release 1.
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/two\""));
    project.release();
    assert_eq!(inside().number, 1);

    // `--inside --try` previews without writing.
    let (ok, preview) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--inside",
        "--try",
    ]);
    assert!(
        ok && preview.contains("would get release 2 (Drip build 1, version 1.1)"),
        "{preview}"
    );
    assert_eq!(inside().number, 1);

    // `--inside` works even without the private key when nothing new is signed.
    let pem = project.read(".keys/release.pem");
    std::fs::remove_file(project.0.join(".keys/release.pem")).unwrap();
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--inside"]);
    assert!(
        ok && out.contains("now has release 2 (Drip build 1, version 1.1)"),
        "{out}"
    );
    assert_eq!(inside().number, 2);
    assert_eq!(project.build(1).number, 1);
    assert!(!project.0.join("release/builds/2.list").exists());
    assert_eq!(
        String::from_utf8(project.read("release/app/version")).unwrap(),
        "1.1"
    );
    assert_eq!(
        built(),
        (
            true,
            "Build 1 can do what its list says: 4 native files, 1 permissions and release 2\n"
                .into()
        )
    );

    // Running `--inside` again says nothing changed.
    let (ok, again) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--inside"]);
    assert!(
        ok && again.contains("already has release 2 (Drip build 1, version 1.1)"),
        "{again}"
    );

    // Restoring the key: another script edit with `--inside` makes release 3 and puts it in `release/app`.
    std::fs::write(project.0.join(".keys/release.pem"), pem).unwrap();
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/three\""));
    let (ok, out) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--inside",
        "--yes",
    ]);
    assert!(
        ok && out.contains("now has release 3 (Drip build 1, version 1.2)"),
        "{out}"
    );
    assert_eq!(inside().number, 3);
    assert_eq!(project.build(1).number, 1);
    assert!(!project.0.join("release/builds/2.list").exists());
    assert_eq!(
        built(),
        (
            true,
            "Build 1 can do what its list says: 4 native files, 1 permissions and release 3\n"
                .into()
        )
    );

    // A later native change still compares against build 1 and creates build 2 (release 4).
    project.write(
        "plugins/http_android/native/HttpAnswer.kt",
        "class HttpAnswer // v2",
    );
    puts_together(&project);
    project.release();
    assert_eq!(inside().number, 4);
    assert_eq!(project.build(2).number, 4);
    assert_eq!(
        built(),
        (
            true,
            "Build 2 can do what its list says: 4 native files, 1 permissions and release 4\n"
                .into()
        )
    );
}

#[test]
fn saved_in_generic_view_is_checked_by_release() {
    let project = Project::new("generic-view-saved");
    let v1 = r#"
type Stop { key id: text, name: text }
view Pick<T: Save>(key name: text, all: [T]) {
  saved chosen: T? = nil
  text("{name}")
}
view Row<T>(item: T) {
  saved open = false
  text("{open}")
}
screen Home() {
  Pick("a", [1, 2])
  Pick("b", ["x", "y"])
  Row(Stop { id: "s1", name: "One" })
}
fn main() { go(Home()) }
"#;
    project.write("app.drip", v1);
    project.release();

    // Adding a field with a default to `Stop` keeps `Row<app.Stop>.open`.
    let v2 = v1.replace(
        "type Stop { key id: text, name: text }",
        "type Stop { key id: text, name: text, note: text = \"\" }",
    );
    project.write("app.drip", &v2);
    let ok = project.release();
    assert!(ok.contains("Over the air"), "{ok}");

    // Dropping `Pick<int>` stops the release and names its exact key.
    let dropped = v2.replace("  Pick(\"a\", [1, 2])\n", "");
    project.write("app.drip", &dropped);
    let (ok, text) = project.tried();
    assert!(!ok, "{text}");
    assert!(
        text.contains("app.Pick.chosen in app.Pick<int> saved(text)"),
        "{text}"
    );

    // Renaming `chosen` with `was chosen` passes for both `Pick<int>` and `Pick<text>`.
    let renamed = v2.replace(
        "saved chosen: T? = nil",
        "saved picked: T? = nil was chosen",
    );
    project.write("app.drip", &renamed);
    let (ok, text) = project.tried();
    assert!(ok, "{text}");
    assert!(
        text.contains("app.Pick.chosen in app.Pick<int> saved(text)")
            && text.contains("app.Pick.chosen in app.Pick<text> saved(text)"),
        "{text}"
    );

    // Renaming `Stop` to `Station` without `was` stops the release; with `type Station was Stop` it passes.
    let no_was = v2.replace("Stop", "Station");
    project.write("app.drip", &no_was);
    let (ok, text) = project.tried();
    assert!(!ok, "{text}");
    assert!(
        text.contains("app.Row.open in app.Row<app.Stop> saved(text)"),
        "{text}"
    );

    let with_was = no_was.replace("type Station {", "type Station was Stop {");
    project.write("app.drip", &with_was);
    let (ok, text) = project.tried();
    assert!(ok, "{text}");
    assert!(
        text.contains("app.Row.open in app.Row<app.Stop> saved(text)"),
        "{text}"
    );
}

#[test]
fn weight_and_notes_through_cli_and_phone() {
    let project = Project::new("weights");
    let app = |label: &str| {
        format!(
            "use http\nneeds Http(\"a.com\")\nsaved found = \"\"\n\
             screen Home() {{ text(tr(\"Hello\"))  text(\"{label}\") }}\n\
             fn main() {{ open(Home()) }}\n"
        )
    };
    project.write("app.drip", &app("v1"));
    project.write("texts/hi.txt", "\"Hello\" = \"नमस्ते\"\n");
    project.release();

    // Try with weight and notes writes nothing and prints them.
    project.write("app.drip", &app("v2"));
    let before = project.files();
    let (ok, said) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--try",
        "--weight",
        "urgent",
        "--note",
        "Security fix",
        "--note-in",
        "hi",
        "सुरक्षा सुधार",
    ]);
    assert!(ok, "{said}");
    assert_eq!(project.files(), before);
    assert!(said.contains("Weight: Urgent"), "{said}");
    assert!(said.contains("Note (en): Security fix"), "{said}");
    assert!(said.contains("Note (hi): सुरक्षा सुधार"), "{said}");

    // Bad flags / unknown language / 301 Hindi chars are refused cleanly.
    let (ok, err) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--weight",
        "huge",
    ]);
    assert!(!ok && err.contains("usual"), "{err}");
    let (ok, err) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--note-in",
        "fr",
        "Bonjour",
    ]);
    assert!(!ok && err.contains("no language `fr`"), "{err}");
    let long_hindi = "क".repeat(301);
    let (ok, err) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--note-in",
        "hi",
        &long_hindi,
    ]);
    assert!(!ok && err.contains("301 characters"), "{err}");

    // Real release 2 (Urgent) -> release 3 (Important) -> release 4 (Usual with newest note).
    let (ok, said) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--yes",
        "--weight",
        "urgent",
        "--note",
        "Security fix",
        "--note-in",
        "hi",
        "सुरक्षा सुधार",
    ]);
    assert!(ok, "{said}");
    project.write("app.drip", &app("v3"));
    let (ok, said) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--yes",
        "--weight",
        "important",
        "--note",
        "Better screen",
    ]);
    assert!(ok, "{said}");
    project.write("app.drip", &app("v4"));
    let (ok, said) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--yes",
        "--note",
        "Small fix",
    ]);
    assert!(ok, "{said}");

    // A phone on build 1 (release 1) jumping directly to release 4 sees Urgent + newest note.
    let (mut phone, running) = project.phone("p1", 1);
    assert!(running.is_none());
    assert_eq!(project.look(&mut phone), Ok(Next::Ready));
    let ready = phone.ready().unwrap();
    assert_eq!(ready.number, 4);
    assert_eq!(ready.weight, drip_engine::release::Weight::Urgent);
    assert_eq!(ready.notes.get("en").map(String::as_str), Some("Small fix"));
    assert_eq!(ready.notes.get("hi"), None);
    // Looking again while waiting still says Ready.
    assert_eq!(project.look(&mut phone), Ok(Next::Ready));
    assert_eq!(phone.ready(), Some(ready));
}

#[test]
fn updates_effect_works_in_drip_test() {
    let project = Project::new("script_updates");
    let source = r#"
state seen = ""

fn refresh() {
  let got = Updates.check()
  seen = match got {
    .Nothing => "nothing"
    .Loading(done) => "loading {done}"
    .Ready(.Urgent, note) => "urgent: {note}"
    .Ready(.Important, note) => "important: {note}"
    .Ready(.Usual, note) => "usual: {note}"
    .Failed(why) => "failed: {why.message}"
    _ => "other"
  }
}

screen Home() {
  column {
    match Updates.state {
      .Nothing => text("up to date")
      .Loading(done) => text("downloading {round(done * 100)}%")
      .Ready(.Urgent, note) => {
        text("Required: {note}")
        button("Update now") { Updates.restart() }
      }
      .Ready(.Important, note) => {
        text("Ready: {note}")
        button("Restart") { Updates.restart() }
      }
      .Ready(.Usual, _) => text("quiet")
      .Failed(why) => text("error: {why.message}")
      _ => { }
    }
    button("Check") { refresh() }
  }
}

fn main() {
  Updates.setup(UpdateSetup { after: 1s, every: 5m, on_leave: true, ready_wait: 5s })
  open(Home())
  Updates.ready()
}

test "default check answers nothing and setup counts" {
  Updates.setup(UpdateSetup { after: 1s, every: 5m, on_leave: true, ready_wait: 5s })
  Updates.ready()
  check(calls(Updates.setup) == 1 && calls(Updates.ready) == 1)
  refresh()
  check(seen == "nothing")
}

test "who joins a channel stays in it" {
  earlier {
    check(Updates.channel() == nil)
    Updates.join("beta")
  }
  check(Updates.channel() == "beta")
  Updates.join("preview/login-fix")
  check(Updates.channel() == "preview/login-fix")
  Updates.join("preview/../bad")
  check(Updates.channel() == "preview/login-fix")
  Updates.join(nil)
  check(Updates.channel() == nil && calls(Updates.join) == 3)
  answer(Updates.channel, "nightly")
  check(Updates.channel() == "nightly")
}

test "local group stays across starts and ignores bad names" {
  earlier {
    check(Updates.group() == nil)
    Updates.set_group("QA")
  }
  check(Updates.group() == "qa")
  Updates.set_group("Not a group")
  Updates.set_group("a/b")
  check(Updates.group() == "qa")
  Updates.set_group(nil)
  check(Updates.group() == nil && calls(Updates.set_group) == 3)
  answer(Updates.group, "staff")
  check(Updates.group() == "staff")
}

test "answered check and changed events drive the screen" {
  answer(Updates.check, .Ready(.Important, "Fixes sign-in"))
  open(Home())
  check(shows("up to date"))
  press("Check")
  check(seen == "important: Fixes sign-in" && calls(Updates.check) == 1)
  happen(Updates.changed, .Loading(0.5))
  check(shows("downloading 50%"))
  happen(Updates.changed, .Ready(.Urgent, "Security fix"))
  check(shows("Required: Security fix"))
  press("Update now")
  check(calls(Updates.restart) == 1)
  happen(Updates.changed, .Failed(.Offline))
  check(shows("error: There is no connection"))
}
"#;
    project.write("updates_app.drip", source);
    let (ok, out) = project.drip(&["test", "updates_app.drip"]);
    assert!(ok, "{out}");
    let (ok, out) = project.drip(&["docs", "Updates"]);
    assert!(ok, "{out}");
    assert!(out.contains("Updates.state"), "{out}");
    assert!(out.contains("drip guide release"), "{out}");
}

/// Keeps what `main` asks the web for, which is what it found.
#[derive(Default)]
struct Shown(String);

impl Outside for Shown {
    fn say(&mut self, out: Out) {
        assert!(!matches!(out, Out::Refused | Out::NotSaved(_)), "{out:?}");
        if let Out::Start { inputs, .. } = out {
            let Some(Value::Text(text)) = inputs.last() else {
                panic!("{inputs:?}");
            };
            self.0 = text.trim_start_matches('/').into();
        }
    }
}

impl Project {
    fn rollback(&self, more: &[&str]) -> (bool, String) {
        let args = ["rollback", "app.drip", "AndroidManifest.xml"];
        self.drip(&[&args, more].concat())
    }

    /// One start of the app on a phone, as `updates.rs` does it: a new release is held back until its first screen is there. Gives which
    /// release ran and what its `main` gave, and looks for the next one.
    fn starts(&self, build: u32) -> (u64, String) {
        let (mut releases, runs) = self.phone("phone", build);
        let list = runs.unwrap_or_else(|| self.build(build));
        let folder = self.0.join("values");
        std::fs::create_dir_all(&folder).unwrap();
        let is_new = releases.is_new();
        let since = Since {
            release: list.number,
            is_new,
            names: list.saved.keys().cloned().collect(),
            restore: list.restore.clone(),
        };
        let folders = Folders::one(&folder);
        let saved = Saved::open_since(&folders, ToyVault::default(), Duration::ZERO, since);
        let saved = saved.unwrap();
        let mut shown = Shown::default();
        let module_list = if list.to_app {
            self.build(build)
        } else {
            list.clone()
        };
        let mut live = Live::new(
            Vm::empty(LIMITS),
            self.module(&module_list),
            Some(saved),
            &mut shown,
        );
        let main = live.vm.name("app.main()");
        live.event(&mut shown, APP, main, vec![]);
        releases.shown().unwrap();
        if is_new {
            live.saved().unwrap().let_go();
        }
        releases.went_well().unwrap();
        live.remove_gone(releases.gone());
        while live.clean(1000) {}
        assert!(matches!(
            self.look(&mut releases),
            Ok(Next::Ready | Next::Nothing) | Err(Error::Here)
        ));
        (list.number, shown.0)
    }
}

/// Release 1. Each start says what it found, and only the first one writes.
const BEFORE: &str = "use http
needs Http(\"a.com\")
type Profile { name: text, born: int }
type Course { key id: int, name: text }
saved starts = 0
saved weekly = \"no\"
saved me = Profile { name: \"nobody\", born: 0 }
saved courses: [Course] = []
saved size = 1
fn main() {
  let found = \"{weekly}, {me.name} {me.born}, {courses.len}, {size}\"
  starts += 1
  if starts == 1 {
    weekly = \"old\"
    me = Profile { name: \"Ann\", born: 1999 }
    courses = [Course { id: 1, name: \"Art\" }]
    size = 2
  }
  Http.get(\"/{found}\") else { return }
}
";

/// Release 2: a value with a new name, a record without a field that had no default, one with a new field, a value that is new and
/// one that is gone.
const AFTER: &str = "use http
needs Http(\"a.com\")
type Profile { born: int }
type Course { key id: int, name: text, colour: text = \"grey\" }
saved begins = 0
saved per_week = \"no\" was weekly
saved me = Profile { born: 0 }
saved courses: [Course] = []
saved plan = \"no\"
saved starts = 0
fn main() {
  var found = \"{per_week}, {me.born}, {plan}, {starts}\"
  for it in courses { found = \"{found}, {it.colour}\" }
  begins += 1
  if begins == 1 {
    per_week = \"new\"
    me = Profile { born: 2001 }
    for it in courses { it.colour = \"red\" }
    plan = \"mine\"
  }
  Http.get(\"/{found}\") else { return }
}
";

/// The heart of `drip rollback`: the old code starts with what the newer one saved, and nothing is lost that nobody was told of.
#[test]
fn a_phone_goes_back_and_forth_with_its_values() {
    let project = Project::new("back");
    project.write("app.drip", BEFORE);
    project.release();
    assert_eq!(project.starts(1), (1, "no, nobody 0, 0, 1".into()));
    project.write("app.drip", AFTER);
    project.write("release/gone", "app.size\n");
    let (good, text) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--yes",
        "--note",
        "Colours",
    ]);
    assert!(good, "{text}");
    assert_eq!(project.starts(1), (1, "old, Ann 1999, 1, 2".into()));
    assert_eq!(project.starts(1), (2, "old, 1999, no, 2, grey".into()));
    assert_eq!(project.starts(1), (2, "new, 2001, mine, 2, red".into()));

    // The scripts are in the middle of a change, and that keeps nobody from going back.
    project.write("app.drip", "fn main( {");
    let before = project.files();
    let (good, tried) = project.rollback(&["--try"]);
    assert!(good && project.files() == before, "{tried}");
    let (good, text) = project.rollback(&[]);
    assert!(!good && text.contains("add `--yes`"), "{text}");
    assert!(project.files() == before);
    let (good, text) = project.rollback(&["--yes"]);
    assert!(good, "{text}");
    for says in [
        "Release 3, version 1.2, brings back release 1, version 1.0, of 20",
        "\nNow it's release 2, version 1.1, of 20",
        " UTC: Colours\n",
        "Files that are as they were then: app.drip\nOver the air to build 1: 1 file, ",
        "  `app.courses` has `Course.colour` since release 2. That is lost once the app changes the value\n",
        "  `app.me` begins with its first value where release 2 saved it, because that is without `Profile.name`. What is there stays on the phone until the app sets `app.me`, and is lost then\n",
        "  `app.plan` came with release 2. It stays on the phone, and a later release finds it\n",
        "  `app.size` could go since release 2, because it's in `release/gone`. Where a phone has removed it, it begins with its first value\n",
        "  `app.weekly` is `app.per_week` since release 2. People see what they had before that, or its first value. What is in `app.per_week` stays on the phone, and a later release finds it\n",
        "release/server is for the web server",
    ] {
        assert!(text.contains(says), "{says}\n{text}");
    }
    assert_eq!(
        project.read("release/sent/3.about"),
        b"version 1.2\nback to 1\n"
    );
    let sent = |number: u64, ending: &str| {
        let made_for = project.build(1).made_for;
        project.read(&format!("release/sent/{number}-{made_for}.{ending}"))
    };
    assert_eq!(sent(3, "lines"), sent(1, "lines"));
    let list = List::decode(&sent(3, "list")).unwrap();
    assert!(
        !list.gone.contains("app.plan") && !list.saved.contains_key("app.me"),
        "{list:?}"
    );

    // This start only looks. Then the old code runs, twice, and what it can't read is still there after that.
    assert_eq!(project.starts(1), (2, "new, 2001, mine, 2, red".into()));
    assert_eq!(project.starts(1), (3, "old, nobody 0, 1, 2".into()));
    assert_eq!(project.starts(1), (3, "old, nobody 0, 1, 2".into()));

    // The repaired one finds all of it. Only the count of starts went on.
    project.write("app.drip", &AFTER.replace("begins == 1", "begins < 2"));
    let text = project.release();
    assert!(
        text.contains("Release 4") && text.contains("Over the air"),
        "{text}"
    );
    project.starts(1);
    assert_eq!(project.starts(1), (4, "new, 2001, mine, 5, red".into()));

    // Back once more, by the version. This time the old code changes what it doesn't know all of.
    let (good, text) = project.rollback(&["--yes", "--to", "1.0"]);
    assert!(
        good && text.contains("Release 5, version 1.4, brings back release 1,"),
        "{text}"
    );
    let (good, text) = project.rollback(&["--yes", "--to", "1.2"]);
    assert!(
        !good && text.contains("Release 5 has the code of release 1 already"),
        "{text}"
    );
}

/// `release/restore` names what a bad release got wrong, and phones find what they had before it.
#[test]
fn a_value_comes_back_as_it_was_before_a_bad_release() {
    let script = |first: &str| {
        format!(
            "use http
needs Http(\"a.com\")
saved cart = 0
saved notes = 0
fn main() {{
  let found = \"{{cart}} {{notes}}\"
  {first}
  notes += 1
  Http.get(\"/{{found}}\") else {{ return }}
}}
"
        )
    };
    let project = Project::new("restore");
    project.write("app.drip", &script("if cart == 0 { cart = 7 }"));
    // Nothing can be wrong before the first release.
    project.write("release/restore", "app.cart 1\n");
    assert!(
        project
            .refused()
            .contains("release/restore, line 1: there is no release 1 yet")
    );
    project.write("release/restore", "");
    project.release();
    assert_eq!(project.starts(1), (1, "0 0".into()));
    project.write("app.drip", &script("cart = 999"));
    project.release();
    project.starts(1);
    assert_eq!(project.starts(1), (2, "7 2".into()));
    assert_eq!(project.starts(1), (2, "999 3".into()));

    let not = "isn't a saved value and the releases that got it wrong, such as `app.cart 9` or `app.cart 9-10`";
    for (line, why) in [
        ("app.cart", format!("`app.cart` {not}")),
        ("app.cart 0", format!("`app.cart 0` {not}")),
        ("app.cart 2-1", format!("`app.cart 2-1` {not}")),
        ("app.cart two", format!("`app.cart two` {not}")),
        ("app.cart 2-3", "there is no release 3 yet".into()),
        ("app.card 2", "no release so far saved `app.card`".into()),
    ] {
        project.write("release/restore", &format!("\n{line}\n"));
        let refused = project.refused();
        assert!(
            refused.contains(&format!("release/restore, line 2: {why}")),
            "{refused}"
        );
        let (good, text) = project.rollback(&["--try"]);
        assert!(!good && text.contains(&why), "{text}");
    }
    project.write("release/restore", "app.cart 2\napp.cart 1-2\n");
    assert!(
        project
            .refused()
            .contains("line 2: `app.cart` is there twice")
    );

    let says = "Phones that had release 2 get `app.cart` back as it was before. What people changed in it since then is lost\n";
    project.write("release/restore", "app.cart 2\n");
    let (good, text) = project.rollback(&["--try"]);
    assert!(good && text.contains(says), "{text}");
    // The scripts are the same, but this alone is a release.
    let (_, text) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(text.contains("Release 3") && text.contains(says), "{text}");
    project.write("app.drip", &script(""));
    assert!(project.release().contains(says));
    project.starts(1);
    assert_eq!(project.starts(1), (3, "7 5".into()));
    assert_eq!(project.starts(1), (3, "7 6".into()));
    let text = project.release();
    assert!(
        text.contains("Nothing has changed since the last release"),
        "{text}"
    );

    // The old code can do it too.
    project.write("app.drip", &script("cart = 555"));
    project.release();
    project.starts(1);
    project.starts(1);
    project.write("release/restore", "app.cart 2-4\n");
    let (good, text) = project.rollback(&["--yes"]);
    assert!(
        good && text.contains("Release 5, version 1.4, brings back release 3"),
        "{text}"
    );
    project.starts(1);
    assert_eq!(project.starts(1).1.split(' ').next(), Some("7"));

    // What the source doesn't save any more has no old value to go to.
    let without = script("")
        .replace("saved cart = 0\n", "")
        .replace("{cart}", "0");
    project.write("app.drip", &without);
    project.write("release/gone", "app.cart\n");
    let text = project.release();
    assert!(
        text.contains("`app.cart` isn't put back, because this release doesn't save it\n"),
        "{text}"
    );
}

/// What the message calls lost is lost, and nothing else is.
#[test]
fn what_the_old_code_changes_is_as_the_old_code_has_it() {
    let project = Project::new("back-writes");
    let before = BEFORE
        .replace("starts == 1 {", "starts == 1 || starts == 4 {")
        .replace(
            "courses = [Course { id: 1, name: \"Art\" }]",
            "courses.push(Course { id: starts, name: \"Art\" })",
        );
    project.write("app.drip", &before);
    project.release();
    project.starts(1);
    project.write("app.drip", AFTER);
    project.write("release/gone", "app.size\n");
    project.release();
    project.starts(1);
    project.starts(1);
    let (good, text) = project.rollback(&["--yes"]);
    assert!(good, "{text}");
    project.starts(1);
    assert_eq!(project.starts(1), (3, "old, nobody 0, 1, 2".into()));
    assert_eq!(project.starts(1), (3, "old, nobody 0, 1, 2".into()));
    assert_eq!(project.starts(1), (3, "old, Ann 1999, 2, 2".into()));
    project.write("app.drip", &AFTER.replace("begins == 1", "begins < 2"));
    project.release();
    project.starts(1);
    let (number, found) = project.starts(1);
    assert_eq!((number, &*found), (4, "new, 1999, mine, 6, grey, grey"));
}

/// The names go through every command, also when the module is only in an older app.
#[test]
fn releases_have_names_and_their_files_stay() {
    let project = Project::new("names");
    let script = |at: usize| {
        format!(
            "saved at = 3\nfn main() {{\n  let stops = [1, 2, {at}]\n{}  at = stops[at]\n}}\n",
            "\n".repeat(at)
        )
    };
    project.write("app.drip", &script(1));
    project.release();
    // A new app build each time. The first module was only ever in the first of them.
    for number in [2, 3] {
        project.write("app.drip", &script(number));
        let permissions = ["INTERNET", "VIBRATE", "NFC"];
        project.write("AndroidManifest.xml", &manifest(&permissions[..number]));
        let text = project.release();
        assert!(
            text.contains(&format!("Release {number}, version {number}.0")),
            "{text}"
        );
    }
    let bug = |name: &str| {
        let module = project.build(1).files[0].name;
        let path = ["server", "app"].map(|it| format!("release/{it}/files/{module}"));
        let path = path.iter().find(|it| project.0.join(it).exists()).unwrap();
        let start = drip_code::decode(&project.read(path)).unwrap().starts[0].func;
        let all = (0..40).map(|at| {
            project
                .drip(&["bug", name, &format!("Range {start}:{at}")])
                .1
        });
        all.collect::<String>()
    };
    assert!(bug("1.0").contains("app.drip:5:"), "{}", bug("1.0"));
    let (good, text) = project.rollback(&["--yes", "--to", "@-2"]);
    assert!(
        good && text.contains("brings back release 1, version 1.0"),
        "{text}"
    );
    assert!(bug("@").contains("app.drip:5:"));
    for (name, why) in [
        (
            "@-1",
            "`@-1` is before the first release. The newest are 3.1 (`@`)",
        ),
        ("beta@-1", "There are no channels yet"),
        (
            "7.7",
            "There is no release `7.7`. The newest are 3.1 (`@`), 3.0 (undone), 2.0 (undone), 1.0 (undone)",
        ),
    ] {
        let (good, text) = project.drip(&["bug", name, "Range 0:0"]);
        assert!(!good && text.contains(why), "{text}");
        let (good, text) = project.rollback(&["--yes", "--to", name]);
        assert!(!good && text.contains(why), "{text}");
    }
    // Without the module it says where it has to be.
    let module = project.build(2).files[0].name;
    std::fs::remove_file(project.0.join(format!("release/server/files/{module}"))).unwrap();
    let (good, text) = project.rollback(&["--yes", "--to", "2.0"]);
    let why = format!("A module of release 2 isn't here: release/server/files/{module}\n");
    assert!(!good && text.contains(&why), "{text}");
}

/// git in a folder, with settings of its own.
fn git(folder: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    for (name, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.com"),
        ("init.defaultBranch", "main"),
    ] {
        command.args(["-c", &format!("{name}={value}")]);
    }
    let out = command
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// One repository can have the app next to its server.
#[test]
fn an_app_in_a_folder_of_a_repository_is_released() {
    let app = Project::new("inside/app");
    let top = app.0.parent().unwrap();
    let server = top.with_file_name("release-inside.git");
    for old in [&top.join(".git"), &server] {
        let _ = std::fs::remove_dir_all(old);
    }
    let release = ["release", "app.drip", "AndroidManifest.xml", "--yes"];
    app.drip(&release);
    git(top, &["init", "--quiet"]);
    git(top, &["add", "."]);
    git(top, &["commit", "--quiet", "-m", "One"]);
    git(
        top,
        &["init", "--quiet", "--bare", server.to_str().unwrap()],
    );
    git(top, &["remote", "add", "origin", server.to_str().unwrap()]);
    git(top, &["push", "--quiet", "-u", "origin", "main"]);
    app.write("app.drip", &SCRIPT.replace("\"/\"", "\"/2\""));
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let command = command.env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"));
    let out = command.args(release).current_dir(&app.0).output().unwrap();
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "");
    assert!(out.status.success());
}

/// Both would make release 2, and phones would keep the first of them.
#[test]
fn two_developers_never_make_the_same_release() {
    let ann = Project::new("others");
    let said = |project: &Project, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
        let command = command.env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"));
        let out = command.args(args).current_dir(&project.0).output().unwrap();
        let text = String::from_utf8(out.stderr).unwrap();
        (out.status.success(), text)
    };
    let release = ["release", "app.drip", "AndroidManifest.xml", "--yes"];
    let back = ["rollback", "app.drip", "AndroidManifest.xml", "--yes"];
    assert_eq!(said(&ann, &release), (true, NO_GIT.into()));
    ann.write(".gitignore", "/release/server\n/release/app\n");
    git(&ann.0, &["init", "--quiet"]);
    git(&ann.0, &["add", "."]);
    git(&ann.0, &["commit", "--quiet", "-m", "One"]);
    let alone =
        "Nobody else's releases were looked for, because this branch has no upstream in git\n";
    ann.write("app.drip", &SCRIPT.replace("\"/\"", "\"/2\""));
    assert_eq!(said(&ann, &release), (true, alone.into()));
    git(&ann.0, &["add", "."]);
    git(&ann.0, &["commit", "--quiet", "-m", "Two"]);

    // Ben has a copy, with the keys and files that aren't in git.
    let server = ann.0.with_file_name("release-others.git");
    let ben = Project(ann.0.with_file_name("release-others-ben"));
    for old in [&server, &ben.0] {
        let _ = std::fs::remove_dir_all(old);
    }
    let server = server.to_str().unwrap();
    git(&ann.0, &["init", "--quiet", "--bare", server]);
    git(&ann.0, &["remote", "add", "origin", server]);
    git(&ann.0, &["push", "--quiet", "-u", "origin", "main"]);
    let out = Command::new("cp")
        .arg("-R")
        .arg(&ann.0)
        .arg(&ben.0)
        .status();
    assert!(out.unwrap().success());

    // Nobody has anything new. Then Ann goes back, and Ben knows nothing of it.
    assert_eq!(said(&ben, &release), (true, String::new()));
    assert_eq!(said(&ann, &back), (true, String::new()));
    git(&ann.0, &["add", "."]);
    git(&ann.0, &["commit", "--quiet", "-m", "Back"]);
    git(&ann.0, &["push", "--quiet"]);
    ben.write("app.drip", &SCRIPT.replace("\"/\"", "\"/3\""));
    let state = || {
        (
            git(&ben.0, &["status", "--porcelain=v1", "--branch"]),
            git(&ben.0, &["rev-parse", "HEAD"]),
            ben.files_but_git(),
        )
    };
    let before = state().2;
    for args in [
        &release[..],
        &back,
        &["release", "app.drip", "AndroidManifest.xml", "--try"],
    ] {
        let why = "origin/main has release 3, which isn't here\n  Fix: get it first (`git pull`)\n";
        assert_eq!(said(&ben, args), (false, why.into()));
    }
    let after = state();
    assert!(after.2 == before, "it wrote something");
    assert!(
        after
            .0
            .starts_with("## main...origin/main [behind 1]\n M app.drip\n"),
        "{}",
        after.0
    );

    // Without a connection he goes on, and hears of it. Then there are two of them.
    git(&ben.0, &["config", "remote.origin.url", "/nowhere"]);
    let far = "Nobody else's releases were looked for, because git can't reach origin/main\n";
    assert_eq!(said(&ben, &release), (true, far.into()));
    git(&ben.0, &["config", "remote.origin.url", server]);
    ben.write("app.drip", &SCRIPT.replace("\"/\"", "\"/4\""));
    let (good, why) = said(&ben, &release);
    assert!(
        !good
            && why.starts_with(
                "origin/main has another release 3 than this folder, so two people made it\n"
            ),
        "{why}"
    );
    // As the message says.
    git(&ben.0, &["checkout", "--quiet", "app.drip"]);
    for file in ben.files_but_git() {
        if file.0.to_str().unwrap().contains("release/sent/3") {
            std::fs::remove_file(file.0).unwrap();
        }
    }
    git(&ben.0, &["pull", "--quiet", "--ff-only"]);
    ben.write("app.drip", &SCRIPT.replace("\"/\"", "\"/4\""));
    assert_eq!(said(&ben, &release), (true, String::new()));
    assert_eq!(ben.read("release/sent/4.about"), b"version 1.3\n");
}

#[test]
fn a_larger_heap_reaches_the_existing_build() {
    let project = Project::new("settings");
    project.release();
    project.write("app.drip", &format!("memory 256 MB\n{SCRIPT}"));
    let text = project.release();
    assert!(
        text.starts_with("Release 2, version 1.1\nOver the air to build 1: "),
        "{text}"
    );
    assert!(!text.contains("store needs"), "{text}");
    let (ok, listing) = project.drip(&["settings", "app.drip"]);
    assert!(
        ok && listing.contains("memory 256 MB") && listing.contains("app.drip:1"),
        "{listing}"
    );
    assert!(
        listing.contains("saved 32 MB") && listing.contains("default"),
        "{listing}"
    );
}

#[test]
fn moving_files_keeps_the_module_release_and_saved_values() {
    let p = Project::new("folders");
    p.write("app.drip", "use login\nfn main() { login.start() }\n");
    p.write("login.drip", "use http\nuse otp\nneeds Http(\"a.com\")\npub fn start() { Http.get(\"/{otp.next()}\") else { return } }\n");
    let count = "saved visits = 0\npub fn next() -> int { visits += 1  return visits }\n";
    p.write("otp.drip", count);
    p.release();
    let first = p.build(1);
    assert!(first.saved.contains_key("otp.visits"));
    let module = format!("release/app/files/{}", first.files[0].name);
    let bytes = p.read(&module);
    let list = p.read("release/app/release.list");
    assert_eq!(p.starts(1), (1, "1".into()));

    std::fs::create_dir_all(p.0.join("login/code")).unwrap();
    for (from, to) in [
        ("login.drip", "login/login.drip"),
        ("otp.drip", "login/code/otp.drip"),
    ] {
        std::fs::rename(p.0.join(from), p.0.join(to)).unwrap();
    }
    assert_eq!(p.release(), "Nothing has changed since the last release\n");
    assert!(p.read("release/app/release.list") == list);
    assert!(p.read(&module) == bytes);

    // Rebuild from scratch with the same keys. Compare at the same release time.
    std::fs::rename(p.0.join("release"), p.0.join(".flat")).unwrap();
    p.release();
    let mut moved = p.build(1);
    moved.made_at = first.made_at;
    assert!(moved.encode().unwrap() == list);
    assert!(p.read(&module) == bytes);
    let lines = format!("release/sent/1-{}.lines", first.made_for);
    let lines = drip_compiler::Lines::decode(&p.read(&lines)).unwrap();
    assert!(
        lines
            .files()
            .iter()
            .any(|(path, _)| path == "login/code/otp.drip")
    );

    // A phone with the old build gets a real update and keeps counting.
    p.write("login/code/otp.drip", &count.replace("+= 1", "+= 10"));
    assert!(p.release().contains("Over the air"));
    assert_eq!(p.starts(1), (1, "2".into()));
    assert_eq!(p.starts(1), (2, "12".into()));
}

#[test]
fn release_refuses_screen_over_for_an_engine_without_it() {
    let p = Project::new("over-ability");
    let v1 = "screen Sure() -> bool { button(\"Yes\") { back(true) } }\nscreen Home() { button(\"Ask\") { let yes = ask(Sure()) else { return }  if yes { toast(\"ok\") } } }\nfn main() { open(Home()) }\n";
    p.write("app.drip", v1);
    p.release();

    // Simulate an older shipped build whose engine did not have `screen.over`.
    let mut old = p.build(1);
    old.features.retain(|it, _| {
        !(it.kind == drip_engine::release::Kind::Engine && it.name.starts_with("screen.over"))
    });
    std::fs::write(p.0.join("release/builds/1.list"), old.encode().unwrap()).unwrap();

    // Switching `Sure` to `over dialog` must be refused for build 1 and require a new store build.
    let v2 = v1.replace("-> bool {", "-> bool over dialog {");
    p.write("app.drip", &v2);
    let out = decided(&p.release());
    assert!(
        out.contains("Only with an app from the store for build 1:")
            && out.contains("`screen.over` is missing")
            && out.contains("The store needs build 2:"),
        "{out}"
    );
    // And an engine without `screen.over` also refuses the release list on the phone.
    let rel2 = drip_engine::release::List::decode(&p.read("release/app/release.list")).unwrap();
    let lacks = drip_engine::release::lacks(&old, &rel2);
    assert!(
        lacks.iter().any(|it| matches!(
            it,
            drip_engine::release::Lack::Missing(f)
                if f.kind == drip_engine::release::Kind::Engine && f.name == "screen.over"
        )),
        "{lacks:?}"
    );
}

#[test]
fn removing_builds_never_reuses_a_build_number() {
    // 1. Only build removed after OTAs and rollback -> next store build is 2 (version 2.0).
    let p = Project::new("only-build-removed");
    p.release();
    p.write("app.drip", &SCRIPT.replace("\"/\"", "\"/2\""));
    p.release();
    let (ok, rb) = p.drip(&["rollback", "app.drip", "AndroidManifest.xml", "--yes"]);
    assert!(ok, "{rb}");
    assert_eq!(p.read("release/sent/3.about"), b"version 1.2\nback to 1\n");

    std::fs::remove_file(p.0.join("release/builds/1.list")).unwrap();
    std::fs::remove_file(p.0.join("release/builds/1.native")).unwrap();
    let (ok, rb_empty) = p.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--to",
        "1.1",
        "--yes",
    ]);
    assert!(
        !ok && rb_empty.contains("No app build is in use"),
        "{rb_empty}"
    );

    let said = p.release();
    assert!(said.contains("Release 4, version 2.0\n"), "{said}");
    assert!(said.contains("The store needs build 2:\n"), "{said}");
    assert!(p.0.join("release/builds/2.list").exists());
    assert_eq!(p.read("release/app/version"), b"2.0");
    assert_eq!(p.read("release/sent/4.about"), b"version 2.0\n");

    // 2. Newest of two builds removed -> OTA & rollback keep version >= 2.x, next store build is 3 (3.0).
    let p2 = Project::new("newest-build-removed");
    p2.release(); // build 1, release 1, version 1.0
    let base_manifest = manifest(&["INTERNET"]);
    let extra_manifest = manifest(&["INTERNET", "CAMERA"]);
    p2.write("AndroidManifest.xml", &extra_manifest);
    let b2 = p2.release(); // build 2, release 2, version 2.0
    assert!(b2.contains("Release 2, version 2.0\n"), "{b2}");
    assert!(p2.0.join("release/builds/2.list").exists());

    // Remove newest build (build 2), revert manifest to build 1, make an OTA update.
    std::fs::remove_file(p2.0.join("release/builds/2.list")).unwrap();
    std::fs::remove_file(p2.0.join("release/builds/2.native")).unwrap();
    p2.write("AndroidManifest.xml", &base_manifest);
    p2.write("app.drip", &SCRIPT.replace("\"/\"", "\"/ota\""));
    let ota = p2.release();
    assert!(ota.contains("Release 3, version 2.1\n"), "{ota}");
    assert!(!ota.contains("The store needs"), "{ota}");
    assert_eq!(p2.read("release/sent/3.about"), b"version 2.1\n");

    // Rollback to release 1 gets version 2.2 (never goes backwards to 1.x).
    let (ok, rb2) = p2.drip(&[
        "rollback",
        "app.drip",
        "AndroidManifest.xml",
        "--to",
        "1.0",
        "--yes",
    ]);
    assert!(ok && rb2.contains("Release 4, version 2.2"), "{rb2}");
    assert_eq!(p2.read("release/sent/4.about"), b"version 2.2\nback to 1\n");

    // Next store build gets build 3, version 3.0 (never reuses build 2).
    p2.write("AndroidManifest.xml", &extra_manifest);
    let b3 = p2.release();
    assert!(b3.contains("Release 5, version 3.0\n"), "{b3}");
    assert!(b3.contains("The store needs build 3:\n"), "{b3}");
    assert!(p2.0.join("release/builds/3.list").exists());
    assert_eq!(p2.read("release/app/version"), b"3.0");
}

#[test]
fn release_asks_before_signing_and_writing() {
    let p = Project::new("ask-before-write");
    let before = p.files();

    // Without a terminal and without `--yes`, a new store build prints the plan, writes nothing, and refuses.
    let (ok, text) = p.drip(&["release", "app.drip", "AndroidManifest.xml"]);
    assert!(!ok, "{text}");
    assert!(text.contains("Release 1, version 1.0\n"), "{text}");
    assert!(
        text.contains("Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`"),
        "{text}"
    );
    assert_eq!(p.files(), before);

    // `--try` never asks and writes nothing.
    let (ok, tried) = p.tried();
    assert!(ok && tried.contains("Release 1, version 1.0\n"), "{tried}");

    // Interactive PTY check: store build asks `Sign and write release 1?`, answering `no` writes nothing,
    // answering `yes` writes release 1; OTA asks `Sign and write release 2?`; missing optional env asks once.
    let pty_run = |args: &[&str], input: &str| -> (bool, String) {
        let script = r#"
import os, pty, select, subprocess, sys
cwd, feed, exe = sys.argv[1], sys.argv[2].encode(), sys.argv[3:]
master, slave = pty.openpty()
env = dict(os.environ, GIT_CEILING_DIRECTORIES=os.path.dirname(cwd), NO_COLOR="1")
proc = subprocess.Popen(exe, cwd=cwd, stdin=slave, stdout=slave, stderr=slave, env=env, close_fds=True)
os.close(slave)
out = bytearray()
sent = False
while True:
    r, _, _ = select.select([master], [], [], 0.05)
    if r:
        try:
            chunk = os.read(master, 4096)
        except OSError:
            break
        if not chunk:
            break
        out.extend(chunk)
        if not sent and b"Type `yes`:" in out:
            os.write(master, feed)
            sent = True
    elif proc.poll() is not None:
        break
os.close(master)
sys.stdout.buffer.write(out)
sys.exit(proc.wait())
"#;
        let out = Command::new("python3")
            .arg("-c")
            .arg(script)
            .arg(&p.0)
            .arg(input)
            .arg(env!("CARGO_BIN_EXE_drip"))
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text)
    };

    // Store build: saying `no` writes nothing.
    let (ok, text) = pty_run(&["release", "app.drip", "AndroidManifest.xml"], "no\n");
    assert!(!ok, "{text}");
    assert!(
        text.contains("Sign and write release 1? Type `yes`:"),
        "{text}"
    );
    assert!(text.contains("Nothing was done"), "{text}");
    assert_eq!(p.files(), before);

    // Store build: saying `yes` signs and writes release 1.
    let (ok, text) = pty_run(&["release", "app.drip", "AndroidManifest.xml"], "yes\n");
    assert!(ok, "{text}");
    assert_eq!(
        text.matches("Sign and write release 1? Type `yes`:")
            .count(),
        1,
        "{text}"
    );
    assert!(p.0.join("release/builds/1.list").exists());

    // When nothing is new, no question is asked even without `--yes` or a terminal.
    let (ok, nothing) = p.drip(&["release", "app.drip", "AndroidManifest.xml"]);
    assert!(
        ok && nothing == "Nothing has changed since the last release\n",
        "{nothing}"
    );

    // OTA release without a terminal refuses and writes nothing.
    p.write("app.drip", &SCRIPT.replace("\"/\"", "\"/2\""));
    let before_ota = p.files();
    let (ok, text) = p.drip(&["release", "app.drip", "AndroidManifest.xml"]);
    assert!(!ok && text.contains("Release 2, version 1.1\n"), "{text}");
    assert!(text.contains("add `--yes`"), "{text}");
    assert_eq!(p.files(), before_ota);

    // OTA release with missing optional env asks exactly ONCE (`Sign and write release 2?`).
    p.write(
        "app.drip",
        &format!(
            "env OPTIONAL_TAG: text?\n{}",
            SCRIPT.replace("\"/\"", "\"/2\"")
        ),
    );
    let (ok, text) = pty_run(&["release", "app.drip", "AndroidManifest.xml"], "yes\n");
    assert!(ok, "{text}");
    assert!(text.contains("OPTIONAL_TAG"), "{text}");
    assert_eq!(text.matches("Type `yes`:").count(), 1, "{text}");
    assert!(
        text.contains("Sign and write release 2? Type `yes`:"),
        "{text}"
    );
    assert!(p.0.join("release/sent/2.about").exists());
}

/// Minimal valid ZIP archive (stored entries) for testing `drip built` with an `.apk`.
fn mini_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = vec![];
    let mut central = vec![];
    for &(name, data) in entries {
        let offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let len = data.len() as u32;
        out.extend(b"PK\x03\x04");
        out.extend(20u16.to_le_bytes()); // version needed
        out.extend(0u16.to_le_bytes()); // flags
        out.extend(0u16.to_le_bytes()); // method: store
        out.extend([0u8; 8]); // time, date, crc (unused by name scan)
        out.extend(len.to_le_bytes());
        out.extend(len.to_le_bytes());
        out.extend((name_bytes.len() as u16).to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend(name_bytes);
        out.extend(data);

        central.extend(b"PK\x01\x02");
        central.extend(20u16.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend([0u8; 8]);
        central.extend(len.to_le_bytes());
        central.extend(len.to_le_bytes());
        central.extend((name_bytes.len() as u16).to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u16.to_le_bytes());
        central.extend(0u32.to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend(central);
    out.extend(b"PK\x05\x06");
    out.extend(0u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend(cd_size.to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[test]
fn fonts_pictures_and_icons_are_part_of_what_a_build_can_do() {
    let project = Project::new("assets");
    let base = "theme App {\n  fonts { body: font(\"Sans\", 16) }\n}\n\
                screen Home() { text(\"Hello\") }\n\
                fn main() { open(Home()) }\n";
    project.write("app.drip", base);
    // System font `"Sans"` needs no file in `fonts/`.
    let (ok, checked) = project.drip(&["check", "app.drip"]);
    assert!(ok, "{checked}");
    project.release(); // Build 1: no bundled assets.

    // Naming a font, picture or icon that isn't in the app folder fails both `drip check` and `drip release`.
    let missing_all = "theme App {\n  fonts { title: font(\"Inter\", 20) }\n}\n\
                       screen Home() {\n  image(picture(\"logo.png\"), about: \"Logo\")\n  icon(\"bell\")\n}\n\
                       fn main() { open(Home()) }\n";
    project.write("app.drip", missing_all);
    let (ok, checked) = project.drip(&["check", "app.drip"]);
    assert!(!ok, "{checked}");
    assert!(checked.contains("fonts/Inter.ttf"), "{checked}");
    assert!(checked.contains("pictures/logo.png"), "{checked}");
    assert!(checked.contains("icons/bell.png"), "{checked}");
    let refused = project.refused();
    assert!(
        refused.contains("`fonts/Inter.ttf` isn't in the app's folder"),
        "{refused}"
    );
    assert!(
        refused.contains("`pictures/logo.png` isn't in the app's folder"),
        "{refused}"
    );
    assert!(
        refused.contains("`icons/bell.png` isn't in the app's folder"),
        "{refused}"
    );

    // Add all three files: `drip check` passes; build 1 lacks them so it needs the store, while build 2 is created.
    project.write("fonts/Inter.ttf", "ttf-v1");
    project.write("pictures/logo.png", "png-logo");
    project.write("icons/bell.png", "png-bell");
    let (ok, checked) = project.drip(&["check", "app.drip"]);
    assert!(ok, "{checked}");
    let said = project.release();
    assert!(
        said.contains("Only with an app from the store for build 1:"),
        "{said}"
    );
    assert!(
        said.contains("the file fonts/Inter.ttf is missing (app.drip:2:"),
        "{said}"
    );
    assert!(
        said.contains("write `if has font(\"Inter\") { .. } else { .. }`"),
        "{said}"
    );
    assert!(
        said.contains("the file pictures/logo.png is missing (app.drip:5:"),
        "{said}"
    );
    assert!(
        said.contains("the file icons/bell.png is missing (app.drip:6:"),
        "{said}"
    );
    assert!(said.contains("The store needs build 2:"), "{said}");
    assert!(said.contains("the file fonts/Inter.ttf is new"), "{said}");
    assert!(said.contains("the file pictures/logo.png is new"), "{said}");
    assert!(said.contains("the file icons/bell.png is new"), "{said}");
    assert!(!said.contains("Over the air to build 1"), "{said}");

    // Now edit a page using Inter without `has`: build 2 gets it OTA, build 1 still stays on store.
    project.write("app.drip", &missing_all.replace("\"Logo\"", "\"Brand\""));
    let said = project.release();
    assert!(
        said.contains("Only with an app from the store for build 1:"),
        "{said}"
    );
    assert!(said.contains("Over the air to build 2:"), "{said}");
    assert!(!said.contains("Over the air to build 1"), "{said}");
    assert!(!said.contains("The store needs"), "{said}");

    // A phone on build 1 refuses build 2's signed list even if handed to it directly.
    let two = project.build(2).short_name();
    let (mut phone1, _) = project.phone("phone1", 1);
    let wrong = project.read(&format!("release/server/{two}/0.list"));
    let err = phone1.offer(&wrong).unwrap_err().to_string();
    assert!(err.contains("the file fonts/Inter.ttf is missing"), "{err}");

    // Guarding with `if has font/picture/icon` lets build 1 get the update over the air,
    // while build 2 compiles to the exact same bytecode it already has.
    let guarded = "theme App {\n  fonts {\n    title: if has font(\"Inter\") { font(\"Inter\", 20) } else { font(\"Sans\", 20) }\n  }\n}\n\
                   screen Home() {\n  if has picture(\"logo.png\") { image(picture(\"logo.png\"), about: \"Brand\") } else { text(\"Brand\") }\n  if has icon(\"bell\") { icon(\"bell\") } else { text(\"Bell\") }\n}\n\
                   fn main() { open(Home()) }\n";
    project.write("app.drip", guarded);
    let said = project.release();
    assert!(said.contains("Over the air to build 1:"), "{said}");
    assert!(said.contains("Nothing new for build 2"), "{said}");
    assert!(!said.contains("Only with an app from the store"), "{said}");

    // A further script edit now goes over the air to BOTH build 1 and build 2.
    let guarded2 = guarded.replace("\"Brand\"", "\"Brand 2\"");
    project.write("app.drip", &guarded2);
    let said = project.release();
    assert!(said.contains("Over the air to build 1:"), "{said}");
    assert!(said.contains("Over the air to build 2:"), "{said}");
    assert!(!said.contains("Only with an app from the store"), "{said}");

    // A dynamically worked-out name produces a warning with file and line, without blocking the release.
    let dynamic = "screen Home(kind: text) {\n  icon(kind)\n}\n\
                   fn main() { open(Home(\"bell\")) }\n";
    project.write("app.drip", dynamic);
    let (ok, said) = project.tried();
    assert!(ok, "{said}");
    assert!(
        said.contains("Warning: the icon name is worked out while the app runs"),
        "{said}"
    );
    assert!(said.contains("app.drip:2:"), "{said}");

    // Replacing a bundled file's bytes triggers a new store build (build 3).
    project.write("app.drip", guarded);
    project.write("fonts/Inter.ttf", "ttf-v2");
    let said = project.release();
    assert!(
        said.contains("The store needs build 3:\n  the files of the app changed\n"),
        "{said}"
    );

    // `drip built` checks that the finished assets folder or `.apk` really has the listed files.
    puts_together(&project);
    let built = |extra: &[&str]| {
        let mut args = vec!["built", "app.drip", "AndroidManifest.xml"];
        args.extend_from_slice(&FINISHED);
        args.extend_from_slice(extra);
        project.drip(&args)
    };
    // Without an assets folder or `.apk`, `drip built` refuses because build 3 has bundled files.
    let (ok, text) = built(&[]);
    assert!(
        !ok && text.contains("Name the folder of assets or the `.apk`"),
        "{text}"
    );

    // With an assets folder missing `fonts/Inter.ttf`: fails.
    project.write("out/assets/pictures/logo.png", "png-logo");
    project.write("out/assets/icons/bell.png", "png-bell");
    let (ok, text) = built(&["out/assets"]);
    assert!(
        !ok && text.contains("the file fonts/Inter.ttf is in the app's list, and not here"),
        "{text}"
    );

    // With stale bytes for `fonts/Inter.ttf`: fails.
    project.write("out/assets/fonts/Inter.ttf", "ttf-v1");
    let (ok, text) = built(&["out/assets"]);
    assert!(!ok && text.contains("differ from build 3"), "{text}");

    // With exact matching files: passes!
    project.write("out/assets/fonts/Inter.ttf", "ttf-v2");
    let (ok, text) = built(&["out/assets"]);
    assert!(ok, "{text}");

    // With an extra unlisted file: fails.
    project.write("out/assets/icons/extra.png", "extra");
    let (ok, text) = built(&["out/assets"]);
    assert!(
        !ok && text.contains("the file icons/extra.png is here, and not in the app's list"),
        "{text}"
    );

    // Also works with a finished `.apk` (ZIP).
    let good_apk = mini_zip(&[
        ("assets/fonts/Inter.ttf", b"ttf-v2"),
        ("assets/pictures/logo.png", b"png-logo"),
        ("assets/icons/bell.png", b"png-bell"),
        ("classes.dex", b"dex"),
    ]);
    std::fs::write(project.0.join("out/good.apk"), good_apk).unwrap();
    let (ok, text) = built(&["out/good.apk"]);
    assert!(ok, "{text}");

    let bad_apk = mini_zip(&[
        ("assets/pictures/logo.png", b"png-logo"),
        ("assets/icons/bell.png", b"png-bell"),
    ]);
    std::fs::write(project.0.join("out/bad.apk"), bad_apk).unwrap();
    let (ok, text) = built(&["out/bad.apk"]);
    assert!(
        !ok && text.contains("the file fonts/Inter.ttf is in the app's list, and not here"),
        "{text}"
    );
}

#[test]
fn has_engine_capabilities_strips_dead_branches_and_ships_ota() {
    use drip_code::can::Can;
    use drip_engine::release::Kind;

    let p = Project::new("has-engine-caps");
    let v1 = "screen Home() { text(\"v1\") }\nfn main() { open(Home()) }\n";
    p.write("app.drip", v1);
    p.release();

    // Simulate an older shipped build 1 whose engine lacks `canvas`, `blur`, `shader`, `Display.use`.
    let mut old_list = p.build(1);
    let gone = [
        "draw.canvas",
        "draw.shapes",
        "look blur",
        "shader.def",
        "look fill 1",
        "display.size",
    ];
    let is_gone = |key: &str| {
        gone.iter().any(|it| {
            key.strip_prefix(it)
                .is_some_and(|it| it.is_empty() || it.starts_with(' '))
        })
    };
    old_list
        .features
        .retain(|it, _| it.kind != Kind::Engine || !is_gone(&it.name));
    std::fs::write(
        p.0.join("release/builds/1.list"),
        old_list.encode().unwrap(),
    )
    .unwrap();

    // Unguarded `blur` must be refused for build 1 with a one-sentence message suggesting `has look.blur`.
    let unguarded = "screen Home() { box(blur: 8) { text(\"v2\") } }\nfn main() { open(Home()) }\n";
    p.write("app.drip", unguarded);
    let tried = p.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(tried.0, "{}", tried.1);
    assert!(
        tried
            .1
            .contains("Only with an app from the store for build 1:")
            && tried.1.contains("the look `blur` is missing (app.drip:")
            && tried.1.contains("if has look.blur { .. } else { .. }"),
        "{}",
        tried.1
    );

    // Guarded with `if has ...`, the dead branch leaves zero trace and build 1 gets it over the air!
    let guarded = "\
fn glow(u: num, v: num, base: Color) -> Color { base }
screen Home() {
  if has look.blur {
    box(blur: 8) { text(\"blurred\") }
  } else {
    box(pad: 8) { text(\"plain\") }
  }
  if has canvas {
    canvas(\"Ring\", width: 80, height: 80) { w, h => [circle(w / 2, h / 2, 20, fill: #2563EB)] }
  } else {
    text(\"no canvas\")
  }
  if has shader {
    box(fill: shader(glow, base: #2563EB, else: #2563EB)) { text(\"shaded\") }
  } else {
    box(fill: #2563EB) { text(\"flat\") }
  }
  if has Display.use {
    button(\"Compact\") { Display.use(.Compact) }
  } else {
    text(\"fixed size\")
  }
}
fn main() { open(Home()) }
";
    p.write("app.drip", guarded);
    let out = p.release();
    assert!(
        out.contains("Over the air to build 1:")
            && !out.contains("The store needs")
            && out.contains("A new app for the store would bring the newer engine"),
        "{out}"
    );

    // Verify the module shipped for build 1 contains zero trace of `blur`, `canvas`, `shader`, or `display.size`,
    // and is accepted by an engine that lacks all of them.
    let short = old_list.short_name();
    let sent = List::decode(&p.read(&format!("release/sent/2-{short}.list"))).unwrap();
    assert!(drip_engine::release::lacks(&old_list, &sent).is_empty());
    let mod_bytes = p.read(&format!("release/server/files/{}", sent.files[0].name));
    let checked = drip_code::check(drip_code::decode(&mod_bytes).unwrap()).unwrap();
    let reduced = Can::all()
        .iter()
        .filter(|it| !is_gone(&it.key()))
        .cloned()
        .collect();
    assert_eq!(Can::lacks(&reduced, &checked), Ok(()));

    // Invalid `has look.<bogus>` is rejected at compile time.
    p.write(
        "app.drip",
        "screen Home() { if has look.nonexistent { text(\"a\") } }\nfn main() { open(Home()) }\n",
    );
    let bad = p.drip(&["check", "app.drip"]);
    assert!(
        !bad.0 && bad.1.contains("`Look` has no field `nonexistent`"),
        "{}",
        bad.1
    );
}

#[test]
fn short_sound_files_have_a_shared_budget_and_unique_names() {
    let app = Project::new("sound-limits");
    app.write("app.drip", "fn main() {}\n");
    let refuses = |why: &str| {
        let (ok, text) = app.drip(&["build", "app.drip", "module"]);
        assert!(!ok && text.contains(why), "{text}");
    };
    app.write("sounds/tick.wav", "x");
    app.write("sounds/tick.ogg", "x");
    refuses("two sound files");
    std::fs::remove_file(app.0.join("sounds/tick.ogg")).unwrap();
    app.write("sounds/tick.wav", &"x".repeat(512 * 1024 + 1));
    refuses("512 KiB");
    for i in 0..6 {
        app.write(&format!("sounds/{i}.mp3"), &"x".repeat(512 * 1024));
    }
    app.write("sounds/tick.wav", "x");
    refuses("3 MiB");
    for i in 0..12 {
        app.write(&format!("sounds/{i}.mp3"), "x");
    }
    refuses("12 files");
}

#[test]
fn sound_names_follow_the_build_on_the_phone() {
    let app = Project::new("sound-release");
    for file in [
        "sounds.drip",
        "sounds_android/sounds_android.drip",
        "sounds_android/native/SoundsAnswer.kt",
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins")
            .join(file);
        app.write(
            &format!("plugins/{file}"),
            &std::fs::read_to_string(path).unwrap(),
        );
    }
    let guarded = r#"use sounds
fn main() { if has sound "tick" { Sounds.play("tick") } }
"#;
    app.write("app.drip", guarded);
    app.release();
    app.write("sounds/tick.wav", "cue");
    let direct = "use sounds\nfn main() { Sounds.play(\"tick\") }\n";
    app.write("app.drip", &direct.replace("tick", "tik"));
    for args in [
        vec!["check", "app.drip"],
        vec!["build", "app.drip", "module"],
    ] {
        let (ok, text) = app.drip(&args);
        assert!(
            !ok && text.contains("tik") && text.contains("tick"),
            "{text}"
        );
    }
    app.write("app.drip", direct);
    let said = app.release();
    assert!(
        said.contains("build 1") && said.contains("the file sounds/tick is missing"),
        "{said}"
    );
    app.write(
        "app.drip",
        &guarded.replace("fn main() {", "state n = 0\nfn main() { n += 1\n"),
    );
    let said = app.release();
    assert!(said.contains("Over the air to build 1:"), "{said}");
    app.write(
        "app.drip",
        &format!("{direct}test \"a cue\" {{ main()\n check(calls(Sounds.play) == 1) }}\n"),
    );
    let (ok, text) = app.drip(&["test", "app.drip"]);
    assert!(ok, "{text}");
}

#[test]
fn plugin_prefix_with_no_script_change_needs_no_release() {
    let project = Project::new("default-query");
    project.release();
    project.write(
        "plugins/http.drip",
        &HTTP.replace("url: text", "url: text, query: private [text: text] = [:]"),
    );
    assert_eq!(
        project.release(),
        "Nothing has changed since the last release\n"
    );
}

#[test]
fn plugin_prefix_requires_the_same_known_inputs_and_result() {
    let p = Project::new("prefix-strict");
    let old = "url: text, count: int = 1";
    p.write("plugins/http.drip", &HTTP.replace("url: text", old));
    p.release();
    for inputs in [
        "url: text, query: [text: text] = [:], count: int = 1",
        "url: text, count: private int = 1, query: [text: text] = [:]",
        "url: text, count: num = 1.0, query: [text: text] = [:]",
        "url: text, limit: int = 1, query: [text: text] = [:]",
        "url: text, count: int = 1, limit: int = 1 + 1",
    ] {
        p.write("plugins/http.drip", &HTTP.replace("url: text", inputs));
        let refused = p.refused();
        assert!(
            refused.contains("`Http.get` isn't in build 1 of the app"),
            "{inputs}: {refused}"
        );
    }
    p.write(
        "plugins/http.drip",
        &HTTP.replace("url: text", "url: text, count: int = 1, extra: int"),
    );
    p.write(
        "app.drip",
        &SCRIPT.replace("get(\"/\")", "get(\"/\", extra: 1)"),
    );
    assert!(p.refused().contains("`Http.get` isn't in build 1"));
    p.write(
        "plugins/http.drip",
        &HTTP
            .replace("url: text", "url: text, count: int = 1, extra: int = 0")
            .replace("-> text!", "-> int!"),
    );
    p.write(
        "app.drip",
        &SCRIPT.replace("found = Http.get", "let n = Http.get"),
    );
    assert!(p.refused().contains("`Http.get` isn't in build 1"));
}

#[test]
fn plugin_prefix_plain_defaults_and_settings() {
    let p = Project::new("prefix-plain");
    p.release();
    p.write("plugins/http.drip", r#"pub settings {
  /// How often to try.
  tries: int = 2 from 1 to 5
}
pub enum Mode { Plain, Rich }
pub effect Http(host: text) {
  get(url: text, tries: int = settings.tries, mode: Mode = .Plain, flags: [int] = [], key: text? = nil, label: text = "a", enabled: bool = false) -> text!
}
"#);
    p.write("app.drip", &SCRIPT.replace("get(\"/\")", "get(\"/plain\", tries: 2, mode: .Plain, flags: [], key: nil, label: \"a\", enabled: false)"));
    let said = p.release();
    assert!(
        said.contains("Over the air to build 1") && !said.contains("store needs"),
        "{said}"
    );
}

#[test]
fn plugin_prefix_keeps_a_short_answer_in_drip() {
    let p = Project::new("prefix-answer");
    p.release();
    p.write(
        "plugins/track.drip",
        r#"pub effect Track { event(name: text, tags: [text] = []) }
answer Track { event(name: text) { log(name) } }
"#,
    );
    p.write(
        "app.drip",
        &format!(
            "use track\n{}",
            SCRIPT.replace(
                "fn main() {",
                "fn main() { Track.event(\"shown\", tags: [\"a\"]) "
            )
        ),
    );
    let said = p.release();
    assert!(said.contains("Over the air to build 1"), "{said}");
}

#[test]
fn plugin_prefix_is_one_call_per_build() {
    let p = Project::new("prefix");
    p.release();
    let plugin = HTTP.replace("url: text", "url: text, query: private [text: text] = [:]");
    p.write("plugins/http.drip", &plugin);
    p.write(
        "plugins/http_android/native/HttpAnswer.kt",
        "class HttpAnswer // takes query",
    );
    let script = SCRIPT.replace("found = Http.get(\"/\") else { return }",
        "if has Http.get { found = Http.get(\"/one\") else { return } }\n  found = Http.get(\"/two\", query: [:]) else { return }");
    p.write("app.drip", &script);
    let said = p.release();
    assert!(
        said.contains("Over the air to build 1") && !said.contains("store needs"),
        "{said}"
    );
    let (mut phone, _) = p.phone("prefix", 1);
    assert_eq!(p.look(&mut phone), Ok(Next::Ready));
    drop(phone);
    let list = p.phone("prefix", 1).1.unwrap();
    assert_eq!(p.asks(&list), ["http.Http.get a.com"]);
    let bytes = p.read(&format!("release/server/files/{}", list.files[0].name));
    let module = drip_code::decode(&bytes).unwrap();
    assert_eq!(
        module
            .funcs
            .iter()
            .flat_map(|f| &f.code)
            .filter(|i| i.op == drip_code::Op::Ask)
            .count(),
        2
    );
    assert_eq!(module.effects.len(), 1);
    assert_eq!(module.effects[0].inputs.len(), 1);
    assert_eq!(
        list.features
            .values()
            .find(|l| !l.inputs.is_empty())
            .unwrap()
            .inputs
            .len(),
        1
    );

    for query in ["[\"a\": \"b\"]", "values"] {
        let used = script.replace("query: [:]", &format!("query: {query}"));
        let used = used.replace("fn main()", "state values: [text: text] = [:]\nfn main()");
        p.write("app.drip", &used);
        let (_, said) = p.tried();
        assert!(
            said.contains("`query` of `Http.get` needs a new app"),
            "{said}"
        );
        assert!(said.contains("store needs build 2"), "{said}");
    }
}

#[test]
fn plugin_prefix_has_falls_back_to_a_short_call() {
    let p = Project::new("prefix-has");
    p.release();
    p.write(
        "plugins/http.drip",
        &HTTP.replace("url: text", "url: text, query: private [text: text] = [:]"),
    );
    let guarded = SCRIPT.replace(
        "found = Http.get(\"/\") else { return }",
        r#"
  if has Http.get {
    found = Http.get("/new", query: ["key": "a"]) else { return }
  } else {
    found = Http.get("/old") else { return }
  }
"#,
    );
    p.write("app.drip", &guarded);
    let said = p.release();
    assert!(
        said.contains("Over the air to build 1") && !said.contains("store needs"),
        "{said}"
    );
    let (mut phone, _) = p.phone("prefix-has", 1);
    assert_eq!(p.look(&mut phone), Ok(Next::Ready));
    drop(phone);
    let list = p.phone("prefix-has", 1).1.unwrap();
    let module = p.read(&format!("release/server/files/{}", list.files[0].name));
    assert!(module.windows(4).any(|w| w == b"/old"));
    assert!(!module.windows(4).any(|w| w == b"/new"));
}

#[test]
fn release_diff_shows_sources_sizes_features_and_saved_changes() {
    let p = Project::new("diff");
    p.write(
        "plugins/http.drip",
        "pub effect Http(host: text) { get(url: text) -> text!  post(url: text) -> text! }\n",
    );
    p.write(
        "app.drip",
        "use http\n\
         needs Http(\"a.com\")\n\
         env API_KEY: text\n\
         saved found = \"\"\n\
         saved old_flag = false\n\
         fn main() {\n\
           let key = API_KEY\n\
           old_flag = true\n\
           found = Http.get(key) else { return }\n\
         }\n",
    );
    p.write(".env", "API_KEY=first-top-secret-999\n");
    p.release();

    // Make an OTA change touching sources, features, hosts, saved, gone, and env secret, plus add a new file.
    p.write(
        "helper.drip",
        "pub fn path(key: text) -> text { \"/{key}\" }\n",
    );
    p.write("release/gone", "app.old_flag\n");
    p.write(
        "app.drip",
        "use http\n\
         use helper\n\
         needs Http(\"a.com\")\n\
         needs Http(\"b.com\")\n\
         env API_KEY: text\n\
         saved found = \"\"\n\
         saved extra = 0\n\
         fn main() {\n\
           let key = helper.path(API_KEY)\n\
           extra = extra + 1\n\
           found = Http.post(key) else { return }\n\
         }\n",
    );
    p.write(".env", "API_KEY=second-top-secret-888\n");

    // Remove the signing key and point `release/settings` at a dead server: `--diff` must need neither.
    std::fs::remove_file(p.0.join(".keys/release.pem")).unwrap();
    p.write("release/settings", "server http://127.0.0.1:9\nwait 1s\n");

    // `--full` without `--diff` is rejected.
    let (ok, _) = p.drip(&["release", "app.drip", "AndroidManifest.xml", "--full"]);
    assert!(!ok);

    // Standalone `--diff` writes nothing, needs no key and no server, and never prints secrets.
    let before = p.files();
    let (ok, out) = p.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--diff",
        "--weight",
        "important",
        "--note",
        "Adds helper",
    ]);
    assert!(ok, "{out}");
    assert_eq!(p.files(), before, "--diff must not modify files");
    assert!(
        out.contains("Diff for build 1 (vs release 1, version 1.0):"),
        "{out}"
    );
    assert!(out.contains("  ~ app.drip (+"), "{out}");
    assert!(out.contains("  + helper.drip (+1 lines)"), "{out}");
    assert!(out.contains("  Size: ") && out.contains(" -> "), "{out}");
    assert!(out.contains("  + feature: effect http.Http.post"), "{out}");
    assert!(out.contains("  - feature: effect http.Http.get"), "{out}");
    assert!(out.contains("  + host: b.com"), "{out}");
    assert!(out.contains("  + saved: app.extra (int)"), "{out}");
    assert!(out.contains("  - saved: app.old_flag (bool)"), "{out}");
    assert!(out.contains("  + gone: app.old_flag"), "{out}");
    assert!(out.contains("  Weight: important"), "{out}");
    assert!(out.contains("  Note (en): Adds helper"), "{out}");
    assert!(out.contains("  ~ env: API_KEY (changed)"), "{out}");
    assert!(!out.contains("first-top-secret-999"), "{out}");
    assert!(!out.contains("second-top-secret-888"), "{out}");
    assert!(!out.contains("@@ "), "{out}");

    // `--diff --full` includes unified source hunks and still never prints secrets or writes files.
    let (ok, full) = p.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--diff",
        "--full",
    ]);
    assert!(ok, "{full}");
    assert_eq!(p.files(), before, "--diff --full must not modify files");
    assert!(full.contains("  --- app.drip"), "{full}");
    assert!(full.contains("  +++ app.drip"), "{full}");
    assert!(full.contains("  @@ "), "{full}");
    assert!(full.contains("  +saved extra = 0"), "{full}");
    assert!(full.contains("  +pub fn path(key: text) -> text"), "{full}");
    assert!(!full.contains("first-top-secret-999"), "{full}");
    assert!(!full.contains("second-top-secret-888"), "{full}");
}

#[test]
fn rollback_to_app_checks_saved_writes_back_to_app_and_diff_works() {
    let project = Project::new("rollback-to-app");
    project.write("app.drip", BEFORE);
    project.release();
    assert_eq!(project.starts(1), (1, "no, nobody 0, 0, 1".into()));

    project.write("app.drip", AFTER);
    project.write("release/gone", "app.size\n");
    let (good, text) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--yes",
        "--note",
        "Colours",
    ]);
    assert!(good, "{text}");
    assert_eq!(project.starts(1), (1, "old, Ann 1999, 1, 2".into()));
    assert_eq!(project.starts(1), (2, "old, 1999, no, 2, grey".into()));
    assert_eq!(project.starts(1), (2, "new, 2001, mine, 2, red".into()));

    // Scripts in the middle of a repair never block `--to-app`.
    project.write("app.drip", "fn main( {");
    let before = project.files();

    // `--to` and `--to-app` conflict; rollout flags are refused.
    assert!(!project.rollback(&["--to", "1.0", "--to-app", "--yes"]).0);
    assert!(!project.rollback(&["--to-app", "--share", "10", "--yes"]).0);

    // `--try` needs no key and writes nothing.
    let (good, tried) = project.rollback(&["--to-app", "--try"]);
    assert!(good && project.files() == before, "{tried}");
    assert!(
        tried.contains("brings back the release inside each app")
            && tried.contains("back to the app, no download")
            && tried.contains("This was only a try: nothing is signed or written"),
        "{tried}"
    );

    // Real `--to-app` with `--note`: writes `back to app`, copies `.lines`, keeps list < 1 KB.
    let (good, text) = project.rollback(&["--to-app", "--yes", "--note", "Back to app"]);
    assert!(good, "{text}");
    for says in [
        "Release 3, version 1.2, brings back the release inside each app\n",
        "Note (en): Back to app\n",
        "Over the air to build 1: back to the app, no download\n",
        "`app.courses` has `Course.colour` since release 2",
        "`app.me` begins with its first value where release 2 saved it",
        "`app.plan` came with release 2",
        "`app.size` could go since release 2",
        "`app.weekly` is `app.per_week` since release 2",
    ] {
        assert!(text.contains(says), "{says}\n{text}");
    }
    assert_eq!(
        project.read("release/sent/3.about"),
        b"version 1.2\nback to app\n"
    );
    let made_for = project.build(1).made_for;
    assert_eq!(
        project.read(&format!("release/sent/3-{made_for}.lines")),
        project.read(&format!("release/sent/1-{made_for}.lines"))
    );
    let list_bytes = project.read(&format!("release/sent/3-{made_for}.list"));
    let signed_bytes = project.read(&format!("release/server/{made_for}/0.list"));
    assert!(
        signed_bytes.len() < 1024,
        "signed list was {} bytes",
        signed_bytes.len()
    );
    let list = List::decode(&list_bytes).unwrap();
    assert!(list.to_app && list.files.is_empty() && list.gone.is_empty());
    assert!(!list.saved.contains_key("app.me"));

    // Running `--to-app` again when already back to app stops cleanly.
    let (good, again) = project.rollback(&["--to-app", "--yes"]);
    assert!(
        !good && again.contains("back to the app already"),
        "{again}"
    );

    // Phone downloads ONLY the signed list (0 files!), starts release 3 with inside code and `number == 3`.
    assert_eq!(project.starts(1), (2, "new, 2001, mine, 2, red".into()));
    assert_eq!(project.starts(1), (3, "old, nobody 0, 1, 2".into()));
    assert_eq!(project.starts(1), (3, "old, nobody 0, 1, 2".into()));

    // `--diff` right after `--to-app` shows `back to app` and compares against build 1's inside module size (not 0!).
    project.write("app.drip", &AFTER.replace("begins == 1", "begins < 2"));
    let (ok, diff_out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--diff"]);
    assert!(ok, "{diff_out}");
    assert!(
        diff_out.contains("Diff for build 1 (vs release 3, version 1.2, back to app):"),
        "{diff_out}"
    );
    assert!(diff_out.contains("  ~ app.drip (+"), "{diff_out}");
    assert!(!diff_out.contains("  Size: 0 -> "), "{diff_out}");
    let inside_size = project.build(1).files[0].size;
    assert!(
        diff_out.contains(&format!("  Size: {inside_size} -> ")),
        "{diff_out}"
    );

    // Next forward release goes out as release 4 and runs normally on the phone.
    let text = project.release();
    assert!(
        text.contains("Release 4") && text.contains("Over the air"),
        "{text}"
    );
    project.starts(1);
    assert_eq!(project.starts(1), (4, "new, 2001, mine, 5, red".into()));

    // Default `drip rollback` (`@-1` after release 4 is release 3, which was `back to app`) goes back to app as release 5.
    let (good, text) = project.rollback(&["--yes"]);
    assert!(good, "{text}");
    assert!(
        text.contains("Release 5, version 1.4, brings back the release inside each app"),
        "{text}"
    );
    assert_eq!(
        project.read("release/sent/5.about"),
        b"version 1.4\nback to app\n"
    );
}

#[test]
fn inside_after_rollback_to_app_writes_build_module_and_records_insides() {
    // Part 1: `rollback --to-app` followed by `release --inside` writes build 1's own release
    // (with its module, never `to_app = 1`) into `release/app`, and phones still take the `to_app` list.
    let project = Project::new("inside-after-to-app");
    let inside = || List::decode(&project.read("release/app/release.list")).unwrap();
    let built = || {
        let args = ["built", "app.drip", "AndroidManifest.xml"];
        project.drip(&[&args[..], &FINISHED[..]].concat())
    };
    project.release();
    puts_together(&project);
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/two\""));
    project.release();
    let (ok, out) = project.rollback(&["--to-app", "--yes"]);
    assert!(ok, "{out}");

    // Revert script to build 1's code so `plan()` has nothing new and `--inside` refreshes from `kept.sent`.
    project.write("app.drip", SCRIPT);
    let (ok, preview) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--inside",
        "--try",
    ]);
    assert!(
        ok && preview.contains("would get release 1 (Drip build 1, version 1.0)"),
        "{preview}"
    );
    // Remove only `release.list` so `refresh_inside` actually rebuilds `release/app` from release 1's module.
    std::fs::remove_file(project.0.join("release/app/release.list")).unwrap();
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--inside"]);
    assert!(
        ok && out.contains("now has release 1 (Drip build 1, version 1.0)"),
        "{out}"
    );
    let app_list = inside();
    assert!(!app_list.to_app);
    assert_eq!(app_list.number, 1);
    assert_eq!(app_list.files.len(), 1);
    let mod_bytes = project.read(&format!("release/app/files/{}", app_list.files[0].name));
    assert_eq!(
        drip_engine::release::sha256(&mod_bytes),
        app_list.files[0].name
    );
    assert!(!project.0.join("release/builds/1.inside").exists());
    assert_eq!(
        built(),
        (
            true,
            "Build 1 can do what its list says: 4 native files, 1 permissions and release 1\n"
                .into()
        )
    );
    // A phone with that `release/app` is offered the `to_app` release 3 as usual.
    let (mut releases, running) = project.phone("phone-after-inside", 1);
    assert_eq!(running, None);
    assert_eq!(project.look(&mut releases), Ok(Next::Ready));
    assert_eq!(releases.ready().map(|it| it.number), Some(3));

    // Part 2: `--inside` records release numbers in `release/builds/1.inside`; `back_to_app` stops
    // when leaving a recorded `--inside` release, names it otherwise, and `plan` respects it.
    let project = Project::new("inside-records");
    project.release();
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/two\""));
    project.release();
    let (ok, _) = project.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--inside",
        "--try",
    ]);
    assert!(ok);
    assert!(!project.0.join("release/builds/1.inside").exists());

    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--inside"]);
    assert!(ok && out.contains("now has release 2"), "{out}");
    assert_eq!(project.read("release/builds/1.inside"), b"2\n");

    // `--to-app` while leaving release 2 (which is in `builds/1.inside`) stops before signing.
    let before = project.files();
    let (ok, why) = project.rollback(&["--to-app", "--yes"]);
    assert!(!ok, "{why}");
    assert!(
        why.contains("Release 2") && why.contains("without `--to-app`"),
        "{why}"
    );
    assert_eq!(project.files(), before);

    // Release 3 (OTA): now `--to-app` succeeds (release 4) and names `--inside` release 2.
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/three\""));
    project.release();
    let (ok, out) = project.rollback(&["--to-app", "--yes"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("Build 1 goes back to release 1")
            && out.contains("Apps made with `--inside` go back to release 2"),
        "{out}"
    );

    // Reverting to release 1's code still produces release 5 because `--inside` phones are on release 2.
    project.write("app.drip", SCRIPT);
    let (ok, try_out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(
        ok && try_out.contains("Release 5, version 1.4") && try_out.contains("Over the air"),
        "{try_out}"
    );
}

#[test]
fn release_and_sync_write_prepacked_gz_and_repair_damaged_gz() {
    let p = Project::new("prepacked-sync");
    p.release();
    // Build 1 goes to `release/app/files/` WITHOUT `.gz` (APK is already zipped).
    let app_files: Vec<_> = std::fs::read_dir(p.0.join("release/app/files"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(app_files.len(), 1);
    assert!(!app_files[0].ends_with(".gz"));

    // Release 2 goes over the air: `release/server/files/` gets both plain and `.gz`.
    p.write("app.drip", &SCRIPT.replace("\"/\"", "\"/two\""));
    p.release();
    let short = p.build(1).short_name();
    let list2 = List::decode(&p.read(&format!("release/sent/2-{short}.list"))).unwrap();
    let hash2 = list2.files[0].name;
    let plain2 = p.read(&format!("release/server/files/{hash2}"));
    let gz2 = p.read(&format!("release/server/files/{hash2}.gz"));
    assert!(gz2.len() < plain2.len());
    assert_eq!(
        drip_server::pack::gunzip(&gz2, plain2.len()).unwrap(),
        plain2
    );

    // Send to a local `drip-server`, then damage `.gz` on the server and verify `drip sync` repairs it.
    let srv_home = p.0.join("srv");
    drip_server::new(&srv_home).unwrap();
    std::fs::write(srv_home.join("settings"), "listen 127.0.0.1:0\nhttps off\n").unwrap();
    let login = drip_server::Logins::new(&srv_home).add("owner").unwrap();
    let settings = drip_server::Settings::read(&srv_home).unwrap();
    let running = drip_server::start(
        drip_server::open(&settings).unwrap(),
        drip_server::Logins::new(&srv_home),
        settings,
    )
    .unwrap();
    p.write(
        "release/settings",
        &format!("server http://{}\n", running.address),
    );
    p.write(".keys/login", &format!("{login}\n"));
    let (ok, out) = p.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--send",
        "--yes",
    ]);
    assert!(ok, "{out}");

    let server_gz = srv_home.join(format!("store/files/{hash2}.gz"));
    assert!(server_gz.exists());
    // Damage `.gz` on the server -> `drip sync` detects and repairs it.
    std::fs::write(&server_gz, b"broken gz bytes").unwrap();
    let (ok, out) = p.drip(&["sync", "app.drip", "AndroidManifest.xml"]);
    assert!(ok, "{out}");
    assert!(out.contains("had lost 1 files"), "{out}");
    let repaired = std::fs::read(&server_gz).unwrap();
    assert_eq!(
        drip_server::pack::gunzip(&repaired, plain2.len()).unwrap(),
        plain2
    );

    // Delete local `release/server/files/*` and verify `drip sync` recreates both plain and `.gz` locally.
    std::fs::remove_dir_all(p.0.join("release/server/files")).unwrap();
    let (ok, out) = p.drip(&["sync", "app.drip", "AndroidManifest.xml"]);
    assert!(ok, "{out}");
    assert!(p.0.join(format!("release/server/files/{hash2}")).exists());
    assert!(
        p.0.join(format!("release/server/files/{hash2}.gz"))
            .exists()
    );
    running.stop();
}

/// Builds a minimal valid PNG header with the given dimensions and distinct bytes per `seed`.
fn tiny_png(width: u32, height: u32, seed: u8) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(33);
    bytes.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend_from_slice(&[0, 0, 0, seed]);
    bytes
}

#[test]
fn air_assets_ship_over_the_air_without_store_build_and_rollback_works() {
    let p = Project::new("air-assets");
    let app = r#"
screen Home() {
  column {
    image(picture("hero.png"))
  }
}
fn main() { open(Home()) }
test "dev reads picture from folder" {
  open(Home())
}
"#;
    p.write("app.drip", app);
    std::fs::create_dir_all(p.0.join("pictures")).unwrap();
    let hero1 = tiny_png(320, 180, 1);
    std::fs::write(p.0.join("pictures/hero.png"), &hero1).unwrap();
    p.write("release/air_assets", "pictures/hero.png\n");

    // Point (k): `drip test` and `drip check` work seamlessly from the local folder.
    let (ok, out) = p.drip(&["test", "app.drip"]);
    assert!(ok, "{out}");
    let (ok, out) = p.drip(&["check", "app.drip"]);
    assert!(ok, "{out}");

    // Build 1: `release/app/release.list` carries `air_assets`, `release/app/files` does NOT carry hero.png,
    // and `release/server/files/<hash>` is written plain with NO `.gz`.
    let out1 = p.release();
    assert!(
        out1.contains("Release 1, version 1.0") && out1.contains("The store needs build 1:"),
        "{out1}"
    );
    let hero1_hash = sha256(&hero1);
    let inside = List::decode(&p.read("release/app/release.list")).unwrap();
    assert_eq!(inside.air_assets.len(), 1);
    let entry1 = &inside.air_assets["pictures/hero.png"];
    assert_eq!(entry1.name, hero1_hash);
    assert_eq!(entry1.size, hero1.len() as u32);
    assert_eq!((entry1.width, entry1.height), (320, 180));
    assert!(!p.0.join(format!("release/app/files/{hero1_hash}")).exists());
    assert!(
        p.0.join(format!("release/server/files/{hero1_hash}"))
            .exists()
    );
    assert!(
        !p.0.join(format!("release/server/files/{hero1_hash}.gz"))
            .exists()
    );
    // `drip built` passes for a build with `air_assets` (with an empty APK assets folder — hero.png is NOT in APK!).
    puts_together(&p);
    let empty_assets = p.0.join("apk-assets");
    std::fs::create_dir_all(&empty_assets).unwrap();
    let mut built_args = vec!["built", "app.drip", "AndroidManifest.xml"];
    built_args.extend_from_slice(&FINISHED);
    built_args.push("apk-assets");
    let (ok, built_out) = p.drip(&built_args);
    assert!(ok, "{built_out}");

    // Point (a) `same_content`: releasing again with unchanged pictures says nothing changed.
    let (ok, same_out) = p.tried();
    assert!(ok && same_out.contains("Nothing has changed"), "{same_out}");

    // Change hero.png and add two paths sharing the exact same bytes (banner1 + banner2).
    let hero2 = tiny_png(640, 360, 2);
    let shared_banner = tiny_png(400, 120, 3);
    std::fs::write(p.0.join("pictures/hero.png"), &hero2).unwrap();
    std::fs::write(p.0.join("pictures/banner1.png"), &shared_banner).unwrap();
    std::fs::write(p.0.join("pictures/banner2.png"), &shared_banner).unwrap();
    p.write(
        "release/air_assets",
        "pictures/hero.png\npictures/banner1.png\npictures/banner2.png\n",
    );
    let app2 = r#"
screen Home() {
  column {
    image(picture("hero.png"))
    image(picture("banner1.png"))
    image(picture("banner2.png"))
  }
}
fn main() { open(Home()) }
"#;
    p.write("app.drip", app2);

    // Point (a) `--diff` shows changed and added pictures with sizes/dimensions.
    let (ok, diff_out) = p.drip(&["release", "app.drip", "AndroidManifest.xml", "--diff"]);
    assert!(ok, "{diff_out}");
    assert!(
        diff_out.contains("~ picture: pictures/hero.png"),
        "{diff_out}"
    );
    assert!(
        diff_out.contains("+ picture: pictures/banner1.png"),
        "{diff_out}"
    );
    assert!(
        diff_out.contains("+ picture: pictures/banner2.png"),
        "{diff_out}"
    );

    // Point (a) size shown before "Send it?": shows 3 pictures with deduplicated bytes (hero2 + shared_banner).
    let (ok, try_out) = p.tried();
    assert!(ok, "{try_out}");
    let dedup_bytes = hero2.len() + shared_banner.len();
    assert!(
        try_out.contains("Over the air to build 1:")
            && try_out.contains(&format!("plus 3 pictures on demand, {dedup_bytes} bytes")),
        "{try_out}"
    );

    // Release 2 goes Over the air without a store build!
    let out2 = p.release();
    assert!(out2.contains("Over the air to build 1:"), "{out2}");
    let short = p.build(1).short_name();
    let list2 = List::decode(&p.read(&format!("release/sent/2-{short}.list"))).unwrap();
    assert_eq!(list2.air_assets.len(), 3);
    assert_eq!(
        list2.air_assets["pictures/banner1.png"].name,
        list2.air_assets["pictures/banner2.png"].name
    );

    // Point (a) `drip rollback`: if release 1's picture is missing locally, stop BEFORE signing with clear message.
    let hero1_path = p.0.join(format!("release/server/files/{hero1_hash}"));
    let saved_hero1 = std::fs::read(&hero1_path).unwrap();
    std::fs::remove_file(&hero1_path).unwrap();
    let before = p.files();
    let (ok, err) = p.rollback(&["--yes"]);
    assert!(!ok, "{err}");
    assert!(
        err.contains("pictures/hero.png")
            && err.contains("isn't here:")
            && err.contains("release/server/files"),
        "{err}"
    );
    assert_eq!(p.files(), before);

    // Restore hero1 -> `drip rollback` succeeds as release 3 bringing back release 1's air_assets.
    std::fs::write(&hero1_path, &saved_hero1).unwrap();
    let (ok, back_out) = p.rollback(&["--yes"]);
    assert!(ok, "{back_out}");
    let list3 = List::decode(&p.read(&format!("release/sent/3-{short}.list"))).unwrap();
    assert_eq!(list3.air_assets, inside.air_assets);

    // Release 4 restores app2 + hero2; then `rollback --to-app` produces `to_app = true` with build 1's `air_assets`.
    let out4 = p.release();
    assert!(out4.contains("Release 4"), "{out4}");
    let (ok, to_app_out) = p.rollback(&["--to-app", "--yes"]);
    assert!(ok, "{to_app_out}");
    let list5 = List::decode(&p.read(&format!("release/sent/5-{short}.list"))).unwrap();
    assert!(list5.to_app && list5.files.is_empty() && list5.gone.is_empty());
    assert_eq!(list5.air_assets, inside.air_assets);

    // Point (b): `--inside` with release 4 (which has a DIFFERENT `pictures/hero.png`) creates a conflict
    // between build 1's `pictures/hero.png` and inside release 4's `pictures/hero.png`, so `rollback --to-app`
    // must stop BEFORE signing and say so!
    let (ok, inside_out) = p.drip(&[
        "release",
        "app.drip",
        "AndroidManifest.xml",
        "--inside",
        "--yes",
    ]);
    assert!(ok, "{inside_out}");
    // Publish release 7 (changed picture) so we aren't currently on the `--inside` release.
    let hero3 = tiny_png(640, 360, 4);
    std::fs::write(p.0.join("pictures/hero.png"), &hero3).unwrap();
    let out7 = p.release();
    assert!(out7.contains("Release 7"), "{out7}");
    let before_conflict = p.files();
    let (ok, conflict_err) = p.rollback(&["--to-app", "--yes"]);
    assert!(!ok, "{conflict_err}");
    assert!(
        conflict_err.contains("pictures/hero.png")
            && conflict_err.contains("different pictures")
            && conflict_err.contains("without `--to-app`"),
        "{conflict_err}"
    );
    assert_eq!(p.files(), before_conflict);
}

#[test]
fn air_assets_hostile_config_and_non_image_uses_are_refused() {
    let p = Project::new("air-hostile");
    std::fs::create_dir_all(p.0.join("pictures")).unwrap();
    std::fs::write(p.0.join("pictures/hero.png"), tiny_png(100, 100, 1)).unwrap();

    // Point (e): `still` drawing an air_assets picture is refused with file and line by `drip check` and `drip release`.
    p.write("release/air_assets", "pictures/hero.png\n");
    p.write(
        "app.drip",
        "view Card() { image(picture(\"hero.png\")) }\nscreen Home() {\n  text(\"hi\")\n}\nfn main() {\n  let shot = still(Card(), 100, 100) else { return }\n  open(Home())\n}\n",
    );
    let (ok, err) = p.drip(&["check", "app.drip"]);
    assert!(!ok, "{err}");
    assert!(
        err.contains("pictures/hero.png")
            && err.contains("release/air_assets")
            && err.contains("still")
            && err.contains("app.drip:"),
        "{err}"
    );
    let rel_err = p.refused();
    assert!(rel_err.contains("pictures/hero.png"), "{rel_err}");

    // Point (e): passing an air_assets picture to an effect/plugin is refused with file and line.
    p.write(
        "plugins/share.drip",
        "pub effect Share { send(pic: Image) }\n",
    );
    p.write(
        "app.drip",
        "use share\nneeds Share\nscreen Home() { text(\"hi\") }\nfn main() {\n  Share.send(picture(\"hero.png\"))\n  open(Home())\n}\n",
    );
    let (ok, err) = p.drip(&["check", "app.drip"]);
    assert!(!ok, "{err}");
    assert!(
        err.contains("pictures/hero.png")
            && err.contains("Share.send")
            && err.contains("app.drip:5"),
        "{err}"
    );

    // Valid screen using `image` for testing hostile `release/air_assets` files.
    p.write(
        "app.drip",
        "screen Home() { image(picture(\"hero.png\")) }\nfn main() { open(Home()) }\n",
    );

    // Non-picture paths (fonts/icons/sounds), traversal (`..`), and absolute paths are refused.
    for bad in [
        "fonts/a.ttf\n",
        "icons/a.svg\n",
        "sounds/a.wav\n",
        "pictures/../escape.png\n",
        "/etc/passwd\n",
    ] {
        p.write("release/air_assets", bad);
        let (ok, err) = p.drip(&["check", "app.drip"]);
        assert!(!ok, "expected failure for {bad:?}, got: {err}");
    }

    // More than 64 entries is refused.
    let mut entries = String::new();
    for i in 0..65 {
        let name = format!("pictures/p{i}.png");
        std::fs::write(p.0.join(&name), tiny_png(16, 16, i as u8)).unwrap();
        entries.push_str(&name);
        entries.push('\n');
    }
    p.write("release/air_assets", &entries);
    let err = p.refused();
    assert!(err.contains("at most 64"), "{err}");

    // Single picture over 4 MB is refused.
    p.write("release/air_assets", "pictures/huge.png\n");
    let mut huge = tiny_png(16, 16, 9);
    huge.resize((4 << 20) + 1, 0);
    std::fs::write(p.0.join("pictures/huge.png"), &huge).unwrap();
    let err = p.refused();
    assert!(err.contains("4 MB") || err.contains("at most"), "{err}");

    // Corrupt picture bytes are refused.
    p.write("release/air_assets", "pictures/bad.png\n");
    std::fs::write(p.0.join("pictures/bad.png"), b"not a real picture").unwrap();
    let err = p.refused();
    assert!(err.contains("pictures/bad.png"), "{err}");

    // Too many pixels (>16 MP) is refused.
    p.write("release/air_assets", "pictures/giant.png\n");
    std::fs::write(p.0.join("pictures/giant.png"), tiny_png(5000, 5000, 7)).unwrap();
    let err = p.refused();
    assert!(err.contains("pixels") || err.contains("too large"), "{err}");

    // `limit` exceeding total cap (>32 MB) is refused, and pictures exceeding `limit` are refused.
    p.write("release/air_assets", "limit 40 MB\npictures/hero.png\n");
    let err = p.refused();
    assert!(err.contains("32 MB"), "{err}");
    p.write("release/air_assets", "limit 10 B\npictures/hero.png\n");
    let err = p.refused();
    assert!(err.contains("limit"), "{err}");
}

#[test]
fn air_assets_old_build_with_apk_asset_still_gets_ota() {
    let p = Project::new("air-old-build");
    std::fs::create_dir_all(p.0.join("pictures")).unwrap();
    std::fs::write(p.0.join("pictures/hero.png"), tiny_png(120, 80, 1)).unwrap();
    p.write(
        "app.drip",
        "screen Home() {\n  column {\n    text(\"v1\")\n    image(picture(\"hero.png\"))\n  }\n}\nfn main() { open(Home()) }\n",
    );
    // Build 1 ships WITHOUT `release/air_assets` (so `pictures/hero.png` is in APK as `Kind::Asset`).
    p.release();

    // Simulate an older APK built before engine feature `air_assets` existed by stripping `Can::AirAssets`
    // from build 1's feature list (note: keeping `Kind::Asset("pictures/hero.png")`).
    let mut build1 = p.build(1);
    build1.features.retain(|feature, _| {
        !(feature.kind == drip_engine::release::Kind::Engine
            && feature.name == drip_code::can::Can::AirAssets.key())
    });
    build1.made_for = build1.short_name();
    std::fs::write(p.0.join("release/builds/1.list"), build1.encode().unwrap()).unwrap();

    // Point (m): moving `pictures/hero.png` into `release/air_assets` must NOT force old build 1 to wait
    // for a store release because build 1 already has `pictures/hero.png` in its APK!
    p.write("release/air_assets", "pictures/hero.png\n");
    p.write(
        "app.drip",
        "screen Home() {\n  column {\n    text(\"v2\")\n    image(picture(\"hero.png\"))\n  }\n}\nfn main() { open(Home()) }\n",
    );
    let out2 = p.release();
    assert!(
        out2.contains("Over the air to build 1:") && !out2.contains("Needs a new build"),
        "{out2}"
    );
    let short1 = build1.short_name();
    let list2 = List::decode(&p.read(&format!("release/sent/2-{short1}.list"))).unwrap();
    assert!(
        list2.air_assets.is_empty(),
        "old build without AirAssets uses its APK copy, not list.air_assets"
    );

    // Adding a brand-new air picture NOT in build 1's APK DOES require a store build for build 1.
    std::fs::write(p.0.join("pictures/new.png"), tiny_png(120, 80, 2)).unwrap();
    p.write(
        "release/air_assets",
        "pictures/hero.png\npictures/new.png\n",
    );
    p.write(
        "app.drip",
        "screen Home() {\n  column {\n    image(picture(\"hero.png\"))\n    image(picture(\"new.png\"))\n  }\n}\nfn main() { open(Home()) }\n",
    );
    let (ok, try3) = p.tried();
    assert!(ok, "{try3}");
    assert!(
        try3.contains("Only with an app from the store for build 1:")
            && try3.contains("pictures over the air"),
        "{try3}"
    );
}

/// Runs `drip_args` inside a Linux `script` PTY, waiting for each prompt ending in `:` before
/// feeding the next line from `answers`, and snapshots `ps -eo args` while it runs to prove no
/// passphrase ever appears in process arguments.
fn run_in_pty(
    dir: &std::path::Path,
    drip_args: &[&str],
    answers: &[&str],
) -> (bool, String, Vec<String>) {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let mut quoted = format!("'{}'", env!("CARGO_BIN_EXE_drip").replace('\'', "'\\''"));
    for arg in drip_args {
        quoted.push(' ');
        quoted.push('\'');
        quoted.push_str(&arg.replace('\'', "'\\''"));
        quoted.push('\'');
    }

    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    let ps_thread = std::thread::spawn(move || {
        let mut seen = Vec::new();
        while !flag.load(Ordering::Relaxed) {
            if let Ok(out) = Command::new("ps").args(["-eo", "args"]).output() {
                seen.push(String::from_utf8_lossy(&out.stdout).into_owned());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        seen
    });

    let mut child = Command::new("script")
        .args(["-qefc", &quoted, "/dev/null"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("script command must be available on Linux");

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });

    let mut out = String::new();
    let mut next_answer = 0;
    let mut buf = [0u8; 512];
    loop {
        match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                out.push_str(&String::from_utf8_lossy(&buf[..n]));
                while next_answer < answers.len() {
                    let prompts_seen = out.matches("Passphrase for ").count()
                        + out.matches("Confirm passphrase for ").count()
                        + out.matches("Type `yes`:").count();
                    if prompts_seen > next_answer {
                        let _ = writeln!(stdin, "{}", answers[next_answer]);
                        let _ = stdin.flush();
                        next_answer += 1;
                    } else {
                        break;
                    }
                }
            }
        }
    }
    drop(stdin);
    let status = child.wait().unwrap();
    done.store(true, Ordering::Relaxed);
    let err = err_thread.join().unwrap();
    let ps_snapshots = ps_thread.join().unwrap();
    let output = format!("{out}{err}");
    for answer in answers
        .iter()
        .filter(|answer| !matches!(**answer, "yes" | "no"))
    {
        assert!(
            !output.contains(answer),
            "a passphrase appeared on the terminal"
        );
        assert!(
            ps_snapshots.iter().all(|line| !line.contains(answer)),
            "a passphrase appeared in ps"
        );
    }
    (status.success(), output, ps_snapshots)
}

#[test]
fn encrypted_keys_tty_never_leak_passphrase_and_readonly_never_prompts() {
    use std::os::unix::fs::PermissionsExt;

    let project = Project::new("enc-tty");
    std::fs::remove_dir_all(project.0.join(".keys")).unwrap();

    // Without a terminal, `drip keys` stops immediately and tells how to proceed.
    let (ok, out) = project.drip(&["keys", "app.drip"]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("No terminal") && out.contains("--no-passphrase"),
        "{out}"
    );

    // Ctrl-C during a passphrase prompt restores terminal echo cleanly.
    {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        let cmd = format!(
            "trap ':' INT; '{}' keys app.drip; sleep 0.1; stty -a </dev/tty | tr ' ' '\\n' | grep -E '^-?echo$' | head -1",
            env!("CARGO_BIN_EXE_drip").replace('\'', "'\\''")
        );
        let mut child = Command::new("script")
            .args(["-qefc", &cmd, "/dev/null"])
            .current_dir(&project.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut seen = String::new();
        let mut sent = false;
        let mut buf = [0u8; 256];
        loop {
            match stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    seen.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if !sent && seen.contains("Passphrase for ") {
                        sent = true;
                        let _ = stdin.write_all(&[0x03]);
                        let _ = stdin.flush();
                    }
                }
            }
        }
        drop(stdin);
        let _ = child.wait();
        assert!(seen.contains("echo") && !seen.contains("-echo"), "{seen}");
        assert!(!project.0.join(".keys/release.pem").exists());
    }

    // Interactive `drip keys` in a PTY encrypts both keys, writes `.der`, and never echoes or
    // leaks passphrases in output or `ps`.
    let pass1 = "MY_UNIQUE_PASS_998877";
    let pass2 = "MY_SECOND_PASS_665544";
    let (ok, out, ps) = run_in_pty(
        &project.0,
        &["keys", "app.drip"],
        &[pass1, pass1, pass2, pass2],
    );
    assert!(ok, "{out}");
    assert!(!out.contains(pass1), "passphrase 1 leaked in output: {out}");
    assert!(!out.contains(pass2), "passphrase 2 leaked in output: {out}");
    for snap in &ps {
        assert!(!snap.contains(pass1), "passphrase leaked in ps");
        assert!(!snap.contains(pass2), "passphrase leaked in ps");
    }
    assert!(out.contains("protected with a passphrase"), "{out}");
    assert!(drip_release::is_encrypted(&project.0.join(".keys/release.pem")).unwrap());
    assert!(drip_release::is_encrypted(&project.0.join(".keys/second.pem")).unwrap());
    assert!(project.0.join(".keys/release.der").is_file());
    assert!(project.0.join(".keys/second.der").is_file());
    assert_eq!(
        std::fs::metadata(project.0.join(".keys"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(project.0.join(".keys/release.pem"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    // Read-only commands NEVER ask for a passphrase, even with no terminal.
    let (ok, out) = project.drip(&["check", "app.drip"]);
    assert!(ok, "{out}");
    let (ok, out) = project.drip(&["build", "app.drip", "out/app"]);
    assert!(ok, "{out}");
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(ok, "{out}");
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--diff"]);
    assert!(ok, "{out}");

    // First build (store only, no OTA signature) succeeds without prompting because `release.der` is there.
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--yes"]);
    assert!(ok, "{out}");

    // Release 2 goes over the air: without a terminal, stops immediately and never hangs.
    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/v2\""));
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--yes"]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("No terminal") && out.contains("DRIP_SIGN_CMD"),
        "{out}"
    );

    // Read-only `--try` and `--diff` still succeed without a terminal or passphrase.
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(ok, "{out}");
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--diff"]);
    assert!(ok, "{out}");

    // Question order: answering "no" to "Sign and write" stops BEFORE asking for the passphrase.
    let (ok, out, _) = run_in_pty(
        &project.0,
        &["release", "app.drip", "AndroidManifest.xml"],
        &["no"],
    );
    assert!(!ok, "{out}");
    assert!(out.contains("Sign and write"), "{out}");
    assert!(
        !out.contains("Passphrase for"),
        "asked for passphrase before confirmation: {out}"
    );

    // Answering "yes" then entering the passphrase signs release 2 without leaking the passphrase.
    let (ok, out, ps) = run_in_pty(
        &project.0,
        &["release", "app.drip", "AndroidManifest.xml"],
        &["yes", pass1],
    );
    assert!(ok, "{out}");
    assert!(!out.contains(pass1), "passphrase leaked in output: {out}");
    for snap in &ps {
        assert!(!snap.contains(pass1), "passphrase leaked in ps");
    }

    // `rollback --try` also needs no passphrase.
    let (ok, out) = project.drip(&["rollback", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(ok, "{out}");

    // `drip keys --protect` in a PTY changes the passphrase on both encrypted keys cleanly.
    let new1 = "NEW_FIRST_PASS_112233";
    let new2 = "NEW_SECOND_PASS_445566";
    let (ok, out, ps) = run_in_pty(
        &project.0,
        &["keys", "app.drip", "--protect"],
        &[pass1, new1, new1, pass2, new2, new2],
    );
    assert!(ok, "{out}");
    assert!(out.contains("Changed the passphrase"), "{out}");
    for secret in [pass1, pass2, new1, new2] {
        assert!(!out.contains(secret), "passphrase leaked");
        for snap in &ps {
            assert!(!snap.contains(secret), "passphrase leaked in ps");
        }
    }
}

#[test]
fn release_try_and_built_work_with_only_release_der() {
    let project = Project::new("only-der");
    project.release();
    puts_together(&project);
    // Move private keys away; only `.der` files remain.
    std::fs::remove_file(project.0.join(".keys/release.pem")).unwrap();
    std::fs::remove_file(project.0.join(".keys/second.pem")).unwrap();
    let args = ["built", "app.drip", "AndroidManifest.xml"];
    let (ok, out) = project.drip(&[&args[..], &FINISHED].concat());
    assert!(ok, "{out}");

    project.write("app.drip", &SCRIPT.replace("\"/\"", "\"/next\""));
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--try"]);
    assert!(ok, "{out}");
    assert!(out.contains("Over the air to build 1"), "{out}");
    let (ok, out) = project.drip(&["release", "app.drip", "AndroidManifest.xml", "--diff"]);
    assert!(ok, "{out}");
    assert!(out.contains("Diff for build 1"), "{out}");
}
