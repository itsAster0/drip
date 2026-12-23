//! The changes from what the renderer has to what the tree says now, as `present` of docs/screen.md.

use super::solve::{X, Y};
use super::wire::{Look, Mistake, Says, Wire, put_short};
use super::{Content, Id, Kind, Measure, NOBODY, Tree, WINDOW};

/// The numbers of the changes in docs/screen.md.
pub(super) mod change {
    pub const MAKE: u8 = 1;
    pub const PUT: u8 = 2;
    pub const DROP: u8 = 3;
    pub const PLACE: u8 = 4;
    pub const LOOK: u8 = 5;
    pub const TEXT: u8 = 6;
    pub const IMAGE: u8 = 7;
    pub const CANVAS: u8 = 8;
    pub const INPUT: u8 = 9;
    pub const SCROLL: u8 = 10;
    pub const SCROLL_TO: u8 = 11;
    pub const HEARS: u8 = 12;
    pub const SAYS: u8 = 13;
    pub const COLORS: u8 = 14;
    pub const MOTIONS: u8 = 15;
    pub const FOCUS: u8 = 16;
    pub const PHONE: u8 = 17;
    pub const SCROLL_BY: u8 = 18;
}

pub(super) const VERSION: u8 = 1;

/// A change with the node it is about.
fn start(out: &mut Vec<u8>, change: u8, n: usize) {
    change.put(out);
    (n as Id).put(out);
}

impl Tree {
    /// Lays out what changed and gives one block for the renderer. It is empty when nothing on the screen changes.
    pub fn present(&mut self, measure: Measure) -> Result<Vec<u8>, Mistake> {
        self.layout(measure)?;
        let mut out = vec![VERSION];
        if self.colors.take_changed() {
            change::COLORS.put(&mut out);
            put_short(&self.colors.now, &mut out);
        }
        if self.motions.take_changed() {
            change::MOTIONS.put(&mut out);
            put_short(&self.motions.now, &mut out);
        }
        // Everything that stays is in its new place before the old ones go. So nothing goes that is still needed.
        let mut left_over = Vec::new();
        self.write(0, 0, [0; 2], &mut left_over, &mut out);
        left_over.append(&mut self.gone);
        for id in left_over {
            self.write_drop(id as usize, &mut out);
        }
        for (id, to, smooth) in std::mem::take(&mut self.scroll_to) {
            let n = id as usize;
            if self.paint[n].made {
                let x = if self.right_to_left {
                    self.paint[n].furthest.saturating_sub(to[X])
                } else {
                    to[X]
                };
                start(&mut out, change::SCROLL_TO, n);
                [x, to[Y]].put(&mut out);
                smooth.put(&mut out);
            }
        }
        if let Some(id) = self.focus.take()
            && self.paint[id as usize].made
        {
            start(&mut out, change::FOCUS, id as usize);
        }
        Ok(if out.len() == 1 { Vec::new() } else { out })
    }

    /// Writes a node and what is inside it. `host` is the closest one around it that the renderer knows, and `from` is
    /// where its parent starts in there.
    fn write(
        &mut self,
        n: usize,
        host: usize,
        from: [i32; 2],
        left_over: &mut Vec<Id>,
        out: &mut Vec<u8>,
    ) {
        let node = &self.nodes[n];
        let mut place = [
            from[X].saturating_add(node.at[X]),
            from[Y].saturating_add(node.at[Y]),
            node.size[X],
            node.size[Y],
        ];
        if !node.stale && node.place == Some(place) {
            return;
        }
        self.visited += 1;
        let shown = self.is_shown(n);
        if shown && n != 0 {
            self.write_place(n, place, out);
            self.write_values(n, out);
        }
        let node = &mut self.nodes[n];
        node.place = Some(place);
        let changed = std::mem::take(&mut node.stale);
        if shown && !changed {
            return;
        }
        let mut host = host;
        if shown {
            host = n;
            place = [0; 4];
            if std::mem::take(&mut self.paint[n].regroup) {
                self.regroup(n, left_over, out);
            }
        }
        let kids = std::mem::take(&mut self.nodes[n].kids);
        for &kid in &kids {
            self.write(kid as usize, host, [place[X], place[Y]], left_over, out);
        }
        self.nodes[n].kids = kids;
    }

