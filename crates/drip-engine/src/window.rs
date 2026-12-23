//! The window of a test: it shows what a phone would, with letters of a fixed size, and taps what a person would find there.

use crate::layout::{
    Content, Id, InputKind, Measure, Mistake, Paragraph, Screen, Shown, WINDOW, hears,
    read_questions, write_answers,
};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 800;
/// How wide a letter and how tall a line is, for one of the size of the text.
const LETTER: f32 = 0.5;
const LINE: f32 = 1.25;

#[derive(Default)]
pub struct Window {
    pub screen: Screen,
}

/// Letters of a fixed size. Lines break between words, and inside one that is too long.
pub struct Letters;

impl Measure for Letters {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        let Ok(questions) = read_questions(questions) else {
            return Vec::new();
        };
        let size = |(width, paragraph): &(i32, Paragraph)| {
            let size = paragraph
                .pieces
                .iter()
                .map(|it| it.style.size)
                .fold(paragraph.style.size, f32::max);
            let (letter, line) = ((size * LETTER).ceil() as i32, (size * LINE).ceil() as i32);
            let fits = if *width < 0 {
                usize::MAX
            } else {
                (*width / letter.max(1)).max(1) as usize
            };
            let text: String = paragraph.pieces.iter().map(|it| &*it.text).collect();
            let (mut lines, mut widest) = (0, 0);
            for text in text.split('\n') {
                let (more, wide) = broken(text, fits);
                lines += more;
                widest = widest.max(wide);
            }
            if paragraph.lines > 0 {
                lines = lines.min(i32::from(paragraph.lines));
            }
            [widest as i32 * letter, lines * line, line * 3 / 4]
        };
        write_answers(&questions.iter().map(size).collect::<Vec<_>>())
    }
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
        Self::event(false)
    }

    /// The same window in the dark or not.
    pub fn event(dark: bool) -> Vec<u8> {
        let mut bytes = vec![9];
        for number in [WIDTH, HEIGHT] {
            bytes.extend(number.to_le_bytes());
        }
        // One pixel for each unit, and letters as large as they are.
        for number in [1.0f32, 1.0] {
            bytes.extend(number.to_bits().to_le_bytes());
        }
        // The edges and the keyboard, and whether it's dark, has less motion or goes from right to left.
        bytes.extend([0; 5 * 4]);
        bytes.extend([u8::from(dark), 0, 0]);
        bytes
    }

    /// Takes over what `present` gave.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<(), Mistake> {
        self.screen.apply(bytes)
    }

    /// Whether a text that is there has this in it.
    pub fn shows(&self, what: &str) -> bool {
        let mut nodes = self.screen.nodes.values();
        nodes.any(|node| text(node).is_some_and(|text| text.contains(what)))
    }

    /// The event of a tap on what shows this text, or says it to a screen reader. With `by`, on the one that is closest to that text: the one
    /// that has the smallest part of the screen in common with it. Only the engine knows all of these parts, and `parent` asks it.
    pub fn press(
        &self,
        what: &str,
        by: &str,
        parent: impl Fn(Id) -> Option<Id>,
    ) -> Option<Vec<u8>> {
        let is = |id: Id, what: &str| {
            let node = &self.screen.nodes[&id];
            text(node).is_some_and(|text| text == what) || node.says.label == what
        };
        let all = || self.screen.nodes.keys().copied();
        let near: Vec<Id> = all().filter(|&id| !by.is_empty() && is(id, by)).collect();
        if near.is_empty() && !by.is_empty() {
            return None;
        }
        let mut found: Vec<Id> = all().filter(|&id| is(id, what)).collect();
        // A person sees the first one first.
        found.sort_by_key(|&id| self.middle(id).map(|it| it[1]));
        let mut found: Vec<Id> = found.into_iter().filter_map(|id| self.hears(id)).collect();
        found.dedup();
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
        let node = found.into_iter().min_by_key(|&id| distance(id))?;
        let mut bytes = vec![1];
        bytes.extend(node.to_le_bytes());
        Some(bytes)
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

    /// The middle of a node in the window.
    fn middle(&self, id: Id) -> Option<[i32; 2]> {
        let node = self.screen.nodes.get(&id)?;
        let mut middle = [0, 1].map(|axis| node.place[axis] + node.place[2 + axis] / 2);
        for id in self.around(id).skip(1).filter(|&id| id != WINDOW) {
            let node = &self.screen.nodes[&id];
            for (axis, at) in middle.iter_mut().enumerate() {
                *at += node.place[axis] - node.scrolled[axis];
            }
        }
        Some(middle)
    }
}

/// What someone can read there. A password can't be read.
fn text(node: &Shown) -> Option<String> {
    match node.content.as_ref()? {
        Content::Text(paragraph) => Some(paragraph.pieces.iter().map(|it| &*it.text).collect()),
        Content::Input(input) if input.kind == InputKind::Password => None,
        Content::Input(input) if input.value.is_empty() => Some(input.hint.clone()),
        Content::Input(input) => Some(input.value.clone()),
        _ => None,
    }
}
