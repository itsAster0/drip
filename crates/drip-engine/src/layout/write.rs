//! The changes from what the renderer has to what the tree says now, as `present` of docs/screen.md.

use super::solve::{X, Y};
use super::wire::{Limited, Look, Mistake, Outline, Says, Wire, put_short};
use super::{
    Content, CrossShare, FAR, Id, KEYBOARD_MOTION, Kind, Measure, NOBODY, Paint, Tree, WINDOW, slot,
};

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
    pub const FOLLOW: u8 = 19;
    pub const REST: u8 = 20;
    pub const LIGHT: u8 = 21;
    pub const OFFERS: u8 = 22;
    pub const ZOOM: u8 = 23;
    pub const TIP: u8 = 24;
    pub const SHARE: u8 = 25;
    pub const MARKS: u8 = 26;
    pub const REST_TICK: u8 = 27;
    pub const SCALE: u8 = 28;
    pub const SHADERS: u8 = 29;
    pub const PAINTS: u8 = 30;
    pub const COUNTING: u8 = 31;
    pub const TAKES_BACK: u8 = 32;
    pub const SLIP: u8 = 33;
    pub const EVENT: u8 = 34;
    pub const SELECT: u8 = 35;
    pub const CARRIES: u8 = 36;
    pub const OUTLINE: u8 = 37;
    pub const EFFECTS: u8 = 38;
    pub const CAPTURE: u8 = 39;
    pub const ABOVE_FLIGHTS: u8 = 40;
}

pub(super) const VERSION: u8 = 1;

pub(super) fn near(place: i32) -> i32 {
    place.clamp(-FAR, FAR)
}

/// A change with the node it is about.
pub(super) fn start(out: &mut Vec<u8>, change: u8, id: Id) {
    change.put(out);
    id.put(out);
}

impl Paint {
    fn write_shift(&mut self, id: Id, shift: [i32; 2], out: &mut Vec<u8>) {
        if shift == [0; 2] {
            return;
        }
        let shift = shift.map(near);
        start(out, change::SCROLL_BY, id);
        shift.put(out);
        if let Some([x, y]) = &mut self.scrolled {
            *x = x.saturating_add(shift[X]);
            *y = y.saturating_add(shift[Y]);
        }
    }
}

