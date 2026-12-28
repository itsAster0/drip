//! What can be wrong with a screen. Each check is silent when it can't be sure, because a wrong finding costs more than a missed one.

use super::colors::{Rgb, contrast, enough, over, rgb, whole};
use super::settings::{Phone, Settings};
use super::{Asked, Check, Finding};
use crate::app::App;
use crate::look::theme::{hex, named_color};
use crate::look::{Sight, Tree};
use crate::seen;
use drip_compiler::{Built, ScreenPart, Spot, quoted, typed};
use drip_engine::layout::{Color, Content, Id, Paragraph, Style, TextAlign, hears};
use drip_engine::window::{Part, VEIL, extent_of, lines_of, widest_word};

/// A screen on one of the phones.
pub struct Page<'a, 'b> {
    pub app: &'a App,
    pub typed: &'a typed::App,
    pub built: &'a Built<'b>,
    pub sight: &'a Sight,
    /// What somebody can see or tap.
    pub parts: &'a [(Part, Vec<i64>, Vec<i64>)],
    /// What ends outside of the window where nothing scrolls, so far, and whether that is below.
    pub cuts: &'a [(Id, i32, bool)],
    pub phone: &'a Phone,
    pub settings: &'a Settings,
}

/// So many units off are nobody's concern: the letters of this computer aren't those of a phone.
const CLOSE: i32 = 3;
/// Less than this can't be hit, wherever it is. It's the limit of WCAG.
const LEAST_TAP: i32 = 24;
/// The most letters of a text in a message.
const LONG: usize = 40;

type Place = [i32; 4];

fn common(a: Place, b: Place) -> Option<Place> {
    let from = [0, 1].map(|axis| a[axis].max(b[axis]));
    let to = [0, 1].map(|axis| (a[axis] + a[axis + 2]).min(b[axis] + b[axis + 2]));
    let size = [to[0] - from[0], to[1] - from[1]];
    (size[0] > 0 && size[1] > 0).then_some([from[0], from[1], size[0], size[1]])
}

