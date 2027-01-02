//! A loop over a list or a range, up to 256 rows at a time.
//!
//! One row at a time, the interpreter spends most of its time on finding out what comes next. Here it does that once for many rows: each
//! instruction of the body runs for all of them, and then the next one. After an `if`, a byte for each row says whether it goes there.
//!
//! What a script can notice stays the same. Nothing is changed until it's clear how many rows go through, and the first one that needs
//! anything else runs one by one: a call, a new record, a `break`, a sum that is too large. So bugs and pauses need nothing here.
//! At the end each register holds what the last row left in it.

use crate::heap::Heap;
use crate::load::{Do, Step};
use crate::place;
use drip_code::border::Engine;
use drip_code::fits;
use std::array;
use std::cell::Cell;

/// The most rows at a time.
const ROWS: usize = 256;
/// So many bytes fit into a register of every processor with 64 bits that we build for.
const BLOCK: usize = 16;
/// Fewer rows than this are faster one by one: with 18 a small loop takes 1.2 times as long, and with 25 it's faster.
pub const LEAST: usize = 24;
/// How many rows it tries after one that brought little.
const SMALL: usize = 32;
/// How many rows go one by one at most before it tries again.
const LONGEST_WAIT: usize = 512;
/// The most instructions in a body. `Do::EachMany` has room for 127.
const LONGEST: usize = 64;

type Rows = Box<[u64; ROWS]>;

/// Which rows come to some place of the body: 255 for each one that does, and else 0. A processor can test 16 of these bytes at once.
struct Way {
    is: [u8; ROWS],
    /// How many do.
    count: usize,
}

/// No row comes there.
const NONE: usize = usize::MAX;

/// All bits of a row that goes this way, and none of another one.
#[inline(always)]
fn bits(is: u8) -> u64 {
    i64::from(is.cast_signed()).cast_unsigned()
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// Works something out for a row, from this row and from what no row changes.
    Value,
    /// To a later place of the body, or not.
    Jump,
    /// Adds to a register that nothing else in the body reads or sets. `b` is what it adds.
    Add,
    Sub,
    /// The same with an item at the end of a list.
    Push,
    /// Rows up to the first one that comes here can go through.
    Stop,
}

/// An instruction of the body. Its registers are places in [`Scratch::rows`], but not those of a sum or a list.
struct One {
    op: Do,
    part: Part,
    a: u8,
    b: u8,
    c: u8,
    k: i32,
    /// What a constant is.
    is: u64,
    /// Where a jump goes.
    to: usize,
    /// Nothing else sets `a`, so it doesn't matter what other rows get there.
    alone: bool,
    /// For a sum, a push and a `GetF`: where the rows of `b` are at the end, when all of these are done. It's a place of its own when a later
    /// instruction sets `b` too, because a register is used again as soon as nobody needs it.
    late: u8,
}

/// What `Do::EachMany` or `Do::LoopMany` does for the loop that it ends.
pub struct Many {
    /// How many rows it tries. When little came of it, the next tries are small ones, so that they cost little.
    size: Cell<usize>,
    /// How many rows went one by one after the last try, when that brought little.
    last: Cell<usize>,
    body: Vec<One>,
    /// The registers of the list and of the place in it, which are those of the `Each`. Of a range, those of its end and of the number.
    list: u8,
    at: u8,
    is_range: bool,
    /// How many registers the function has.
    pub regs: usize,
    /// Whether it reads fields of the item, and nothing in it sets the register of the item.
    reads_item: bool,
    /// Whether the body reads the place, which is then in the second one of the rows. The item is in the first one.
    reads_at: bool,
    /// Registers that the body only reads, and where they go.
    given: Vec<(u8, u8)>,
    /// Those that it sets for each row, and where they come from.
    set: Vec<(u8, u8)>,
    /// How many of the rows it needs.
    rows: usize,
}

/// Room for a run through a body. It's here only so that it's there once.
pub struct Scratch {
    rows: Vec<Rows>,
    /// What an instruction makes, before it's clear which rows want it.
    new: Rows,
    /// The first `used` of them are for this run.
    ways: Vec<Way>,
    used: usize,
    /// For each instruction the place in `ways` of the rows that come to it.
    at: Vec<usize>,
    /// The same for those that jump to it.
    jumped: Vec<usize>,
    /// For each row whether the test of a jump is true.
    jumps: Box<[u8]>,
    /// The first record of the items, when each one comes right after the one before. So it is in most lists that were filled once.
    first: Option<usize>,
    /// The registers that hold a sum, and what is in them after these rows.
    sums: Vec<(u8, u64)>,
}

