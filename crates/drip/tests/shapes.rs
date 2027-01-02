//! An app with an older Drip inside, made by taking away what its engine can do. A release that uses none of that goes to it over the air. One
//! that does is refused by the tool, by the list on the phone and once more when the module is loaded, and `if has` keeps it out of the module.

use drip_code::can::Can;
use drip_code::{Checked, check, decode};
use drip_engine::release::{Feature, Kind, Lack, List, Look, Signer, accept, lacks};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const NO_GIT: &str = "Nobody else's releases were looked for, because this folder isn't in git\n";

struct Sweep(PathBuf);

impl Sweep {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("shapes-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Sweep(dir);
        s.write(
            "AndroidManifest.xml",
            "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"in.shapes\">\n  \
             <uses-sdk android:minSdkVersion=\"26\" />\n  \
             <uses-permission android:name=\"android.permission.INTERNET\" />\n\
             </manifest>\n",
        );
        s.write(
            "main.drip",
            "screen Home() { text(\"v1\") }\nfn main() { open(Home()) }\n",
        );
        assert!(s.drip(&["keys", "main.drip", "--no-passphrase"]).0);
        s
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.0.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.0.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn drip(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_drip"))
            .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].map(|it| String::from_utf8(it).unwrap());
        (out.status.success(), text.concat().replace(NO_GIT, ""))
    }

    fn release(&self) -> String {
        let (ok, text) = self.drip(&["release", "main.drip", "AndroidManifest.xml", "--yes"]);
        assert!(ok, "{text}");
        text
    }

    fn build_list(&self, number: u32) -> List {
        List::decode(&self.read(&format!("release/builds/{number}.list"))).unwrap()
    }

    fn write_build_list(&self, number: u32, list: &List) {
        std::fs::write(
            self.0.join(format!("release/builds/{number}.list")),
            list.encode().unwrap(),
        )
        .unwrap();
    }
}

/// Takes these away from the engine in a build, each with all of its inputs, and gives what is left.
fn without(list: &mut List, names: &[&str]) -> BTreeSet<Can> {
    let is = |key: &str, name: &str| {
        key.strip_prefix(name)
            .is_some_and(|it| it.is_empty() || it.starts_with(' '))
    };
    for name in names {
        let before = list.features.len();
        list.features
            .retain(|it, _| it.kind != Kind::Engine || !is(&it.name, name));
        assert!(list.features.len() < before, "{name}");
    }
    let left = Can::all()
        .iter()
        .filter(|it| !names.iter().any(|name| is(&it.key(), name)));
    left.cloned().collect()
}

fn module(bytes: &[u8]) -> Checked {
    check(decode(bytes).unwrap()).unwrap()
}

/// As if an older Drip were inside: one with another form of the modules.
fn older_format(list: &mut List) {
    list.features
        .retain(|it, _| !matches!(it.kind, Kind::Code | Kind::Engine));
    let kind = Kind::Code;
    list.features.insert(
        Feature {
            kind,
            name: "17".into(),
        },
        Look::empty(),
    );
}

fn strip_file_locs(line: &str) -> String {
    // Strip `(file.drip:12:5)` so that no other number is in the sentence.
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find(" (") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        if let Some(close) = after.find(')')
            && after[..close].contains(".drip:")
        {
            rest = &after[close + 1..];
            continue;
        }
        out.push_str(" (");
        rest = after;
    }
    out.push_str(rest);
    out
}

#[test]
fn compatible_apps_ship_over_the_air_to_older_engine() {
    let s = Sweep::new("compat");
    s.release();

    // Simulate an older engine build missing several newer capabilities + older engine native hash.
    let mut old_list = s.build_list(1);
    let old_caps = without(
        &mut old_list,
        &[
            "run SortL",
            "look blur",
            "when less_motion",
            "set display width",
            "draw.canvas",
            "draw.shapes",
            "draw.scroll 5",
            "draw.list 8",
        ],
    );
    s.write_build_list(1, &old_list);
    s.write(
        "release/builds/1.native",
        &format!("engine {}\n", "0".repeat(64)),
    );

    // Update the app without using any of those removed capabilities.
    s.write(
        "main.drip",
        "screen Home() {\n  column(pad: 12) {\n    text(\"v2\")\n    scroll { text(\"in scroll\") }\n    list([1], bars: false) { n => text(\"row {n}\") }\n  }\n}\nfn main() { open(Home()) }\n",
    );
    let out = s.release();
    assert!(
        out.contains("Over the air to build 1:")
            && !out.contains("The store needs")
            && out.contains("A new app for the store would bring the newer engine"),
        "{out}"
    );

    let short = old_list.short_name();
    let sent = List::decode(&s.read(&format!("release/sent/2-{short}.list"))).unwrap();
    assert!(lacks(&old_list, &sent).is_empty());
    let mut old_phone_build = old_list.clone();
    old_phone_build.made_for = short;
    assert_eq!(
        accept(
            &old_phone_build,
            &old_phone_build,
            &old_phone_build.key,
            Signer::First,
            &sent,
        ),
        Ok(())
    );
    let bytes = s.read(&format!("release/server/files/{}", sent.files[0].name));
    assert_eq!(Can::lacks(&old_caps, &module(&bytes)), Ok(()));
}

