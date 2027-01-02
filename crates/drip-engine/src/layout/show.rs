//! The screen as text, for people and for tests: a line for each node, with what is inside it further to the right. What
//! has its usual value is left out.

use super::screen::{Screen, Shown};
use super::wire::{
    Color, Effect, Enter, Form, Input, InputKind, Look, Paragraph, Purpose, Role, Says,
};
use super::{Content, Id, WINDOW, hears};
use std::fmt::{Display, Formatter, Result};

impl Display for Screen {
    fn fmt(&self, f: &mut Formatter) -> Result {
        show(self, WINDOW, 0, f)
    }
}

fn show(screen: &Screen, id: Id, depth: usize, f: &mut Formatter) -> Result {
    let node = &screen.nodes[&id];
    write!(f, "{:1$}", "", depth * 2)?;
    if id == WINDOW {
        f.write_str("window")?;
    } else {
        let name = match node.part {
            1 => "box",
            2 => "text",
            3 => "image",
            4 => "canvas",
            5 => "input",
            6 => "scroll",
            7 => "phone",
            8 => "holder",
            _ => "counting",
        };
        let [x, y, width, height] = node.place;
        write!(f, "{name} {x},{y} {width}x{height}")?;
    }
    if let Some(content) = &node.content {
        show_content(content, f)?;
    }
    if let Some((across, clip_cross, bars, [width, height])) = node.scroll {
        let way = if across { "across" } else { "down" };
        let [x, y] = node.scrolled;
        write!(f, " {way} inside={width}x{height} at={x},{y}")?;
        if !clip_cross {
            f.write_str(" !clip_cross")?;
        }
        if bars {
            f.write_str(" bars")?;
        }
    }
    show_look(&node.look, f)?;
    show_hears(node, f)?;
    show_says(&node.says, f)?;
    if node.zoom != [1.0; 2] {
        write!(f, " zoom={} of {}", node.zoom[1], node.zoom[0])?;
    }
    if !node.effects.is_empty() {
        f.write_str(" effects=")?;
        for (i, effect) in node.effects.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            match effect {
                Effect::Blur(r) => write!(f, "blur({r})")?,
                Effect::Colors(_) => f.write_str("colors")?,
                Effect::Shader(p) => write!(f, "shader({p})")?,
            }
        }
    }
    for name in &node.offers {
        write!(f, " offers={name:?}")?;
    }
    if !node.tip.is_empty() {
        write!(f, " tip={:?}", node.tip)?;
    }
    if !node.carries.is_empty() {
        write!(f, " carries={:?}", node.carries)?;
    }
    show_moves(node, f)?;
    if id == screen.focus && id != WINDOW {
        f.write_str(" focus")?;
    }
    f.write_str("\n")?;
    for &kid in &node.kids {
        show(screen, kid, depth + 1, f)?;
    }
    Ok(())
}

fn show_content(content: &Content, f: &mut Formatter) -> Result {
    match content {
        Content::Text(words) | Content::Counting { words, .. } => show_text(words, f),
        Content::Image {
            source,
            fit,
            tint,
            corners,
        } => {
            write!(f, " {source:?} {}", format!("{fit:?}").to_lowercase())?;
            let [a, b, c, d] = *corners;
            if *corners != [a; 4] {
                write!(f, " corners {a},{b},{c},{d}")?;
            } else if a > 0.0 {
                write!(f, " corners {a}")?;
            }
            show_color("tint", *tint, f)
        }
        Content::Canvas(shapes) => {
            for shape in shapes {
                let form = match shape.form {
                    Form::Line(_) => "line",
                    Form::Rectangle(_) => "rectangle",
                    Form::Circle(_) => "circle",
                    Form::Path(_) => "path",
                    Form::Joined { .. } => "joined",
                };
                write!(f, " {form}")?;
            }
            Ok(())
        }
        Content::Input(input) => show_input(input, f),
        Content::Phone { name, data } => write!(f, " {name:?} {} bytes", data.len()),
    }
}

fn show_text(paragraph: &Paragraph, f: &mut Formatter) -> Result {
    let text: String = paragraph
        .pieces
        .iter()
        .map(|piece| piece.text.as_str())
        .collect();
    write!(f, " {text:?}")?;
    let style = paragraph
        .pieces
        .first()
        .map_or(&paragraph.style, |piece| &piece.style);
    write!(f, " size={}", style.size)?;
    if style.weight != 400 {
        write!(f, " weight={}", style.weight)?;
    }
    show_color("color", style.color, f)?;
    show_color("behind", style.behind, f)?;
    for piece in paragraph.pieces.iter().filter(|it| it.link > 0) {
        write!(f, " link={:?}", piece.text)?;
    }
    Ok(())
}

