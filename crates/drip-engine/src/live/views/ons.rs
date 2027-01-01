//! What a view or a behaviour does besides drawing: its `on`s, a finger that it follows, and its `look`. `docs/views.md` says how.

use super::super::looks::Set;
use super::super::{Live, Outside, Value};
use super::*;
use crate::layout::DragState;
use drip_code::border::Interpreter;
use drip_code::told::{
    LOOKS, drag, on_change, on_drag, on_every, on_first, on_open, on_past, on_sent, on_turned,
    wears,
};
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
    /// When a finger does something: 0 begins, 1 moves, 2 ends, 3 the part has come to rest.
    Drag,
    /// When a scroll crosses a threshold in units.
    Past,
    /// When a scroll goes the other way for a while.
    Turned,
    /// When the first part or row that is seen changes.
    First,
    /// When the user presses the phone's back. `backs.rs` finds the one that hears it.
    Back,
}

/// The start that calls the block, the block, and what is private in what it gets have the same numbers for each `on`.
const _: () = assert!(on_open::START == on_drag::START && on_open::RUN == on_drag::RUN);
/// A finger that trembles turns nothing. In units.
const TURN: f64 = 24.0;
/// Largest reported drag speed, in units a second.
const MOST_SPEED: f64 = 50_000.0;
/// Which way a `drag` follows the finger.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Axis {
    Across,
    Down,
    Both,
}

impl Axis {
    fn from_way(way: i64) -> Self {
        match way {
            1 => Axis::Down,
            2 => Axis::Both,
            _ => Axis::Across,
        }
    }

    /// How far the part is from its own place along this axis, and the number `end` gives without `rest`.
    fn project(self, by: [f64; 2]) -> ([f64; 2], f64) {
        match self {
            Axis::Across => ([by[0], 0.0], by[0]),
            Axis::Down => ([0.0, by[1]], by[1]),
            Axis::Both => (by, by[0].hypot(by[1])),
        }
    }

    fn rested(self, at: f64) -> [f64; 2] {
        match self {
            Axis::Across => [at, 0.0],
            Axis::Down => [0.0, at],
            Axis::Both => [0.0, 0.0],
        }
    }
}

/// Which `on drag.moved` it is.
const MOVED: i64 = 1;
const ENDED: i64 = 2;
const RESTED: i64 = 3;

/// A `drag` in a view that is there.
struct Dragged {
    view: u32,
    number: i64,
    way: Axis,
    rests: Vec<f64>,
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
    /// For `on scroll.past`: whether the scroll is currently past its threshold. For `on scroll.turned`: whether it goes down.
    pub past: bool,
    /// For `When::Sent`: the event name currently counted in `Views::sent_counts`.
    sent: Option<String>,
    /// For `on scroll.first`: the scroll and the last key that was seen.
    first: Option<(Id, String)>,
}

impl On {
    /// Its last run.
    pub fn task(&self) -> u64 {
        self.task
    }

    pub fn ran(&mut self, task: u64) {
        self.task = task;
    }
}

impl Views {
    fn dec_sent(&mut self, name: &str) {
        if let Some(count) = self.sent_counts.get_mut(name) {
            *count -= 1;
            if *count == 0 {
                self.sent_counts.remove(name);
            }
        }
    }

