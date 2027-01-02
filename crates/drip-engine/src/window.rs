//! The window of a test: it shows what a phone would, with letters of a fixed size, and taps what a person would find there.

use crate::layout::{
    Along, Changes, Content, Id, InputKind, Measure, Mistake, Paragraph, Role, Screen, Shown,
    WINDOW, hears, read_questions, write_answers,
};

use crate::live::{Paper, Scale};
use drip_code::border::Value;
use std::time::Duration;

const WIDTH: i32 = 400;
const HEIGHT: i32 = 800;
/// How wide a letter and how tall a line is, for one of the size of the text.
const LETTER: f32 = 0.5;
const LINE: f32 = 1.25;

pub struct Window {
    pub screen: Screen,
    /// What is below it can't be seen.
    pub height: i32,
    /// Where each pager stood last.
    pub stood: Vec<(Id, u16)>,
}

impl Default for Window {
    fn default() -> Self {
        Window {
            screen: Screen::default(),
            height: HEIGHT,
            stood: Vec::new(),
        }
    }
}

/// A text on the screen, and the sites of the calls that drew it: [`Views::sites`](crate::live::Views::sites).
pub struct Text {
    pub text: String,
    pub sites: Vec<i64>,
}

/// What a person can see or tap, for `drip show`. A box that only arranges others is none.
pub struct Part {
    /// How many others are around it.
    pub depth: usize,
    /// Such as `button`. Empty for a plain text.
    pub kind: String,
    pub node: Id,
    /// What it shows, and the node that does.
    pub text: Option<(Id, String)>,
    /// What a screen reader says in place of the text.
    pub says: String,
    /// Such as `on`, or `disabled`.
    pub states: Vec<String>,
    /// x, y, width and height in the window.
    pub place: [i32; 4],
    /// Outside of the window, or scrolled away.
    pub away: bool,
}

/// A window that tests also look at, besides their own.
pub struct Phone {
    /// Such as `a small phone (320x640)`.
    pub name: &'static str,
    pub size: [i32; 2],
    /// How large its letters are, as a part of the usual size.
    pub letters: f32,
}

/// Each app should fit these. The first one is about the smallest that is sold, and the second one is a usual one of somebody who
/// needs larger letters.
pub const PHONES: [Phone; 2] = [
    Phone {
        name: "a small phone (320x640)",
        size: [320, 640],
        letters: 1.0,
    },
    Phone {
        name: "a phone with large letters (360x740, letters 1.3 times as large)",
        size: [360, 740],
        letters: 1.3,
    },
];

/// Something that ends outside of the window, where nothing scrolls to it.
pub struct Cut {
    /// The place of the phone in [`PHONES`].
    pub phone: usize,
    pub sites: Vec<i64>,
    /// What it shows, and the sites of that.
    pub text: Option<(String, Vec<i64>)>,
    /// So many units are outside, at the side or below.
    pub over: i32,
    pub below: bool,
}

/// What someone wants to know of a run besides how it ended.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Want {
    /// The texts, for the message of a test that failed.
    #[default]
    Texts,
    /// The whole screen at the end of a test.
    Screen,
    /// The screen of an app after its start. What it asks for gets no answer.
    Start,
}

/// Something that a test was asked for and answers.
pub struct Asked {
    pub name: String,
    pub inputs: Vec<Value>,
    /// The time in the test.
    pub at: Duration,
    pub came: Came,
    /// Only for somebody who looks into the app, as the next two: the functions that wait for it and where in them, the innermost first.
    pub places: Vec<(usize, usize)>,
    /// The source that is fetched with it, and why it's fetched now.
    pub fetch: Option<(String, String)>,
    /// What it gave.
    pub gave: Vec<Value>,
}

/// What became of it.
#[derive(Clone, PartialEq)]
pub enum Came {
    /// It still waits.
    Not,
    /// Nobody waits for one like this.
    Told,
    /// Then, and as which of all answers.
    Answered(Duration, usize),
    /// Then, and why when that is known.
    Dropped(Duration, Option<String>),
}

/// What a step of a test took, such as a tap with all that came of it before time went on.
pub struct Cost {
    /// As the test writes it.
    pub what: String,
    pub time: Duration,
    /// The part of it in the script, also of the script that draws.
    pub script: Duration,
    /// Where everything goes, and what the renderer is told.
    pub layout: Duration,
    /// Bytes for the values of the script.
    pub made: u64,
    /// The views that were drawn, and why.
    pub drawn: Vec<(String, String)>,
    /// The sources that were fetched, and why.
    pub fetched: Vec<(String, String)>,
}

/// What a test saw of its screen last.
#[derive(Default)]
pub struct Seen {
    pub want: Want,
    /// `None` while no screen is open.
    pub texts: Option<Vec<Text>>,
    pub missed: Option<Missed>,
    /// Each with its sites and those of its text.
    pub parts: Vec<(Part, Vec<i64>, Vec<i64>)>,
    /// What the test was asked for and has an answer to, in this order.
    pub asked: Vec<Asked>,
    /// Only when someone wants to know.
    pub costs: Option<Vec<Cost>>,
    /// What the instruction of a function at a place took in all, and how often it ran.
    pub spent: Vec<(usize, usize, Duration, u64)>,
    /// Somebody looks into the app, so `asked` has everything that it asked for or read from the phone.
    pub looks: bool,
    /// The effects without an answer, for [`Want::Start`].
    pub waits: Vec<String>,
    /// Whether to look at the [`PHONES`] at the end, and what doesn't fit them.
    pub fits: bool,
    pub cuts: Vec<Cut>,
}

