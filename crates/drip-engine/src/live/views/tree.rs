//! From parts to nodes: what each one looks like, and where it goes in the tree.

use super::super::looks::{
    DARK, DISABLED, EffectItem, FOCUSED, Got, LESS_MOTION, PRESSED, SELECTED, Set, ShaderSpec,
    SpecUniform, WIDE,
};
use super::super::{Live, Outside};
use super::draw::Hands;
use super::*;
use crate::layout::{
    Align, Along, Changes, Color, Columns, Content, Count, Effect, Enter, Fit, InlinePicture,
    Input, InputKind, Justify, Kind, Look, Measure, Mistake, Motion, Paragraph, Piece, Places,
    Plain, Pressed, Purpose, Reach, Rest, Role, Saying, ShaderFill, ShaderTrack, ShaderUniform,
    Size, Style, TextAlign, Values, Way, Ways, fits, hears,
};
use drip_code::told::{self, field};
use drip_code::views::{Draws, Told, named, number_of};
use std::cell::RefCell;

/// In `of` of a `slip`: it was away.
const AWAY: u32 = 1;

/// A `counting` that has shown a number counts to the next one, and one that comes back or into sight shows it at once.
const COUNTS: u32 = 0;
pub(super) const RESTS: u32 = 1;

/// Those of docs/screen.md, in the order of the cases of `Role`.
const ROLES: [Role; 11] = [
    Role::None,
    Role::Button,
    Role::Switch,
    Role::Checkbox,
    Role::Radio,
    Role::Heading,
    Role::Image,
    Role::Link,
    Role::Slider,
    Role::Tab,
    Role::Progress,
];

/// The bits of `Says::state`.
mod state {
    pub const CAN_BE_ON: u8 = 1;
    pub const ON: u8 = 2;
    pub const SELECTED: u8 = 4;
    pub const DISABLED: u8 = 8;
    pub const HIDDEN: u8 = 16;
    pub const OVER: u8 = 32;
    pub const LIVE: u8 = 64;
}

/// How much larger than its letters an icon next to a text is.
const ICON: f32 = 1.25;

/// A part with a fixed size below this in both directions is a symbol, such as the box of a tick or the initials of a name. Letters in it
/// don't grow with those of the phone, because the part doesn't either. Anything a finger should hit is larger.
const SYMBOL: f32 = 48.0;

/// How many milliseconds a part takes to come or go when its look has no `transition`.
const USUAL: i64 = 200;

/// Units between what stands next to a part and that part, and to the edges of the window.
const NEXT: f32 = 4.0;
const EDGE: f32 = 8.0;

/// The kinds of docs/screen.md for `Keyboard`, in the order of its cases.
const KEYBOARDS: [InputKind; 5] = [
    InputKind::Text,
    InputKind::Number,
    InputKind::Email,
    InputKind::Phone,
    InputKind::Web,
];

/// In the order of the cases of `Purpose` and `Enter`.
const PURPOSES: [Purpose; 5] = [
    Purpose::Any,
    Purpose::UserName,
    Purpose::Password,
    Purpose::NewPassword,
    Purpose::Code,
];
const ENTERS: [Enter; 6] = [
    Enter::Auto,
    Enter::Next,
    Enter::Done,
    Enter::Go,
    Enter::Search,
    Enter::Send,
];

/// What a text, a button and a link say has the same number.
const WORDS: u16 = told::text::VALUE;
const _: () = assert!(told::button::LABEL == WORDS && told::link::LABEL == WORDS);
/// So have the names of an icon and an image, and what a screen reader says about them.
const _: () =
    assert!(told::icon::NAME == told::image::FROM && told::icon::ABOUT == told::image::ABOUT);

fn part_name(means: Means) -> &'static str {
    match means {
        Means::Holder(Kind::Box) => "box",
        Means::Holder(Kind::Row) => "row",
        Means::Holder(Kind::Stack) => "stack",
        Means::Holder(Kind::Grid(_)) => "grid",
        Means::Holder(Kind::Scroll { .. }) => "scroll",
        Means::Holder(_) => "column",
        Means::Card => "card",
        Means::Text => "text",
        Means::Counting => "counting",
        Means::Paragraph => "paragraph",
        Means::Arranged => "arranged",
        Means::Canvas => "canvas",
        Means::Labels => "labels",
        Means::Link => "link",
        Means::Space => "space",
        Means::Button => "button",
        Means::Input => "input",
        Means::List => "list",
        Means::Icon => "icon",
        Means::Image => "image",
        Means::Phone | Means::PhoneHolder => "phone",
        Means::Above => "above",
        Means::BehindBars => "behind_bars",
        Means::Sized => "sized",
        _ => "",
    }
}

/// One text and how it's drawn.
struct Words<'a> {
    text: &'a str,
    bold: bool,
    selectable: bool,
    set: &'a Set,
    worn: Worn,
    /// The colour behind the letters.
    behind: Color,
}

impl Views {
    /// A new node for a part, which isn't in the tree yet.
    pub(super) fn node(&self, tree: &mut Tree, means: Means) -> Id {
        let text = || Content::Text(Paragraph::default());
        match means {
            Means::Holder(kind) => tree.add(kind),
            Means::Card | Means::Zoom => tree.add(Kind::Box),
            Means::Themed | Means::Dressed | Means::Above => tree.add(Kind::Column),
            Means::BehindBars => {
                let id = tree.add(Kind::Column);
                tree.set_behind_bars(id, true).expect("it was just made");
                id
            }
            Means::Pages => tree.add(Kind::Scroll { across: true }),
            Means::Text | Means::Paragraph | Means::Link => tree.add_leaf(text()),
            Means::Counting => tree.add_leaf(Content::Counting {
                words: Paragraph::default(),
                count: Box::default(),
                reach: Reach::default(),
            }),
            Means::Space => tree.add(Kind::Space),
            Means::Icon | Means::Image => tree.add_leaf(Content::Image {
                source: String::new(),
                fit: Fit::Fit,
                tint: Color::None,
                corners: [0.0; 4],
            }),
            Means::Phone => tree.add_leaf(Content::Phone {
                name: String::new(),
                data: vec![],
            }),
            Means::PhoneHolder => tree.add_holder(),
            Means::Arranged => tree.add(Kind::Own),
            Means::Canvas => tree.add_leaf(Content::Canvas(Vec::new())),
            Means::Labels => tree.add(Kind::Labels),
            Means::Button => {
                let node = tree.add(Kind::Box);
                let label = tree.add_leaf(text());
                tree.insert(node, 0, label).expect("both are new");
                node
            }
            Means::Input => {
                let node = tree.add(Kind::Box);
                let field = tree.add_leaf(Content::Input(Input::default()));
                tree.insert(node, 0, field).expect("both are new");
                let values = Values {
                    size: [Size::Fill(1.0), Size::Fit],
                    ..Values::default()
                };
                tree.set_values(field, values).expect("it was just made");
                node
            }
            Means::List => {
                let node = tree.add(Kind::Scroll { across: false });
                tree.set_hears(node, hears::SCROLLING)
                    .expect("it's a scroll");
                node
            }
            Means::Sized => tree.add(Kind::Box),
            _ => NONE,
        }
    }