#[test]
fn incompatible_scripts_refused_by_list_and_by_module_load() {
    struct Case {
        name: &'static str,
        app_drip: Option<&'static str>,
        main_drip: &'static str,
        expect_reason: &'static str,
        expect_loc: bool,
        gone: &'static str,
    }

    let cases = [
        Case {
            name: "missing-op",
            app_drip: None,
            main_drip: "screen Home() {\n  let items = [3, 1, 2].sort()\n  text(\"{items.len}\")\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the instruction SortL is missing",
            expect_loc: true,
            gone: "run SortL",
        },
        Case {
            name: "missing-look",
            app_drip: None,
            main_drip: "screen Home() {\n  box(blur: 8) { text(\"v2\") }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the look `blur` is missing",
            expect_loc: true,
            gone: "look blur",
        },
        Case {
            name: "missing-when",
            app_drip: None,
            main_drip: "look box {\n  less_motion { opacity: 0.5 }\n}\nscreen Home() { box { text(\"v2\") } }\nfn main() { open(Home()) }\n",
            expect_reason: "the look for `less_motion` is missing",
            expect_loc: true,
            gone: "when less_motion",
        },
        Case {
            name: "missing-setting",
            app_drip: Some("display width 412\n"),
            main_drip: "screen Home() { text(\"v2\") }\nfn main() { open(Home()) }\n",
            expect_reason: "the setting `display width` is missing",
            expect_loc: false,
            gone: "set display width",
        },
        Case {
            name: "missing-effect",
            app_drip: None,
            main_drip: "screen Home() {\n  canvas(\"Dot\", width: 40, height: 40) { w, h => [circle(w / 2, h / 2, 10, fill: #2563EB)] }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "`canvas` is missing",
            expect_loc: true,
            gone: "draw.canvas",
        },
        Case {
            name: "missing-input",
            app_drip: None,
            main_drip: "screen Home() {\n  text(\"v2\", bold: true)\n}\nfn main() { open(Home()) }\n",
            expect_reason: "`bold` of `text` is missing",
            expect_loc: true,
            gone: "draw.text 3",
        },
        Case {
            name: "missing-choice",
            app_drip: None,
            main_drip: "screen Home() {\n  box(align: .Baseline) { text(\"v2\") }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "a newer form of the look `align` is missing",
            expect_loc: true,
            gone: "look align 0 4",
        },
    ];

    for case in cases {
        let s = Sweep::new(case.name);
        s.release();
        let mut old_list = s.build_list(1);
        let old_caps = without(&mut old_list, &[case.gone]);
        s.write_build_list(1, &old_list);

        if let Some(app_drip) = case.app_drip {
            s.write("app.drip", app_drip);
        }
        s.write("main.drip", case.main_drip);
        let out = s.release();
        assert!(
            out.contains("Only with an app from the store for build 1:")
                && out.contains(case.expect_reason)
                && out.contains("The store needs build 2:"),
            "{}: {out}",
            case.name
        );

        let reason_line = out
            .lines()
            .find(|line| line.contains(case.expect_reason))
            .unwrap_or_else(|| panic!("{}: missing reason line in {out}", case.name));
        if case.expect_loc {
            assert!(
                reason_line.contains("(main.drip:"),
                "{}: expected file:line:col in {reason_line}",
                case.name
            );
        }
        let cleaned = strip_file_locs(reason_line);
        assert!(
            !cleaned.chars().any(|c| c.is_ascii_digit()),
            "{}: error must not contain a number: {reason_line}",
            case.name
        );

        // Phone `lacks` + `accept` refuse the new build's release list on the older build.
        let new_rel = List::decode(&s.read("release/app/release.list")).unwrap();
        let found_lacks = lacks(&old_list, &new_rel);
        assert!(
            found_lacks
                .iter()
                .any(|it| matches!(it, Lack::Missing(_) | Lack::Changed(_))),
            "{}: expected Lack, got {found_lacks:?}",
            case.name
        );
        let mut forged = new_rel.clone();
        forged.made_for = old_list.short_name();
        let mut old_phone_build = old_list.clone();
        old_phone_build.made_for = old_list.short_name();
        assert!(
            accept(
                &old_phone_build,
                &old_phone_build,
                &old_phone_build.key,
                Signer::First,
                &forged,
            )
            .is_err(),
            "{}: accept should refuse forged list",
            case.name
        );

        // Whatever the list says, the engine looks at the module too.
        let bytes = s.read(&format!("release/app/files/{}", new_rel.files[0].name));
        let why = Can::lacks(&old_caps, &module(&bytes)).expect_err(case.name);
        assert!(
            why.starts_with("this app is too old for "),
            "{}: {why}",
            case.name
        );
        assert!(
            !why.contains(|it: char| it.is_ascii_digit()),
            "{}: {why}",
            case.name
        );
    }
}