impl Default for Scratch {
    fn default() -> Self {
        Self {
            rows: vec![],
            new: Box::new([0; ROWS]),
            ways: vec![],
            used: 0,
            at: vec![],
            jumped: vec![],
            jumps: Box::new([0; ROWS]),
            first: None,
            sums: vec![],
        }
    }
}

/// A set of registers.
#[derive(Clone, Copy, PartialEq)]
struct Set([u64; 4]);

impl Set {
    fn with(mut self, reg: u8) -> Self {
        self.0[usize::from(reg / 64)] |= 1 << (reg % 64);
        self
    }

    fn has(self, reg: u8) -> bool {
        self.0[usize::from(reg / 64)] >> (reg % 64) & 1 == 1
    }

    fn both(self, other: Self) -> Self {
        Self(array::from_fn(|at| self.0[at] & other.0[at]))
    }
}

/// The registers that an instruction reads, when a body can have it.
fn read(step: &Step) -> Vec<u8> {
    let Step { op, a, b, c, .. } = *step;
    match op {
        Do::Int | Do::IntK | Do::Num | Do::Bool | Do::Text | Do::Jump => vec![],
        Do::Move | Do::Take | Do::Lend | Do::AddIK | Do::MulIK | Do::RemIK => vec![b],
        Do::ToNum | Do::Not | Do::GetF => vec![b],
        Do::JumpIf | Do::JumpNot | Do::JumpLtIK => vec![a],
        Do::JumpLtI | Do::JumpLeI | Do::Push => vec![a, b],
        _ => vec![b, c],
    }
}

fn part(step: &Step, at: usize, len: usize) -> Part {
    match step.op {
        // Marks a list or map that gets a second place.
        Do::Move | Do::GetF if step.c != 0 => Part::Stop,
        Do::Int | Do::IntK | Do::Num | Do::Bool | Do::Text | Do::Move | Do::Take | Do::Lend => {
            Part::Value
        }
        Do::AddI | Do::SubI | Do::MulI | Do::AddIK | Do::MulIK | Do::RemIK => Part::Value,
        Do::AddN | Do::SubN | Do::MulN | Do::DivN | Do::ToNum | Do::ScaleN => Part::Value,
        Do::EqI | Do::EqR | Do::LtI | Do::LeI | Do::EqN | Do::LtN | Do::LeN => Part::Value,
        Do::EqT | Do::Not | Do::GetF | Do::GetL | Do::FindT => Part::Value,
        // This can only stay when `sum` finds that it's one.
        Do::Push => Part::Value,
        Do::Jump | Do::JumpIf | Do::JumpNot | Do::JumpLtI | Do::JumpLeI | Do::JumpLtIK => {
            let to = at as i64 + i64::from(step.k) + 1;
            match to > at as i64 && to <= len as i64 {
                true => Part::Jump,
                false => Part::Stop,
            }
        }
        _ => Part::Stop,
    }
}

/// Which registers are set for the row on every way to each place of the body. None where nothing comes.
fn set_before(body: &[Step], parts: &[Part], first: Set) -> Vec<Option<Set>> {
    let mut before = vec![None; body.len() + 1];
    before[0] = Some(first);
    let goes = |before: &mut Vec<Option<Set>>, to: usize, set: Set| {
        before[to] = Some(before[to].map_or(set, |other: Set| other.both(set)));
    };
    for (at, step) in body.iter().enumerate() {
        let Some(set) = before[at] else { continue };
        match parts[at] {
            Part::Stop => {}
            Part::Value => goes(&mut before, at + 1, set.with(step.a)),
            Part::Add | Part::Sub | Part::Push => goes(&mut before, at + 1, set),
            Part::Jump => {
                goes(
                    &mut before,
                    fits!(at as i64 + i64::from(step.k), usize) + 1,
                    set,
                );
                if step.op != Do::Jump {
                    goes(&mut before, at + 1, set);
                }
            }
        }
    }
    before
}

