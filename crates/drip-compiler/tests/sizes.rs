//! Part C tests from source to rendered screen: `.Least`, `edges()`, `behind_bars`, `in_sight()`, `sized`, and `clipped`.

use drip_code::Bug;
use drip_code::border::{APP, Interpreter};
use drip_compiler::{Source, build_to_run, check};
use drip_engine::layout::{Content, Id, WINDOW};
use drip_engine::live::{End, Live, Out, Outside};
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
    stops: Vec<String>,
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
    fn new(text: &str) -> Phone {
        Self::with(text, &Window::begins())
    }

    fn with(text: &str, window: &[u8]) -> Phone {
        let app = checked(text).unwrap_or_else(|errors| panic!("{errors}\n{text}"));
        let main = app.decls.iter().position(|decl| decl.name == "main");
        let built =
            build_to_run(&app, &[main.unwrap()]).unwrap_or_else(|error| panic!("{error:?}"));
        if let Err(errors) = &built.runs[0].func {
            panic!("{errors:?}");
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        live.tick(&mut said, 1_000);
        live.deliver(&mut said, window).unwrap();
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, APP, start, vec![]);
        let mut phone = Phone {
            live,
            window: Window::default(),
            said,
            stops: (0..)
                .map_while(|at| built.stop(at))
                .map(str::to_owned)
                .collect(),
        };
        phone.present();
        phone
    }

    fn bugs(&mut self) -> Vec<String> {
        let bug = |out: &Out| matches!(out, Out::Ended { end: End::Bug, .. });
        let count = self.said.0.drain(..).filter(bug).count();
        let last = self.live.vm.failure().map(|(_, it)| match it.bug {
            Bug::Stop(number) => self.stops[number as usize].clone(),
            bug => format!("{bug:?}"),
        });
        vec![last.unwrap_or_default(); count]
    }

    fn present(&mut self) {
        let block = self.live.present(&mut self.said, &mut Letters).unwrap();
        self.window.apply(&block).unwrap();
    }

    fn text_place(&self, text: &str) -> [i32; 4] {
        let id = self
            .find_text(text)
            .unwrap_or_else(|| panic!("no text {text:?}"));
        self.place(id)
    }

    fn find_text(&self, wanted: &str) -> Option<Id> {
        self.window.screen.nodes.iter().find_map(|(&id, node)| {
            let Some(Content::Text(paragraph)) = &node.content else {
                return None;
            };
            let words: String = paragraph.pieces.iter().map(|it| it.text.as_str()).collect();
            (words == wanted).then_some(id)
        })
    }

    fn place(&self, id: Id) -> [i32; 4] {
        let mut place = self.window.screen.nodes[&id].place;
        let mut up = self.window.screen.nodes[&id].parent;
        while let Some(parent) = up.filter(|&parent| parent != WINDOW) {
            let node = &self.window.screen.nodes[&parent];
            place[0] += node.place[0] - node.scrolled[0];
            place[1] += node.place[1] - node.scrolled[1];
            up = node.parent;
        }
        place
    }
}