/// A `press` or a `write` that found nothing.
pub struct Missed {
    pub types: bool,
    pub what: String,
    pub by: String,
    /// What it could have found.
    pub among: Vec<Text>,
}

/// What a private text begins with in an app that somebody looks into. No text has it, because it stands for no letter.
pub const VEIL: char = '\u{fdd0}';

/// What stands for a private text. How long it is says nothing about it.
fn seen(text: &str) -> &str {
    if text.starts_with(VEIL) {
        "private"
    } else {
        text
    }
}

/// Letters of a fixed size. Lines break between words, and inside one that is too long.
pub struct Letters;

impl Measure for Letters {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        let Ok(questions) = read_questions(questions) else {
            return Vec::new();
        };
        let size = |(width, paragraph): &(i32, Paragraph)| {
            if *width == -2 {
                return [widest_word(paragraph).1, 0, 0, 0];
            }
            let [wide, tall] = extent_of(paragraph, *width);
            let mut lines = lines_of(paragraph, *width);
            if paragraph.lines > 0 {
                lines = lines.min(i32::from(paragraph.lines));
            }
            [wide, tall, letter_of(paragraph).1 * 3 / 4, lines]
        };
        write_answers(&questions.iter().map(size).collect::<Vec<_>>())
    }
}

/// A test has no pictures, so nothing is drawn. Every image that it shows is a square of 100.
impl Paper for Letters {
    fn scale(&mut self) -> Scale {
        Scale {
            unit: 1.0,
            font_scale: 1.0,
            short_side: WIDTH,
            right_to_left: false,
        }
    }

    fn image(&mut self, _source: &str) -> Option<[i32; 2]> {
        Some([100, 100])
    }

    fn paint(&mut self, _size: [i32; 2], _block: &[u8]) -> Result<String, String> {
        Ok("still.png".into())
    }
}

/// How wide a letter of a text is, and how tall a line.
fn letter_of(paragraph: &Paragraph) -> (i32, i32) {
    let styles = std::iter::once(&paragraph.style).chain(
        paragraph
            .pieces
            .iter()
            .filter(|it| it.picture.is_none())
            .map(|it| &it.style),
    );
    let mut wide = 0.0f32;
    let mut tall = 0.0f32;
    for style in styles {
        wide = wide.max((style.size * LETTER + style.spacing).max(1.0));
        let line = if style.line_height > 0.0 {
            style.line_height
        } else {
            style.size * LINE
        };
        tall = tall.max(line);
    }
    for piece in &paragraph.pieces {
        if let Some(picture) = &piece.picture {
            tall = tall.max(picture.height);
        }
    }
    (wide.ceil() as i32, tall.ceil() as i32)
}

/// Text seen by the headless line breaker: inline pictures become fixed-width placeholders.
fn measurable_text(paragraph: &Paragraph, letter: i32) -> String {
    let mut text = String::new();
    let unit = letter.max(1) as f32;
    for piece in &paragraph.pieces {
        if let Some(picture) = &piece.picture {
            let cells = (picture.width / unit).ceil().max(1.0) as usize;
            for _ in 0..cells {
                text.push('x');
            }
        } else {
            text.push_str(seen(&piece.text));
        }
    }
    text
}

/// The lines of all of a text, and how many letters the longest has. Less than 0 is no limit for the width.
fn lines_and_widest(paragraph: &Paragraph, width: i32) -> (i32, usize) {
    let letter = letter_of(paragraph).0.max(1);
    let fits = if width < 0 {
        usize::MAX
    } else {
        (width / letter).max(1) as usize
    };
    let text = measurable_text(paragraph, letter);
    let (mut lines, mut widest) = (0, 0);
    for text in text.split('\n') {
        let (more, wide) = broken(text, fits);
        lines += more;
        widest = widest.max(wide);
    }
    (lines, widest)
}

/// How wide and how tall the letters of a text are at this width.
pub fn extent_of(paragraph: &Paragraph, width: i32) -> [i32; 2] {
    let (letter, line) = letter_of(paragraph);
    let (mut lines, widest) = lines_and_widest(paragraph, width);
    if paragraph.lines > 0 {
        lines = lines.min(i32::from(paragraph.lines));
    }
    [widest as i32 * letter, lines * line]
}

