//! `counting` from its source to what the renderer gets. That it writes every number as `show` does is a test of the phone.

use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Count, Measure, Motion, Paragraph};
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

fn win(width: i32, less_motion: bool, right_to_left: bool) -> Vec<u8> {
    let mut out = vec![9u8];
    for n in [width, 800] {
        out.extend(n.to_le_bytes());
    }
    out.extend(1.0f32.to_le_bytes());
    out.extend(1.0f32.to_le_bytes());
    for n in [0i32; 5] {
        out.extend(n.to_le_bytes());
    }
    out.push(0); // dark
    out.push(u8::from(less_motion));
    out.push(u8::from(right_to_left));
    out.extend(width.min(800).to_le_bytes());
    out
}

fn checked(text: &str) -> Result<drip_compiler::typed::App, String> {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    if shown.is_empty() {
        Ok(checked.app.unwrap())
    } else {
        Err(shown)
    }
}

impl Phone {
    fn new(text: &str, less_motion: bool) -> Phone {
        let app = checked(text).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built = build_to_run(&app, &[main.unwrap()]);
        let built = built.unwrap_or_else(|errors| panic!("{errors:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, &win(400, less_motion, false))
            .unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let gave = said.0.iter().find_map(|out| match out {
            Out::Start { call, effect, .. } if live.vm.text(*effect) == drip_compiler::GAVE => {
                Some(*call)
            }
            _ => None,
        });
        if let Some(call) = gave {
            live.answer(&mut said, call, vec![]);
        }
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
        };
        phone.present();
        phone
    }

    fn present(&mut self) -> Vec<u8> {
        let bytes = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&bytes).unwrap();
        bytes
    }

    fn tap(&mut self, label: &str) {
        let parent = |node| self.live.views.parent(node);
        let event = self
            .window
            .press(label, "", parent)
            .unwrap_or_else(|| panic!("press {label:?}"));
        self.live.deliver(&mut self.said, &event).unwrap();
        self.present();
    }

    fn tick(&mut self, now: i64) {
        self.live.tick(&mut self.said, now);
    }

    fn counts(&self) -> Vec<One<'_>> {
        let all = self.window.screen.nodes.values();
        all.filter_map(|node| match &node.content {
            Some(Content::Counting { words, count, .. }) => Some(One {
                words,
                count,
                width: node.place[2],
            }),
            _ => None,
        })
        .collect()
    }

    /// From where to where the first one counts, and whether it moves there.
    fn first(&self) -> (f64, f64, bool) {
        let it = self.counts()[0].count;
        (it.from, it.to, it.motion != 0)
    }

    fn width(&self) -> i32 {
        self.counts()[0].width
    }
}

struct One<'a> {
    words: &'a Paragraph,
    count: &'a Count,
    width: i32,
}

impl One<'_> {
    fn text(&self) -> &str {
        &self.words.pieces[0].text
    }
}

fn mistakes(text: &str) -> String {
    checked(text).err().expect("it has a mistake")
}

