//! `drip native`: what it writes, and what it says when a plugin has no code. The test at the end builds the phone's library with
//! the plugin `all_rust` and runs an app on it that asks for a value of each type.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

/// The files of an app in a folder of their own.
struct App(PathBuf);

impl App {
    fn new(test: &str, files: &[(&str, &str)]) -> App {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("native")
            .join(test);
        let _ = fs::remove_dir_all(&folder);
        let app = App(folder);
        files.iter().for_each(|(name, text)| app.write(name, text));
        app
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    /// `drip native`, and what it said.
    fn native(&self) -> (bool, String) {
        let out = drip(&self.0, &["native", "main.drip", "out"]);
        let said = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(said).unwrap())
    }

    fn mistakes(&self) -> String {
        let (good, said) = self.native();
        assert!(!good, "{said}");
        said
    }

    fn good(&self) -> String {
        let (good, said) = self.native();
        assert!(good, "{said}");
        said
    }
}

fn drip(folder: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    command.current_dir(folder).args(args).output().unwrap()
}

const APP: &str = "answer Bell with door\n";
const MAIN: &str = "use bell\n\nscreen Home() { button(\"Ring\") { Bell.ring(2) } }\n\nfn main() { open(Home()) }\n";
const BELL: &str = "pub effect Bell { ring(times: int) }\n";
const DOOR: &str = "use bell\nanswer Bell\n";

/// A plugin that lets scripts fill in classes of Android, as `os` does, and an app that fills in one of this type.
fn filling(test: &str, class: &str) -> App {
    let main = format!(
        "use os\nneeds Os(\"android.webkit\")\n\nfn page() -> os.Listener {{ os.Listener {{ type: {class} }} }}\n\n\
         screen Home() {{ button(\"Go\") {{ Os.tell(page()) }} }}\n\nfn main() {{ open(Home()) }}\n"
    );
    App::new(
        test,
        &[
            ("main.drip", &main),
            (
                "plugins/os/os.drip",
                "pub enum Value { Nothing, Yes(bool), Whole(int), Words(text), App }\npub type Listener { type: text, with: [Value] = [], also: [text] = [] }\npub effect Os(part: text) { tell(it: Listener) }\npub settings {\n  /// More\n  allow: text = \"\" from 0 to 100\n}\nanswer Os\n",
            ),
            (
                "plugins/os/plugin.drip",
                "android {\n  names: allow\n  always: java.util, java.lang.Runnable, android.view, android.telephony\n  extends: android.webkit.WebViewClient\n}\n",
            ),
            (
                "plugins/os/native/OsAnswer.kt",
                "package plugin.os\nclass OsAnswer(private val app: App) : Os\n",
            ),
        ],
    )
}

#[test]
fn an_app_gets_a_class_for_what_it_fills_in() {
    // The plugin has this one, and an interface needs none. So nobody needs the SDK.
    for class in ["\"android.webkit.WebViewClient\"", "\"java.lang.Runnable\""] {
        let app = filling("fills", class);
        app.good();
        let more = app.read("out/kotlin/More.kt");
        assert!(
            more.contains("when (name) {\n        else -> null\n"),
            "{more}"
        );
    }
    // For this one the build has to read what Android has.
    let app = filling("fills", "\"java.util.TimerTask\"");
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    command.current_dir(&app.0).env_remove("ANDROID_HOME");
    let out = command
        .args(["native", "main.drip", "out"])
        .output()
        .unwrap();
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success());
    assert!(
        said.contains(
            "The scripts fill in java.util.TimerTask, and the APK needs a class for that"
        ) && said.contains("Fix: install the Android SDK"),
        "{said}"
    );
    // What is only known on the phone is too late for the APK.
    let app = filling("fills", "\"java.util.{1}\"");
    let said = app.mistakes();
    assert!(
        said.contains(
            "main.drip:4:48: Nobody can see which class of Android this is before the app runs"
        ),
        "{said}"
    );
}

#[test]
fn what_a_script_fills_in_fits_a_constructor() {
    const MOVES: &str = "\"android.view.WindowInsetsAnimation$Callback(int)\"";
    let said = |class: &str| filling("fits", class).mistakes();
    for (class, why) in [
        (
            "\"android.view.WindowInsetsAnimation$Callback\"".to_string(),
            "main.drip:4:48: `android.view.WindowInsetsAnimation$Callback` can't be made without inputs",
        ),
        (
            "\"android.view.WindowInsetsAnimation$Callback(long)\", with: [.Whole(1)]".into(),
            "has no constructor `(long)`",
        ),
        (MOVES.into(), "takes 1 input, and gets nothing"),
        (
            format!("{MOVES}, with: [.Whole(1), .Whole(2)]"),
            "takes 1 input, and gets 2 inputs",
        ),
        (
            format!("{MOVES}, with: [.Words(\"1\")]"),
            "is a `int`, and `.Words` is none",
        ),
        (
            "\"java.util.TimerTask\", with: [.Whole(1)]".into(),
            "`java.util.TimerTask` takes nothing, and gets 1 input",
        ),
        (
            "\"java.lang.Runnable()\"".into(),
            "isn't a class that an app can make",
        ),
        (
            "\"java.lang.Runnable\", with: [.Whole(1)]".into(),
            "`java.lang.Runnable` has no constructor that takes anything",
        ),
        (
            "\"java.util.TimerTask\", also: [\"android.webkit.WebViewClient\"]".into(),
            "`android.webkit.WebViewClient` is a class, and one that extends `java.util.TimerTask` can't extend another",
        ),
        (
            "\"java.util.TimerTask\", also: [\"java.lang.{1}\"]".into(),
            "Nobody can see which class of Android this is before the app runs",
        ),
    ] {
        let said = said(&class);
        assert!(said.contains(why), "no\n{why}\nin\n{said}");
    }
    // Two interfaces need no class.
    let app = filling(
        "fits",
        "\"java.lang.Runnable\", also: [\"java.util.Comparator\"]",
    );
    app.good();
    assert!(
        app.read("out/kotlin/More.kt")
            .contains("when (name) {\n        else -> null\n")
    );
}

