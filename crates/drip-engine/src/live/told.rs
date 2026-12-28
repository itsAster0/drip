//! What a run told, one line for each `Ask` of an effect that tells. It keeps its room, so that drawing again needs no memory.

use drip_code::views::{Held, Told};

#[derive(Clone, Copy)]
struct Line {
    effect: u32,
    first: u32,
    count: u32,
}

/// As [`Told`], with a text as its place in `texts`.
#[derive(Clone, Copy)]
enum Own {
    Nil,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(u32, u32),
    Held(Held),
}

#[derive(Default)]
pub struct Tale {
    lines: Vec<Line>,
    values: Vec<Own>,
    texts: String,
}

impl Tale {
    pub fn clear(&mut self) {
        self.lines.clear();
        self.values.clear();
        self.texts.clear();
    }

    pub fn add(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = Told<'_>>) {
        let first = self.values.len() as u32;
        for input in inputs {
            self.values.push(match input {
                Told::Nil => Own::Nil,
                Told::Int(value) => Own::Int(value),
                Told::Num(value) => Own::Num(value),
                Told::Bool(value) => Own::Bool(value),
                Told::Held(value) => Own::Held(value),
                Told::Text(text) => {
                    let from = self.texts.len() as u32;
                    self.texts.push_str(text);
                    Own::Text(from, self.texts.len() as u32)
                }
            });
        }
        self.lines.push(Line {
            effect,
            first,
            count: self.values.len() as u32 - first,
        });
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Only the first so many lines stay.
    pub fn cut(&mut self, len: usize) {
        self.lines.truncate(len);
        let values = self.lines.last().map_or(0, |it| it.first + it.count);
        self.values.truncate(values as usize);
    }

    pub fn effect(&self, line: usize) -> u32 {
        self.lines[line].effect
    }

    pub fn inputs(&self, line: usize) -> impl Iterator<Item = Told<'_>> {
        let Line { first, count, .. } = self.lines[line];
        let values = &self.values[first as usize..][..count as usize];
        values.iter().map(|value| match *value {
            Own::Nil => Told::Nil,
            Own::Int(value) => Told::Int(value),
            Own::Num(value) => Told::Num(value),
            Own::Bool(value) => Told::Bool(value),
            Own::Held(value) => Told::Held(value),
            Own::Text(from, to) => Told::Text(&self.texts[from as usize..to as usize]),
        })
    }

    pub fn input(&self, line: usize, at: usize) -> Told<'_> {
        self.inputs(line).nth(at).unwrap_or(Told::Nil)
    }

    pub fn int(&self, line: usize, at: usize) -> i64 {
        match self.input(line, at) {
            Told::Int(value) => value,
            _ => 0,
        }
    }

    pub fn num(&self, line: usize, at: usize) -> f64 {
        match self.input(line, at) {
            Told::Num(value) => value,
            _ => 0.0,
        }
    }

    /// The site of a part. It comes as a value to keep when the part has a start of its own.
    pub fn site(&self, line: usize) -> i64 {
        match self.input(line, 0) {
            Told::Held(held) => held.value.cast_signed(),
            _ => self.int(line, 0),
        }
    }

    pub fn text(&self, line: usize, at: usize) -> &str {
        match self.input(line, at) {
            Told::Text(text) => text,
            _ => "",
        }
    }

    pub fn is_true(&self, line: usize, at: usize) -> bool {
        self.input(line, at) == Told::Bool(true)
    }

    pub fn held(&self, line: usize, at: usize) -> Option<Held> {
        match self.input(line, at) {
            Told::Held(held) => Some(held),
            _ => None,
        }
    }

    /// The values to keep among the inputs, without the site.
    pub fn passed(&self, line: usize) -> impl Iterator<Item = Held> {
        self.inputs(line).skip(1).filter_map(|input| match input {
            Told::Held(held) => Some(held),
            _ => None,
        })
    }

    /// Everything in it that cleanup has to leave.
    pub fn each_held(&self, each: &mut dyn FnMut(Held)) {
        for value in &self.values {
            if let Own::Held(held) = value {
                each(*held);
            }
        }
    }
}