/// How the instructions that read or set a register add to it, when they do nothing else with it.
fn sum(body: &[Step], uses: &[usize], reg: u8) -> Option<Vec<Part>> {
    let is_num = |at: &usize| matches!(body[*at].op, Do::AddN | Do::Push);
    // The order of decimals and of items matters, and here one instruction does all rows before the next one comes.
    if uses.len() > 1 && uses.iter().any(is_num) {
        return None;
    }
    let one = |&at: &usize| {
        let Step { op, a, b, c, .. } = body[at];
        Some(match op {
            Do::AddIK if a == reg && b == reg => Part::Add,
            Do::AddI if a == reg && (b == reg) != (c == reg) => Part::Add,
            Do::AddN if a == reg && b == reg && c != reg => Part::Add,
            Do::SubI if a == reg && b == reg && c != reg => Part::Sub,
            Do::Push if a == reg && b != reg => Part::Push,
            _ => return None,
        })
    };
    uses.iter().map(one).collect()
}

/// `body` goes up to `each`, without it, and `is` says what a constant is. `each` can be a `Loop`, whose number is the item and the place in one.
/// None when hardly a row could go through.
pub fn many(body: &[Step], each: Step, regs: usize, is: impl Fn(&Step) -> u64) -> Option<Many> {
    if body.is_empty() || body.len() > LONGEST {
        return None;
    }
    // Only a very large function has these, and nothing below knows more registers than 256.
    if (body.iter()).any(|step| matches!(step.op, Do::MoveW | Do::TakeW | Do::LendW)) {
        return None;
    }
    // Hardly a row would get past a loop in it, and both would count on the same `Heap::wait`.
    let loops = |step: &Step| step.k < 0 && matches!(step.op, Do::Back | Do::Loop | Do::Each);
    if body
        .iter()
        .any(|step| loops(step) || matches!(step.op, Do::EachMany | Do::EachManyF | Do::LoopMany))
    {
        return None;
    }
    let is_range = each.op == Do::Loop;
    let at = if is_range { each.a } else { each.c };
    // An item that is the next place, which the check allows.
    if !is_range && each.a == at {
        return None;
    }
    let mut parts: Vec<Part> = (0..)
        .zip(body)
        .map(|(at, step)| part(step, at, body.len()))
        .collect();
    let first = Set([0; 4]).with(each.a).with(at);
    let sets = |part: Part| part != Part::Stop && part != Part::Jump;
    let before = loop {
        let before = set_before(body, &parts, first);
        // Each way through the body comes to a stop, and the rounds after this one only make more of them. So it is for most bodies.
        before[body.len()]?;
        let there = |at: &usize| before[*at].is_some() && parts[*at] != Part::Stop;
        let all: Vec<usize> = (0..body.len()).filter(there).collect();
        // A register that a row reads before it sets it has something of the row before.
        let kept = all.iter().find_map(|&at| {
            let own = !matches!(parts[at], Part::Value | Part::Jump);
            let early = |&reg: &u8| {
                let by_row = |&&other: &&usize| sets(parts[other]) && body[other].a == reg;
                !(own && reg == body[at].a)
                    && !before[at].is_some_and(|set| set.has(reg))
                    && all.iter().any(|other| by_row(&other))
            };
            read(&body[at]).into_iter().find(early)
        });
        let sums = |reg: u8| {
            let uses = |at: &usize| {
                read(&body[*at]).contains(&reg) || sets(parts[*at]) && body[*at].a == reg
            };
            let uses: Vec<usize> = all.iter().copied().filter(uses).collect();
            let sums = sum(body, &uses, reg)?;
            Some((uses, sums))
        };
        // Each round makes a sum or a stop of at least one instruction, and what is one of these never becomes a value again.
        let Some(reg) = kept else { break before };
        match sums(reg) {
            Some((uses, sums)) => uses.iter().zip(sums).for_each(|(&at, it)| parts[at] = it),
            None => {
                for &at in &all {
                    if sets(parts[at]) && body[at].a == reg {
                        parts[at] = Part::Stop;
                    }
                }
            }
        }
    };
    let there: Vec<usize> = (0..body.len())
        .filter(|&at| before[at].is_some() && parts[at] != Part::Stop)
        .collect();
    // An item for a list that belongs to the row.
    if (there.iter()).any(|&at| body[at].op == Do::Push && parts[at] != Part::Push) {
        return None;
    }
    let set = |reg: u8| {
        let by_row = |&&at: &&usize| sets(parts[at]) && body[at].a == reg;
        there.iter().filter(by_row).count()
    };
    if set(each.b) > 0 || set(at) > 0 {
        return None;
    }

    let mut places = vec![each.a, at];
    let mut place = |reg: u8| {
        let at = places.iter().position(|&it| it == reg).unwrap_or_else(|| {
            places.push(reg);
            places.len() - 1
        });
        fits!(at, u8)
    };
    let mut ones = Vec::new();
    for (at, step) in body.iter().enumerate() {
        let mut one = One {
            op: step.op,
            part: parts[at],
            a: step.a,
            b: 0,
            c: 0,
            k: step.k,
            is: is(step),
            to: 0,
            alone: false,
            late: 0,
        };
        if there.contains(&at) {
            match one.part {
                Part::Value => {
                    let read = read(step);
                    one.b = read.first().map_or(0, |&reg| place(reg));
                    one.c = read.get(1).map_or(0, |&reg| place(reg));
                    one.a = place(step.a);
                    one.alone = set(step.a) == 1 && step.a != each.a;
                }
                Part::Jump => {
                    let read = read(step);
                    one.a = read.first().map_or(0, |&reg| place(reg));
                    one.b = read.get(1).map_or(0, |&reg| place(reg));
                    one.c = step.c;
                    one.to = fits!(at as i64 + i64::from(step.k), usize) + 1;
                }
                Part::Add | Part::Sub if step.op != Do::AddIK => {
                    one.b = place(if step.b == step.a { step.c } else { step.b });
                }
                Part::Push => one.b = place(step.b),
                _ => {}
            }
        } else {
            one.part = Part::Stop;
        }
        ones.push(one);
    }
    let mut rows = places.len();
    for at in 0..ones.len() {
        let one = &ones[at];
        let (is_get, b) = (one.op == Do::GetF, one.b);
        // A `GetF` can set the register that it reads.
        let later = &ones[if is_get { at } else { at + 1 }..];
        let again = later.iter().any(|it| it.part == Part::Value && it.a == b);
        let is_late = is_get || matches!(one.part, Part::Add | Part::Sub | Part::Push);
        if is_late && again {
            ones[at].late = fits!(rows, u8);
            rows += 1;
        } else {
            ones[at].late = b;
        }
    }
    if rows > 256 {
        return None;
    }
    let is_set = |reg: u8| {
        let by_row = |&at: &usize| parts[at] == Part::Value && body[at].a == reg;
        reg == each.a || there.iter().any(by_row)
    };
    let all = (0..).zip(places.iter().copied());
    let reads_at = !is_range && (there.iter()).any(|&step| read(&body[step]).contains(&at));
    Some(Many {
        size: Cell::new(ROWS),
        last: Cell::new(0),
        body: ones,
        list: each.b,
        at,
        is_range,
        regs,
        reads_item: set(each.a) == 0
            && (there.iter()).any(|&at| body[at].op == Do::GetF && body[at].b == each.a),
        reads_at,
        given: all
            .clone()
            .filter(|&(at, reg)| at > 1 && !is_set(reg))
            .collect(),
        set: all.filter(|&(at, reg)| at != 1 && is_set(reg)).collect(),
        rows,
    })
}

