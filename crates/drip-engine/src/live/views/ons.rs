//! What a view or a behaviour does besides drawing: its `on`s, a finger that it follows, and its `look`. `docs/views.md` says how.

use super::super::looks::Set;
use super::super::{Live, Outside, Value};
use super::*;
use crate::layout::DragState;
use drip_code::border::Interpreter;
use drip_code::views::Draws;

/// The most values that wait for one `on`. Something that sends faster than its block ends would fill the memory.
const MOST_WAITING: usize = 1_000;

/// When the block of an `on` runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// Once, when the view is there.
    Open,
    /// Again and again, after this time.
    Every,
    /// When what it looks at was another value while drawing.
    Change,
    /// When an effect sends something.
    Sent,
    /// When a finger does something: 0 begins, 1 moves, 2 ends.
    Drag,
}

/// Where the inputs of each are. The site is the first.
const TIME: usize = 1;
const TIMES: usize = 1;
const AFTER: usize = 2;
const EFFECT: usize = 1;
const DRAG: usize = 1;
const WHICH: usize = 2;
/// The same place in the line of the `drag` itself.
const WAY: usize = 2;

/// Which `on drag.moved` it is.
const MOVED: i64 = 1;

impl When {
    /// Where the name of the start that calls its block is.
    fn start(self) -> usize {
        match self {
            When::Open => 1,
            When::Every | When::Sent => 2,
            When::Change | When::Drag => 3,
        }
    }
}

/// An `on` of a view that is there.
pub(super) struct On {
    pub view: u32,
    pub line: u32,
    pub when: When,
    /// Its last run.
    task: u64,
    /// What each run that is still to come gets. A block never runs twice at the same time.
    waits: Vec<Vec<Value>>,
    /// When the next run is.
    due: Option<i64>,
    /// How often the value of an `on change` was another one.
    times: i64,
}

impl Views {
    /// The table entry for a part that is an `on`, after its view was drawn.
    pub(super) fn told_on(&mut self, v: u32, at: usize, when: When, now: i64) {
        let part = self.view(v).parts[at];
        let (tale, line) = (&self.view(v).tale, part.line as usize);
        let times = tale.int(line, TIMES);
        let time = tale.int(line, if when == When::Change { AFTER } else { TIME });
        if part.of == NONE {
            let first = match when {
                When::Open => vec![vec![]],
                _ => vec![],
            };
            let on = On {
                view: v,
                line: part.line,
                when,
                task: 0,
                waits: first,
                due: (when == When::Every).then(|| now.saturating_add(time.max(1))),
                times,
            };
            let of = put(&mut self.ons, &mut self.free_ons, on);
            self.view_mut(v).parts[at].of = of;
            return;
        }
        let on = self.ons[part.of as usize].as_mut();
        let on = on.expect("its part knows it");
        on.line = part.line;
        if when == When::Change && on.times != times {
            on.times = times;
            on.due = Some(now.saturating_add(time.max(0)));
        }
    }

    /// The part is gone. Gives the run that has to stop.
    pub(super) fn drop_on(&mut self, of: u32) -> u64 {
        let on = self.ons[of as usize].take();
        self.free_ons.push(of);
        on.expect("an `on` goes once").task
    }

    /// When the next `on` runs that nothing from outside starts. One that can't be seen waits until it's there again.
    pub(in super::super) fn next_on(&self) -> Option<i64> {
        let shown = self.ons.iter().flatten();
        let shown = shown.filter(|on| !self.view(on.view).stale);
        shown.filter_map(|on| on.due).min()
    }

    /// The `on` that has to run now, and what its block gets.
    fn ready(
        &mut self,
        now: i64,
        version: u64,
        busy: impl Fn(u64) -> bool,
    ) -> Option<(usize, Vec<Value>)> {
        for at in 0..self.ons.len() {
            let Some(on) = &self.ons[at] else { continue };
            let (v, line) = (on.view, on.line as usize);
            let view = self.view(v);
            // It's under another screen. Only what was sent to it can't wait until it's shown again.
            let sleeps = view.stale && on.when != When::Sent;
            // The functions of another version can't be called.
            if sleeps || view.version != version || busy(on.task) {
                continue;
            }
            let every = view.tale.int(line, TIME).max(1);
            let on = self.ons[at].as_mut().expect("it was there");
            if let Some(due) = on.due.filter(|&due| due <= now) {
                on.due = (on.when == When::Every).then(|| {
                    // It keeps its rhythm, but what it missed is over.
                    let next = due.saturating_add(every);
                    if next > now {
                        next
                    } else {
                        now.saturating_add(every)
                    }
                });
                return Some((at, vec![]));
            }
            if !on.waits.is_empty() {
                let inputs = on.waits.remove(0);
                return Some((at, inputs));
            }
        }
        None
    }

    /// Every `on` that hears this gets it.
    fn hears_of(&mut self, hears: impl Fn(&Views, &On) -> bool, value: &[Value], newest: bool) {
        for at in 0..self.ons.len() {
            if !self.ons[at].as_ref().is_some_and(|on| hears(self, on)) {
                continue;
            }
            let on = self.ons[at].as_mut().expect("it was there");
            if newest {
                on.waits.clear();
            }
            if on.waits.len() < MOST_WAITING {
                on.waits.push(value.to_vec());
            }
        }
    }