#[test]
fn least_width_and_height_from_source() {
    let phone = Phone::new(
        r#"
screen Home() {
  column(width: .fill, height: .fill) {
    text("short superlongword", width: .Least)
    text("short superlongword", width: .Content)
    row(width: .least, gap: 8) {
      text("one two")
      text("three four")
    }
    column(width: .Least, pad: 10) {
      text("alpha beta")
      text("longestword x")
    }
    scroll(height: .Least, least_height: 60) {
      box(height: 300) { text("inside") }
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    let narrow_width = phone.text_place("short superlongword")[2];
    let all: Vec<[i32; 4]> = phone
        .window
        .screen
        .nodes
        .values()
        .filter_map(|node| {
            let Some(Content::Text(paragraph)) = &node.content else {
                return None;
            };
            let words: String = paragraph.pieces.iter().map(|it| it.text.as_str()).collect();
            (words == "short superlongword").then_some(node.place)
        })
        .collect();
    assert_eq!(all.len(), 2);
    let least_width = all.iter().map(|place| place[2]).min().unwrap();
    let most_width = all.iter().map(|place| place[2]).max().unwrap();
    assert!(
        least_width < most_width,
        "Least {least_width} should be narrower than Content {most_width}"
    );
    assert_eq!(narrow_width.min(least_width), least_width);

    // Row children get their widest words without breaking.
    let one = phone.text_place("one two");
    let three = phone.text_place("three four");
    assert!(
        three[0] >= one[0] + one[2] + 8,
        "row gap kept: {one:?} {three:?}"
    );
    assert!(one[2] < three[2], "\"one\"/\"two\" narrower than \"three\"");

    // Scroll with height: .Least and least_height: 60 stays 60 tall.
    let scroll = phone
        .window
        .screen
        .nodes
        .values()
        .find(|node| node.scroll.is_some())
        .unwrap();
    assert_eq!(scroll.place[3], 60);
}

#[test]
fn has_size_least_compiles_and_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  if has Size.Least {
    text("has least", width: .Least)
  } else {
    text("no least")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("has least"));
    assert!(!phone.window.shows("no least"));
}

fn window_with_edges(
    width: i32,
    height: i32,
    unit: f32,
    free: [i32; 4],
    keyboard: i32,
    right_to_left: bool,
) -> Vec<u8> {
    let mut bytes = vec![9u8];
    for side in [width, height] {
        bytes.extend(side.to_le_bytes());
    }
    for scale in [unit, 1.0f32] {
        bytes.extend(scale.to_bits().to_le_bytes());
    }
    for edge in [free[0], free[1], free[2], free[3], keyboard] {
        bytes.extend(edge.to_le_bytes());
    }
    bytes.extend([0, 1, u8::from(right_to_left)]);
    bytes.extend(width.min(height).to_le_bytes());
    bytes
}

#[test]
fn edges_reports_units_mirrors_direction_and_only_redraws_readers() {
    let window = window_with_edges(800, 1600, 2.0, [10, 48, 20, 64], 0, false);
    let mut phone = Phone::with(
        r#"
view Reader() {
  let area = edges()
  text("t={area.top} b={area.bottom} s={area.start} e={area.end} k={area.keyboard}")
}
view Static() {
  text("static")
}
screen Home() {
  column {
    Reader()
    Static()
  }
}
fn main() { open(Home()) }
"#,
        &window,
    );
    assert!(
        phone.window.shows("t=24 b=32 s=5 e=10 k=0"),
        "{:?}",
        phone.window.texts()
    );
    let drawn_after_first = phone.live.views.drawn;

    // Opening the keyboard redraws ONLY Reader (1 view), not Home or Static!
    let with_keyboard = window_with_edges(800, 1600, 2.0, [10, 48, 20, 64], 600, false);
    phone.live.deliver(&mut phone.said, &with_keyboard).unwrap();
    phone.present();
    assert!(
        phone.window.shows("t=24 b=32 s=5 e=10 k=300"),
        "{:?}",
        phone.window.texts()
    );
    assert_eq!(
        phone.live.views.drawn,
        drawn_after_first + 1,
        "only Reader should redraw when edges change"
    );

    // Same edges again redraws nothing.
    let drawn_after_keyboard = phone.live.views.drawn;
    phone.live.deliver(&mut phone.said, &with_keyboard).unwrap();
    phone.present();
    assert_eq!(phone.live.views.drawn, drawn_after_keyboard);

    // Right-to-left swaps start and end.
    let mirrored = window_with_edges(800, 1600, 2.0, [10, 48, 20, 64], 0, true);
    phone.live.deliver(&mut phone.said, &mirrored).unwrap();
    phone.present();
    assert!(
        phone.window.shows("t=24 b=32 s=10 e=5 k=0"),
        "{:?}",
        phone.window.texts()
    );

    // Negative / out-of-range insets are clamped safely.
    let weird = window_with_edges(800, 1600, 2.0, [-50, 0, 0, 2_000_000], -10, false);
    phone.live.deliver(&mut phone.said, &weird).unwrap();
    phone.present();
    assert!(
        phone.window.shows("t=0 b=500000 s=0 e=0 k=0"),
        "{:?}",
        phone.window.texts()
    );
}

#[test]
fn has_edges_compiles_and_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  if has edges {
    let area = edges()
    text("edges {area.top}")
  } else {
    text("no edges")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("edges 0"));
    assert!(!phone.window.shows("no edges"));
}

#[test]
fn behind_bars_extends_to_window_edges_and_supports_edges_padding() {
    let window = window_with_edges(400, 800, 1.0, [10, 40, 20, 60], 200, false);
    let phone = Phone::with(
        r#"
screen Home() {
  behind_bars {
    let area = edges()
    stack(width: .fill, height: .fill) {
      box(width: .fill, height: .fill, fill: #112233) {
        text("full bleed")
      }
      box(pad_top: area.top, pad_bottom: max(area.bottom, area.keyboard), pad_start: area.start, pad_end: area.end) {
        text("self padded")
      }
    }
  }
}
fn main() { open(Home()) }
"#,
        &window,
    );
    let full = phone.text_place("full bleed");
    assert_eq!(full[0], 0);
    assert_eq!(full[1], 0);
    let padded = phone.text_place("self padded");
    assert_eq!(padded[0], 10);
    assert_eq!(padded[1], 40);
}

#[test]
fn behind_bars_in_stack_keeps_sibling_clear() {
    let window = window_with_edges(400, 800, 1.0, [12, 36, 16, 48], 0, false);
    let phone = Phone::with(
        r#"
screen Home() {
  stack(width: .fill, height: .fill) {
    behind_bars {
      text("behind")
    }
    column(width: .fill, height: .fill) {
      text("clear")
    }
  }
}
fn main() { open(Home()) }
"#,
        &window,
    );
    let behind = phone.text_place("behind");
    let clear = phone.text_place("clear");
    assert_eq!((behind[0], behind[1]), (0, 0));
    assert_eq!((clear[0], clear[1]), (12, 36));
}

#[test]
fn has_behind_bars_compiles_and_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  if has behind_bars {
    behind_bars { text("ok behind") }
  } else {
    text("no behind")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("ok behind"));
    assert!(!phone.window.shows("no behind"));
}

#[test]
fn in_sight_keeps_whole_part_above_keyboard_and_prefers_field_when_taller() {
    let window = window_with_edges(400, 800, 1.0, [0, 0, 0, 0], 0, false);
    let mut phone = Phone::with(
        r#"
screen Home() {
  state name = ""
  scroll(width: .fill, height: .fill) {
    column(width: .fill) {
      box(height: 360) { text("Top") }
      column(width: .fill) {
        in_sight()
        input(name, hint: "Name") { value => name = value }
        box(height: 120) { text("Submit below") }
      }
      box(height: 300) { text("Bottom") }
    }
  }
}
fn main() { open(Home()) }
"#,
        &window,
    );
    // Focus the field, then open a 350px keyboard (450px left above it).
    let field = phone.window.field("Name", |_| None).expect("field");
    let mut focus = vec![7u8];
    focus.extend(field.to_le_bytes());
    focus.push(1);
    phone.live.deliver(&mut phone.said, &focus).unwrap();
    let with_keyboard = window_with_edges(400, 800, 1.0, [0, 0, 0, 0], 350, false);
    phone.live.deliver(&mut phone.said, &with_keyboard).unwrap();
    phone.present();

    // The whole column (input + 120px Submit below) must be above y = 450.
    let submit = phone.text_place("Submit below");
    assert!(
        submit[1] + submit[3] <= 450,
        "expected Submit below above keyboard (450), got {submit:?}"
    );
    let field_place = phone.place(field);
    assert!(
        field_place[1] >= 0 && field_place[1] + field_place[3] <= 450,
        "expected field in sight above keyboard, got {field_place:?}"
    );

    // Now test a part taller than the room left: the field itself counts more.
    let mut tall = Phone::with(
        r#"
screen Home() {
  state note = ""
  scroll(width: .fill, height: .fill) {
    column(width: .fill) {
      column(width: .fill) {
        in_sight()
        box(height: 500) { text("Tall header") }
        input(note, hint: "Note") { value => note = value }
        box(height: 500) { text("Tall footer") }
      }
    }
  }
}
fn main() { open(Home()) }
"#,
        &window,
    );
    let note_field = tall.window.field("Note", |_| None).expect("note field");
    let mut focus_note = vec![7u8];
    focus_note.extend(note_field.to_le_bytes());
    focus_note.push(1);
    tall.live.deliver(&mut tall.said, &focus_note).unwrap();
    tall.live.deliver(&mut tall.said, &with_keyboard).unwrap();
    tall.present();
    let note_place = tall.place(note_field);
    assert!(
        note_place[1] >= 0 && note_place[1] + note_place[3] <= 450,
        "when part is taller than remaining room, field stays in sight: {note_place:?}"
    );
}

#[test]
fn has_in_sight_compiles_and_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  column {
    if has in_sight {
      in_sight()
      text("has in_sight")
    } else {
      text("no in_sight")
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("has in_sight"));
    assert!(!phone.window.shows("no in_sight"));
}

#[test]
fn keyboard_open_and_close_move_page_with_keyboard_motion() {
    let make_window = |keyboard: i32, less_motion: bool| {
        let mut bytes = window_with_edges(400, 800, 1.0, [0, 40, 0, 20], keyboard, false);
        // Replace the `less_motion` byte (fifth byte from the end).
        let at = bytes.len() - 6;
        bytes[at] = u8::from(less_motion);
        bytes
    };
    let closed = make_window(0, false);
    let mut phone = Phone::with(
        r#"
screen Home() {
  state note = ""
  column(width: .fill, height: .fill) {
    box(width: .fill, height: .fill) { text("Top") }
    box(width: .fill, height: 60, fill: .card) {
      input(note, hint: "Note") { value => note = value }
    }
  }
}
fn main() { open(Home()) }
"#,
        &closed,
    );
    assert!(phone.window.screen.keyboard_moved.is_empty());

    let open = make_window(300, false);
    phone.live.deliver(&mut phone.said, &open).unwrap();
    phone.present();
    assert!(
        !phone.window.screen.keyboard_moved.is_empty(),
        "opening keyboard must mark moved places with motion 65535"
    );

    phone.live.deliver(&mut phone.said, &closed).unwrap();
    phone.present();
    assert!(
        !phone.window.screen.keyboard_moved.is_empty(),
        "closing keyboard must mark moved places with motion 65535"
    );

    let open_still = make_window(300, true);
    phone.live.deliver(&mut phone.said, &open_still).unwrap();
    phone.present();
    assert!(
        phone.window.screen.keyboard_moved.is_empty(),
        "with less_motion on, keyboard moves must not emit motion 65535"
    );
}

#[test]
fn sized_builds_from_inner_dimensions_rebuilds_on_resize_and_keeps_state() {
    let narrow = window_with_edges(300, 500, 1.0, [0, 0, 0, 0], 0, false);
    let mut phone = Phone::with(
        r#"
view Inner(width: num, height: num) {
  state clicks = 0
  column {
    text("size={round(width)}x{round(height)} clicks={clicks}")
    button("Bump") { clicks += 1 }
  }
}

screen Home() {
  sized(width: .fill, height: 200, pad: 10) { width, height =>
    Inner(width, height)
  }
}
fn main() { open(Home()) }
"#,
        &narrow,
    );
    assert!(phone.window.shows("size=280x180 clicks=0"));

    // Tap Bump to mutate local state inside the sized child view.
    let bump = phone.find_text("Bump").expect("Bump button");
    let button = phone.window.screen.nodes[&bump].parent.expect("button box");
    let mut tap = vec![1u8];
    tap.extend(button.to_le_bytes());
    tap.extend(10.0f32.to_le_bytes());
    tap.extend(10.0f32.to_le_bytes());
    phone.live.deliver(&mut phone.said, &tap).unwrap();
    phone.present();
    assert!(phone.window.shows("size=280x180 clicks=1"));

    // Resize the window: sized rebuilds with the new width while keeping local state.
    let wide = window_with_edges(600, 500, 1.0, [0, 0, 0, 0], 0, false);
    phone.live.deliver(&mut phone.said, &wide).unwrap();
    phone.present();
    assert!(phone.window.shows("size=580x180 clicks=1"));
}

#[test]
fn sized_rejects_content_and_least_at_compile_time_and_comes_to_rest() {
    let content_error = checked(
        r#"
screen Home() {
  sized(width: .Content, height: 100) { width, height =>
    text("{width}x{height}")
  }
}
fn main() { open(Home()) }
"#,
    )
    .err()
    .expect("sized with .Content must fail to compile");
    assert!(
        content_error.contains(".Content") && content_error.contains("sized"),
        "expected clear message for .Content on sized, got: {content_error}"
    );

    let least_error = checked(
        r#"
screen Home() {
  sized(width: 100, height: .Least) { width, height =>
    text("{width}x{height}")
  }
}
fn main() { open(Home()) }
"#,
    )
    .err()
    .expect("sized with .Least must fail to compile");
    assert!(
        least_error.contains(".Least") && least_error.contains("sized"),
        "expected clear message for .Least on sized, got: {least_error}"
    );

    // Nested `sized` and dynamic `.Content` fallback both come to rest cleanly.
    let narrow = window_with_edges(300, 400, 1.0, [0, 0, 0, 0], 0, false);
    let mut phone = Phone::with(
        r#"
fn chosen(fit: bool) -> Size { if fit { .Content } else { .Fill } }
screen Home() {
  sized(width: chosen(true), height: 120, pad: 10) { width, height =>
    sized(width: .Part(0.5), height: .Fill) { inner_width, inner_height =>
      text("outer={round(width)}x{round(height)} inner={round(inner_width)}x{round(inner_height)}")
    }
  }
}
fn main() { open(Home()) }
"#,
        &narrow,
    );
    assert!(phone.window.shows("outer=280x100 inner=140x100"));
    let wide = window_with_edges(500, 400, 1.0, [0, 0, 0, 0], 0, false);
    phone.live.deliver(&mut phone.said, &wide).unwrap();
    phone.present();
    assert!(phone.window.shows("outer=480x100 inner=240x100"));
}

#[test]
fn has_sized_compiles_and_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  if has sized {
    sized(width: 120, height: 80) { width, height =>
      text("sized {round(width)}x{round(height)}")
    }
  } else {
    text("no sized")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("sized 120x80"));
    assert!(!phone.window.shows("no sized"));
}