    /// Works out the looks of all parts of a view that is in the tree, and passes on what goes down.
    pub(super) fn dress(&mut self, tree: &mut Tree, v: u32) {
        // Each holder that is open: where it ends, and what those inside wear.
        let mut base = self.view(v).worn;
        base.private |= self.private_views.contains(&v);
        let mut around = [(u32::MAX, base); layout::MAX_DEPTH];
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
            if worn.private {
                self.private_inherited.insert(part.node);
            } else {
                self.private_inherited.remove(&part.node);
            }
            let inside = self.dress_part(tree, v, at, worn);
            if part.means == Means::Pages {
                self.view_mut(v).parts[at].of = NONE;
            }
            if part.means == Means::Counting {
                self.view_mut(v).parts[at].of = COUNTS;
            }
            // A bad module can tell a list without its rows.
            if part.means == Means::List && part.of != NONE {
                self.lists[part.of as usize]
                    .as_mut()
                    .expect("its rows")
                    .worn = inside;
                for row in 0..self.rows(part.of).len() {
                    self.wear(tree, self.rows(part.of).view(row), inside);
                }
            }
            if part.means == Means::Sized && part.of != NONE {
                let child = {
                    let one = self.sized[part.of as usize].as_mut().expect("its sized");
                    one.worn = inside;
                    one.view
                };
                self.wear(tree, child, inside);
            }
            if part.end > at as u32 + 1 && depth + 1 < around.len() {
                depth += 1;
                around[depth] = (part.end, inside);
            }
        }
    }

    /// The view whose looks count for the part that this one stands in.
    pub(super) fn around(&self, v: u32) -> u32 {
        self.holder(v).1
    }

    /// Those that a behaviour inside said something new about.
    pub(super) fn dress_those_again(&mut self, tree: &mut Tree) {
        let mut all = std::mem::take(&mut self.dress_again);
        all.sort_unstable();
        all.dedup();
        for &v in &all {
            let there = self.all[v as usize].as_ref();
            if there.is_some_and(|it| !it.stale) {
                self.dress(tree, v);
            }
        }
        all.clear();
        self.dress_again = all;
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

    /// Throws away the themes that the app put together and that no view tells any more.
    pub(super) fn keep_themes(&mut self) {
        if !self.looks.are_many() {
            return;
        }
        let mut used = Vec::new();
        for view in self.all.iter().flatten() {
            for part in view.parts.iter().filter(|it| it.means == Means::Themed) {
                let words = view.tale.text(part.line as usize, told::themed::THEME);
                used.push(self.looks.number(words));
            }
        }
        self.looks.keep(&used);
    }

    /// All that can be seen, after another theme.
    pub(super) fn dress_all(&mut self, tree: &mut Tree) {
        for v in 0..self.all.len() as u32 {
            if self.all[v as usize].as_ref().is_some_and(|it| !it.stale) {
                self.dress(tree, v);
            }
        }
    }

    /// While the phone's back gesture goes on, the page moves a little aside and gets smaller, and the one below can be seen. The renderer
    /// moves it alone.
    pub(super) fn follow_back(
        &mut self,
        vm: &impl Interpreter,
        tree: &mut Tree,
        top: u32,
        below: Option<u32>,
    ) {
        let root = self.view(top).root;
        let mut look = Look {
            fill: self.looks.color_of(0, named("page")),
            ..Look::default()
        };
        let mut follows = Vec::new();
        let mut ways = Ways::default();
        let mut root_motion = 0;
        if let (Some(below), Some(from_right)) = (below, self.peeks) {
            let own = self.view(below).root;
            let place = |tree: &Tree, node| tree.kids(WINDOW).iter().position(|it| *it == node);
            if place(tree, own) > place(tree, root) {
                let at = place(tree, root).expect("the page is in the window");
                tree.insert(WINDOW, at, own).expect("the window has room");
            }
            look.corners = [28.0 * tree.unit(); 4];
            look.cut_off = true;
            // The page below often has the same colour, and nobody would see where this one ends.
            look.shadow = 32.0 * tree.unit();
            look.shadow_color = Color::Is(0x5900_0000);
            let width = tree.size(root).map_or(0, |it| it[0]) as f32;
            let aside = (width * 0.05 - 8.0 * tree.unit()).max(0.0);
            let aside = if from_right { -aside } else { aside };
            let follow = |what, from, to| Follow {
                what,
                along: Along::Back,
                again: false,
                points: vec![[0.0, from], [1.0, to]],
            };
            follows = vec![
                follow(Changes::Scale, 1.0, 0.9),
                follow(Changes::Across, 0.0, aside),
            ];
            let screen_look = screen_look_number(vm, self.view(top).start);
            let (_, configured) = self.screen_transition(tree, screen_look);
            let exit_motion = if self.less_motion() {
                0
            } else {
                configured.unwrap_or_else(|| motion(tree, USUAL))
            };
            root_motion = exit_motion;
            // Fallback when the page closes without `CrossShare::Plain`.
            ways = Ways {
                enter: Way::None,
                exit: if exit_motion != 0 {
                    Way::Fade
                } else {
                    Way::None
                },
                motion: exit_motion,
            };
        }
        tree.set_motion(root, root_motion).expect("it's there");
        tree.set_look(root, Some(look)).expect("it holds others");
        tree.set_follows(root, follows).expect("it holds others");
        tree.set_ways(root, ways).expect("it's there");
    }

    /// The page that all parts of a screen are on.
    pub(super) fn page(&mut self, tree: &mut Tree) -> Id {
        let node = tree.add(Kind::Column);
        let values = Values {
            size: [Size::Fill(1.0); 2],
            ..Values::default()
        };
        let mut look = Look::default();
        // Nothing is behind a picture, so whoever shows it decides that.
        if !self.is_still() {
            look.fill = self.looks.color_of(0, named("page"));
        }
        tree.set_values(node, values).expect("it was just made");
        tree.set_look(node, Some(look)).expect("it holds others");
        tree.insert(WINDOW, usize::MAX, node)
            .expect("the window has room");
        node
    }

    fn dress_part(&mut self, tree: &mut Tree, v: u32, at: usize, worn: Worn) -> Worn {
        let more = self.worn_by(v, at);
        let part = self.view(v).parts[at];
        let line = part.line as usize;
        let tall = part.means == Means::Pages && self.has_height(tree, v, at);
        let looks = &mut self.looks;
        let view = self.all[v as usize].as_ref().expect("it's dressed");
        let tale = &view.tale;
        let mut own = Set::NOTHING;
        let (shared_key, mark_key, above_flights) =
            looks.read(tale.inputs(line, told::LOOKS), &mut own);
        if let Some(mark_key) = mark_key {
            self.part_marks.insert(part.node, mark_key);
        } else {
            self.part_marks.remove(&part.node);
        }
        let kind = match part.means {
            Means::Dressed => tale.int(line, told::around::PART),
            means => number_of(part_name(means)),
        };
        let name = tale.int(line, told::NAMED);
        let mut now = looks.now | worn.when;
        let on = |is: bool, bit| if is { bit } else { 0 };
        if part.means == Means::Input {
            now |= on(tale.is_true(line, told::input::DISABLED), DISABLED);
        }
        now |= on(self.lit.contains(&part.node), FOCUSED);
        if part.means == Means::Button {
            now |= on(tale.is_true(line, told::button::DISABLED), DISABLED);
        }
        if let Some(says) = says(view, part) {
            now |= on(tale.is_true(says, told::says::ON), SELECTED);
            now |= on(tale.is_true(says, told::says::DISABLED), DISABLED);
        }
        let of = |looks: &Looks, now| {
            // What is written here counts first, then what the behaviours say, and then the look of the part.
            let mut set = own;
            set.fill(&more, now);
            looks.fill(&mut set, worn.theme, kind, name, now);
            set
        };
        let (set, pressed) = (of(looks, now), of(looks, now | PRESSED));
        let mut inside = Worn {
            theme: worn.theme,
            ink: set.int(field::INK).unwrap_or(worn.ink),
            font: set.got(field::FONT).or(worn.font),
            slanted: set.bool(field::SLANTED).or(worn.slanted),
            underline: set.bool(field::UNDERLINE).or(worn.underline),
            strike: set.bool(field::STRIKE).or(worn.strike),
            even_digits: set.bool(field::EVEN_DIGITS).or(worn.even_digits),
            when: now & (SELECTED | DISABLED),
            symbol: worn.symbol
                || [field::WIDTH, field::HEIGHT]
                    .iter()
                    .all(|&it| matches!(set.size(it), Some(Size::Fixed(size)) if size < SYMBOL)),
            private: worn.private,
        };
        if part.means == Means::Themed {
            // Nothing from the theme around it goes on inside, except privacy.
            inside = Worn::of(looks.number(tale.text(line, told::themed::THEME)));
            inside.private = worn.private;
        }
        if part.means == Means::Canvas {
            let about = tale.text(line, told::canvas::ABOUT);
            let good = if about.is_empty() {
                tree.set_says(part.node, None)
            } else {
                let says = Saying {
                    role: Role::Image,
                    state: 0,
                    label: about,
                    value: "",
                };
                tree.say(part.node, says)
            };
            good.expect("it's a canvas");
            if part.of != NONE
                && let Some(canvas) = self.canvases[part.of as usize].as_mut()
                && canvas.theme != worn.theme
            {
                canvas.theme = worn.theme;
                canvas.stale = true;
            }
        }
        if part.means == Means::Above {
            // Neither does what a part around it wears, because it isn't on that.
            inside = Worn::of(worn.theme);
        }
        let font_scale = if inside.symbol { 1.0 } else { self.font_scale };
        match part.means {
            Means::Holder(Kind::Grid(_)) => {
                let columns = tale.int(line, told::grid::COLUMNS).clamp(1, 1000) as u16;
                let kind = Kind::Grid(Columns::Count(columns));
                tree.set_kind(part.node, kind).expect("it's a grid");
            }
            Means::Holder(Kind::Scroll { .. }) => {
                let across = tale.is_true(line, told::scroll::ACROSS);
                let kind = Kind::Scroll { across };
                tree.set_kind(part.node, kind).expect("it's a scroll");
                let clip_cross = !matches!(
                    tale.input(line, told::scroll::CLIP_CROSS),
                    Told::Bool(false)
                );
                tree.set_scroll_clip(part.node, clip_cross)
                    .expect("it's a scroll");
                tree.set_scroll_bars(part.node, tale.is_true(line, told::scroll::BARS))
                    .expect("it's a scroll");
            }
            Means::List => {
                tree.set_scroll_bars(part.node, tale.is_true(line, told::list::BARS))
                    .expect("it's a scroll");
            }
            _ => {}
        }

        // A list can't be as tall as its rows.
        let usual = match part.means {
            Means::List | Means::Above | Means::BehindBars | Means::Sized => Size::Fill(1.0),
            Means::Icon => {
                let font = looks.font_of(worn.theme, inside.font);
                Size::Fixed(font.size * ICON * font_scale)
            }
            // The engine can't measure it.
            Means::Phone | Means::Canvas | Means::Labels => Size::Fill(1.0),
            Means::Pages if tall => Size::Fill(1.0),
            _ => Size::Fit,
        };
        let mut values = Values {
            pad: [
                [
                    looks.space(worn.theme, &set, field::PAD_START),
                    looks.space(worn.theme, &set, field::PAD_END),
                ],
                [
                    looks.space(worn.theme, &set, field::PAD_TOP),
                    looks.space(worn.theme, &set, field::PAD_BOTTOM),
                ],
            ],
            gap: looks.space(worn.theme, &set, field::GAP),
            size: [field::WIDTH, field::HEIGHT].map(|it| set.size(it).unwrap_or(usual)),
            smallest: [field::LEAST_WIDTH, field::LEAST_HEIGHT]
                .map(|it| looks.space(worn.theme, &set, it).max(0.0)),
            largest: [field::MOST_WIDTH, field::MOST_HEIGHT].map(|it| {
                if set.got(it).is_some() {
                    looks.space(worn.theme, &set, it).max(0.0)
                } else {
                    f32::INFINITY
                }
            }),
            align: set.align(field::ALIGN),
            justify: set.justify(),
        };
        if part.means == Means::Sized {
            let filled = [field::WIDTH, field::HEIGHT]
                .map(|side| matches!(set.size(side), Some(Size::Fill(_))));
            tree.set_sized_fill(part.node, filled);
            for side in &mut values.size {
                if matches!(side, Size::Fit | Size::Least) {
                    *side = Size::Fill(1.0);
                }
            }
        }
        if part.means == Means::Button && set.got(field::ALIGN).is_none() {
            values.align = Some(Align::Centre);
        }
        if part.means == Means::Space {
            let size = tale.num(line, told::space::SIZE);
            if size != 0.0 {
                values.size = [Size::Fixed(size as f32); 2];
            }
        }
        tree.set_values(part.node, values).expect("it's there");
        let motion = transition_motion(tree, set.got(field::TRANSITION));
        tree.set_motion(part.node, motion).expect("it's there");
        let way = |name| match set.int(name) {
            Some(1) if now & LESS_MOTION == 0 && part.means == Means::Above => Way::FadeShade,
            Some(1) if now & LESS_MOTION == 0 => Way::Fade,
            Some(2) if now & LESS_MOTION == 0 => Way::Slide,
            Some(3) if now & LESS_MOTION == 0 => Way::Grow,
            _ => Way::None,
        };
        let mut ways = Ways {
            enter: way(field::ENTER),
            exit: way(field::EXIT),
            motion: 0,
        };
        if ways != Ways::default() {
            ways.motion = if motion == 0 {
                self::motion(tree, USUAL)
            } else {
                motion
            };
        }
        tree.set_ways(part.node, ways).expect("it's there");
        if part.means == Means::Pages {
            // Drawn again with the same page, it stays where the finger has brought it.
            let at = tale.int(line, told::pages::AT);
            let saved = part.of;
            let told = self.paged.iter_mut().find(|it| it.0 == part.node);
            let same = told.as_ref().is_some_and(|it| it.1 == at);
            match told {
                Some(told) => told.1 = at,
                None => self.paged.push((part.node, at)),
            }
            let tick = tale.is_true(line, told::pages::TICK);
            let settle = settle_motion(tree, tale, line, told::pages::SETTLE);
            let old = tree.rest(part.node);
            if !same || old.is_some_and(|it| it.tick != tick || it.settle != settle) {
                let rest = Rest {
                    places: Places::Children,
                    settle,
                    tick,
                    at: if saved != NONE {
                        saved as usize
                    } else {
                        old.filter(|_| same)
                            .map_or_else(|| usize::try_from(at).unwrap_or(0), |it| it.at)
                    },
                };
                tree.set_places(part.node, Some(rest))
                    .expect("it's a scroll");
            }
        }

        if matches!(part.means, Means::Text | Means::Button) {
            let words = Words {
                text: tale.text(line, WORDS),
                bold: part.means == Means::Text && tale.is_true(line, told::text::BOLD),
                selectable: part.means == Means::Text && tale.is_true(line, told::text::SELECTABLE),
                set: &set,
                worn: inside,
                behind: match part.means {
                    Means::Text => looks.color(worn.theme, &set, field::FILL),
                    // The fill of a button is on its box.
                    _ => Color::None,
                },
            };
            let mut node = part.node;
            let mut shrink_height = 0.0f32;
            if part.means == Means::Button {
                let off = tale.is_true(line, told::button::DISABLED);
                let called = tale.text(line, told::button::ABOUT);
                let says = Saying {
                    role: Role::Button,
                    state: if off { state::DISABLED } else { 0 },
                    label: if called.is_empty() {
                        words.text
                    } else {
                        called
                    },
                    value: "",
                };
                tree.say(node, says).expect("it's a box");
                let bound = match set.size(field::HEIGHT) {
                    Some(Size::Fixed(height)) => Some(height),
                    _ if set.got(field::MOST_HEIGHT).is_some() => {
                        Some(looks.space(worn.theme, &set, field::MOST_HEIGHT).max(0.0))
                    }
                    _ => None,
                };
                if let Some(height) = bound {
                    let top = looks.space(worn.theme, &set, field::PAD_TOP);
                    let bottom = looks.space(worn.theme, &set, field::PAD_BOTTOM);
                    shrink_height = ((height - top - bottom).max(0.0)) * tree.unit();
                }
                node = tree.kids(node)[0];
            }
            dress_text(tree, node, looks, font_scale, &words);
            tree.set_shrink(
                node,
                shrink_pixels(&set, tree.unit() * font_scale),
                shrink_height,
            )
            .expect("it's a text");
        }
        if part.means == Means::Counting {
            let mut own = style(looks, tree.unit() * font_scale, inside);
            if tale.is_true(line, told::counting::BOLD) {
                own.weight = own.weight.max(700);
            }
            own.behind = looks.color(worn.theme, &set, field::FILL);
            if set.bool(field::EVEN_DIGITS) != Some(false) {
                own.lines |= Style::SAME_WIDTH;
            }
            let motion = if now & LESS_MOTION != 0 { 0 } else { motion };
            let (text, count) = count(tale, line, part.of, tree.count_of(part.node), motion);
            let before = tree.count_of(part.node).filter(|_| part.of == COUNTS);
            let reach = match before {
                Some((old, reach)) if old.run == count.run => reach,
                _ => Reach::new(tree, &count, before.map(|it| it.1)),
            };
            let words = Paragraph {
                style: own.clone(),
                align: text_align(&set),
                lines: text_lines(&set),
                selectable: false,
                pieces: vec![Piece {
                    text: text.to_owned(),
                    style: own,
                    link: 0,
                    picture: None,
                }],
            };
            let count = Box::new(count);
            tree.set_content(
                part.node,
                Content::Counting {
                    words,
                    count,
                    reach,
                },
            )
            .expect("it's a counting");
            tree.set_shrink(
                part.node,
                shrink_pixels(&set, tree.unit() * font_scale),
                0.0,
            )
            .expect("it's a counting");
        }
        if matches!(part.means, Means::Paragraph | Means::Link) {
            let scale = tree.unit() * font_scale;
            let mut links = 0;
            let mut pieces = Vec::new();
            for piece in &view.parts[at..part.end as usize] {
                if !matches!(
                    piece.means,
                    Means::Text | Means::Link | Means::Icon | Means::Image
                ) {
                    continue;
                }
                let line = piece.line as usize;
                let mut set = Set::NOTHING;
                looks.read(tale.inputs(line, told::LOOKS), &mut set);
                let kind = number_of(part_name(piece.means));
                looks.fill(
                    &mut set,
                    inside.theme,
                    kind,
                    tale.int(line, told::NAMED),
                    now,
                );
                let worn = Worn {
                    ink: set.int(field::INK).unwrap_or(inside.ink),
                    font: set.got(field::FONT).or(inside.font),
                    slanted: set.bool(field::SLANTED).or(inside.slanted),
                    underline: set.bool(field::UNDERLINE).or(inside.underline),
                    strike: set.bool(field::STRIKE).or(inside.strike),
                    even_digits: set.bool(field::EVEN_DIGITS).or(inside.even_digits),
                    ..inside
                };
                if matches!(piece.means, Means::Icon | Means::Image) {
                    let font = looks.font_of(inside.theme, worn.font);
                    let letter_size = (font.size * scale).clamp(0.01, 10_000.0);
                    let fixed = |side| match set.size(side) {
                        Some(Size::Fixed(units)) => {
                            Some((units * tree.unit()).clamp(0.01, 10_000.0))
                        }
                        _ => None,
                    };
                    let (width, height) = match (fixed(field::WIDTH), fixed(field::HEIGHT)) {
                        (Some(width), Some(height)) => (width, height),
                        (Some(side), None) | (None, Some(side)) => (side, side),
                        (None, None) => (letter_size, letter_size),
                    };
                    let name = tale.text(line, told::icon::NAME);
                    let about = tale.text(line, told::icon::ABOUT).to_owned();
                    let corners =
                        corners(looks, tree.unit(), tree.right_to_left(), inside.theme, &set);
                    let picture = if piece.means == Means::Icon {
                        InlinePicture {
                            source: format!("icons/{name}.png"),
                            width,
                            height,
                            fit: Fit::Fit,
                            tint: looks.color_of(inside.theme, worn.ink),
                            corners,
                        }
                    } else {
                        let fit = match tale.int(line, told::image::FIT) {
                            1 => Fit::Fit,
                            2 => Fit::Stretch,
                            _ => Fit::Fill,
                        };
                        InlinePicture {
                            source: name.to_owned(),
                            width,
                            height,
                            fit,
                            tint: Color::None,
                            corners,
                        }
                    };
                    pieces.push(Piece {
                        text: about,
                        style: Style::default(),
                        link: 0,
                        picture: Some(picture),
                    });
                    continue;
                }
                let mut style = style(looks, scale, worn);
                style.behind = looks.color(inside.theme, &set, field::FILL);
                let mut link = 0;
                if piece.means == Means::Link {
                    links += 1;
                    link = links;
                    // Not everyone sees the colour.
                    if set.bool(field::UNDERLINE) != Some(false) {
                        style.lines |= Style::UNDERLINE;
                    }
                } else if tale.is_true(line, told::text::BOLD) {
                    style.weight = style.weight.max(700);
                }
                pieces.push(Piece {
                    text: tale.text(line, WORDS).to_owned(),
                    style,
                    link,
                    picture: None,
                });
            }
            let paragraph = Paragraph {
                style: style(looks, scale, inside),
                align: text_align(&set),
                lines: text_lines(&set),
                selectable: part.means == Means::Paragraph
                    && tale.is_true(line, told::paragraph::SELECTABLE),
                pieces,
            };
            tree.set_content(part.node, Content::Text(paragraph))
                .expect("it's a text");
            tree.set_shrink(part.node, shrink_pixels(&set, scale), 0.0)
                .expect("it's a text");
        }
        if part.means == Means::Input {
            let field = tree.kids(part.node)[0];
            let Some(Content::Input(old)) = tree.content_of(field) else {
                unreachable!("a field has one");
            };
            // As long as its block runs, it keeps what was typed.
            let typing = self.typing.iter().any(|it| it.0 == field);
            let value = if typing {
                &old.value
            } else {
                tale.text(line, told::input::VALUE)
            };
            let kind = usize::try_from(tale.int(line, told::input::KEYBOARD)).unwrap_or(0);
            let purpose = usize::try_from(tale.int(line, told::input::PURPOSE)).unwrap_or(0);
            let purpose = PURPOSES.get(purpose).copied().unwrap_or_default();
            // The keyboard would learn a name or a code, and offer it somewhere else.
            let plain = purpose != Purpose::Any || !tale.is_true(line, told::input::CORRECTS);
            let bit = |is: bool, bit| if is { bit } else { 0 };
            let hidden = tale.is_true(line, told::input::SECRET);
            let lines = set.int(field::LINES).unwrap_or(1).clamp(0, 1000) as u16;
            let one_line = lines == 1 || hidden;
            let hears_select = !hidden && tale.held(line, told::input::SELECT).is_some();
            let bits = bit(hidden, Input::HIDDEN)
                | bit(plain, Input::PLAIN)
                | bit(tale.is_true(line, told::input::CAPITALS), Input::CAPITALS)
                | bit(hears_select, Input::HEARS_SELECT);
            let enter = usize::try_from(tale.int(line, told::input::ENTER)).unwrap_or(0);
            let enter = match ENTERS.get(enter).copied().unwrap_or_default() {
                // Only a one-line field that does nothing with it leads to the next one.
                Enter::Auto if one_line && tale.held(line, told::input::SUBMIT).is_some() => {
                    Enter::Done
                }
                enter => enter,
            };
            let mut input_style = style(looks, tree.unit() * font_scale, inside);
            input_style.lines &= Style::SAME_WIDTH;
            let input = Input {
                run: old.run,
                value: value.to_owned(),
                hint: tale.text(line, told::input::HINT).to_owned(),
                style: input_style,
                hint_color: looks.color_of(worn.theme, named("hint")),
                kind: KEYBOARDS.get(kind).copied().unwrap_or_default(),
                lines,
                on: !tale.is_true(line, told::input::DISABLED),
                purpose,
                bits,
                most: tale.int(line, told::input::MOST).clamp(0, 65_535) as u16,
                enter,
            };
            let good = tree.set_content(field, Content::Input(input));
            good.expect("it's a field");
            let selection =
                (!hidden && tale.is_true(line, told::input::HAS_SELECTION)).then(|| {
                    let from = tale.int(line, told::input::FROM).clamp(0, 1_000_000) as i32;
                    let to = tale.int(line, told::input::TO).clamp(0, 1_000_000) as i32;
                    [from, to]
                });
            tree.set_selection(field, selection).expect("it's a field");
            let label = tale.text(line, told::input::ABOUT);
            let says = (!label.is_empty()).then_some(Saying {
                role: Role::None,
                state: 0,
                label,
                value: "",
            });
            let good = match says {
                Some(says) => tree.say(field, says),
                None => tree.set_says(field, None),
            };
            good.expect("it's a field");
        }
        if matches!(part.means, Means::Icon | Means::Image) {
            let name = tale.text(line, told::icon::NAME);
            let corners = corners(looks, tree.unit(), tree.right_to_left(), worn.theme, &set);
            let picture = if part.means == Means::Icon {
                Content::Image {
                    source: format!("icons/{name}.png"),
                    fit: Fit::Fit,
                    tint: looks.color_of(worn.theme, inside.ink),
                    corners,
                }
            } else {
                let fit = match tale.int(line, told::image::FIT) {
                    1 => Fit::Fit,
                    2 => Fit::Stretch,
                    _ => Fit::Fill,
                };
                Content::Image {
                    source: name.to_owned(),
                    // The same as `Fit` while it has its own shape.
                    fit,
                    tint: Color::None,
                    corners,
                }
            };
            tree.set_content(part.node, picture)
                .expect("it's a picture");
            if part.means == Means::Image
                && let Some(&size) = self.air_sizes.get(name)
            {
                tree.set_own_size(part.node, size).expect("it's a picture");
            }
            let about = tale.text(line, told::icon::ABOUT);
            let good = if about.is_empty() {
                tree.set_says(part.node, None)
            } else {
                let says = Saying {
                    role: Role::Image,
                    state: 0,
                    label: about,
                    value: "",
                };
                tree.say(part.node, says)
            };
            good.expect("it's a picture");
        }
        if part.means == Means::Above {
            let says = Saying {
                role: Role::None,
                state: state::OVER,
                label: "",
                value: "",
            };
            tree.say(part.node, says).expect("it's a box");
        }
        let plain = matches!(
            part.means,
            Means::Text
                | Means::Counting
                | Means::Paragraph
                | Means::Link
                | Means::Icon
                | Means::Image
                | Means::Canvas
                | Means::Phone
                | Means::List
                | Means::Space
                | Means::Pages
                | Means::Holder(Kind::Scroll { .. })
        );
        if !plain {
            let mirror = if tree.right_to_left() { -1.0 } else { 1.0 };
            let unit = tree.unit();
            let mut follows = follows(looks, &set, unit, mirror);
            let fill_spec = match set.got(field::FILL) {
                Some(Got::Shader(at)) => Some(looks.spec(at).clone()),
                _ => None,
            };
            let pressed_spec = match pressed.got(field::FILL) {
                Some(Got::Shader(at)) => Some(looks.spec(at).clone()),
                _ => None,
            };
            let effect_items = match set.got(field::EFFECTS) {
                Some(Got::Effects(at)) => Some(looks.effects(at).0.clone()),
                _ => None,
            };
            let zoom = (part.means == Means::Zoom).then(|| {
                (
                    tale.num(line, told::zooms::MOST) as f32,
                    tale.num(line, told::zooms::AT) as f32,
                )
            });
            let shades = part.means == Means::Above && !tale.is_true(line, told::above::BESIDE);
            let above_shade = shades.then(|| match tale.num(line, told::above::SHADE) {
                shade if shade.is_finite() => shade.clamp(0.0, 1.0),
                _ => 0.4,
            });
            let mut look = look(
                looks,
                unit,
                tree.right_to_left(),
                worn.theme,
                &set,
                &pressed,
            );
            self.release_paints(part.node);
            if let Some(press) = &mut look.pressed {
                let same = pressed_spec == fill_spec;
                if let Some(spec) = fill_spec {
                    look.fill = self.alloc_paint(part.node, v, worn.theme, spec);
                }
                match pressed_spec {
                    Some(_) if same => press.fill = look.fill,
                    Some(spec) => press.fill = self.alloc_paint(part.node, v, worn.theme, spec),
                    None => {}
                }
                press.shift[0] *= mirror;
                let usual = Pressed {
                    opacity: look.opacity,
                    scale: look.scale,
                    fill: look.fill,
                    corners: look.corners,
                    shift: [look.shift[0] * mirror, look.shift[1]],
                    turn: look.turn,
                };
                if *press == usual {
                    look.pressed = None;
                }
            }
            let mut effects = Vec::new();
            if let Some(items) = effect_items {
                for item in items {
                    if effects.len() >= layout::MOST_EFFECTS {
                        break;
                    }
                    let which = effects.len() as u8;
                    match item {
                        EffectItem::BlurStatic(radius) => {
                            let radius = if radius.is_finite() {
                                (radius as f32 * unit).clamp(0.0, 200.0)
                            } else {
                                0.0
                            };
                            effects.push(Effect::Blur(radius));
                        }
                        EffectItem::BlurTrack(track) => {
                            let points = if track.points.is_empty() {
                                &[[-10_000.0; 2], [10_000.0; 2]]
                            } else {
                                &track.points[..]
                            };
                            follows.push((
                                track.along,
                                Follow {
                                    what: Changes::Effect(which),
                                    along: Along::Time(track.run),
                                    again: track.again,
                                    points: points.iter().map(|it| [it[0], it[1] * unit]).collect(),
                                },
                            ));
                            effects.push(Effect::Blur(0.0));
                        }
                        EffectItem::Colors(matrix) => {
                            let clean = matrix.map(|number| {
                                if number.is_finite() {
                                    number.clamp(-100.0, 100.0)
                                } else {
                                    0.0
                                }
                            });
                            effects.push(Effect::Colors(clean));
                        }
                        EffectItem::Shader(spec) => {
                            if let Color::Shader(paint) =
                                self.alloc_paint(part.node, v, worn.theme, spec)
                                && paint <= u32::from(u16::MAX)
                            {
                                effects.push(Effect::Shader(paint as u16));
                            }
                        }
                    }
                }
            }
            let old = self.trails.iter().position(|it| it.node == part.node);
            match old {
                Some(old) => self.trails[old].follows = follows,
                None if follows.is_empty() => {}
                None => self.trails.push(Trails {
                    node: part.node,
                    view: v,
                    follows,
                }),
            }
            tree.set_effects(part.node, effects)
                .expect("it holds others");
            look.shift[0] *= mirror;
            if let Some((most, at)) = zoom {
                look.cut_off = true;
                let at = if at.is_finite() { at } else { 1.0 };
                let moved = self
                    .zoomed
                    .iter()
                    .find(|it| it.0 == part.node)
                    .is_none_or(|it| it.1 != at);
                if moved {
                    match self.zoomed.iter_mut().find(|it| it.0 == part.node) {
                        Some(told) => told.1 = at,
                        None => self.zoomed.push((part.node, at)),
                    }
                    tree.set_zoom_to(part.node, most, at).expect("it's a box");
                } else {
                    tree.set_zoom(part.node, most).expect("it's a box");
                }
            }
            // The page stays bright below what belongs to one part of it.
            if let Some(shade) = above_shade {
                if shade > 0.0 {
                    let base_fill = match look.fill {
                        Color::Shader(_) => self.looks.color(worn.theme, &set, field::FILL),
                        other => other,
                    };
                    let scaled = |argb: u32| {
                        let base_a = (argb >> 24) & 0xff;
                        let alpha = ((shade * f64::from(base_a)).round() as u32).min(255);
                        Color::Is((alpha << 24) | (argb & 0x00ff_ffff))
                    };
                    let plain_alpha = ((shade * 255.0).round() as u32).min(255);
                    look.fill = match base_fill {
                        Color::None => Color::Is(plain_alpha << 24),
                        Color::Is(argb) => scaled(argb),
                        Color::Named(at) => {
                            let argb = self.looks.colors().nth(at as usize).unwrap_or(0xff00_0000);
                            scaled(argb)
                        }
                        Color::Shader(_) => Color::Is(plain_alpha << 24),
                    };
                } else {
                    look.fill = Color::None;
                }
            }
            let look = (look != Look::default()).then_some(look);
            tree.set_look(part.node, look).expect("it holds others");
            let screen = self.screen_of(v);
            let shared = shared_key.map(|key| {
                let shared_motion = if now & LESS_MOTION != 0 {
                    0
                } else if set.got(field::TRANSITION).is_none() {
                    self::motion(tree, USUAL)
                } else {
                    motion
                };
                (screen, key, shared_motion)
            });
            let _ = tree.set_shared_in(part.node, shared);
            let _ = tree.set_above_flights(part.node, above_flights);
        } else if matches!(
            part.means,
            Means::Text | Means::Counting | Means::Paragraph | Means::Link | Means::Canvas
        ) {
            let follows = opacity_follow(looks, &set);
            let old = self.trails.iter().position(|it| it.node == part.node);
            match old {
                Some(old) => self.trails[old].follows = follows,
                None if follows.is_empty() => {}
                None => self.trails.push(Trails {
                    node: part.node,
                    view: v,
                    follows,
                }),
            }
            let opacity = set.plain(field::OPACITY).unwrap_or(1.0);
            let look = (opacity != 1.0).then(|| Look {
                opacity,
                ..Look::default()
            });
            tree.set_look(part.node, look).expect("it can fade");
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
            } else if matches!(part.means, Means::Loop | Means::Item) {
                self.nodes(v, at + 1, part.end, found);
            } else if part.node != NONE && part.means != Means::Above {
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
                if part.means == Means::Above && tree.parent(part.node).is_none() {
                    let place = self.above_place(tree, v);
                    // One that is too deep can't be seen, as anywhere else.
                    let _ = tree.insert(WINDOW, place, part.node);
                }
            }
        }
    }

    /// Where a new `above` node goes in the window: after earlier screens, and before any higher screen or toast.
    fn above_place(&self, tree: &Tree, v: u32) -> usize {
        let toast = self.toast.map(|it| self.view(it.0.view).root);
        let kids = tree.kids(WINDOW);
        let own = self.screen_of(v);
        let own_idx = self.screens.iter().position(|it| it.number == own);
        let higher = own_idx
            .filter(|&at| at + 1 < self.screens.len())
            .map(|at| &self.screens[at + 1..]);
        kids.iter()
            .position(|&kid| {
                if Some(kid) == toast {
                    return true;
                }
                let Some(higher) = higher else {
                    return false;
                };
                higher.iter().any(|s| self.view(s.view).root == kid)
                    || self.heard_by(kid).is_some_and(|(owner, _, _)| {
                        let screen = self.screen_of(owner);
                        higher.iter().any(|s| s.number == screen)
                    })
            })
            .unwrap_or(usize::MAX)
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

    /// Whether whoever calls the view that this part is all of gave it a height. That is on a box of its own around the view.
    pub(super) fn has_height(&self, tree: &Tree, mut v: u32, mut at: usize) -> bool {
        loop {
            let view = self.view(v);
            if let Some(holder) = around(&view.parts, at) {
                let holder = view.parts[holder];
                return holder.means == Means::Dressed
                    && tree
                        .values(holder.node)
                        .is_some_and(|it| !matches!(it.size[1], Size::Fit | Size::Least));
            }
            if view.root != NONE || view.parent == NONE {
                return false;
            }
            let mut parts = self.view(view.parent).parts.iter();
            let own = parts.position(|it| it.means == Means::View && it.of == v);
            (v, at) = (view.parent, own.expect("its parent told it"));
        }
    }

    /// What a `says` of this view tells a screen reader.
    pub(super) fn said(&self, v: u32, line: u32) -> Saying<'_> {
        let (tale, line) = (&self.view(v).tale, line as usize);
        let role = usize::try_from(tale.int(line, told::says::ROLE)).ok();
        let role = role.and_then(|at| ROLES.get(at).copied());
        let role = role.unwrap_or(Role::None);
        let is = |at, bit| if tale.is_true(line, at) { bit } else { 0 };
        let mut state =
            is(told::says::DISABLED, state::DISABLED) | is(told::says::LIVE, state::LIVE);
        match role {
            // With words of its own it has something to say.
            Role::None
                if state & state::LIVE != 0 || !tale.text(line, told::says::LABEL).is_empty() => {}
            Role::None => state |= state::HIDDEN,
            Role::Switch | Role::Checkbox | Role::Radio => {
                state |= state::CAN_BE_ON | is(told::says::ON, state::ON);
            }
            _ => state |= is(told::says::ON, state::SELECTED),
        }
        Saying {
            role,
            state,
            label: tale.text(line, told::says::LABEL),
            value: tale.text(line, told::says::VALUE),
        }
    }

    /// Whether the part around this one, or the button that it is, takes no taps now.
    pub(super) fn is_off(&self, v: u32, at: usize) -> bool {
        let view = self.view(v);
        let part = view.parts[at];
        if part.means == Means::Button {
            return view
                .tale
                .is_true(part.line as usize, told::button::DISABLED);
        }
        let says = match around(&view.parts, at) {
            Some(holder) => says(view, view.parts[holder]),
            None => says_among(view, 0, view.parts.len()),
        };
        if says.is_some_and(|line| view.tale.is_true(line, told::says::DISABLED)) {
            return true;
        }
        // A behaviour is in the part around it, which another view told.
        if around(&view.parts, at).is_some() || view.parent == NONE {
            return false;
        }
        let parts = &mut self.view(view.parent).parts.iter();
        let own = parts.position(|it| it.means == Means::View && it.of == v);
        own.is_some_and(|own| self.is_off(view.parent, own))
    }

    /// The part on top that lies over the screen.
    pub(super) fn on_top(&self) -> Option<Id> {
        let tree = self.tree.as_ref()?;
        let top = self.screens.last()?.number;
        let is = |node: &Id| {
            self.heard_by(*node)
                .is_some_and(|it| it.2 == Means::Above && self.screen_of(it.0) == top)
        };
        tree.kids(WINDOW).iter().rev().copied().find(is)
    }

    /// What a `tap` of this view makes react.
    pub(super) fn tapped(&self, v: u32, at: usize) -> Id {
        let parts = &self.view(v).parts;
        around(parts, at).map_or_else(|| self.holder(v).0, |it| parts[it].node)
    }

    /// The first and the last page of a pager that have to be there: those that can be seen until it stands still, and on both sides
    /// as many as a finger can bring into sight before the engine hears of it.
    pub(super) fn pages_near(&mut self, tree: &Tree, node: Id, count: usize) -> (usize, usize) {
        let Some(values) = tree.values(node) else {
            return (0, count);
        };
        // The tallest page says how tall it is, so all of them have to be there.
        if matches!(values.size[1], Size::Fit | Size::Least) {
            return (0, count);
        }
        let at = tree.rest(node).map_or(0, |it| it.at);
        let at = at.min(count.saturating_sub(1));
        let found = self.turns.iter().position(|it| it.node == node);
        let turn = found.unwrap_or_else(|| {
            let (from, to) = (at, at);
            self.turns.push(Turn { node, at, from, to });
            self.turns.len() - 1
        });
        let turn = &mut self.turns[turn];
        turn.goes_to(at);
        let page = tree.kids(node).first().and_then(|it| tree.size(*it));
        let page = page.map_or(0.0, |it| f64::from(it[0]));
        let step = page + f64::from(values.gap.max(0.0));
        let beside = if page > 0.0 && step > 0.0 {
            // A finger moves it by one step at most, and then so much can be seen. A pixel that is missing isn't another page.
            let shows = tree.size(node).map_or(0.0, |it| f64::from(it[0])) / step;
            ((shows * 2.0 - 0.02).ceil() - 1.0).clamp(1.0, 9.0) as usize
        } else if values.pad[0] == [0.0; 2] {
            1
        } else {
            2
        };
        (turn.from.saturating_sub(beside), turn.to + beside)
    }

    // Removing the root also removes all its descendants. Read their places first.
    pub(super) fn remember_scrolls(&mut self, tree: &Tree, v: u32) {
        for at in 0..self.view(v).parts.len() {
            let part = self.view(v).parts[at];
            if part.node == NONE && !matches!(part.means, Means::View | Means::Slip) {
                continue;
            }
            match part.means {
                Means::Holder(Kind::Scroll { .. }) => {
                    self.view_mut(v).parts[at].of = tree.scroll_offset(part.node).unwrap_or(NONE);
                }
                Means::Pages => {
                    self.view_mut(v).parts[at].of =
                        tree.rest(part.node).map_or(NONE, |it| it.at as u32);
                }
                Means::Slip => {
                    let away = tree.is_slipped(self.tapped(v, at));
                    self.view_mut(v).parts[at].of = if away { AWAY } else { NONE };
                }
                Means::View if part.of != NONE => self.remember_scrolls(tree, part.of),
                Means::List if part.of != NONE => {
                    for row in 0..self.rows(part.of).len() {
                        let child = self.rows(part.of).view(row);
                        if child != NONE && self.rows(part.of).is_made(row) {
                            self.remember_scrolls(tree, child);
                        }
                    }
                }
                Means::Sized if part.of != NONE => {
                    if let Some(one) = self.sized[part.of as usize].as_ref()
                        && one.view != NONE
                    {
                        self.remember_scrolls(tree, one.view);
                    }
                }
                _ => {}
            }
        }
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
            self.part_marks.remove(&node);
            let _ = tree.remove(node);
            if of == NONE {
                continue;
            }
            if means == Means::View {
                any |= self.sleep(tree, of);
                continue;
            }
            if matches!(means, Means::Phone | Means::PhoneHolder) {
                if let Some(native) = self.natives[of as usize].as_mut() {
                    native.node = NONE;
                }
                continue;
            }
            if means == Means::Sized {
                let child = {
                    let one = self.sized[of as usize].as_mut().expect("its sized");
                    one.leave();
                    one.view
                };
                any |= child != NONE && self.sleep(tree, child);
                continue;
            }
            if means == Means::Clipped {
                if let Some(clip) = self.clips[of as usize].as_mut() {
                    clip.node = NONE;
                    clip.stale = true;
                }
                continue;
            }
            if means != Means::List {
                continue;
            }
            let rows = self.lists[of as usize].as_mut().expect("its rows");
            rows.leave();
            for row in 0..rows.len() {
                let view = self.rows(of).view(row);
                any |= view != NONE && self.sleep(tree, view);
            }
        }
        self.hears.retain(|it| it.1 != v);
        self.says.retain(|it| it.1 != v);
        self.tips.retain(|it| it.1 != v);
        self.carries.retain(|it| it.1 != v);
        self.in_sights.retain(|it| it.1 != v);
        self.slips.retain(|it| it.1 != v);
        any
    }

    /// The view that hears of this node, the line that says so, and what that is.
    pub(super) fn heard_by(&self, node: Id) -> Option<(u32, u32, Means)> {
        let (v, line) = self.all_heard_by(node).next()?;
        Some((v, line, self.means_of(v, line)))
    }

    /// Each line that hears the taps of this node, in the order in which they were drawn.
    pub(super) fn all_heard_by(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let others = [
            Means::Drag,
            Means::Link,
            Means::Action,
            Means::Hold,
            Means::Touch,
            Means::TapTwice,
            Means::Takes,
            Means::Strokes,
        ];
        let taps = of_node.filter(move |it| !others.contains(&self.means_of(it.1, it.2)));
        taps.map(|it| (it.1, it.2))
    }

    /// Each line that hears finger down and up on this node.
    pub(super) fn touch_by(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let touches = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Touch);
        touches.map(|it| (it.1, it.2))
    }

    /// Each line that hears two taps in a row on this node.
    pub(super) fn tap_twice_by(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let twice = of_node.filter(|it| self.means_of(it.1, it.2) == Means::TapTwice);
        twice.map(|it| (it.1, it.2))
    }

    /// Each line that hears a long press on this node.
    pub(super) fn long_by(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let long = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Hold);
        long.map(|it| (it.1, it.2))
    }

    /// Each line that hears dropped text on this node.
    pub(super) fn takes_by(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let takes = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Takes);
        takes.map(|it| (it.1, it.2))
    }

    /// Each line that hears finger strokes on this node.
    pub(super) fn strokes_by(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let strokes = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Strokes);
        strokes.map(|it| (it.1, it.2))
    }

    /// Those that listen to the same node come in the order in which they are written.
    pub(super) fn sort_hears(&mut self, v: u32) {
        for at in 0..self.hears.len() {
            let (node, of, _) = self.hears[at];
            let same = |it: &&(Id, u32, u32)| it.0 == node;
            if of != v || self.hears.iter().filter(same).count() < 2 {
                continue;
            }
            let mut all: Vec<_> = self.hears.iter().filter(same).copied().collect();
            all.sort_by_cached_key(|it| self.written(it.1, it.2));
            let places = self.hears.iter_mut().filter(|it| it.0 == node);
            for (place, one) in places.zip(all) {
                *place = one;
            }
        }
    }

    /// Where a line is: that of its view in the one around it, and so on, with the outermost first.
    fn written(&self, mut v: u32, line: u32) -> Vec<u32> {
        let mut lines = vec![line];
        while self.view(v).parent != NONE {
            let parent = self.view(v).parent;
            let mut parts = self.view(parent).parts.iter();
            // A row has a node of its own, so nothing outside of it listens to the same one.
            let Some(own) = parts.find(|it| it.means == Means::View && it.of == v) else {
                break;
            };
            lines.push(own.line);
            v = parent;
        }
        lines.reverse();
        lines
    }

    pub(super) fn means_of(&self, v: u32, line: u32) -> Means {
        let mut parts = self.view(v).parts.iter();
        let part = parts.find(|it| it.line == line);
        part.map_or(Means::Nothing, |it| it.means)
    }

    /// What the renderer has to listen for on this node.
    pub(super) fn bits(&self, node: Id) -> u16 {
        let of_node = self.hears.iter().filter(|it| it.0 == node);
        of_node.fold(0, |bits, &(_, v, line)| {
            bits | match self.means_of(v, line) {
                Means::Drag => {
                    let way = match self.axis(v, line) {
                        super::ons::Axis::Across => hears::DRAG_ACROSS,
                        super::ons::Axis::Down => hears::DRAG_DOWN,
                        super::ons::Axis::Both => hears::DRAG_ACROSS | hears::DRAG_DOWN,
                    };
                    // What rests somewhere is a sheet or a drawer, and a list in it goes first.
                    way | if self.rest_stops(v, line).is_empty() {
                        0
                    } else {
                        hears::AFTER_SCROLLS
                    }
                }
                Means::Swipe => hears::DRAG_DOWN | hears::AFTER_SCROLLS,
                Means::Hold => hears::LONG,
                Means::Touch => hears::TOUCH,
                Means::TapTwice => hears::TAP_TWICE,
                Means::Takes => hears::TAKES,
                Means::Strokes => hears::STROKES,
                // These say what happened without being asked.
                Means::Pages | Means::Link | Means::Action | Means::Carry | Means::Zoom => 0,
                _ => hears::TAP,
            }
        })
    }

    /// The line of a link in this text, where the first one is 1. Nothing when it is off.
    pub(super) fn link(&self, node: Id, link: u16) -> Option<(u32, u32)> {
        let &(_, v, _) = self.hears.iter().find(|it| it.0 == node)?;
        let parts = &self.view(v).parts;
        let at = parts.iter().position(|it| it.node == node)?;
        let inside = parts[at..parts[at].end as usize].iter();
        let mut links = inside.filter(|it| it.means == Means::Link);
        let line = links.nth(usize::from(link).checked_sub(1)?)?.line;
        self.hears.contains(&(node, v, line)).then_some((v, line))
    }

    /// The lines with what else can be done with this node, in the order in which they are written.
    pub(super) fn actions(&self, node: Id) -> impl Iterator<Item = (u32, u32)> {
        let of_node = self.hears.iter().filter(move |it| it.0 == node);
        let actions = of_node
            .filter(|it| matches!(self.means_of(it.1, it.2), Means::Action | Means::TapTwice));
        actions.map(|it| (it.1, it.2))
    }

    /// Their names, for the renderer.
    pub(super) fn offers(&self, node: Id) -> Vec<String> {
        self.actions(node)
            .map(|(v, line)| {
                let tale = &self.view(v).tale;
                if self.means_of(v, line) == Means::TapTwice {
                    let label = tale.text(line as usize, told::tap_twice::ABOUT);
                    if label.is_empty() {
                        "Double tap".to_owned()
                    } else {
                        label.to_owned()
                    }
                } else {
                    tale.text(line as usize, told::action::NAME).to_owned()
                }
            })
            .collect()
    }

    /// The number of the screen that a view is on, or 0.
    pub(super) fn screen_of(&self, mut v: u32) -> u64 {
        while self.view(v).parent != NONE {
            v = self.view(v).parent;
        }
        let screen = self.screens.iter().find(|it| it.view == v);
        screen.map_or(0, |it| it.number)
    }

    /// A field shows its value again, instead of what was typed.
    pub(super) fn show_told(&mut self, field: Id) {
        let Some((v, line, _)) = self.heard_by(field) else {
            return;
        };
        let mut tree = self.tree.take().expect("it's there between frames");
        let value = self.view(v).tale.text(line as usize, told::input::VALUE);
        if let Some(Content::Input(input)) = tree.content_of(field)
            && input.value != value
        {
            let mut input = input.clone();
            input.value = value.to_owned();
            let good = tree.set_content(field, Content::Input(input));
            good.expect("it's a field");
        }
        self.tree = Some(tree);
    }

    /// A toast lies over the page, at the bottom of the window.
    pub(super) fn place_toast(&mut self, tree: &mut Tree, v: u32) {
        if self.view(v).root == NONE {
            let node = tree.add(Kind::Column);
            self.view_mut(v).root = node;
        }
        let node = self.view(v).root;
        if tree.kids(WINDOW).last() != Some(&node) {
            tree.insert(WINDOW, usize::MAX, node)
                .expect("the window has room");
        }
    }

    /// The last node that was drawn before a part in what is around both. Without one, what is around it.
    fn before(&self, v: u32, at: usize) -> Option<Id> {
        let view = self.view(v);
        let holder = around(&view.parts, at);
        let mut found = vec![];
        self.nodes(
            v,
            holder.map_or(0, |it| it as u32 + 1),
            at as u32,
            &mut found,
        );
        if let Some(last) = found.pop() {
            return Some(last);
        }
        if let Some(holder) = holder {
            return Some(view.parts[holder].node);
        }
        if view.root != NONE || view.parent == NONE {
            return Some(view.root).filter(|it| *it != NONE);
        }
        let mut parts = self.view(view.parent).parts.iter();
        let own = parts.position(|it| it.means == Means::View && it.of == v)?;
        self.before(view.parent, own)
    }

    /// Gives each `tooltip` to the first part inside that takes taps, because that gets the finger. Without one, the box around all has it.
    pub(super) fn send_tips(&mut self, tree: &mut Tree) {
        let mut old = std::mem::take(&mut self.tipped);
        for &(node, v, line) in &self.tips {
            if tree.parent(node).is_none() {
                continue;
            }
            let node = first_tapped(tree, node).unwrap_or(node);
            let words = self.view(v).tale.text(line as usize, told::tip::ABOUT);
            if tree.set_tip(node, words).is_ok() {
                old.retain(|it| *it != node);
                self.tipped.push(node);
            }
        }
        for node in old {
            let _ = tree.set_tip(node, "");
        }
    }

    /// Gives each `carry` text to the box around it so a long press drags it out.
    pub(super) fn send_carries(&mut self, tree: &mut Tree) {
        let mut old = std::mem::take(&mut self.carried);
        for &(node, v, line) in &self.carries {
            if tree.parent(node).is_none() {
                continue;
            }
            let words = self.view(v).tale.text(line as usize, told::carry::WORDS);
            if tree.set_carries(node, words).is_ok() {
                old.retain(|it| *it != node);
                self.carried.push(node);
            }
        }
        for node in old {
            let _ = tree.set_carries(node, "");
        }
    }

    /// Says for which parts a bar goes along with the scrolls in them, and how far.
    pub(super) fn send_slips(&mut self, tree: &mut Tree) {
        let mut old = std::mem::take(&mut self.slipping);
        for &(node, v, line) in &self.slips {
            if tree.parent(node).is_none() {
                continue;
            }
            let view = self.view(v);
            let height = view.tale.num(line as usize, told::slip::HEIGHT) as f32 * tree.unit();
            let away = view.parts.iter().any(|it| it.line == line && it.of == AWAY);
            let first = view.tale.is_true(line as usize, told::slip::FIRST);
            let stay = view.tale.is_true(line as usize, told::slip::STAY);
            if tree.set_slip(node, height, away, first, stay).is_ok() {
                old.retain(|it| *it != node);
                self.slipping.push(node);
            }
        }
        for node in old {
            let _ = tree.set_slip(node, 0.0, false, false, false);
        }
        for (v, number) in std::mem::take(&mut self.slip_shows) {
            if let Some(node) = self.slip_of(v, number) {
                tree.show_slip(node);
            }
        }
    }

    fn is_slip(&self, slip: &(Id, u32, u32), number: i64) -> bool {
        self.view(slip.1)
            .tale
            .int(slip.2 as usize, told::slip::NUMBER)
            == number
    }

    /// The part with this `slip`: of this view or the closest one around it, or else the last one that there is.
    fn slip_of(&self, mut v: u32, number: i64) -> Option<Id> {
        let mut all = self.slips.iter().filter(|it| self.is_slip(it, number));
        while self.all.get(v as usize).is_some_and(Option::is_some) {
            if let Some(slip) = all.clone().find(|it| it.1 == v) {
                return Some(slip.0);
            }
            v = self.view(v).parent;
        }
        all.next_back().map(|it| it.0)
    }

    /// The closest box around a part, or the part itself, whose scrolls take along what has this number.
    fn slip_around(&self, tree: &Tree, mut node: Id, number: u32) -> Option<Id> {
        loop {
            let mut of_node = self.slips.iter().filter(|it| it.0 == node);
            if of_node.any(|it| self.is_slip(it, i64::from(number))) {
                return Some(node);
            }
            node = tree.parent(node)?;
        }
    }

    /// What `focused` counts for: the part with the focus, and what is around it up to the next part that takes taps itself.
    pub(super) fn light(&mut self, tree: &Tree) {
        self.lit.clear();
        if self.focused == NONE || tree.in_window(self.focused).is_none() {
            self.focused = NONE;
            return;
        }
        self.lit.push(self.focused);
        let mut up = tree.parent(self.focused);
        if tree.kind(self.focused).is_none() {
            // The box around a field takes taps for it.
            self.lit.extend(up);
            up = up.and_then(|it| tree.parent(it));
        }
        while let Some(node) = up.filter(|&it| it != WINDOW && tree.hears(it) & hears::TAP == 0) {
            self.lit.push(node);
            up = tree.parent(node);
        }
    }

    /// Gives the renderer what follows a track, once every list is there.
    pub(super) fn send_trails(&mut self, tree: &mut Tree) {
        let mut trails = std::mem::take(&mut self.trails);
        for item in &mut trails {
            item.follows
                .retain(|(_, follow)| follow.what != layout::Changes::Outline);
        }
        for clip in self.clips.iter().flatten() {
            let Some((trail, follow)) = &clip.track else {
                continue;
            };
            if clip.node == NONE
                || tree.parent(clip.node).is_none()
                || tree.scroll_axis(clip.node).is_some()
            {
                continue;
            }
            if let Some(existing) = trails.iter_mut().find(|it| it.node == clip.node) {
                existing.follows.push((trail.clone(), follow.clone()));
            } else {
                trails.push(Trails {
                    node: clip.node,
                    view: clip.view,
                    follows: vec![(trail.clone(), follow.clone())],
                });
            }
        }
        for (trail, _) in trails.iter().flat_map(|it| &it.follows) {
            if let Trail::Event(name) = *trail {
                self.number_event(name);
            }
        }
        trails.retain(|it| {
            let Trails {
                node,
                view,
                follows,
            } = it;
            if tree.parent(*node).is_none() {
                return false;
            }
            let found = follows.iter().filter_map(|(trail, it)| {
                let mut follow = it.clone();
                let mut way = tree.unit();
                match *trail {
                    Trail::Time => return Some(follow),
                    Trail::Event(name) => {
                        follow.along = Along::Event(self.event_number(name)?);
                        return Some(follow);
                    }
                    Trail::List(number) => {
                        let Some(id) = self.scroll(*view, number) else {
                            // A single point holds the value until the scroll appears.
                            let value = at_zero(&mut follow.points);
                            follow.along = Along::Time(0);
                            follow.again = false;
                            follow.points.clear();
                            follow.points.push([0.0, value]);
                            return Some(follow);
                        };
                        if matches!(
                            tree.rest(id),
                            Some(Rest {
                                places: Places::Children,
                                ..
                            })
                        ) {
                            follow.along = Along::Pages(id);
                            way = 0.01;
                        } else {
                            follow.along = Along::Scroll(id);
                        }
                    }
                    Trail::Slip(number) => {
                        follow.along = Along::Slip(self.slip_around(tree, *node, number)?);
                    }
                    Trail::Finger(number, axis) => {
                        let (of, finger_way) = self.finger(tree, *node, number)?;
                        if axis == 2 || axis == 0 && finger_way == super::ons::Axis::Down {
                            follow.along = Along::FingerDown(of);
                        } else {
                            follow.along = Along::FingerAcross(of);
                            way *= if tree.right_to_left() { -1.0 } else { 1.0 };
                        }
                    }
                }
                for point in &mut follow.points {
                    point[0] *= way;
                }
                Some(follow)
            });
            tree.set_follows(*node, found.collect())
                .expect("it can follow");
            !follows.is_empty()
        });
        self.trails = trails;
        self.paged.retain(|it| tree.parent(it.0).is_some());
        self.zoomed.retain(|it| tree.parent(it.0).is_some());
        self.turns.retain(|it| tree.parent(it.node).is_some());
        self.looks.forget_tracks();
    }

    /// Releases all shader paint slots currently owned by `node`.
    /// Pushes in reverse order so the immediate LIFO `alloc_paint` calls get the exact same slots in the same order.
    pub(super) fn release_paints(&mut self, node: Id) {
        for at in (0..self.live_paints.len()).rev() {
            if self.live_paints[at]
                .as_ref()
                .is_some_and(|it| it.node == node)
            {
                self.live_paints[at] = None;
                self.free_paints.push(at as u32);
            }
        }
    }

    /// Allocates (or reuses) a shader paint slot for `node` and returns `Color::Shader(slot)`.
    pub(super) fn alloc_paint(
        &mut self,
        node: Id,
        view: u32,
        theme: i64,
        spec: ShaderSpec,
    ) -> Color {
        if let Some(at) = self.live_paints.iter().position(|it| {
            it.as_ref()
                .is_some_and(|p| p.node == node && p.theme == theme && p.spec == spec)
        }) {
            return Color::Shader(at as u32);
        }
        let paint = LivePaint {
            node,
            view,
            theme,
            spec,
        };
        let at = if let Some(free) = self.free_paints.pop() {
            self.live_paints[free as usize] = Some(paint);
            free
        } else {
            let at = self.live_paints.len() as u32;
            self.live_paints.push(Some(paint));
            at
        };
        Color::Shader(at)
    }

    /// Resolves all live shader paints (colors and scroll/drag tracks) and updates `Tree::paints`.
    pub(super) fn sync_paints(&mut self, tree: &mut Tree) {
        if self.looks.shaders.is_empty() {
            self.live_paints.clear();
            self.free_paints.clear();
            tree.set_paints(Vec::new());
            return;
        }
        let mut last = None;
        for at in 0..self.live_paints.len() {
            let dead = self.live_paints[at]
                .as_ref()
                .is_some_and(|it| tree.parent(it.node).is_none());
            if dead {
                self.live_paints[at] = None;
                self.free_paints.push(at as u32);
            } else if self.live_paints[at].is_some() {
                last = Some(at);
            }
        }
        let Some(last) = last else {
            self.live_paints.clear();
            self.free_paints.clear();
            tree.set_paints(Vec::new());
            return;
        };
        self.live_paints.truncate(last + 1);
        self.free_paints.retain(|&idx| (idx as usize) <= last);
        let shader_count = self.looks.shaders.len();
        let unit = tree.unit();
        let rtl = tree.right_to_left();
        let mut out = Vec::with_capacity(last + 1);
        for at in 0..=last {
            let Some(paint) = self.live_paints[at].as_ref() else {
                out.push(ShaderFill {
                    program: 0,
                    fallback: Color::None,
                    uniforms: Vec::new(),
                });
                continue;
            };
            let (node, view, theme) = (paint.node, paint.view, paint.theme);
            let program = (paint.spec.program as usize).min(shader_count - 1) as u16;
            let fallback_raw = paint.spec.fallback;
            let uniforms_spec = paint.spec.uniforms.clone();
            let fallback = self.looks.color_of(theme, fallback_raw);
            let mut uniforms = Vec::with_capacity(uniforms_spec.len());
            for u in uniforms_spec {
                let resolved = match u {
                    SpecUniform::Float(v) => {
                        let f = v as f32;
                        ShaderUniform::Float(if f.is_finite() { f } else { 0.0 })
                    }
                    SpecUniform::Int(v) => {
                        ShaderUniform::Int(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                    }
                    SpecUniform::Color(c) => ShaderUniform::Color(self.looks.color_of(theme, c)),
                    SpecUniform::Track(track) => {
                        let resolved_along = match track.along {
                            Trail::Time => Some((Along::Time(track.run), 1.0f32)),
                            Trail::Event(name) => {
                                self.number_event(name);
                                self.event_number(name).map(|it| (Along::Event(it), 1.0))
                            }
                            Trail::List(number) => self.scroll(view, number).map(|id| {
                                if matches!(
                                    tree.rest(id),
                                    Some(Rest {
                                        places: Places::Children,
                                        ..
                                    })
                                ) {
                                    (Along::Pages(id), 0.01)
                                } else {
                                    (Along::Scroll(id), unit)
                                }
                            }),
                            Trail::Slip(number) => self
                                .slip_around(tree, node, number)
                                .map(|id| (Along::Slip(id), unit)),
                            Trail::Finger(number, axis) => {
                                self.finger(tree, node, number).map(|(of, finger_way)| {
                                    if axis == 2
                                        || axis == 0 && finger_way == super::ons::Axis::Down
                                    {
                                        (Along::FingerDown(of), unit)
                                    } else {
                                        (
                                            Along::FingerAcross(of),
                                            unit * if rtl { -1.0 } else { 1.0 },
                                        )
                                    }
                                })
                            }
                        };
                        match resolved_along {
                            Some((along, way)) => {
                                let mut points: Vec<[f32; 2]> =
                                    track.points.iter().map(|&[x, y]| [x * way, y]).collect();
                                layout::normalize_points(&mut points);
                                if matches!(along, Along::Time(_)) && points.is_empty() {
                                    ShaderUniform::Float(0.0)
                                } else {
                                    ShaderUniform::Track(ShaderTrack {
                                        along,
                                        again: track.again,
                                        points,
                                    })
                                }
                            }
                            None => {
                                let mut points = track.points.clone();
                                let value = if matches!(track.along, Trail::List(_)) {
                                    at_zero(&mut points)
                                } else {
                                    layout::normalize_points(&mut points);
                                    points.first().map_or(0.0, |p| p[1])
                                };
                                ShaderUniform::Float(value)
                            }
                        }
                    }
                };
                uniforms.push(resolved);
            }
            out.push(ShaderFill {
                program,
                fallback,
                uniforms,
            });
        }
        tree.set_paints(out);
    }

    /// The renderer finds an event of a plugin by a number that stays the same in the next version.
    fn number_event(&mut self, event: u32) {
        if let Some(name) = self.looks.events.get(event as usize)
            && !self.events.contains(name)
        {
            self.events.push(name.clone());
        }
    }

    fn event_number(&self, event: u32) -> Option<u32> {
        let name = self.looks.events.get(event as usize)?;
        let number = self.events.iter().position(|it| it == name)?;
        Some(number as u32)
    }

    /// The closest list with this number: in this view, or else in one around it and what that holds.
    pub(super) fn scroll(&self, mut v: u32, number: u32) -> Option<Id> {
        loop {
            if let Some(found) = self.scroll_in(v, number) {
                return Some(found);
            }
            v = Some(self.view(v).parent).filter(|&it| it != NONE)?;
        }
    }

    /// The closest box around a part, or the part itself, that hears the drag with this number, and its axis.
    fn finger(&self, tree: &Tree, mut node: Id, number: u32) -> Option<(Id, super::ons::Axis)> {
        loop {
            let of_node = self.hears.iter().filter(|it| it.0 == node);
            let mut drags = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Drag);
            if let Some(&(_, v, line)) = drags.find(|it| self.is_drag(it.1, it.2, number)) {
                return Some((node, self.axis(v, line)));
            }
            node = tree.parent(node)?;
        }
    }

    pub(super) fn scroll_in(&self, v: u32, number: u32) -> Option<Id> {
        let view = self.view(v);
        view.parts.iter().find_map(|part| {
            let at = match part.means {
                Means::List => told::list::NUMBER,
                Means::Pages => told::pages::NUMBER,
                Means::Holder(Kind::Scroll { .. }) => told::scroll::NUMBER,
                Means::View if part.of != NONE => return self.scroll_in(part.of, number),
                _ => return None,
            };
            let is = view.tale.int(part.line as usize, at) == i64::from(number);
            (is && part.node != NONE).then_some(part.node)
        })
    }

    /// What holds for the whole window.
    pub(super) fn set_now(&mut self, dark: bool, wide: bool, less_motion: bool) {
        let bit = |is: bool, bit| if is { bit } else { 0 };
        self.looks.now = bit(dark, DARK) | bit(wide, WIDE) | bit(less_motion, LESS_MOTION);
    }

    pub(in crate::live) fn is_wide(&self) -> bool {
        self.looks.now & WIDE != 0
    }

    pub(super) fn less_motion(&self) -> bool {
        self.looks.now & LESS_MOTION != 0
    }

    pub(super) fn is_less_motion(&self) -> bool {
        self.less_motion()
    }

    pub(super) fn usual_motion(tree: &mut Tree) -> u16 {
        motion(tree, USUAL)
    }

    /// Resolves `(enter_way, configured_motion)` for a screen from `look Name` -> `look screen`.
    /// `configured_motion` is `Some(m)` when `transition` was explicitly set, `None` when default (200 ms) applies.
    pub(super) fn screen_transition(
        &mut self,
        tree: &mut Tree,
        screen_look: i64,
    ) -> (Way, Option<u16>) {
        if self.less_motion() {
            return (Way::None, Some(0));
        }
        let mut set = Set::NOTHING;
        self.looks.fill(
            &mut set,
            0,
            number_of("screen"),
            screen_look,
            self.looks.now,
        );
        let way = match set.int(field::ENTER) {
            Some(1) => Way::Fade,
            Some(2) => Way::SlideEnd,
            Some(3) => Way::Grow,
            _ => Way::None,
        };
        let motion = set
            .got(field::TRANSITION)
            .map(|got| transition_motion(tree, Some(got)));
        (way, motion)
    }

    /// The topmost non-`over` page currently on the stack: `(screen_number, page_root_node, look_number)`.
    pub(super) fn top_page(&self, vm: &impl Interpreter) -> Option<(u64, Id, i64)> {
        let screen = self.screens.iter().rev().find(|it| !it.over)?;
        let view = self.view(screen.view);
        Some((screen.number, view.root, screen_look_number(vm, view.start)))
    }
}

