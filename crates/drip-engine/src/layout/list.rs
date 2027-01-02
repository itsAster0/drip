//! A scroll that only holds the rows that can be seen. Nobody knows how long a row is before it was laid out, so the others
//! count with a guess. When a guess above the visible part turns out wrong, everything there moves together with the
//! scroll, and the user sees nothing of it.

use super::solve::{X, Y};
use super::{
    Along, Changes, Follow, Id, Kind, Measure, Mistake, Refused, Size, Tree, Values, slot,
};
use std::ops::Range;

/// The most rows at once, also when a script makes rows without a height.
const MOST_ROWS: usize = 1000;

pub struct List {
    scroll: Id,
    /// It's in another scroll than before, which the renderer has to bring to the same place.
    begins: bool,
    pub(super) axis: usize,
    /// The length of each row in pixels, known or guessed.
    lengths: Vec<i32>,
    guess: i32,
    /// The first rows that were laid out gave the guess. It stays, so that the others don't move all the time.
    guessed_well: bool,
    /// All of `lengths` together.
    total: i64,
    /// The rows in the tree, from `first` on. New ones between them are `None` until `update`.
    rows: Vec<Option<Id>>,
    first: usize,
    /// The lengths of the rows before `first` together.
    before: i64,
    /// The length of the scroll at the last layout.
    view: i64,
    /// How far the user has scrolled, from the start.
    pub(super) at: i64,
    /// How much `at` changed without the user.
    shift: i64,
    /// The shift sent to `tree.shift` in the last `update`, so active seeks stay in sync with `carried`.
    last_shift: i64,
    /// How far the events since the last `update` moved it. Forward is more than 0. An engine that is behind takes several at once, and then
    /// the page goes on just as far until the next rows are shown.
    pub(super) speed: i64,
    /// `update` has used the speed, so the next event begins to count anew.
    used: bool,
    /// Which rows stay at the top while those after them pass, in order.
    stays: Vec<usize>,
    /// The last of these before `first`. It is a child of the scroll like the others, and comes before them.
    pinned: Option<(usize, Id)>,
    /// Rows on their way to another place, in order. They aren't in the scroll until `update`.
    lifted: Vec<(usize, Id)>,
}

impl List {
    /// `scroll` has no children yet, and gets them only from here. It can't be as large as its rows, so it needs a size
    /// that comes from around it. The list ends with it. `guess` is the length of a row in pixels.
    pub fn new(tree: &Tree, scroll: Id, count: usize, guess: i32) -> Result<List, Refused> {
        let n = tree.known_scroll(scroll)?;
        let guess = guess.max(1);
        Ok(List {
            scroll,
            begins: false,
            axis: if tree.nodes[n].kind == Some(Kind::Scroll { across: true }) {
                X
            } else {
                Y
            },
            lengths: vec![guess; count],
            guess,
            guessed_well: false,
            total: i64::from(guess) * count as i64,
            rows: Vec::new(),
            first: 0,
            before: 0,
            view: 0,
            at: 0,
            shift: 0,
            last_shift: 0,
            speed: 0,
            used: false,
            stays: Vec::new(),
            pinned: None,
            lifted: Vec::new(),
        })
    }

    /// The tree lost the scroll with its rows. The place and all that is known about the rows stay, for `begin_in`.
    pub fn leave(&mut self) {
        self.rows.clear();
        self.lifted.clear();
        self.pinned = None;
        (self.first, self.before) = (0, 0);
    }

    /// Goes on in another scroll, which has no children yet. The next `update` brings it to the same place.
    pub fn begin_in(&mut self, scroll: Id) {
        self.scroll = scroll;
        self.begins = true;
    }

    /// The rows in the tree after `update`.
    pub fn made(&self) -> Range<usize> {
        self.first..self.first + self.rows.len()
    }

    /// Says which rows stay at the top of the list until the next one of them comes, in order. Only for a list that goes down. Call
    /// `update` after it.
    pub fn set_stays(&mut self, rows: &[usize]) {
        if self.axis == Y && self.stays != rows {
            self.stays = rows.to_vec();
        }
    }

    /// The node of a row, when it is in the tree.
    pub fn row(&self, row: usize) -> Option<Id> {
        if let Some((_, id)) = self.pinned.filter(|it| it.0 == row) {
            return Some(id);
        }
        *self.rows.get(row.checked_sub(self.first)?)?
    }

