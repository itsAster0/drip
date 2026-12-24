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
    let map = "pub type Spot { name: text, at: [num] }\n\
               pub view Map(place: text, moved: (Spot, int?) -> nil) {\n  \
                 phone(\"Map\", place: place, moved: moved, in: 2, close: () => { log(\"closed\") })\n}\n\
               pub view Compass() { phone(\"Compass\") }\n\
               pub view Sheet(open: bool, content: view) { phone(\"Sheet\", open: open) { content() } }\n\
               pub view Frame(content: view) { phone(\"Frame\") { content() } }\n";
    let main = "use maps\n\nscreen Home() { maps.Map(\"Vellore\") { spot, zoom => log(\"moved\") } }\n\nfn main() { open(Home()) }\n";
    let app = App::new(
        "views",
        &[
            ("app.drip", ""),
            ("main.drip", main),
            ("plugins/maps/maps.drip", map),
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
        "\"maps.Map\" to {{ app, call -> plugin.maps.Map(app).let {{ made -> Shown(made.view) {{ \
         made.show(it.get({kinds}.text), {moved}, it.get({kinds}.int), \
         it.function().let {{ f -> {{  -> call(f, Slots()) }} }}) }} }} }},\n"
    );
    assert!(plugins.contains(&show), "{plugins}");
    let sheet = "Shown(made.view, made::content) { made.show(it.get(drip.plugin.Kinds.bool)) }";
    let frame = "Shown(made.view, made::content) { }";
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
/// So a change here needs another `drip_code::VERSION`, and then an app with the old code refuses the script.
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