fn screen_look_number(vm: &impl Interpreter, start: u32) -> i64 {
    let text = vm.text(start);
    let path = text.strip_prefix("view ").unwrap_or(text);
    number_of(path)
}

impl<I: Interpreter + Draws> Live<I> {
    /// Works out where everything is.
    pub(super) fn layout(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        let live = &RefCell::new((self, out));
        tree.layout(&mut Hands { live, measure })
    }

    /// Lets the toast stand above a bar at the bottom of the screen, once everything has its place. A tap that is meant for a tab reaches it so.
    pub(super) fn lift_toast(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        let Some((toast, _)) = self.views.toast else {
            return Ok(());
        };
        if self.views.screens.is_empty() {
            return Ok(());
        }
        self.layout(out, tree, measure)?;
        let base = self.views.screens.iter().rev().find(|it| !it.over);
        let root = base.map_or(NONE, |it| self.views.view(it.view).root);
        let bar = if root != NONE {
            tree.bar(root) - tree.covered()[3]
        } else {
            0
        };
        let above = if bar > 0 {
            bar as f32 / tree.unit() + 16.0
        } else {
            32.0
        };
        let values = Values {
            pad: [[16.0; 2], [32.0, above]],
            size: [Size::Fill(1.0); 2],
            align: Some(Align::Centre),
            justify: Justify::End,
            ..Values::default()
        };
        let node = self.views.view(toast.view).root;
        tree.set_values(node, values).expect("it was made for this");
        Ok(())
    }