impl Many {
    /// When a row often needs something else, trying costs more than it brings. So the next try comes later each time.
    fn little(&self, heap: &mut Heap) -> usize {
        let wait = (2 * self.last.get()).clamp(LEAST, LONGEST_WAIT);
        self.size.set(SMALL);
        self.last.set(wait);
        heap.wait = wait;
        0
    }
}

/// Runs the next rows of the list, at most `most`, and says how many. Then the place in the list is that of the last one.
#[inline(never)]
pub fn run<E: Engine>(
    many: &Many,
    heap: &mut Heap,
    engine: &mut E,
    regs: &mut [u64],
    most: u64,
) -> usize {
    let mut scratch = heap.many.take().unwrap_or_default();
    let done = scratch.run(many, heap, engine, regs, most);
    heap.many = Some(scratch);
    done
}

impl Scratch {
    fn run<E: Engine>(
        &mut self,
        many: &Many,
        heap: &mut Heap,
        engine: &mut E,
        regs: &mut [u64],
        most: u64,
    ) -> usize {
        let reg = |at: u8| regs[usize::from(at)];
        // The place in a list begins at -1.
        let from = reg(many.at).wrapping_add(1);
        let items = if many.is_range {
            &[]
        } else {
            let list = &heap.lists[place(reg(many.list))].items;
            let from = usize::try_from(from).ok();
            from.and_then(|from| list.get(from..)).unwrap_or(&[])
        };
        let left = if many.is_range {
            let end = reg(many.list).cast_signed();
            let left = end.saturating_sub(from.cast_signed()).max(0);
            usize::try_from(left).unwrap_or(usize::MAX)
        } else {
            items.len()
        };
        let mut rows = left
            .min(many.size.get())
            .min(usize::try_from(most).unwrap_or(usize::MAX));
        for one in &many.body {
            if one.part == Part::Push {
                let Some(room) = heap.room(reg(one.a)) else {
                    return many.little(heap);
                };
                rows = rows.min(room);
            }
        }
        if rows < heap.least {
            // The next row makes room for more, or there are no steps for them.
            heap.wait = 1;
            return 0;
        }
        while self.rows.len() < many.rows {
            self.rows.push(Box::new([0; ROWS]));
        }
        let count = |to: &mut [u64]| {
            for (to, at) in to.iter_mut().zip(0..) {
                *to = from.wrapping_add(at);
            }
        };
        self.first = None;
        if many.is_range {
            count(&mut self.rows[0][..rows]);
        } else {
            let items = &items[..rows];
            self.rows[0][..rows].copy_from_slice(items);
            if many.reads_item {
                let next = |at: u64| items[0].wrapping_add(at);
                let apart = (items.iter().zip(0..)).fold(0, |all, (it, at)| all | it ^ next(at));
                self.first = (apart == 0).then_some(place(items[0]));
            }
        }
        if many.reads_at {
            count(&mut self.rows[1][..rows]);
        }
        for &(at, from) in &many.given {
            self.rows[usize::from(at)][..rows].fill(reg(from));
        }

        // First only what no one can notice.
        let through = self.values(many, heap, rows);
        if through == 0 {
            return many.little(heap);
        }
        if !self.adds(many, regs, through.next_multiple_of(BLOCK)) {
            return many.little(heap);
        }

        // From here on nothing can fail.
        for &(reg, sum) in &self.sums {
            regs[usize::from(reg)] = sum;
        }
        for (one, &way) in many.body.iter().zip(&self.at) {
            let Some(way) = self.ways.get(way).filter(|way| way.count > 0) else {
                continue;
            };
            let goes = |&(_, is): &(&u64, &u8)| *is != 0;
            match one.part {
                Part::Push => {
                    let items = self.rows[usize::from(one.late)][..through].iter();
                    let list = &mut heap.lists[place(regs[usize::from(one.a)])].items;
                    (items.zip(&way.is).filter(goes)).for_each(|(&item, _)| list.push(item));
                }
                Part::Value if E::READS && one.op == Do::GetF => {
                    let from = self.rows[usize::from(one.late)][..through].iter();
                    let rows = from
                        .zip(&way.is)
                        .filter(goes)
                        .map(|(&row, _)| fits!(row, u32));
                    engine.reads_rows(one.k as u32, way.count, rows);
                }
                _ => {}
            }
        }
        for &(at, reg) in &many.set {
            // The last row that set it. The item is there for each one.
            let mut last = (at == 0).then_some(through - 1);
            for (one, &way) in many.body.iter().zip(&self.at) {
                if one.part == Part::Value
                    && one.a == at
                    && let Some(way) = self.ways.get(way)
                {
                    last = last.max(way.is[..through].iter().rposition(|&is| is != 0));
                }
            }
            if let Some(row) = last {
                regs[usize::from(reg)] = self.rows[usize::from(at)][row];
            }
        }
        regs[usize::from(many.at)] = from.wrapping_add(through as u64 - 1);
        if through == rows {
            many.size.set(ROWS.min(4 * many.size.get()));
            // After a small one that went well, the next one often doesn't.
            if rows == ROWS || rows == left {
                many.last.set(0);
            }
        } else if through < 2 * SMALL {
            many.little(heap);
        } else {
            // The row that stopped it. Another one may come as soon.
            heap.wait = 1;
            many.size.set((2 * through).min(ROWS));
        }
        through
    }