impl Tree {
    /// Lays out what changed and gives one block for the renderer. It is empty when nothing on the screen changes.
    pub fn present(&mut self, measure: &mut dyn Measure) -> Result<Vec<u8>, Mistake> {
        self.layout(measure)?;
        let mut out = std::mem::take(&mut self.room.out);
        out.clear();
        out.push(VERSION);
        let bare = std::mem::take(&mut self.bare);
        if self.colors.take_changed() || bare && !self.colors.now.is_empty() {
            self.write_colors(&mut out);
        }
        if self.motions.take_changed() || bare && !self.motions.now.is_empty() {
            change::MOTIONS.put(&mut out);
            put_short(&self.motions.now, &mut out);
        }
        if self.shaders.take_changed() || bare && !self.shaders.now.is_empty() {
            change::SHADERS.put(&mut out);
            self.shaders_dev.put(&mut out);
            put_short(&self.shaders.now, &mut out);
        }
        self.behind_bars.set(self.has_behind_bars());
        let light_changed = self.light.take_changed();
        let behind_changed = self.behind_bars.take_changed();
        if (self.light.now.is_some() || self.behind_bars.now)
            && (light_changed || behind_changed || bare)
        {
            change::LIGHT.put(&mut out);
            let flags =
                u8::from(self.light.now.unwrap_or(false)) | (u8::from(self.behind_bars.now) << 1);
            flags.put(&mut out);
        }
        // A new renderer leaves it to Android at first.
        if self.takes_back.take_changed() || bare && self.takes_back.now {
            change::TAKES_BACK.put(&mut out);
            self.takes_back.now.put(&mut out);
        }
        if let Some([unit, font_scale]) = self.scale.now
            && (self.scale.take_changed() || bare)
        {
            change::SCALE.put(&mut out);
            unit.put(&mut out);
            font_scale.put(&mut out);
        }
        // Pair departing and arriving shared parts before writing, so paired parts suppress enter/exit.
        let cross = if bare {
            self.cross_share = CrossShare::None;
            CrossShare::None
        } else {
            std::mem::take(&mut self.cross_share)
        };
        let paired = self.pair_shared(cross);
        self.to_on_top = paired.to_on_top;
        // Everything that stays is in its new place before the old ones go. So nothing goes that is still needed.
        let mut left_over = std::mem::take(&mut self.room.left_over);
        self.write(0, 0, [0; 2], &mut left_over, &mut out);
        self.to_on_top = None;
        // Emit `share` after `to` exists and before `from` is dropped, so the renderer can capture `from`.
        for &(to, from, motion, along) in &paired.shares {
            if self.paint[slot(to)].made && self.paint[slot(from)].made {
                start(&mut out, change::SHARE, to);
                from.put(&mut out);
                motion.put(&mut out);
                along.put(&mut out);
            }
        }
        // Drop any older leaving pages immediately on a page switch, peek, resize or `less_motion`.
        if paired.drop_leaving_pages {
            let mut stale_pages = Vec::new();
            self.leaving.retain(|&(id, _)| {
                let n = slot(id);
                let drop_it = self.paint[n].made
                    && self.paint[n].host == WINDOW
                    && self.paint[n].page_exit
                    && Some(id) != paired.keep_root;
                if drop_it {
                    self.paint[n].leaving = false;
                    self.paint[n].goes = false;
                    self.paint[n].page_exit = false;
                    stale_pages.push(id);
                }
                !drop_it
            });
            for id in stale_pages {
                if self.paint[slot(id)].made {
                    self.drop_now(slot(id), &mut out);
                }
            }
        }
        left_over.append(&mut self.gone);
        self.take_ended(&mut left_over);
        for id in left_over.drain(..) {
            self.write_drop(slot(id), &mut out);
        }
        // If a paired `from` sat inside an ancestor kept alive by `exit`, drop `from` now so no ghost remains (even when motion is 0).
        for from in paired.from {
            if self.paint[slot(from)].made {
                self.drop_now(slot(from), &mut out);
            }
        }
        self.room.left_over = left_over;
        self.write_moves(&mut out);
        if self.paints.take_changed() || bare && !self.paints.now.is_empty() {
            let used = self.paints.now.iter().map(Wire::colors).max().unwrap_or(0);
            self.colors_used = self.colors_used.max(used);
            change::PAINTS.put(&mut out);
            put_short(&self.paints.now, &mut out);
        }
        self.write_events(bare, &mut out);
        let scroll_to = std::mem::take(&mut self.scroll_to);
        for &(id, to, way) in &scroll_to {
            let n = slot(id);
            if self.paint[n].made {
                let x = if self.right_to_left {
                    self.paint[n].furthest.saturating_sub(to[X])
                } else {
                    to[X]
                };
                let to = [x, to[Y]].map(near);
                start(&mut out, change::SCROLL_TO, id);
                to.put(&mut out);
                (way as u8).put(&mut out);
                // On a smooth way on a list it says itself how far it is; a plain scroll doesn't send `scrolled`.
                if way == super::ScrollWay::Jump
                    || self.paint[n].hears.now & super::hears::SCROLLING == 0
                {
                    self.paint[n].scrolled = Some(to);
                }
            }
        }
        // A list whose guesses above changed in the same block shifts after `scroll_to`, so `scroll_to` doesn't wipe it.
        for &(id, ..) in &scroll_to {
            let n = slot(id);
            if self.paint[n].made {
                let shift = std::mem::take(&mut self.paint[n].shift);
                self.paint[n].write_shift(id, shift, &mut out);
            }
        }
        let lost = std::mem::take(&mut self.lost);
        if let Some(id) = self.focus.take()
            && self.paint[slot(id)].made
        {
            start(&mut out, change::FOCUS, id);
            // Not only once the renderer says so: another one may take over before that.
            self.typing = Some(id).filter(|&id| id != WINDOW);
        } else if lost {
            // Nobody is there any more to type into, so the keyboard closes.
            start(&mut out, change::FOCUS, WINDOW);
        }
        self.keyboard_move = false;
        // A place that isn't in the table is an error for the renderer. So it gets one, which can't be seen.
        if self.colors_used > self.colors_sent {
            self.write_colors(&mut out);
        }
        let captures = std::mem::take(&mut self.captures);
        for (token, id) in captures {
            if self.known(id).is_ok_and(|n| self.paint[n].made) {
                change::CAPTURE.put(&mut out);
                token.put(&mut out);
                id.put(&mut out);
            }
        }
        if out.len() == 1 {
            self.room.out = out;
            return Ok(Vec::new());
        }
        Ok(out)
    }

    fn write_colors(&mut self, out: &mut Vec<u8>) {
        let mut table = self.colors.now.clone();
        table.resize(table.len().max(self.colors_used), 0);
        self.colors_sent = table.len();
        change::COLORS.put(out);
        put_short(&table, out);
    }