    /// Puts each `popover` next to the part before it, once everything has its place: below it, above it when there is more room, and never over
    /// an edge or behind the keyboard.
    pub(super) fn place_beside(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        for at in 0..tree.kids(WINDOW).len() {
            let node = tree.kids(WINDOW)[at];
            let Some((v, line, Means::Above)) = self.views.heard_by(node) else {
                continue;
            };
            let view = self.views.view(v);
            let is = |part: &Part| part.means == Means::Above && part.line == line;
            let Some(at) = view.parts.iter().position(is) else {
                continue;
            };
            let Some(&panel) = tree.kids(node).first() else {
                continue;
            };
            if !view.tale.is_true(line as usize, told::above::BESIDE) {
                continue;
            }
            let of = |pad| Values {
                pad,
                size: [Size::Fill(1.0); 2],
                align: Some(Align::Start),
                justify: Justify::Start,
                ..Values::default()
            };
            let distance = |at, default| match view.tale.input(line as usize, at) {
                Told::Num(number) if number.is_finite() => (number as f32).max(0.0),
                _ => default,
            };
            let (edge, next) = (
                distance(told::above::EDGE, EDGE),
                distance(told::above::OFFSET, NEXT),
            );
            // As large as it wants to be, and at most as the window.
            tree.set_values(node, of([[edge; 2]; 2]))
                .expect("it holds others");
            self.layout(out, tree, measure)?;
            let unit = tree.unit();
            let (covered, window) = (tree.covered(), tree.size(WINDOW).unwrap_or_default());
            let before = self.views.before(v, at);
            let part = before.and_then(|it| Some((tree.in_window(it)?, tree.size(it)?)));
            let (part, size) = part.unwrap_or_default();
            let own = tree.size(panel).unwrap_or_default();
            let (edge, next) = ((edge * unit) as i32, (next * unit) as i32);
            // From where reading begins.
            let start = if tree.right_to_left() {
                window[0] - part[0] - size[0]
            } else {
                part[0]
            };
            let sides = if tree.right_to_left() {
                [covered[2], covered[0]]
            } else {
                [covered[0], covered[2]]
            };
            let ends = |axis: usize, sides: [i32; 2]| {
                let first = sides[0] + edge;
                (
                    first,
                    (window[axis] - sides[1] - edge - own[axis]).max(first),
                )
            };
            let (first, last) = ends(0, sides);
            let x = if start > last {
                start + size[0] - own[0]
            } else {
                start
            };
            let x = x.clamp(first, last);
            let (first, last) = ends(1, [covered[1], covered[3]]);
            let (below, above) = (part[1] + size[1] + next, part[1] - next - own[1]);
            // With room on neither side it covers the part, because all of it can be seen then.
            let y = if below > last && above >= first {
                above
            } else {
                below
            };
            let y = y.clamp(first, last);
            let far = |at: i32, side: i32| (at - side) as f32 / unit;
            let pad = [
                [far(x, sides[0]), 0.0],
                [far(y, covered[1]), edge as f32 / unit],
            ];
            tree.set_values(node, of(pad)).expect("it holds others");
        }
        Ok(())
    }
}