    /// `Event::Scrolled`. Call `update` after it.
    pub fn scrolled(&mut self, tree: &Tree, to: [i32; 2]) {
        let was = self.at;
        self.at = i64::from(to[self.axis]);
        if self.axis == X && tree.right_to_left {
            self.at = i64::from(tree.paint[slot(self.scroll)].furthest) - self.at;
        }
        if std::mem::take(&mut self.used) {
            self.speed = 0;
        }
        self.speed += self.at - was;
    }

    /// `count` new rows before the one that is at `row` now. Call `update` after it.
    pub fn insert(&mut self, tree: &mut Tree, row: usize, count: usize) {
        let row = row.min(self.lengths.len());
        self.unpin(tree);
        let gap = tree.gap(slot(self.scroll)) as i64;
        let added = i64::from(self.guess) * count as i64;
        // At the very start, new rows come into sight.
        if self.at > 0 && row <= self.visible(tree).0 {
            self.move_by(added + gap * count as i64);
        }
        self.lengths
            .splice(row..row, std::iter::repeat_n(self.guess, count));
        self.total += added;
        if row < self.first || row == self.first && self.at > 0 {
            self.first += count;
            self.before += added;
        } else if row < self.made().end {
            // Behind so many new ones, the others can't be seen any more.
            if count > MOST_ROWS {
                self.keep(tree, self.first..row);
            } else {
                let at = row - self.first;
                self.rows.splice(at..at, std::iter::repeat_n(None, count));
            }
        }
    }

    /// Takes a row that is in the tree out of its place, to give it another one with [`put`](Self::put). What is in it stays as it is.
    pub fn lift(&mut self, tree: &mut Tree, row: usize) -> Option<Id> {
        let id = self.rows.get_mut(row.checked_sub(self.first)?)?.take()?;
        tree.unlink(id);
        Some(id)
    }

    /// The rows that were lifted, each at the place where it is after all other changes, in order. `update` takes them in, and removes
    /// those that nobody can see there.
    pub fn put(&mut self, lifted: Vec<(usize, Id)>) {
        self.lifted = lifted;
    }

    /// Takes out rows. Call `update` after it.
    pub fn remove(&mut self, tree: &mut Tree, rows: Range<usize>) {
        let end = rows.end.min(self.lengths.len());
        let rows = rows.start.min(end)..end;
        self.unpin(tree);
        let gap = tree.gap(slot(self.scroll)) as i64;
        let (visible, start) = self.visible(tree);
        let length = |range: Range<usize>, list: &List| -> i64 {
            list.lengths[range]
                .iter()
                .map(|&length| i64::from(length))
                .sum()
        };
        if rows.contains(&visible) {
            // The next one takes its place at the edge.
            let above = length(rows.start..visible, self) + gap * (visible - rows.start) as i64;
            self.move_by(start - above - (self.at - self.pad(tree)).max(0));
        } else if rows.end <= visible {
            self.move_by(-length(rows.clone(), self) - gap * rows.len() as i64);
        }
        let made = self.made();
        self.total -= length(rows.clone(), self);
        self.before -= length(rows.start.min(made.start)..rows.end.min(made.start), self);
        let from = rows.start.clamp(made.start, made.end) - made.start;
        let to = rows.end.clamp(made.start, made.end) - made.start;
        take_out(tree, self.rows.drain(from..to));
        self.first -= rows.end.min(made.start) - rows.start.min(made.start);
        self.lengths.drain(rows);
    }