impl<'a> Page<'a, '_> {
    pub fn findings(&self) -> Vec<Finding> {
        let tree = Tree::new(self.app, self.built, self.sight);
        let mut found = vec![];
        for check in &self.settings.checks {
            match check {
                Check::Cut => self.cut(&tree, &mut found),
                Check::Covered => self.covered(&tree, &mut found),
                Check::Contrast => self.contrast(&tree, &mut found),
                Check::Tap => self.tap(&tree, &mut found),
                Check::Name => self.name(&tree, &mut found),
            }
        }
        found
    }

    /// The screen as a check of a plugin gets it.
    pub fn asked(&self, phone: usize, test: &str) -> Asked {
        let tree = Tree::new(self.app, self.built, self.sight);
        let (mut parts, mut spots) = (vec![], vec![]);
        for (part, own, of_text) in self.parts {
            let Some(i) = tree.at(part.node) else {
                continue;
            };
            let shows = part.text.as_ref().and_then(|it| tree.at(it.0)).unwrap_or(i);
            let hides = [own, of_text]
                .iter()
                .any(|it| !it.is_empty() && seen::drawn(self.app, self.built, it).1);
            let style = match tree.node(shows).and_then(|it| it.content.as_ref()) {
                Some(Content::Text(text) | Content::Counting { words: text, .. }) => {
                    text.pieces.first().map(|it| &it.style)
                }
                Some(Content::Input(input)) => Some(&input.style),
                _ => None,
            };
            let value = |color: Color| self.color(color).map(|it| whole(it.0));
            let text = part.text.as_ref().filter(|_| !hides);
            parts.push(ScreenPart {
                kind: part.kind.clone(),
                text: text.map_or(String::new(), |it| it.1.clone()),
                label: if hides {
                    String::new()
                } else {
                    part.says.clone()
                },
                place: part.place,
                depth: part.depth,
                taps: tree.node(i).is_some_and(|it| it.hears & hears::TAP != 0),
                ink: style.and_then(|it| value(it.color)),
                fill: tree.node(i).and_then(|it| value(it.look.fill)),
                letters: style.map_or(0.0, |it| f64::from(it.size)),
            });
            spots.push(self.spot(i));
        }
        Asked {
            parts,
            spots,
            phone,
            test: test.into(),
        }
    }

    /// The call in the app that drew this. Whoever reads a finding has to be able to do something about it.
    fn spot(&self, i: usize) -> Option<Spot> {
        let mut calls = self.sight.laid[i].1.iter();
        calls.find_map(|&site| {
            let spot = self.built.drawn(site)?.0;
            let own = self.app.files.get(spot.file).is_some_and(|it| !it.plugin);
            own.then_some(spot)
        })
    }

    fn find(&self, check: Check, i: usize, message: String, fix: String) -> Option<Finding> {
        Some(Finding {
            code: check.name().into(),
            spot: self.spot(i)?,
            message,
            fix: Some(fix),
            by: String::new(),
            how_bad: 0.0,
        })
    }

    fn paragraph(&self, tree: &Tree, i: usize) -> Option<&'a Paragraph> {
        match self
            .sight
            .nodes
            .get(&self.sight.laid[i].0.node)?
            .content
            .as_ref()?
        {
            Content::Text(text) | Content::Counting { words: text, .. } if !tree.is_empty(i) => {
                Some(text)
            }
            _ => None,
        }
    }

    /// A text as a message names it.
    fn words(&self, tree: &Tree, i: usize) -> String {
        if tree.is_private(i) {
            return "A private text".into();
        }
        let text = match tree.node(i).and_then(|it| it.content.as_ref()) {
            Some(Content::Text(text) | Content::Counting { words: text, .. }) => {
                text.pieces.iter().map(|it| &*it.text).collect()
            }
            Some(Content::Input(input)) if !input.hint.is_empty() => input.hint.clone(),
            Some(Content::Input(_)) => return "A field".into(),
            _ => String::new(),
        };
        if text.is_empty() {
            // What can be tapped has a text inside.
            let mut inside = tree
                .inside(i)
                .filter(|&it| self.paragraph(tree, it).is_some());
            return inside
                .next()
                .map_or("This".into(), |it| self.words(tree, it));
        }
        match text.char_indices().nth(LONG) {
            Some((end, _)) => format!("{}..", quoted(&text[..end])),
            None => quoted(&text),
        }
    }

    /// Where the letters of a text are, which can be less than its part of the screen.
    fn letters(&self, i: usize, text: &Paragraph) -> Place {
        let [x, y, width, height] = self.sight.laid[i].0.place;
        let [wide, tall] = extent_of(text, width);
        let left = width - wide;
        let from = match (text.align, self.phone.right_to_left) {
            (TextAlign::Centre, _) => left / 2,
            (TextAlign::Start, false) | (TextAlign::End, true) => 0,
            _ => left,
        };
        [x + from.max(0), y, wide, tall.min(height)]
    }

    /// Somebody can see it now, or after scrolling.
    fn is_there(&self, tree: &Tree, i: usize) -> bool {
        let place = tree.place(i);
        place[2] > 0 && place[3] > 0 && tree.invisible(i).is_none() && tree.covered(i).is_none()
    }

    fn cut(&self, tree: &Tree, found: &mut Vec<Finding>) {
        for &(node, far, below) in self.cuts {
            let Some(i) = tree.at(node).filter(|&it| tree.invisible(it).is_none()) else {
                continue;
            };
            let (side, fix) = match below {
                true => (
                    "below",
                    "put a `scroll` around it, or let one part take the room that is left with `height: .fill`",
                ),
                false => (
                    "beside",
                    "let it have less room with `width: .fill`, so that its text breaks, or put a `scroll(across: true)` around it",
                ),
            };
            let far = match tree.is_private(i) {
                true => "ends".to_string(),
                false => format!("ends {far}"),
            };
            let message = format!(
                "{} {far} {side} the window, and nothing scrolls there",
                self.words(tree, i)
            );
            let page = tree.holders(i).filter(|&it| self.spot(it).is_some()).last();
            if let Some(mut it) = self.find(Check::Cut, i, message, fix.into()) {
                // A page that is too long is one finding, and not one for each part that is too far down.
                it.by = format!("{side} {}", page.map_or(String::new(), |it| tree.line(it)));
                found.push(it);
            }
        }
        let texts = (0..self.sight.laid.len()).filter_map(|i| Some((i, self.paragraph(tree, i)?)));
        let texts: Vec<_> = texts.filter(|it| self.is_there(tree, it.0)).collect();
        for &(i, text) in &texts {
            if tree.is_private(i) {
                continue;
            }
            let own = self.letters(i, text);
            // The first box around it that somebody sees, or that cuts what is in it.
            let frame = tree.holders(i).skip(1).find(|&it| {
                let look = tree.node(it).map(|it| (&it.look, it.scroll.is_some()));
                look.is_some_and(|(look, scrolls)| {
                    scrolls || look.cut_off || look.fill != Color::None || look.border > 0.0
                })
            });
            if let Some(frame) = frame.filter(|&it| {
                // The page itself ends with the window, and that is told already.
                self.spot(it).is_some() && tree.node(it).is_some_and(|it| it.scroll.is_none())
            }) {
                let of = tree.place(frame);
                let over = [0, 1].map(|axis| {
                    (own[axis] + own[axis + 2] - of[axis] - of[axis + 2]).max(of[axis] - own[axis])
                });
                let axis = usize::from(over[1] >= over[0]);
                if over[axis] > CLOSE {
                    let (long, side) = [("wide", "width"), ("high", "height")][axis];
                    let message = format!(
                        "{} is {} larger than the box around it, which is {} {long}",
                        self.words(tree, i),
                        over[axis],
                        of[axis + 2]
                    );
                    let line = tree.line(frame);
                    let clipped = tree.node(frame).is_some_and(|it| it.look.cut_off);
                    let fix = if clipped {
                        format!(
                            "leave out the `{side}` of the box at {line} and let a `pad` make it larger, or add `// ui: cut ok, <reason>` if `clip: true` cuts this on purpose"
                        )
                    } else {
                        format!(
                            "leave out the `{side}` of the box at {line}, and let a `pad` make it larger"
                        )
                    };
                    found.extend(self.find(Check::Cut, i, message, fix));
                    continue;
                }
            }
            // A word that is broken inside, such as a long one of another language.
            let (word, wide) = widest_word(text);
            let is_word = word.chars().count() > 3 && word.chars().all(char::is_alphabetic);
            if is_word && wide * 10 > tree.place(i)[2] * 12 {
                let message = format!(
                    "The word {} needs {wide}, and has {}, so it breaks inside",
                    quoted(&word),
                    tree.place(i)[2]
                );
                let fix =
                    "give it more room with `width: .fill`, or put what is next to it below it"
                        .into();
                found.extend(self.find(Check::Cut, i, message, fix));
            }
        }
    }

    fn covered(&self, tree: &Tree, found: &mut Vec<Finding>) {
        let texts = (0..self.sight.laid.len()).filter_map(|i| Some((i, self.paragraph(tree, i)?)));
        let texts = texts.filter(|it| {
            let place = tree.place(it.0);
            place[2] > 0 && place[3] > 0 && tree.is_still(it.0) && tree.invisible(it.0).is_none()
        });
        // A line is taller than its letters, so two that only touch are fine.
        let inner = |i: usize, text: &Paragraph| {
            let [x, y, wide, tall] = self.letters(i, text);
            let line = tall / lines_of(text, tree.place(i)[2]).max(1);
            [x, y + line / 5, wide, tall - line * 2 / 5]
        };
        let texts: Vec<_> = texts.map(|(i, text)| (i, inner(i, text))).collect();
        for (at, &(i, own)) in texts.iter().enumerate() {
            // What lies over the whole screen, such as a question, covers what is below because it has to.
            let seen = |other: usize| tree.over_the_screen(i) == tree.over_the_screen(other);
            if tree.covered(i).is_some() {
                continue;
            }
            let other = texts[at + 1..].iter().find(|&&(other, place)| {
                let Some([_, _, wide, tall]) = common(own, place) else {
                    return false;
                };
                let least = own[2].min(place[2]);
                seen(other)
                    && tree.same_scroll(i, other)
                    && tree.covered(other).is_none()
                    && tall * 3 > own[3].min(place[3])
                    && wide * 5 > least
                    && tree.sees_through(i, other)
            });
            if let Some(&(other, _)) = other {
                let message = format!(
                    "{} and {} of {} lie on each other",
                    self.words(tree, i),
                    self.words(tree, other),
                    tree.line(other)
                );
                let fix =
                    "put them into a `row` or a `column`, where each has room of its own".into();
                found.extend(self.find(Check::Covered, i, message, fix));
            }
        }
    }

    /// The colours behind a text, one for each end of a gradient, and the part that hides all below. Nothing when a picture or something that
    /// moves is there.
    fn behind(&self, tree: &Tree, i: usize, own: Place) -> Option<(Vec<Rgb>, usize)> {
        let mut layers: Vec<(Vec<Rgb>, f64)> = vec![];
        let mut last = None;
        for at in (0..i).rev() {
            let Some(node) = tree.node(at) else { continue };
            let place = tree.place(at);
            let Some(part) = common(place, own) else {
                continue;
            };
            if tree.invisible(at).is_some() {
                continue;
            }
            let look = &node.look;
            let is_picture = matches!(
                node.content,
                Some(Content::Image { .. } | Content::Canvas(_) | Content::Phone { .. })
            );
            if is_picture || look.blur > 0.0 {
                return None;
            }
            let Some(fill) = self.color(look.fill) else {
                continue;
            };
            // Something next to it that only touches it, or that moves.
            if part != own || !tree.is_still(at) {
                return None;
            }
            let opacity: f64 = tree.holders(at).map(|it| tree.opacity(it)).product();
            let mut colors = vec![fill];
            colors.extend(self.color(look.gradient));
            let clear = opacity * f64::from(fill.1) / 255.0;
            layers.push((colors.iter().map(|it| it.0).collect(), clear));
            if clear > 0.99 {
                last = Some(at);
                break;
            }
        }
        let last = last?;
        let mut all = layers.pop()?.0;
        while let Some((colors, clear)) = layers.pop() {
            all = (all.iter())
                .flat_map(|below| colors.iter().map(move |it| over(*it, *below, clear)))
                .collect();
        }
        Some((all, last))
    }

    /// A colour, and how much of what is below it hides, up to 255.
    fn color(&self, color: Color) -> Option<(Rgb, u8)> {
        let value = match color {
            Color::None => return None,
            Color::Is(value) => value,
            Color::Named(at) => *self.sight.colors.get(at as usize)?,
            Color::Shader(at) => {
                let fb = self.sight.paints.get(at as usize)?.fallback;
                return match fb {
                    Color::Shader(_) => None,
                    other => self.color(other),
                };
            }
        };
        Some((rgb(value), (value >> 24) as u8)).filter(|it| it.1 > 0)
    }

    fn contrast(&self, tree: &Tree, found: &mut Vec<Finding>) {
        for i in 0..self.sight.laid.len() {
            let Some(text) = self.paragraph(tree, i) else {
                continue;
            };
            if !self.is_there(tree, i) || tree.is_off(i) || tree.is_silent(i) {
                continue;
            }
            let own = self.letters(i, text);
            let Some((page, last)) = self.behind(tree, i, own) else {
                continue;
            };
            let around: Vec<usize> = tree.holders(last).collect();
            let opacity: f64 = (tree.holders(i))
                .filter(|it| !around.contains(it))
                .map(|it| tree.opacity(it))
                .product();
            for piece in &text.pieces {
                let Some((ink, clear)) = self.color(piece.style.color) else {
                    continue;
                };
                let behind = match self.color(piece.style.behind) {
                    Some((color, 255)) => vec![color],
                    Some(_) => continue,
                    None => page.clone(),
                };
                let least = self.least(&piece.text, &piece.style);
                let opacity = opacity * f64::from(clear) / 255.0;
                // The better end of a gradient counts, because nobody knows where the letters are.
                let of = |it: &Rgb| contrast(over(ink, *it, opacity), *it);
                let (best, at) = behind
                    .iter()
                    .map(|it| (of(it), it))
                    .fold((0.0, &behind[0]), |a, b| if b.0 > a.0 { b } else { a });
                // Rounding of the last sign is no fault.
                if best >= least - 0.05 {
                    continue;
                }
                // Whichever of the two has to change less.
                let ways = [
                    (piece.style.color, ink, enough(ink, &behind, least), "ink"),
                    (
                        self.fill_of(tree, last, &behind),
                        *at,
                        enough(*at, &[ink], least),
                        "fill",
                    ),
                ];
                let ways = ways.into_iter().filter_map(|(color, now, better, field)| {
                    let better = better.filter(|_| color != Color::None)?;
                    let far: f64 = (0..3).map(|it| (now[it] - better[it]).abs()).sum();
                    Some((far, color, hex(whole(better)), field))
                });
                let fix = match ways.min_by(|a, b| a.0.total_cmp(&b.0)) {
                    None => "take other colours".into(),
                    Some((_, color, better, field)) => {
                        let (app, typed) = (self.app, self.typed);
                        match named_color(app, typed, self.sight, color, self.phone.dark) {
                            Some((name, Some(line))) => format!("make `{name}` {better} at {line}"),
                            // It's a colour of the language, which the app's own theme can replace.
                            Some((name, None)) => {
                                let group = if self.phone.dark { "dark" } else { "colors" };
                                format!("write `{name}: {better}` into the `{group}` of your theme")
                            }
                            None => format!("such as `{field}: {better}`"),
                        }
                    }
                };
                let fix = match opacity < 1.0 {
                    true => "give it more `opacity`, or a colour of its own that is as pale as it should be".into(),
                    false => fix,
                };
                let message = format!(
                    "{} is {} on {}, a contrast of {:.1}. Letters like these need {least}",
                    self.words(tree, i),
                    hex(whole(over(ink, *at, opacity))),
                    hex(whole(*at)),
                    (best * 10.0).floor() / 10.0
                );
                if let Some(mut it) = self.find(Check::Contrast, i, message, fix) {
                    // The same two colours are one finding, wherever they are.
                    // With `opacity` they are others on each page, and the line is the cause.
                    if opacity == 1.0 {
                        it.by = format!("{} {}", whole(ink), whole(*at));
                    }
                    it.how_bad = least - best;
                    found.push(it);
                }
            }
        }
    }

    /// The colour behind a text, when it's a single one that somebody can change.
    fn fill_of(&self, tree: &Tree, last: usize, behind: &[Rgb]) -> Color {
        let fill = tree.node(last).map_or(Color::None, |it| it.look.fill);
        let same = self
            .color(fill)
            .is_some_and(|it| whole(it.0) == whole(behind[0]));
        if same && behind.len() == 1 {
            fill
        } else {
            Color::None
        }
    }

    /// Large letters need less, and so does a sign such as an arrow.
    fn least(&self, text: &str, style: &Style) -> f64 {
        let size = style.size / self.phone.letters;
        let is_large = size >= 24.0 || size >= 18.6 && style.weight >= 700;
        let is_text = text.starts_with(VEIL) || text.chars().any(char::is_alphanumeric);
        match is_large || !is_text {
            true => self.settings.contrast * 3.0 / 4.5,
            false => self.settings.contrast,
        }
    }

    /// Where a finger can touch something. A field is as large as the box around it, which the language makes.
    fn target(&self, tree: &Tree, i: usize) -> usize {
        match tree.node(i).and_then(|it| it.content.as_ref()) {
            Some(Content::Input(_)) => tree.holders(i).nth(1).unwrap_or(i),
            _ => i,
        }
    }

    /// Everything that a finger can do something with.
    fn taps(&self, tree: &Tree) -> Vec<usize> {
        let all = (0..self.sight.laid.len()).filter(|&i| {
            let Some(node) = tree.node(i) else {
                return false;
            };
            let hears = node.hears & (hears::TAP | hears::LONG) != 0;
            let field = matches!(&node.content, Some(Content::Input(it)) if it.on);
            (hears || field) && !tree.is_off(i) && self.is_there(tree, i)
        });
        all.collect()
    }

    fn tap(&self, tree: &Tree, found: &mut Vec<Finding>) {
        let taps = self.taps(tree);
        let need = self.settings.tap;
        for &i in &taps {
            let target = self.target(tree, i);
            let own = tree.place(target);
            // Half of it is scrolled away, or it's on its way.
            if tree.seen(target) != Some(own) || !tree.is_still(i) {
                continue;
            }
            let hides = tree
                .inside(i)
                .any(|it| self.paragraph(tree, it).is_some() && tree.is_private(it));
            for (axis, (long, way)) in [("wide", "next to"), ("high", "from")]
                .into_iter()
                .enumerate()
            {
                let size = own[axis + 2];
                if size >= need || hides && axis == 0 {
                    continue;
                }
                let mut wide = own;
                wide[axis] -= (need - size) / 2;
                wide[axis + 2] = need;
                let close = taps.iter().copied().filter(|&it| {
                    it != i
                        && !tree.holders(it).any(|it| it == i)
                        && !tree.holders(i).any(|holder| holder == it)
                        && tree.over_the_screen(i) == tree.over_the_screen(it)
                });
                let far = |it: usize| {
                    let place = tree.seen(self.target(tree, it))?;
                    common(wide, place)?;
                    Some(
                        (place[axis] - own[axis] - size)
                            .max(own[axis] - place[axis] - place[axis + 2]),
                    )
                };
                let close = close.filter_map(|it| Some((far(it)?, it))).min();
                // A few units into the next one are nobody's concern.
                let close = close.filter(|it| it.0 >= 0 && (need - size) / 2 - it.0 > CLOSE);
                let (message, by) = match close {
                    Some((far, other)) => {
                        let line = tree.line(other);
                        let mut both = [tree.line(i), line.clone()];
                        both.sort();
                        let message = format!(
                            "{} is {size} {long} and only {far} {way} {} of {line}. A finger needs {need}, so it hits the wrong one",
                            self.words(tree, i),
                            self.words(tree, other)
                        );
                        // Two that are too close to each other are one finding.
                        (message, both.join(" "))
                    }
                    None if size < LEAST_TAP && need >= LEAST_TAP => {
                        let words = self.words(tree, i);
                        (
                            format!("{words} is {size} {long}. A finger needs {need}"),
                            String::new(),
                        )
                    }
                    None => continue,
                };
                let name = ["width", "height"][axis];
                let fix = format!("make it larger with a `pad`, or give it `{name}: {need}`");
                if let Some(mut it) = self.find(Check::Tap, i, message, fix) {
                    it.by = by;
                    found.push(it);
                }
                break;
            }
        }
    }

    fn name(&self, tree: &Tree, found: &mut Vec<Finding>) {
        for i in self.taps(tree) {
            let Some(node) = tree.node(i) else { continue };
            if tree.is_silent(i) || matches!(node.content, Some(Content::Phone { .. })) {
                continue;
            }
            if let Some(Content::Input(input)) = &node.content {
                let named = [&input.hint, &node.says.label, &node.tip]
                    .iter()
                    .any(|it| !it.is_empty())
                    || tree
                        .holders(i)
                        .skip(1)
                        .any(|it| tree.node(it).is_some_and(|it| !it.says.label.is_empty()));
                if !named {
                    let message = "A screen reader has no name for this field".into();
                    let fix = "give it a `hint`, or `about: \"..\"` when a text next to it says what it's for".into();
                    found.extend(self.find(Check::Name, i, message, fix));
                }
                continue;
            }
            let says = |it: usize| {
                let node = tree.node(it)?;
                let text = match &node.content {
                    Some(Content::Text(text) | Content::Counting { words: text, .. }) => {
                        text.pieces.iter().any(|it| !it.text.trim().is_empty())
                    }
                    Some(Content::Input(_)) => true,
                    // It says so itself.
                    Some(Content::Phone { .. }) => true,
                    _ => false,
                };
                Some(
                    text && !tree.is_silent(it)
                        || !node.says.label.is_empty()
                        || !node.tip.is_empty(),
                )
            };
            let named = says(i) == Some(true) || tree.inside(i).any(|it| says(it) == Some(true));
            // What closes a question with a tap next to it isn't a part of its own.
            if named || tree.is_scrim(i) {
                continue;
            }
            let message = "A screen reader has no name for this, although it can be tapped".into();
            let fix = "write `says(.Button, label: \"..\")` in it, or `about: \"..\"` for an icon or a picture".into();
            found.extend(self.find(Check::Name, i, message, fix));
        }
    }
}
