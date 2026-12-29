//! Goes straight to where a test leads, for whoever comes with a value that says so.
//!
//! `let a = half(n) else { return }` is a small function that gives whether it worked and then a test of just that. Once it's built in, one way
//! comes to the test with `true` and the other one with `false`, so neither has to be asked.

use super::*;
use crate::ir::Place;

/// A block that only asks about something it takes.
struct Asks {
    block: B,
    /// The place of that among what it takes.
    at: usize,
    what: Test,
    /// Where it goes when the answer is yes or there is something, and otherwise.
    ways: [Edge; 2],
    place: Place,
}

enum Test {
    Is,
    /// Compares it with this. When the bool is true, it comes second.
    Than(Op, Const, bool),
    Nil,
}

enum Answer {
    Yes,
    No,
    /// There is this value.
    There(V),
}

/// Says whether it found something.
pub fn known(func: &mut Func) -> bool {
    let flow = Flow::new(func);
    // The blocks that read what another one takes.
    let mut readers: Vec<Vec<B>> = vec![vec![]; func.blocks.len()];
    for &block in &flow.order {
        func.each_read(block, |v| {
            if let Def::Param(of) = func.def(v)
                && of != block
                && readers[of.at()].last() != Some(&block)
            {
                readers[of.at()].push(block);
            }
        });
    }
    // What `flow` says about these isn't true any more.
    let mut touched = vec![false; func.blocks.len()];
    let mut any = false;
    for &block in &flow.order {
        if touched[block.at()] || flow.is_again(block) {
            continue;
        }
        let Some(asks) = Asks::of(func, block) else {
            continue;
        };
        let readers = &readers[block.at()];
        if readers.iter().any(|it| touched[it.at()]) {
            continue;
        }
        let mut from: Vec<(B, usize, Answer)> = vec![];
        for &before in &flow.before[block.at()] {
            if touched[before.at()] || from.iter().any(|it| it.0 == before) {
                continue;
            }
            for (place, (edge, own)) in func.blocks[before.at()].end.edges().enumerate() {
                if edge.to == block
                    && own == 0
                    && let Some(answer) = asks.answer(func, func.with(edge)[asks.at])
                {
                    from.push((before, place, answer));
                }
            }
        }
        // Each reader has to come after just one of the two ways, so that it can get the value from there.
        let after = |to: B, it: B| flow.only_before(to) == Some(block) && flow.is_after(it, to);
        let [yes, no] = asks.ways.map(|way| way.to);
        let good = |it: &B| yes != no && (after(yes, *it) || after(no, *it));
        if from.is_empty() || !readers.iter().all(good) {
            continue;
        }
        let sides = [yes, no].map(|to| {
            let mut all = readers.clone();
            all.retain(|it| after(to, *it));
            all
        });
        for at in [block, yes, no] {
            touched[at.at()] = true;
        }
        from.iter().for_each(|it| touched[it.0.at()] = true);
        asks.go(func, from, sides);
        any = true;
    }
    any
}

impl Asks {
    fn of(func: &Func, block: B) -> Option<Asks> {
        let of = &func.blocks[block.at()];
        let place = |v: V| of.params.iter().position(|&it| it == v);
        let (at, what, ways) = match (&*of.steps, of.end) {
            ([], End::If { test, yes, no }) => (place(test)?, Test::Is, [yes, no]),
            ([], End::Nil { of, there, missing }) => (place(of)?, Test::Nil, [there, missing]),
            (&[step], End::If { test, yes, no }) if func.def(test) == Def::Step(step) => {
                let What::Do(op @ (Op::EqI | Op::LtI | Op::LeI)) = func.steps[step.at()].what
                else {
                    return None;
                };
                let &[a, b] = func.from(step) else {
                    return None;
                };
                let (at, than, second) = match (func.as_const(a), func.as_const(b)) {
                    (None, Some(than)) => (place(a)?, than, false),
                    (Some(than), None) => (place(b)?, than, true),
                    _ => return None,
                };
                // Nobody else may need the answer.
                let with = [yes, no].map(|way| func.with(way).contains(&test));
                if with != [false; 2] || is_read_outside(func, test, block) {
                    return None;
                }
                (at, Test::Than(op, than, second), [yes, no])
            }
            _ => return None,
        };
        Some(Asks {
            block,
            at,
            what,
            ways,
            place: of.place,
        })
    }

