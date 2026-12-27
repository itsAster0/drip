//! The design system in `plugins/design.drip`, and what every plugin like it can do. `docs/pages.md` says what it promises.

mod on_phone;

use drip_engine::layout::{Color, Role};
use drip_engine::window::Window;
use on_phone::{Phone, checked, window};

const DESIGN: (&str, &str) = ("design", include_str!("../../../plugins/design.drip"));
const LOUD: (&str, &str) = ("loud", include_str!("plugins/loud.drip"));

const PROFILE: &str = r#"
use design
use loud
state quiet = false
state typed = 0
screen Profile() {
  design.page("Profile") {
    design.section("Academic") {
      design.detail("Programme", "B.Tech")
      design.detail("Specialisation", "Computer Science and Engineering with some more words")
      design.switch("Quiet hours", quiet) { on => quiet = on }
      design.item("Courses", "{typed}") { typed += 1 }
    }
    design.section { design.item("Sign out") { quiet = false } }
    button("Loud") { loud.Loud.use() }
    button("Large") { design.Calm.with(font_scale: 2).use() }
  }
}
fn main() { go(Profile()) }
"#;

fn phone(text: &str, window: &[u8]) -> Phone {
    Phone::new(text, &[DESIGN, LOUD], window)
}

/// The fill of what is behind this text, the closest one that has any.
fn behind(phone: &Phone, what: &str) -> u32 {
    let screen = &phone.window.screen;
    let mut at = Some(node(phone, what));
    while let Some(id) = at {
        match screen.nodes[&id].look.fill {
            Color::None => at = screen.nodes[&id].parent,
            Color::Is(color) => return color & 0xff_ffff,
            Color::Named(at) => return screen.colors[at as usize] & 0xff_ffff,
            Color::Shader(idx) => match screen.paints[idx as usize].fallback {
                Color::Is(color) => return color & 0xff_ffff,
                Color::Named(at) => return screen.colors[at as usize] & 0xff_ffff,
                _ => at = screen.nodes[&id].parent,
            },
        }
    }
    panic!("nothing is behind {what}");
}

fn node(phone: &Phone, what: &str) -> u32 {
    let mut parts = phone.window.parts().into_iter();
    let found = parts.find_map(|it| it.text.filter(|it| it.1 == what));
    found.unwrap_or_else(|| panic!("{what} isn't there")).0
}

/// The tops of the lines between rows that can be seen.
fn lines(phone: &Phone) -> Vec<i32> {
    let screen = &phone.window.screen;
    let mut tops = vec![];
    for shown in screen.nodes.values() {
        if shown.place[3] == 1 && shown.look.fill != Color::None {
            let (mut top, mut at) = (shown.place[1], shown.parent);
            while let Some(id) = at {
                top += screen.nodes[&id].place[1];
                at = screen.nodes[&id].parent;
            }
            tops.push(top);
        }
    }
    tops.sort_unstable();
    tops
}

/// No text is cut off or outside of the window.
fn all_is_there(phone: &Phone, width: i32) {
    for (what, [x, _, wide, tall]) in phone.places() {
        assert!(
            x >= 0 && x + wide <= width && wide > 0 && tall > 0,
            "{what}: {x} {wide} {tall}"
        );
    }
}

#[test]
fn one_use_brings_all_of_it() {
    let mut day = phone(PROFILE, &window(400, false));
    assert_eq!(behind(&day, "Profile"), 0xf5_f5f3);
    assert_eq!(behind(&day, "Programme"), 0xff_ffff);
    all_is_there(&day, 400);
    // The same space on each side, and between the title, the sections and what follows.
    let [title, section] = ["Profile", "Academic"].map(|it| day.place(it));
    assert_eq!((title[0], section[0]), (16, 16));
    assert_eq!(section[1] - title[1] - title[3], 28);
    // A line is between two rows, not above the first and not around a single one.
    let rows = ["Specialisation", "Quiet hours", "Courses"];
    let tops = lines(&day);
    assert_eq!(tops.len(), 3, "{tops:?}");
    for (line, row) in tops.iter().zip(rows) {
        assert!(
            (0..40).contains(&(day.place(row)[1] - line)),
            "{row} {tops:?}"
        );
    }
    day.press("Courses, 0");
    day.place("1");
    let night = phone(PROFILE, &Window::event(true, false));
    assert_eq!(behind(&night, "Profile"), 0x11_1315);
    assert_eq!(behind(&night, "Programme"), 0x1c_1f22);
}

#[test]
fn a_value_goes_below_its_name_without_room() {
    let mut phone = phone(PROFILE, &window(400, false));
    let below = |phone: &Phone, one: &str, other: &str| {
        let (one, other) = (phone.place(one), phone.place(other));
        assert!(
            other[1] == one[1] || other[1] >= one[1] + one[3],
            "{one:?} {other:?}"
        );
        other[1] > one[1]
    };
    let words = "Computer Science and Engineering with some more words";
    assert!(!below(&phone, "Programme", "B.Tech"));
    assert_eq!(
        phone.place("B.Tech")[0] + phone.place("B.Tech")[2],
        400 - 32
    );
    assert!(below(&phone, "Specialisation", words));
    // Letters twice as large, as someone may have set them.
    phone.press("Large");
    all_is_there(&phone, 400);
    let small = Phone::new(PROFILE, &[DESIGN, LOUD], &window(280, false));
    all_is_there(&small, 280);
    // A long note keeps its arrow.
    let note = "with a note that is longer than this window is wide";
    let long = PROFILE.replace("{typed}", note);
    let long = Phone::new(&long, &[DESIGN, LOUD], &window(280, false));
    all_is_there(&long, 280);
    assert!(below(&long, "Courses", note));
}