    /// The lines of `look { }` for this part: when each counts, and what it sets. The last one is what was written last.
    pub(super) fn worn_by(&mut self, v: u32, at: usize) -> Vec<(i64, Set)> {
        let mut sets = Vec::new();
        if self.wearing == 0 {
            return sets;
        }
        let end = self.view(v).parts[at].end as usize;
        let mut lines = Vec::new();
        self.wears_among(v, at + 1, end, &mut lines);
        for (view, line) in lines {
            let tale = &self.all[view as usize].as_ref().expect("it's there").tale;
            let mut set = Set::NOTHING;
            self.looks.read(&mut tale.inputs(line).skip(2), &mut set);
            sets.push((tale.int(line, 1), set));
        }
        sets
    }

    /// Those that stand right here, and not inside another part.
    fn wears_among(&self, v: u32, mut at: usize, end: usize, lines: &mut Vec<(u32, usize)>) {
        while at < end {
            let part = self.view(v).parts[at];
            if part.means == Means::Wears {
                lines.push((v, part.line as usize));
            } else if part.means == Means::View && part.of != NONE {
                let all = self.view(part.of).parts.len();
                self.wears_among(part.of, 0, all, lines);
            }
            at = part.end as usize;
        }
    }

    /// Each `drag` for a finger on a node: its view, which one it is there, and whether it goes up and down.
    fn dragged(&self, node: Id) -> Vec<(u32, i64, bool)> {
        let of_node = self.hears.iter().filter(|it| it.0 == node);
        let drags = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Drag);
        let drag = |&(_, v, line): &(Id, u32, u32)| {
            let which = self.view(v).tale.int(line as usize, DRAG);
            (v, which, self.way(v, line) == 1)
        };
        drags.map(drag).collect()
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Runs each `on` of a view that has to, and says whether there was one.
    pub(super) fn run_ons(&mut self, out: &mut impl Outside) -> bool {
        let mut any = false;
        // One that gets something else each time it runs would never end. The next frame goes on with it.
        for _ in 0..MOST_WAITING {
            let (now, version) = (self.sources.now, self.versions[0].number);
            let runs = |task: u64| self.tasks.iter().any(|it| it.number == task);
            let Some((at, inputs)) = self.views.ready(now, version, runs) else {
                break;
            };
            let on = self.views.ons[at].as_ref().expect("it's ready");
            let (place, quiet) = ((on.view, on.line), on.when == When::Change);
            let name = on.when.start();
            let tale = &self.views.view(on.view).tale;
            let start = tale.text(on.line as usize, name).to_owned();
            let task = self.call_at(out, place, 0, &start, inputs, quiet);
            if let Some(on) = &mut self.views.ons[at] {
                on.task = task.unwrap_or(0);
            }
            self.settle(out);
            any = true;
        }
        any
    }

    /// An effect sent something. Everyone who wrote an `on` for it hears of it, each in the order in which it came.
    pub fn sent(&mut self, out: &mut impl Outside, effect: &str, value: Option<Value>) {
        let value: Vec<Value> = value.into_iter().collect();
        let hears = |views: &Views, on: &On| {
            let tale = &views.view(on.view).tale;
            on.when == When::Sent && tale.text(on.line as usize, EFFECT) == effect
        };
        self.views.hears_of(hears, &value, false);
        self.run_ons(out);
    }

    /// A finger on a part that follows it.
    pub(super) fn dragged(
        &mut self,
        out: &mut impl Outside,
        node: Id,
        state: DragState,
        by: [f32; 2],
    ) {
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let unit = f64::from(tree.unit()).max(f64::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or_default();
        // Back to where it began, when something else took the finger.
        let by = match state {
            DragState::TakenAway => [0.0; 2],
            _ => by.map(|it| f64::from(it) / unit),
        };
        // A part without a size can't be dragged, and nothing should be divided by 0.
        let [width, height] = size.map(|it| f64::from(it.max(1)) / unit);
        let drags = self.views.dragged(node);
        let had = self.views.slid.filter(|it| it.node == node);
        let mut upright = had.and_then(|it| it.upright);
        let begins = upright.is_none();
        if begins {
            let mut ways = drags.iter().map(|it| it.2);
            let first = ways.next();
            upright = match first {
                Some(way) if ways.all(|it| it == way) => first,
                _ if by == [0.0; 2] => None,
                _ => Some(by[1].abs() > by[0].abs()),
            };
        }
        let moved = had.map_or([0.0; 2], |it| it.by) != by;
        let ends = matches!(state, DragState::Ends | DragState::TakenAway);
        self.views.slid = (!ends).then_some(Slid { node, by, upright });
        let Some(upright) = upright else { return };
        let record = Value::Record([by[0], by[1], width, height].map(Value::Num).to_vec());
        for (v, drag, _) in drags.into_iter().filter(|it| it.2 == upright) {
            let mut tell = |which: i64| {
                let hears = |views: &Views, on: &On| {
                    let (tale, line) = (&views.view(on.view).tale, on.line as usize);
                    on.view == v
                        && on.when == When::Drag
                        && (tale.int(line, DRAG), tale.int(line, WHICH)) == (drag, which)
                };
                let value = [record.clone(), Value::Num(by[usize::from(upright)])];
                self.views.hears_of(hears, &value, which == MOVED);
                self.run_ons(out);
            };
            if begins {
                tell(0);
            }
            if moved {
                tell(MOVED);
            }
            if ends {
                tell(2);
            }
        }
    }
}

impl Views {
    /// The way of the `drag` in this line: 0 across, 1 up and down.
    pub(super) fn way(&self, v: u32, line: u32) -> i64 {
        self.view(v).tale.int(line as usize, WAY)
    }
}
