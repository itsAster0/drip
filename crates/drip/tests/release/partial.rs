//! `drip release --partial`: an older app build gets the files that it can run.

use crate::{CAMERA, Project};
use drip_engine::release::{Kind, List, Next};

const MAIN: &str = "use http\nuse list\nuse scan\nneeds Http(\"a.com\")\nsaved found = \"\"\n\
                    fn main() {\n  found = Http.get(list.path(\"a\")) else { return }\n  scan.go()\n}\n";
const LIST: &str = "pub fn path(key: text) -> text { \"/old/{key}\" }\n";
const SCAN: &str = "pub fn go() -> int { 1 }\n";
/// What only an app with a camera can do.
const NEW_SCAN: &str = "use camera\npub saved code = \"\"\npub fn go() -> int {\n  code = Camera.scan() else { return 2 }\n  return 3\n}\n";

impl Project {
    /// An app of three files that is in the store, and a change of two of them. The build in the store can run only `list.drip`.
    fn with_two_changes(name: &str) -> Self {
        let project = Project::new(name);
        project.write("app.drip", MAIN);
        project.write("list.drip", LIST);
        project.write("scan.drip", SCAN);
        project.release();
        project.with_camera();
        project.write("list.drip", &LIST.replace("old", "new"));
        project.write("scan.drip", NEW_SCAN);
        project
    }

    fn partial(&self, more: &[&str]) -> (bool, String) {
        let args = ["release", "app.drip", "AndroidManifest.xml", "--partial"];
        self.drip(&[&args[..], more].concat())
    }

    fn gives(&self) -> String {
        let (good, text) = self.partial(&["--yes"]);
        assert!(good, "{text}");
        text
    }

    /// What this release has for the builds that can do the same as build `build`.
    fn part(&self, number: u64, build: u32) -> List {
        let short_name = self.build(build).short_name();
        let path = format!("release/sent/{number}-{short_name}.list");
        List::decode(&self.read(&path)).unwrap()
    }

    /// The files of a release as they were compiled.
    fn sources(&self, list: &List) -> Vec<(String, String)> {
        let path = format!("release/sent/{}-{}.lines", list.number, list.made_for);
        let lines = drip_compiler::Lines::decode(&self.read(&path)).unwrap();
        let mut all = lines.files().to_vec();
        all.sort();
        all
    }

    fn source(&self, list: &List, path: &str) -> Option<String> {
        let mut all = self.sources(list).into_iter();
        all.find(|it| it.0 == path).map(|it| it.1)
    }
}

#[test]
fn an_older_build_gets_the_files_that_it_can_run() {
    let project = Project::with_two_changes("partial");
    // Without the word it stops, and says that there is one.
    let text = project.refused();
    assert!(
        text.contains("scan.drip:4:10: `Camera.scan` isn't in build 1 of the app"),
        "{text}"
    );
    assert!(
        text.ends_with("\n  Or: add `--partial`, and build 1 gets the files that it can run\n"),
        "{text}"
    );

    let before = project.files();
    let (good, tried) = project.partial(&["--try"]);
    assert!(good, "{tried}");
    assert!(project.files() == before, "it wrote something");
    let text = project.gives();
    for said in [&tried, &text] {
        assert!(
            said.contains(
                ", with these files as they were in release 1\n  \
                 scan.drip: `Camera.scan` isn't in build 1 of the app (scan.drip:4:10)\n"
            ),
            "{said}"
        );
        assert!(said.contains("The store needs build 2:\n"), "{said}");
        assert!(
            said.contains("No test ran with the files for build 1\n"),
            "{said}"
        );
    }

    let part = project.part(2, 1);
    let source = |path| project.source(&part, path).unwrap();
    assert_eq!(source("list.drip"), LIST.replace("old", "new"));
    assert_eq!(source("scan.drip"), SCAN);
    assert_eq!(project.source(&part, "plugins/camera/camera.drip"), None);
    assert_eq!(project.asks(&part), ["http.Http.get a.com"]);
    assert!(!part.saved.contains_key("scan.code"));
    let whole = project.build(2);
    assert_eq!(whole.number, 2);
    assert!(whole.saved.contains_key("scan.code"));

    // An ordinary phone takes it as any release.
    let (mut phone, _) = project.phone("phone", 1);
    assert_eq!(project.look(&mut phone), Ok(Next::Ready));
    drop(phone);
    let (mut phone, runs) = project.phone("phone", 1);
    phone.shown().unwrap();
    assert_eq!(runs.unwrap(), part);
    assert_eq!(project.look(&mut phone), Ok(Next::Nothing));

    // Nothing has changed since then, for either of the two.
    let text = project.gives();
    assert!(
        text.contains("Nothing new for build 2\n") && !text.contains("Over the air"),
        "{text}"
    );
    assert!(
        text.contains("Only with an app from the store for build 1:\n  `Camera.scan` isn't in build 1 of the app (scan.drip:4:10)\n  no part of the app fits either: "),
        "{text}"
    );

    // The next change goes to both, and the older file still comes from the first release.
    project.write("list.drip", &LIST.replace("old", "newer"));
    let text = project.gives();
    assert!(text.contains("Over the air to build 2: "), "{text}");
    let part = project.part(3, 1);
    let source = |path| project.source(&part, path).unwrap();
    assert_eq!(source("list.drip"), LIST.replace("old", "newer"));
    assert_eq!(source("scan.drip"), SCAN);
}

