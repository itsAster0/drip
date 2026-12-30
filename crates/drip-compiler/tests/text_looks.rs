//! Tests for letter looks: `slanted`, `underline`, `strike` and `even_digits`.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Style};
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

struct Phone {
    live: Live<Vm>,
    window: Window,
    said: Said,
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

fn window_event(dark: bool) -> Vec<u8> {
    let mut bytes = vec![9];
    for number in [400i32, 800i32] {
        bytes.extend(number.to_le_bytes());
    }
    for number in [1.0f32, 1.0f32] {
        bytes.extend(number.to_bits().to_le_bytes());
    }
    bytes.extend([0; 5 * 4]);
    bytes.extend([u8::from(dark), 1, 0]);
    bytes.extend(0i32.to_le_bytes());
    bytes
}

impl Phone {
    fn open(text: &str, dark: bool) -> Phone {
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
        live.deliver(&mut said, &window_event(dark)).unwrap();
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
        };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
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

    fn input_style(&self, hint: &str) -> Style {
        self.window
            .screen
            .nodes
            .values()
            .find_map(|node| match &node.content {
                Some(Content::Input(input)) if input.hint == hint => Some(input.style.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no input {hint:?} on screen"))
    }
}

#[test]
fn letter_looks_apply_inherit_override_and_follow_states() {
    let app = r#"
theme Base {
  fonts {
    body: font("Sans", 16)
    italic_font: font("Sans", 16, slanted: true)
  }
}

look text.mood {
  dark { slanted: true  underline: true }
  selected { strike: true }
}

screen Home() {
  state draft = ""
  state on = true
  column(pad: 8) {
    text("Direct", slanted: true, underline: true, strike: true, even_digits: true)
    text("Upright", font: .italic_font, slanted: false)
    column(slanted: true, underline: true, strike: true, even_digits: true) {
      text("Inherited")
      text("Cleared", slanted: false, underline: false, strike: false, even_digits: false)
      button("Action") { }
      counting(42)
      link("LinkInherited") { }
      input(draft, hint: "InheritedInput") { next => draft = next }
    }
    paragraph(slanted: true, even_digits: true) {
      text("ParaInherited")
      text("ParaStrike", strike: true, slanted: false)
      link("ParaLink", strike: true) { }
      link("ParaNoUnderline", underline: false) { }
    }
    input(draft, hint: "DirectInput", slanted: true, even_digits: true) { next => draft = next }
    box {
      says(.Tab, on: on)
      text("MoodText", .mood)
    }
    text("CondText", strike: if on { true } else { false })
  }
}

fn main() { open(Home()) }
"#;
    let light = Phone::open(app, false);

    let direct = light.text_style("Direct");
    assert!(direct.slanted);
    assert_eq!(
        direct.lines,
        Style::UNDERLINE | Style::STRIKE | Style::SAME_WIDTH
    );

    let upright = light.text_style("Upright");
    assert!(!upright.slanted);
    assert_eq!(upright.lines, 0);

    let inherited = light.text_style("Inherited");
    assert!(inherited.slanted);
    assert_eq!(
        inherited.lines,
        Style::UNDERLINE | Style::STRIKE | Style::SAME_WIDTH
    );

    let cleared = light.text_style("Cleared");
    assert!(!cleared.slanted);
    assert_eq!(cleared.lines, 0);

    let button = light.text_style("Action");
    assert!(button.slanted);
    assert_eq!(
        button.lines,
        Style::UNDERLINE | Style::STRIKE | Style::SAME_WIDTH
    );

    let count = light.text_style("42");
    assert!(count.slanted);
    assert_eq!(
        count.lines,
        Style::UNDERLINE | Style::STRIKE | Style::SAME_WIDTH
    );

    let link_inherited = light.text_style("LinkInherited");
    assert!(link_inherited.slanted);
    assert_eq!(
        link_inherited.lines,
        Style::UNDERLINE | Style::STRIKE | Style::SAME_WIDTH
    );

    // Input inherits slanted and even_digits, never underline or strike.
    let input_inherited = light.input_style("InheritedInput");
    assert!(input_inherited.slanted);
    assert_eq!(input_inherited.lines, Style::SAME_WIDTH);

    let input_direct = light.input_style("DirectInput");
    assert!(input_direct.slanted);
    assert_eq!(input_direct.lines, Style::SAME_WIDTH);

    let paragraph_inherited = light.text_style("ParaInherited");
    assert!(paragraph_inherited.slanted);
    assert_eq!(paragraph_inherited.lines, Style::SAME_WIDTH);

    let paragraph_strike = light.text_style("ParaStrike");
    assert!(!paragraph_strike.slanted);
    assert_eq!(paragraph_strike.lines, Style::STRIKE | Style::SAME_WIDTH);

    let paragraph_link = light.text_style("ParaLink");
    assert!(paragraph_link.slanted);
    assert_eq!(
        paragraph_link.lines,
        Style::UNDERLINE | Style::STRIKE | Style::SAME_WIDTH
    );

    let paragraph_no_underline = light.text_style("ParaNoUnderline");
    assert!(paragraph_no_underline.slanted);
    assert_eq!(paragraph_no_underline.lines, Style::SAME_WIDTH);

    // Light + selected: strike only.
    let mood_light = light.text_style("MoodText");
    assert!(!mood_light.slanted);
    assert_eq!(mood_light.lines, Style::STRIKE);

    let chosen = light.text_style("CondText");
    assert_eq!(chosen.lines, Style::STRIKE);

    // Dark + selected: slanted, underline, strike.
    let dark = Phone::open(app, true);
    let mood_dark = dark.text_style("MoodText");
    assert!(mood_dark.slanted);
    assert_eq!(mood_dark.lines, Style::UNDERLINE | Style::STRIKE);
}

#[test]
fn part_looks_warns_where_letter_looks_are_ignored_and_has_guards_build() {
    let bad = r#"
view V() {
  state s = ""
  input(s, underline: true, strike: true) { next => s = next }
  icon("bell", slanted: true)
  above(() => { }, even_digits: true) { text("x") }
}
"#;
    let (errors, warnings) = check_out(bad);
    assert!(errors.is_empty(), "{errors}");
    assert!(
        warnings.contains("`underline`") && warnings.contains("`input`"),
        "{warnings}"
    );
    assert!(
        warnings.contains("`strike`") && warnings.contains("`input`"),
        "{warnings}"
    );
    assert!(
        warnings.contains("`slanted`") && warnings.contains("`icon`"),
        "{warnings}"
    );
    assert!(
        warnings.contains("`even_digits`") && warnings.contains("`above`"),
        "{warnings}"
    );

    let guarded = r#"
view Guards() {
  if has look.slanted && has look.underline && has look.strike && has look.even_digits {
    text("1234", slanted: true, underline: true, strike: true, even_digits: true)
  }
}
"#;
    let (errors, warnings) = check_out(guarded);
    assert!(errors.is_empty(), "{errors}");
    assert!(warnings.is_empty(), "{warnings}");
}