#[test]
fn a_plugin_needs_code_for_what_it_says() {
    let app = App::new(
        "missing",
        &[
            ("app.drip", APP),
            ("main.drip", MAIN),
            ("plugins/bell.drip", BELL),
            ("plugins/door.drip", DOOR),
        ],
    );
    assert!(
        app.mistakes()
            .contains("there is no `plugins/door/native` with its code")
    );
    // The interface is there for whoever writes the code now.
    assert!(app.read("out/kotlin/bell.kt").contains("interface Bell"));

    fs::remove_file(app.0.join("plugins/door.drip")).unwrap();
    app.write("plugins/door/door.drip", DOOR);
    app.write(
        "plugins/door/native/Other.kt",
        "package plugin.door\n// class BellAnswer(app: App)\nclass BellAnswers\n",
    );
    let said = app.mistakes();
    assert!(
        said.contains("The plugin `door` says `answer Bell`, but there is no code for it"),
        "{said}"
    );
    assert!(
        said.contains(
            "`class BellAnswer(private val app: App) : plugin.bell.Bell` in BellAnswer.kt"
        ),
        "{said}"
    );

    app.write(
        "plugins/door/native/BellAnswer.kt",
        "package plugin.door\nclass BellAnswer(app: App) : plugin.bell.Bell\n",
    );
    assert_eq!(app.good(), "out: 1 effect, 0 native views\n");
    let plugins = app.read("out/kotlin/Plugins.kt");
    assert!(plugins.contains("door.BellAnswer(app)"), "{plugins}");
    assert!(
        app.read("out/kotlin/files")
            .contains("plugins/door/native/BellAnswer.kt\n")
    );

    app.write("plugins/door/native/lib.rs", "pub struct BellAnswer;\n");
    assert!(
        app.mistakes()
            .contains("does the effect `Bell` twice, in Kotlin and in Rust")
    );
}

#[test]
fn a_native_view_needs_a_class() {
    views("views", "pub type");
    // Native code gets one that never changes as any other.
    views("value_views", "pub value type");
}

fn views(name: &str, word: &str) {
    let map = " Spot { name: text, at: [num] }\n\
               pub view Map(place: text, moved: (Spot, int?) -> nil) {\n  \
                 phone(\"Map\", place: place, moved: moved, in: 2, close: () => { log(\"closed\") })\n}\n\
               pub view Compass() { phone(\"Compass\") }\n\
               pub view Sheet(open: bool, content: view) { phone(\"Sheet\", open: open) { content() } }\n\
               pub view Frame(content: view) { phone(\"Frame\") { content() } }\n";
    let main = "use maps\n\nscreen Home() { maps.Map(\"Vellore\") { spot, zoom => log(\"moved\") } }\n\nfn main() { open(Home()) }\n";
    let map = format!("{word}{map}");
    let app = App::new(
        name,
        &[
            ("app.drip", ""),
            ("main.drip", main),
            ("plugins/maps/maps.drip", &map),
        ],
    );
    app.write(
        "plugins/maps/native/Maps.kt",
        "package plugin.maps\nclass Maps\n",
    );
    let said = app.mistakes();
    assert!(
        said.contains("There is no class `Map` in `plugins/maps/native`")
            && said.contains("maps.drip:3:")
            && said.contains("write `class Map(app: App) : MapView` in Map.kt"),
        "{said}"
    );
    let checked = drip(&app.0, &["check", "main.drip"]);
    let message = String::from_utf8(checked.stdout).unwrap();
    assert!(
        !checked.status.success()
            && message.contains("There is no class `Map` in `plugins/maps/native`"),
        "{message}"
    );
    assert!(
        drip(&app.0, &["check", "plugins/maps/maps.drip"])
            .status
            .success()
    );
    app.write("app.drip", "targets ios\n");
    assert!(drip(&app.0, &["check", "main.drip"]).status.success());
    app.write("app.drip", "");
    // Whoever writes the class now sees what it has to fit.
    let shown = app.read("out/kotlin/maps.kt");
    let show = "    fun show(place: String, moved: (plugin.maps.Spot, Long?) -> Unit, in_: Long, close: () -> Unit)\n";
    assert!(
        shown.contains("interface MapView : PhoneView {\n") && shown.contains(show),
        "{shown}"
    );
    assert!(
        shown.contains("interface CompassView : PhoneView\n"),
        "{shown}"
    );
    // Those that hold other views have one function more.
    assert!(
        shown.contains("interface SheetView : PhoneBox {\n")
            && shown.contains("    fun show(open: Boolean)\n")
            && shown.contains("interface FrameView : PhoneBox\n"),
        "{shown}"
    );
    app.write(
        "plugins/maps/native/Map.kt",
        "package plugin.maps\nclass Map(app: App) : MapView\nclass Compass(app: App) : CompassView\n\
         class Sheet(app: App) : SheetView\nclass Frame(app: App) : FrameView\n",
    );
    assert_eq!(app.good(), "out: 0 effects, 4 native views\n");
    let plugins = app.read("out/kotlin/Plugins.kt");
    let kinds = "drip.plugin.Kinds";
    let moved = format!(
        "it.function().let {{ f -> {{ v0: plugin.maps.Spot, v1: Long? -> call(f, Slots()\
         .item(plugin.maps.SpotKind, v0).item({kinds}.maybe({kinds}.int), v1)) }} }}"
    );
    let show = format!(
        "\"maps.Map\" to {{ app, call -> plugin.maps.Map(app).let {{ made -> Shown(made) {{ \
         made.show(it.get({kinds}.text), {moved}, it.get({kinds}.int), \
         it.function().let {{ f -> {{  -> call(f, Slots()) }} }}) }} }} }},\n"
    );
    assert!(plugins.contains(&show), "{plugins}");
    let sheet = "Shown(made, made::content) { made.show(it.get(drip.plugin.Kinds.bool)) }";
    let frame = "Shown(made, made::content) { }";
    assert!(
        plugins.contains(sheet) && plugins.contains(frame),
        "{plugins}"
    );
}