/// What uses a file that goes back can need what is new in it.
#[test]
fn files_that_need_a_new_one_go_back_with_it() {
    let project = Project::with_two_changes("partial_chain");
    // `app.drip` needs `mid.drip`, which is new and needs the new function of `scan.drip`.
    project.write(
        "scan.drip",
        &format!("{NEW_SCAN}pub fn twice() -> int {{ go() + go() }}\n"),
    );
    project.write(
        "mid.drip",
        "use scan\npub fn all() -> int { scan.twice() }\n",
    );
    project.write(
        "app.drip",
        &MAIN
            .replace("use scan\n", "use scan\nuse mid\n")
            .replace("scan.go()", "scan.go()\n  mid.all()"),
    );
    let text = project.gives();
    assert!(
        text.contains(", with these files as they were in release 1\n  app.drip: it uses `mid`: "),
        "{text}"
    );
    let part = project.part(2, 1);
    assert_eq!(project.source(&part, "app.drip").unwrap(), MAIN);
    assert_eq!(project.source(&part, "mid.drip"), None);
    assert_eq!(
        project.source(&part, "list.drip").unwrap(),
        LIST.replace("old", "new")
    );
}

/// An older file can need what a new one doesn't have any more, or what isn't there at all.
#[test]
fn an_older_file_takes_along_what_it_needs() {
    let project = Project::new("partial_needs");
    project.write("app.drip", MAIN);
    project.write("list.drip", LIST);
    project.write(
        "scan.drip",
        "use sums\nuse gone\npub fn go() -> int { sums.one() + gone.two() }\n",
    );
    project.write("sums.drip", "pub fn one() -> int { 1 }\n");
    project.write("gone.drip", "pub fn two() -> int { 2 }\n");
    project.release();
    project.with_camera();
    project.write("list.drip", &LIST.replace("old", "new"));
    project.write(
        "scan.drip",
        &NEW_SCAN
            .replace("use camera", "use camera\nuse sums")
            .replace("return 3", "return sums.other()"),
    );
    project.write("sums.drip", "pub fn other() -> int { 4 }\n");
    std::fs::remove_file(project.0.join("gone.drip")).unwrap();
    let text = project.gives();
    assert!(
        text.contains("  sums.drip: `scan` uses it and stays as it was: ")
            || text.contains("  sums.drip: "),
        "{text}"
    );
    let part = project.part(2, 1);
    let source = |path| project.source(&part, path).unwrap();
    assert_eq!(source("gone.drip"), "pub fn two() -> int { 2 }\n");
    assert_eq!(source("sums.drip"), "pub fn one() -> int { 1 }\n");
    assert_eq!(source("list.drip"), LIST.replace("old", "new"));
    let whole = project.build(2);
    assert_eq!(project.source(&whole, "gone.drip"), None);
}

/// When all that is new needs the store, that build gets nothing, and the others get theirs.
#[test]
fn a_build_that_can_run_nothing_new_waits_for_the_store() {
    let project = Project::with_two_changes("partial_nothing");
    project.write("list.drip", LIST);
    let text = project.gives();
    assert!(
        text.contains(
            "Only with an app from the store for build 1:\n  `Camera.scan` isn't in build 1"
        ),
        "{text}"
    );
    assert!(text.contains("The store needs build 2:\n"), "{text}");
    let (mut phone, _) = project.phone("phone", 1);
    assert_eq!(project.look(&mut phone), Ok(Next::Nothing));

    // Without the older files there is no mix.
    let project = Project::with_two_changes("partial_no_lines");
    let short_name = project.build(1).short_name();
    let lines = format!("release/sent/1-{short_name}.lines");
    std::fs::remove_file(project.0.join(&lines)).unwrap();
    let text = project.gives();
    assert!(
        text.contains(&format!(
            "  no part of the app fits either: {lines} has the older files: "
        )),
        "{text}"
    );
}