    /// A new way with what this gives for each row, or `NONE` when no row goes there.
    #[inline(always)]
    fn way(&mut self, rows: usize, is: impl Fn(&[Way], &mut [u8])) -> usize {
        if self.used == self.ways.len() {
            let is = [0; ROWS];
            self.ways.push(Way { is, count: 0 });
        }
        let (others, new) = self.ways.split_at_mut(self.used);
        is(others, &mut new[0].is[..rows]);
        new[0].count = count_of(&new[0].is[..rows]);
        if new[0].count == 0 {
            return NONE;
        }
        self.used += 1;
        self.used - 1
    }

    /// The rows of both.
    fn both(&mut self, rows: usize, one: usize, other: usize) -> usize {
        if one == NONE || other == NONE {
            return one.min(other);
        }
        self.way(rows, |ways, new| {
            for ((new, a), b) in new.iter_mut().zip(&ways[one].is).zip(&ways[other].is) {
                *new = a | b;
            }
        })
    }

    /// Runs the body, but for what it adds up. Says how many rows go through.
    ///
    /// It works on whole blocks of rows, which takes less time than to go through what is left over one by one. No way has the rows after the last one,
    /// so what they get is never used.
    fn values(&mut self, many: &Many, heap: &Heap, mut rows: usize) -> usize {
        let mut wide = rows.next_multiple_of(BLOCK);
        self.used = 0;
        self.at.clear();
        self.jumped.clear();
        self.jumped.resize(many.body.len() + 1, NONE);
        let mut now = self.way(wide, |_, new| {
            new[..rows].fill(255);
            new[rows..].fill(0);
        });
        for (at, one) in many.body.iter().enumerate() {
            now = self.both(wide, now, self.jumped[at]);
            self.at.push(now);
            if now == NONE {
                continue;
            }
            if one.late != one.b {
                let [from, to] = [one.b, one.late].map(usize::from);
                // Every place of this kind comes after those of the registers.
                let (registers, late) = self.rows.split_at_mut(to);
                late[0][..wide].copy_from_slice(&registers[from][..wide]);
            }
            let stops = match one.part {
                Part::Stop => {
                    let way = std::mem::replace(&mut now, NONE);
                    self.ways[way].is[..rows].iter().position(|&is| is != 0)
                }
                Part::Jump => {
                    let (jumps, stays) = self.jump(one, wide, now);
                    self.jumped[one.to] = self.both(wide, self.jumped[one.to], jumps);
                    now = stays;
                    None
                }
                Part::Value => self.value(one, heap, wide, now),
                Part::Add | Part::Sub | Part::Push => None,
            };
            // From this row on nothing counts any more. What is there now can be anything, so no later instruction may look at it.
            if let Some(row) = stops {
                rows = row;
                for way in &mut self.ways[..self.used] {
                    way.is[rows..wide].fill(0);
                    way.count = count_of(&way.is[..wide]);
                }
                wide = rows.next_multiple_of(BLOCK);
            }
            if rows == 0 {
                break;
            }
        }
        rows
    }

