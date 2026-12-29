//! When each value is needed.
//!
//! An instruction reads at twice its number and writes right after that, so what it reads for the last time can leave its register
//! to what it writes.

use super::select::{Low, Selected};
use crate::ssa::V;
use drip_code::{Op, Type as Raw};
use std::collections::HashSet;

/// From where to where a value is needed, both included.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub from: u32,
    pub to: u32,
    /// Which value it is. After a copy both have the same one, until one of them is set again.
    pub what: u32,
}

impl Span {
    pub fn meets(self, other: Span) -> bool {
        self.from <= other.to && other.from <= self.to
    }
}

/// All the times in which a value is needed, in order and with a hole between each two.
#[derive(Clone, Default, Debug)]
pub struct Spans(Vec<Span>);

impl Spans {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn from(&self) -> u32 {
        self.0.first().map_or(u32::MAX, |span| span.from)
    }

    pub fn to(&self) -> u32 {
        self.0.last().map_or(0, |span| span.to)
    }

    /// Whether both are needed at the same time.
    pub fn meet(&self, other: &Spans) -> bool {
        self.any(other, |_, _| true)
    }

    /// Whether both are needed at the same time and are different then.
    pub fn differ(&self, other: &Spans) -> bool {
        self.any(other, |a, b| a.what != b.what)
    }

    fn any(&self, other: &Spans, test: impl Fn(Span, Span) -> bool) -> bool {
        if self.to() < other.from() || other.to() < self.from() {
            return false;
        }
        let (mut a, mut b) = (0, 0);
        while let (Some(x), Some(y)) = (self.0.get(a), other.0.get(b)) {
            if x.meets(*y) && test(*x, *y) {
                return true;
            }
            if x.to < y.to { a += 1 } else { b += 1 }
        }
        false
    }

    /// Whether it's there before the instruction and still needed after it.
    pub fn crosses(&self, at: usize) -> bool {
        let at = 2 * at as u32;
        let next = self.0.partition_point(|span| span.to <= at);
        self.0.get(next).is_some_and(|span| span.from <= at)
    }

    pub fn add(&mut self, span: Span) {
        self.0.push(span);
        self.sort();
    }

    pub fn take(&mut self, other: Spans) {
        self.0.extend(other.0);
        self.sort();
    }

    fn sort(&mut self) {
        self.0.sort_unstable_by_key(|span| span.from);
        let mut last = 0;
        for at in 1..self.0.len() {
            let span = self.0[at];
            let before = self.0[last];
            if span.what == before.what && span.from <= before.to + 1 {
                self.0[last].to = self.0[last].to.max(span.to);
            } else {
                last += 1;
                self.0[last] = span;
            }
        }
        self.0.truncate(last + 1);
    }
}

pub struct Live {
    pub spans: Vec<Spans>,
    /// Which instruction is the last to read a list or map. It isn't read again before it is set.
    pub last: HashSet<(usize, V)>,
}

/// Whether this is a list, a map or an `Opt` of one, which can be lent and taken.
pub fn can_lend(raw: &[Raw], ty: u16) -> bool {
    let ty = match raw[usize::from(ty)] {
        Raw::Opt(of) => raw[usize::from(of)],
        ty => ty,
    };
    matches!(ty, Raw::List(_) | Raw::Map(..))
}

/// What a function has at its start: its inputs, and whether the first one is its scope.
#[derive(Clone, Copy)]
pub struct Inputs {
    pub count: usize,
    pub inside: bool,
}

const NONE: u32 = u32::MAX;