/// A call that got another input is a change of the plugin, and the older build has the older plugin.
#[test]
fn an_older_plugin_goes_with_the_files_that_use_it() {
    let project = Project::new("partial_plugin");
    project.with_camera();
    project.write("app.drip", MAIN);
    project.write("list.drip", LIST);
    project.write("scan.drip", NEW_SCAN);
    project.release();
    let camera = CAMERA.replace("scan()", "scan(kind: text)");
    project.write("plugins/camera/camera.drip", &camera);
    project.write("scan.drip", &NEW_SCAN.replace("scan()", "scan(\"qr\")"));
    project.write("list.drip", &LIST.replace("old", "new"));
    let text = project.gives();
    assert!(text.contains("  plugins/camera/camera.drip: "), "{text}");
    let part = project.part(2, 1);
    let source = |path| project.source(&part, path).unwrap();
    assert_eq!(source("scan.drip"), NEW_SCAN);
    assert_eq!(source("plugins/camera/camera.drip"), CAMERA);
    assert_eq!(source("list.drip"), LIST.replace("old", "new"));
    assert!(part.permissions.contains("android.permission.CAMERA"));
    let effect = |list: &List| {
        let mut all = list.features.iter();
        let it = all.find(|it| it.0.kind == Kind::Effect && it.0.name == "camera.Camera.scan");
        it.unwrap().1.inputs.len()
    };
    assert_eq!((effect(&part), effect(&project.build(2))), (0, 1));
}

/// Phones with the older file still have the value under its older name, however new their release is.
#[test]
fn a_name_that_an_older_file_still_saves_has_not_moved() {
    let project = Project::new("partial_saved");
    let scan = "pub saved last = 0\npub fn go() -> int { last += 1  return last }\n";
    project.write("app.drip", MAIN);
    project.write("list.drip", LIST);
    project.write("scan.drip", scan);
    project.release();
    project.with_camera();
    project.write("list.drip", &LIST.replace("old", "new"));
    let new = NEW_SCAN
        .replace("pub fn", "pub saved newest = 0 was last\npub fn")
        .replace("return 3", "newest += 1\n  return newest");
    project.write("scan.drip", &new);
    let text = project.gives();
    assert!(
        text.contains("saved `scan.newest` was `scan.last` before release 3."),
        "{text}"
    );
    let part = project.part(2, 1);
    assert!(
        part.saved.contains_key("scan.last") && part.gone.is_empty(),
        "{:?}",
        part.gone
    );
    assert!(project.build(2).gone.contains("scan.last"));

    // Two more, with one more name. The build with the old one is in no way of it.
    project.write("list.drip", &LIST.replace("old", "newer"));
    let text = project.gives();
    assert!(text.contains("was `scan.last` before release 4."), "{text}");
    let newer = new
        .replace("newest", "latest")
        .replace("was last", "was newest, last");
    project.write("scan.drip", &newer);
    project.write("list.drip", &LIST.replace("old", "newest"));
    let text = project.gives();
    assert!(text.contains("Over the air to build 1: "), "{text}");
    let part = project.part(4, 1);
    assert!(part.saved.contains_key("scan.last") && part.gone.is_empty());

    // Its phones have the value nowhere else, so the old name can't go in silence. Once nobody has them any more, it can.
    project.write("scan.drip", &newer.replace(", last", ""));
    std::fs::remove_file(project.0.join("release/builds/1.list")).unwrap();
    let why = project.refused();
    assert!(
        why.contains(
            "saved `scan.last` is gone, so people lose what they have in it. In release 4"
        ),
        "{why}"
    );
    project.write("release/gone", "scan.last\n");
    project.release();
}

/// The tests of the app run on the mix, because nobody else has run it.
#[test]
fn the_tests_of_the_app_run_with_the_older_files() {
    let project = Project::with_two_changes("partial_tests");
    project.write(
        "list_test.drip",
        "use list\ntest \"a path has its key\" { check(list.path(\"a\") == \"/new/a\") }\n",
    );
    project.write(
        "scan_test.drip",
        "use scan\ntest \"nothing was found yet\" { check(scan.code == \"\") }\n",
    );
    let text = project.gives();
    assert!(
        text.contains(
            "The tests with the files for build 1: 1 passed, 0 failed\n  \
             not tried, because it needs the new files: scan_test.drip\n"
        ),
        "{text}"
    );

    // One that fails with the older files stops it when nobody can look.
    let project = Project::with_two_changes("partial_test_fails");
    project.write(
        "scan_test.drip",
        "use scan\ntest \"it counts to three\" {\n  answer(Camera.scan, \"x\")\n  check(scan.go() == 3)\n}\n",
    );
    project.write(
        "both_test.drip",
        "use scan\ntest \"it goes\" { check(scan.go() != 1) }\n",
    );
    let before = project.files();
    let (good, text) = project.partial(&["--yes"]);
    assert!(!good && project.files() == before, "{text}");
    assert!(
        text.contains("  failed: it goes in both_test.drip\n"),
        "{text}"
    );
    assert!(
        text.contains("Nothing is signed or written, because a test failed with the older files\n"),
        "{text}"
    );
    let (good, text) = project.partial(&["--try"]);
    assert!(good, "{text}");
}