    /// Those of a way that jump, and those that go on.
    fn jump(&mut self, one: &One, rows: usize, way: usize) -> (usize, usize) {
        let a = &self.rows[usize::from(one.a)][..rows];
        let b = &self.rows[usize::from(one.b)][..rows];
        let jumps = &mut self.jumps[..rows];
        macro_rules! when {
            (|$a:ident, $b:ident| $is:expr) => {
                for ((jumps, &a), &b) in jumps.iter_mut().zip(a).zip(b) {
                    let ($a, $b) = (a.cast_signed(), b.cast_signed());
                    *jumps = u8::from($is).wrapping_neg();
                }
            };
        }
        match one.op {
            Do::JumpIf => when!(|a, _b| a != 0),
            Do::JumpNot => when!(|a, _b| a == 0),
            Do::JumpLtI => when!(|a, b| a < b),
            Do::JumpLeI => when!(|a, b| a <= b),
            Do::JumpLtIK => {
                let k = i64::from(one.c);
                when!(|a, _b| a < k);
            }
            _ => return (way, NONE),
        }
        let jumps = std::mem::take(&mut self.jumps);
        let of = |ways: &[Way], new: &mut [u8], but: u8| {
            for ((new, is), jumps) in new.iter_mut().zip(&ways[way].is).zip(&*jumps) {
                *new = is & (jumps ^ but);
            }
        };
        let jump = self.way(rows, |ways, new| of(ways, new, 0));
        let stay = self.way(rows, |ways, new| of(ways, new, 255));
        self.jumps = jumps;
        (jump, stay)
    }

