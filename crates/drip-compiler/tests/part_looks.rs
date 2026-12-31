//! W11: built-in parts warn when given a look field the engine ignores.

use drip_compiler::{Source, check};

fn w11(code: &str) -> Vec<String> {
    w11_with(code, false)
}

fn w11_plugin(code: &str) -> Vec<String> {
    w11_with(code, true)
}

fn w11_with(code: &str, plugin: bool) -> Vec<String> {
    let sources = [Source {
        name: "app",
        text: code,
        plugin,
    }];
    let files = [("app", code)];
    let checked = check(&sources);
    let errors: Vec<String> = checked
        .errors
        .iter()
        .filter(|e| !e.warning)
        .map(|e| e.show_in(&files))
        .collect();
    assert!(
        errors.is_empty(),
        "unexpected non-warning errors:\n{}",
        errors.join("\n")
    );
    checked
        .errors
        .iter()
        .filter(|e| e.code == "W11")
        .map(|e| e.show_in(&files))
        .collect()
}

#[test]
fn box_card_column_row_and_grid() {
    let clean = r#"
view V() {
  box(pad: 8, gap: 4, align: .center, justify: .between, fill: .card, corners: 8, border: 1, shadow: 4, clip: true, ink: .ink, font: .body, enter: .Grow, exit: .Fade, transition: 100ms, scale: 1.0, move_x: 0, move_y: 0, rotate: 0) { }
  card(pad: 8, gap: 4, align: .center, justify: .center, fill: .card, corners: 8) { }
  column(pad: 8, gap: 4, align: .center, justify: .center, fill: .card, ink: .accent, font: .title) { }
  row(pad: 8, gap: 4, align: .baseline, justify: .between, fill: .card, ink: .accent, font: .body) { }
  grid(2, pad: 8, gap: 4, align: .center, justify: .center, fill: .card) { }
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    for part in ["box", "card", "column", "row"] {
        let code = format!("view V() {{ {part}(text_align: .center, lines: 2) {{ }} }}");
        let got = w11(&code);
        assert_eq!(got.len(), 2, "{part}: {got:?}");
        assert!(got[0].contains("`text_align`") && got[0].contains(part));
        assert!(got[1].contains("`lines`") && got[1].contains(part));
    }

    let grid_bad = "view V() { grid(2, text_align: .center, lines: 2) { } }";
    let got = w11(grid_bad);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].contains("`text_align`") && got[0].contains("`grid`"));
    assert!(got[1].contains("`lines`") && got[1].contains("`grid`"));
}

