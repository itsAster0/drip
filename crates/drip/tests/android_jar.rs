//! Integration tests for `drip android --jar` with `.jar` and `.aar` libraries.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("android_jar")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn has_jdk() -> bool {
    Command::new("javac").arg("-version").output().is_ok()
        && Command::new("jar").arg("--version").output().is_ok()
        && Command::new("javap").arg("-version").output().is_ok()
}

fn compile_and_jar(
    work: &Path,
    jar_name: &str,
    cp: Option<&Path>,
    sources: &[(&str, &str)],
) -> PathBuf {
    let src = work.join(format!("{jar_name}_src"));
    let classes = work.join(format!("{jar_name}_classes"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&classes).unwrap();
    let mut java_files = Vec::new();
    for (rel, body) in sources {
        let path = src.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        java_files.push(path);
    }
    let mut javac = Command::new("javac");
    javac.args(["-g", "-d"]).arg(&classes);
    if let Some(cp) = cp {
        javac.arg("-cp").arg(cp);
    }
    let out = javac.args(&java_files).output().unwrap();
    assert!(
        out.status.success(),
        "javac failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let jar = work.join(jar_name);
    let out = Command::new("jar")
        .args(["cf"])
        .arg(&jar)
        .arg("-C")
        .arg(&classes)
        .arg(".")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "jar failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    jar
}

fn pack_aar(work: &Path, aar_name: &str, classes_jar: &Path) -> PathBuf {
    let stage = work.join(format!("{aar_name}_stage"));
    fs::create_dir_all(&stage).unwrap();
    fs::copy(classes_jar, stage.join("classes.jar")).unwrap();
    fs::write(
        stage.join("AndroidManifest.xml"),
        "<manifest package=\"com.example.card\"/>",
    )
    .unwrap();
    let aar = work.join(aar_name);
    let out = Command::new("jar")
        .args(["cf"])
        .arg(&aar)
        .arg("-C")
        .arg(&stage)
        .arg(".")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "jar (aar) failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    aar
}

fn copy_os_plugin(to: &Path) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/os");
    let dst = to.join("plugins/os");
    let dst_native = dst.join("native");
    fs::create_dir_all(&dst_native).unwrap();
    fs::copy(root.join("os.drip"), dst.join("os.drip")).unwrap();
    fs::copy(root.join("plugin.drip"), dst.join("plugin.drip")).unwrap();
    for entry in fs::read_dir(root.join("native")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::copy(&path, dst_native.join(path.file_name().unwrap())).unwrap();
        }
    }
}

