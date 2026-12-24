//! Measures runs for `drip profile`. Only the command has this in it, and the loop that asks for the time is a copy of its own, so the
//! usual one stays as it is. What is measured belongs to the thread, because a run and its heap never leave theirs.

use crate::{Place, Vm};
use std::cell::RefCell;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
struct Line {
    time: Duration,
    times: u64,
}

#[derive(Default)]
struct Profile {
    /// Whether each instruction is measured, and not only whole runs.
    each: bool,
    /// By the place in the code.
    lines: Vec<Line>,
    /// What it takes to ask for the time and to write it down.
    cost: Duration,
    /// The instruction that runs, and since when.
    now: Option<(usize, Instant)>,
    began: Option<Instant>,
    total: Total,
}

/// What all runs took together.
#[derive(Clone, Copy, Default, Debug)]
pub struct Total {
    pub time: Duration,
    /// Bytes for texts, lists, maps and records, also those that were free again soon.
    pub made: usize,
}

/// What one instruction took.
#[derive(Clone, Copy, Debug)]
pub struct Spent {
    pub place: Place,
    pub time: Duration,
    pub times: u64,
}

thread_local! {
    static PROFILE: RefCell<Profile> = RefCell::default();
}

/// Begins anew. With `each`, a run is much slower and tells what each instruction took.
pub fn start(each: bool) {
    PROFILE.take();
    if each {
        const TIMES: u32 = 100;
        // The fastest of many short tries. In a slower one the computer did something else too, and taking off too much would hide the lines
        // that run most.
        let tries = (0..TIMES).map(|_| {
            for _ in 0..=TIMES {
                step(0);
            }
            PROFILE.take().lines[0].time / TIMES
        });
        let cost = tries.min().unwrap_or_default();
        PROFILE.with_borrow_mut(|it| (it.each, it.cost) = (true, cost));
    }
}

pub fn total() -> Total {
    PROFILE.with_borrow(|it| it.total)
}

pub(crate) fn each() -> bool {
    PROFILE.with_borrow(|it| it.each)
}

pub(crate) fn enter() {
    PROFILE.with_borrow_mut(|it| it.began = Some(Instant::now()));
}

pub(crate) fn step(at: usize) {
    PROFILE.with_borrow_mut(|it| it.step(at));
}

pub(crate) fn leave() {
    PROFILE.with_borrow_mut(|it| {
        it.ends(Instant::now());
        it.now = None;
        let began = it.began.take().expect("it came in before");
        it.total.time += began.elapsed();
    });
}

pub(crate) fn made(bytes: usize) {
    PROFILE.with_borrow_mut(|it| it.total.made += bytes);
}

/// After so many times an instruction's own time says something.
const OFTEN: u64 = 1_000;

impl Profile {
    /// What to take off for each time. An instruction that took less than the tries at the start shows that they were too slow, and
    /// taking them off would leave nothing of the lines that run most.
    fn cost(&self) -> Duration {
        let often = self.lines.iter().filter(|it| it.times >= OFTEN);
        let each = often.map(|it| it.time / it.times as u32);
        each.fold(self.cost, Duration::min)
    }

    fn ends(&mut self, now: Instant) {
        if let Some((at, since)) = self.now {
            if self.lines.len() <= at {
                self.lines.resize(at + 1, Line::default());
            }
            self.lines[at].time += now - since;
            self.lines[at].times += 1;
        }
    }

    fn step(&mut self, at: usize) {
        let now = Instant::now();
        self.ends(now);
        self.now = Some((at, now));
    }
}

impl Vm {
    /// What each instruction of the newest version took since [`start`], without those that never ran.
    pub fn spent(&self) -> Vec<Spent> {
        let Some(version) = self.world.versions.last() else {
            return vec![];
        };
        // Before the first function is only what ends a run.
        let first = version.funcs.first().map_or(0, |it| it.start as usize);
        PROFILE.with_borrow(|it| {
            let cost = it.cost();
            let ran = it.lines.iter().enumerate().skip(first);
            let ran = ran.filter(|(at, line)| line.times > 0 && *at < version.code.len());
            ran.map(|(at, line)| Spent {
                place: version.place(at),
                time: line.time.saturating_sub(cost * line.times as u32),
                times: line.times,
            })
            .collect()
        })
    }

    /// The name of a state, or of the record that a field belongs to, such as `stops.query` or `stops.Stop`.
    pub fn cell_name(&self, cell: drip_code::border::Cell) -> Option<String> {
        use drip_code::border::Cell;
        let version = self.world.versions.last()?;
        match cell {
            Cell::State { value, .. } => {
                let mut states = version.states.iter().zip(&version.module.states);
                let has =
                    |first: u32, count: u8| (first..first + u32::from(count)).contains(&value);
                let state = states.find(|(it, _)| has(it.first, it.count))?;
                Some(state.1.name.clone())
            }
            Cell::Field { column, .. } => {
                let record = *self.heap.record_of.get(column as usize)?;
                // Its fields come after the name.
                let name = self.names.record(record).split(" {").next();
                name.map(str::to_owned)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_start_hides_no_busy_line() {
        let ns = Duration::from_nanos;
        let line = |each, times| Line {
            time: ns(each * times),
            times,
        };
        let mut all = Profile {
            cost: ns(40),
            lines: vec![line(30, 20_000), line(25, 20_000), line(1, 3)],
            ..Profile::default()
        };
        assert_eq!(all.cost(), ns(25), "not that of one that ran three times");
        all.cost = ns(20);
        assert_eq!(all.cost(), ns(20));
    }
}