#[test]
fn stack_arranged_and_labels() {
    let clean = r#"
fn one(a: Area) -> Placed { Placed { parts: [] } }
fn pos(w: num, h: num) -> [Anchor] { [] }
view V() {
  stack(align: .center, justify: .center, fill: .card, corners: 8) { }
  arranged(one, one, gap: 8, fill: .card, corners: 8) { }
  labels(pos, gap: 4, fill: .card, corners: 8) { }
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    let bad = r#"
fn one(a: Area) -> Placed { Placed { parts: [] } }
fn pos(w: num, h: num) -> [Anchor] { [] }
view V() {
  stack(gap: 8) { }
  arranged(one, one, align: .center, justify: .center) { }
  labels(pos, align: .center, justify: .center) { }
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 5, "{got:?}");
    assert!(got[0].contains("`gap`") && got[0].contains("`stack`"));
    assert!(got[1].contains("`align`") && got[1].contains("`arranged`"));
    assert!(got[2].contains("`justify`") && got[2].contains("`arranged`"));
    assert!(got[3].contains("`align`") && got[3].contains("`labels`"));
    assert!(got[4].contains("`justify`") && got[4].contains("`labels`"));
}

#[test]
fn button_and_input() {
    let clean = r#"
view V() {
  button("Go", pad: 8, align: .center, justify: .center, fill: .accent, ink: .on_accent, font: .body, text_align: .center, lines: 1, corners: 8) { }
  input("hi", pad: 8, fill: .card, ink: .ink, font: .body, lines: 3, border: 1, corners: 8) { _ => }
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    let bad = r#"
view V() {
  button("Go", gap: 4) { }
  input("hi", gap: 4, text_align: .center) { _ => }
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got[0].contains("`gap`") && got[0].contains("`button`"));
    assert!(got[1].contains("`gap`") && got[1].contains("`input`"));
    assert!(got[2].contains("`text_align`") && got[2].contains("`input`"));
}

#[test]
fn above_and_themed() {
    let clean = r#"
theme Paper { colors { page: #FFFFFF } }
view V() {
  above(close: () => { }, fill: .card, ink: .ink, border: 1, enter: .Fade) { text("x") }
  themed(Paper, pad: 8, fill: .page, ink: .ink, border: 1) { text("x") }
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    let bad = r#"
theme Paper { colors { page: #FFFFFF } }
view V() {
  above(close: () => { }, font: .title) { text("x") }
  themed(Paper, font: .title) { text("x") }
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].contains("`font`") && got[0].contains("`above`"));
    assert!(got[1].contains("`font`") && got[1].contains("`themed`"));
}

#[test]
fn scroll_and_list() {
    let clean = r#"
view V(xs: [text]) {
  scroll(pad: 8, gap: 4, align: .center, justify: .start, ink: .ink, font: .body, enter: .Slide, transition: 100ms) { text("a") }
  list(xs, pad: 8, gap: 4, align: .center, justify: .start, ink: .ink, font: .body, enter: .Slide) { x => text(x) }
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    let bad = r#"
view V(xs: [text]) {
  scroll(fill: .card, corners: 8, opacity: 0.5, enter: .Fade) { text("a") }
  list(xs, fill: .card, border: 1, scale: 0.9, exit: .Grow) { x => text(x) }
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 8, "{got:?}");
    assert!(
        got.iter()
            .any(|m| m.contains("`fill`") && m.contains("`scroll`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`corners`") && m.contains("`scroll`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`opacity`") && m.contains("`scroll`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`enter: .Fade`") && m.contains("`scroll`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`fill`") && m.contains("`list`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`border`") && m.contains("`list`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`scale`") && m.contains("`list`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`exit: .Grow`") && m.contains("`list`"))
    );
}

#[test]
fn text_counting_paragraph_and_link() {
    let clean = r#"
view V() {
  text("Hi", pad: 4, width: .fill, fill: .card, opacity: 0.8, ink: .ink, font: .title, text_align: .center, lines: 2, enter: .Fade, exit: .Slide, transition: 100ms)
  counting(42, pad: 4, fill: .card, opacity: 0.8, ink: .ink, font: .title, text_align: .end, lines: 1, enter: .Fade, transition: 200ms)
  paragraph(pad: 4, opacity: 0.9, ink: .ink, font: .body, text_align: .center, lines: 3, enter: .Fade) { text("a") }
  link("go", pad: 4, fill: .card, opacity: 0.9, ink: .accent, font: .body, text_align: .start, lines: 1, enter: .Fade) { }
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    let bad = r#"
view V() {
  text("Hi", corners: 8, border: 1, enter: .Grow)
  counting(42, corners: 8, exit: .Grow)
  paragraph(fill: .card, corners: 8) { text("a") }
  link("go", corners: 8, scale: 1.1) { }
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 9, "{got:?}");
    assert!(
        got.iter()
            .any(|m| m.contains("`corners`") && m.contains("`text`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`border`") && m.contains("`text`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`enter: .Grow`") && m.contains("`text`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`corners`") && m.contains("`counting`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`exit: .Grow`") && m.contains("`counting`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`fill`") && m.contains("`paragraph`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`corners`") && m.contains("`paragraph`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`corners`") && m.contains("`link`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`scale`") && m.contains("`link`"))
    );
}

#[test]
fn canvas_image_icon_space_and_phone() {
    let clean = r#"
view V(pic: Image) {
  canvas("c", width: 80, height: 80, pad: 4, opacity: 0.5, enter: .Fade, transition: 100ms) { w, h => [] }
  image(pic, width: 64, height: 64, pad: 4, corners: 12, enter: .Slide, transition: 100ms)
  icon("check", width: 24, height: 24, pad: 2, corners: 4, ink: .accent, font: .body, enter: .Slide)
  space(width: 12, height: 12, pad: 2, least_width: 4)
}
"#;
    assert!(w11(clean).is_empty(), "{:?}", w11(clean));

    let bad = r#"
view V(pic: Image) {
  canvas("c", fill: .card, corners: 8, ink: .ink, enter: .Grow) { w, h => [] }
  image(pic, fill: .card, opacity: 0.5, border: 1, ink: .ink, enter: .Fade)
  icon("check", fill: .card, opacity: 0.5, enter: .Fade)
  space(fill: .card, gap: 4, enter: .Slide)
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 15, "{got:?}");
    assert!(
        got.iter()
            .any(|m| m.contains("`fill`") && m.contains("`canvas`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`enter: .Grow`") && m.contains("`canvas`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`opacity`") && m.contains("`image`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`enter: .Fade`") && m.contains("`image`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`opacity`") && m.contains("`icon`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`fill`") && m.contains("`space`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`enter`") && m.contains("`space`"))
    );

    let phone_clean = r#"
pub view MapView() {
  phone("Map", width: .fill, height: 200, pad: 4, enter: .Slide)
  phone("Overlay", width: .fill, height: 200, fill: .card, corners: 8, enter: .Slide) { text("on") }
}
"#;
    assert!(
        w11_plugin(phone_clean).is_empty(),
        "{:?}",
        w11_plugin(phone_clean)
    );

    let phone_bad = r#"
pub view MapView() {
  phone("Map", fill: .card, corners: 8, enter: .Fade)
  phone("Overlay", text_align: .center, enter: .Fade) { text("on") }
}
"#;
    let got = w11_plugin(phone_bad);
    assert_eq!(got.len(), 5, "{got:?}");
    assert!(
        got.iter()
            .any(|m| m.contains("`fill`") && m.contains("`phone`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`corners`") && m.contains("`phone`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`text_align`") && m.contains("`phone`"))
    );
    assert!(
        got.iter()
            .any(|m| m.contains("`enter: .Fade`") && m.contains("`phone`"))
    );
}

#[test]
fn non_drawing_parts_warn_on_looks() {
    let bad = r#"
view V() {
  box {
    says(.Heading, "Hi", pad: 4)
    tap(fill: .card) { }
    hold(opacity: 0.5) { }
  }
  box {
    action("Go", corners: 4) { }
  }
}
"#;
    let got = w11(bad);
    assert_eq!(got.len(), 4, "{got:?}");
    assert!(got[0].contains("`says`"));
    assert!(got[1].contains("`tap`"));
    assert!(got[2].contains("`hold`"));
    assert!(got[3].contains("`action`"));
}

#[test]
fn named_looks_default_looks_behaviors_pressed_and_unknown_values() {
    // Named look points at the use and names the look.
    let named = r#"
look text.chip { corners: 8  pad: 4 }
view V(ok: bool) {
  text("Hi", .chip)
  text("Alt", if ok { .chip } else { .title })
}
"#;
    let got = w11(named);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[0].contains("`corners` in `text.chip` does nothing on a `text`")
            && got[0].contains(".chip")
            && got[0].contains("put it into a `row` or `box`"),
        "{}",
        got[0]
    );

    // Sub-part named look used on a text inside a view.
    let sub = r#"
look Badge.chip { border: 1 }
view Badge() { text("x", .chip) }
"#;
    let got = w11(sub);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].contains("`border` in `Badge.chip` does nothing on a `text`"),
        "{}",
        got[0]
    );

    // Unnamed default look on a built-in part.
    let default_look = r#"
look text { corners: 8 }
view V() { text("Hi") }
"#;
    let got = w11(default_look);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].contains("`corners` does nothing on a `text`"),
        "{}",
        got[0]
    );

    // `look { .. }` inside a behavior applied to a built-in part.
    let beh = r#"
behavior Tilt() { look { fill: .card  rotate: 5 } }
view V() {
  scroll {
    Tilt()
    text("a")
  }
}
"#;
    let got = w11(beh);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[0].contains("`fill` from `Tilt` does nothing on a `scroll`"),
        "{}",
        got[0]
    );
    assert!(
        got[1].contains("`rotate` from `Tilt` does nothing on a `scroll`"),
        "{}",
        got[1]
    );

    // Theme override of a named look warns at its use on a built-in part.
    let themed_look = r#"
theme Paper {
  colors { page: #FFFFFF }
  look text.note { corners: 6 }
}
view V() {
  text("Hi", .note)
}
"#;
    let got = w11(themed_look);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].contains("`corners` in `text.note` does nothing on a `text`"),
        "{}",
        got[0]
    );

    // `pressed` only changes some fields of boxes, and nothing on plain parts.
    let pressed = r#"
look card.bad_press { pressed { border: 2  scale: 0.96  corners: 8  move_y: 2  rotate: 3 } }
look text.bad_press { pressed { opacity: 0.5 } }
view V() {
  card(.bad_press) { text("x", .bad_press) }
}
"#;
    let got = w11(pressed);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[0].contains("`border` in `pressed` of `card.bad_press`"),
        "{}",
        got[0]
    );
    assert!(
        got[1].contains("`pressed` in `text.bad_press` does nothing on a `text`"),
        "{}",
        got[1]
    );

    // Dynamic motion (unknown without running) and composite/user views stay silent.
    let silent = r#"
view MyChip(label: text) { text(label) }
view V(m: Motion) {
  text("Hi", enter: m)
  image(picture("a.png"), exit: m)
  MyChip("Hi", corners: 8, fill: .card, border: 1)
}
"#;
    assert!(w11(silent).is_empty(), "{:?}", w11(silent));
}

#[test]
fn an_unused_look_names_the_one_chosen_in_the_view() {
    let text = r#"
look text.tab { opacity: 0.5 }
look Bar.tab { opacity: 0.8 }
view Bar() { text("Tab", .tab) }
screen Home() { Bar() }
fn main() { go(Home()) }
"#;
    let checked = check(&[Source {
        name: "main",
        text,
        plugin: false,
    }]);
    let warning = checked.errors.iter().find(|e| e.code == "W03").unwrap();
    let shown = warning.show_in(&[("main", text)]);
    assert!(
        shown.contains("Bar.tab") && shown.contains("rename `text.tab`"),
        "{shown}"
    );
}
