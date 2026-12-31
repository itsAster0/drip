//! What an app is built for: `targets` in `app.drip`, `--target`, and plugins that run only on some targets.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Project(PathBuf);

const HOME: &str = "screen Home() { text(\"Hello\") }\n\nfn main() { open(Home()) }\n";

const SCANS: &str = "use camera

screen Scanner() needs Camera.scan { text(\"Scan\") }

screen Typed() { text(\"Type the code\") }

fn main() {
  if has Camera.scan { open(Scanner()) } else { open(Typed()) }
}
";

impl Project {
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("targets-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Project(folder)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn drip(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_drip"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text)
    }

    fn good(&self, args: &[&str]) -> String {
        let (good, said) = self.drip(args);
        assert!(good, "{args:?}: {said}");
        said
    }

    fn wrong(&self, args: &[&str]) -> String {
        let (good, said) = self.drip(args);
        assert!(!good, "{args:?}: {said}");
        said
    }

    fn bytes(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.0.join(path)).unwrap()
    }

    /// A plugin for the camera, with this line in its `plugin.drip`.
    fn camera(&self, targets: &str) {
        self.write(
            "plugins/camera/camera.drip",
            "pub effect Camera { scan() -> text! }\nanswer Camera\n",
        );
        self.write(
            "plugins/camera/plugin.drip",
            &format!("android {{\n  permission: \"android.permission.CAMERA\" for Camera.scan\n{targets}}}\n"),
        );
        self.write(
            "plugins/camera/native/CameraAnswer.kt",
            "class CameraAnswer",
        );
        self.write("AndroidManifest.xml", MANIFEST);
    }

    /// Files as a build makes them, which say from which native code they are.
    fn libraries(&self) {
        self.good(&["native", "app.drip", "out/native", "AndroidManifest.xml"]);
        let made = String::from_utf8(self.bytes("out/native/made")).unwrap();
        let mark = made.lines().next().unwrap();
        for file in ["arm64-v8a/libdrip.so", "x86_64/libdrip.so", "classes.dex"] {
            self.write(&format!("out/{file}"), mark);
        }
    }
}

const MANIFEST: &str = r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="in.example">
  <uses-sdk android:minSdkVersion="26" />
  <uses-permission android:name="android.permission.CAMERA" />
</manifest>
"#;

const RELEASE: [&str; 4] = ["release", "app.drip", "AndroidManifest.xml", "--yes"];
const BUILT: [&str; 4] = [
    "built",
    "app.drip",
    "AndroidManifest.xml",
    "out/classes.dex",
];

#[test]
fn an_app_lists_its_targets() {
    let project = Project::new("lists");
    project.write("app.drip", HOME);
    let said = project.good(&["build", "app.drip", "out/both"]);
    assert!(said.ends_with(" bytes\n"), "{said}");

    let listed = format!("targets android-arm64, android-x86\n\n{HOME}");
    project.write("app.drip", &listed);
    project.good(&["check", "app.drip"]);
    project.good(&["fmt", "app.drip", "--check"]);
    let said = project.good(&["build", "app.drip", "out/listed"]);
    assert!(said.ends_with(" (android-arm64, android-x86)\n"), "{said}");
    project.write(
        "app.drip",
        &format!("targets android - arm64 ,android-x86\n{HOME}"),
    );
    project.good(&["fmt", "app.drip"]);
    assert_eq!(
        String::from_utf8(project.bytes("app.drip")).unwrap(),
        listed.replacen("\n\n", "\n", 1)
    );

    // A module doesn't know the processor, so all of them are the same.
    for target in ["android-arm64", "android-x86", "android-arm32"] {
        project.good(&["build", "app.drip", "out/one", "--target", target]);
        assert_eq!(project.bytes("out/one"), project.bytes("out/both"));
        project.good(&[
            "build",
            &format!("--target={target}"),
            "app.drip",
            "out/one",
        ]);
        assert_eq!(project.bytes("out/one"), project.bytes("out/listed"));
    }

    // Elsewhere it's a name.
    project.write(
        "names.drip",
        "fn main() {\n  let targets = [1]\n  log(\"{targets.len}\")\n}\n",
    );
    project.good(&["check", "names.drip"]);
}

#[test]
fn a_target_that_cannot_be_built_is_said() {
    let project = Project::new("wrong");
    project.write("app.drip", HOME);
    let build = |target| project.wrong(&["build", "app.drip", "out/app", "--target", target]);
    assert_eq!(build("ios"), "The target `ios` can't be built yet\n");
    let unknown = "Unknown target `wasm`\n  Fix: use one of: android-arm64, android-arm32, android-x86, ios\n";
    assert_eq!(build("wasm"), unknown);
    assert!(
        project
            .wrong(&["build", "app.drip", "out/app", "--target"])
            .contains("--target <target>'")
    );

    // The names are known, so the check of the app is good, and one target of it can be built.
    project.write("app.drip", &format!("targets android-arm64, ios\n{HOME}"));
    project.good(&["check", "app.drip"]);
    let said = project.wrong(&["build", "app.drip", "out/app"]);
    assert_eq!(said, "The target `ios` can't be built yet\n");
    project.good(&["build", "app.drip", "out/app", "--target", "android-arm64"]);

    for (lines, why) in [
        ("targets wasm", "Unknown target `wasm`"),
        (
            "targets android-x86, android-x86",
            "`android-x86` is listed twice",
        ),
        (
            "targets ios\ntargets android-x86",
            "There are two `targets` lines",
        ),
    ] {
        project.write("app.drip", &format!("{lines}\n{HOME}"));
        let said = project.wrong(&["check", "app.drip"]);
        assert!(said.contains("E096") && said.contains(why), "{said}");
    }

    // `app.drip` counts for each file of the app, and the two of them list one twice here.
    project.write("app.drip", "targets android-x86\n");
    project.write("main.drip", &format!("targets android-x86\n{HOME}"));
    let said = project.wrong(&["build", "main.drip", "out/app"]);
    assert_eq!(said, "The target `android-x86` is listed twice\n");
}

#[test]
fn needs_and_has_are_checked_for_each_target() {
    let project = Project::new("each");
    project.camera("  targets: android-arm64\n");
    let always = SCANS.replace(
        "if has Camera.scan { open(Scanner()) } else { open(Typed()) }",
        "open(Scanner())",
    );
    project.write("app.drip", &always);
    let said = project.wrong(&["build", "app.drip", "out/app"]);
    assert!(
        said.contains("app.drip:3") && said.contains("`Camera.scan` isn't there on `android-x86`"),
        "{said}"
    );
    assert!(
        said.contains("Fix: write `if has Camera.scan { .. } else { .. }` around it"),
        "{said}"
    );
    project.good(&["build", "app.drip", "out/app", "--target", "android-arm64"]);
    project.write("app.drip", &format!("targets android-arm64\n{always}"));
    project.good(&["build", "app.drip", "out/app"]);

    // With another way for it, each target gets a module of its own.
    project.write("app.drip", SCANS);
    project.good(&["build", "app.drip", "out/two"]);
    let [arm, x86] = ["arm64", "x86"].map(|it| project.bytes(&format!("out/two-android-{it}")));
    assert_ne!(arm, x86);
    project.good(&["build", "app.drip", "out/x86", "--target", "android-x86"]);
    assert_eq!(project.bytes("out/x86"), x86);
}

#[test]
fn a_release_needs_every_plugin_on_every_target() {
    let project = Project::new("release");
    project.camera("  targets: android-arm64\n");
    project.write("app.drip", SCANS);
    project.good(&["keys", "app.drip", "--no-passphrase"]);
    let why = "The plugin `camera` doesn't run on `android-x86`, and a release is for all targets of the app\n  \
               Fix: write `targets` in app.drip without `android-x86`, or take the plugin out\n";
    assert_eq!(project.wrong(&RELEASE), why);
    assert!(!project.0.join("release").exists());
    project.write("app.drip", &format!("targets android-arm64\n{SCANS}"));
    project.good(&RELEASE);

    // The library for the other one would run without its camera.
    project.libraries();
    let [arm, x86] = ["out/arm64-v8a/libdrip.so", "out/x86_64/libdrip.so"];
    project.good(&[&BUILT[..], &[arm]].concat());
    let said = project.wrong(&[&BUILT[..], &[arm, x86]].concat());
    let why = "it's for `android-x86`, and the plugin `camera` of build 1 doesn't run there";
    assert!(said.contains(why), "{said}");
}

#[test]
fn one_release_is_for_all_targets() {
    let project = Project::new("one");
    project.camera("");
    project.write("app.drip", SCANS);
    project.good(&["keys", "app.drip", "--no-passphrase"]);
    project.good(&RELEASE);
    project.libraries();
    project.good(
        &[
            &BUILT[..],
            &["out/arm64-v8a/libdrip.so", "out/x86_64/libdrip.so"],
        ]
        .concat(),
    );

    project.write(
        "app.drip",
        &SCANS.replace("text(\"Scan\")", "text(\"Scan it\")"),
    );
    project.good(&RELEASE);
    let server = std::fs::read_dir(project.0.join("release/server")).unwrap();
    let folders = server.map(|it| it.unwrap().path()).filter(|it| it.is_dir());
    let builds: Vec<_> = folders
        .filter(|it| !it.ends_with("files") && !it.ends_with("patches"))
        .collect();
    assert_eq!(builds.len(), 1, "{builds:?}");
}

#[test]
fn build_with_export_makes_pure_module_without_main_or_screen() {
    let project = Project::new("exports");
    project.write(
        "marks.drip",
        "pub type Mark { name: text, score: int }\n\
         pub fn read_marks(raw: text) -> [Mark]! {\n\
           var out: [Mark] = []\n\
           for line in raw.split(\"\\n\") {\n\
             let p = line.split(\",\")\n\
             if p.len != 2 { fail(\"bad line\") }\n\
             let s = p[1].int() else { fail(\"bad score\") }\n\
             out.push(Mark { name: p[0], score: s })\n\
           }\n\
           return out\n\
         }\n\
         pub fn impure() -> time { Clock.now() }\n",
    );
    // Standalone file without `fn main()` builds cleanly with `--export`.
    project.good(&["build", "marks.drip", "out/marks", "--export", "read_marks"]);
    let bytes = project.bytes("out/marks");
    let module = drip_code::decode(&bytes).unwrap();
    let checked = drip_code::check(module).unwrap();
    assert_eq!(checked.exports.len(), 1);
    assert_eq!(checked.exports[0].name, "marks.read_marks");

    // Impure function is refused.
    let said = project.wrong(&["build", "marks.drip", "out/bad", "--export", "impure"]);
    assert!(
        said.contains("Clock") || said.contains("pure") || said.contains("effect"),
        "{said}"
    );

    // Combining `--export` and `--target` is refused.
    let said = project.wrong(&[
        "build",
        "marks.drip",
        "out/bad",
        "--export",
        "read_marks",
        "--target",
        "android-arm64",
    ]);
    assert!(said.contains("--target"), "{said}");

    // Multi-file app: export by dotted path `marks.read_marks`, while normal app build has no exports.
    project.write("main.drip", &format!("use marks\n{HOME}"));
    project.good(&[
        "build",
        "main.drip",
        "out/parsers",
        "--export",
        "marks.read_marks",
    ]);
    let parsed = drip_code::decode(&project.bytes("out/parsers")).unwrap();
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(parsed.exports[0].name, "marks.read_marks");

    project.good(&["build", "main.drip", "out/app"]);
    let app_mod = drip_code::decode(&project.bytes("out/app")).unwrap();
    assert!(app_mod.exports.is_empty());
}
