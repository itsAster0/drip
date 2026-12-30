//! `capture("mark")`: marks, words and relative spots, size limits, private values, secret fields,
//! native views, concurrent captures, page switches, cancellation, and `has capture`.

use drip_code::border::{APP, Interpreter};
use drip_code::can::Can;
use drip_compiler::{Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::window::{Letters, Window};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

fn window_bytes(width: i32, height: i32, unit: f32, less_motion: bool) -> Vec<u8> {
    let mut out = vec![9u8];
    for size in [width, height] {
        out.extend(size.to_le_bytes());
    }
    out.extend(unit.to_le_bytes());
    out.extend(1.0f32.to_le_bytes());
    for zero in [0i32; 5] {
        out.extend(zero.to_le_bytes());
    }
    out.push(0); // dark
    out.push(u8::from(less_motion)); // less_motion
    out.push(0); // right_to_left
    out.extend(width.to_le_bytes());
    out
}

fn captured_event(token: u32, ok: bool, text: &str) -> Vec<u8> {
    let mut out = vec![26u8];
    out.extend(token.to_le_bytes());
    out.push(u8::from(ok));
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    out
}

struct Rig {
    live: Live<Vm>,
    said: Said,
    window: Window,
    used: Vec<String>,
}

impl Rig {
    fn start(sources: &[Source], unit: f32) -> Self {
        Self::start_with_motion(sources, unit, true)
    }

    fn start_with_motion(sources: &[Source], unit: f32, less_motion: bool) -> Self {
        let checked = check(sources);
        let files: Vec<(&str, &str)> = sources.iter().map(|it| (it.name, it.text)).collect();
        let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        assert!(shown.is_empty(), "{shown}");
        let app = checked.app.unwrap();
        let main = app.decls.iter().position(|it| it.name == "main").unwrap();
        let built = build_to_run(&app, &[main]).unwrap_or_else(|err| panic!("{err:?}"));
        if let Err(err) = &built.runs[0].func {
            panic!("{err:?}");
        }
        let used: Vec<String> = Can::used(&built.module)
            .into_iter()
            .map(|it| it.key())
            .collect();
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &window_bytes(400, 800, unit, less_motion))
            .unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        if let Some(call) = call {
            live.answer(&mut said, call, vec![]);
        }
        let mut rig = Rig {
            live,
            said,
            window: Window::default(),
            used,
        };
        rig.frame();
        rig
    }

    fn frame(&mut self) -> Vec<(u32, u32)> {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        self.window.screen.captures.clone()
    }

    fn press(&mut self, label: &str) {
        let tap = self
            .window
            .press(label, "", |node| self.live.views.parent(node))
            .unwrap_or_else(|| panic!("no button {label:?} in:\n{}", self.window.screen));
        self.live.deliver(&mut self.said, &tap).unwrap();
    }

    fn shows(&self, text: &str) -> bool {
        self.window.shows(text)
    }

    fn finish_capture(&mut self, token: u32, ok: bool, text: &str) {
        let bytes = captured_event(token, ok, text);
        self.live.deliver(&mut self.said, &bytes).unwrap();
        self.frame();
    }
}

#[test]
fn captures_marked_part_with_words_and_relative_spots() {
    let source = r#"
state result = "idle"
screen Home() {
  column(pad: 20, gap: 10) {
    column(mark: "ticket", pad: 8) {
      text("Flight 42")
      box(mark: "seat", width: 60, height: 24) {
        text("12A")
      }
    }
    button("Snap") {
      let shot = capture("ticket") else err {
        result = "err:{err.message}"
        return
      }
      let first_spot = if shot.spots.len >= 2 {
        "{shot.spots[1].mark}@{round(shot.spots[1].at.x)},{round(shot.spots[1].at.y)}"
      } else {
        "none"
      }
      result = "ok:{shot.words}|{first_spot}"
    }
    text(result)
  }
}
fn main() { go(Home()) }
"#;
    let mut rig = Rig::start(
        &[Source {
            name: "main",
            text: source,
            plugin: false,
        }],
        2.0,
    );
    assert!(rig.used.iter().any(|key| key == "screen.capture"));
    assert!(rig.used.iter().any(|key| key == "screen.captured"));

    rig.press("Snap");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    let (token, _node) = captures[0];

    rig.finish_capture(token, true, "/cache/stills/ticket.png");
    assert!(
        rig.shows("ok:Flight 42, 12A|seat@8,"),
        "screen:\n{}",
        rig.window.screen
    );
}