/// `drip build` makes no app that waits for an answer that nobody gives.
#[test]
fn an_effect_that_nobody_answers_stops_the_build() {
    let app = App::new(
        "nobody",
        &[("main.drip", MAIN), ("plugins/bell.drip", BELL)],
    );
    let build = || {
        let out = drip(&app.0, &["build", "main.drip", "out/app"]);
        (out.status.success(), String::from_utf8(out.stderr).unwrap())
    };
    let (good, said) = build();
    assert!(
        !good
            && said.starts_with("main.drip:3:")
            && said.contains("No plugin does the work of `Bell.ring`"),
        "{said}"
    );
    // It has to be a script that would really use it.
    app.write(
        "main.drip",
        &MAIN.replace("{ Bell.ring(2) }", "{ if has Bell.ring { Bell.ring(2) } }"),
    );
    assert_eq!(build(), (true, String::new()));
    app.write(
        "main.drip",
        &MAIN.replace("fn main", "on Bell.rang { }\n\nfn main"),
    );
    app.write(
        "plugins/bell.drip",
        "pub effect Bell { ring(times: int)  on rang: nil }\n",
    );
    let (good, said) = build();
    assert!(!good && said.contains("on Bell.rang"), "{said}");
}

/// An app with two plugins that do something by themselves, have native code and bring something into the manifest. `door` does `bell`, and
/// needs `lamp`, which `bulb` does.
fn with_door(test: &str, main: &str) -> App {
    let app = App::new(
        test,
        &[
            ("main.drip", main),
            ("AndroidManifest.xml", OWN),
            ("plugins/bell.drip", BELL),
            ("plugins/lamp.drip", "pub effect Lamp { light() }\n"),
            (
                "plugins/door/door.drip",
                "use bell\nuse lamp\nanswer Bell\nsaved opened = 0\non App.active {\n  opened += 1\n  Lamp.light()\n}\n",
            ),
            (
                "plugins/door/native/BellAnswer.kt",
                "package plugin.door\nclass BellAnswer(app: App) : plugin.bell.Bell {\n  override fun ring(times: Long) {}\n}\n",
            ),
            (
                "plugins/bulb/bulb.drip",
                "use lamp\nanswer Lamp\nsaved lit = 0\non App.active { lit += 1 }\n",
            ),
            (
                "plugins/bulb/native/LampAnswer.kt",
                "package plugin.bulb\nclass LampAnswer(app: App) : plugin.lamp.Lamp {\n  override fun light() {}\n}\n",
            ),
        ],
    );
    for (plugin, permission) in [("door", "NFC"), ("bulb", "VIBRATE")] {
        app.write(
            &format!("plugins/{plugin}/native/AndroidManifest.xml"),
            &format!(
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n  \
                 <uses-permission android:name=\"android.permission.{permission}\" />\n  \
                 <application>\n    <service android:name=\"plugin.{plugin}.Work\" />\n  </application>\n</manifest>\n"
            ),
        );
    }
    app
}

const OWN: &str = "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"a.b\">\n  \
                   <uses-permission android:name=\"android.permission.INTERNET\" />\n  <application>\n  </application>\n</manifest>\n";
const PLAIN: &str = "screen Home() { text(\"Hi\") }\n\nfn main() { open(Home()) }\n";

impl App {
    /// The module, and what of the two plugins is in it and in the native code and the manifest.
    fn holds(&self) -> (Vec<u8>, Vec<&'static str>) {
        let out = drip(&self.0, &["build", "main.drip", "out/app"]);
        assert!(out.status.success(), "{out:?}");
        let out = drip(
            &self.0,
            &["native", "main.drip", "out", "AndroidManifest.xml"],
        );
        assert!(out.status.success(), "{out:?}");
        // A store reads it, so a phone compiles all of this at the install.
        let ahead = self.read("out/baseline-prof.txt");
        for package in ["drip", "plugin"] {
            assert!(
                ahead.contains(&format!("\nHSPL{package}/**->**(**)**\nL{package}/**;\n")),
                "{ahead}"
            );
        }
        let module = fs::read(self.0.join("out/app")).unwrap();
        let known = drip_code::decode(&module).unwrap();
        let saved = known.states.iter().map(|it| format!("saved {}\n", it.name));
        let effects = known.effects.iter().map(|it| format!("{}\n", it.name));
        let mut all: String = saved.chain(effects).collect();
        for file in ["kotlin/Plugins.kt", "kotlin/files", "AndroidManifest.xml"] {
            all += &self.read(&format!("out/{file}"));
        }
        let wanted = [
            "saved door.opened",
            "lamp.Lamp.light",
            "door.BellAnswer(app)",
            "door/native/BellAnswer.kt",
            "permission.NFC",
            "plugin.door.Work",
            "saved bulb.lit",
            "bulb.LampAnswer(app)",
            "bulb/native/LampAnswer.kt",
            "permission.VIBRATE",
            "plugin.bulb.Work",
        ];
        (
            module,
            wanted.into_iter().filter(|it| all.contains(it)).collect(),
        )
    }
}

/// Lying in the folder isn't being used: nothing of it is in the module, in the native code or in the manifest.
#[test]
fn a_plugin_that_nobody_uses_stays_out() {
    let app = with_door("unused", PLAIN);
    let alone = App::new(
        "unused_alone",
        &[("main.drip", PLAIN), ("AndroidManifest.xml", OWN)],
    );
    let (module, holds) = app.holds();
    assert!(holds.is_empty(), "{holds:?}");
    assert_eq!(module, alone.holds().0);
    // `app.drip` may still say who would do it, also when that plugin is gone.
    for pick in ["door", "gone"] {
        app.write("app.drip", &format!("answer Bell with {pick}\n"));
        assert_eq!(app.holds(), (module.clone(), vec![]));
    }
    // A file of the app that nothing leads to doesn't use anything either.
    app.write("old.drip", "use bell\nfn ring() { Bell.ring(1) }\n");
    assert_eq!(app.holds().0, module);
}

