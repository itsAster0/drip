//! From parts to nodes: what each one looks like, and where it goes in the tree.

use super::super::looks::{DARK, Got, LESS_MOTION, PRESSED, Set};
use super::*;
use crate::layout::{
    Align, Color, Content, Kind, Look, Motion, Paragraph, Piece, Pressed, Role, Says, Size, Style,
    TextAlign, Values, hears,
};
use drip_code::views::{Told, named, number_of};

/// How many inputs a part has before what is written of its look. The first two are the site and the look.
fn inputs(means: Means) -> usize {
    match means {
        Means::Text | Means::Button => 4,
        Means::Space | Means::Tap | Means::Themed => 3,
        Means::List => 5,
        _ => 2,
    }
}

fn part_name(means: Means) -> &'static str {
    match means {
        Means::Holder(Kind::Box) => "box",
        Means::Holder(Kind::Row) => "row",
        Means::Holder(Kind::Stack) => "stack",
        Means::Holder(_) => "column",
        Means::Card => "card",
        Means::Text => "text",
        Means::Space => "space",
        Means::Button => "button",
        Means::List => "list",
        _ => "",
    }
}

/// One text and how it's drawn.
struct Words<'a> {
    text: &'a str,
    bold: bool,
    set: &'a Set,
    worn: Worn,
}

impl Views {
    /// A new node for a part, which isn't in the tree yet.
    pub(super) fn node(&self, tree: &mut Tree, means: Means) -> Id {
        let text = || Content::Text(Paragraph::default());
        match means {
            Means::Holder(kind) => tree.add(kind),
            Means::Card => tree.add(Kind::Box),
            Means::Themed => tree.add(Kind::Column),
            Means::Text => tree.add_leaf(text()),
            Means::Space => tree.add(Kind::Space),
            Means::Button => {
                let node = tree.add(Kind::Box);
                let label = tree.add_leaf(text());
                tree.insert(node, 0, label).expect("both are new");
                tree.set_hears(node, hears::TAP).expect("a box hears taps");
                node
            }
            Means::List => {
                let node = tree.add(Kind::Scroll { across: false });
                tree.set_hears(node, hears::SCROLLING)
                    .expect("it's a scroll");
                node
            }
            _ => NONE,
        }
    }

    /// Works out the looks of all parts of a view that is in the tree, and passes on what goes down.
    pub(super) fn dress(&mut self, tree: &mut Tree, v: u32) {
        // Each holder that is open: where it ends, and what those inside wear.
        let mut around = [(u32::MAX, self.view(v).worn); layout::MAX_DEPTH];
        let mut depth = 0;
        for at in 0..self.view(v).parts.len() {
            while around[depth].0 <= at as u32 {
                depth -= 1;
            }
            let worn = around[depth].1;
            let part = self.view(v).parts[at];
            if part.means == Means::View {
                self.wear(tree, part.of, worn);
            }
            if part.node == NONE {
                continue;
            }
            let inside = self.dress_part(tree, v, part, worn);
            if part.means == Means::List {
                self.lists[part.of as usize]
                    .as_mut()
                    .expect("its rows")
                    .worn = inside;
                for row in 0..self.rows(part.of).len() {
                    self.wear(tree, self.rows(part.of).view(row), inside);
                }
            }
            if part.end > at as u32 + 1 && depth + 1 < around.len() {
                depth += 1;
                around[depth] = (part.end, inside);
            }
        }
    }

    /// Dresses a view inside another one, when something for it changed. One that will be drawn is dressed then.
    fn wear(&mut self, tree: &mut Tree, v: u32, worn: Worn) {
        if v != NONE && self.view(v).worn != worn {
            self.view_mut(v).worn = worn;
            if !self.view(v).stale {
                self.dress(tree, v);
            }
        }
    }

    /// All that can be seen, after another theme.
    pub(super) fn dress_all(&mut self, tree: &mut Tree) {
        for v in 0..self.all.len() as u32 {
            if self.all[v as usize].as_ref().is_some_and(|it| !it.stale) {
                self.dress(tree, v);
            }
        }
    }

    /// The page that all parts of a screen are on.
    pub(super) fn page(&mut self, tree: &mut Tree) -> Id {
        let node = tree.add(Kind::Column);
        let values = Values {
            size: [Size::Fill(1.0); 2],
            ..Values::default()
        };
        let look = Look {
            fill: self.looks.color_of(0, named("page")),
            ..Look::default()
        };
        tree.set_values(node, values).expect("it was just made");
        tree.set_look(node, Some(look)).expect("it holds others");
        tree.insert(WINDOW, usize::MAX, node)
            .expect("the window has room");
        node
    }