    /// Makes the rows that can be seen, and half as many again on each side so that scrolling has something to show. In a fast fling there
    /// are more on the side it goes to, because a slow phone shows them only two or three frames later.
    /// Removes the others. `make` fills the new column of a row. Call it after `scrolled`, `insert`, `remove`, and before
    /// each `present`, because the size of the scroll or of a row can have changed.
    pub fn update(
        &mut self,
        tree: &mut Tree,
        make: &mut dyn FnMut(&mut Tree, usize, Id),
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        self.used = true;
        if self.rows.is_empty() {
            // Inside something that is only as large as it needs, there would be no place for a first row.
            self.set_rest(tree);
        }
        tree.layout(measure)?;
        self.learn(tree, self.anchor(tree));
        let wanted = self.wanted(tree);
        self.keep(tree, wanted);
        // Rows can turn out shorter than the guess, and then there is room for more. No row goes in here, so it ends.
        loop {
            let wanted = self.wanted(tree);
            let made = self.made();
            let more = if made.is_empty() {
                wanted
            } else {
                wanted.start.min(made.start)..wanted.end.max(made.end)
            };
            let complete = more == made && !self.rows.contains(&None);
            if complete || more.is_empty() || more.len() > 2 * MOST_ROWS {
                break;
            }
            let anchor = self.anchor(tree);
            self.before = self.start_of(more.start);
            self.first = more.start;
            if made.is_empty() {
                self.rows = vec![None; more.len()];
            } else {
                self.rows
                    .splice(0..0, std::iter::repeat_n(None, made.start - more.start));
                self.rows.resize(more.len(), None);
            }
            for (i, row) in more.enumerate() {
                if self.rows[i].is_none() {
                    let place = i + usize::from(self.pinned.is_some());
                    let (id, new) = self.column_of(tree, row, place);
                    self.rows[i] = Some(id);
                    if new {
                        make(tree, row, id);
                    }
                }
            }
            self.set_rest(tree);
            tree.layout(measure)?;
            self.learn(tree, anchor);
        }
        let wanted = self.wanted(tree);
        self.keep(tree, wanted);
        if !self.stays.is_empty() || self.pinned.is_some() {
            self.pin(tree, make, measure)?;
        }
        take_out(tree, self.lifted.drain(..).map(|it| Some(it.1)));
        self.set_rest(tree);
        self.last_shift = 0;
        if self.shift != 0 {
            let sent = std::mem::take(&mut self.shift).clamp(-1 << 30, 1 << 30);
            self.last_shift = sent;
            tree.shift(self.scroll, self.axis, sent as i32);
        }
        if std::mem::take(&mut self.begins) {
            let mut to = [0; 2];
            to[self.axis] = self.at.clamp(0, i64::from(i32::MAX)) as i32;
            tree.scroll_to(self.scroll, to, false)
                .expect("it's a scroll");
        }
        tree.layout(measure)?;
        self.follow(tree);
        Ok(())
    }

    /// The column of a row, and whether it's new and empty. One that was lifted goes there with all that is in it.
    fn column_of(&mut self, tree: &mut Tree, row: usize, place: usize) -> (Id, bool) {
        if let Ok(at) = self.lifted.binary_search_by_key(&row, |it| it.0) {
            let (_, id) = self.lifted.remove(at);
            tree.insert(self.scroll, place, id)
                .expect("it was in the same scroll");
            return (id, false);
        }
        let id = tree.add(Kind::Column);
        let mut values = Values::default();
        values.size[1 - self.axis] = Size::Fill(1.0);
        tree.set_values(id, values).expect("it was just made");
        tree.insert(self.scroll, place, id)
            .expect("a scroll has room for rows");
        (id, true)
    }

    fn unpin(&mut self, tree: &mut Tree) {
        if let Some((_, id)) = self.pinned.take() {
            tree.remove(id).expect("the list made it");
        }
    }

    /// Keeps the row that stays above the first one in the tree. With it, and those between the others, the renderer has all that it needs to
    /// go through the rows that are there.
    fn pin(
        &mut self,
        tree: &mut Tree,
        make: &mut dyn FnMut(&mut Tree, usize, Id),
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        let after = self.stays.partition_point(|&row| row < self.first);
        let last = self.lengths.len().min(self.first);
        let row = self.stays[..after].last().copied();
        let row = row.filter(|&row| row < last && !self.rows.is_empty());
        if row != self.pinned.map(|it| it.0) {
            self.unpin(tree);
            if let Some(row) = row {
                let (id, new) = self.column_of(tree, row, 0);
                self.pinned = Some((row, id));
                if new {
                    make(tree, row, id);
                }
                self.set_rest(tree);
                tree.layout(measure)?;
                let more = self.learn_pinned(tree);
                self.move_by(more);
            }
        }
        Ok(())
    }

    /// Takes over the length of the pinned row, which can be only a guess so far. Gives how much longer it is.
    fn learn_pinned(&mut self, tree: &Tree) -> i64 {
        let Some((row, id)) = self.pinned else {
            return 0;
        };
        let length = tree.nodes[slot(id)].size[self.axis].max(0);
        let more = i64::from(length - self.lengths[row]);
        self.lengths[row] = length;
        self.total += more;
        self.before += more;
        more
    }