    /// Works out a value for these rows. Gives the first one that is a bug.
    fn value(&mut self, one: &One, heap: &Heap, rows: usize, way: usize) -> Option<usize> {
        let way = &self.ways[way];
        let is = &way.is[..rows];
        let b = &self.rows[usize::from(one.b)][..rows];
        let c = &self.rows[usize::from(one.c)][..rows];
        let new = &mut self.new[..rows];
        let mut bad = None;
        // For every row, because that is faster than to leave some out. What the others get is never used.
        macro_rules! all {
            (|$b:ident, $c:ident| $new:expr) => {
                for ((new, &$b), &$c) in new.iter_mut().zip(b).zip(c) {
                    *new = $new;
                }
            };
        }
        // Only for these rows, because the others may have something here that isn't there.
        macro_rules! some {
            (|$b:ident, $c:ident| $new:expr) => {
                for (row, ((new, &$b), &$c)) in new.iter_mut().zip(b).zip(c).enumerate() {
                    if is[row] == 0 {
                        continue;
                    }
                    match $new {
                        Some(value) => *new = value,
                        None => {
                            bad = Some(row);
                            break;
                        }
                    }
                }
            };
        }
        // The second value is below zero when the first one is too large.
        macro_rules! ints {
            (|$b:ident, $c:ident| $new:expr) => {{
                let of = |b: u64, c: u64| -> (i64, i64) {
                    let ($b, $c) = (b.cast_signed(), c.cast_signed());
                    $new
                };
                let mut any = 0;
                all!(|b, c| {
                    let (value, over) = of(b, c);
                    any |= over;
                    value.cast_unsigned()
                });
                if any < 0 {
                    let over = |row: &usize| is[*row] != 0 && of(b[*row], c[*row]).1 < 0;
                    bad = (0..rows).find(over);
                }
            }};
        }
        macro_rules! nums {
            (|$b:ident, $c:ident| $new:expr) => {
                all!(|$b, $c| {
                    let ($b, $c) = (f64::from_bits($b), f64::from_bits($c));
                    f64::to_bits($new)
                })
            };
        }
        macro_rules! is {
            ($what:ident, |$b:ident, $c:ident| $new:expr) => {
                all!(|$b, $c| {
                    let ($b, $c) = ($what($b), $what($c));
                    u64::from($new)
                })
            };
        }
        let (int, num) = (u64::cast_signed, f64::from_bits);
        let k = i64::from(one.k);
        let add = |b: i64, c: i64| {
            let sum = b.wrapping_add(c);
            (sum, (b ^ sum) & (c ^ sum))
        };
        let times = |b: i64, c: i64| {
            let (value, over) = b.overflowing_mul(c);
            (value, -i64::from(over))
        };
        match one.op {
            Do::Int | Do::IntK | Do::Num | Do::Bool | Do::Text => new.fill(one.is),
            Do::Move | Do::Take | Do::Lend => new.copy_from_slice(b),
            Do::AddI => ints!(|b, c| add(b, c)),
            Do::AddIK => ints!(|b, _c| add(b, k)),
            Do::SubI => ints!(|b, c| {
                let value = b.wrapping_sub(c);
                (value, (b ^ c) & (b ^ value))
            }),
            Do::MulI => ints!(|b, c| times(b, c)),
            Do::MulIK => ints!(|b, _c| times(b, k)),
            Do::RemIK => all!(|b, _c| match u32::try_from(b) {
                Ok(b) => u64::from(b % one.k as u32),
                _ => int(b).rem_euclid(k).cast_unsigned(),
            }),
            Do::AddN => nums!(|b, c| b + c),
            Do::SubN => nums!(|b, c| b - c),
            Do::MulN => nums!(|b, c| b * c),
            Do::DivN => nums!(|b, c| b / c),
            Do::ToNum => all!(|b, _c| f64::to_bits(int(b) as f64)),
            Do::ScaleN => all!(|b, c| f64::to_bits(int(b) as f64 * num(c))),
            Do::EqI | Do::EqR => all!(|b, c| u64::from(b == c)),
            Do::LtI => is!(int, |b, c| b < c),
            Do::LeI => is!(int, |b, c| b <= c),
            Do::EqN => is!(num, |b, c| b == c),
            Do::LtN => is!(num, |b, c| b < c),
            Do::LeN => is!(num, |b, c| b <= c),
            Do::Not => all!(|b, _c| b ^ 1),
            Do::EqT => some!(|b, c| Some(u64::from(heap.same_text(b, c)))),
            // Longer texts need steps.
            Do::FindT => some!(|b, c| {
                let short = heap.texts[place(b)].len() < 512;
                short.then(|| heap.find_text(b, c).cast_unsigned())
            }),
            Do::GetL => some!(|b, c| {
                let items = &heap.lists[place(b)].items;
                items.get(usize::try_from(c).ok()?).copied()
            }),
            Do::GetF => {
                let column = &heap.columns[one.k as usize][..];
                if let Some(from) = self.first.filter(|_| one.b == 0) {
                    let of = &column[from..column.len().min(from + rows)];
                    new[..of.len()].copy_from_slice(of);
                } else if way.count * 4 > rows {
                    // The rows that don't count may have any number here, and not only one of a row.
                    all!(|b, _c| {
                        let value = usize::try_from(b).ok().and_then(|b| column.get(b));
                        value.copied().unwrap_or(0)
                    });
                } else {
                    some!(|b, _c| Some(column[place(b)]));
                }
            }
            _ => unreachable!("`part` leaves the others out"),
        }
        let to = &mut self.rows[usize::from(one.a)];
        if one.alone || way.count == rows {
            std::mem::swap(to, &mut self.new);
        } else {
            for ((to, new), &is) in to.iter_mut().zip(&self.new[..rows]).zip(is) {
                *to = new & bits(is) | *to & !bits(is);
            }
        }
        bad
    }