    fn dress_part(&mut self, tree: &mut Tree, v: u32, part: Part, worn: Worn) -> Worn {
        let line = part.line as usize;
        let looks = &mut self.looks;
        let view = self.all[v as usize].as_ref().expect("it's dressed");
        let tale = &view.tale;
        let mut own = Set::NOTHING;
        looks.read(&mut tale.inputs(line).skip(inputs(part.means)), &mut own);
        let (kind, name) = (number_of(part_name(part.means)), tale.int(line, 1));
        let (mut set, mut pressed) = (own, own);
        looks.fill(&mut set, worn.theme, kind, name, looks.now);
        looks.fill(&mut pressed, worn.theme, kind, name, looks.now | PRESSED);
        let mut inside = Worn {
            theme: worn.theme,
            ink: set.int("ink").unwrap_or(worn.ink),
            font: set.got("font").or(worn.font),
        };
        if part.means == Means::Themed {
            // Nothing from the theme around it goes on inside.
            inside = Worn::of(tale.int(line, 2));
        }

        // A list can't be as tall as its rows.
        let usual = match part.means {
            Means::List => Size::Fill(1.0),
            _ => Size::Fit,
        };
        let mut values = Values {
            pad: [[looks.space(worn.theme, &set, "pad"); 2]; 2],
            gap: looks.space(worn.theme, &set, "gap"),
            size: ["width", "height"].map(|it| set.size(it).unwrap_or(usual)),
            align: set.align("align"),
            justify: set.justify(),
            ..Values::default()
        };
        if part.means == Means::Button && set.got("align").is_none() {
            values.align = Some(Align::Centre);
        }
        if part.means == Means::Space
            && let Told::Num(size) = tale.input(line, 2)
            && size != 0.0
        {
            values.size = [Size::Fixed(size as f32); 2];
        }
        tree.set_values(part.node, values).expect("it's there");
        let time = set.int("transition").unwrap_or(0).clamp(0, 60_000);
        let motion = if time == 0 {
            0
        } else {
            tree.motion_for(ease(time))
        };
        tree.set_motion(part.node, motion).expect("it's there");

        if matches!(part.means, Means::Text | Means::Button) {
            let words = Words {
                text: tale.text(line, 2),
                bold: part.means == Means::Text && tale.input(line, 3) == Told::Bool(true),
                set: &set,
                worn: inside,
            };
            let mut node = part.node;
            if part.means == Means::Button {
                if tree.says(node).is_none_or(|it| it.label != words.text) {
                    let says = Says {
                        role: Role::Button,
                        label: words.text.to_owned(),
                        ..Says::default()
                    };
                    tree.set_says(node, Some(says)).expect("it's a box");
                }
                node = tree.kids(node)[0];
            }
            dress_text(tree, node, looks, self.font_scale, &words);
        }
        if !matches!(part.means, Means::Text | Means::List | Means::Space) {
            let look = look(looks, tree.unit(), worn.theme, &set, &pressed);
            let look = (look != Look::default()).then_some(look);
            tree.set_look(part.node, look).expect("it holds others");
        }
        inside
    }

    /// The nodes of these parts, and of the views among them.
    fn nodes(&self, v: u32, from: u32, to: u32, found: &mut Vec<Id>) {
        let mut at = from;
        while at < to {
            let part = self.view(v).parts[at as usize];
            if part.means == Means::View && part.of != NONE {
                let all = self.view(part.of).parts.len() as u32;
                self.nodes(part.of, 0, all, found);
            } else if part.node != NONE {
                found.push(part.node);
            }
            at = part.end;
        }
    }

    /// Puts nodes where their parts are. Those that are gone were removed before.
    fn put_inside(&mut self, tree: &mut Tree, holder: Id, v: u32, from: u32, to: u32) {
        let mut kids = std::mem::take(&mut self.kids);
        self.nodes(v, from, to, &mut kids);
        let mut at = 0;
        for &kid in &kids {
            // A tree that is too deep doesn't take it, and then it can't be seen.
            if tree.kids(holder).get(at) == Some(&kid) || tree.insert(holder, at, kid).is_ok() {
                at += 1;
            }
        }
        kids.clear();
        self.kids = kids;
    }

    /// After a view was drawn, with all that is inside it.
    pub(super) fn put_parts(&mut self, tree: &mut Tree, v: u32) {
        for at in 0..self.view(v).parts.len() as u32 {
            let part = self.view(v).parts[at as usize];
            if part.means.holds() && part.node != NONE {
                self.put_inside(tree, part.node, v, at + 1, part.end);
            }
        }
    }

    /// The same for the holder around it, when only the view was drawn.
    pub(super) fn put_view(&mut self, tree: &mut Tree, v: u32) {
        let (holder, of, from, to) = self.holder(v);
        if holder != NONE {
            self.put_inside(tree, holder, of, from, to);
        }
    }

    /// The node that the parts of a view go into, whose part that is, and which parts are in it.
    fn holder(&self, v: u32) -> (Id, u32, u32, u32) {
        let view = self.view(v);
        if view.root != NONE || view.parent == NONE {
            return (view.root, v, 0, view.parts.len() as u32);
        }
        let parts = &self.view(view.parent).parts;
        let mut own = parts.iter();
        let own = own.position(|it| it.means == Means::View && it.of == v);
        let own = own.expect("its parent told it");
        match around(parts, own) {
            Some(at) => (parts[at].node, view.parent, at as u32 + 1, parts[at].end),
            None => self.holder(view.parent),
        }
    }