    /// Gives each row that stays its way: from its own place on it moves with the scroll, until the next one pushes it away.
    fn follow(&mut self, tree: &mut Tree) {
        let made = self.made();
        for (row, id) in made.clone().zip(&self.rows) {
            let Some(id) = *id else { continue };
            // It was one of them before the items changed.
            if tree.paint[slot(id)].moves.is_some() && self.stays.binary_search(&row).is_err() {
                tree.set_follows(id, Vec::new())
                    .expect("a row holds others");
            }
        }
        let from = self.stays.partition_point(|&row| row < made.start);
        let to = self.stays.partition_point(|&row| row < made.end);
        let (pad, gap) = (self.pad(tree), tree.gap(slot(self.scroll)) as i64);
        let start = |row: usize| pad + self.start_of(row) + gap * row as i64;
        let end = pad + self.total + gap * self.lengths.len() as i64;
        let mut left = self.stays[from..to].iter().copied().peekable();
        let pinned = self.pinned.map(|it| it.0);
        let mut now = pinned.or_else(|| left.next());
        while let Some(row) = now {
            now = left.next();
            let id = self.row(row).expect("it's in the tree");
            let own = start(row);
            // Where the next one begins is only a guess before it's made. Nobody can see it then, so it pushes nothing away.
            let last = now.map_or(end, start) - i64::from(self.lengths[row]);
            let last = last.max(own);
            let laid = i64::from(tree.nodes[slot(id)].at[Y]);
            let follow = Follow {
                what: Changes::Down,
                along: Along::Scroll(self.scroll),
                again: false,
                points: vec![
                    [own as f32, (own - laid) as f32],
                    [last as f32, (last - laid) as f32],
                ],
            };
            tree.set_follows(id, vec![follow])
                .expect("a row holds others");
        }
    }

    fn pad(&self, tree: &Tree) -> i64 {
        tree.pads(slot(self.scroll), self.axis)[0] as i64
    }

    fn move_by(&mut self, by: i64) {
        self.at += by;
        self.shift += by;
    }

    /// The lengths of all rows before this one together. Walks from the first one in the tree, which is close
    /// except after a long jump.
    fn start_of(&self, row: usize) -> i64 {
        let sum = |range: Range<usize>| -> i64 {
            self.lengths[range]
                .iter()
                .map(|&length| i64::from(length))
                .sum()
        };
        if row < self.first {
            self.before - sum(row..self.first)
        } else {
            self.before + sum(self.first..row)
        }
    }

    /// The row at a place, or the closest one, and where it starts. Both count from the start of the first row.
    fn row_at(&self, place: i64, gap: i64) -> (usize, i64) {
        let mut row = self.first.min(self.lengths.len());
        let mut start = self.before + gap * row as i64;
        while row > 0 && (start > place || row == self.lengths.len()) {
            row -= 1;
            start -= i64::from(self.lengths[row]) + gap;
        }
        while row + 1 < self.lengths.len() && start + i64::from(self.lengths[row]) + gap <= place {
            start += i64::from(self.lengths[row]) + gap;
            row += 1;
        }
        (row, start)
    }

    /// The first row that can be seen, and where it starts.
    fn visible(&self, tree: &Tree) -> (usize, i64) {
        self.row_at(self.at - self.pad(tree), tree.gap(slot(self.scroll)) as i64)
    }

    /// The shift sent to `tree.shift` during the last `update`.
    pub fn last_shift(&self) -> i64 {
        self.last_shift
    }

    pub fn at(&self) -> i64 {
        self.at
    }

    pub fn speed(&self) -> i64 {
        self.speed
    }

    pub fn axis(&self) -> usize {
        self.axis
    }

    /// Jumps `list.at` directly before a synchronous `update` (for `scroll.show` on first draw or with "Remove animations").
    pub fn jump_to(&mut self, goal: i64) {
        self.at = goal.max(0);
        self.speed = 0;
        self.shift = 0;
    }

