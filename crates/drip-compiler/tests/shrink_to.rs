//! Tests for `shrink_to` in looks: compiler W11 checks, engine binary-search shrinking (at most 6 sizes), caching and resizing.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Measure, Style};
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

/// Wraps `Letters` and counts how many times `measure` was called.
#[derive(Default)]
struct CountingLetters {
    calls: usize,
}

impl Measure for CountingLetters {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        self.calls += 1;
        Letters.measure(questions)
    }
}

fn check_out(text: &str) -> (String, String) {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let files = [("main", text)];
    let checked = check(&sources);
    let errors = checked
        .errors
        .iter()
        .filter(|it| !it.warning)
        .map(|it| it.show_in(&files))
        .collect();
    let warnings = checked
        .errors
        .iter()
        .filter(|it| it.warning)
        .map(|it| it.show_in(&files))
        .collect();
    (errors, warnings)
}

fn window_event(width: i32, height: i32) -> Vec<u8> {
    let mut bytes = vec![9];
    for number in [width, height] {
        bytes.extend(number.to_le_bytes());
    }
    for number in [1.0f32, 1.0f32] {
        bytes.extend(number.to_bits().to_le_bytes());
    }
    bytes.extend([0; 5 * 4]);
    bytes.extend([0, 1, 0]);
    bytes.extend(0i32.to_le_bytes());
    bytes
}

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
    measure: CountingLetters,
}

impl Phone {
    fn open(text: &str, width: i32) -> Phone {
        let sources = [Source {
            name: "main",
            text,
            plugin: false,
        }];
        let files = [("main", text)];
        let checked = check(&sources);
        let app = checked.app.unwrap_or_else(|| {
            let errors: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
            panic!("{errors}")
        });
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]).unwrap();
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &window_event(width, 800)).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let call = said.0.iter().find_map(|out| match out {
            Out::Start { call, .. } => Some(*call),
            _ => None,
        });
        live.answer(&mut said, call.unwrap(), vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
            measure: CountingLetters::default(),
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self
            .live
            .present(&mut self.said, &mut self.measure)
            .unwrap();
        self.window.apply(&bytes).unwrap();
    }

    fn text_style(&self, want: &str) -> Style {
        self.window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Text(paragraph))
                | Some(Content::Counting {
                    words: paragraph, ..
                }) => paragraph
                    .pieces
                    .iter()
                    .find(|piece| piece.text == want)
                    .map(|piece| piece.style.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no text {want:?} on screen"))
    }
}

#[test]
fn shrink_to_warns_without_lines_or_fixed_height_and_builds_with_guard() {
    let bad = r#"
view V() {
  text("Unbounded", shrink_to: 12)
  text("FillHeight", height: .fill, shrink_to: 12)
  box(shrink_to: 12) { text("InBox") }
}
"#;
    let (errors, warnings) = check_out(bad);
    assert!(errors.is_empty(), "{errors}");
    assert!(
        warnings.contains("`shrink_to` on `text` does nothing without `lines` or a fixed `height`"),
        "{warnings}"
    );
    assert!(
        warnings.contains("`shrink_to`") && warnings.contains("`box`"),
        "{warnings}"
    );

    let good = r#"
look text.fit { shrink_to: 12 }
view V() {
  if has look.shrink_to {
    text("One line", lines: 1, shrink_to: 12)
    text("Fixed height", height: 40, shrink_to: 12)
    text("From named look", .fit, lines: 2)
    button("Go", lines: 1, shrink_to: 10) { }
    paragraph(lines: 2, shrink_to: 10) { text("Hi") }
  }
}
"#;
    let (errors, warnings) = check_out(good);
    assert!(errors.is_empty(), "{errors}");
    assert!(warnings.is_empty(), "{warnings}");
}

#[test]
fn shrink_to_fits_lines_and_fixed_height_caps_at_six_tries_and_caches() {
    let app = r#"
screen Home() {
  state bump = 0
  column(pad: 0, align: .Start) {
    text("Short", width: 200, font: font("Sans", 24), lines: 1, shrink_to: 10)
    text("Twenty characters!!", width: 140, font: font("Sans", 24), lines: 1, shrink_to: 10)
    text("This sentence is way too long to ever fit on one line even at minimum size", width: 100, font: font("Sans", 24), lines: 1, shrink_to: 10)
    text("Tall fixed height box text", width: 100, height: 30, font: font("Sans", 24), shrink_to: 10)
    button("Bump {bump}", width: 100, lines: 1, font: font("Sans", 24), shrink_to: 10) { bump += 1 }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::open(app, 400);

    // 1. Short text fits at 24 without shrinking.
    let short = phone.text_style("Short");
    assert!((short.size - 24.0).abs() < 1e-3, "got {}", short.size);

    // 2. "Twenty characters!!" (19 chars): at 24px -> 19 * 12 = 228 > 140; at 14px -> 19 * 7 = 133 <= 140.
    // Should shrink strictly between 10 and 24.
    let middle = phone.text_style("Twenty characters!!");
    assert!(
        middle.size > 10.5 && middle.size < 20.0,
        "expected shrunk size between 10.5 and 20, got {}",
        middle.size
    );

    // 3. Very long text clamps at shrink_to = 10.
    let clamped = phone
        .text_style("This sentence is way too long to ever fit on one line even at minimum size");
    assert!(
        (clamped.size - 10.0).abs() < 1e-3,
        "expected clamped at 10, got {}",
        clamped.size
    );

    // 4. Fixed height 30: at 24px line height is 30 and wraps to 3 lines (90px) > 30px; shrinks toward 10.
    let fixed = phone.text_style("Tall fixed height box text");
    assert!(
        fixed.size < 24.0 && fixed.size >= 10.0,
        "got {}",
        fixed.size
    );

    // Total measure calls on initial layout: 1 (natural) + at most 1 (check 1.0) + 6 (smaller sizes) = 8.
    assert!(
        phone.measure.calls <= 8,
        "too many measure calls: {}",
        phone.measure.calls
    );

    // Redrawing at the same width asks `measure` nothing again (everything is cached).
    let before = phone.measure.calls;
    phone
        .live
        .deliver(&mut phone.said, &window_event(400, 800))
        .unwrap();
    phone.draw();
    assert_eq!(
        phone.measure.calls, before,
        "cached redraw must not call measure"
    );

    // Widening the window lets a text grow back to full size.
    let grow_app = r#"
screen Home() {
  column(pad: 0) {
    text("Twenty characters!!", width: .fill, font: font("Sans", 24), lines: 1, shrink_to: 10)
  }
}

fn main() { open(Home()) }
"#;
    let mut wide = Phone::open(grow_app, 140);
    let narrow_size = wide.text_style("Twenty characters!!").size;
    assert!(narrow_size < 20.0, "narrow_size={narrow_size}");

    wide.live
        .deliver(&mut wide.said, &window_event(400, 800))
        .unwrap();
    wide.draw();
    let wide_size = wide.text_style("Twenty characters!!").size;
    assert!(
        (wide_size - 24.0).abs() < 1e-3,
        "should grow back to 24 when widened, got {wide_size}"
    );
}