    /// Leaves in `sums` what each sum is after these rows. Gives `false` when one could be too large, maybe only on the way.
    fn adds(&mut self, many: &Many, regs: &[u64], rows: usize) -> bool {
        // A run adds at most 64 times 256 numbers. When each is below 2^48, all together are below 2^62.
        const LOW: u64 = 1 << 48;
        self.sums.clear();
        for (one, &way) in many.body.iter().zip(&self.at) {
            let is_sum = matches!(one.part, Part::Add | Part::Sub);
            let Some(way) = self.ways.get(way).filter(|_| is_sum) else {
                continue;
            };
            let (is, all) = (&way.is[..rows], way.count == rows);
            let with = &self.rows[usize::from(one.late)][..rows];
            let place = self.sums.iter().position(|it| it.0 == one.a);
            let place = place.unwrap_or_else(|| {
                self.sums.push((one.a, regs[usize::from(one.a)]));
                self.sums.len() - 1
            });
            let to = &mut self.sums[place].1;
            if one.op == Do::AddN {
                // One after the other, because the order matters. Adding -0 changes nothing.
                let nothing = (-0.0f64).to_bits();
                let with = with.iter().zip(is);
                let with = with.map(|(n, &is)| f64::from_bits(n & bits(is) | nothing & !bits(is)));
                *to = with.fold(f64::from_bits(*to), |sum, n| sum + n).to_bits();
                continue;
            }
            let sum = if one.op == Do::AddIK {
                i64::from(one.k) * way.count as i64
            } else {
                let (mut sum, mut any) = (0u64, 0);
                let mut add = |n: u64| {
                    sum = sum.wrapping_add(n);
                    any |= n.wrapping_add(LOW);
                };
                if all {
                    with.iter().for_each(|&n| add(n));
                } else {
                    (with.iter().zip(is)).for_each(|(n, &is)| add(n & bits(is)));
                }
                if any >= 2 * LOW {
                    return false;
                }
                sum.cast_signed()
            };
            let from = to.cast_signed();
            if from.unsigned_abs() >= 1 << 62 {
                return false;
            }
            let after = if one.part == Part::Sub {
                from - sum
            } else {
                from + sum
            };
            *to = after.cast_unsigned();
        }
        true
    }
}

/// How many of these whole blocks of rows are 255.
fn count_of(is: &[u8]) -> usize {
    // There are at most 16 blocks, so no byte gets too large.
    let mut counts = [0u8; BLOCK];
    for block in is.as_chunks::<BLOCK>().0 {
        for (count, is) in counts.iter_mut().zip(block) {
            *count = count.wrapping_sub(*is);
        }
    }
    counts.iter().map(|&count| usize::from(count)).sum()
}