    /// Logical scroll coordinates `[x, y]` for `goal` along this list's axis.
    pub fn offset_to_xy(&self, goal: i64) -> [i32; 2] {
        let mut to = [0; 2];
        to[self.axis] = goal.clamp(0, i64::from(super::FAR)) as i32;
        to
    }

    /// Finds which built row in this list contains `node`.
    pub fn row_of_node(&self, tree: &Tree, mut node: Id) -> Option<usize> {
        loop {
            let parent = tree.parent(node)?;
            if parent == self.scroll {
                if let Some((row, id)) = self.pinned
                    && id == node
                {
                    return Some(row);
                }
                let at = self.rows.iter().position(|it| *it == Some(node))?;
                return Some(self.first + at);
            }
            node = parent;
        }
    }

    /// Target logical scroll offset to place `row` (or `sub = Some((rel_start, rel_len))` within `row`) at `at` (`0` Start, `1` Center, `2` End) with `inset` units of edge clearance.
    pub fn target_for(
        &self,
        tree: &Tree,
        row: usize,
        at: u8,
        sub: Option<(i64, i64)>,
        inset: f64,
    ) -> Option<i64> {
        let count = self.lengths.len();
        if row >= count {
            return None;
        }
        let n = slot(self.scroll);
        let pads = tree.pads(n, self.axis);
        let gap = tree.gap(n) as i64;
        let view = if self.view > 0 {
            self.view
        } else {
            i64::from(tree.nodes[n].size[self.axis]).max(0)
        };
        let all = self.total + gap * (count as i64 - 1) + (pads[0] + pads[1]) as i64;
        let max_scroll = (all - view).max(0);
        let mut start = pads[0] as i64 + self.start_of(row) + gap * row as i64;
        let mut len = i64::from(self.lengths[row]);
        if let Some((rel_start, rel_len)) = sub {
            start += rel_start;
            len = rel_len;
        }
        let sticky = if self.axis == Y
            && !self.stays.is_empty()
            && self.stays.binary_search(&row).is_err()
        {
            let before = self.stays.partition_point(|&s| s < row);
            self.stays[..before]
                .last()
                .map_or(0, |&s| i64::from(self.lengths[s]))
        } else {
            0
        };
        let inset_px = tree.inset_px(inset);
        let vis_start = pads[0] as i64 + sticky + inset_px;
        let vis_end = (view - pads[1] as i64 - inset_px).max(vis_start);
        let goal = match at {
            1 => start + len / 2 - (vis_start + (vis_end - vis_start) / 2),
            2 => start + len - vis_end,
            _ => start - vis_start,
        };
        Some(goal.clamp(0, max_scroll))
    }

    /// The first row that can be seen, and how much of it is scrolled away, in thousandths. A length in pixels would be another one with
    /// other letters.
    pub fn top(&self, tree: &Tree) -> Option<(usize, u16)> {
        let (row, start) = self.visible(tree);
        let length = i64::from(*self.lengths.get(row)?).max(1);
        let away = (self.at - self.pad(tree) - start).clamp(0, length);
        Some((row, (away * 1000 / length) as u16))
    }

    /// Where the renderer has to be for this row to be at the top, as `Event::Scrolled` says it.
    pub fn scroll_for(&self, tree: &Tree, (row, away): (usize, u16)) -> [i32; 2] {
        let row = row.min(self.lengths.len().saturating_sub(1));
        let length = i64::from(self.lengths.get(row).copied().unwrap_or(0));
        let gap = tree.gap(slot(self.scroll)) as i64;
        let start = self.start_of(row) + gap * row as i64;
        let mut at = self.pad(tree) + start + length * i64::from(away.min(1000)) / 1000;
        if row == 0 && away == 0 {
            at = 0;
        }
        if self.axis == X && tree.right_to_left {
            at = i64::from(tree.paint[slot(self.scroll)].furthest) - at;
        }
        let mut to = [0; 2];
        to[self.axis] = at.clamp(0, i64::from(i32::MAX)) as i32;
        to
    }