/// The holder around a part in the same view, skipping virtual loop markers.
fn around(parts: &[Part], at: usize) -> Option<usize> {
    (0..at).rev().find(|&it| {
        parts[it].end > at as u32 && !matches!(parts[it].means, Means::Loop | Means::Item)
    })
}

/// The first box that takes a tap here, in the order of drawing.
fn first_tapped(tree: &Tree, node: Id) -> Option<Id> {
    if tree.hears(node) & hears::TAP != 0 {
        return Some(node);
    }
    let mut kids = tree.kids(node).iter();
    kids.find_map(|&kid| first_tapped(tree, kid))
}

/// The line with what a view says about one of its parts.
fn says(view: &View, part: Part) -> Option<usize> {
    let from = view.parts.partition_point(|it| it.line <= part.line);
    says_among(view, from, part.end as usize)
}

/// The same for the parts from `at` on, without what is inside them.
fn says_among(view: &View, mut at: usize, end: usize) -> Option<usize> {
    while at < end {
        let part = view.parts[at];
        if part.means == Means::Says {
            return Some(part.line as usize);
        }
        if matches!(part.means, Means::Loop | Means::Item)
            && let Some(line) = says_among(view, at + 1, part.end as usize)
        {
            return Some(line);
        }
        at = part.end as usize;
    }
    None
}