/// `door` is used, and `bulb` only by `door`.
#[test]
fn a_plugin_that_is_used_comes_with_what_it_uses() {
    let all = with_door("used", MAIN).holds().1;
    assert_eq!(all.len(), 11, "{all:?}");
    // Through a file of the app.
    let through = with_door("used_through", &format!("use parts\n{PLAIN}"));
    through.write("parts.drip", "use bell\nfn ring() { Bell.ring(1) }\n");
    assert_eq!(through.holds().1, all);
    // `lamp` alone doesn't bring `door`.
    let main = MAIN
        .replace("bell", "lamp")
        .replace("Bell.ring(2)", "Lamp.light()");
    let holds = with_door("used_lamp", &main).holds().1;
    let door = holds
        .iter()
        .any(|it| it.contains("door") || it.contains("NFC"));
    assert!(!door && holds.len() == 6, "{holds:?}");
    // One that isn't picked doesn't come with the one that is.
    let app = with_door("used_picked", MAIN);
    app.write("app.drip", "answer Bell with other\n");
    app.write("plugins/other/other.drip", "use bell\nanswer Bell\n");
    let code = "package plugin.other\nclass BellAnswer(app: App) : plugin.bell.Bell\n";
    app.write("plugins/other/native/BellAnswer.kt", code);
    assert!(app.holds().1.is_empty(), "{:?}", app.holds().1);
    assert!(
        app.read("out/kotlin/Plugins.kt")
            .contains("other.BellAnswer(app)")
    );
}

/// A mistake counts where the plugin is used, and when somebody checks the plugin itself.
#[test]
fn a_mistake_in_a_plugin_is_found_where_it_is_used() {
    let app = with_door("wrong", PLAIN);
    app.write(
        "plugins/bulb/bulb.drip",
        "use lamp\nanswer Lamp\nlet a: int = \"b\"\n",
    );
    let check = |file: &str| {
        let out = drip(&app.0, &["check", file]);
        let said = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(said).unwrap())
    };
    assert_eq!(
        check("main.drip"),
        (true, "1 file checked, no mistakes\n".into())
    );
    app.write("main.drip", MAIN);
    for file in [
        "main.drip",
        "plugins/bulb/bulb.drip",
        "plugins/door/door.drip",
    ] {
        let (good, said) = check(file);
        assert!(
            !good && said.contains("plugins/bulb/bulb.drip:3:"),
            "{said}"
        );
    }
    // A pick with a wrong name is still a mistake, and so are two.
    let app = with_door("wrong_pick", MAIN);
    app.write("plugins/other.drip", "use bell\nanswer Bell\n");
    for (pick, why) in [
        ("answer Bell with dor", "There is no plugin called `dor`"),
        ("answer Bel with door", "`Bel`"),
        (
            "answer Bell with bulb",
            "`bulb` doesn't say that it does `Bell`",
        ),
        (
            "answer Bell with door\nanswer Bell with other",
            "`Bell` is answered twice",
        ),
    ] {
        app.write("app.drip", &format!("{pick}\n"));
        let said = app.mistakes();
        assert!(said.contains("app.drip:") && said.contains(why), "{said}");
        let missing = said.contains("There is no plugin");
        assert_eq!(missing, pick.ends_with("dor"), "{said}");
    }
}

/// What the language brings is there in every app, so whoever does its work is too, as for bugs.
#[test]
fn a_plugin_for_the_language_is_always_there() {
    let app = with_door("language", PLAIN);
    app.write("plugins/hears/hears.drip", "answer Bugs\n");
    let code = "package plugin.hears\nclass BugsAnswer(app: App) : drip.plugin.Bugs\n";
    app.write("plugins/hears/native/BugsAnswer.kt", code);
    assert!(app.holds().1.is_empty());
    assert!(
        app.read("out/kotlin/Plugins.kt")
            .contains("hears.BugsAnswer(app)")
    );
}

/// The files of a plugin that is gone go too, and those that somebody else wrote stay.
#[test]
fn old_files_go() {
    let app = App::new(
        "old",
        &[
            ("app.drip", APP),
            ("main.drip", MAIN),
            ("plugins/bell.drip", BELL),
            ("plugins/door/door.drip", DOOR),
        ],
    );
    app.write(
        "plugins/door/native/BellAnswer.kt",
        "package plugin.door\nclass BellAnswer(app: App) : plugin.bell.Bell\n",
    );
    app.good();
    assert!(app.read("out/kotlin/bell.kt").contains("Bell"));
    app.write("out/kotlin/mine.kt", "package mine\n");
    app.write("app.drip", "");
    app.write(
        "main.drip",
        "screen Home() { text(\"Hi\") }\n\nfn main() { open(Home()) }\n",
    );
    fs::remove_dir_all(app.0.join("plugins")).unwrap();
    assert_eq!(app.good(), "out: 0 effects, 0 native views\n");
    assert!(!app.0.join("out/kotlin/bell.kt").exists());
    assert_eq!(app.read("out/kotlin/mine.kt"), "package mine\n");
}

/// The library is built with this when an app has no plugins in Rust, so it has to be what `drip native` writes then.
#[test]
fn no_plugins_is_what_it_writes_for_none() {
    let app = App::new(
        "none",
        &[
            ("app.drip", ""),
            (
                "main.drip",
                "screen Home() { text(\"Hi\") }\n\nfn main() { open(Home()) }\n",
            ),
        ],
    );
    app.good();
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../drip-android/src/no_plugins.rs");
    assert_eq!(
        app.read("out/rust/plugins.rs"),
        fs::read_to_string(own).unwrap()
    );
}

/// Where each value of an `enum` lies is written into the native code of an app, and a script over the air has to use the same places.
/// So a change here needs another `drip_code::FORMAT`, and then an app with the old code refuses the script.
#[test]
fn the_places_of_values_stay() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native_places");
    let made = drip(&app, &["native", "main.drip", &out.display().to_string()]);
    assert!(made.status.success());
    let text = fs::read_to_string(out.join("rust/plugins.rs")).unwrap();
    let shape = text.split("Kind for Shape").nth(1).unwrap();
    let write = shape.split("fn write").nth(1).unwrap();
    let write = write.split("fn zeros").next().unwrap();
    let lines = write.lines().map(str::trim);
    let puts: String = lines
        .filter(|line| line.starts_with("all.case") || line.starts_with("all.put"))
        .collect();
    assert_eq!(
        puts,
        "all.case(0);all.case(1);all.put(&[1], size);all.case(2);all.put(&[2], object);all.put(&[3], count);\
         all.case(3);all.put(&[2], value1);all.put(&[4], value2);all.case(4);all.put(&[5], tag);all.put(&[6], sure);"
    );
}