    fn wanted(&mut self, tree: &Tree) -> Range<usize> {
        let n = slot(self.scroll);
        let (gap, pads) = (tree.gap(n) as i64, tree.pads(n, self.axis));
        let (view, count) = (self.view, self.lengths.len());
        if count == 0 || view <= 0 {
            return self.first.min(count)..self.first.min(count);
        }
        // It can't stand past the end when rows turn out shorter or go away.
        let all = self.total + gap * (count as i64 - 1) + (pads[0] + pads[1]) as i64;
        self.move_by(self.at.clamp(0, (all - view).max(0)) - self.at);
        let top = self.at - pads[0] as i64;
        let ahead = |speed: i64| (speed * 3).clamp(view / 2, view * 2);
        let (first, _) = self.row_at(top - ahead(-self.speed), gap);
        let (last, _) = self.row_at(top + view + ahead(self.speed), gap);
        // The limit counts from the first one that can be seen, or else it could leave out exactly those.
        let first = first.max(self.row_at(top, gap).0.saturating_sub(MOST_ROWS / 4));
        first..(last + 1).min(first + MOST_ROWS)
    }

    /// Removes the rows that aren't in `wanted`.
    fn keep(&mut self, tree: &mut Tree, wanted: Range<usize>) {
        let made = self.made();
        if wanted.is_empty() || self.pinned.is_some_and(|it| wanted.contains(&it.0)) {
            self.unpin(tree);
        }
        let start = wanted.start.clamp(made.start, made.end);
        let end = wanted.end.clamp(start, made.end);
        take_out(tree, self.rows.drain(end - made.start..));
        take_out(tree, self.rows.drain(..start - made.start));
        self.before = self.start_of(start);
        self.first = start;
    }

    fn set_rest(&self, tree: &mut Tree) {
        let gap = tree.gap(slot(self.scroll)) as i64;
        let made = self.made();
        let end = self.start_of(made.end);
        let after = self.total - end + gap * (self.lengths.len() - made.end) as i64;
        let mut rest = [self.before + gap * made.start as i64, after];
        if let Some((row, _)) = self.pinned {
            // It takes some of the space before the others.
            rest[0] -= i64::from(self.lengths[row]) + gap;
        }
        if made.is_empty() {
            // One gap less, because there is no row between the two.
            rest = [
                0,
                (self.total + gap * (self.lengths.len() as i64 - 1)).max(0),
            ];
        }
        tree.set_rest(self.scroll, rest);
    }

    /// The first row that the user sees now. One that can be seen but isn't in the tree yet is only a hole.
    fn anchor(&self, tree: &Tree) -> usize {
        let (visible, _) = self.visible(tree);
        if visible < self.made().end {
            visible.max(self.first)
        } else {
            visible
        }
    }

    /// Takes over the lengths from a layout, and keeps `anchor` where it is.
    fn learn(&mut self, tree: &Tree, anchor: usize) {
        self.view = i64::from(tree.nodes[slot(self.scroll)].size[self.axis]);
        if self.rows.is_empty() {
            return;
        }
        let made = self.made();
        let mut moved = 0;
        for (row, id) in made.clone().zip(&self.rows) {
            let Some(id) = *id else { continue };
            let length = tree.nodes[slot(id)].size[self.axis].max(0);
            let more = i64::from(length - self.lengths[row]);
            if row < anchor {
                moved += more;
            } else if row == anchor && more != 0 {
                // What is left of it stays at the same distance. When all of that is gone, the next row comes to the edge.
                let gap = tree.gap(slot(self.scroll)) as i64;
                let start = self.pad(tree) + self.start_of(row) + gap * row as i64;
                let away = self.at + moved - start;
                let was = i64::from(self.lengths[row]);
                moved += if away >= was {
                    more
                } else {
                    (i64::from(length) - away).min(0)
                };
            }
            self.lengths[row] = length;
            self.total += more;
        }
        if !self.guessed_well {
            self.guessed_well = true;
            let known: i64 = self.lengths[made.clone()]
                .iter()
                .map(|&length| i64::from(length))
                .sum();
            let guess = ((known / made.len() as i64) as i32).max(1);
            let more = i64::from(guess - self.guess);
            self.guess = guess;
            self.lengths[..made.start].fill(guess);
            self.lengths[made.end..].fill(guess);
            self.total += more * (self.lengths.len() - made.len()) as i64;
            self.before += more * made.start as i64;
            moved += more * made.start as i64;
        }
        moved += self.learn_pinned(tree);
        self.move_by(moved);
    }
}

fn take_out(tree: &mut Tree, rows: impl Iterator<Item = Option<Id>>) {
    for id in rows.flatten() {
        tree.remove(id).expect("the list made it");
    }
}