#[test]
fn refuses_missing_mark_oversized_private_secret_and_plugin_views() {
    let plugin = r#"
pub view MapBox(label: text) { phone("MapBox", label:) }
"#;
    let source = r#"
use maps

state secret_note: private text = "top secret"
state pin = ""
state outcome = "idle"

screen Home() {
  column(gap: 4) {
    box(mark: "safe", width: 80, height: 40) { text("Public") }
    box(mark: "priv", width: 80, height: 40) { text(secret_note) }
    box(mark: "secret_box", width: 100, height: 40) {
      input(pin, secret: true, hint: "PIN") { value => pin = value }
    }
    box(mark: "plugin_box", width: 80, height: 40) {
      maps.MapBox("here")
    }
    scroll(height: 20) {
      box(mark: "huge", width: 40, height: 4500) { text("Tall") }
    }
    button("Missing") {
      let shot = capture("nope") else err {
        outcome = "missing:{err.message}"
        return
      }
      outcome = "unexpected:{shot.words}"
    }
    button("Safe") {
      let shot = capture("safe") else err {
        outcome = "safe_err:{err.message}"
        return
      }
      outcome = "safe_ok:{shot.words}"
    }
    button("Priv") {
      let shot = capture("priv") else err {
        outcome = "priv:{err.message}"
        return
      }
      outcome = "unexpected:{shot.words}"
    }
    button("EmptySecret") {
      let shot = capture("secret_box") else err {
        outcome = "secret_err:{err.message}"
        return
      }
      outcome = "secret_empty_ok:{shot.words}"
    }
    button("FillPin") { pin = "1234" }
    button("FilledSecret") {
      let shot = capture("secret_box") else err {
        outcome = "secret_blocked:{err.message}"
        return
      }
      outcome = "unexpected:{shot.words}"
    }
    button("Plugin") {
      let shot = capture("plugin_box") else err {
        outcome = "plugin:{err.message}"
        return
      }
      outcome = "unexpected:{shot.words}"
    }
    button("Huge") {
      let shot = capture("huge") else err {
        outcome = "huge:{err.message}"
        return
      }
      outcome = "unexpected:{shot.words}"
    }
    text(outcome)
  }
}
fn main() { go(Home()) }
"#;
    let mut rig = Rig::start(
        &[
            Source {
                name: "maps",
                text: plugin,
                plugin: true,
            },
            Source {
                name: "main",
                text: source,
                plugin: false,
            },
        ],
        1.0,
    );

    // 1. Missing mark fails immediately without emitting change 39, logging, or echoing the mark.
    rig.said.0.clear();
    rig.press("Missing");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("missing:no part on the screen has that mark"),
        "{}",
        rig.window.screen
    );
    assert!(
        !rig.shows("nope"),
        "missing-mark error must not echo user mark:\n{}",
        rig.window.screen
    );
    assert!(
        rig.said.0.iter().all(|out| !matches!(out, Out::Log { .. })),
        "missing-mark error must never be logged: {:?}",
        rig.said.0
    );

    // 2. Private text OUTSIDE "safe" does not block capturing "safe".
    rig.press("Safe");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    rig.finish_capture(captures[0].0, true, "/cache/safe.png");
    assert!(rig.shows("safe_ok"), "{}", rig.window.screen);

    // 3. Private text INSIDE "priv" is refused by the engine.
    rig.press("Priv");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("priv:can't capture something that is private"),
        "{}",
        rig.window.screen
    );

    // 4. Empty secret field is allowed.
    rig.press("EmptySecret");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    rig.finish_capture(captures[0].0, true, "/cache/empty_pin.png");
    assert!(rig.shows("secret_empty_ok"), "{}", rig.window.screen);

    // 5. Non-empty secret field is refused by the engine.
    rig.press("FillPin");
    rig.frame();
    rig.press("FilledSecret");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("secret_blocked:can't capture a secret field"),
        "{}",
        rig.window.screen
    );

    // 6. Native plugin view inside marked box is refused by the engine.
    rig.press("Plugin");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("plugin:can't capture a native view"),
        "{}",
        rig.window.screen
    );

    // 7. Oversized part (> 4000 units) is refused by the engine.
    rig.press("Huge");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("huge:a picture is at most"),
        "{}",
        rig.window.screen
    );
}