    /// The renderer refuses a motion that isn't in the table.
    pub(super) fn in_table(&self, motion: u16) -> u16 {
        if usize::from(motion) <= self.motions.now.len() {
            motion
        } else {
            0
        }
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
        if shown {
            // The window's place is the phone's own.
            if n != 0 {
                self.write_place(n, place, out);
            }
            let comes = std::mem::take(&mut self.paint[n].comes) && self.paint[n].fresh;
            self.write_values(n, out);
            if comes {
                self.write_enter(n, out);
            }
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
            self.write(slot(kid), host, [place[X], place[Y]], left_over, out);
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
        let place = [
            near(place[0]),
            near(place[1]),
            place[2].min(FAR),
            place[3].min(FAR),
        ];
        let (id, motion) = (self.nodes[n].id, self.in_table(self.paint[n].motion));
        let keyboard_move = self.keyboard_move;
        let paint = &mut self.paint[n];
        if paint.place != Some(place) {
            start(out, change::PLACE, id);
            place.put(out);
            let chosen = if paint.fresh {
                0
            } else if keyboard_move {
                KEYBOARD_MOTION
            } else {
                motion
            };
            chosen.put(out);
            paint.place = Some(place);
        }
    }

    fn write_values(&mut self, n: usize, out: &mut Vec<u8>) {
        let (id, motion) = (self.nodes[n].id, self.in_table(self.paint[n].motion));
        let shrunk = self.nodes[n].shrunk;
        let motions = self.motions.now.len();
        let paint = &mut self.paint[n];
        let fresh = std::mem::take(&mut paint.fresh);
        let shrunk_changed = (paint.sent_shrunk - shrunk).abs() > 1e-6;
        if paint.content.take_changed() || fresh || shrunk_changed {
            paint.sent_shrunk = shrunk;
            let used = paint.content.now.as_ref().map_or(0, Content::colors);
            self.colors_used = self.colors_used.max(used);
            if matches!(paint.content.now, Some(Content::Input(_))) {
                // What was typed before could be a password.
                paint.content.spare = None;
            }
            match &mut paint.content.now {
                None => {}
                Some(Content::Text(paragraph)) => {
                    start(out, change::TEXT, id);
                    if shrunk < 1.0 {
                        super::shrink::scaled_paragraph(paragraph, shrunk).put(out);
                    } else {
                        paragraph.put(out);
                    }
                }
                Some(Content::Image {
                    source,
                    fit,
                    tint,
                    corners,
                }) => {
                    start(out, change::IMAGE, id);
                    source.put(out);
                    fit.put(out);
                    tint.put(out);
                    corners.within(0.0, 100_000.0).put(out);
                }
                Some(Content::Canvas(shapes)) => {
                    start(out, change::CANVAS, id);
                    shapes.put(out);
                }
                Some(Content::Input(input)) => {
                    start(out, change::INPUT, id);
                    input.put(out);
                }
                Some(Content::Phone { name, data }) => {
                    start(out, change::PHONE, id);
                    name.put(out);
                    data.put(out);
                }
                Some(Content::Counting { words, count, .. }) => {
                    if usize::from(count.motion) > motions {
                        count.motion = 0;
                    }
                    start(out, change::COUNTING, id);
                    if shrunk < 1.0 {
                        super::shrink::scaled_paragraph(words, shrunk).put(out);
                    } else {
                        words.put(out);
                    }
                    count.put(out);
                }
            }
        }
        if (paint.selection.take_changed() || fresh)
            && let Some([from, to]) = paint.selection.now
            && let Some(Content::Input(input)) = &paint.content.now
            && !input.is_hidden()
        {
            start(out, change::SELECT, id);
            input.run.put(out);
            from.within(0, FAR).put(out);
            to.within(0, FAR).put(out);
        }
        if paint.look.take_changed() && !fresh || fresh && paint.look.now.is_some() {
            let used = paint.look.now.as_ref().map_or(0, |look| look.colors());
            self.colors_used = self.colors_used.max(used);
            start(out, change::LOOK, id);
            match &paint.look.now {
                Some(look) => look.put(out),
                None => Look::default().put(out),
            }
            (if fresh { 0 } else { motion }).put(out);
        }
        if paint.hears.take_changed() && !fresh || fresh && paint.hears.now != 0 {
            start(out, change::HEARS, id);
            paint.hears.now.put(out);
        }
        if paint.says.take_changed() && !fresh || fresh && paint.says.now.is_some() {
            start(out, change::SAYS, id);
            match &paint.says.now {
                Some(says) => says.put(out),
                None => Says::default().put(out),
            }
        }
        if paint.offers.take_changed() && !fresh || fresh && !paint.offers.now.is_empty() {
            start(out, change::OFFERS, id);
            (paint.offers.now.len() as u8).put(out);
            paint.offers.now.iter().for_each(|it| it.put(out));
        }
        if paint.tip.take_changed() && !fresh || fresh && !paint.tip.now.is_empty() {
            start(out, change::TIP, id);
            paint.tip.now.put(out);
        }
        if paint.carries.take_changed() && !fresh || fresh && !paint.carries.now.is_empty() {
            start(out, change::CARRIES, id);
            paint.carries.now.put(out);
        }
        if paint.zoom.take_changed() && !fresh || fresh && paint.zoom.now[0] > 1.0 {
            start(out, change::ZOOM, id);
            paint.zoom.now.put(out);
        }
        if paint.effects.take_changed() && !fresh || fresh && !paint.effects.now.is_empty() {
            start(out, change::EFFECTS, id);
            let count = paint.effects.now.len().min(super::MOST_EFFECTS);
            (count as u8).put(out);
            for effect in &paint.effects.now[..count] {
                effect.put(out);
            }
        }
        if paint.outline.take_changed() && !fresh || fresh && paint.outline.now.is_some() {
            start(out, change::OUTLINE, id);
            match &paint.outline.now {
                Some(outline) => outline.put(out),
                None => Outline::default().put(out),
            }
        }
        if paint.above_flights.take_changed() && !fresh || fresh && paint.above_flights.now {
            start(out, change::ABOVE_FLIGHTS, id);
            paint.above_flights.now.put(out);
        }
        let node = &self.nodes[n];
        if let Some(Kind::Scroll { across }) = node.kind {
            let (clip_cross, bars) = (paint.clip_cross, paint.bars);
            let inside = node.inside.map(|size| size.clamp(0, FAR));
            if paint.scroll != Some((across, clip_cross, bars, inside)) {
                paint.scroll = Some((across, clip_cross, bars, inside));
                start(out, change::SCROLL, id);
                let flags = u8::from(across) | (u8::from(clip_cross) << 1) | (u8::from(bars) << 2);
                flags.put(out);
                inside.put(out);
            }
            let furthest = (node.inside[X] - node.size[X]).max(0);
            let more = furthest - std::mem::replace(&mut paint.furthest, furthest);
            if !self.scroll_to.iter().any(|&(scroll, ..)| scroll == id) {
                let mut shift = std::mem::take(&mut paint.shift);
                if self.right_to_left {
                    // The renderer counts from the left, but a scroll starts at the right and stays as far from there.
                    shift[X] = shift[X].saturating_add(more);
                }
                paint.write_shift(id, shift, out);
            }
        }
    }

    /// The ones the renderer has to have directly in this node.
    pub(super) fn gather(&self, n: usize, found: &mut Vec<Id>) {
        for &kid in &self.nodes[n].kids {
            if self.is_shown(slot(kid)) {
                found.push(kid);
            } else {
                self.gather(slot(kid), found);
            }
        }
    }

    /// Brings the children the renderer has in `host` in the right order, with as few moves as possible. The ones that
    /// are too much go to `left_over`.
    fn regroup(&mut self, host: usize, left_over: &mut Vec<Id>, out: &mut Vec<u8>) {
        let mut wanted = std::mem::take(&mut self.room.wanted);
        wanted.clear();
        self.gather(host, &mut wanted);
        if wanted != self.paint[host].kids {
            self.put_in_order(host, &wanted, left_over, out);
        }
        self.room.wanted = wanted;
    }

    fn put_in_order(
        &mut self,
        host: usize,
        wanted: &[Id],
        left_over: &mut Vec<Id>,
        out: &mut Vec<u8>,
    ) {
        let host_id = self.nodes[host].id;
        for i in 0..self.paint[host].kids.len() {
            let kid = self.paint[host].kids[i];
            self.paint[slot(kid)].slot = i as u32;
        }
        let mut slots = std::mem::take(&mut self.room.slots);
        slots.clear();
        slots.extend(wanted.iter().map(|&kid| {
            let paint = &self.paint[slot(kid)];
            (paint.made && paint.host == host_id).then_some(paint.slot)
        }));
        only_longest_rising(&mut slots);
        let mut at = 0;
        for (idx, (&kid, &stay)) in wanted.iter().zip(&slots).enumerate() {
            if stay.is_some() {
                while self.paint[host].kids[at] != kid {
                    at += 1;
                }
                at += 1;
                continue;
            }
            if host == 0
                && let Some((to_root, from_root)) = self.to_on_top
                && kid == to_root
                && let Some(from_at) = self.paint[0].kids.iter().position(|&id| id == from_root)
                && at <= from_at
            {
                let next_stay = wanted[idx + 1..]
                    .iter()
                    .zip(&slots[idx + 1..])
                    .find_map(|(&w, &s)| {
                        s.and_then(|_| self.paint[0].kids.iter().position(|&id| id == w))
                    })
                    .unwrap_or(self.paint[0].kids.len());
                if from_at < next_stay {
                    at = from_at + 1;
                }
            }
            let k = slot(kid);
            if !self.paint[k].made {
                self.paint[k].made = true;
                self.paint[k].fresh = true;
                start(out, change::MAKE, kid);
                self.part(k).put(out);
            } else {
                let old = self.leave_host(k);
                if self.paint[k].host == host_id && old < at {
                    at -= 1;
                }
            }
            self.paint[k].host = host_id;
            self.paint[host].kids.insert(at, kid);
            start(out, change::PUT, host_id);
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
        self.room.slots = slots;
    }

    pub(super) fn part(&self, n: usize) -> u8 {
        match &self.paint[n].content.now {
            None if matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })) => 6,
            None => 1,
            Some(Content::Text(_)) => 2,
            Some(Content::Image { .. }) => 3,
            Some(Content::Canvas(_)) => 4,
            Some(Content::Input(_)) => 5,
            Some(Content::Phone { .. }) if self.nodes[n].kind.is_some() => 8,
            Some(Content::Phone { .. }) => 7,
            Some(Content::Counting { .. }) => 9,
        }
    }

    /// Takes a node out of the children the renderer has where it is, and says which one it was.
    fn leave_host(&mut self, n: usize) -> usize {
        let host = slot(self.paint[n].host);
        let kids = &mut self.paint[host].kids;
        let at = kids.iter().position(|&kid| slot(kid) == n);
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
        let host = slot(self.paint[n].host);
        if !self.is_on_screen(host) {
            return self.write_drop(host, out);
        }
        if self.write_exit(n, out) {
            return;
        }
        self.drop_now(n, out);
    }

    fn drop_now(&mut self, n: usize, out: &mut Vec<u8>) {
        self.leave_host(n);
        let id = self.nodes[n].id;
        start(out, change::DROP, id);
        let mut left = std::mem::take(&mut self.room.wanted);
        left.clear();
        left.push(id);
        while let Some(id) = left.pop() {
            let paint = &mut self.paint[slot(id)];
            left.append(&mut paint.kids);
            if std::mem::take(&mut paint.leaving) {
                self.leaving.retain(|it| it.0 != id);
            }
            paint.page_exit = false;
            paint.made = false;
            if self.typing == Some(id) {
                self.typing = None;
                self.lost = true;
            }
            paint.regroup = true;
            paint.host = NOBODY;
            paint.place = None;
            paint.scroll = None;
            paint.scrolled = None;
            paint.furthest = 0;
            if let Some(moves) = &mut paint.moves {
                moves.forget();
            }
            if self.nodes[slot(id)].alive {
                // It can come back, and then the renderer has to hear everything again.
                self.mark_stale(id);
            } else {
                paint.shared = None;
                paint.shared_dup = false;
                self.free.push(id);
            }
        }
        self.room.wanted = left;
    }

    // Both pages have current layout. A redraw may add or replace a partner, but
    // restarting a live pair would capture the renderer's own overlay.
    fn pair_preview(&mut self, from: u64, to: u64, out: &mut PairedShared) {
        let mut sources = std::collections::HashMap::new();
        let mut targets = Vec::new();
        for &id in &self.shared_nodes {
            let n = slot(id);
            let paint = &self.paint[n];
            let Some((scope, key, motion)) = &paint.shared else {
                continue;
            };
            if id == WINDOW
                || paint.shared_dup
                || !matches!(self.part(n), 1 | 8)
                || !self.is_on_screen(n)
            {
                continue;
            }
            if *scope == from {
                sources.insert(key, id);
            } else if *scope == to {
                targets.push((id, key, self.in_table(*motion)));
            }
        }
        let mut live = std::collections::HashMap::new();
        for (target, key, motion) in targets {
            if let Some(&source) = sources.get(key)
                && (self.peeking.get(&target) == Some(&source)
                    || (motion != 0
                        && self.is_arriving_in_sight(source)
                        && self.is_arriving_in_sight(target)))
            {
                live.insert(target, source);
                live.insert(source, target);
                if self.peeking.get(&target) != Some(&source) {
                    out.shares.push((target, source, motion, 1));
                }
            }
        }
        self.peeking = live;
        for &id in self.peeking.keys() {
            self.paint[slot(id)].comes = false;
        }
    }

    /// Pairs departing `shared` nodes (made, leaving screen) with arriving ones (not yet made, on screen) within the same screen scope,
    /// across the two pages that changed places when `cross` names them, and sets up whole-page transitions.
    fn pair_shared(&mut self, cross: CrossShare) -> PairedShared {
        let mut out = PairedShared::default();
        if matches!(cross, CrossShare::Plain { .. } | CrossShare::Peek { .. })
            || std::mem::take(&mut self.drop_leaving_pages)
        {
            out.drop_leaving_pages = true;
        }
        let mut quickest = None;
        if !self.shared_nodes.is_empty() {
            quickest = self.pair_shared_nodes(cross, &mut out);
        }
        if let CrossShare::Plain {
            from_root,
            to_root,
            fade_motion,
            page,
            ..
        } = cross
        {
            let valid_from = |tree: &Tree, id: Id| {
                slot(id) < tree.nodes.len()
                    && tree.nodes[slot(id)].id == id
                    && tree.paint[slot(id)].made
                    && !tree.is_on_screen(slot(id))
                    && !tree.paint[slot(id)].leaving
            };
            let valid_to = |tree: &Tree, id: Id| {
                slot(id) < tree.nodes.len()
                    && tree.nodes[slot(id)].id == id
                    && !tree.paint[slot(id)].made
                    && tree.is_on_screen(slot(id))
            };
            if let Some(flight) = quickest {
                // A part that has landed lies in the arriving page, under the one that fades. So the fade never outlasts a flight.
                let mut fade_motion = self.in_table(fade_motion);
                if self.length(flight) < self.length(fade_motion) {
                    fade_motion = flight;
                }
                if fade_motion != 0
                    && let Some(root) = from_root
                    && valid_from(self, root)
                {
                    let n = slot(root);
                    self.paint[n].goes = true;
                    self.paint[n].page_exit = true;
                    self.paint[n].ways = super::Ways {
                        enter: super::Way::None,
                        exit: super::Way::Fade,
                        motion: fade_motion,
                    };
                    out.keep_root = Some(root);
                }
            } else {
                match page {
                    super::PageMove::Forward { way, motion } => {
                        let motion = self.in_table(motion);
                        if way != super::Way::None
                            && motion != 0
                            && let (Some(from_id), Some(to_id)) = (from_root, to_root)
                            && valid_from(self, from_id)
                            && valid_to(self, to_id)
                        {
                            let tn = slot(to_id);
                            self.paint[tn].comes = true;
                            self.paint[tn].ways = super::Ways {
                                enter: way,
                                exit: super::Way::None,
                                motion,
                            };
                            let fn_slot = slot(from_id);
                            self.paint[fn_slot].goes = true;
                            self.paint[fn_slot].page_exit = true;
                            self.paint[fn_slot].ways = super::Ways {
                                enter: super::Way::None,
                                exit: super::Way::Hold,
                                motion,
                            };
                            out.keep_root = Some(from_id);
                            out.to_on_top = Some((to_id, from_id));
                        }
                    }
                    super::PageMove::Back { way, motion } => {
                        let motion = self.in_table(motion);
                        if way != super::Way::None
                            && motion != 0
                            && let Some(from_id) = from_root
                            && valid_from(self, from_id)
                        {
                            let fn_slot = slot(from_id);
                            self.paint[fn_slot].goes = true;
                            self.paint[fn_slot].page_exit = true;
                            self.paint[fn_slot].ways = super::Ways {
                                enter: super::Way::None,
                                exit: way,
                                motion,
                            };
                            out.keep_root = Some(from_id);
                        }
                    }
                    super::PageMove::None => {}
                }
            }
        }
        out
    }

    /// Gives the motion of the part that lands first, when one flies from screen to screen.
    fn pair_shared_nodes(&mut self, cross: CrossShare, out: &mut PairedShared) -> Option<u16> {
        self.shared_nodes.retain(|&id| {
            let n = slot(id);
            self.nodes[n].id == id
                && (self.nodes[n].alive || self.paint[n].made)
                && self.paint[n].shared.is_some()
        });
        // A disappearing partner must release the gesture even inside a fading parent.
        let mut gone: Vec<Id> = self.peeking.keys().copied().collect();
        gone.retain(|&id| !self.is_on_screen(slot(id)));
        // The order of a map must not decide the bytes.
        gone.sort_unstable();
        out.from.extend(gone);
        if let CrossShare::Peek { from, to } = cross {
            self.pair_preview(from, to, out);
        } else {
            self.peeking.clear();
        }
        let mut departing = std::collections::HashMap::new();
        let mut arriving = Vec::new();
        let mut cross_already_made = Vec::new();
        let cross_to = match cross {
            CrossShare::Plain { to, .. } => Some(to),
            CrossShare::None | CrossShare::Peek { .. } => None,
        };
        for &id in &self.shared_nodes {
            let n = slot(id);
            if id == WINDOW || self.paint[n].shared_dup || !matches!(self.part(n), 1 | 8) {
                continue;
            }
            let on_screen = self.is_on_screen(n);
            if self.paint[n].made && !on_screen {
                if !self.is_in_leaving(n)
                    && let Some((scope, key, _)) = &self.paint[n].shared
                {
                    departing.entry((*scope, key.clone())).or_insert(id);
                }
            } else if !self.paint[n].made && on_screen {
                if !self.peeking.contains_key(&id) {
                    arriving.push(id);
                }
            } else if on_screen
                && let Some((scope, key, motion)) = &self.paint[n].shared
                && Some(*scope) == cross_to
            {
                // The page below may already be `made` (e.g. Android 14 back key sends `backs` just before `back`).
                cross_already_made.push((id, key.clone(), *motion));
            }
        }
        if departing.is_empty() || (arriving.is_empty() && cross_already_made.is_empty()) {
            return None;
        }
        // Same-screen pairs take priority over cross-screen pairs.
        let mut cross_arriving = cross_already_made;
        for to in arriving {
            let Some((scope, key, motion)) = self.paint[slot(to)].shared.clone() else {
                continue;
            };
            if let Some(from) = departing.remove(&(scope, key.clone())) {
                self.pair_one(to, from, motion, 0, out);
            } else if let CrossShare::Plain { to: to_scope, .. } = cross
                && scope == to_scope
            {
                cross_arriving.push((to, key, motion));
            }
        }
        let mut quickest = None;
        if let CrossShare::Plain {
            from: from_scope, ..
        } = cross
        {
            for (to, key, motion) in cross_arriving {
                let Some(&from) = departing.get(&(from_scope, key.clone())) else {
                    continue;
                };
                if !self.is_departing_in_sight(from) || !self.is_arriving_in_sight(to) {
                    continue;
                }
                departing.remove(&(from_scope, key));
                let motion = self.in_table(motion);
                if motion != 0 && quickest.is_none_or(|it| self.length(motion) < self.length(it)) {
                    quickest = Some(motion);
                }
                self.pair_one(to, from, motion, 0, out);
            }
        }
        quickest
    }

    fn pair_one(&mut self, to: Id, from: Id, motion: u16, along: u8, out: &mut PairedShared) {
        // Paired parts move from their partner instead of playing enter/exit.
        self.paint[slot(to)].comes = false;
        self.paint[slot(from)].goes = false;
        self.paint[slot(from)].ways.exit = super::Way::None;
        if std::mem::take(&mut self.paint[slot(from)].leaving) {
            self.leaving.retain(|it| it.0 != from);
        }
        out.from.push(from);
        let motion = self.in_table(motion);
        if motion != 0 {
            out.shares.push((to, from, motion, along));
        }
    }

    /// Whether a departing (`made`) box has a non-empty intersection with its ancestor scroll viewports, clipping boxes and the window.
    fn is_departing_in_sight(&self, id: Id) -> bool {
        let n = slot(id);
        let Some([x, y, w, h]) = self.paint[n].place else {
            return false;
        };
        if w <= 0 || h <= 0 {
            return false;
        }
        let mut rect = [x, y, x.saturating_add(w), y.saturating_add(h)];
        let mut cur = self.paint[n].host;
        while cur != NOBODY {
            let h_slot = slot(cur);
            if cur == WINDOW {
                let win = self.nodes[0].size;
                if win[X] > 0 && win[Y] > 0 {
                    intersect(&mut rect, [0, 0, win[X], win[Y]]);
                }
                break;
            }
            let Some([hx, hy, hw, hh]) = self.paint[h_slot].place else {
                return false;
            };
            if self.paint[h_slot].scroll.is_some() {
                let default_x = if self.right_to_left {
                    self.paint[h_slot].furthest
                } else {
                    0
                };
                let sc = self.paint[h_slot].scrolled.unwrap_or([default_x, 0]);
                let sx = sc[X].saturating_add(self.paint[h_slot].shift[X]);
                let sy = sc[Y].saturating_add(self.paint[h_slot].shift[Y]);
                shift_rect(&mut rect, -sx, -sy);
                intersect(&mut rect, [0, 0, hw, hh]);
            } else if self.paint[h_slot]
                .look
                .now
                .as_ref()
                .is_some_and(|l| l.cut_off)
            {
                intersect(&mut rect, [0, 0, hw, hh]);
            }
            shift_rect(&mut rect, hx, hy);
            if rect[0] >= rect[2] || rect[1] >= rect[3] {
                return false;
            }
            cur = self.paint[h_slot].host;
        }
        rect[0] < rect[2] && rect[1] < rect[3]
    }

    /// Whether an arriving (alive, laid-out) box has a non-empty intersection with its ancestor scroll viewports, clipping boxes and the window.
    fn is_arriving_in_sight(&self, id: Id) -> bool {
        let n = slot(id);
        let [w, h] = self.nodes[n].size;
        if w <= 0 || h <= 0 {
            return false;
        }
        let mut rect = [0, 0, w, h];
        let mut cur = id;
        while cur != WINDOW {
            let c = slot(cur);
            shift_rect(&mut rect, self.nodes[c].at[X], self.nodes[c].at[Y]);
            let parent = self.nodes[c].parent;
            if parent == NOBODY {
                return false;
            }
            if parent == WINDOW {
                let win = self.nodes[0].size;
                if win[X] > 0 && win[Y] > 0 {
                    intersect(&mut rect, [0, 0, win[X], win[Y]]);
                }
                break;
            }
            let p = slot(parent);
            if let Some(Kind::Scroll { across }) = self.nodes[p].kind {
                let fx = (self.nodes[p].inside[X] - self.nodes[p].size[X]).max(0);
                let fy = (self.nodes[p].inside[Y] - self.nodes[p].size[Y]).max(0);
                let sc = if let Some(&(_, to, _)) = self
                    .scroll_to
                    .iter()
                    .rev()
                    .find(|&&(sid, ..)| sid == parent)
                {
                    let x = if self.right_to_left {
                        fx.saturating_sub(to[X])
                    } else {
                        to[X]
                    };
                    [x.clamp(0, fx), to[Y].clamp(0, fy)]
                } else if let Some(sc) = self.paint[p].scrolled {
                    [
                        sc[X].saturating_add(self.paint[p].shift[X]).clamp(0, fx),
                        sc[Y].saturating_add(self.paint[p].shift[Y]).clamp(0, fy),
                    ]
                } else if let Some(rest) =
                    self.paint[p].moves.as_ref().and_then(|m| m.rest.as_ref())
                    && let Some(&(pos, _)) = self.places(p).iter().find(|it| it.1 == rest.at)
                {
                    let pos = pos.round() as i32;
                    if across {
                        [pos.clamp(0, fx), 0]
                    } else {
                        [0, pos.clamp(0, fy)]
                    }
                } else {
                    [if self.right_to_left { fx } else { 0 }, 0]
                };
                shift_rect(&mut rect, -sc[X], -sc[Y]);
                intersect(
                    &mut rect,
                    [0, 0, self.nodes[p].size[X], self.nodes[p].size[Y]],
                );
            } else if self.paint[p].look.now.as_ref().is_some_and(|l| l.cut_off) {
                intersect(
                    &mut rect,
                    [0, 0, self.nodes[p].size[X], self.nodes[p].size[Y]],
                );
            }
            if rect[0] >= rect[2] || rect[1] >= rect[3] {
                return false;
            }
            cur = parent;
        }
        rect[0] < rect[2] && rect[1] < rect[3]
    }

    /// Whether `n` or any of its rendered ancestors was already marked `leaving` on an earlier frame.
    fn is_in_leaving(&self, n: usize) -> bool {
        let mut cur = self.nodes[n].id;
        while cur != NOBODY && cur != WINDOW {
            let s = slot(cur);
            if self.paint[s].leaving {
                return true;
            }
            cur = self.paint[s].host;
        }
        false
    }

    fn is_on_screen(&self, n: usize) -> bool {
        let mut up = self.nodes[n].id;
        while up != NOBODY && self.nodes[slot(up)].alive {
            if up == WINDOW {
                return true;
            }
            up = self.nodes[slot(up)].parent;
        }
        false
    }
}