    /// What a `tap` of this view makes react.
    pub(super) fn tapped(&self, v: u32, at: usize) -> Id {
        let parts = &self.view(v).parts;
        around(parts, at).map_or_else(|| self.holder(v).0, |it| parts[it].node)
    }

    /// Takes a view out of the tree, with those inside it. Their state stays. Says whether there is any.
    pub(super) fn sleep(&mut self, tree: &mut Tree, v: u32) -> bool {
        let view = self.view_mut(v);
        view.stale = true;
        let mut any = view.scope.is_some();
        let _ = tree.remove(std::mem::replace(&mut view.root, NONE));
        for at in 0..self.view(v).parts.len() {
            let part = &mut self.view_mut(v).parts[at];
            let (node, of, means) = (part.node, part.of, part.means);
            part.node = NONE;
            let _ = tree.remove(node);
            if of == NONE {
                continue;
            }
            if means == Means::View {
                any |= self.sleep(tree, of);
                continue;
            }
            let rows = self.lists[of as usize].as_mut().expect("its rows");
            rows.node = NONE;
            if let Some(list) = &mut rows.list {
                list.leave();
            }
            for row in 0..rows.len() {
                let view = self.rows(of).view(row);
                any |= view != NONE && self.sleep(tree, view);
            }
        }
        self.taps.retain(|it| it.1 != v);
        any
    }

    /// What holds for the whole window.
    pub(super) fn set_now(&mut self, dark: bool, less_motion: bool) {
        let bit = |is: bool, bit| if is { bit } else { 0 };
        self.looks.now = bit(dark, DARK) | bit(less_motion, LESS_MOTION);
    }
}

/// The holder around a part in the same view.
fn around(parts: &[Part], at: usize) -> Option<usize> {
    (0..at).rev().find(|&it| parts[it].end > at as u32)
}

fn ease(ms: i64) -> Motion {
    Motion::Time {
        ms: ms as f32,
        curve: [0.25, 0.1, 0.25, 1.0],
    }
}

/// How a box is drawn, also while a finger is on it.
fn look(looks: &mut Looks, unit: f32, theme: i64, set: &Set, pressed: &Set) -> Look {
    let border = set.plain("border").unwrap_or(0.0) * unit;
    let shadow = match set.got("shadow") {
        Some(Got::Case(0, depth)) => depth as f32 * unit,
        _ => 0.0,
    };
    let mut look = Look {
        fill: looks.color(theme, set, "fill"),
        corners: [looks.corner(theme, set) * unit; 4],
        border,
        shadow,
        shadow_down: shadow / 2.0,
        opacity: set.plain("opacity").unwrap_or(1.0),
        scale: set.plain("scale").unwrap_or(1.0),
        blur: set.plain("blur").unwrap_or(0.0) * unit,
        ..Look::default()
    };
    if border > 0.0 {
        look.border_color = looks.color_of(theme, set.int("ink").unwrap_or(named("ink")));
    }
    if shadow > 0.0 {
        look.shadow_color = Color::Is(0x4000_0000);
    }
    let press = Pressed {
        opacity: pressed.plain("opacity").unwrap_or(1.0),
        scale: pressed.plain("scale").unwrap_or(1.0),
        fill: looks.color(theme, pressed, "fill"),
    };
    if (press.opacity, press.scale, press.fill) != (look.opacity, look.scale, look.fill) {
        look.pressed = Some(press);
    }
    look
}

fn dress_text(tree: &mut Tree, node: Id, looks: &mut Looks, font_scale: f32, words: &Words) {
    let color = looks.color_of(words.worn.theme, words.worn.ink);
    let (font, size, heavy) = looks.font_of(words.worn.theme, words.worn.font);
    let size = size * tree.unit() * font_scale;
    let weight = if words.bold || heavy { 700 } else { 400 };
    let align = match words.set.int("text_align") {
        Some(1) => TextAlign::Centre,
        Some(2) => TextAlign::End,
        _ => TextAlign::Start,
    };
    let lines = words.set.int("lines").unwrap_or(0).clamp(0, 1000) as u16;
    // Most are as before, and then there is nothing to make.
    if let Some(Content::Text(old)) = tree.content_of(node)
        && let [piece] = &*old.pieces
        && (old.align, old.lines, &*piece.text) == (align, lines, words.text)
        && (piece.style.size, piece.style.weight) == (size, weight)
        && (piece.style.color, &*piece.style.font) == (color, font)
    {
        return;
    }
    let style = Style {
        font: font.to_owned(),
        size,
        weight,
        color,
        ..Style::default()
    };
    let text = Content::Text(Paragraph {
        style: style.clone(),
        align,
        lines,
        pieces: vec![Piece {
            text: words.text.to_owned(),
            style,
        }],
    });
    tree.set_content(node, text).expect("it's a text");
}
