//! `drip check --ui`: what is wrong with a screen on some phone is found once, and what is right stays silent.

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(folder: &Path, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let out = command.args(args).current_dir(folder).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code().unwrap(), said)
}

fn folder(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("ui")
        .join(test);
    let _ = std::fs::remove_dir_all(&folder);
    for (name, text) in files {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

const THEME: &str = "
theme Base {
  colors { page: #FFFFFF  ink: #111111  pale: #BBBBBB }
  dark { page: #000000  ink: #EEEEEE  pale: #666666 }
}
fn main() { open(Home()) }
test \"home\" { open(Home()) }
";

/// The findings for the body of a screen, each as `line check message`.
fn found_with(test: &str, body: &str, settings: &str) -> Vec<String> {
    let app = format!("state on = false\nscreen Home() {{\n{body}\n}}\n{THEME}");
    let folder = folder(test, &[("a.drip", &app), ("ui.txt", settings)]);
    let (code, said) = run(&folder, &["check", "--ui", "a.drip"]);
    assert_eq!(code, 0, "{said}");
    let lines = said.lines().filter_map(|it| it.split_once(": warning ui/"));
    let lines = lines.map(|(at, rest)| format!("{} {rest}", at.split(':').nth(1).unwrap()));
    lines.collect()
}

fn found(test: &str, body: &str) -> Vec<String> {
    found_with(test, body, "")
}

/// Each of them is one finding of this check at line 3, with this in its message.
fn each_is_found(check: &str, all: &[(&str, &str)]) {
    for (at, (body, part)) in all.iter().enumerate() {
        let found = found(&format!("{check}-{at}"), body);
        let is_it = |it: &String| it.starts_with(&format!("3 {check}: ")) && it.contains(part);
        assert!(found.len() == 1 && is_it(&found[0]), "{body}\n{found:#?}");
    }
}

/// None of them has any finding.
fn each_is_fine(check: &str, all: &[&str]) {
    for (at, body) in all.iter().enumerate() {
        let found = found(&format!("{check}-fine-{at}"), body);
        assert!(found.is_empty(), "{body}\n{found:#?}");
    }
}

#[test]
fn text_that_is_cut() {
    let words = "\"One two three four five six seven\"";
    each_is_found(
        "cut",
        &[
            (
                "  column { for i in 0..45 { text(\"row {i}\") } }",
                "below the window, and nothing scrolls there",
            ),
            (
                "  row(width: 700) { text(\"Hello\", width: 650) }",
                "beside the window",
            ),
            (
                "  box(height: 20, fill: .page, border: 1) { text(\"Hello\") }",
                "larger than the box around it, which is 20 high, with letters of 200%",
            ),
            (
                "  text(\"Straightforwardness\", width: 60)",
                "The word \"Straightforwardness\" needs 152, and has 60",
            ),
        ],
    );
    each_is_fine(
        "cut",
        &[
            "  scroll { for i in 0..60 { text(\"row {i}\") } }",
            &format!("  box(fill: .page, pad: 4) {{ text({words}) }}"),
            // Somebody wanted that.
            &format!("  text({words}, lines: 1, width: 120)"),
            "  text(\"https://example.com/a/very/long/address/of/a/page\", width: 60)",
            "  scroll(across: true) { row { for i in 0..60 { text(\"row {i}\") } } }",
        ],
    );
}

#[test]
fn text_that_is_covered() {
    each_is_found(
        "covered",
        &[(
            "  stack { text(\"Name of it\")  text(\"12 points\") }",
            "\"Name of it\" and \"12 points\" of a.drip:3 lie on each other",
        )],
    );
    each_is_fine(
        "covered",
        &[
            "  stack(width: 300) { text(\"Name\")  row(width: .fill, justify: .end) { text(\"12\") } }",
            "  column { text(\"Name\")  text(\"12\") }",
            // A question lies over the page.
            "  text(\"Name\")\n  sheet(true, () => { on = false }) { text(\"Really?\") }",
        ],
    );
}

#[test]
fn letters_without_contrast() {
    each_is_found(
        "contrast",
        &[
            (
                "  text(\"Hello\", ink: #999999)",
                "\"Hello\" is #999999 on #FFFFFF, a contrast of 2.8. Letters like these need 4.5",
            ),
            (
                "  box(fill: #FFEE00) { text(\"Hello\", ink: #FFFFFF) }",
                "on #FFEE00",
            ),
            // Half of it can be seen through.
            (
                "  box(fill: #FFFFFF, opacity: 0.5) { text(\"Hello\", opacity: 0.4, ink: #000000) }",
                "a contrast of",
            ),
            // Only in the dark.
            (
                "  text(\"Hello\", ink: #333333)",
                "on #000000, a contrast of 1.6. Letters like these need 4.5, in the dark",
            ),
        ],
    );
    each_is_fine(
        "contrast",
        &[
            "  text(\"Hello\")",
            // Large letters need 3.
            "  text(\"Hello\", ink: #888888, font: font(\"Sans\", 30))",
            "  button(\"Hello\", disabled: true) { on = true }",
            // Nobody knows what a picture shows.
            "  stack { canvas(height: 40) { w, h => [rect(0, 0, w, h, fill: #FFFFFF)] }  text(\"Hello\", ink: #EEEEEE) }",
            "  box(fill: #FFFFFF, gradient: #333333) { text(\"Hello\", ink: #111111) }",
            // One that a screen reader leaves out is an ornament.
            "  box { says(.None)  text(\"* * *\", ink: #888888) }",
        ],
    );
    // The same two colours are one finding, with the way that changes least. Both lines are told.
    let body = "  text(\"One\", ink: .pale)\n  text(\"Two\", ink: .pale)";
    let app = format!("screen Home() {{\n{body}\n}}\n{THEME}");
    let folder = folder("pale", &[("a.drip", &app)]);
    let (_, said) = run(&folder, &["check", "--ui", "a.drip"]);
    assert_eq!(said.matches("warning ui/contrast").count(), 2, "{said}");
    assert!(said.contains("a.drip:3:3: here too"), "{said}");
    assert!(
        said.contains("Fix: make `pale` #767676 at a.drip:7\n"),
        "{said}"
    );
    assert!(
        said.contains("Fix: make `pale` #757575 at a.drip:8\n"),
        "{said}"
    );
}

#[test]
fn places_that_a_finger_cannot_hit() {
    let small = |size: i32| {
        format!(
            "box(width: {size}, height: {size}) {{ says(.Button, \"A\")  tap {{ on = true }} }}"
        )
    };
    each_is_found(
        "tap",
        &[
            (
                &format!("  {}", small(20)),
                "This is 20 wide. A finger needs 48",
            ),
            (
                &format!("  row(gap: 4) {{ {}  {} }}", small(30), small(60)),
                "is 30 wide and only 4 next to",
            ),
        ],
    );
    each_is_fine(
        "tap",
        &[
            &format!("  {}", small(48)),
            // The usual buttons of the language, one right below the other.
            "  button(\"One\") { on = true }\n  button(\"Two\") { on = true }",
            // There is room around it.
            &format!("  row(gap: 30) {{ {}  {} }}", small(30), small(30)),
            "  column(gap: 8) { button(\"One\") { on = true }  button(\"Two\") { on = true } }",
            "  column(gap: 8) { input(value: \"\", hint: \"Name\") { it => on = it == \"\" }  button(\"Two\") { on = true } }",
            "  paragraph { text(\"I agree to the \")  link(\"terms\") { on = true } }",
        ],
    );
}

#[test]
fn what_a_screen_reader_cannot_name() {
    each_is_found(
        "name",
        &[
            (
                "  box(width: 60, height: 60) { tap { on = true } }",
                "no name for this, although it can be tapped",
            ),
            (
                "  input(value: \"\") { it => on = it == \"\" }",
                "no name for this field",
            ),
        ],
    );
    each_is_fine(
        "name",
        &[
            "  box(width: 60, height: 60) { tap { on = true }  text(\"Add\") }",
            "  box(width: 60, height: 60) { tap { on = true }  says(.Button, label: \"Add\") }",
            "  input(value: \"\", hint: \"Name\") { it => on = it == \"\" }",
            "  input(value: \"\", about: \"Name\") { it => on = it == \"\" }",
            "  toggle(on, label: \"Sound\") { it => on = it }",
            "  sheet(true, () => { on = false }) { text(\"Really?\") }",
        ],
    );
}

#[test]
fn a_line_can_say_that_it_is_right() {
    let pale = "text(\"Hello\", ink: #999999)";
    let fine = [
        format!("  {pale} // ui: contrast ok, it's only an ornament"),
        format!("  // ui: contrast ok, it's only an ornament\n  {pale}"),
    ];
    each_is_fine("ok", &fine.each_ref().map(String::as_str));
    // Without a reason, for another check, or for another line it counts for nothing.
    for (at, other) in [
        format!("  {pale} // ui: contrast ok"),
        format!("  {pale} // ui: tap ok, it's only an ornament"),
        format!("  text(\"\") // ui: contrast ok, it's only an ornament\n  {pale}"),
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(found(&format!("not-ok-{at}"), other).len(), 1, "{other}");
    }
}

#[test]
fn the_settings_say_what_is_looked_at() {
    let body = "  text(\"Hello\", ink: #999999)\n  text(\"Straightforwardness\", width: 170)";
    let all = |settings: &str| found_with("settings", body, settings).join("\n");
    let both = all("");
    assert!(
        both.contains("contrast:") && both.contains("with letters of 200%"),
        "{both}"
    );
    assert!(!all("checks cut, tap // no colours\n").contains("contrast:"));
    assert!(!all("letters\n").contains("cut:"));
    assert_eq!(all("contrast 2.5\nletters 100%\n"), "");
    let app = format!("screen Home() {{ text(\"a\") }}\n{THEME}");
    for (settings, why) in [
        (
            "phone 1x2",
            "ui.txt:1: `phone` isn't a setting. There are phones, ",
        ),
        (
            "\nphones 320",
            "ui.txt:2: `phones` are sizes such as `320x640, 800x1280`",
        ),
        ("dark maybe", "ui.txt:1: `dark` is `yes` or `no`"),
        (
            "checks all",
            "ui.txt:1: `checks` are some of cut, covered, contrast, tap, name",
        ),
    ] {
        let folder = folder("wrong", &[("a.drip", &app), ("ui.txt", settings)]);
        let (code, said) = run(&folder, &["check", "--ui", "a.drip"]);
        assert!(code == 1 && said.starts_with(why), "{said}");
    }
}

/// Each screen that a test comes through counts, in each language, and the test goes on as if nothing had happened.
#[test]
fn every_screen_in_every_language() {
    let app = "
state page = 0
screen Home() {
  text(tr(\"Settings\"), width: 80)
  button(\"Next\") { page += 1 }
  if page == 1 { text(\"Middle\", ink: #999999) }
  if page == 2 { text(\"End\") }
}
theme Base { colors { page: #FFFFFF  ink: #111111 }  dark { page: #000000  ink: #EEEEEE } }
fn main() { open(Home()) }
test \"through\" {
  open(Home())
  press(\"Next\")
  press(\"Next\")
  check(shows(\"End\") && shows(\"Settings\"))
}
test \"in German\" {
  open(Home())
  Language.use(\"de\")
  press(\"Next\")
  check(shows(\"Einstellungen\"))
}
";
    let german = "Settings\n  = Einstellungen\n";
    let files = |app| {
        [
            ("a.drip", app),
            ("texts/de.txt", german),
            ("ui.txt", "letters\n"),
        ]
    };
    // Only the phone is in German here.
    let alone = &app[..app.find("test \"in German\"").unwrap()];
    let (_, said) = run(
        &folder("german", &files(alone)),
        &["check", "--ui", "a.drip"],
    );
    let word = "The word \"Einstellungen\" needs 104, and has 80, so it breaks inside";
    assert!(
        said.contains(&format!("{word}, in `de`. Seen in the test \"through\"")),
        "{said}"
    );
    let folder = folder("languages", &files(app));
    let (_, said) = run(&folder, &["check", "--ui", "a.drip"]);
    assert!(said.contains(word), "{said}");
    assert!(
        said.contains("a.drip:6:18: warning ui/contrast: \"Middle\""),
        "{said}"
    );
    assert!(!said.contains("didn't come to their end"), "{said}");
    assert!(
        said.contains(" of 2 tests on 6 phones: 2 findings\n"),
        "{said}"
    );
    let (_, json) = run(&folder, &["check", "--ui", "a.drip", "--json"]);
    assert!(json.starts_with("{\"good\":true,\"messages\":[\n{\"code\":\"ui/cut\",\"warning\":true,\"file\":\"a.drip\",\"line\":4,"), "{json}");
}

/// A plugin that wants each button to begin with a capital, and one that never comes to its end.
#[test]
fn a_plugin_has_a_check_of_its_own() {
    let plugin = "
pub fn capitals(all: [ScreenPart]) -> [ScreenWarning] {
  var found: [ScreenWarning] = []
  for it, at in all {
    if it.kind == \"button\" && it.taps && it.text != \"\" && it.text.slice(0, 1).upper() != it.text.slice(0, 1) {
      found.push(ScreenWarning { part: at, code: 1, message: \"`{it.text}` begins small\", fix: \"begin it with a capital\" })
    }
  }
  return found
}
";
    let app = format!(
        "use words\nscreen Home() {{\n  button(\"add\") {{ }}\n  button(\"Remove\") {{ }}\n}}\n{THEME}"
    );
    let files = [("a.drip", &*app), ("plugins/words.drip", plugin)];
    let see = |more: &[(&str, &str)]| {
        let folder = folder("plugin", &[&files, more].concat());
        run(&folder, &["check", "--ui", "a.drip"]).1
    };
    let said = see(&[]);
    let want = "a.drip:3:3: warning words/1: `add` begins small. Seen in the test \"home\"\n";
    assert!(
        said.starts_with(want) && said.contains("  Fix: begin it with a capital\n"),
        "{said}"
    );
    assert!(said.ends_with(" on 6 phones: 1 finding\n"), "{said}");
    let said = see(&[("app.drip", "ignore words/1\n")]);
    assert!(said.ends_with(": nothing found\n"), "{said}");
    let ends =
        "pub fn round(all: [ScreenPart]) -> [ScreenWarning] {\n  while true { }\n  return []\n}\n";
    let said = see(&[("plugins/words.drip", ends)]);
    assert!(
        said.contains("\nThe check `words.round` stopped: It ran for too long\n"),
        "{said}"
    );
}

/// Two apps that differ only in something private have the same findings, to the letter.
#[test]
fn nothing_private_is_in_a_finding() {
    let findings = |secret: &str| {
        let app = format!(
            "state pin: private text = \"{secret}\"\nscreen Home() {{\n  text(pin, ink: #999999)\n  text(\"{{pin}}!\", width: 20)\n  box(height: 12, fill: .page) {{ text(pin) }}\n  row(width: 700) {{ text(pin, width: 690)  text(pin) }}\n  box(height: 10) {{ text(pin)  tap {{ pin = \"\" }} }}\n}}\n{THEME}"
        );
        let folder = folder("private", &[("a.drip", &app)]);
        let both = [
            &["check", "--ui", "a.drip"][..],
            &["check", "--ui", "a.drip", "--json"],
        ];
        let said = both.map(|args| run(&folder, args).1).concat();
        // The line of the source has it, because it was written there.
        assert!(!said.contains(secret), "{said}");
        said
    };
    let said = findings("x7q");
    assert_eq!(said, findings("correct horse battery staple and more"));
    assert!(
        said.contains("A private text is #999999 on #FFFFFF"),
        "{said}"
    );
}

/// The samples were gone through by hand, and each of these is right. A new one has to be looked at before it gets in here.
#[test]
fn the_samples_have_these_and_no_others() {
    let samples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let mut wrong = String::new();
    for (app, file, want) in [
        // "Transport" is one of six next to each other.
        ("expenses", "main.drip", &["cut \"Transport\""][..]),
        // White on this green, and this green on white.
        (
            "habits",
            "main.drip",
            &["contrast \"New\"", "contrast \"0 / 0\""],
        ),
        ("news", "main.drip", &[]),
        // In the dark, `bad` is a pale red of the language, and `accent` a bright orange.
        (
            "shop",
            "main.drip",
            &["contrast \"Remove\"", "contrast \"Basket (0)\""],
        ),
        ("timer", "main.drip", &["contrast \"Pause\""]),
        ("phone", "main.drip", &[]),
        ("trial", "speed.drip", &[]),
        ("weather", "main.drip", &[]),
    ] {
        let (code, said) = run(&samples.join(app), &["check", "--ui", file]);
        assert_eq!(code, 0, "{app}: {said}");
        let all: Vec<&str> = said
            .lines()
            .filter_map(|it| Some(it.split_once(": warning ui/")?.1))
            .collect();
        let is = |found: &&str, want: &&str| {
            let (check, text) = want.split_once(' ').unwrap();
            found.starts_with(check) && found.contains(text)
        };
        if all.len() != want.len() || !want.iter().all(|want| all.iter().any(|it| is(it, want))) {
            wrong += &format!("{app}: {all:#?}\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn over_sheet_with_field_and_keyboard_on_small_phone_and_large_letters() {
    let tall_sheet = r#"
theme Base {
  colors { page: #FFFFFF  card: #FFFFFF  ink: #111111  accent: #1F5AE0  on_accent: #FFFFFF }
  dark { page: #111111  card: #1A1D24  ink: #EEEEEE  accent: #8FB0FF  on_accent: #111111 }
}
screen Edit() -> text over sheet {
  state draft = ""
  input(value: draft, hint: "Note", autofocus: true) { v => draft = v }
  for i in 0..16 { text("Detail {i}") }
  button("Save") { back(draft) }
}
screen Home() {
  button("Edit") {
    let saved_note = ask(Edit()) else { return }
    log(saved_note)
  }
}
fn main() { open(Home()) }
test "edit sheet" {
  open(Home())
  press("Edit")
  write("hi", by: "Note")
  press("Save")
}
"#;
    let f_bad = folder("over-sheet-bad", &[("a.drip", tall_sheet)]);
    let (code, said) = run(&f_bad, &["check", "--ui", "a.drip"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("warning ui/cut"), "{said}");

    // Wrapping the tall sheet content in a `scroll` makes it pass on small phones, large letters, and with the keyboard open.
    let scrolled_sheet = tall_sheet.replace(
        "  input(value: draft, hint: \"Note\", autofocus: true) { v => draft = v }\n  for i in 0..16 { text(\"Detail {i}\") }\n  button(\"Save\") { back(draft) }",
        "  scroll {\n    column(gap: 8) {\n      input(value: draft, hint: \"Note\", autofocus: true) { v => draft = v }\n      for i in 0..16 { text(\"Detail {i}\") }\n      button(\"Save\") { back(draft) }\n    }\n  }",
    );
    let f_good = folder("over-sheet-good", &[("a.drip", &scrolled_sheet)]);
    let (code, said) = run(&f_good, &["check", "--ui", "a.drip"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("nothing found"), "{said}");
}

#[test]
fn clip_reports_real_cuts_allows_comment_and_avoids_window_false_positive() {
    // 1. Real overflow inside a `clip: true` box is STILL reported (not hidden), and suggests `// ui: cut ok`.
    let real = folder(
        "clip-real",
        &[(
            "a.drip",
            &format!(
                "screen Home() {{\n  box(width: 80, height: 20, corners: 12, clip: true) {{\n    text(\"Hello\")\n  }}\n}}\n{THEME}"
            ),
        )],
    );
    let (code, said) = run(&real, &["check", "--ui", "a.drip"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("ui/cut:") && said.contains("larger than the box around it"),
        "{said}"
    );
    assert!(said.contains("// ui: cut ok, <reason>"), "{said}");

    // 2. Intentional digit roller near bottom of screen: with `// ui: cut ok` on the text line,
    //    there are ZERO findings (no false "below the window" finding for clipped-away digits).
    let roller = folder(
        "clip-roller",
        &[(
            "a.drip",
            &format!(
                "screen Home() {{\n  box(height: 550) {{ }}\n  box(width: 40, height: 52, clip: true) {{\n    column {{\n      for n in 0..10 {{\n        box(height: 52) {{ text(\"{{n}}\") }} // ui: cut ok, digit roller\n      }}\n    }}\n  }}\n}}\n{THEME}"
            ),
        )],
    );
    let (code, said) = run(&roller, &["check", "--ui", "a.drip"]);
    assert_eq!(code, 0, "{said}");
    assert!(!said.contains("warning ui/"), "{said}");
}