    /// The table entry for a part that is an `on`, after its view was drawn.
    pub(super) fn told_on(&mut self, v: u32, at: usize, when: When, now: i64) {
        let part = self.view(v).parts[at];
        let (tale, line) = (&self.view(v).tale, part.line as usize);
        let times = tale.int(line, on_change::TIMES);
        let time = match when {
            When::Change => tale.int(line, on_change::AFTER),
            _ => tale.int(line, on_every::TIME),
        };
        if part.of == NONE {
            let first = match when {
                When::Open => vec![vec![]],
                _ => vec![],
            };
            let sent = (when == When::Sent).then(|| tale.text(line, on_sent::EVENT).to_owned());
            if let Some(name) = &sent {
                *self.sent_counts.entry(name.clone()).or_insert(0) += 1;
            }
            let on = On {
                view: v,
                line: part.line,
                when,
                task: 0,
                waits: first,
                due: (when == When::Every).then(|| now.saturating_add(time.max(1))),
                times,
                past: false,
                sent,
                first: None,
            };
            let of = put(&mut self.ons, &mut self.free_ons, on);
            self.view_mut(v).parts[at].of = of;
            return;
        }
        let changed_sent = if when == When::Sent {
            let name = tale.text(line, on_sent::EVENT);
            let on = self.ons[part.of as usize]
                .as_ref()
                .expect("its part knows it");
            (on.sent.as_deref() != Some(name)).then(|| name.to_owned())
        } else {
            None
        };
        let on = self.ons[part.of as usize].as_mut();
        let on = on.expect("its part knows it");
        on.line = part.line;
        if when == When::Change && on.times != times {
            on.times = times;
            on.due = Some(now.saturating_add(time.max(0)));
        }
        if let Some(new_name) = changed_sent {
            let old = on.sent.replace(new_name.clone());
            if let Some(old) = old {
                self.dec_sent(&old);
            }
            *self.sent_counts.entry(new_name).or_insert(0) += 1;
        }
    }

    /// The start of an `on` for this event, and its [`marks`](drip_code::needs::marks). Those of other views take the same.
    pub fn hearer(&self, event: &str) -> Option<(u32, &str)> {
        let mut ons = self.ons.iter().flatten().filter(|it| it.when == When::Sent);
        ons.find_map(|on| {
            let (tale, line) = (&self.view(on.view).tale, on.line as usize);
            let hears = tale.text(line, on_sent::EVENT) == event;
            let start = tale.start(line, on_open::START).filter(|_| hears)?;
            Some((start, tale.text(line, on_open::PRIVATE)))
        })
    }