#[test]
fn has_fallbacks_ship_ota_for_all_engine_capabilities() {
    let s = Sweep::new("has-all");
    s.release();

    let mut old_list = s.build_list(1);
    let old_caps = without(
        &mut old_list,
        &[
            "draw.canvas",
            "draw.shapes",
            "draw.labels",
            "draw.anchors",
            "draw.arranged",
            "draw.placed",
            "shader.def",
            "look fill 1",
            "look blur",
            "look least_width",
            "display.size",
            "on.past",
            "draw.hold",
            "on.back",
            "on.turned",
            "draw.slip",
            "slip.show",
            "scroll.show",
            "draw.scroll 4",
            "draw.scroll 5",
            "draw.list 8",
            "look width 0 4",
            "look height 0 4",
            "window.edges",
            "draw.behind_bars",
            "draw.in_sight",
            "draw.sized",
            "draw.clipped",
            "draw.outline",
            "look above_flights",
        ],
    );
    s.write_build_list(1, &old_list);

    let script = "\
fn tint(u: num, v: num, base: Color) -> Color { base }
fn pack(area: Area) -> Placed { Placed { size: area.room ?? 0.0, parts: [] } }

view Slipping() {
  let away = slip(74)
  box(move_y: away.y) { text(\"bar\") }
  button(\"Show\") { away.show() }
}
view Staying() {
  let away = slip(74, stay: true)
  box(move_y: away.y) { text(\"stay bar\") }
}
view TurnWatcher(s: Scrolled) {
  on s.turned { _ => toast(\"turned\") }
}

view PastWatcher(s: Scrolled) {
  on s.past(100) { _ => toast(\"past\") }
}

screen Home() {
  let scroller = scrolled()
  column {
    if has scroll.past {
      PastWatcher(scroller)
    } else {
      text(\"fallback past\")
    }
    if has canvas {
      canvas(\"Dot\", width: 40, height: 40) { w, h => [circle(w / 2, h / 2, 10, fill: #2563EB)] }
    } else {
      text(\"fallback canvas\")
    }
    if has labels {
      labels(at: (w, h) => [anchor(w / 2, h / 2, across: .Center, down: .Center)]) { text(\"L\") }
    } else {
      text(\"fallback labels\")
    }
    if has arranged {
      arranged(pack, pack) { text(\"A\") }
    } else {
      text(\"fallback arranged\")
    }
    if has shader {
      box(fill: shader(tint, base: #2563EB, else: #2563EB)) { text(\"S\") }
    } else {
      box(fill: #2563EB) { text(\"fallback shader\") }
    }
    if has look.blur {
      box(blur: 6) { text(\"B\") }
    } else {
      box(pad: 6) { text(\"fallback blur\") }
    }
    if has look.least_width {
      box(least_width: 120) { text(\"L\") }
    } else {
      box(width: 120) { text(\"fallback least_width\") }
    }
    if has Display.use {
      button(\"Compact\") { Display.use(.Compact) }
    } else {
      text(\"fallback display\")
    }
    if has scroll.turned {
      TurnWatcher(scroller)
    } else {
      text(\"fallback turned\")
    }
    if has slip {
      Slipping()
    } else {
      text(\"fallback slip\")
    }
    if has slip.stay {
      Staying()
    } else {
      text(\"fallback stay\")
    }
    if has on.back {
      on back { toast(\"stays\") }
    } else {
      text(\"fallback back\")
    }
    if has hold {
      box {
        text(\"H\")
        hold { toast(\"held\") }
      }
    } else {
      text(\"fallback hold\")
    }
    if has scroll.show {
      button(\"Jump\") { scroller.show(\"top\", at: .Start) }
    } else {
      text(\"fallback show\")
    }
    if has scroll.clip_cross {
      scroll(across: true, clip_cross: false) { text(\"overhang\") }
    } else {
      scroll(across: true) { text(\"fallback clip_cross\") }
    }
    if has scroll.bars {
      scroll(bars: true) { text(\"bars\") }
      list([1], bars: true) { n => text(\"list bars\") }
    } else {
      text(\"fallback bars\")
    }
    if has scroll.inset {
      button(\"Inset\") { scroller.show(\"top\", at: .Start, inset: 48) }
    } else {
      text(\"fallback inset\")
    }
    if has Size.Least {
      text(\"narrow words\", width: .Least)
    } else {
      text(\"fallback least\")
    }
    if has edges {
      let area = edges()
      text(\"edges {area.top}\")
    } else {
      text(\"fallback edges\")
    }
    if has behind_bars {
      behind_bars { text(\"behind\") }
    } else {
      text(\"fallback behind\")
    }
    if has in_sight {
      column {
        in_sight()
        text(\"sight\")
      }
    } else {
      text(\"fallback in_sight\")
    }
    if has sized {
      sized(width: 120, height: 60) { width, height => text(\"sized {round(width)}\") }
    } else {
      text(\"fallback sized\")
    }
    if has clipped {
      box(width: 80, height: 40) {
        clipped(by: (width, height) => [.Move(0, 0), .Line(width, 0), .Line(width, height), .Close])
        text(\"clipped\")
      }
    } else {
      text(\"fallback clipped\")
    }
    if has shared.above {
      box(above_flights: true) { text(\"above\") }
    } else {
      box { text(\"fallback above\") }
    }
  }
}
fn main() { open(Home()) }
";
    s.write("main.drip", script);
    let out = s.release();
    assert!(
        out.contains("Over the air to build 1:")
            && !out.contains("The store needs")
            && out.contains("A new app for the store would bring the newer engine"),
        "{out}"
    );

    let short = old_list.short_name();
    let sent = List::decode(&s.read(&format!("release/sent/2-{short}.list"))).unwrap();
    assert!(lacks(&old_list, &sent).is_empty());
    let mod_bytes = s.read(&format!("release/server/files/{}", sent.files[0].name));
    let checked = module(&mod_bytes);
    assert_eq!(Can::lacks(&old_caps, &checked), Ok(()));
    // Every `else` text must be in the module, and none of the guarded capabilities.
    assert!(checked.texts.iter().any(|t| t == "fallback canvas"));
    assert!(checked.texts.iter().any(|t| t == "fallback blur"));
    assert!(checked.texts.iter().any(|t| t == "fallback least_width"));
    assert!(checked.texts.iter().any(|t| t == "fallback show"));
    assert!(checked.texts.iter().any(|t| t == "fallback clip_cross"));
    assert!(checked.texts.iter().any(|t| t == "fallback bars"));
    assert!(checked.texts.iter().any(|t| t == "fallback inset"));
    assert!(checked.texts.iter().any(|t| t == "fallback hold"));
    assert!(checked.texts.iter().any(|t| t == "fallback back"));
    assert!(checked.texts.iter().any(|t| t == "fallback turned"));
    assert!(checked.texts.iter().any(|t| t == "fallback slip"));
    assert!(checked.texts.iter().any(|t| t == "fallback stay"));
    assert!(checked.texts.iter().any(|t| t == "fallback least"));
    assert!(checked.texts.iter().any(|t| t == "fallback edges"));
    assert!(checked.texts.iter().any(|t| t == "fallback behind"));
    assert!(checked.texts.iter().any(|t| t == "fallback in_sight"));
    assert!(checked.texts.iter().any(|t| t == "fallback sized"));
    assert!(checked.texts.iter().any(|t| t == "fallback clipped"));
}

/// An app that lacks anything at all refuses a release that uses it, and only that.
#[test]
fn each_thing_that_an_engine_can_do_counts_alone() {
    let s = Sweep::new("each-alone");
    s.release();
    let build = s.build_list(1);
    for can in Can::all() {
        let feature = Feature {
            kind: Kind::Engine,
            name: can.key(),
        };
        let mut old = build.clone();
        assert!(old.features.remove(&feature).is_some(), "{feature:?}");
        let mut release = List::default();
        assert_eq!(lacks(&old, &release), []);
        release.features.insert(feature.clone(), Look::empty());
        assert_eq!(lacks(&old, &release), [Lack::Missing(feature)]);
        assert_eq!(lacks(&build, &release), []);
    }
    let engine = build.features.keys().filter(|it| it.kind == Kind::Engine);
    assert_eq!(engine.count(), Can::all().len());
}

/// A build with an older form of the modules needs an app from the store, once and in one sentence. The rest goes on as always: the numbers, what
/// is saved, updates for the next build, and `drip rollback`.
#[test]
fn a_project_goes_on_after_a_new_format() {
    let s = Sweep::new("drel-v1-compat");
    s.write(
        "main.drip",
        "saved count = 1\nscreen Home() { text(\"{count}\") }\nfn main() { open(Home()) }\n",
    );
    s.release();

    let mut old = s.build_list(1);
    let now_short = old.short_name();
    older_format(&mut old);
    let old_short = old.short_name();
    old.made_for = old_short.clone();
    let old_bytes = old.encode().unwrap();
    let mut sent = List::decode(&s.read(&format!("release/sent/1-{now_short}.list"))).unwrap();
    older_format(&mut sent);
    sent.made_for = old_short.clone();
    let sent = sent.encode().unwrap();

    let _ = std::fs::remove_file(s.0.join(format!("release/sent/1-{now_short}.list")));
    std::fs::write(s.0.join("release/builds/1.list"), &old_bytes).unwrap();
    std::fs::write(s.0.join("release/app/release.list"), &old_bytes).unwrap();
    std::fs::write(s.0.join(format!("release/sent/1-{old_short}.list")), &sent).unwrap();
    let old_native = format!("engine {}\n", "0".repeat(64));
    s.write("release/builds/1.native", &old_native);

    // 1. `drip built` reads the old folder cleanly and succeeds.
    let v1_app = drip_release::App {
        list: old.clone(),
        native: std::collections::BTreeMap::from([(
            "engine".into(),
            drip_engine::release::Name::read(&"0".repeat(64)).unwrap(),
        )]),
    };
    let mark = drip_release::mark(&v1_app);
    s.write("fake/libdrip.so", &mark);
    s.write("fake/classes.dex", &mark);
    let (ok, built_out) = s.drip(&[
        "built",
        "main.drip",
        "AndroidManifest.xml",
        "fake/libdrip.so",
        "fake/classes.dex",
    ]);
    assert!(ok, "drip built failed on old folder: {built_out}");

    // 2. Saved-value compatibility is still checked against the old list.
    s.write(
        "main.drip",
        "saved count = \"oops\"\nscreen Home() { text(count) }\nfn main() { open(Home()) }\n",
    );
    let (ok, bad_out) = s.drip(&["release", "main.drip", "AndroidManifest.xml", "--yes"]);
    assert!(
        !ok && bad_out.contains("saved main.count"),
        "expected saved type refusal against old list: {bad_out}"
    );

    // 3. Compatible release lists the old build 1 as store-only in one plain sentence and advances to build 2.
    s.write(
        "main.drip",
        "saved count = 1\nscreen Home() { text(\"v2 {count}\") }\nfn main() { open(Home()) }\n",
    );
    let out2 = s.release();
    assert!(
        out2.contains("Release 2, version 2.0")
            && out2.contains("Only with an app from the store for build 1:\n  an older Drip is inside, so only a new app from the store helps\n")
            && out2.contains("The store needs build 2:\n  an older Drip is inside, so only a new app from the store helps\n"),
        "unexpected release 2 output:\n{out2}"
    );
    assert_eq!(s.read("release/builds/1.list"), old_bytes);

    // 4. Follow-up release ships OTA to build 2 (2.1) while keeping build 1 store-only (one plain sentence).
    s.write(
        "main.drip",
        "saved count = 1\nscreen Home() { text(\"v3 {count}\") }\nfn main() { open(Home()) }\n",
    );
    let out3 = s.release();
    assert!(
        out3.contains("Release 3, version 2.1")
            && out3.contains("Only with an app from the store for build 1:\n  an older Drip is inside, so only a new app from the store helps\n")
            && out3.contains("Over the air to build 2:")
            && !out3.contains("The store needs"),
        "unexpected release 3 output:\n{out3}"
    );

    // 5. `drip rollback` succeeds cleanly while the old build 1 is still in `release/builds/`.
    let (ok, back_out) = s.drip(&[
        "rollback",
        "main.drip",
        "AndroidManifest.xml",
        "--to",
        "2.0",
        "--yes",
    ]);
    assert!(
        ok && back_out.contains("Over the air to build 2:"),
        "rollback failed with the old build 1 present:\n{back_out}"
    );
}