#[test]
fn it_begins_at_from_and_counts_on_with_the_motion_of_its_look() {
    let app = r#"
state score = 82
state share = 0.85

screen Home() {
  column {
    counting(score, .title)
    counting(share, .Percent, digits: 1, from: 0, transition: 500ms)
    button("Bump") {
      score = 100
      share = 0.925
    }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(app, false);
    let motion = |phone: &Phone, at: usize| {
        let motion = usize::from(phone.counts()[at].count.motion);
        motion
            .checked_sub(1)
            .map(|it| phone.window.screen.motions[it])
    };
    let all = phone.counts();
    assert_eq!((all[0].text(), all[1].text()), ("82", "85.0%"));
    assert_eq!(all[0].words.pieces[0].style.weight, 700);
    assert_eq!(phone.first(), (82.0, 82.0, false));
    let count = all[1].count;
    assert_eq!(
        (count.from, count.to, count.decimals, &*count.after),
        (0.0, 85.0, 1, "%")
    );
    assert!(matches!(motion(&phone, 1), Some(Motion::Time { ms, .. }) if ms == 500.0));

    phone.tap("Bump");
    assert!(phone.window.shows("100") && phone.window.shows("92.5%"));
    assert_eq!(phone.first(), (82.0, 100.0, true));
    assert!(
        matches!(motion(&phone, 0), Some(Motion::Spring { stiffness, .. }) if stiffness == 300.0)
    );
    let count = phone.counts()[1].count;
    assert_eq!((count.from, count.to), (85.0, 92.5));
}

#[test]
fn it_keeps_space_for_the_longest_number_on_the_way() {
    let app = r#"
state n = 1000

screen Home() {
  column {
    row { counting(n, transition: 500ms) }
    for to in [5, 10, 15, -5, 100, 200] {
      button("to {to}") { n = to }
    }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(app, false);
    let four = phone.width();
    phone.tap("to 5");
    assert_eq!(phone.width(), four);
    // The last one is still on its way, and shows up to four digits.
    phone.tick(1_100);
    phone.tap("to 10");
    assert_eq!(phone.width(), four);
    phone.tick(2_200);
    phone.tap("to 15");
    let two = phone.width();
    assert!(two < four);
    phone.tick(3_500);
    phone.tap("to -5");
    phone.tick(5_000);
    phone.tap("to 100");
    let below = phone.width();
    phone.tick(6_500);
    phone.tap("to 200");
    assert!(
        two < phone.width() && phone.width() < below,
        "a minus needs space too"
    );
}

#[test]
fn what_comes_back_and_less_motion_show_the_answer_at_once() {
    let app = r#"
state n = 85

screen Other() {
  column {
    text("Other")
    button("Back") { back() }
  }
}

screen Home() {
  column {
    counting(n, from: 0, transition: 500ms)
    button("Next") { go(Other()) }
    button("Inc") { n += 5 }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(app, false);
    assert_eq!(phone.first(), (0.0, 85.0, true));
    phone.tap("Next");
    phone.tap("Back");
    assert_eq!(phone.first(), (85.0, 85.0, false));
    phone.tap("Inc");
    assert_eq!(phone.first(), (85.0, 90.0, true));

    // Android makes the activity again.
    phone.live.begin_again();
    phone.window = Window::default();
    let window = win(400, false, false);
    phone.live.deliver(&mut phone.said, &window).unwrap();
    phone.present();
    assert_eq!((phone.first().1, phone.first().2), (90.0, false));

    let mut still = Phone::new(app, true);
    assert!(!still.first().2);
    still.tap("Inc");
    assert!(!still.first().2);
}

#[test]
fn a_mistake_says_what_does_not_fit() {
    let screen = |inside: &str| {
        format!(
            "fn glow(u: num, v: num) -> Color {{ rgb(u, v, 0.5) }}\nscreen Home() {{\n{inside}\n}}\nfn main() {{ open(Home()) }}"
        )
    };
    let shader = mistakes(&screen("counting(42, fill: shader(glow, else: .card))"));
    assert!(shader.contains("E070"), "{shader}");
    mistakes(&screen("paragraph { counting(42) }"));
    // There is no way to count to words.
    mistakes(&screen("counting(3 * 1s)"));
    mistakes(&screen("counting(\"3 days\")"));
    let unknown = mistakes(&screen("counting(42, .huge)"));
    assert!(unknown.contains("huge"), "{unknown}");
}

#[test]
fn a_number_without_digits_to_count_shows_at_once() {
    let app = r#"
state x = 1000000000000000.0 * 10000000000.0
screen Home() {
  column {
    counting(x, from: 0)
    button("None") { x = 0.0 / 0.0 }
    button("One") { x = 1.0 }
  }
}
fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(app, false);
    assert!(!phone.first().2);
    phone.tap("None");
    assert!(!phone.first().2);
    phone.tap("One");
    assert!(!phone.first().2);
}

#[test]
fn another_look_on_the_way_does_not_begin_again() {
    let app = r#"
state balance: private num = 123.45
state good = true
screen Home() {
  column {
    counting(balance, digits: 2, if good { .good } else { .bad }, from: 0)
    button("Flip") { good = !good }
  }
}
fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(app, false);
    let color = |phone: &Phone| phone.counts()[0].words.pieces[0].style.color;
    let (before, count) = (color(&phone), phone.counts()[0].count.clone());
    phone.tap("Flip");
    assert_ne!(color(&phone), before);
    assert_eq!(*phone.counts()[0].count, count);
}

#[test]
fn the_same_width_is_not_measured_again_and_old_rows_stay() {
    let app = r#"
type Row { key id: int, score: int }
fn make_rows() -> [Row] {
  var all: [Row] = []
  for i in 0..50 { all.push(Row { id: i, score: 10 + i }) }
  return all
}
state rows = make_rows()
state value = 82

screen Home() {
  column(height: .fill) {
    row {
      counting(value, transition: 500ms)
      button("Step") { value = 85 }
    }
    list(rows) { one =>
      row(height: 60) {
        text("Row {one.id}")
        counting(one.score, from: 0, transition: 500ms)
      }
    }
  }
}

fn main() { open(Home()) }
"#;
    let mut phone = Phone::new(app, false);
    let before = phone.width();
    let parent = |node| phone.live.views.parent(node);
    let tap = phone.window.press("Step", "", parent).unwrap();
    phone.live.deliver(&mut phone.said, &tap).unwrap();
    let mut measures = 0usize;
    let bytes = phone
        .live
        .present(&mut phone.said, &mut |q: &[u8]| {
            measures += 1;
            Letters.measure(q)
        })
        .unwrap();
    phone.window.apply(&bytes).unwrap();
    assert_eq!(measures, 0, "it has the same width");
    assert_eq!(phone.width(), before);
    assert_eq!(phone.first(), (82.0, 85.0, true));

    // Rows that come into sight were there before.
    let scroll_id = phone
        .window
        .screen
        .nodes
        .iter()
        .find_map(|(&id, n)| n.scroll.map(|_| id))
        .unwrap();
    let mut scrolled = vec![4u8];
    scrolled.extend(scroll_id.to_le_bytes());
    scrolled.extend(0i32.to_le_bytes());
    scrolled.extend(1800i32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &scrolled).unwrap();
    phone.present();
    let rows = phone.counts();
    let rows: Vec<_> = rows
        .iter()
        .filter(|it| (30.0..=60.0).contains(&it.count.to))
        .collect();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|it| it.count.motion == 0));
}