#[test]
fn clipped_builds_outline_on_size_change_and_morphs_with_follow_seven() {
    let normal = window_with_edges(400, 600, 2.0, [0, 0, 0, 0], 0, false);
    let mut phone = Phone::with(
        r#"
fn diamond(width: num, height: num) -> [PathStep] {
  [.Move(width / 2, 0), .Line(width, height / 2), .Line(width / 2, height), .Line(0, height / 2), .Close]
}
fn square(width: num, height: num) -> [PathStep] {
  [.Move(0, 0), .Line(width, 0), .Line(width, height), .Line(0, height), .Close]
}
screen Home() {
  column {
    box(width: 100, height: 80, fill: #EF4444) {
      clipped(by: diamond)
      text("Static")
    }
    box(width: 100, height: 80, fill: #2563EB) {
      clipped(by: diamond, to: square, at: steps(400ms, [0: 0, 100: 1]))
      text("Morph")
    }
  }
}
fn main() { open(Home()) }
"#,
        &normal,
    );

    let static_box = phone.window.screen.nodes[&phone.find_text("Static").unwrap()]
        .parent
        .unwrap();
    let static_outline = phone.window.screen.nodes[&static_box]
        .outline
        .as_ref()
        .expect("static clipped box must have outline");
    assert_eq!(static_outline.first.len(), 5);
    assert!(static_outline.second.is_empty());
    // At unit 2.0, 100x80 units is 200x160 pixels, so first Move is (100, 0).
    assert_eq!(
        static_outline.first[0],
        drip_engine::layout::Step::Move([100.0, 0.0])
    );

    let morph_box = phone.window.screen.nodes[&phone.find_text("Morph").unwrap()]
        .parent
        .unwrap();
    let morph_node = &phone.window.screen.nodes[&morph_box];
    let morph_outline = morph_node
        .outline
        .as_ref()
        .expect("morphing clipped box must have outline");
    assert_eq!(morph_outline.first.len(), 5);
    assert_eq!(morph_outline.second.len(), 5);
    assert!(
        morph_node
            .follows
            .iter()
            .any(|follow| follow.what == drip_engine::layout::Changes::Outline),
        "expected follow value 7 (Outline) on morphing box, got {:?}",
        morph_node.follows
    );

    // Right-to-left mirrors x across the box width.
    let mirrored = window_with_edges(400, 600, 1.0, [0, 0, 0, 0], 0, true);
    phone.live.deliver(&mut phone.said, &mirrored).unwrap();
    phone.present();
    let mirrored_box = phone.window.screen.nodes[&phone.find_text("Static").unwrap()]
        .parent
        .unwrap();
    let mirrored_outline = phone.window.screen.nodes[&mirrored_box]
        .outline
        .as_ref()
        .unwrap();
    // Line(width, height/2) at (100, 40) mirrors to (0, 40) in right-to-left.
    assert_eq!(
        mirrored_outline.first[1],
        drip_engine::layout::Step::Line([0.0, 40.0])
    );
}