#[test]
fn an_app_runs_with_its_plugin_in_rust() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native_rust");
    let app = here.join("tests/native");
    let shown = out.display().to_string();
    let made = drip(&app, &["native", "main.drip", &shown]);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let module = out.join("app.dripm");
    let built = drip(&app, &["build", "main.drip", &module.display().to_string()]);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );

    let mut cargo = Command::new(env::var("CARGO").unwrap_or("cargo".into()));
    cargo.current_dir(here).args([
        "test",
        "-p",
        "drip-android",
        "--lib",
        "--",
        "--ignored",
        "--nocapture",
        "an_app_with_its_plugins",
    ]);
    // A folder of its own, because cargo holds the lock on the other one, and it would build the library anew each time.
    cargo
        .env("CARGO_TARGET_DIR", out.join("target"))
        .env("DRIP_PLUGINS", out.join("rust/plugins.rs"))
        .env("DRIP_MODULE", &module);
    let ran = cargo.output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    // The developer hears of the plugin's bug, and the script only that something went wrong.
    assert!(said.contains("All.breaks"), "{said}");
    let log = "the log is ready\nsaid in the log\nthe wait took true\n";
    let heard = |line: &&str| log.lines().any(|it| it == *line);
    let heard: String = said
        .lines()
        .filter(heard)
        .map(|it| format!("{it}\n"))
        .collect();
    assert_eq!(heard, log, "{said}");
}

#[test]
fn early_plugin_is_in_begins_only_when_used() {
    let app = with_door("early", PLAIN);
    app.write("plugins/door/plugin.drip", "android {\n  early: true\n}\n");
    app.write(
        "plugins/door/native/BellAnswer.kt",
        "package plugin.door\nclass BellAnswer(app: App) : plugin.bell.Bell\n",
    );
    // Not used: nothing of `door` or `bell` enters Plugins.kt.
    assert_eq!(app.good(), "out: 0 effects, 0 native views\n");
    assert!(!app.read("out/kotlin/Plugins.kt").contains("BellAnswer"));
    assert!(!app.read("out/kotlin/Plugins.kt").contains("begins()"));

    // Used via `use bell`: `door` is pulled in and started in `begins()`.
    app.write(
        "main.drip",
        "use bell\nscreen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n",
    );
    let out = app.good();
    assert!(out.starts_with("out: "), "{out}");
    let plugins = app.read("out/kotlin/Plugins.kt");
    assert!(plugins.contains("override fun begins()"), "{plugins}");
    assert!(plugins.contains("told(\"Bell\") { answer0 }"), "{plugins}");
}

#[test]
fn counts_plugin_checks_tests_and_generates_only_when_used() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.join("../..");
    let app = App::new(
        "counts_plugin",
        &[
            (
                "main.drip",
                "screen Home() { text(\"Plain\") }\nfn main() { open(Home()) }\n",
            ),
            (
                "plugins/counts.drip",
                &fs::read_to_string(root.join("plugins/counts.drip")).unwrap(),
            ),
            (
                "plugins/counts_android/counts_android.drip",
                &fs::read_to_string(root.join("plugins/counts_android/counts_android.drip"))
                    .unwrap(),
            ),
            (
                "plugins/counts_android/plugin.drip",
                &fs::read_to_string(root.join("plugins/counts_android/plugin.drip")).unwrap(),
            ),
            (
                "plugins/counts_android/native/AndroidManifest.xml",
                &fs::read_to_string(root.join("plugins/counts_android/native/AndroidManifest.xml"))
                    .unwrap(),
            ),
            (
                "plugins/counts_android/native/CountsAnswer.kt",
                &fs::read_to_string(root.join("plugins/counts_android/native/CountsAnswer.kt"))
                    .unwrap(),
            ),
            (
                "plugins/counts_android/native/CountsServerAnswer.kt",
                &fs::read_to_string(
                    root.join("plugins/counts_android/native/CountsServerAnswer.kt"),
                )
                .unwrap(),
            ),
            (
                "plugins/counts_android/native/CountsCore.kt",
                &fs::read_to_string(root.join("plugins/counts_android/native/CountsCore.kt"))
                    .unwrap(),
            ),
            (
                "plugins/counts_android/native/PhoneId.kt",
                &fs::read_to_string(root.join("plugins/counts_android/native/PhoneId.kt")).unwrap(),
            ),
        ],
    );
    // Without `use counts`: zero effects, zero classes, zero permissions.
    assert_eq!(app.good(), "out: 0 effects, 0 native views\n");
    assert!(!app.read("out/kotlin/Plugins.kt").contains("counts"));
    assert!(!app.read("out/AndroidManifest.xml").contains("INTERNET"));

    // Undeclared host for CountsServer is refused by `drip check`.
    app.write(
        "main.drip",
        "use counts\nscreen Home() { text(\"Hi\") }\nfn main() {\n  CountsServer.to(\"https://counts.example\")\n  open(Home())\n}\n",
    );
    let refused = drip(&app.0, &["check", "main.drip"]);
    assert!(!refused.status.success());
    let err = format!(
        "{}{}",
        String::from_utf8_lossy(&refused.stdout),
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(
        err.contains("needs") && err.contains("CountsServer"),
        "{err}"
    );

    app.write("app.drip", "settings counts { phones: .Off  ask: true }\n");
    // With `use counts` and `needs CountsServer`: `drip test` and `drip native` both pass.
    app.write(
        "main.drip",
        "use counts\n\
         needs CountsServer(\"counts.example\")\n\
         screen Home() { text(\"Hi\") }\n\
         fn main() {\n\
           CountsServer.to(\"https://counts.example\")\n\
           open(Home())\n\
         }\n\
         test \"counts test answer works\" {\n\
           check(!Counts.allowed())\n\
           Counts.allow(true)\n\
           check(Counts.allowed())\n\
           Counts.allow(false)\n\
           check(!Counts.allowed())\n\
         }\n",
    );
    let tested = drip(&app.0, &["test", "main.drip"]);
    assert!(
        tested.status.success(),
        "{}{}",
        String::from_utf8_lossy(&tested.stdout),
        String::from_utf8_lossy(&tested.stderr)
    );
    assert_eq!(app.good(), "out: 2 effects, 0 native views\n");
    let plugins = app.read("out/kotlin/Plugins.kt");
    assert!(plugins.contains("override fun begins()"), "{plugins}");
    assert!(
        plugins.contains("counts_android.CountsAnswer(app)"),
        "{plugins}"
    );
    assert!(
        plugins.contains("counts_android.CountsServerAnswer(app)"),
        "{plugins}"
    );
    assert!(app.read("out/AndroidManifest.xml").contains("INTERNET"));
}