/// The place in the table of a `transition`: a time in milliseconds, or a spring with stiffness and damping ratio.
fn transition_motion(tree: &mut Tree, got: Option<Got>) -> u16 {
    match got {
        Some(Got::Int(ms)) => motion(tree, ms),
        Some(Got::Spring(stiffness, ratio)) => {
            let k = if stiffness.is_finite() && stiffness > 0.0 {
                (stiffness as f32).clamp(0.01, 1e6)
            } else {
                300.0
            };
            let r = if ratio.is_finite() && ratio > 0.0 {
                (ratio as f32).clamp(0.01, 100.0)
            } else {
                0.8
            };
            let damping = (2.0 * r * k.sqrt()).clamp(0.01, 1e6);
            tree.motion_for(Motion::Spring {
                stiffness: k,
                damping,
            })
        }
        _ => 0,
    }
}

/// A `settle` that begins at this number: whether there is one, and then as in a look. Zero selects the usual spring. An explicit zero
/// duration needs its own entry.
pub(super) fn settle_motion(tree: &mut Tree, tale: &Tale, line: usize, first: u16) -> u16 {
    if !tale.is_true(line, first) {
        return 0;
    }
    let slots = [1, 2, 3, 4].map(|at| tale.input(line, first + at));
    match super::super::looks::transition(slots) {
        Some(Got::Int(ms)) if ms <= 0 => tree.motion_for(Motion::Time {
            ms: 0.0,
            curve: [0.25, 0.1, 0.25, 1.0],
        }),
        got => transition_motion(tree, got),
    }
}