#[test]
fn concurrent_captures_page_changes_and_cancellation_end_cleanly() {
    let source = r#"
state status = "idle"
screen Other() {
  text("Other page")
  text(status)
}
screen Home() {
  column(gap: 8) {
    box(mark: "first", width: 60, height: 40) { text("One") }
    box(mark: "second", width: 60, height: 40) { text("Two") }
    button("Both") {
      let first_shot, second_shot = together(capture("first"), capture("second")) else err {
        status = "err:{err.message}"
        return
      }
      status = "both:{first_shot.words}+{second_shot.words}"
    }
    button("LeaveDuring") {
      let shot = capture("first") else err {
        status = "left_err:{err.message}"
        return
      }
      status = "left_ok:{shot.words}"
    }
    button("GoOther") { go(Other()) }
    button("CancelMe") {
      let shot = timeout(100ms) { capture("first") } else {
        status = "cancelled"
        return
      }
      status = "unexpected:{shot.words}"
    }
    text(status)
  }
}
fn main() { go(Home()) }
"#;
    let mut rig = Rig::start(
        &[Source {
            name: "main",
            text: source,
            plugin: false,
        }],
        1.0,
    );

    // 1. Two concurrent captures get distinct tokens and resolve cleanly.
    rig.press("Both");
    let captures = rig.frame();
    assert_eq!(captures.len(), 2);
    assert_ne!(captures[0].0, captures[1].0);
    rig.finish_capture(captures[1].0, true, "/cache/second.png");
    rig.finish_capture(captures[0].0, true, "/cache/first.png");
    assert!(rig.shows("both:One+Two"), "{}", rig.window.screen);

    // 2. Cancelled capture (timeout) ignores late Event::Captured without crashing.
    rig.said.0.clear();
    rig.press("CancelMe");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    let wait_call = rig
        .said
        .0
        .iter()
        .find_map(|out| match out {
            Out::Start { call, effect, .. } if rig.live.vm.text(*effect) == "wait" => Some(*call),
            _ => None,
        })
        .expect("timeout started a wait");
    rig.live.answer(&mut rig.said, wait_call, vec![]);
    rig.frame();
    assert!(rig.shows("cancelled"), "{}", rig.window.screen);
    rig.finish_capture(captures[0].0, true, "/cache/late.png");
    assert!(rig.shows("cancelled"));

    // 3. Page switch while a capture is in flight still finishes cleanly.
    rig.press("LeaveDuring");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    rig.press("GoOther");
    rig.frame();
    assert!(rig.shows("Other page"));
    rig.finish_capture(
        captures[0].0,
        false,
        "the part left the screen before it could be captured",
    );
    assert!(
        rig.shows("left_err:the part left the screen"),
        "{}",
        rig.window.screen
    );
}

