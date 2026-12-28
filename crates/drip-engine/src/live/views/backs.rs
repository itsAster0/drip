//! The phone's back: what lies over the screen closes first, then the innermost `on back` runs, and without one the page closes.

use super::super::{Live, Outside};
use super::ons::When;
use super::*;
use drip_code::border::Interpreter;
use drip_code::needs::without_marks;
use drip_code::views::Draws;

/// Where the name of the start of an `on back` is in its line.
const START: usize = 1;

/// The last press of back, until its `on back` is over.
#[derive(Default)]
pub(super) struct Press {
    /// The `on back`s that it asked already. After a bug in one of them, the press goes on as if that weren't there.
    asked: Vec<u32>,
    /// The run of the last of them, and the screen that it's on.
    task: u64,
    screen: u64,
    failed: bool,
}

impl Views {
    /// Where this part stands, from the screen in: each part around it and at last its own place. Something with parts inside it is larger
    /// than a line next to it, so the largest one is the innermost, or else the last one.
    fn way_in(&self, mut v: u32, mut at: usize) -> Vec<(bool, usize)> {
        let mut way = vec![(false, at)];
        loop {
            let view = self.view(v);
            let around = (0..at)
                .rev()
                .filter(|&it| view.parts[it].end as usize > at)
                .map(|it| (true, it));
            way.extend(around);
            if view.parent == NONE {
                break;
            }
            let mut told = (0..).zip(&self.view(view.parent).parts);
            let place = told.find_map(|(at, it)| match it.means {
                Means::View if it.of == v => Some((at, 0)),
                Means::List if it.of != NONE => {
                    let rows = self.rows(it.of);
                    let row = (0..rows.len()).find(|&row| rows.view(row) == v)?;
                    Some((at, row))
                }
                _ => None,
            });
            let Some((place, row)) = place else { break };
            way.push((true, row));
            way.push((true, place));
            (v, at) = (view.parent, place);
        }
        way.reverse();
        way
    }

    /// Whether back reaches this part: it's on the open screen, in what lies over that if something does, and on the page of a pager
    /// that can be seen.
    fn back_reaches(&self, v: u32, at: usize, over: Option<Id>) -> bool {
        let Some(tree) = &self.tree else { return false };
        let mut inside = over.is_none();
        let mut node = self.tapped(v, at);
        // It's on a page that isn't there now, or in a row that was scrolled away.
        if node == NONE {
            return false;
        }
        while node != NONE {
            inside |= over == Some(node);
            let Some(parent) = tree.parent(node) else {
                break;
            };
            if self.paged.iter().any(|it| it.0 == parent)
                && let Some(rest) = tree.rest(parent)
                && tree.kids(parent).get(rest.at) != Some(&node)
            {
                return false;
            }
            node = parent;
        }
        inside
    }

    /// The `on back` that a press runs now, without those that it asked already.
    fn hears_back(&self, asked: &[u32]) -> Option<u32> {
        let top = self.screens.last()?.number;
        let over = self.on_top();
        let mut best: Option<(Vec<(bool, usize)>, u32)> = None;
        for (number, on) in (0..).zip(&self.ons) {
            let Some(on) = on else { continue };
            if on.when != When::Back || asked.contains(&number) || self.screen_of(on.view) != top {
                continue;
            }
            let mut parts = self.view(on.view).parts.iter();
            let at = parts.position(|it| it.means == Means::On(When::Back) && it.of == number);
            let Some(at) = at.filter(|&at| self.back_reaches(on.view, at, over)) else {
                continue;
            };
            let way = self.way_in(on.view, at);
            if best.as_ref().is_none_or(|it| it.0 < way) {
                best = Some((way, number));
            }
        }
        best.map(|it| it.1)
    }

    /// Whether some `on back` would run now.
    pub(super) fn has_on_back(&self) -> bool {
        self.hears_back(&[]).is_some()
    }

    /// Whether the app does something with the phone's back. Else Android leaves the app, and shows that while the finger still moves.
    pub(super) fn takes_back(&self) -> bool {
        let Some(top) = self.screens.last() else {
            return false;
        };
        self.screens.len() > 1
            || top.call.is_some()
            || self.on_top().is_some()
            || self.has_on_back()
    }

    /// A task ended with a bug.
    pub(in super::super) fn bug_in(&mut self, task: u64) {
        self.press.failed |= task != 0 && self.press.task == task;
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// The user pressed back, or went through with the gesture.
    pub(super) fn press_back(&mut self, out: &mut impl Outside) {
        self.views.press = Press::default();
        self.goes_back(out);
        self.settle(out);
        self.back_again(out);
    }

    /// The `on back` of the last press had a bug. The user must get out, so the press goes on to what it would have done without it.
    /// Each frame asks, because the bug can come after a pause.
    pub(super) fn back_again(&mut self, out: &mut impl Outside) {
        while std::mem::take(&mut self.views.press.failed) {
            // Meanwhile the user can be somewhere else, where nobody pressed anything.
            let top = self.views.screens.last().map(|it| it.number);
            if top == Some(self.views.press.screen) {
                self.goes_back(out);
                self.settle(out);
            }
        }
    }

    fn goes_back(&mut self, out: &mut impl Outside) {
        while let Some(number) = self.views.hears_back(&self.views.press.asked) {
            self.views.press.asked.push(number);
            let on = self.views.ons[number as usize].as_ref();
            let on = on.expect("it was just found");
            let (place, last) = ((on.view, on.line), on.task());
            // One that hangs can't hold the user either.
            if self.tasks.iter().any(|it| it.number == last) {
                continue;
            }
            let tale = &self.views.view(place.0).tale;
            let start = without_marks(tale.text(place.1 as usize, START)).to_owned();
            // It can end before the call is over.
            (self.views.press.task, self.views.press.screen) =
                (self.next, self.views.screen_of(place.0));
            // The page stays, so nobody needs the one below.
            self.views.peeks = None;
            #[cfg(feature = "slow")]
            {
                self.last_on = Some(("back", self.name_of_view(place.0)));
            }
            let task = self.call_at(out, place, 0, &start, Vec::new(), false);
            let Some(task) = task else { continue };
            if let Some(on) = &mut self.views.ons[number as usize] {
                on.ran(task);
            }
            return;
        }
        match self.views.on_top() {
            Some(node) => self.call_part(out, node, 0),
            None => self.go_back(out, 0, None),
        }
    }
}