    /// The part is gone. Gives the run that has to stop.
    pub(super) fn drop_on(&mut self, of: u32) -> u64 {
        let on = self.ons[of as usize].take().expect("an `on` goes once");
        self.free_ons.push(of);
        if let Some(name) = on.sent {
            self.dec_sent(&name);
        }
        on.task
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
            let every = view.tale.int(line, on_every::TIME).max(1);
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
            self.looks.read(tale.inputs(line, LOOKS), &mut set);
            sets.push((tale.int(line, wears::WHEN), set));
        }
        sets
    }

    /// Those that stand right here, and not inside another part.
    fn wears_among(&self, v: u32, mut at: usize, end: usize, lines: &mut Vec<(u32, usize)>) {
        while at < end {
            let part = self.view(v).parts[at];
            if part.means == Means::Wears {
                lines.push((v, part.line as usize));
            } else if matches!(part.means, Means::Loop | Means::Item) {
                self.wears_among(v, at + 1, part.end as usize, lines);
            } else if part.means == Means::View && part.of != NONE {
                let all = self.view(part.of).parts.len();
                self.wears_among(part.of, 0, all, lines);
            }
            at = part.end as usize;
        }
    }

    /// Gives each scroll its active `on scroll.past` and `on scroll.turned` marks, once every scroll is in the tree.
    pub(super) fn send_marks(&mut self, tree: &mut Tree) {
        struct Entry {
            id: u32,
            px: i32,
            past: bool,
        }
        let mut grouped: Vec<(Id, Vec<Entry>)> = Vec::new();
        for at in 0..self.ons.len() {
            let Some(on) = &self.ons[at] else { continue };
            let turns = on.when == When::Turned;
            if on.when != When::Past && !turns || self.view(on.view).stale {
                continue;
            }
            let (tale, line) = (&self.view(on.view).tale, on.line as usize);
            const _: () = assert!(on_past::NUMBER == on_turned::NUMBER);
            let number = tale.int(line, on_past::NUMBER);
            let Ok(number) = u32::try_from(number) else {
                continue;
            };
            let Some(node) = self.scroll(on.view, number) else {
                continue;
            };
            let units = match tale.num(line, on_past::AT) {
                _ if turns => TURN,
                at if at.is_finite() => at.max(0.0),
                _ => 0.0,
            };
            let px = (units * f64::from(tree.unit()))
                .round()
                .clamp(0.0, (1 << 29) as f64) as i32;
            let entry = Entry {
                id: at as u32,
                // Below 0 it's how far the way has to go, and no place.
                px: if turns { -px.max(1) } else { px },
                past: on.past,
            };
            match grouped.iter_mut().find(|it| it.0 == node) {
                Some((_, list)) => list.push(entry),
                None => grouped.push((node, vec![entry])),
            }
        }
        let old = std::mem::take(&mut self.scroll_marks);
        for (node, _) in old {
            if !grouped.iter().any(|it| it.0 == node) {
                let _ = tree.set_marks(node, Vec::new());
            }
        }
        for (node, list) in grouped {
            let marks: Vec<(i32, bool)> = list.iter().map(|it| (it.px, it.past)).collect();
            let ids: Vec<u32> = list.iter().map(|it| it.id).collect();
            let _ = tree.set_marks(node, marks);
            self.scroll_marks.push((node, ids));
        }
    }

    /// Each `drag` for a finger on a node.
    fn dragged(&self, tree: &Tree, node: Id) -> Vec<Dragged> {
        let of_node = self.hears.iter().filter(|it| it.0 == node);
        let drags = of_node.filter(|it| self.means_of(it.1, it.2) == Means::Drag);
        let dragged = |&(_, view, line): &(Id, u32, u32)| Dragged {
            view,
            number: self.view(view).tale.int(line as usize, drag::NUMBER),
            way: self.axis(view, line),
            rests: self.rests_in(tree, node, view, line),
        };
        drags.map(dragged).collect()
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// The key of the first part or row that is seen in this scroll, as `t:` for a text or `i:` for an int.
    fn first_key(&self, tree: &Tree, node: Id) -> Option<String> {
        if let Some(rows) = self.views.lists.iter().flatten().find(|it| it.node == node) {
            let (row, _) = rows.list.as_ref()?.top(tree)?;
            return self.vm.list_key(rows.told, rows.key_slot, row);
        }
        let axis = tree.scroll_axis(node)?;
        let offset = i64::from(tree.shown_scroll(node));
        let view = i64::from(tree.size(node)?[axis]);
        let inside = tree.scroll_inside(node)?;
        let mut best: Option<(i64, String)> = None;
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            for &kid in tree.kids(at) {
                if let Some(key) = self.views.part_marks.get(&kid)
                    && let Some((pos, size)) = tree.in_scroll(kid, node, &[])
                {
                    let start = if axis == 0 && tree.right_to_left() {
                        i64::from(inside[0]) - i64::from(pos[0]) - i64::from(size[0])
                    } else {
                        i64::from(pos[axis])
                    };
                    let end = start + i64::from(size[axis]);
                    if end > offset
                        && start < offset + view
                        && best.as_ref().is_none_or(|(was, _)| start < *was)
                    {
                        best = Some((start, key.clone()));
                    }
                }
                stack.push(kid);
            }
        }
        best.map(|(_, key)| key)
    }

    /// Gives each `on scroll.first` the key of the first part or row that is seen, when that changed.
    pub(super) fn check_first(&mut self, tree: &Tree) {
        for at in 0..self.views.ons.len() {
            let Some(on) = &self.views.ons[at] else {
                continue;
            };
            if on.when != When::First || self.views.view(on.view).stale {
                continue;
            }
            let tale = &self.views.view(on.view).tale;
            let number = tale.int(on.line as usize, on_first::NUMBER);
            let node = u32::try_from(number)
                .ok()
                .and_then(|number| self.views.scroll(on.view, number));
            let key = node.and_then(|node| self.first_key(tree, node));
            let current = key.clone().unwrap_or_default();
            let changed = match &on.first {
                None => key.is_some(),
                Some((old_node, old_key)) => Some(*old_node) != node || *old_key != current,
            };
            if !changed {
                continue;
            }
            let value = match key.as_deref() {
                Some(key) if key.starts_with("t:") => Value::Record(vec![
                    Value::Bool(true),
                    Value::Text(key[2..].to_owned()),
                    Value::Int(0),
                ]),
                Some(key) if key.starts_with("i:") => Value::Record(vec![
                    Value::Bool(false),
                    Value::Text(String::new()),
                    Value::Int(key[2..].parse().unwrap_or(0)),
                ]),
                _ => Value::Nil,
            };
            let on = self.views.ons[at].as_mut().expect("it was there");
            on.first = Some((node.unwrap_or(0), current));
            if on.waits.len() < MOST_WAITING {
                on.waits.push(vec![value]);
            }
        }
    }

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
            #[cfg(feature = "slow")]
            {
                let view = self.views.view(on.view);
                let label = match on.when {
                    When::Sent => view.tale.text(on.line as usize, on_sent::EVENT).to_owned(),
                    _ => self.name_of_view(on.view),
                };
                let kind = match on.when {
                    When::Open => "open",
                    When::Every => "every",
                    When::Change => "change",
                    When::Sent => "sent",
                    When::Drag => "drag",
                    When::Past => "past",
                    When::Turned => "turned",
                    When::First => "first",
                    When::Back => "back",
                };
                self.last_on = Some((kind, label));
            }
            let task = self.call_on(out, place, inputs, quiet);
            if let Some(on) = &mut self.views.ons[at] {
                on.task = task.unwrap_or(0);
            }
            self.settle(out);
            any = true;
        }
        any
    }

    /// Runs the block of an `on`, and gives its task.
    pub(super) fn call_on(
        &mut self,
        out: &mut impl Outside,
        (v, line): (u32, u32),
        inputs: Vec<Value>,
        quiet: bool,
    ) -> Option<u64> {
        let tale = &self.views.view(v).tale;
        let start = tale.start(line as usize, on_open::START)?;
        self.call_at(out, (v, line), on_open::RUN, start, inputs, quiet)
    }

    #[cfg(feature = "slow")]
    pub(super) fn name_of_view(&self, v: u32) -> String {
        let start = self.vm.text(self.views.view(v).start);
        let name = start.strip_prefix("view ").unwrap_or(start);
        name.rsplit_once('.').map_or(name, |(_, s)| s).to_owned()
    }

    /// An effect sent something, which all `starts` at the top of a file and all views that wrote an `on` for it hear.
    pub fn happened(
        &mut self,
        out: &mut impl Outside,
        event: &str,
        starts: &[u32],
        mut inputs: Vec<Value>,
    ) {
        if let [value] = &inputs[..]
            && self.views.is_followed(event)
        {
            let value = match value {
                Value::Num(value) => *value as f32,
                Value::Int(value) => *value as f32,
                _ => 0.0,
            };
            let number = self.views.events.iter().position(|it| **it == *event);
            if let (Some(tree), Some(number)) = (&mut self.views.tree, number) {
                tree.set_event(number as u32, value);
            }
        }
        for &start in starts {
            self.on(out, super::super::APP, start, inputs.clone());
        }
        // A view gets it as one value, as from a list.
        let value = match inputs.len() {
            0 | 1 => inputs.pop(),
            _ => Some(Value::Record(inputs)),
        };
        self.sent(out, event, value);
    }

    /// The same for views alone, each in the order in which it came.
    pub fn sent(&mut self, out: &mut impl Outside, effect: &str, value: Option<Value>) {
        let value: Vec<Value> = value.into_iter().collect();
        let hears = |views: &Views, on: &On| {
            let tale = &views.view(on.view).tale;
            on.when == When::Sent && tale.text(on.line as usize, on_sent::EVENT) == effect
        };
        self.views.hears_of(hears, &value, false);
        self.run_ons(out);
    }

    /// A scroll crossed one of its `on scroll.past` marks, or goes the other way.
    pub(super) fn passed(&mut self, out: &mut impl Outside, node: Id, which: u16, past: bool) {
        let on_idx = self
            .views
            .scroll_marks
            .iter()
            .find(|it| it.0 == node)
            .and_then(|it| it.1.get(usize::from(which)).copied());
        let Some(on_idx) = on_idx else { return };
        if let Some(on) = self.views.ons[on_idx as usize].as_mut() {
            on.past = past;
            if on.waits.len() < MOST_WAITING {
                // `turned` says whether it goes up, and at the top it always does.
                let gives = past != (on.when == When::Turned);
                on.waits.push(vec![Value::Bool(gives)]);
            }
        }
        self.run_ons(out);
    }

    /// A finger on a part that follows it.
    pub(super) fn dragged(
        &mut self,
        out: &mut impl Outside,
        node: Id,
        state: DragState,
        by: [f32; 2],
        speed: [f32; 2],
        from: [f32; 2],
    ) {
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let unit = f64::from(tree.unit()).max(f64::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or_default();
        let drags = self.views.dragged(tree, node);
        let rests = drags.iter().any(|it| !it.rests.is_empty());
        // Back to where it began, when something else took the finger. What rests somewhere tells its place after that.
        let by = match state {
            DragState::TakenAway if !rests => [0.0; 2],
            _ => by.map(|it| f64::from(it) / unit),
        };
        let from_units = from.map(|it| {
            let value = f64::from(it) / unit;
            if value.is_finite() {
                value.clamp(-1e6, 1e6)
            } else {
                0.0
            }
        });
        let speed_units = if state == DragState::Ends {
            speed.map(|it| {
                let value = f64::from(it) / unit;
                if value.is_finite() {
                    value.clamp(-MOST_SPEED, MOST_SPEED)
                } else {
                    0.0
                }
            })
        } else {
            [0.0; 2]
        };
        // A part without a size can't be dragged, and nothing should be divided by 0.
        let [width, height] = size.map(|it| f64::from(it.max(1)) / unit);
        let had = self.views.slid.filter(|it| it.node == node);
        let mut way = had.and_then(|it| it.way);
        let begins = way.is_none();
        if begins {
            let mut ways = drags.iter().map(|it| it.way);
            let first = ways.next();
            way = match first {
                Some(way) if ways.all(|it| it == way) => first,
                _ if by == [0.0; 2] => None,
                _ if by[1].abs() > by[0].abs() => Some(Axis::Down),
                _ => Some(Axis::Across),
            };
        }
        let prev = had.map_or([0.0; 2], |it| it.by);
        let ends = matches!(state, DragState::Ends | DragState::TakenAway);
        self.views.slid = (!ends).then_some(Slid { node, by, way });
        if ends {
            self.views.drag_end = Some((node, from_units, speed_units));
        }
        let Some(chosen) = way else { return };
        for drag in drags
            .into_iter()
            .filter(|it| it.way == chosen || it.way == Axis::Both)
        {
            let ([x, y], far) = drag.way.project(by);
            let ([speed_x, speed_y], _) = drag.way.project(speed_units);
            let (old, _) = drag.way.project(prev);
            let moved = old != [x, y];
            let live_record = Value::Record(
                [x, y, width, height, from_units[0], from_units[1], 0.0, 0.0]
                    .map(Value::Num)
                    .to_vec(),
            );
            let live_value = [live_record, Value::Num(far)];
            if begins {
                self.tell_drag(out, &drag, 0, &live_value);
            }
            if moved {
                self.tell_drag(out, &drag, MOVED, &live_value);
            }
            if ends && drag.rests.is_empty() {
                let end_record = Value::Record(
                    [
                        x,
                        y,
                        width,
                        height,
                        from_units[0],
                        from_units[1],
                        speed_x,
                        speed_y,
                    ]
                    .map(Value::Num)
                    .to_vec(),
                );
                let end_value = [end_record, Value::Num(far)];
                self.tell_drag(out, &drag, ENDED, &end_value);
            }
        }
    }

    /// The part has gone to one of its places, which is the end of the drag.
    pub(super) fn drag_rested(&mut self, out: &mut impl Outside, node: Id, place: u16) {
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let unit = f64::from(tree.unit()).max(f64::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or_default();
        let [width, height] = size.map(|it| f64::from(it.max(1)) / unit);
        let (from, speed) = self
            .views
            .drag_end
            .filter(|it| it.0 == node)
            .map_or(([0.0; 2], [0.0; 2]), |it| (it.1, it.2));
        for drag in self.views.dragged(tree, node) {
            let Some(&at) = drag.rests.get(usize::from(place)) else {
                continue;
            };
            if !self.views.let_go.contains(&node) {
                self.views.let_go.push(node);
            }
            let [x, y] = drag.way.rested(at);
            let ([speed_x, speed_y], _) = drag.way.project(speed);
            let record = Value::Record(
                [x, y, width, height, from[0], from[1], speed_x, speed_y]
                    .map(Value::Num)
                    .to_vec(),
            );
            self.tell_drag(out, &drag, ENDED, &[record, Value::Num(at)]);
        }
    }

    /// A part whose script says where it is goes there again, once every block that hears the end of its drag is over.
    pub(super) fn settle_drags(&mut self) {
        let mut let_go = std::mem::take(&mut self.views.let_go);
        let_go.retain(|&node| {
            let tree = self.views.tree.as_ref().expect("it's there between frames");
            let drags = self.views.dragged(tree, node);
            let runs = |task: u64| self.tasks.iter().any(|it| it.number == task);
            let hears = |on: &&On| {
                let (tale, line) = (&self.views.view(on.view).tale, on.line as usize);
                on.when == When::Drag
                    && tale.int(line, on_drag::WHICH) == ENDED
                    && drags.iter().any(|it| {
                        (it.view, it.number) == (on.view, tale.int(line, on_drag::NUMBER))
                    })
            };
            let mut ons = self.views.ons.iter().flatten().filter(hears);
            if ons.any(|on| runs(on.task) || !on.waits.is_empty()) {
                return true;
            }
            let of_node = self.views.hears.iter().filter(|it| it.0 == node);
            let mut lines = of_node.filter(|it| self.views.means_of(it.1, it.2) == Means::Drag);
            let at = lines.find_map(|it| self.views.wants_in(tree, node, it.1, it.2));
            let tree = self.views.tree.as_mut().expect("it's there between frames");
            if let (Some(at), Some(rest)) = (at, tree.rest(node)) {
                let rest = Rest {
                    places: rest.places.clone(),
                    tick: rest.tick,
                    settle: rest.settle,
                    at,
                };
                let _ = tree.set_places(node, Some(rest));
            }
            false
        });
        self.views.let_go = let_go;
    }

    /// The renderer has moved the part all the way to its place.
    pub(super) fn arrived(&mut self, out: &mut impl Outside, node: Id) {
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let unit = f64::from(tree.unit()).max(f64::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or_default();
        let [width, height] = size.map(|it| f64::from(it.max(1)) / unit);
        let place = tree.rest(node).map_or(0, |it| it.at);
        let from = self
            .views
            .drag_end
            .filter(|it| it.0 == node)
            .map_or([0.0; 2], |it| it.1);
        for drag in self.views.dragged(tree, node) {
            // One without places is back where it began.
            let at = drag.rests.get(place).copied().unwrap_or(0.0);
            let [x, y] = drag.way.rested(at);
            let record = Value::Record(
                [x, y, width, height, from[0], from[1], 0.0, 0.0]
                    .map(Value::Num)
                    .to_vec(),
            );
            self.tell_drag(out, &drag, RESTED, &[record, Value::Num(at)]);
        }
    }

    fn tell_drag(&mut self, out: &mut impl Outside, drag: &Dragged, which: i64, value: &[Value]) {
        let hears = |views: &Views, on: &On| {
            let (tale, line) = (&views.view(on.view).tale, on.line as usize);
            on.view == drag.view
                && on.when == When::Drag
                && tale.int(line, on_drag::NUMBER) == drag.number
                && tale.int(line, on_drag::WHICH) == which
        };
        self.views.hears_of(hears, value, which == MOVED);
        self.run_ons(out);
    }
}

impl Views {
    /// The way of the `drag` in this line: 0 across, 1 down, 2 both.
    pub(super) fn way(&self, v: u32, line: u32) -> i64 {
        self.view(v).tale.int(line as usize, drag::WAY)
    }

    pub(super) fn axis(&self, v: u32, line: u32) -> Axis {
        Axis::from_way(self.way(v, line))
    }

    /// The places where its part can rest: `(is_part, value)` in script order. Ignored for `.Both`.
    pub(super) fn rest_stops(&self, v: u32, line: u32) -> Vec<(bool, f64)> {
        if self.axis(v, line) == Axis::Both {
            return Vec::new();
        }
        let tale = &self.view(v).tale;
        let mut pairs = tale.nums(line as usize, drag::STOPS);
        let mut stops = Vec::new();
        while let (Some(kind), Some(value)) = (pairs.next(), pairs.next()) {
            stops.push((kind != 0.0, value));
        }
        if !stops.is_empty() {
            return stops;
        }
        tale.nums(line as usize, drag::REST)
            .map(|at| (false, at))
            .collect()
    }

    /// The places where its part can rest, in units, using the node's current size for `.Part(..)`.
    pub(super) fn rests_in(&self, tree: &Tree, node: Id, v: u32, line: u32) -> Vec<f64> {
        let stops = self.rest_stops(v, line);
        if stops.is_empty() {
            return Vec::new();
        }
        let unit = f64::from(tree.unit()).max(f64::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or_default();
        let axis = usize::from(self.axis(v, line) == Axis::Down);
        let span = f64::from(size[axis]) / unit;
        stops
            .into_iter()
            .map(|(is_part, value)| if is_part { value * span } else { value })
            .collect()
    }

    /// The target `place:` in units, if the script set a finite one.
    pub(super) fn want_place(&self, v: u32, line: u32) -> Option<f64> {
        let tale = &self.view(v).tale;
        if !tale.is_true(line as usize, drag::PLACED) {
            return None;
        }
        let target = tale.num(line as usize, drag::PLACE);
        target.is_finite().then_some(target)
    }

    /// Which of these places the script says, if it does: the index of the closest place in `rest`.
    pub(super) fn wants_in(&self, tree: &Tree, node: Id, v: u32, line: u32) -> Option<usize> {
        let target = self.want_place(v, line)?;
        closest_rest(&self.rests_in(tree, node, v, line), target)
    }

    pub(super) fn rest_options(&self, tree: &mut Tree, v: u32, line: u32) -> (bool, u16) {
        let tale = &self.view(v).tale;
        let settle = super::tree::settle_motion(tree, tale, line as usize, drag::SETTLE);
        (tale.is_true(line as usize, drag::TICK), settle)
    }

    pub(super) fn is_drag(&self, v: u32, line: u32, number: u32) -> bool {
        self.view(v).tale.int(line as usize, drag::NUMBER) == i64::from(number)
    }
}

fn closest_rest(rests: &[f64], target: f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (at, &place) in rests.iter().enumerate() {
        let gap = (place - target).abs();
        if best.is_none_or(|(_, was)| gap < was) {
            best = Some((at, gap));
        }
    }
    best.map(|(at, _)| at)
}