/// Two builds with other gaps get other files, in one release.
#[test]
fn each_build_gets_its_own_files() {
    let project = Project::with_two_changes("partial_two");
    project.gives();
    project.write(
        "plugins/camera/camera.drip",
        &CAMERA.replace("scan() -> text!", "scan() -> text!  light(on: bool)"),
    );
    project.write(
        "scan.drip",
        &NEW_SCAN.replace("return 3", "Camera.light(true)\n  return 3"),
    );
    project.write("list.drip", &LIST.replace("old", "newer"));
    let text = project.gives();
    assert!(text.contains("The store needs build 3:\n"), "{text}");
    let sources = |build| {
        let part = project.part(3, build);
        ["list.drip", "scan.drip"].map(|it| project.source(&part, it).unwrap())
    };
    let list = LIST.replace("old", "newer");
    assert_eq!(sources(1), [list.clone(), SCAN.into()]);
    assert_eq!(sources(2), [list, NEW_SCAN.into()]);
}

/// A file of the app that the older build doesn't have, and a class of Android that it doesn't allow.
#[test]
fn a_picture_and_a_class_of_android_keep_only_their_own_file_back() {
    let project = Project::new("partial_picture");
    let os = "pub effect Os(part: text) { tell(step: text) }\npub settings {\n  /// What the app may use.\n  allow: text = \"\" from 0 to 100\n}\nanswer Os\n";
    project.write("plugins/os/os.drip", os);
    project.write(
        "plugins/os/native/OsAnswer.kt",
        "package plugin.os\nclass OsAnswer(private val app: App) : Os\n",
    );
    project.write("plugins/os/plugin.drip", "android {\n  names: allow\n}\n");
    let pages = ["logo", "opens", "words"].map(|it| (format!("{it}.drip"), it));
    let page = |body: &str| format!("pub view Part() {{ {body} }}\n");
    let main = "use os\nuse logo\nuse opens\nuse words\n\
                settings os { allow: \"ALLOWED\" }\n\
                screen Home() { logo.Part()  opens.Part()  words.Part() }\nfn main() { open(Home()) }\n";
    project.write("app.drip", &main.replace("ALLOWED", "android.view"));
    for (path, _) in &pages {
        project.write(path, &page("text(\"old\")"));
    }
    project.release();
    project.write("app.drip", &main.replace("ALLOWED", "android.content"));
    project.write("pictures/logo.png", "a picture");
    project.write(
        "logo.drip",
        &page("image(picture(\"logo.png\"), \"The logo\")"),
    );
    project.write(
        "opens.drip",
        &format!(
            "use os\nneeds Os(\"android.content\")\n{}",
            page("button(\"Go\") { Os.tell(\"android.content.Intent.new()\") }")
        ),
    );
    project.write("words.drip", &page("text(\"new\")"));
    // Such a build only has to wait, so nothing stops without the word.
    let (good, text) = project.tried();
    assert!(good, "{text}");
    assert!(
        text.contains("`--partial` would give older builds the files that they can run\n"),
        "{text}"
    );
    let text = project.gives();
    let part = project.part(2, 1);
    let is_new = |path: &str| !project.source(&part, path).unwrap().contains("\"old\"");
    assert_eq!(
        pages.map(|it| is_new(&it.0)),
        [false, false, true],
        "{text}"
    );
}

/// Two people can stand in different folders when they release.
#[test]
fn the_older_files_are_found_from_any_folder() {
    let project = Project::with_two_changes("partial_folder");
    let above = project.0.parent().unwrap();
    let name = project.0.file_name().unwrap().to_str().unwrap();
    let app = format!("{name}/app.drip");
    let manifest = format!("{name}/AndroidManifest.xml");
    for (folder, app, manifest) in [
        (above, app, manifest.clone()),
        (above, format!("./{name}/app.drip"), manifest),
        (
            &project.0,
            "./app.drip".into(),
            "AndroidManifest.xml".into(),
        ),
        (
            &project.0,
            project.0.join("app.drip").display().to_string(),
            "AndroidManifest.xml".into(),
        ),
    ] {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_drip"));
        let command = command.env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"));
        let args = ["release", &app, &manifest, "--partial", "--try"];
        let out = command.args(args).current_dir(folder).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            text.contains(
                ", with these files as they were in release 1\n  scan.drip: `Camera.scan` isn't"
            ),
            "{app}: {text}{}",
            String::from_utf8(out.stderr).unwrap()
        );
    }
}