#[test]
fn plain_app_needs_no_capture_and_has_capture_works() {
    let plain = r#"
screen Home() { text("plain") }
fn main() { go(Home()) }
"#;
    let rig = Rig::start(
        &[Source {
            name: "main",
            text: plain,
            plugin: false,
        }],
        1.0,
    );
    assert!(!rig.used.iter().any(|key| key == "screen.capture"));
    assert!(!rig.used.iter().any(|key| key == "screen.captured"));

    let guarded = r#"
state note = "idle"
screen Home() {
  box(mark: "card", width: 50, height: 30) { text("Hi") }
  button("Try") {
    if has capture {
      let shot = capture("card") else { return }
      note = "done:{shot.words}"
    }
  }
  text(note)
}
fn main() { go(Home()) }
"#;
    let mut rig = Rig::start(
        &[Source {
            name: "main",
            text: guarded,
            plugin: false,
        }],
        1.0,
    );
    assert!(rig.used.iter().any(|key| key == "screen.capture"));
    rig.press("Try");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    rig.finish_capture(captures[0].0, true, "/cache/ok.png");
    assert!(rig.shows("done"));
}

#[test]
fn refuses_capture_when_private_text_with_exit_fade_is_still_leaving() {
    let source = r#"
state secret_note: private text = "top secret"
state show_direct = true
state show_wrapped = true
state outcome = "idle"

screen Home() {
  column(gap: 8) {
    box(mark: "direct", width: 120, height: 48) {
      text("Public")
      if show_direct { text(secret_note, exit: .Fade) }
    }
    box(mark: "wrapped", width: 120, height: 48) {
      text("Public")
      if show_wrapped {
        box(exit: .Fade) { text(secret_note) }
      }
    }
    button("HideAndSnapDirect") {
      show_direct = false
      let shot = capture("direct") else err {
        outcome = "direct_err:{err.message}"
        return
      }
      outcome = "direct_ok:{shot.words}"
    }
    button("SnapDirectAgain") {
      let shot = capture("direct") else err {
        outcome = "direct_again_err:{err.message}"
        return
      }
      outcome = "direct_again_ok:{shot.words}"
    }
    button("HideAndSnapWrapped") {
      show_wrapped = false
      let shot = capture("wrapped") else err {
        outcome = "wrapped_err:{err.message}"
        return
      }
      outcome = "wrapped_ok:{shot.words}"
    }
    text(outcome)
  }
}
fn main() { go(Home()) }
"#;
    let mut rig = Rig::start_with_motion(
        &[Source {
            name: "main",
            text: source,
            plugin: false,
        }],
        1.0,
        false,
    );

    // 1. Removing a private text with `exit: .Fade` and capturing in the SAME event must be refused.
    rig.press("HideAndSnapDirect");
    assert!(
        rig.frame().is_empty(),
        "must not send change 39 while private text is still fading out"
    );
    rig.frame();
    assert!(
        rig.shows("direct_err:can't capture something that is private"),
        "{}",
        rig.window.screen
    );

    // 2. While the exit fade is still running on a later tick, capture is still refused.
    rig.live.tick(&mut rig.said, 1_050);
    rig.press("SnapDirectAgain");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("direct_again_err:can't capture something that is private"),
        "{}",
        rig.window.screen
    );

    // 3. Removing a box with `exit: .Fade` that wraps a private text and capturing in the same event is also refused.
    rig.press("HideAndSnapWrapped");
    assert!(rig.frame().is_empty());
    rig.frame();
    assert!(
        rig.shows("wrapped_err:can't capture something that is private"),
        "{}",
        rig.window.screen
    );

    // 4. Once the exit animation finishes and the renderer drops the private text, capture succeeds.
    rig.live.tick(&mut rig.said, 2_500);
    rig.frame();
    rig.press("SnapDirectAgain");
    let captures = rig.frame();
    assert_eq!(captures.len(), 1);
    rig.finish_capture(captures[0].0, true, "/cache/after_exit.png");
    assert!(rig.shows("direct_again_ok:Public"), "{}", rig.window.screen);
}