/// The place in the table of a motion that takes so many milliseconds.
fn motion(tree: &mut Tree, ms: i64) -> u16 {
    if ms <= 0 {
        return 0;
    }
    tree.motion_for(Motion::Time {
        ms: ms.min(layout::LONGEST) as f32,
        curve: [0.25, 0.1, 0.25, 1.0],
    })
}

/// The last words of a `counting`, and how the renderer gets there from what `old` shows.
fn count<'t>(
    tale: &'t Tale,
    line: usize,
    of: u32,
    old: Option<(&Count, Reach)>,
    motion: u16,
) -> (&'t str, Count) {
    use told::counting::{BEGINS, DIGITS, FROM, HOW_MANY, STYLE, VALUE, WORDS};
    let mut words = tale.text(line, WORDS).split('|');
    let mut next = || words.next().unwrap_or_default();
    let shown = next();
    let [digits, point, group, groups, minus, percent] = [(); 6].map(|()| next().to_owned());
    let is_percent = tale.int(line, STYLE) == 1;
    let number = |at| tale.num(line, at) * if is_percent { 100.0 } else { 1.0 };
    let to = number(VALUE);
    let exactly = tale.is_true(line, DIGITS);
    let mut decimals = match tale.int(line, HOW_MANY) {
        most if exactly => most.clamp(0, 18) as u8,
        _ if is_percent => 0,
        _ => 3,
    };
    let mut can = fits(to, decimals);
    if can && !exactly {
        let mut all = (to.abs() * 10f64.powi(decimals.into())).round() as i64;
        while decimals > 0 && all % 10 == 0 {
            all /= 10;
            decimals -= 1;
        }
    }
    let (from, run, motion) = match old {
        Some((old, _)) if of == COUNTS && old.to == to => {
            // Dressed again on its way. It goes on, or stops with less motion.
            (old.from, old.run, if motion == 0 { 0 } else { old.motion })
        }
        Some((old, _)) if of == COUNTS => (old.to, old.run.wrapping_add(1), motion),
        _ if of == NONE && tale.is_true(line, FROM) => (number(BEGINS), 0, motion),
        _ => (to, 0, 0),
    };
    // A spring can go past its goal by as much as the whole way.
    can &= fits(from, decimals) && fits(to + (to - from), decimals);
    let (before, after) = percent
        .split_once('0')
        .filter(|_| is_percent)
        .unwrap_or_default();
    let count = Count {
        run,
        motion: if can { motion } else { 0 },
        from,
        to,
        decimals,
        digits,
        point,
        group,
        groups: [0, 1, 2].map(|at| {
            groups
                .as_bytes()
                .get(at)
                .map_or(0, |it| it.wrapping_sub(b'0'))
        }),
        minus,
        before: before.to_owned(),
        after: after.to_owned(),
    };
    (shown, count)
}