#[test]
fn feel_counts_requests_and_ships_only_when_used() {
    let app = App::new("feel", &[]);
    for file in [
        "plugins/feel.drip",
        "plugins/feel_android/feel_android.drip",
        "plugins/feel_android/native/FeelAnswer.kt",
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(file);
        app.write(file, &fs::read_to_string(path).unwrap());
    }
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    app.write("main.drip", home);
    assert_eq!(app.good(), "out: 0 effects, 0 native views\n");
    assert!(!app.read("out/kotlin/files").contains("FeelAnswer"));

    app.write(
        "main.drip",
        &format!(
            "use feel\n{home}
             test \"a choice and an error\" {{
               Feel.select()
               Feel.reject()
               check(calls(Feel.select) == 1)
               check(calls(Feel.reject) == 1)
               check(calls(Feel.confirm) == 0)
             }}"
        ),
    );
    let tested = drip(&app.0, &["test", "main.drip"]);
    assert!(tested.status.success(), "{tested:?}");
    assert_eq!(app.good(), "out: 1 effect, 0 native views\n");
    assert!(app.read("out/kotlin/files").contains("FeelAnswer.kt"));
    assert!(!app.read("out/AndroidManifest.xml").contains("VIBRATE"));
}

#[test]
fn pick_can_be_answered_and_ships_only_when_used() {
    let app = App::new("pick", &[("main.drip", "")]);
    let added = drip(&app.0, &["plugin", "add", "pick"]);
    assert!(added.status.success(), "{added:?}");
    let home = "screen Home() { text(\"Hi\") }\nfn main() { open(Home()) }\n";
    app.write("main.drip", home);
    assert_eq!(app.good(), "out: 0 effects, 0 native views\n");
    assert!(!app.read("out/kotlin/files").contains("PickAnswer"));
    app.write(
        "main.drip",
        &format!(
            "use pick\n{home}
             test \"closing the picker\" {{
               let one = Pick.photo() else fail
               let many = Pick.photos(3) else fail
               let file = Pick.file([\"application/pdf\"]) else fail
               check(one == nil)
               check(many.len == 0)
               check(file == nil)
             }}"
        ),
    );
    let tested = drip(&app.0, &["test", "main.drip"]);
    assert!(tested.status.success(), "{tested:?}");
    let simulated = drip(&app.0, &["sim", "main.drip", "--runs", "3"]);
    assert!(simulated.status.success(), "{simulated:?}");
    assert_eq!(app.good(), "out: 1 effect, 0 native views\n");
    assert!(app.read("out/kotlin/files").contains("PickAnswer.kt"));
    assert!(
        !app.read("out/AndroidManifest.xml")
            .contains("uses-permission")
    );
}