fn show_input(input: &Input, f: &mut Formatter) -> Result {
    // Never a password, also not how long it is.
    match (input.is_hidden(), input.value.is_empty()) {
        (true, false) => f.write_str(" (a password)")?,
        _ => write!(f, " {:?}", input.value)?,
    }
    if !input.hint.is_empty() {
        write!(f, " hint={:?}", input.hint)?;
    }
    if input.kind != InputKind::Text {
        write!(f, " kind={}", format!("{:?}", input.kind).to_lowercase())?;
    }
    if input.purpose != Purpose::Any {
        write!(f, " for={}", format!("{:?}", input.purpose).to_lowercase())?;
    }
    if input.enter != Enter::Auto {
        write!(f, " enter={}", format!("{:?}", input.enter).to_lowercase())?;
    }
    if input.most > 0 {
        write!(f, " most={}", input.most)?;
    }
    if !input.on {
        f.write_str(" off")?;
    }
    Ok(())
}

fn show_look(look: &Look, f: &mut Formatter) -> Result {
    let usual = Look::default();
    show_color("fill", look.fill, f)?;
    show_color("gradient", look.gradient, f)?;
    if look.corners != usual.corners {
        let [a, b, c, d] = look.corners;
        if look.corners == [a; 4] {
            write!(f, " corners={a}")?;
        } else {
            write!(f, " corners={a},{b},{c},{d}")?;
        }
    }
    for (name, value, usual) in [
        ("border", look.border, usual.border),
        ("border_dash", look.border_dash, usual.border_dash),
        ("shadow", look.shadow, usual.shadow),
        ("opacity", look.opacity, usual.opacity),
        ("scale", look.scale, usual.scale),
        ("right", look.shift[0], 0.0),
        ("down", look.shift[1], 0.0),
        ("turn", look.turn, 0.0),
        ("blur", look.blur, usual.blur),
    ] {
        if value != usual {
            write!(f, " {name}={value}")?;
        }
    }
    if look.cut_off {
        f.write_str(" cut_off")?;
    }
    if look.cut_top != 0.0 {
        write!(f, " cut_top={}", look.cut_top)?;
    }
    if look.cut_bottom != 0.0 {
        write!(f, " cut_bottom={}", look.cut_bottom)?;
    }
    if look.pressed.is_some() {
        f.write_str(" pressed")?;
    }
    Ok(())
}

fn show_color(name: &str, color: Color, f: &mut Formatter) -> Result {
    match color {
        Color::None => Ok(()),
        Color::Is(value) => write!(f, " {name}=#{value:08x}"),
        Color::Named(place) => write!(f, " {name}={place}"),
        Color::Shader(place) => write!(f, " {name}=shader({place})"),
    }
}

fn show_hears(node: &Shown, f: &mut Formatter) -> Result {
    let names = [
        (hears::TAP, "tap"),
        (hears::LONG, "long"),
        (hears::DRAG_ACROSS, "drag_across"),
        (hears::DRAG_DOWN, "drag_down"),
        (hears::SCROLLING, "scrolling"),
        (hears::AFTER_SCROLLS, "after_scrolls"),
        (hears::TOUCH, "touch"),
        (hears::TAP_TWICE, "tap_twice"),
        (hears::STROKES, "strokes"),
        (hears::TAKES, "takes"),
    ];
    let heard: Vec<&str> = names
        .iter()
        .filter(|(bit, _)| node.hears & bit != 0)
        .map(|&(_, name)| name)
        .collect();
    if heard.is_empty() {
        Ok(())
    } else {
        write!(f, " hears={}", heard.join(","))
    }
}

fn show_moves(node: &Shown, f: &mut Formatter) -> Result {
    for follow in &node.follows {
        let (what, along) = (follow.what, follow.along);
        let points = follow.points.len();
        write!(f, " {what:?}~{along:?}:{points}")?;
    }
    if node.slip > 0.0 {
        let place = if node.slipped { "away" } else { "there" };
        write!(f, " slips={} {place}", node.slip)?;
        if node.slip_first {
            f.write_str(" first")?;
        }
        if node.slip_stay {
            f.write_str(" stay")?;
        }
    }
    if let Some((places, at)) = &node.rest {
        write!(f, " rests={at} of {places:?}")?;
    }
    Ok(())
}

fn show_says(says: &Says, f: &mut Formatter) -> Result {
    if says.role != Role::None {
        write!(f, " role={}", format!("{:?}", says.role).to_lowercase())?;
    }
    let states = [
        "can_be_on",
        "on",
        "selected",
        "disabled",
        "hidden",
        "over",
        "live",
    ];
    for (i, name) in states.iter().enumerate() {
        if says.state & 1 << i != 0 {
            write!(f, " {name}")?;
        }
    }
    if !says.label.is_empty() {
        write!(f, " says={:?}", says.label)?;
    }
    if !says.value.is_empty() {
        write!(f, " value={:?}", says.value)?;
    }
    Ok(())
}