/// The longest word or inline picture of a text, and how wide it is.
/// Words split across styled pieces count as one whole word; an inline picture ends the word.
pub fn widest_word(paragraph: &Paragraph) -> (String, i32) {
    let letter = letter_of(paragraph).0;
    let mut widest_text = String::new();
    let mut widest = 0i32;
    let mut current = String::new();
    let finish = |current: &mut String, widest_text: &mut String, widest: &mut i32| {
        if current.is_empty() {
            return;
        }
        let width = current.chars().count() as i32 * letter;
        if width > *widest {
            *widest = width;
            *widest_text = std::mem::take(current);
        } else {
            current.clear();
        }
    };
    for piece in &paragraph.pieces {
        if let Some(picture) = &piece.picture {
            finish(&mut current, &mut widest_text, &mut widest);
            let width = picture.width.ceil().max(1.0) as i32;
            if width > widest {
                widest = width;
                widest_text.clear();
            }
        } else {
            for ch in seen(&piece.text).chars() {
                if ch.is_whitespace() {
                    finish(&mut current, &mut widest_text, &mut widest);
                } else {
                    current.push(ch);
                }
            }
        }
    }
    finish(&mut current, &mut widest_text, &mut widest);
    (widest_text, widest)
}

/// How many lines all of a text takes at this width, also when it may only have fewer.
pub fn lines_of(paragraph: &Paragraph, width: i32) -> i32 {
    lines_and_widest(paragraph, width).0
}

/// How many lines a text takes when so many letters fit in one, and how many letters the longest has.
fn broken(text: &str, fits: usize) -> (i32, usize) {
    let (mut lines, mut line, mut widest) = (1, 0, 0);
    for word in text.split(' ') {
        let mut word = word.chars().count();
        if line > 0 && line + 1 + word > fits {
            lines += 1;
            line = 0;
        }
        line += usize::from(line > 0);
        while line + word > fits {
            word -= fits - line;
            widest = widest.max(fits);
            lines += 1;
            line = 0;
        }
        line += word;
        widest = widest.max(line);
    }
    (lines, widest)
}

impl Window {
    /// The first event of every phone: how large the window is.
    pub fn begins() -> Vec<u8> {
        Self::event(false, false)
    }

    /// The same window with another width.
    pub fn sized(width: i32) -> Vec<u8> {
        let mut bytes = Self::begins();
        bytes[1..5].copy_from_slice(&width.to_le_bytes());
        bytes
    }

    /// The window of one of the [`PHONES`].
    pub fn of_phone(phone: &Phone) -> Vec<u8> {
        let mut bytes = Self::sized(phone.size[0]);
        bytes[5..9].copy_from_slice(&phone.size[1].to_le_bytes());
        bytes[13..17].copy_from_slice(&phone.letters.to_bits().to_le_bytes());
        bytes
    }

    /// The same window in the dark or not, and with motion or not. Without, a test sees at once what comes at the end.
    pub fn event(dark: bool, moves: bool) -> Vec<u8> {
        let mut bytes = vec![9];
        for number in [WIDTH, HEIGHT] {
            bytes.extend(number.to_le_bytes());
        }
        // One pixel for each unit, and letters as large as they are.
        for number in [1.0f32, 1.0] {
            bytes.extend(number.to_bits().to_le_bytes());
        }
        // The edges and the keyboard, and whether it's dark, has less motion or goes from right to left, and display short side (0 = min(width, height)).
        bytes.extend([0; 5 * 4]);
        bytes.extend([u8::from(dark), u8::from(!moves), 0]);
        bytes.extend(0i32.to_le_bytes());
        bytes
    }

