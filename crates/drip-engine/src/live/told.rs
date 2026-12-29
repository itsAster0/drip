//! What a run told, one line for each `Tell`, with the numbers of its inputs in [`drip_code::told`]. It keeps its room, so that drawing again
//! needs no memory.

use drip_code::told::SITE;
use drip_code::views::{Held, Told};

#[derive(Clone, Copy)]
struct Line {
    /// The name of the effect or the start.
    to: u32,
    first: u32,
    count: u32,
}

/// As [`Told`], with a text as its place in `texts`, and numbers as theirs in `nums`.
#[derive(Clone, Copy)]
enum Own {
    Nil,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(u32, u32),
    Nums(u32, u32),
    Start(u32),
    Held(Held),
}

#[derive(Default)]
pub struct Tale {
    lines: Vec<Line>,
    values: Vec<(u16, Own)>,
    texts: String,
    nums: Vec<u64>,
}

impl Tale {
    pub fn clear(&mut self) {
        self.lines.clear();
        self.values.clear();
        self.texts.clear();
        self.nums.clear();
    }

    pub fn add(&mut self, to: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
        let first = self.values.len() as u32;
        for (at, input) in inputs {
            let own = match input {
                Told::Nil => Own::Nil,
                Told::Int(value) => Own::Int(value),
                Told::Num(value) => Own::Num(value),
                Told::Bool(value) => Own::Bool(value),
                Told::Held(value) => Own::Held(value),
                Told::Start(name) => Own::Start(name),
                Told::Text(text) => {
                    let from = self.texts.len() as u32;
                    self.texts.push_str(text);
                    Own::Text(from, self.texts.len() as u32)
                }
                Told::Nums(nums) => {
                    let from = self.nums.len() as u32;
                    self.nums.extend(nums);
                    Own::Nums(from, self.nums.len() as u32)
                }
            };
            self.values.push((at, own));
        }
        self.lines.push(Line {
            to,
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

    pub fn to(&self, line: usize) -> u32 {
        self.lines[line].to
    }

    fn values(&self, line: usize) -> &[(u16, Own)] {
        let Line { first, count, .. } = self.lines[line];
        &self.values[first as usize..][..count as usize]
    }

    fn told(&self, own: Own) -> Told<'_> {
        match own {
            Own::Nil => Told::Nil,
            Own::Int(value) => Told::Int(value),
            Own::Num(value) => Told::Num(value),
            Own::Bool(value) => Told::Bool(value),
            Own::Held(value) => Told::Held(value),
            Own::Start(name) => Told::Start(name),
            Own::Text(from, to) => Told::Text(&self.texts[from as usize..to as usize]),
            Own::Nums(from, to) => Told::Nums(&self.nums[from as usize..to as usize]),
        }
    }

    /// The inputs with their numbers, in order, from this number on.
    pub fn inputs(&self, line: usize, from: u16) -> impl Iterator<Item = (u16, Told<'_>)> {
        let values = self.values(line);
        let first = values.partition_point(|it| it.0 < from);
        values[first..]
            .iter()
            .map(|&(at, own)| (at, self.told(own)))
    }

    /// The input with this number. One that wasn't told is `Nil`.
    pub fn input(&self, line: usize, at: u16) -> Told<'_> {
        let own = self.values(line).iter().find(|it| it.0 == at);
        own.map_or(Told::Nil, |it| self.told(it.1))
    }

    /// The name of the start that this input is.
    pub fn start(&self, line: usize, at: u16) -> Option<u32> {
        match self.input(line, at) {
            Told::Start(name) => Some(name),
            _ => None,
        }
    }

    pub fn int(&self, line: usize, at: u16) -> i64 {
        match self.input(line, at) {
            Told::Int(value) => value,
            _ => 0,
        }
    }

    pub fn num(&self, line: usize, at: u16) -> f64 {
        match self.input(line, at) {
            Told::Num(value) => value,
            _ => 0.0,
        }
    }

    /// The site of a part. It comes as a value to keep when the part has a start of its own.
    pub fn site(&self, line: usize) -> i64 {
        match self.input(line, SITE) {
            Told::Held(held) => held.value.cast_signed(),
            _ => self.int(line, SITE),
        }
    }

    pub fn text(&self, line: usize, at: u16) -> &str {
        match self.input(line, at) {
            Told::Text(text) => text,
            _ => "",
        }
    }

    pub fn nums(&self, line: usize, at: u16) -> impl Iterator<Item = f64> {
        let nums = match self.input(line, at) {
            Told::Nums(nums) => nums,
            _ => &[],
        };
        nums.iter().map(|&bits| f64::from_bits(bits))
    }

    pub fn is_true(&self, line: usize, at: u16) -> bool {
        self.input(line, at) == Told::Bool(true)
    }

    pub fn held(&self, line: usize, at: u16) -> Option<Held> {
        match self.input(line, at) {
            Told::Held(held) => Some(held),
            _ => None,
        }
    }

    /// The values to keep among the inputs, without the site.
    pub fn passed(&self, line: usize) -> impl Iterator<Item = Held> {
        self.inputs(line, SITE + 1).filter_map(|it| match it.1 {
            Told::Held(held) => Some(held),
            _ => None,
        })
    }

    /// Everything in it that cleanup has to leave.
    pub fn each_held(&self, each: &mut dyn FnMut(Held)) {
        for (_, value) in &self.values {
            if let Own::Held(held) = value {
                each(*held);
            }
        }
    }
}