#[test]
fn clipped_keeps_private_protected_and_has_clipped_is_true() {
    let phone = Phone::new(
        r#"
screen Home() {
  state secret_note: private text = "top secret"
  if has clipped {
    box(width: 120, height: 60, fill: .card) {
      clipped(by: (width, height) => [.Move(0, 0), .Line(width, 0), .Line(width, height), .Close])
      text(secret_note)
    }
  } else {
    text("no clipped")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(phone.window.shows("top secret"));
    assert!(!phone.window.shows("no clipped"));
    // The screen reader text is not hidden by `clipped` (state bit 16 = hidden is not set).
    let text_id = phone.find_text("top secret").unwrap();
    let box_id = phone.window.screen.nodes[&text_id].parent.unwrap();
    assert_eq!(phone.window.screen.nodes[&box_id].says.state & 16, 0);
}

#[test]
fn clipped_moving_caps_total_steps_at_two_thousand_while_still_allows_more() {
    // Still clip path with 3,000 steps (> 2,000, <= 50,000) works without any bug.
    let mut still = Phone::new(
        r#"
fn many_steps(count: int) -> [PathStep] {
  var out: [PathStep] = [.Move(0, 0)]
  var step = 1
  while step < count - 1 {
    out.push(.Line(10, 10))
    step += 1
  }
  out.push(.Close)
  return out
}
screen Home() {
  box(width: 100, height: 100) {
    clipped(by: (width, height) => many_steps(3000))
    text("Still")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(still.bugs().is_empty());
    let still_box = still.window.screen.nodes[&still.find_text("Still").unwrap()]
        .parent
        .unwrap();
    assert_eq!(
        still.window.screen.nodes[&still_box]
            .outline
            .as_ref()
            .unwrap()
            .first
            .len(),
        3000
    );

    // Moving clip path with 2,000 steps across both shapes works.
    let mut moving_ok = Phone::new(
        r#"
fn many_steps(count: int) -> [PathStep] {
  var out: [PathStep] = [.Move(0, 0)]
  var step = 1
  while step < count - 1 {
    out.push(.Line(10, 10))
    step += 1
  }
  out.push(.Close)
  return out
}
screen Home() {
  box(width: 100, height: 100) {
    clipped(by: (width, height) => many_steps(1000), to: (width, height) => many_steps(1000), at: 0.5)
    text("MovingOk")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert!(moving_ok.bugs().is_empty());

    // Moving clip path with 2,001 steps across both shapes reports a clear bug.
    let mut moving_over = Phone::new(
        r#"
fn many_steps(count: int) -> [PathStep] {
  var out: [PathStep] = [.Move(0, 0)]
  var step = 1
  while step < count - 1 {
    out.push(.Line(10, 10))
    step += 1
  }
  out.push(.Close)
  return out
}
screen Home() {
  box(width: 100, height: 100) {
    clipped(by: (width, height) => many_steps(1001), to: (width, height) => many_steps(1000), at: 0.5)
    text("MovingOver")
  }
}
fn main() { open(Home()) }
"#,
    );
    assert_eq!(
        moving_over.bugs(),
        ["A moving clip path can have at most 2,000 steps across both shapes"]
    );
}

#[test]
fn least_works_with_shrink_to_and_paragraph_with_inline_picture() {
    let phone = Phone::new(
        r#"
screen Home() {
  column(width: .fill, height: .fill, align: .Start) {
    text("short superlongword", width: .Least, font: font("Sans", 22), lines: 1, shrink_to: 10)
    text("short superlongword", width: .Least, font: font("Sans", 22))
    paragraph(width: .Least, font: font("Sans", 16)) {
      text("a ")
      icon("bell", about: "Bell", width: 72, height: 24)
      text(" b")
    }
    paragraph(width: .Content, font: font("Sans", 16)) {
      text("a ")
      icon("bell", about: "Bell", width: 72, height: 24)
      text(" b")
    }
  }
}
fn main() { open(Home()) }
"#,
    );
    let mut shrink_heights = Vec::new();
    let mut picture_widths = Vec::new();
    for node in phone.window.screen.nodes.values() {
        let Some(Content::Text(paragraph)) = &node.content else {
            continue;
        };
        if paragraph.pieces.iter().any(|piece| piece.picture.is_some()) {
            picture_widths.push(node.place[2]);
        } else {
            shrink_heights.push((paragraph.lines, node.place[3], paragraph.style.size));
        }
    }
    assert_eq!(shrink_heights.len(), 2);
    let shrunk = shrink_heights
        .iter()
        .find(|&&(lines, _, _)| lines == 1)
        .expect("shrunk text");
    let wrapped = shrink_heights
        .iter()
        .find(|&&(lines, _, _)| lines == 0)
        .expect("wrapped text");
    assert!(
        shrunk.2 < wrapped.2,
        "expected shrink_to font size ({}) < original ({})",
        shrunk.2,
        wrapped.2
    );
    assert!(
        shrunk.1 < wrapped.1,
        "expected single-line shrunk height ({}) < wrapped height ({})",
        shrunk.1,
        wrapped.1
    );

    assert_eq!(picture_widths.len(), 2);
    picture_widths.sort_unstable();
    assert!(
        picture_widths[0] >= 72,
        "expected .Least paragraph width ({}) >= inline picture width 72",
        picture_widths[0]
    );
    assert!(
        picture_widths[0] < picture_widths[1],
        "expected .Least paragraph width ({}) < .Content ({})",
        picture_widths[0],
        picture_widths[1]
    );
}

#[test]
fn a_filled_sized_keeps_the_room_it_was_given() {
    for body in [
        r#"box(width: 40, height: high, fill: .accent) { }
           column { space(100)  text("{round(high)}") }"#,
        r#"stack(width: .fill, height: .fill) {
             box(width: wide + 120, height: high + 120) { }
           }"#,
    ] {
        let source = r#"
screen Home() {
  column(width: .fill, height: .fill) {
    stack(width: .fill, height: .fill, clip: true) {
      sized(width: .fill, height: .fill) { wide, high =>
        BODY
      }
    }
    box(width: .fill, height: 60) { text("foot") }
  }
}
fn main() { open(Home()) }
"#
        .replace("BODY", body);
        let mut phone = Phone::new(&source);
        for draw in 0..=10 {
            assert_eq!(phone.text_place("foot")[1], 740, "draw {draw}");
            phone.present();
        }
    }
}

#[test]
fn only_an_explicit_fill_keeps_the_body_from_widening_a_sized() {
    for (width, expected) in [("width: .fill,", 340), ("", 500)] {
        let source = r#"
screen Home() {
  row(width: .fill) {
    sized(WIDTH height: 60) { wide, high =>
      box(width: 500) { }
    }
    box(width: 60) { text("end") }
  }
}
fn main() { open(Home()) }
"#
        .replace("WIDTH", width);
        assert_eq!(Phone::new(&source).text_place("end")[0], expected);
    }
}