    /// Takes over what `present` gave.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<(), Mistake> {
        self.screen.apply(bytes)
    }

    /// All that can be read, in the order of reading, and which node shows it.
    pub fn texts(&self) -> Vec<(Id, String)> {
        self.reading(|id| text(&self.screen.nodes[&id]))
    }

    /// What `press` or `write` finds something by.
    pub fn finds(&self, types: bool) -> Vec<(Id, String)> {
        let is_field = |id: Id| {
            let content = &self.screen.nodes[&id].content;
            matches!(content, Some(Content::Input(input)) if input.on)
        };
        let mut found = self.reading(|id| {
            if !self.reachable(id) || !types && !self.has_opacity(id) {
                return None;
            }
            let node = &self.screen.nodes[&id];
            let is = if types {
                is_field(id)
            } else {
                self.hears(id).is_some()
            };
            let label = Some(&node.says.label).filter(|it| !it.is_empty());
            let label = label.or(Some(&node.tip).filter(|it| !it.is_empty()));
            text(node).or(label.cloned()).filter(|_| is)
        });
        // A button says to a screen reader what it shows.
        found.dedup_by(|a, b| a.1 == b.1 && self.hears(a.0) == self.hears(b.0));
        if !types {
            let mut others = vec![];
            self.reading(|id| {
                if self.reachable(id) && self.has_opacity(id) {
                    others.extend(self.others(id).into_iter().map(|it| (id, it.0)));
                }
                None
            });
            found.append(&mut others);
        }
        found
    }

    /// The links in a text, and what else can be done with a part: how each is called, and its event.
    fn others(&self, id: Id) -> Vec<(String, Vec<u8>)> {
        let node = &self.screen.nodes[&id];
        let event = |kind: u8, number: &[u8]| {
            let mut bytes = vec![kind];
            bytes.extend(id.to_le_bytes());
            bytes.extend(number);
            bytes
        };
        let mut found: Vec<(String, Vec<u8>)> = vec![];
        if let Some(Content::Text(paragraph)) = &node.content {
            for piece in paragraph.pieces.iter().filter(|it| it.link > 0) {
                found.push((piece.text.clone(), event(12, &piece.link.to_le_bytes())));
            }
        }
        for (which, name) in (0u8..).zip(&node.offers) {
            found.push((name.clone(), event(13, &[which])));
        }
        found
    }

    /// The same in one part.
    pub fn texts_in(&self, part: Id) -> Vec<(Id, String)> {
        self.reading_in(part, |id| text(&self.screen.nodes[&id]))
    }

    fn reading(&self, says: impl FnMut(Id) -> Option<String>) -> Vec<(Id, String)> {
        self.reading_in(WINDOW, says)
    }

    fn reading_in(
        &self,
        part: Id,
        mut says: impl FnMut(Id) -> Option<String>,
    ) -> Vec<(Id, String)> {
        let (mut found, mut left) = (vec![], vec![part]);
        while let Some(id) = left.pop() {
            found.extend(says(id).filter(|it| !it.is_empty()).map(|it| (id, it)));
            left.extend(self.screen.nodes[&id].kids.iter().rev());
        }
        found
    }

    /// Whether a text that is there has this in it.
    pub fn shows(&self, what: &str) -> bool {
        self.screen
            .nodes
            .values()
            .any(|node| text(node).is_some_and(|text| text.contains(what)))
    }

    /// Whether a text that is there has this in it, and isn't clipped out of sight by an enclosing scroll.
    pub fn visible(&self, what: &str) -> bool {
        self.screen.nodes.iter().any(|(&id, node)| {
            text(node).is_some_and(|text| text.contains(what)) && self.visible_in_scrolls(id)
        })
    }

    /// True unless an enclosing `scroll` clips `id` completely outside its viewport.
    fn visible_in_scrolls(&self, id: Id) -> bool {
        let Some(mut rect) = self.place(id) else {
            return false;
        };
        if rect[2] <= 0 || rect[3] <= 0 {
            return true;
        }
        let mut up = self.screen.nodes.get(&id).and_then(|n| n.parent);
        while let Some(anc) = up {
            let Some(node) = self.screen.nodes.get(&anc) else {
                break;
            };
            if node.scroll.is_some() {
                let Some(vp) = self.place(anc) else {
                    return false;
                };
                match common(rect, vp) {
                    Some(vis) => rect = vis,
                    None => return false,
                }
            }
            up = node.parent;
        }
        true
    }

    /// Checks every scroll's `marks` against its current `scrolled` offset and returns `Event::Passed` blocks for any that crossed.
    pub fn settle_marks(&mut self) -> Vec<Vec<u8>> {
        let mut passed = Vec::new();
        for (&id, node) in &mut self.screen.nodes {
            let Some((across, _, _)) = node.scroll else {
                continue;
            };
            let pos = node.scrolled[usize::from(!across)];
            for (which, (place, past)) in node.marks.iter_mut().enumerate() {
                let now = match *place {
                    0 => pos > 0,
                    // No finger moved it. Only the top says something then.
                    ..0 => *past && pos > 0,
                    _ => pos >= *place,
                };
                if now != *past {
                    *past = now;
                    let mut ev = vec![18];
                    ev.extend(id.to_le_bytes());
                    ev.extend((which as u16).to_le_bytes());
                    ev.push(u8::from(now));
                    passed.push(ev);
                }
            }
        }
        passed
    }

    /// Brings each pager to its page at once, and returns `Event::Stands` blocks for those that weren't there.
    pub fn settle_pages(&mut self) -> Vec<Vec<u8>> {
        let mut turned = Vec::new();
        let mut stand = Vec::new();
        for (&id, node) in &self.screen.nodes {
            let Some((_, place)) = node.rest.as_ref().filter(|_| node.scroll.is_some()) else {
                continue;
            };
            let place = *place;
            stand.push((id, place));
            let before = self.stood.iter().find(|it| it.0 == id);
            if before.is_some_and(|it| it.1 != place) {
                turned.push([&[20][..], &id.to_le_bytes(), &place.to_le_bytes()].concat());
            }
        }
        self.stood = stand;
        turned
    }

    /// The event of a tap on what shows this text, or says it to a screen reader, or of what is called so besides a tap. With `by`, on the one that is closest to that text: the one
    /// that has the smallest part of the screen in common with it. Only the engine knows all of these parts, and `parent` asks it.
    pub fn press(
        &self,
        what: &str,
        by: &str,
        parent: impl Fn(Id) -> Option<Id>,
    ) -> Option<Vec<u8>> {
        let mut found = self.showing_reachable(what);
        found = found.into_iter().filter_map(|id| self.hears(id)).collect();
        found.dedup();
        let other = |id: &Id| {
            let mut others = self.others(*id).into_iter();
            Some(others.find(|it| it.0 == what)?.1)
        };
        let others =
            self.in_order(|id| self.reachable(*id) && self.has_opacity(*id) && other(id).is_some());
        let taps = found.len();
        found.extend(others);
        let node = self.closest(&found, by, parent)?;
        if !found[..taps].contains(&node) {
            return other(&node);
        }
        let mut bytes = vec![1];
        bytes.extend(node.to_le_bytes());
        // In the middle, as someone does who can't aim.
        let [_, _, width, height] = self.screen.nodes[&node].place;
        for size in [width, height] {
            bytes.extend((size as f32 / 2.0).to_le_bytes());
        }
        Some(bytes)
    }

    /// The event of a long press on what shows this text, as for [`press`](Self::press).
    pub fn press_long(
        &self,
        what: &str,
        by: &str,
        parent: impl Fn(Id) -> Option<Id>,
    ) -> Option<Vec<u8>> {
        let found = self.showing_reachable(what).into_iter();
        let mut found: Vec<Id> = found.filter_map(|id| self.holds(id)).collect();
        found.dedup();
        let node = self.closest(&found, by, parent)?;
        Some([&[2][..], &node.to_le_bytes()].concat())
    }

    /// The field that shows `by`, or the one that is closest to that text as for [`press`](Self::press). Without `by`, it's the first one.
    pub fn field(&self, by: &str, parent: impl Fn(Id) -> Option<Id>) -> Option<Id> {
        let input = |id: Id| match &self.screen.nodes[&id].content {
            Some(Content::Input(input)) => Some(input),
            _ => None,
        };
        let named = self.showing_reachable(by);
        let named = named.into_iter().find(|&id| input(id).is_some());
        let node = named.or_else(|| {
            let fields =
                self.in_order(|&id| self.reachable(id) && input(id).is_some_and(|it| it.on));
            self.closest(&fields, by, parent)
        })?;
        input(node)?.on.then_some(node)
    }

    /// Types this into a field, which shows it at once, as on a phone.
    pub fn types(&mut self, node: Id, what: &str) -> Option<Vec<u8>> {
        let content = &mut self.screen.nodes.get_mut(&node)?.content;
        let Some(Content::Input(input)) = content else {
            return None;
        };
        input.run += 1;
        input.value = what.to_owned();
        let mut bytes = vec![5];
        bytes.extend(node.to_le_bytes());
        bytes.extend(input.run.to_le_bytes());
        bytes.extend((what.len() as u32).to_le_bytes());
        bytes.extend(what.as_bytes());
        Some(bytes)
    }

    /// Types this into the [`field`](Self::field) for `by`, which has the focus from then on.
    pub fn write(
        &mut self,
        what: &str,
        by: &str,
        parent: impl Fn(Id) -> Option<Id>,
    ) -> Option<Vec<Vec<u8>>> {
        let node = self.field(by, parent)?;
        let bytes = self.types(node, what)?;
        let mut events = vec![];
        let before = std::mem::replace(&mut self.screen.focus, node);
        if before != node {
            let focus = |id: Id, on: u8| [&[7][..], &id.to_le_bytes(), &[on]].concat();
            events.extend((before != WINDOW).then(|| focus(before, 0)));
            events.push(focus(node, 1));
        }
        events.push(bytes);
        Some(events)
    }

    /// What [`press`](Self::press) or [`press_long`](Self::press_long) has to be told for this event, a `what` and a `by`, or [`write`](Self::write) for a field, which needs
    /// only the `by`. Nothing when no text tells it from the others.
    pub fn told_by(
        &self,
        event: &[u8],
        parent: impl Fn(Id) -> Option<Id>,
    ) -> Option<(String, String)> {
        let node = Id::from_le_bytes(event.get(1..5)?.try_into().ok()?);
        let types = matches!(
            self.screen.nodes.get(&node)?.content,
            Some(Content::Input(_))
        );
        // Where in the part it was makes no difference to `press`.
        let size = if event[0] == 1 { 5 } else { event.len() };
        let is_it = |what: &str, by: &str| {
            if types {
                return self.field(by, &parent) == Some(node);
            }
            let found = match event[0] {
                2 => self.press_long(what, by, &parent),
                _ => self.press(what, by, &parent),
            };
            found.is_some_and(|it| it.get(..size) == Some(&event[..size]))
        };
        let own = self.finds(types).into_iter();
        let mut own: Vec<String> = own
            .filter(|it| {
                let takes = [self.hears(it.0), self.holds(it.0)];
                it.0 == node || takes.contains(&Some(node))
            })
            .map(|it| it.1)
            .collect();
        if types {
            own.retain(|it| !it.is_empty());
            let by = [String::new()].into_iter().chain(own);
            let by = by.chain(self.texts().into_iter().map(|it| it.1));
            return by
                .into_iter()
                .find_map(|by| is_it("", &by).then(|| (String::new(), by)));
        }
        if let Some(at) = own.iter().position(|what| is_it(what, "")) {
            return Some((own.swap_remove(at), String::new()));
        }
        let texts = self.texts();
        own.into_iter().find_map(|what| {
            let by = texts.iter().find(|(_, by)| is_it(&what, by))?;
            Some((what, by.1.clone()))
        })
    }

    /// A person sees the first one first.
    fn in_order(&self, is: impl Fn(&Id) -> bool) -> Vec<Id> {
        let mut found: Vec<Id> = self.screen.nodes.keys().copied().filter(is).collect();
        found.sort_by_key(|&id| self.middle(id).map(|it| it[1]));
        found
    }

    /// The topmost active child of the window that lies over the screen, such as a dialog or sheet.
    fn top_over(&self) -> Option<Id> {
        let kids = &self.screen.nodes[&WINDOW].kids;
        kids.iter().rev().copied().find(|id| {
            let node = &self.screen.nodes[id];
            node.says.state & 32 != 0 && node.hears != 0
        })
    }

    /// Whether a user can reach this node: not behind a panel that lies over the screen.
    fn reachable(&self, id: Id) -> bool {
        let Some(over) = self.top_over() else {
            return true;
        };
        self.around(id).any(|it| it == over)
    }

    /// A partly visible label still counts. A track replaces the opacity of the look.
    fn has_opacity(&self, id: Id) -> bool {
        self.around(id).all(|id| {
            let node = &self.screen.nodes[&id];
            let Some(track) = node.follows.iter().find(|f| f.what == Changes::Opacity) else {
                return node.look.opacity > 0.0;
            };
            let mut at = match track.along {
                Along::Time(_) => {
                    self.screen.now.saturating_sub(node.fade_start).as_millis() as f32
                }
                Along::Event(event) => self.screen.events.get(&event).copied().unwrap_or_default(),
                Along::Scroll(id) => {
                    let source = &self.screen.nodes[&id];
                    source.scrolled[usize::from(!source.scroll.is_some_and(|s| s.0))] as f32
                }
                Along::Slip(id) => {
                    let source = &self.screen.nodes[&id];
                    if source.slipped { source.slip } else { 0.0 }
                }
                Along::Pages(id) => self.screen.nodes[&id]
                    .rest
                    .as_ref()
                    .map_or(0.0, |(_, page)| f32::from(*page)),
                Along::FingerAcross(id) | Along::FingerDown(id) => self.screen.nodes[&id]
                    .rest
                    .as_ref()
                    .and_then(|(places, now)| places.get(usize::from(*now)))
                    .copied()
                    .unwrap_or_default(),
                Along::Back => 0.0,
            };
            let points = &track.points;
            let (Some(first), Some(last)) = (points.first(), points.last()) else {
                return at > 0.0;
            };
            if track.again && last[0] > first[0] {
                at = first[0] + (at - first[0]).rem_euclid(last[0] - first[0]);
            }
            if at <= first[0] {
                return first[1] > 0.0;
            }
            if at >= last[0] {
                return last[1] > 0.0;
            }
            let next = points.partition_point(|p| p[0] <= at);
            let [x, a] = points[next - 1];
            let [y, b] = points[next];
            a + (b - a) * ((at - x) / (y - x)) > 0.0
        })
    }

    /// What shows exactly this text, or says it to a screen reader, and can be reached now.
    fn showing_reachable(&self, what: &str) -> Vec<Id> {
        self.in_order(|id| {
            if !self.reachable(*id) || !self.has_opacity(*id) {
                return false;
            }
            let node = &self.screen.nodes[id];
            let named = node.says.label.is_empty() && node.tip == what;
            text(node).is_some_and(|text| text == what) || node.says.label == what || named
        })
    }

    /// What shows exactly this text, or says it to a screen reader.
    fn showing(&self, what: &str) -> Vec<Id> {
        self.in_order(|id| {
            let node = &self.screen.nodes[id];
            let named = node.says.label.is_empty() && node.tip == what;
            text(node).is_some_and(|text| text == what) || node.says.label == what || named
        })
    }

    /// The one that is closest to this text, or the first one without a text.
    fn closest(&self, found: &[Id], by: &str, parent: impl Fn(Id) -> Option<Id>) -> Option<Id> {
        if by.is_empty() {
            return found.first().copied();
        }
        let near = self.showing(by);
        if near.is_empty() {
            return None;
        }
        let holders = |id| std::iter::successors(Some(id), |&id| parent(id));
        let distance = |id: Id| {
            let to = near.iter().map(|&other| {
                let common = holders(id).filter(|&it| holders(other).any(|other| other == it));
                let (Some([x, y]), Some([a, b])) = (self.middle(id), self.middle(other)) else {
                    return (0, i32::MAX);
                };
                let far = (x - a).abs() + (y - b).abs();
                (usize::MAX - common.count(), far)
            });
            to.min()
        };
        found.iter().copied().min_by_key(|&id| distance(id))
    }

    /// A node and those around it.
    fn around(&self, id: Id) -> impl Iterator<Item = Id> {
        std::iter::successors(Some(id), |id| self.screen.nodes[id].parent)
    }

    /// What takes a tap on this node.
    fn hears(&self, id: Id) -> Option<Id> {
        let mut around = self.around(id);
        around.find(|id| self.screen.nodes[id].hears & hears::TAP != 0)
    }

    /// What takes a long press on this node. A finger only reaches the innermost part that takes any.
    fn holds(&self, id: Id) -> Option<Id> {
        let takes = |id: &Id| {
            let node = &self.screen.nodes[id];
            node.hears & (hears::TAP | hears::LONG) != 0 || !node.offers.is_empty()
        };
        let first = self.around(id).find(takes);
        first.filter(|id| self.screen.nodes[id].hears & hears::LONG != 0)
    }

    /// The middle of a node in the window.
    fn middle(&self, id: Id) -> Option<[i32; 2]> {
        let [x, y, width, height] = self.place(id)?;
        Some([x + width / 2, y + height / 2])
    }

    /// Where a node is in the window: x, y, width and height.
    fn place(&self, id: Id) -> Option<[i32; 4]> {
        let mut place = self.screen.nodes.get(&id)?.place;
        for id in self.around(id).skip(1).filter(|&id| id != WINDOW) {
            let node = &self.screen.nodes[&id];
            for axis in 0..2 {
                place[axis] += node.place[axis] - node.scrolled[axis];
            }
        }
        Some(place)
    }

    /// All that can be seen or tapped, in the order of reading.
    pub fn parts(&self) -> Vec<Part> {
        let nodes = &self.screen.nodes;
        let kids = &nodes[&WINDOW].kids;
        // The screen itself is as wide as the window.
        let width = kids.iter().map(|id| nodes[id].place[2]).max();
        let width = width.unwrap_or(WIDTH);
        let mut parts = vec![];
        for &id in kids {
            self.add_parts(id, 0, [0, 0, width, self.height], &mut parts);
        }
        parts
    }

    /// What can be read or used and ends outside of a window of this size, where nothing scrolls to it. Each with how far it's outside, and
    /// whether that is below. What the script moves is left out, such as a drawer that waits beside the screen.
    pub fn cut(&self, size: [i32; 2]) -> Vec<(Id, i32, bool)> {
        let mut found = vec![];
        // When a panel lies over the screen, check only what is in that panel, not the full-screen shade itself.
        let root = self.top_over().unwrap_or(WINDOW);
        // The parts that are left, in which directions something around them scrolls, and the visible region of any clipping ancestor.
        let mut left: Vec<_> = self.screen.nodes[&root]
            .kids
            .iter()
            .rev()
            .map(|&kid| (kid, [false; 2], None::<[i32; 4]>))
            .collect();
        while let Some((id, mut scrolls, mut clip)) = left.pop() {
            let node = &self.screen.nodes[&id];
            if node.look.shift != [0.0; 2] {
                continue;
            }
            let visible = match (self.place(id), clip) {
                (Some(place), Some(bounds)) => {
                    let Some(vis) = common(place, bounds) else {
                        continue;
                    };
                    Some(vis)
                }
                (place, None) => place,
                (None, Some(_)) => None,
            };
            let counts = text(node).is_some_and(|it| !it.is_empty())
                || matches!(node.content, Some(Content::Input(_)))
                || node.hears & hears::TAP != 0
                || node.scroll.is_some();
            if counts && let Some([x, y, width, height]) = visible {
                let over = [
                    (x + width - size[0]).max(-x),
                    (y + height - size[1]).max(-y),
                ];
                let cut = (0..2).find(|&axis| !scrolls[axis] && over[axis] > 0);
                if let Some(axis) = cut.filter(|_| width > 0 && height > 0) {
                    found.push((id, over[axis], axis == 1));
                    // What is in it is cut off with it.
                    continue;
                }
            }
            if node.look.cut_off
                && let Some(vis) = visible
            {
                clip = Some(vis);
            }
            if let Some((across, _, _)) = node.scroll {
                scrolls[usize::from(!across)] = true;
            }
            left.extend(node.kids.iter().rev().map(|&kid| (kid, scrolls, clip)));
        }
        found
    }

    /// `sight` is the part of the window that what is around it leaves to see.
    fn add_parts(&self, id: Id, depth: usize, sight: [i32; 4], parts: &mut Vec<Part>) {
        let node = &self.screen.nodes[&id];
        let place = self.place(id).expect("it's there");
        let part = part(node).map(|(kind, states)| Part {
            depth,
            kind,
            node: id,
            text: text(node)
                .filter(|it| !it.is_empty())
                .map(|text| (id, text)),
            says: node.says.label.clone(),
            states,
            place,
            away: common(place, sight).is_none(),
        });
        let sight = if let Some((across, clip_cross, _)) = node.scroll {
            let clip = if clip_cross {
                place
            } else if across {
                [place[0], sight[1], place[2], sight[3]]
            } else {
                [sight[0], place[1], sight[2], place[3]]
            };
            common(clip, sight).unwrap_or([0; 4])
        } else {
            sight
        };
        let Some(mut part) = part else {
            for &kid in &node.kids {
                self.add_parts(kid, depth, sight, parts);
            }
            return;
        };
        let mut inside = vec![];
        for &kid in &node.kids {
            self.add_parts(kid, depth + 1, sight, &mut inside);
        }
        if id == self.screen.focus {
            part.states.push("focus".into());
        }
        if node.scroll.is_none() && node.content.is_none() {
            let taps = |id: Id| self.screen.nodes[&id].hears & hears::TAP != 0;
            part.take_in(&mut inside, taps);
        }
        parts.push(part);
        parts.append(&mut inside);
    }
}