#[test]
fn outside_plugin_gets_listening_hook_in_kotlin_and_rust() {
    let bell = "pub effect Bell {\n  ring()\n  on rang: text\n}\n";
    let main = "use bell\n\nstate last = \"\"\non Bell.rang { msg => last = msg }\nscreen Home() { text(last) }\n\nfn main() { open(Home()) }\n";

    // Kotlin outside plugin: generates default `listening` on interface and routes in `Plugins.kt`.
    let kt = App::new(
        "outside_listen_kt",
        &[
            ("app.drip", "answer Bell with door\n"),
            ("main.drip", main),
            ("plugins/bell.drip", bell),
            ("plugins/door/door.drip", "use bell\nanswer Bell\n"),
            (
                "plugins/door/native/BellAnswer.kt",
                "package plugin.door\nclass BellAnswer(app: App) : plugin.bell.Bell {\n  override fun ring(times: Long) {}\n}\n",
            ),
        ],
    );
    assert_eq!(kt.good(), "out: 1 effect, 0 native views\n");
    let iface = kt.read("out/kotlin/bell.kt");
    assert!(
        iface.contains("fun listening(event: String, yes: Boolean) {}"),
        "{iface}"
    );
    let plugins = kt.read("out/kotlin/Plugins.kt");
    assert!(
        plugins.contains("override fun listening(event: String, yes: Boolean)")
            && plugins.contains("\"bell.Bell.rang\" -> told(\"Bell.rang\") { answer0.listening(\"Bell.rang\", yes) }"),
        "{plugins}"
    );

    // Effect without `on` events gets no `listening` hook or override.
    let quiet = App::new(
        "outside_no_events",
        &[
            ("app.drip", APP),
            ("main.drip", MAIN),
            ("plugins/bell.drip", BELL),
            ("plugins/door/door.drip", DOOR),
            (
                "plugins/door/native/BellAnswer.kt",
                "package plugin.door\nclass BellAnswer(app: App) : plugin.bell.Bell {\n  override fun ring(times: Long) {}\n}\n",
            ),
        ],
    );
    assert_eq!(quiet.good(), "out: 1 effect, 0 native views\n");
    assert!(!quiet.read("out/kotlin/bell.kt").contains("listening"));
    assert!(!quiet.read("out/kotlin/Plugins.kt").contains("listening"));

    // Rust outside plugin: generates default `listening` on trait, routes in `plugins.rs`,
    // and delivers initial event from `listening("Bell.rang", true)` in a real `drip-android` run.
    let rs = App::new(
        "outside_listen_rs",
        &[
            ("app.drip", "answer Bell with door\n"),
            (
                "main.drip",
                "use bell\n\n\
                 state last = \"\"\n\
                 state show_ear = true\n\
                 view Ear() {\n  on Bell.rang { msg => last = msg }\n  text(last)\n}\n\
                 screen Home() {\n  if show_ear { Ear() }\n  if last == \"ding\" {\n    text(\"all good\")\n    text(\"over\")\n  }\n}\n\
                 fn main() { open(Home()) }\n",
            ),
            ("plugins/bell.drip", bell),
            ("plugins/door/door.drip", "use bell\nanswer Bell\n"),
            (
                "plugins/door/native/lib.rs",
                "use crate::plugin::bell::{Bell, BellEvents};\n\
                 use drip_plugin::App;\n\
                 pub struct BellAnswer { app: App }\n\
                 impl BellAnswer { pub fn new(app: App) -> Self { BellAnswer { app } } }\n\
                 impl Bell for BellAnswer {\n\
                     fn ring(&mut self) {}\n\
                     fn listening(&mut self, event: &str, yes: bool) {\n\
                         println!(\"listening {event} {yes}\");\n\
                         if event == \"Bell.rang\" && yes {\n\
                             BellEvents(self.app.clone()).rang(\"ding\".into());\n\
                         }\n\
                     }\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(rs.good(), "out: 1 effect, 0 native views\n");
    let generated = rs.read("out/rust/plugins.rs");
    assert!(
        generated.contains("fn listening(&mut self, _event: &str, _yes: bool) {}")
            && generated.contains("fn listening(&mut self, event: &str, yes: bool) -> bool")
            && generated.contains("\"bell.Bell.rang\""),
        "{generated}"
    );
    let module = rs.0.join("out/app.dripm");
    let built = drip(
        &rs.0,
        &["build", "main.drip", &module.display().to_string()],
    );
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut cargo = Command::new(env::var("CARGO").unwrap_or("cargo".into()));
    cargo.current_dir(here).args([
        "test",
        "-p",
        "drip-android",
        "--lib",
        "--",
        "--ignored",
        "--nocapture",
        "an_app_with_its_plugins",
    ]);
    cargo
        .env("CARGO_TARGET_DIR", rs.0.join("out/target"))
        .env("DRIP_PLUGINS", rs.0.join("out/rust/plugins.rs"))
        .env("DRIP_MODULE", &module);
    let ran = cargo.output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    assert!(
        said.contains("listening Bell.rang true") && said.contains("listening Bell.rang false"),
        "{said}"
    );
}

/// A plugin puts a part into the manifest only when the app sets a setting, once for each comma-separated value.
#[test]
fn a_manifest_part_can_wait_for_a_setting() {
    let app = App::new(
        "setting_manifest",
        &[
            ("app.drip", "use tiles\n"),
            (
                "main.drip",
                "use tiles\nscreen Home() { button(\"Go\") { Tiles.look(\"x\") } }\nfn main() { open(Home()) }\n",
            ),
            (
                "plugins/tiles.drip",
                "pub settings {\n  /// Types to take.\n  types: text = \"\" from 0 to 100\n  /// Bytes to take.\n  bytes: size = 2 MB from 1 KB to 10 MB\n}\npub effect Tiles { look(name: text) }\n",
            ),
            (
                "plugins/tiles_android/tiles_android.drip",
                "use tiles\nanswer Tiles\n",
            ),
            (
                "plugins/tiles_android/native/TilesAnswer.kt",
                "package plugin.tiles_android\nclass TilesAnswer(app: App) : plugin.tiles.Tiles\n",
            ),
            (
                "plugins/tiles_android/native/AndroidManifest.types.xml",
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n  <application>\n                     <activity android:name=\"plugin.tiles_android.Receive\">\n      <meta-data android:name=\"drip.tiles.types\" android:value=\"${types}\" />\n                       <meta-data android:name=\"drip.tiles.bytes\" android:value=\"${bytes}\" />\n      <!-- each: types -->\n                       <data android:mimeType=\"${item}\" />\n      <!-- end -->\n    </activity>\n  </application>\n</manifest>\n",
            ),
        ],
    );
    app.good();
    let without = app.read("out/AndroidManifest.xml");
    assert!(!without.contains("Receive"), "{without}");
    app.write(
        "app.drip",
        "use tiles\nsettings tiles { types: \"text/plain, image/*\" }\n",
    );
    app.good();
    let manifest = app.read("out/AndroidManifest.xml");
    assert!(
        manifest.contains("plugin.tiles_android.Receive")
            && manifest.contains("android:value=\"text/plain, image/*\"")
            && manifest.contains("android:value=\"2097152\"")
            && manifest.contains("<data android:mimeType=\"text/plain\" />")
            && manifest.contains("<data android:mimeType=\"image/*\" />"),
        "{manifest}"
    );
    assert!(
        manifest.matches("<data android:mimeType=").count() == 2,
        "{manifest}"
    );
}

/// Android reads some things from the app before a script runs, so they are written once for each thing that a word made.
#[test]
fn a_plugin_has_files_for_each_word() {
    let main = "use tiles\n\ntile Big(\"Tom & \\\"Jo\\\"\", wide: 3) { }\ntile Small(\"Small\") { }\n\nscreen Home() { }\nfn main() { open(Home()) }\n";
    let app = App::new(
        "each",
        &[
            ("app.drip", "answer Tiles with tiles_android\n"),
            ("main.drip", main),
            (
                "plugins/tiles.drip",
                "pub type Tile { name: text, run: () -> nil! }\n\
                 pub effect Tiles { look(name: text) }\n\
                 pub word fn tile(name: text, title: text, wide: num = 2, run: () -> nil!) -> Tile { Tile { name, run } }\n",
            ),
            (
                "plugins/tiles_android/tiles_android.drip",
                "use tiles\nanswer Tiles\n",
            ),
        ],
    );
    let native = "plugins/tiles_android/native";
    app.write(
        &format!("{native}/TilesAnswer.kt"),
        "package plugin.tiles_android\nclass TilesAnswer(app: App) : plugin.tiles.Tiles\n",
    );
    app.write(&format!("{native}/res/layout/tile.xml"), "<View />\n");
    let each = format!("{native}/each/tiles.tile");
    app.write(
        &format!("{each}/Tile.kt"),
        "class Tile_${id} : Tile(\"${name}\", \"${title}\")\n",
    );
    app.write(
        &format!("{each}/res/xml/tile.xml"),
        "<tile wide=\"${wide}dp\" />\n",
    );
    app.write(
        &format!("{each}/AndroidManifest.xml"),
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n  <application>\n    \
         <receiver android:name=\"plugin.tiles_android.Tile_${id}\" android:label=\"${title}\" android:resource=\"@xml/tile_${low_id}\" />\n  \
         </application>\n</manifest>\n",
    );
    app.good();
    let class = app.read("out/kotlin/Tile_main_big.kt");
    assert!(
        class.starts_with("// `drip native` wrote this file.")
            && class.contains(r#"class Tile_main_Big : Tile("main.Big", "Tom & \"Jo\"")"#),
        "{class}"
    );
    assert_eq!(
        app.read("out/res/xml/tile_main_big.xml"),
        "<tile wide=\"3dp\" />\n"
    );
    assert_eq!(
        app.read("out/res/xml/tile_main_small.xml"),
        "<tile wide=\"2dp\" />\n"
    );
    assert_eq!(app.read("out/res/layout/tile.xml"), "<View />\n");
    let manifest = app.read("out/AndroidManifest.xml");
    for line in [
        "Tile_main_Big\" android:label=\"Tom &amp; &quot;Jo&quot;\" android:resource=\"@xml/tile_main_big\"",
        "Tile_main_Small\" android:label=\"Small\"",
    ] {
        assert!(manifest.contains(line), "{manifest}");
    }
    // The templates themselves are no code.
    assert!(!app.read("out/kotlin/files").contains("each"));

    // What is gone from the app is gone from the build, and a file of somebody else stays.
    app.write("out/res/xml/mine.xml", "<mine />\n");
    app.write(
        "main.drip",
        &main.replace("tile Small(\"Small\") { }\n", ""),
    );
    app.good();
    assert!(!app.0.join("out/res/xml/tile_main_small.xml").exists());
    assert!(!app.0.join("out/kotlin/Tile_main_small.kt").exists());
    assert_eq!(app.read("out/res/xml/mine.xml"), "<mine />\n");

    app.write("main.drip", &main.replace("\"Small\"", "\"Small {1 + 1}\""));
    let said = app.mistakes();
    assert!(
        said.contains("`main.Small` needs a `title` that is written out"),
        "{said}"
    );
}

/// `drip check` compares the Kotlin class of an answer with the interface that `drip native` writes.
#[test]
fn kotlin_answer_must_match_its_effect() {
    let bell = "pub type Part { name: text }\n\
                pub effect Bell {\n  \
                  ring(times: int)\n  \
                  call(name: text) -> text\n  \
                  put(parts: [Part], labels: [text: text]) -> nil!\n  \
                  on rang: text\n\
                }\n";
    let main = "use bell\n\nscreen Home() { button(\"Ring\") { Bell.ring(2) } }\n\nfn main() { open(Home()) }\n";
    let valid = "package plugin.door\n\n\
        import drip.plugin.Call\n\
        import drip.plugin.Tries\n\
        import plugin.bell.Bell\n\
        import plugin.bell.Part\n\n\
        abstract class BaseBell(app: App) : Bell {\n\
            // A comment with } and override fun wrong( must not confuse the check.\n\
            @Suppress(\"UNUSED_PARAMETER\")\n\
            override fun ring(times: Long = 0): Unit {\n\
                val text = \"} override fun nope(\"\n\
            }\n\
        }\n\n\
        @Suppress(\"UNUSED_PARAMETER\")\n\
        class BellAnswer(private val app: App) : BaseBell(app) {\n\
            override fun call_(call: Call<String>, name: String) = call.done(name)\n\n\
            override fun put(\n\
                call: Tries<Unit>,\n\
                parts: List<Part>,\n\
                labels: Map<String, String>,\n\
            ) {\n\
                call.done(Unit)\n\
            }\n\
        }\n";
    let app = App::new(
        "bindings",
        &[
            ("app.drip", "answer Bell with door\n"),
            ("main.drip", main),
            ("plugins/bell.drip", bell),
            ("plugins/door/door.drip", "use bell\nanswer Bell\n"),
            ("plugins/door/native/BellAnswer.kt", valid),
        ],
    );
    let check = || {
        let out = drip(&app.0, &["check", "main.drip"]);
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        (out.status.success(), said)
    };
    let (good, said) = check();
    assert!(good && said.contains("no mistakes"), "{said}");

    // `call` is `call_` in Kotlin, and the check names it.
    app.write(
        "plugins/door/native/BellAnswer.kt",
        &valid.replace("override fun call_(", "override fun call("),
    );
    let (good, said) = check();
    assert!(
        !good
            && said.contains("Kotlin renames `call` to `call_`")
            && said.contains("`override fun call_(call: Call<String>, name: String)`"),
        "{said}"
    );

    // A missing override.
    let missing = valid
        .replace(
            "override fun call_(call: Call<String>, name: String) = call.done(name)\n",
            "",
        )
        .replace("override fun put(", "override fun put_renamed(");
    app.write("plugins/door/native/BellAnswer.kt", &missing);
    let (good, said) = check();
    assert!(
        !good
            && said.contains("doesn't override `override fun call_(call: Call<String>, name: String)` for `Bell.call`")
            && said.contains("override fun put(call: Tries<Unit>, parts: List<Part>, labels: Map<String, String>)"),
        "{said}"
    );

    // `override` is missing from a method that has the right signature.
    app.write(
        "plugins/door/native/BellAnswer.kt",
        &valid.replace("override fun call_(", "fun call_("),
    );
    let (good, said) = check();
    assert!(
        !good
            && said.contains("but it needs `override`")
            && said.contains("override fun call_(call: Call<String>, name: String)"),
        "{said}"
    );

    // A new input in Drip without the same parameter in Kotlin.
    app.write("plugins/door/native/BellAnswer.kt", valid);
    app.write(
        "plugins/bell.drip",
        &bell.replace("ring(times: int)", "ring(times: int, again: bool = false)"),
    );
    let (good, said) = check();
    assert!(
        !good
            && said.contains("wrong number of parameters")
            && said.contains("override fun ring(times: Long, again: Boolean)"),
        "{said}"
    );
    app.write("plugins/bell.drip", bell);

    // The same number of parameters, but another type.
    app.write(
        "plugins/door/native/BellAnswer.kt",
        &valid.replace("call: Call<String>", "call: Call<Long>"),
    );
    let (good, said) = check();
    assert!(
        !good
            && said.contains("different parameter types")
            && said.contains("override fun call_(call: Call<String>, name: String)"),
        "{said}"
    );
}