#[test]
fn generates_checked_drip_and_kotlin_from_jar_and_aar() {
    assert!(
        has_jdk(),
        "JDK (javac/jar/javap) is required for drip android tests"
    );
    let work = temp_dir("jar_and_aar");

    // First library as a plain `.jar` with constants, fields, overloaded methods, and an abstract base callback.
    let base_jar = compile_and_jar(
        &work,
        "base.jar",
        None,
        &[
            (
                "com/example/Greeter.java",
                r#"package com.example;
public class Greeter {
    public static final int VERSION = 2;
    public int count;
    public Greeter(String prefix) {}
    public String greet(String name) { return name; }
    public String greet(String name, boolean loud) { return name; }
}
"#,
            ),
            (
                "com/example/BaseCallback.java",
                r#"package com.example;
public abstract class BaseCallback {
    public BaseCallback() {}
    public void onReady(int code) {}
}
"#,
            ),
        ],
    );

    // Second library as an `.aar` whose classes reference and extend the first `.jar`.
    let card_classes = compile_and_jar(
        &work,
        "card_classes.jar",
        Some(&base_jar),
        &[
            (
                "com/example/card/Card.java",
                r#"package com.example.card;
import com.example.Greeter;
public class Card {
    public Card(Greeter greeter) {}
    public Greeter getGreeter() { return null; }
    public void setCallback(CardCallback callback) {}
}
"#,
            ),
            (
                "com/example/card/CardCallback.java",
                r#"package com.example.card;
import com.example.BaseCallback;
public class CardCallback extends BaseCallback {
    public CardCallback() {}
    public boolean onOpen(Card card, String title) { return true; }
}
"#,
            ),
        ],
    );
    let card_aar = pack_aar(&work, "card.aar", &card_classes);

    // 1. Single `.jar` into per-class `.drip` file.
    let app = work.join("app");
    copy_os_plugin(&app);
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args([
            "android",
            "--jar",
            base_jar.to_str().unwrap(),
            "--to",
            app.join("plugins").to_str().unwrap(),
            "com.example.Greeter",
        ])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[&out.stdout[..], &out.stderr[..]].concat()).into_owned();
    assert!(out.status.success(), "{said}");
    let greeter = fs::read_to_string(app.join("plugins/greeter.drip")).unwrap();
    assert!(
        greeter.contains("needs Os(\"com.example.Greeter\")"),
        "{greeter}"
    );
    assert!(
        greeter.contains("pub type Greeter { it: os.Value }"),
        "{greeter}"
    );
    assert!(greeter.contains("pub let VERSION = 2"), "{greeter}");
    assert!(
        greeter.contains("pub fn new_greeter(prefix: text) -> Greeter"),
        "{greeter}"
    );
    assert!(
        greeter.contains("pub fn greet(it: Greeter, name: text) -> os.Value"),
        "{greeter}"
    );
    assert!(
        greeter.contains("pub fn greet_loud(it: Greeter, name: text, loud: bool) -> os.Value"),
        "{greeter}"
    );

    // 2. Repeatable `--jar` mixing `.jar` + `.aar` into one `--file` module.
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args([
            "android",
            "--jar",
            base_jar.to_str().unwrap(),
            "--jar",
            card_aar.to_str().unwrap(),
            "--file",
            "cards",
            "--to",
            app.join("plugins").to_str().unwrap(),
            "com.example.Greeter",
            "com.example.card.Card",
            "com.example.card.CardCallback",
        ])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[&out.stdout[..], &out.stderr[..]].concat()).into_owned();
    assert!(out.status.success(), "{said}");
    let cards = fs::read_to_string(app.join("plugins/cards.drip")).unwrap();
    assert!(
        cards.contains("needs Os(\"com.example.Greeter\")"),
        "{cards}"
    );
    assert!(
        cards.contains("needs Os(\"com.example.card.Card\")"),
        "{cards}"
    );
    assert!(
        cards.contains("needs Os(\"com.example.card.CardCallback\")"),
        "{cards}"
    );
    assert!(
        cards.contains("pub fn new_card(greeter: Greeter) -> Card"),
        "{cards}"
    );
    assert!(
        cards.contains("pub fn get_greeter(it: Card) -> Greeter"),
        "{cards}"
    );
    assert!(cards.contains("pub fn card_callback_with("), "{cards}");
    assert!(cards.contains("pub fn when_on_open("), "{cards}");

    // Verify a Drip app using both generated modules passes `drip check` cleanly.
    fs::write(
        app.join("main.drip"),
        r#"use os
use greeter
use cards

screen Home() {
  button("Go") {
    let g = greeter.new_greeter("Hi").keep_greeter("g")
    let c = cards.new_card(cards.new_greeter("Hello"))
    let cb = cards.card_callback_with("cb", [
      cards.when_on_open((card, title) => os.Does { give: .Yes(true) })
    ])
    Os.tell([
      g.greet("world"),
      g.greet_loud("world", true),
      c.set_callback(cb),
      c.get_greeter().greet("again"),
    ])
  }
}

fn main() { open(Home()) }
"#,
    )
    .unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_drip"))
        .current_dir(&app)
        .args(["check", "main.drip"])
        .output()
        .unwrap();
    let check_said =
        String::from_utf8_lossy(&[&check.stdout[..], &check.stderr[..]].concat()).into_owned();
    assert!(check.status.success(), "{check_said}");
    assert!(check_said.contains("no mistakes"), "{check_said}");

    // 3. `--extend` with `--jar` + `.aar` resolves inherited methods across jars.
    let ext_dir = work.join("extend");
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args([
            "android",
            "--jar",
            base_jar.to_str().unwrap(),
            "--jar",
            card_aar.to_str().unwrap(),
            "--extend",
            "--to",
            ext_dir.to_str().unwrap(),
            "com.example.card.CardCallback",
        ])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[&out.stdout[..], &out.stderr[..]].concat()).into_owned();
    assert!(out.status.success(), "{said}");
    let kotlin = fs::read_to_string(ext_dir.join("Extended.kt")).unwrap();
    assert!(
        kotlin.contains("private class ExtendedCardCallback : com.example.card.CardCallback"),
        "{kotlin}"
    );
    assert!(kotlin.contains("override fun onOpen("), "{kotlin}");
    assert!(kotlin.contains("override fun onReady(v0: Int)"), "{kotlin}");

    // 4. Error handling for bad paths, bad extensions, and missing classes.
    let bad_ext = work.join("notes.txt");
    fs::write(&bad_ext, "hello").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_drip"))
        .args([
            "android",
            "--jar",
            bad_ext.to_str().unwrap(),
            "--to",
            ext_dir.to_str().unwrap(),
            "com.example.Greeter",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("isn't a `.jar` or `.aar` file"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn os_kept_and_web_requested_with_check_and_test() {
    let work = temp_dir("os_kept_and_web");
    let plugins_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    copy_os_plugin(&work);
    fs::copy(plugins_root.join("web.drip"), work.join("plugins/web.drip")).unwrap();
    fs::copy(
        plugins_root.join("webkit.drip"),
        work.join("plugins/webkit.drip"),
    )
    .unwrap();

    fs::write(
        work.join("main.drip"),
        r#"use os
use web

state summary = ""

screen Home() {
  column {
    button("Inspect") {
      let live = Os.kept()
      summary = live.map(it => "{it.name}:{it.type}:{it.owner}").join(",")
    }
    text(summary)
    web.page(
      "https://example.com",
      requested_with: [],
      settings: s => [web.hide_app_name(s), web.requested_with(s, ["https://example.com"])]
    )
  }
}

fn main() { open(Home()) }

test "Os.kept and web requested_with work in tests" {
  open(Home())
  press("Inspect")
  check(summary == "")
  answer(Os.kept, [os.Kept { name: "page", type: "android.webkit.WebView", owner: "view:1" }])
  press("Inspect")
  check(summary == "page:android.webkit.WebView:view:1")
}
"#,
    )
    .unwrap();

    for args in [&["check", "main.drip"][..], &["test", "main.drip"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_drip"))
            .current_dir(&work)
            .args(args)
            .output()
            .unwrap();
        let said =
            String::from_utf8_lossy(&[&out.stdout[..], &out.stderr[..]].concat()).into_owned();
        assert!(out.status.success(), "{args:?}:\n{said}");
    }
}