#[test]
fn from_right_to_left() {
    let phone = phone(PROFILE, &window(400, true));
    let (name, value) = (phone.place("Programme"), phone.place("B.Tech"));
    assert_eq!(name[0] + name[2], 400 - 32);
    assert_eq!(value[0], 32);
    all_is_there(&phone, 400);
    // The arrow is at the end of its row, also after a note in letters that go from left to right.
    let words = PROFILE.replace("\"{typed}\"", "\"{typed} classes\"");
    for mirrored in [false, true] {
        let phone = Phone::new(&words, &[DESIGN, LOUD], &window(400, mirrored));
        let (arrow, note) = (phone.place("›"), phone.place("0 classes"));
        assert_eq!(arrow[0] < note[0], mirrored, "{arrow:?} {note:?}");
        if mirrored {
            assert_eq!(arrow[0], 32);
        } else {
            assert_eq!(arrow[0] + arrow[2], 400 - 32);
        }
        assert_eq!(arrow[1], note[1]);
    }
}

/// On a wide window the lines stay short enough to read.
#[test]
fn on_a_wide_window_it_is_in_the_middle() {
    let phone = phone(PROFILE, &window(1000, false));
    assert_eq!(phone.place("Academic")[0], 180);
    let value = phone.place("B.Tech");
    assert_eq!(value[0] + value[2], 1000 - 180 - 16);
}

/// A row is one thing to a screen reader, with its name and its value, and says when it can be tapped.
#[test]
fn what_a_screen_reader_says() {
    let phone = phone(PROFILE, &window(400, false));
    let says = |role: Role, label: &str| {
        let mut nodes = phone.window.screen.nodes.values();
        // Without the bit that hides it.
        nodes.any(|it| it.says.role == role && it.says.label == label && it.says.state & 16 == 0)
    };
    assert!(says(Role::Heading, "Profile") && says(Role::Heading, "Academic"));
    assert!(says(Role::None, "Programme, B.Tech"));
    assert!(says(Role::Button, "Courses, 0") && says(Role::Button, "Sign out"));
}

/// No page changes: the theme of another plugin builds its parts, and what the user did stays.
#[test]
fn another_one_takes_its_place() {
    let mut phone = phone(PROFILE, &window(400, false));
    phone.press("Courses, 0");
    phone.press("Loud");
    assert_eq!(behind(&phone, "Profile"), 0xff_e94a);
    let (name, value) = (phone.place("Programme"), phone.place("B.Tech"));
    assert_eq!((name[0], value[0]), (28, 28));
    assert!(value[1] > name[1]);
    phone.place("1");
    all_is_there(&phone, 400);
}

/// The app writes one look, or a part in another way, and all else stays.
#[test]
fn an_app_changes_parts_of_it() {
    let app = PROFILE.replace("loud.Loud.use()", "Mine.use()")
        + r##"
look design.section { gap: 40 }
theme Mine from design.Calm {
  colors { page: #FFFFFF }
  view design.section(title: text = "", body: view) { column { text("own {title}", .heading)  body() } }
}
"##;
    let mut phone = phone(&app, &window(400, false));
    let first = phone.place("Academic");
    assert_eq!(phone.place("Programme")[1], first[1] + first[3] + 40 + 16);
    phone.press("Loud");
    assert_eq!(behind(&phone, "Profile"), 0xff_ffff);
    assert!(phone.window.shows("own Academic"));
}

/// An app's own theme doesn't know the names that only the plugin has. They are still what the plugin says.
#[test]
fn a_theme_from_nothing_keeps_the_names_of_a_plugin() {
    let app = PROFILE.to_owned() + "\ntheme Own { colors { page: #ABCDEF } }\n";
    let phone = phone(&app, &window(400, false));
    assert_eq!(behind(&phone, "Profile"), 0xab_cdef);
    let [title, section] = ["Profile", "Academic"].map(|it| phone.place(it));
    assert_eq!(section[1] - title[1] - title[3], 28);
    assert_eq!(section[3], 18, "the letters of `.strong`");
}

#[test]
fn what_a_theme_cannot_build() {
    let wrong = |view: &str| {
        let app =
            format!("{PROFILE}\ntheme Mine from design.Calm {{ view {view} {{ text(\"x\") }} }}\n");
        checked(&app, &[DESIGN, LOUD]).err().expect(view)
    };
    let private = wrong("design.sheet(title: text)");
    assert!(private.contains("`design.sheet` is private"), "{private}");
    let missing = wrong("design.nothing()");
    assert!(missing.contains("nothing"), "{missing}");
    let inputs = wrong("design.detail(label: text)");
    assert!(
        inputs.contains("write `view design.detail(label: text, value: text) { }`"),
        "{inputs}"
    );
    let twice = "design.item(label: text, note: text = \"\", run: () -> nil) { }\n  view design.item(label: text, note: text = \"\", run: () -> nil)";
    assert!(wrong(twice).contains("twice"));
}

/// Text on its fill can be read by day and by night, also in the theme that comes from it.
#[test]
fn nothing_in_it_is_worth_a_warning() {
    for (own, others) in [(DESIGN, vec![]), (LOUD, vec![DESIGN])] {
        checked(own.1, &others).unwrap_or_else(|errors| panic!("{errors}"));
    }
}