    fn write_place(&mut self, n: usize, place: [i32; 4], out: &mut Vec<u8>) {
        let mut place = place;
        if self.nodes[n].kind.is_none() {
            // What a leaf draws is inside its pad. The renderer knows nothing about pads.
            let [start, end] = self.pads(n, X).map(|side| side as i32);
            let [top, bottom] = self.pads(n, Y).map(|side| side as i32);
            place[0] = place[0].saturating_add(if self.right_to_left { end } else { start });
            place[1] = place[1].saturating_add(top);
            place[2] = (place[2] - start - end).max(0);
            place[3] = (place[3] - top - bottom).max(0);
        }
        let paint = &mut self.paint[n];
        if paint.place != Some(place) {
            start(out, change::PLACE, n);
            place.put(out);
            (if paint.fresh { 0 } else { paint.motion }).put(out);
            paint.place = Some(place);
        }
    }

    fn write_values(&mut self, n: usize, out: &mut Vec<u8>) {
        let paint = &mut self.paint[n];
        let fresh = std::mem::take(&mut paint.fresh);
        if paint.content.take_changed() || fresh {
            match &paint.content.now {
                None => {}
                Some(Content::Text(paragraph)) => {
                    start(out, change::TEXT, n);
                    paragraph.put(out);
                }
                Some(Content::Image { source, fit, tint }) => {
                    start(out, change::IMAGE, n);
                    source.put(out);
                    fit.put(out);
                    tint.put(out);
                }
                Some(Content::Canvas(shapes)) => {
                    start(out, change::CANVAS, n);
                    shapes.put(out);
                }
                Some(Content::Input(input)) => {
                    start(out, change::INPUT, n);
                    input.put(out);
                }
                Some(Content::Phone { name, data }) => {
                    start(out, change::PHONE, n);
                    name.put(out);
                    data.put(out);
                }
            }
        }
        if paint.look.take_changed() && !fresh || fresh && paint.look.now.is_some() {
            start(out, change::LOOK, n);
            match &paint.look.now {
                Some(look) => look.put(out),
                None => Look::default().put(out),
            }
            (if fresh { 0 } else { paint.motion }).put(out);
        }
        if paint.hears.take_changed() && !fresh || fresh && paint.hears.now != 0 {
            start(out, change::HEARS, n);
            paint.hears.now.put(out);
        }
        if paint.says.take_changed() && !fresh || fresh && paint.says.now.is_some() {
            start(out, change::SAYS, n);
            match &paint.says.now {
                Some(says) => says.put(out),
                None => Says::default().put(out),
            }
        }
        let node = &self.nodes[n];
        if let Some(Kind::Scroll { across }) = node.kind {
            if paint.scroll != Some((across, node.inside)) {
                paint.scroll = Some((across, node.inside));
                start(out, change::SCROLL, n);
                across.put(out);
                node.inside.put(out);
            }
            let furthest = (node.inside[X] - node.size[X]).max(0);
            let more = furthest - std::mem::replace(&mut paint.furthest, furthest);
            let mut shift = std::mem::take(&mut paint.shift);
            if self.right_to_left {
                // The renderer counts from the left, but a scroll starts at the right and stays as far from there.
                shift[X] = shift[X].saturating_add(more);
            }
            if shift != [0; 2] {
                start(out, change::SCROLL_BY, n);
                shift.put(out);
            }
        }
    }

    /// The ones the renderer has to have directly in this node.
    pub(super) fn gather(&self, n: usize, found: &mut Vec<Id>) {
        for &kid in &self.nodes[n].kids {
            if self.is_shown(kid as usize) {
                found.push(kid);
            } else {
                self.gather(kid as usize, found);
            }
        }
    }