fn corners(looks: &Looks, unit: f32, right_to_left: bool, theme: i64, set: &Set) -> [f32; 4] {
    let [ts, te, bs, be] = [
        field::CORNERS_TOP_START,
        field::CORNERS_TOP_END,
        field::CORNERS_BOTTOM_START,
        field::CORNERS_BOTTOM_END,
    ]
    .map(|it| looks.corner(theme, set, it) * unit);
    if right_to_left {
        [te, ts, bs, be]
    } else {
        [ts, te, be, bs]
    }
}

/// How a box is drawn, and always also how it is while a finger is on it.
fn look(
    looks: &mut Looks,
    unit: f32,
    right_to_left: bool,
    theme: i64,
    set: &Set,
    pressed: &Set,
) -> Look {
    let border = set.plain(field::BORDER).unwrap_or(0.0) * unit;
    let shadow = match set.got(field::SHADOW) {
        Some(Got::Case(0, depth)) => depth as f32 * unit,
        _ => 0.0,
    };
    let shift =
        |set: &Set| [field::MOVE_X, field::MOVE_Y].map(|it| set.plain(it).unwrap_or(0.0) * unit);
    let mut look = Look {
        fill: looks.color(theme, set, field::FILL),
        gradient: looks.color(theme, set, field::GRADIENT),
        corners: corners(looks, unit, right_to_left, theme, set),
        border,
        shadow,
        shadow_down: shadow / 2.0,
        opacity: set.plain(field::OPACITY).unwrap_or(1.0),
        scale: set.plain(field::SCALE).unwrap_or(1.0),
        shift: shift(set),
        turn: set.plain(field::ROTATE).unwrap_or(0.0),
        blur: set.plain(field::BLUR).unwrap_or(0.0) * unit,
        cut_off: set.bool(field::CLIP).unwrap_or(false),
        cut_top: set.plain(field::CUT_TOP).unwrap_or(0.0).max(0.0) * unit,
        cut_bottom: set.plain(field::CUT_BOTTOM).unwrap_or(0.0).max(0.0) * unit,
        ..Look::default()
    };
    if look.gradient != Color::None {
        // Down, as a gradient does in CSS when nobody says more.
        look.angle = set.plain(field::GRADIENT_ANGLE).unwrap_or(180.0);
    }
    if border > 0.0 {
        look.border_color = looks.color_of(theme, set.int(field::INK).unwrap_or(named("ink")));
        let dash = set.plain(field::BORDER_DASH).unwrap_or(0.0).max(0.0) * unit;
        look.border_dash = if dash * 2.0 < 1.0 { 0.0 } else { dash };
    }
    if shadow > 0.0 {
        look.shadow_color = Color::Is(0x4000_0000);
    }
    look.pressed = Some(Pressed {
        opacity: pressed.plain(field::OPACITY).unwrap_or(1.0),
        scale: pressed.plain(field::SCALE).unwrap_or(1.0),
        fill: looks.color(theme, pressed, field::FILL),
        corners: corners(looks, unit, right_to_left, theme, pressed),
        shift: shift(pressed),
        turn: pressed.plain(field::ROTATE).unwrap_or(0.0),
    });
    look
}

/// The value of a scroll track at rest, including tracks that begin below zero.
fn at_zero(points: &mut Vec<[f32; 2]>) -> f32 {
    layout::normalize_points(points);
    let Some(&[first, value]) = points.first() else {
        return 0.0;
    };
    if first >= 0.0 {
        return value;
    }
    let after = points.partition_point(|point| point[0] <= 0.0);
    let [left, from] = points[after - 1];
    let Some(&[right, to]) = points.get(after) else {
        return from;
    };
    from + (to - from) * (-left / (right - left))
}

/// What moves in this look, and along what. The list or the drag may only come later, so its number isn't looked up yet.
fn follows(looks: &Looks, set: &Set, unit: f32, mirror: f32) -> Vec<(Trail, Follow)> {
    let all = [
        (field::OPACITY, Changes::Opacity, 1.0),
        (field::SCALE, Changes::Scale, 1.0),
        (field::MOVE_X, Changes::Across, unit * mirror),
        (field::MOVE_Y, Changes::Down, unit),
        (field::ROTATE, Changes::Turn, 1.0),
        (field::CUT_TOP, Changes::CutTop, unit),
        (field::CUT_BOTTOM, Changes::CutBottom, unit),
    ];
    let one = |(at, what, value): (u16, Changes, f32)| {
        let Some(Got::Track(place)) = set.got(at) else {
            return None;
        };
        let track = looks.track(place);
        // How a phone is held has nothing to do with the way of reading.
        let value = match track.along {
            Trail::Event(_) if what == Changes::Across => unit,
            _ => value,
        };
        let points = if track.points.is_empty() {
            // As far as the finger went, in units. No screen is larger than this.
            &[[-10_000.0; 2], [10_000.0; 2]]
        } else {
            &track.points[..]
        };
        let follow = Follow {
            what,
            along: Along::Time(track.run),
            again: track.again,
            points: points.iter().map(|it| [it[0], it[1] * value]).collect(),
        };
        Some((track.along.clone(), follow))
    };
    all.into_iter().filter_map(one).collect()
}

/// Only the opacity track of a leaf part (`text`, `counting`, `paragraph`, `link`, `canvas`).
fn opacity_follow(looks: &Looks, set: &Set) -> Vec<(Trail, Follow)> {
    let Some(Got::Track(place)) = set.got(field::OPACITY) else {
        return Vec::new();
    };
    let track = looks.track(place);
    let points = if track.points.is_empty() {
        &[[-10_000.0; 2], [10_000.0; 2]]
    } else {
        &track.points[..]
    };
    let follow = Follow {
        what: Changes::Opacity,
        along: Along::Time(track.run),
        again: track.again,
        points: points.to_vec(),
    };
    vec![(track.along.clone(), follow)]
}

fn style_bits(worn: Worn) -> u8 {
    let mut bits = 0;
    if worn.underline == Some(true) {
        bits |= Style::UNDERLINE;
    }
    if worn.strike == Some(true) {
        bits |= Style::STRIKE;
    }
    if worn.even_digits == Some(true) {
        bits |= Style::SAME_WIDTH;
    }
    bits
}

fn style(looks: &mut Looks, unit: f32, worn: Worn) -> Style {
    let color = looks.color_of(worn.theme, worn.ink);
    let font = looks.font_of(worn.theme, worn.font);
    Style {
        font: font.family.to_owned(),
        size: font.size * unit,
        weight: font.weight,
        slanted: worn.slanted.unwrap_or(font.slanted),
        line_height: font.line_height * unit,
        spacing: font.letter_spacing * unit,
        color,
        lines: style_bits(worn),
        ..Style::default()
    }
}

fn text_align(set: &Set) -> TextAlign {
    match set.int(field::TEXT_ALIGN) {
        Some(1) => TextAlign::Centre,
        Some(2) => TextAlign::End,
        _ => TextAlign::Start,
    }
}

fn text_lines(set: &Set) -> u16 {
    set.int(field::LINES).unwrap_or(0).clamp(0, 1000) as u16
}

fn shrink_pixels(set: &Set, scale: f32) -> f32 {
    let least = set.plain(field::SHRINK_TO).unwrap_or(0.0);
    if least.is_finite() && least > 0.0 {
        least * scale
    } else {
        0.0
    }
}

fn dress_text(tree: &mut Tree, node: Id, looks: &mut Looks, font_scale: f32, words: &Words) {
    let color = looks.color_of(words.worn.theme, words.worn.ink);
    let font = looks.font_of(words.worn.theme, words.worn.font);
    let scale = tree.unit() * font_scale;
    let plain = Plain {
        text: words.text,
        font: font.family,
        size: font.size * scale,
        weight: if words.bold {
            font.weight.max(700)
        } else {
            font.weight
        },
        slanted: words.worn.slanted.unwrap_or(font.slanted),
        line_height: font.line_height * scale,
        spacing: font.letter_spacing * scale,
        color,
        behind: words.behind,
        bits: style_bits(words.worn),
        align: text_align(words.set),
        lines: text_lines(words.set),
        selectable: words.selectable,
    };
    tree.set_plain(node, &plain).expect("it's a text");
}
