//! Older-engine compatibility sweep: simulates an older build by removing capabilities from both
//! the build `List` and `EngineCaps`, verifying that compatible scripts ship over the air,
//! incompatible scripts are refused at both `List` (`lacks`/`accept`) and module load (`check_module`),
//! and `has` fallbacks strip dead branches cleanly.

use drip_code::caps::{LOOK_SHADER_FILL, look_id, parse_language_caps, when_bit};
use drip_code::{Module, Op, check, decode};
use drip_engine::capabilities::EngineCaps;
use drip_engine::release::{Feature, Kind, Lack, List, Look, Signer, accept, lacks};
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
        assert!(s.drip(&["keys", "main.drip"]).0);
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

fn strip_file_locs(line: &str) -> String {
    // Strip `(file.drip:12:5)` so we can assert no raw IDs, opcodes, or digests appear in the sentence.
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
    let mut old_caps = EngineCaps::current();
    for feat in [
        Feature {
            kind: Kind::Op,
            name: "SortL".into(),
        },
        Feature {
            kind: Kind::Look,
            name: "blur".into(),
        },
        Feature {
            kind: Kind::Look,
            name: "least_width".into(),
        },
        Feature {
            kind: Kind::Look,
            name: "when.less_motion".into(),
        },
        Feature {
            kind: Kind::Setting,
            name: "display width".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.canvas".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.shapes".into(),
        },
    ] {
        old_list.features.remove(&feat);
    }
    s.write_build_list(1, &old_list);
    s.write(
        "release/builds/1.native",
        &format!("engine {}\n", "0".repeat(64)),
    );

    old_caps.ops[Op::SortL as usize] = false;
    old_caps.looks.remove(&look_id("blur").unwrap());
    old_caps.whens &= !(1u64 << when_bit("less_motion").unwrap());
    old_caps.settings.remove(&11);
    for cap in [
        "look:blur",
        "when:less_motion",
        "setting:display width",
        "draw.canvas",
        "draw.shapes",
    ] {
        old_caps.caps.remove(cap);
    }

    // Update the app without using any of those removed capabilities.
    s.write(
        "main.drip",
        "screen Home() {\n  column(pad: 12) {\n    text(\"v2\")\n  }\n}\nfn main() { open(Home()) }\n",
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
    let checked = check(decode(&bytes).unwrap()).unwrap();
    assert!(old_caps.check_module(&checked).is_ok());
}

#[test]
fn incompatible_scripts_refused_by_list_and_by_module_load() {
    struct Case {
        name: &'static str,
        app_drip: Option<&'static str>,
        main_drip: &'static str,
        expect_reason: &'static str,
        expect_loc: bool,
        mutate_list: fn(&mut List),
        mutate_caps: fn(&mut EngineCaps),
    }

    let cases = [
        Case {
            name: "missing-op",
            app_drip: None,
            main_drip: "screen Home() {\n  let items = [3, 1, 2].sort()\n  text(\"{items.len}\")\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the instruction SortL is missing",
            expect_loc: true,
            mutate_list: |l| {
                l.features.remove(&Feature {
                    kind: Kind::Op,
                    name: "SortL".into(),
                });
            },
            mutate_caps: |c| {
                c.ops[Op::SortL as usize] = false;
            },
        },
        Case {
            name: "missing-look",
            app_drip: None,
            main_drip: "screen Home() {\n  box(blur: 8) { text(\"v2\") }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the look blur is missing",
            expect_loc: true,
            mutate_list: |l| {
                l.features.remove(&Feature {
                    kind: Kind::Look,
                    name: "blur".into(),
                });
            },
            mutate_caps: |c| {
                c.looks.remove(&look_id("blur").unwrap());
                c.caps.remove("look:blur");
            },
        },
        Case {
            name: "missing-when",
            app_drip: None,
            main_drip: "look box {\n  less_motion { opacity: 0.5 }\n}\nscreen Home() { box { text(\"v2\") } }\nfn main() { open(Home()) }\n",
            expect_reason: "the look when.less_motion is missing",
            expect_loc: true,
            mutate_list: |l| {
                l.features.remove(&Feature {
                    kind: Kind::Look,
                    name: "when.less_motion".into(),
                });
            },
            mutate_caps: |c| {
                c.whens &= !(1u64 << when_bit("less_motion").unwrap());
                c.caps.remove("when:less_motion");
            },
        },
        Case {
            name: "missing-setting",
            app_drip: Some("display width 412\n"),
            main_drip: "screen Home() { text(\"v2\") }\nfn main() { open(Home()) }\n",
            expect_reason: "the setting display width is missing",
            expect_loc: false,
            mutate_list: |l| {
                l.features.remove(&Feature {
                    kind: Kind::Setting,
                    name: "display width".into(),
                });
            },
            mutate_caps: |c| {
                c.settings.remove(&11);
                c.caps.remove("setting:display width");
            },
        },
        Case {
            name: "missing-effect",
            app_drip: None,
            main_drip: "screen Home() {\n  canvas(\"Dot\", width: 40, height: 40) { w, h => [circle(w / 2, h / 2, 10, fill: #2563EB)] }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the effect draw.canvas is missing",
            expect_loc: true,
            mutate_list: |l| {
                l.features.remove(&Feature {
                    kind: Kind::Effect,
                    name: "draw.canvas".into(),
                });
            },
            mutate_caps: |c| {
                c.caps.remove("draw.canvas");
            },
        },
        Case {
            name: "bumped-meaning",
            app_drip: None,
            main_drip: "screen Home() {\n  box(pad: 12) { text(\"v2\") }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the look pad works differently",
            expect_loc: true,
            mutate_list: |l| {
                l.features
                    .get_mut(&Feature {
                        kind: Kind::Look,
                        name: "pad".into(),
                    })
                    .unwrap()
                    .digest ^= 1;
            },
            mutate_caps: |c| {
                *c.caps.get_mut("look:pad").unwrap() ^= 1;
            },
        },
        Case {
            name: "changed-record-shape",
            app_drip: None,
            main_drip: "screen Home() {\n  box(font: font(\"Sans\", 16)) { text(\"v2\") }\n}\nfn main() { open(Home()) }\n",
            expect_reason: "the look font works differently",
            expect_loc: true,
            mutate_list: |l| {
                l.features
                    .get_mut(&Feature {
                        kind: Kind::Look,
                        name: "font".into(),
                    })
                    .unwrap()
                    .digest ^= 1;
            },
            mutate_caps: |c| {
                *c.caps.get_mut("look:font").unwrap() ^= 1;
            },
        },
    ];

    for case in cases {
        let s = Sweep::new(case.name);
        s.release();
        let mut old_list = s.build_list(1);
        (case.mutate_list)(&mut old_list);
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
            "{}: error must not contain raw numbers or digests: {reason_line}",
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

        // Even bypassing `List`, module load (`check_module`) refuses the new module on the older engine.
        let mod_bytes = s.read(&format!("release/app/files/{}", new_rel.files[0].name));
        let checked = check(decode(&mod_bytes).unwrap()).unwrap();
        let mut old_caps = EngineCaps::current();
        (case.mutate_caps)(&mut old_caps);
        let err = old_caps
            .check_module(&checked)
            .expect_err(&format!("{}: check_module must refuse", case.name));
        assert!(
            !err.chars().any(|c| c.is_ascii_digit()),
            "{}: load error must contain no numbers/digests: {err}",
            case.name
        );
    }
}

#[test]
fn has_fallbacks_ship_ota_for_all_engine_capabilities() {
    let s = Sweep::new("has-all");
    s.release();

    // Remove all 8 `has`-guardable engine capabilities from build 1 and `EngineCaps`.
    let mut old_list = s.build_list(1);
    let mut old_caps = EngineCaps::current();
    for feat in [
        Feature {
            kind: Kind::Effect,
            name: "draw.canvas".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.shapes".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.labels".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.anchors".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.arranged".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.placed".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "shader.def".into(),
        },
        Feature {
            kind: Kind::Look,
            name: "shader_fill".into(),
        },
        Feature {
            kind: Kind::Look,
            name: "blur".into(),
        },
        Feature {
            kind: Kind::Look,
            name: "least_width".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "display.size".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "on.past".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.hold".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "on.back".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "on.turned".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "draw.slip".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "slip.show".into(),
        },
        Feature {
            kind: Kind::Effect,
            name: "scroll.show".into(),
        },
    ] {
        old_list.features.remove(&feat);
    }
    s.write_build_list(1, &old_list);

    old_caps.looks.remove(&look_id("blur").unwrap());
    old_caps.looks.remove(&look_id("least_width").unwrap());
    old_caps.looks.remove(&LOOK_SHADER_FILL);
    for cap in [
        "draw.canvas",
        "draw.shapes",
        "draw.labels",
        "draw.anchors",
        "draw.arranged",
        "draw.placed",
        "shader.def",
        "look:shader_fill",
        "look:blur",
        "look:least_width",
        "display.size",
        "on.past",
        "draw.hold",
        "on.back",
        "on.turned",
        "draw.slip",
        "slip.show",
        "scroll.show",
    ] {
        old_caps.caps.remove(cap);
    }

    let script = "\
fn tint(u: num, v: num, base: Color) -> Color { base }
fn pack(area: Area) -> Placed { Placed { size: area.room ?? 0.0, parts: [] } }

view Slipping() {
  let away = slip(74)
  box(move_down: away.y) { text(\"bar\") }
  button(\"Show\") { away.show() }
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
    let checked = check(decode(&mod_bytes).unwrap()).unwrap();
    assert!(old_caps.check_module(&checked).is_ok());
    // Every `else` text must be in the module, and none of the guarded capabilities.
    assert!(checked.texts.iter().any(|t| t == "fallback canvas"));
    assert!(checked.texts.iter().any(|t| t == "fallback blur"));
    assert!(checked.texts.iter().any(|t| t == "fallback least_width"));
    assert!(checked.texts.iter().any(|t| t == "fallback show"));
    assert!(checked.texts.iter().any(|t| t == "fallback hold"));
    assert!(checked.texts.iter().any(|t| t == "fallback back"));
    assert!(checked.texts.iter().any(|t| t == "fallback turned"));
    assert!(checked.texts.iter().any(|t| t == "fallback slip"));
}

/// One source for every engine capability's shape: changing a default value in `language.drip`
/// changes the single digest used by both `List` and `needs`, and for every capability in
/// `ENGINE_CAPS`, flipping its digest causes `List` (`lacks`/`accept`) to refuse if and only if
/// module load (`EngineCaps::check_module`) refuses.
#[test]
fn every_capability_digest_refuses_list_iff_load_refuses() {
    // 1. Concrete example: changing a built-in view's default input value changes its digest.
    let lang = include_str!("../../drip-compiler/src/language.drip");
    let base_caps = parse_language_caps(lang);
    let mutated_lang = lang.replacen(
        "pub view text(value: private text, bold: bool = false) { }",
        "pub view text(value: private text, bold: bool = true) { }",
        1,
    );
    assert_ne!(
        lang, mutated_lang,
        "expected view text signature in language.drip"
    );
    let mutated_caps = parse_language_caps(&mutated_lang);
    assert_ne!(
        base_caps.digests["draw.text"], mutated_caps.digests["draw.text"],
        "changing a built-in view default must change its digest"
    );

    // 2. Exhaustive check over every capability in EngineCaps::current().
    let s = Sweep::new("digest-iff");
    s.release();
    let build_list = s.build_list(1);
    let current_caps = EngineCaps::current();
    assert!(!current_caps.caps.is_empty());

    // Build a clean map from `ENGINE_CAPS` key -> `List` Feature, asserting exact digest equality.
    let mut mapped_features = std::collections::BTreeSet::new();
    for (cap_key, &digest) in &current_caps.caps {
        assert_ne!(
            digest, 0,
            "engine capability `{cap_key}` digest must be non-zero"
        );
        let feature = if let Some(look) = cap_key.strip_prefix("look:") {
            Feature {
                kind: Kind::Look,
                name: look.into(),
            }
        } else if let Some(when) = cap_key.strip_prefix("when:") {
            Feature {
                kind: Kind::Look,
                name: format!("when.{when}"),
            }
        } else if let Some(setting) = cap_key.strip_prefix("setting:") {
            Feature {
                kind: Kind::Setting,
                name: setting.into(),
            }
        } else {
            let matches: Vec<&Feature> = build_list
                .features
                .keys()
                .filter(|f| {
                    f.name == *cap_key && matches!(f.kind, Kind::Effect | Kind::Tell | Kind::Event)
                })
                .collect();
            assert_eq!(
                matches.len(),
                1,
                "expected exactly one List feature for `{cap_key}`, got {matches:?}"
            );
            matches[0].clone()
        };
        let list_look = build_list
            .features
            .get(&feature)
            .unwrap_or_else(|| panic!("build List missing feature {feature:?} for `{cap_key}`"));
        assert_eq!(
            list_look.digest, digest,
            "build List digest disagrees with ENGINE_CAPS for `{cap_key}`"
        );
        mapped_features.insert(feature.clone());

        // Construct an older build + EngineCaps with a changed digest for this capability.
        let mut old_list = build_list.clone();
        old_list.features.get_mut(&feature).unwrap().digest = digest ^ 1;
        old_list.made_for = old_list.short_name();
        let mut old_caps = current_caps.clone();
        *old_caps.caps.get_mut(cap_key).unwrap() = digest ^ 1;

        // Case A: release & module USE this capability -> both refuse on old, both accept on current.
        let mut rel_used = List {
            app: build_list.app.clone(),
            number: 2,
            made_for: old_list.made_for.clone(),
            key: build_list.key.clone(),
            ..List::default()
        };
        rel_used
            .features
            .insert(feature.clone(), Look::with_digest(digest));
        let mut mod_used = Module::default();
        mod_used.needs.caps.push((cap_key.clone(), digest));
        let checked_used = check(mod_used).unwrap();

        let list_refuses_old = !lacks(&old_list, &rel_used).is_empty()
            || accept(
                &old_list,
                &old_list,
                &old_list.key,
                Signer::First,
                &rel_used,
            )
            .is_err();
        let load_refuses_old = old_caps.check_module(&checked_used).is_err();
        assert!(
            list_refuses_old && load_refuses_old,
            "`{cap_key}` used with changed digest: list_refuses={list_refuses_old}, load_refuses={load_refuses_old}"
        );

        let mut rel_used_cur = rel_used.clone();
        rel_used_cur.made_for = build_list.short_name();
        let mut cur_build = build_list.clone();
        cur_build.made_for = cur_build.short_name();
        let list_refuses_cur = !lacks(&cur_build, &rel_used_cur).is_empty()
            || accept(
                &cur_build,
                &cur_build,
                &cur_build.key,
                Signer::First,
                &rel_used_cur,
            )
            .is_err();
        let load_refuses_cur = current_caps.check_module(&checked_used).is_err();
        assert!(
            !list_refuses_cur && !load_refuses_cur,
            "`{cap_key}` used with matching digest: list_refuses={list_refuses_cur}, load_refuses={load_refuses_cur}"
        );

        // Case B: release & module DO NOT use this capability -> neither refuses even with changed digest.
        let rel_unused = List {
            app: build_list.app.clone(),
            number: 2,
            made_for: old_list.made_for.clone(),
            key: build_list.key.clone(),
            ..List::default()
        };
        let checked_unused = check(Module::default()).unwrap();
        let list_refuses_unused = !lacks(&old_list, &rel_unused).is_empty()
            || accept(
                &old_list,
                &old_list,
                &old_list.key,
                Signer::First,
                &rel_unused,
            )
            .is_err();
        let load_refuses_unused = old_caps.check_module(&checked_unused).is_err();
        assert!(
            !list_refuses_unused && !load_refuses_unused,
            "`{cap_key}` unused with changed digest: list_refuses={list_refuses_unused}, load_refuses={load_refuses_unused}"
        );
    }

    // Reverse check: every digested feature in build_list was covered by ENGINE_CAPS.
    let digested_in_list: std::collections::BTreeSet<Feature> = build_list
        .features
        .iter()
        .filter(|(_, look)| look.digest != 0)
        .map(|(f, _)| f.clone())
        .collect();
    assert_eq!(
        digested_in_list, mapped_features,
        "build List and ENGINE_CAPS disagree on the set of digested engine capabilities"
    );
}

/// A project whose `release/` folder was written in `DREL` v1 (module format 17) continues
/// cleanly across `drip built`, `drip release` (old build listed as store-only in one plain
/// sentence, build numbers advance 1 -> 2, saved-value checks still apply, follow-up OTA works),
/// and `drip rollback`.
#[test]
fn project_with_drel_v1_releases_continues_cleanly() {
    let s = Sweep::new("drel-v1-compat");
    s.write(
        "main.drip",
        "saved count = 1\nscreen Home() { text(\"{count}\") }\nfn main() { open(Home()) }\n",
    );
    s.release();

    // Rewrite release 1 and build 1 into authentic DREL v1 bytes (Kind::Code("17"), no digests,
    // no Kind::Op/Look/Setting entries) as written by the version before.
    let v2_b1 = s.build_list(1);
    let old_v2_short = v2_b1.short_name();
    let mut v1_b1 = v2_b1.clone();
    v1_b1
        .features
        .retain(|f, _| !matches!(f.kind, Kind::Code | Kind::Op | Kind::Look | Kind::Setting));
    for look in v1_b1.features.values_mut() {
        look.digest = 0;
    }
    v1_b1.features.insert(
        Feature {
            kind: Kind::Code,
            name: "17".into(),
        },
        Look::empty(),
    );
    let v1_short = v1_b1.short_name();
    v1_b1.made_for = v1_short.clone();
    let v1_b1_bytes = v1_b1.encode_v1().unwrap();
    assert_eq!(&v1_b1_bytes[..8], b"DREL\x01\0\0\0");

    let mut v1_sent1 =
        List::decode(&s.read(&format!("release/sent/1-{old_v2_short}.list"))).unwrap();
    v1_sent1
        .features
        .retain(|f, _| !matches!(f.kind, Kind::Code | Kind::Op | Kind::Look | Kind::Setting));
    for look in v1_sent1.features.values_mut() {
        look.digest = 0;
    }
    v1_sent1.features.insert(
        Feature {
            kind: Kind::Code,
            name: "17".into(),
        },
        Look::empty(),
    );
    v1_sent1.made_for = v1_short.clone();
    let v1_sent1_bytes = v1_sent1.encode_v1().unwrap();
    assert_eq!(&v1_sent1_bytes[..8], b"DREL\x01\0\0\0");

    let _ = std::fs::remove_file(s.0.join(format!("release/sent/1-{old_v2_short}.list")));
    std::fs::write(s.0.join("release/builds/1.list"), &v1_b1_bytes).unwrap();
    std::fs::write(s.0.join("release/app/release.list"), &v1_b1_bytes).unwrap();
    std::fs::write(
        s.0.join(format!("release/sent/1-{v1_short}.list")),
        &v1_sent1_bytes,
    )
    .unwrap();
    let old_native = format!("engine {}\n", "0".repeat(64));
    s.write("release/builds/1.native", &old_native);

    // 1. `drip built` reads the DREL v1 folder cleanly and succeeds.
    let v1_app = drip_release::App {
        list: v1_b1.clone(),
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
    assert!(ok, "drip built failed on DREL v1 folder: {built_out}");

    // 2. Saved-value compatibility is still checked against the DREL v1 list.
    s.write(
        "main.drip",
        "saved count = \"oops\"\nscreen Home() { text(count) }\nfn main() { open(Home()) }\n",
    );
    let (ok, bad_out) = s.drip(&["release", "main.drip", "AndroidManifest.xml", "--yes"]);
    assert!(
        !ok && bad_out.contains("saved main.count"),
        "expected saved type refusal against v1 list: {bad_out}"
    );

    // 3. Compatible release lists old v1 build 1 as store-only in one plain sentence and advances to build 2.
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
    // Build 1's v1 file on disk stays untouched, and build 2 is written as DREL v2.
    assert_eq!(&s.read("release/builds/1.list")[..8], b"DREL\x01\0\0\0");
    assert_eq!(&s.read("release/builds/2.list")[..8], b"DREL\x02\0\0\0");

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

    // 5. `drip rollback` succeeds cleanly while v1 build 1 is still in `release/builds/`.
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
        "rollback failed with v1 build 1 present:\n{back_out}"
    );
}