    /// Brings the children the renderer has in `host` in the right order, with as few moves as possible. The ones that
    /// are too much go to `left_over`.
    fn regroup(&mut self, host: usize, left_over: &mut Vec<Id>, out: &mut Vec<u8>) {
        let mut wanted = Vec::new();
        self.gather(host, &mut wanted);
        if wanted == self.paint[host].kids {
            return;
        }
        for i in 0..self.paint[host].kids.len() {
            let kid = self.paint[host].kids[i];
            self.paint[kid as usize].slot = i as u32;
        }
        let slots: Vec<Option<u32>> = wanted
            .iter()
            .map(|&kid| {
                let paint = &self.paint[kid as usize];
                (paint.made && paint.host == host as Id).then_some(paint.slot)
            })
            .collect();
        let stays = longest_rising(&slots);
        let mut at = 0;
        for (&kid, stays) in wanted.iter().zip(stays) {
            if stays {
                while self.paint[host].kids[at] != kid {
                    at += 1;
                }
                at += 1;
                continue;
            }
            let k = kid as usize;
            if !self.paint[k].made {
                self.paint[k].made = true;
                self.paint[k].fresh = true;
                start(out, change::MAKE, k);
                self.part(k).put(out);
            } else {
                let old = self.leave_host(k);
                if self.paint[k].host == host as Id && old < at {
                    at -= 1;
                }
            }
            self.paint[k].host = host as Id;
            self.paint[host].kids.insert(at, kid);
            start(out, change::PUT, host);
            kid.put(out);
            (at as u32).put(out);
            at += 1;
        }
        let mut next = wanted.iter().peekable();
        for &kid in &self.paint[host].kids {
            if next.next_if(|&&wanted| wanted == kid).is_none() {
                left_over.push(kid);
            }
        }
    }

    pub(super) fn part(&self, n: usize) -> u8 {
        match &self.paint[n].content.now {
            None if matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })) => 6,
            None => 1,
            Some(Content::Text(_)) => 2,
            Some(Content::Image { .. }) => 3,
            Some(Content::Canvas(_)) => 4,
            Some(Content::Input(_)) => 5,
            Some(Content::Phone { .. }) => 7,
        }
    }

    /// Takes a node out of the children the renderer has where it is, and says which one it was.
    fn leave_host(&mut self, n: usize) -> usize {
        let host = self.paint[n].host as usize;
        let kids = &mut self.paint[host].kids;
        let at = kids.iter().position(|&kid| kid as usize == n);
        let at = at.expect("the renderer has it there");
        kids.remove(at);
        at
    }

    /// One that was removed, or that isn't on the screen any more.
    fn write_drop(&mut self, n: usize, out: &mut Vec<u8>) {
        if !self.paint[n].made || self.is_on_screen(n) {
            return;
        }
        // Its host goes too, and takes it along.
        let host = self.paint[n].host as usize;
        if !self.is_on_screen(host) {
            return self.write_drop(host, out);
        }
        self.leave_host(n);
        start(out, change::DROP, n);
        let mut left = vec![n as Id];
        while let Some(id) = left.pop() {
            let paint = &mut self.paint[id as usize];
            left.append(&mut paint.kids);
            paint.made = false;
            paint.regroup = true;
            paint.host = NOBODY;
            paint.place = None;
            paint.scroll = None;
            paint.furthest = 0;
            if self.nodes[id as usize].alive {
                // It can come back, and then the renderer has to hear everything again.
                self.nodes[id as usize].place = None;
                self.mark_stale(id);
            } else {
                self.free.push(id);
            }
        }
    }

    fn is_on_screen(&self, n: usize) -> bool {
        let mut up = n as Id;
        while up != NOBODY && self.nodes[up as usize].alive {
            if up == WINDOW {
                return true;
            }
            up = self.nodes[up as usize].parent;
        }
        false
    }
}

/// Marks the most items that are already in the right order. The others have to move.
fn longest_rising(slots: &[Option<u32>]) -> Vec<bool> {
    // `ends[k]` is the item with the smallest slot that ends a row of k + 1 rising ones.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = vec![usize::MAX; slots.len()];
    for (i, slot) in slots.iter().enumerate() {
        let Some(slot) = slot else { continue };
        let k = ends.partition_point(|&end| slots[end] < Some(*slot));
        if k > 0 {
            before[i] = ends[k - 1];
        }
        if k == ends.len() {
            ends.push(i);
        } else {
            ends[k] = i;
        }
    }
    let mut stays = vec![false; slots.len()];
    let mut at = ends.last().copied().unwrap_or(usize::MAX);
    while at != usize::MAX {
        stays[at] = true;
        at = before[at];
    }
    stays
}