impl Part {
    /// A person sees a button with its text as one thing, and a switch with its label too.
    fn take_in(&mut self, inside: &mut Vec<Part>, taps: impl Fn(Id) -> bool) {
        let is_text = |it: &Part| it.kind.is_empty() && it.states.is_empty();
        let texts = inside.iter().filter(|it| is_text(it)).count();
        let others = inside.len() - texts;
        // One with a tap of its own does something else.
        let fits = |it: &Part| {
            is_text(it)
                || self.kind == "tap"
                    && !taps(it.node)
                    && !["scroll", "box", "over the screen"].contains(&&*it.kind)
        };
        if texts > 1 || others > 1 || !inside.iter().all(fits) {
            return;
        }
        for part in inside.drain(..) {
            if !part.kind.is_empty() {
                self.kind = part.kind;
            }
            self.text = self.text.take().or(part.text);
            if self.says.is_empty() {
                self.says = part.says;
            }
            self.states.extend(part.states);
        }
    }
}

/// What two parts of the window have in common.
fn common(a: [i32; 4], b: [i32; 4]) -> Option<[i32; 4]> {
    let from = [0, 1].map(|axis| a[axis].max(b[axis]));
    let to = [0, 1].map(|axis| (a[axis] + a[2 + axis]).min(b[axis] + b[2 + axis]));
    let size = [to[0] - from[0], to[1] - from[1]];
    (size[0] > 0 && size[1] > 0).then_some([from[0], from[1], size[0], size[1]])
}