/// `types` has the type of each value. What isn't set on every way to a place isn't read there.
pub fn live(inputs: Inputs, types: &[u16], raw: &[Raw], code: &Selected) -> Live {
    let count = types.len();
    let blocks = code.starts.len();
    // Only what a block reads before it sets it comes from another one. Those get a number.
    let mut number = vec![NONE; count];
    let mut numbered = vec![];
    let mut set_in = vec![usize::MAX; count];
    let mut needs: Vec<Vec<u32>> = vec![];
    for at in 0..blocks {
        let mut from_outside = vec![];
        for low in &code.lows[code.block(at)] {
            for v in low.reads().filter(|v| set_in[v.at()] != at) {
                if number[v.at()] == NONE {
                    number[v.at()] = numbered.len() as u32;
                    numbered.push(v);
                }
                from_outside.push(number[v.at()]);
            }
            low.writes().for_each(|v| set_in[v.at()] = at);
        }
        needs.push(from_outside);
    }
    let words = numbered.len().div_ceil(64);
    let bit = |number: u32| (number as usize / 64, 1u64 << (number % 64));
    let mut sets = vec![0u64; words * blocks];
    let mut before = vec![0u64; words * blocks];
    let mut after = vec![0u64; words * blocks];
    for at in 0..blocks {
        for v in code.lows[code.block(at)].iter().flat_map(Low::writes) {
            if number[v.at()] != NONE {
                let (word, bit) = bit(number[v.at()]);
                sets[at * words + word] |= bit;
            }
        }
        for &number in &needs[at] {
            let (word, bit) = bit(number);
            before[at * words + word] |= bit;
        }
    }
    let next = code.next();
    let mut again = true;
    while again {
        again = false;
        for at in (0..blocks).rev() {
            for word in 0..words {
                let own = at * words + word;
                let out = next[at]
                    .iter()
                    .fold(0, |all, to| all | before[to * words + word]);
                after[own] = out;
                let new = before[own] | out & !sets[own];
                again |= new != before[own];
                before[own] = new;
            }
        }
    }

    let mut spans = vec![Spans::default(); count];
    let mut last = HashSet::new();
    // A value that is set in several places is another one after each of them.
    let mut often = vec![0u32; count];
    let writes = code.lows.iter().flat_map(Low::writes);
    writes.for_each(|v| often[v.at()] += 1);
    let mut other = count as u32;
    let mut copied: Vec<(V, u32, V)> = vec![];
    // Until where each value is needed, while going up through a block.
    let mut open = vec![NONE; count];
    let mut opened: Vec<V> = vec![];
    for at in 0..blocks {
        let lows = code.block(at);
        if lows.is_empty() {
            continue;
        }
        let (start, end) = (2 * lows.start as u32, 2 * lows.end as u32 - 1);
        for word in 0..words {
            let mut left = after[at * words + word];
            while left != 0 {
                let v = numbered[word * 64 + left.trailing_zeros() as usize];
                open[v.at()] = end;
                opened.push(v);
                left &= left - 1;
            }
        }
        for place in lows.rev() {
            let low = &code.lows[place];
            let now = 2 * place as u32;
            for v in low.writes() {
                let to = std::mem::replace(&mut open[v.at()], NONE);
                let to = if to == NONE { now + 1 } else { to };
                let mut what = v.0;
                if often[v.at()] > 1 {
                    (what, other) = (other, other + 1);
                }
                let from = now + 1;
                spans[v.at()].0.push(Span { from, to, what });
            }
            if low.is_copies() {
                let copies = low.outs.iter().zip(&low.row);
                copied.extend(copies.map(|(&to, &from)| (to, now, from)));
            }
            // What is put at the end of a list has to be another one, so that one is still needed after the change.
            let until = now + u32::from(low.op == Op::Append);
            let mut reads: Vec<V> = low.reads().collect();
            reads.sort_unstable();
            reads.dedup();
            for v in reads {
                if open[v.at()] == NONE {
                    open[v.at()] = until;
                    opened.push(v);
                    if can_lend(raw, types[v.at()]) {
                        last.insert((place, v));
                    }
                }
            }
        }
        for v in opened.drain(..) {
            let to = std::mem::replace(&mut open[v.at()], NONE);
            if to != NONE {
                let (from, what) = (start, v.0);
                spans[v.at()].0.push(Span { from, to, what });
            }
        }
    }
    for (to, now, from) in copied {
        let of = spans[from.at()].0.iter();
        let of = of.copied().find(|it| it.from <= now && now <= it.to);
        let copy = spans[to.at()].0.iter_mut();
        if let (Some(of), Some(copy)) = (of, copy.into_iter().find(|it| it.from == now + 1)) {
            copy.what = of.what;
        }
    }
    for (at, input) in spans[..inputs.count].iter_mut().enumerate() {
        // An input is there from the start, also when nobody reads it.
        let (from, to, what) = (0, 0, at as u32);
        input.0.push(Span { from, to, what });
    }
    // The interpreter looks at the scope whenever the task waits.
    if inputs.inside {
        let (from, to, what) = (0, 2 * code.lows.len() as u32 + 1, 0);
        spans[0].0.push(Span { from, to, what });
    }
    spans.iter_mut().for_each(Spans::sort);
    Live { spans, last }
}