    /// What the test says about this value.
    fn answer(&self, func: &Func, v: V) -> Option<Answer> {
        let is = match (&self.what, func.as_const(v)) {
            (Test::Is, Some(Const::Bool(is))) => is,
            (Test::Is, Some(Const::Zero)) => false,
            (Test::Than(Op::EqI, than, _), Some(of)) => *than == of,
            (Test::Than(op, Const::Int(than), second), Some(Const::Int(of))) => {
                let (a, b) = if *second { (*than, of) } else { (of, *than) };
                if *op == Op::LtI { a < b } else { a <= b }
            }
            (Test::Nil, Some(Const::Zero)) => false,
            (Test::Nil, None) => {
                let made = func.made(v)?;
                let there = made.what == What::Do(Op::Some);
                return there.then(|| Answer::There(func.list(made.from)[0]));
            }
            _ => return None,
        };
        Some(if is { Answer::Yes } else { Answer::No })
    }

    /// Lets these edges go on to a block of its own for each answer. It takes what the readers after it need.
    fn go(&self, func: &mut Func, from: Vec<(B, usize, Answer)>, sides: [Vec<B>; 2]) {
        let own = usize::from(matches!(self.what, Test::Nil));
        let takes = func.blocks[self.block.at()].params.clone();
        let mut news = vec![];
        for (side, (way, readers)) in self.ways.into_iter().zip(sides).enumerate() {
            let given = if side == 0 { own } else { 0 };
            let new = func.block(self.place);
            let mut with = vec![];
            // What the test gives comes first.
            for at in 0..given {
                let ty = func.ty(func.blocks[way.to.at()].params[at]);
                with.push(func.param(new, ty));
            }
            with.extend(func.with(way));
            // It gets all of them. Those that nobody needs go away later.
            let own: Vec<V> = takes.iter().map(|&v| func.param(new, func.ty(v))).collect();
            let mut same = Same::new(func);
            for (&old, &own) in takes.iter().zip(&own) {
                same.set(old, own);
            }
            with.iter_mut().for_each(|v| *v = same.find(*v));
            let with = func.add_list(&with);
            func.blocks[new.at()].end = End::Jump(Edge { to: way.to, with });
            for reader in readers {
                func.rename_in(reader, &mut same);
            }
            news.push(new);
        }
        let mut end = func.blocks[self.block.at()].end;
        for edge in end.edges_mut() {
            *edge = Edge {
                to: news[usize::from(edge.to != self.ways[0].to)],
                with: func.add_list(&takes),
            };
        }
        func.blocks[self.block.at()].end = end;
        for (before, place, answer) in from {
            let mut end = func.blocks[before.at()].end;
            let edge = end.edges_mut().nth(place).expect("it is there");
            let (side, first) = match answer {
                Answer::Yes => (0, None),
                Answer::No => (1, None),
                Answer::There(v) => (0, Some(v)),
            };
            let with: Vec<V> = first
                .into_iter()
                .chain(func.with(*edge).iter().copied())
                .collect();
            *edge = Edge {
                to: news[side],
                with: func.add_list(&with),
            };
            func.blocks[before.at()].end = end;
        }
    }
}

fn is_read_outside(func: &Func, v: V, own: B) -> bool {
    (0..func.blocks.len() as u32).map(B).any(|block| {
        let mut read = false;
        if block != own {
            func.each_read(block, |it| read |= it == v);
        }
        read
    })
}