fn shift_rect(rect: &mut [i32; 4], dx: i32, dy: i32) {
    rect[0] = rect[0].saturating_add(dx);
    rect[1] = rect[1].saturating_add(dy);
    rect[2] = rect[2].saturating_add(dx);
    rect[3] = rect[3].saturating_add(dy);
}

fn intersect(rect: &mut [i32; 4], bounds: [i32; 4]) {
    rect[0] = rect[0].max(bounds[0]);
    rect[1] = rect[1].max(bounds[1]);
    rect[2] = rect[2].min(bounds[2]);
    rect[3] = rect[3].min(bounds[3]);
}

#[derive(Default)]
struct PairedShared {
    shares: Vec<(Id, Id, u16, u8)>,
    from: Vec<Id>,
    keep_root: Option<Id>,
    to_on_top: Option<(Id, Id)>,
    drop_leaving_pages: bool,
}

/// Keeps the slots of the most items that are already in the right order. The others have to move, and become `None`.
pub(crate) fn only_longest_rising(slots: &mut [Option<u32>]) {
    // Mostly items only come or go, and then all others stay.
    if slots.iter().flatten().is_sorted() {
        return;
    }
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
    let mut at = ends.last().copied().unwrap_or(usize::MAX);
    for i in (0..slots.len()).rev() {
        if i == at {
            at = before[i];
        } else {
            slots[i] = None;
        }
    }
}