/// What a node is to a person, and its states. Nothing for one that only arranges others.
fn part(node: &Shown) -> Option<(String, Vec<String>)> {
    let says = &node.says;
    let is = |bit: u8| says.state & bit != 0;
    let mut states = vec![];
    let mut kind = match says.role {
        Role::None => String::new(),
        role => format!("{role:?}").to_lowercase(),
    };
    match &node.content {
        Some(Content::Text(paragraph)) => {
            let links = paragraph.pieces.iter().filter(|it| it.link > 0);
            let links: Vec<&str> = links.map(|it| &*it.text).collect();
            if !links.is_empty() && links.len() == paragraph.pieces.len() {
                kind = "link".into();
            } else {
                states.extend(links.iter().map(|it| format!("link {it:?}")));
            }
        }
        Some(Content::Input(input)) => {
            kind = "field".into();
            match input.kind {
                InputKind::Text => {}
                kind => states.push(format!("{kind:?}").to_lowercase()),
            }
            if input.is_hidden() {
                states.push("password".into());
            }
            if input.value.is_empty() {
                states.push("empty".into());
            } else if input.is_hidden() {
                states.push("filled".into());
            }
            if !input.on {
                states.push("disabled".into());
            }
        }
        Some(Content::Image { source, .. }) => {
            kind = "image".into();
            states.push(seen(source).into());
        }
        Some(Content::Canvas(_)) if kind.is_empty() => kind = "canvas".into(),
        Some(Content::Canvas(_) | Content::Counting { .. }) => {}
        Some(Content::Phone { name, .. }) => kind = name.clone(),
        None => {
            if let Some((across, _, inside)) = node.scroll {
                kind = "scroll".into();
                states.extend(across.then(|| "across".into()));
                let axis = usize::from(!across);
                let (shows, all) = (node.place[2 + axis], inside[axis]);
                states.extend((all > shows).then(|| format!("shows {shows} of {all}")));
            } else if is(32) {
                kind = "over the screen".into();
            } else if kind.is_empty() && node.hears & hears::TAP != 0 {
                kind = "tap".into();
            } else if kind.is_empty() && !says.label.is_empty() {
                kind = "box".into();
            }
            if kind.is_empty()
                && node.hears & !hears::SCROLLING == 0
                && node.offers.is_empty()
                && node.tip.is_empty()
            {
                return None;
            }
        }
    }
    if is(1) {
        states.push(if is(2) { "on" } else { "off" }.into());
    }
    for (bit, name) in [(4, "selected"), (8, "disabled")] {
        states.extend(is(bit).then(|| name.into()));
    }
    states.extend(Some(says.value.clone()).filter(|it| !it.is_empty()));
    for (bit, name) in [
        (hears::LONG, "long press"),
        (hears::DRAG_ACROSS, "drag across"),
        (hears::DRAG_DOWN, "drag down"),
    ] {
        states.extend((node.hears & bit != 0).then(|| name.into()));
    }
    states.extend(node.offers.iter().map(|it| format!("offers {it:?}")));
    if !node.tip.is_empty() {
        states.push(format!("tooltip {:?}", node.tip));
    }
    if kind.is_empty() && node.content.is_none() {
        kind = "box".into();
    }
    Some((kind, states))
}

/// What someone can read there. A password can't be read, but its hint can.
fn text(node: &Shown) -> Option<String> {
    let bare = |text: &str| text.strip_prefix(VEIL).unwrap_or(text).to_string();
    match node.content.as_ref()? {
        Content::Text(paragraph)
        | Content::Counting {
            words: paragraph, ..
        } => Some(paragraph.pieces.iter().map(|it| bare(&it.text)).collect()),
        Content::Input(input) if bare(&input.value).is_empty() => Some(input.hint.clone()),
        Content::Input(input) if input.is_hidden() => None,
        Content::Input(input) => Some(bare(&input.value)),
        _ => None,
    }
}
