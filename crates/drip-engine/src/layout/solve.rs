//! The rules of docs/layout.md. Widths first, then heights, both by the same two functions: `span` asks from the leaves up
//! how much room a node wants, `arrange` gives it out from the window down. Both stop at what hasn't changed.

use super::{
    Align, Color, Columns, Content, Id, Justify, Kind, Look, Measure, NOBODY, Size, Tree, WINDOW,
    slot,
};

pub(super) const X: usize = 0;
pub(super) const Y: usize = 1;

/// The most columns of a grid, however narrow they are.
const MOST_COLUMNS: f64 = 1000.0;

/// How much room a node wants, with its pad. Pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    /// When there is enough.
    pub(super) natural: f64,
    /// It can't get smaller.
    pub(super) least: f64,
}

/// The nearest whole pixel. The small part more keeps a sum that should end in .5 from going down.
pub(super) fn whole(pixels: f64) -> f64 {
    (pixels + 0.5 + 1e-6).floor()
}

/// What is inside always fits, also when the sum has a tiny error.
pub(super) fn up(pixels: f64) -> f64 {
    (pixels - 1e-6).ceil()
}

pub(super) fn limit(pixels: f64, (least, most): (f64, f64)) -> f64 {
    pixels.min(most).max(least)
}

fn axis_of(kind: Kind) -> Option<usize> {
    match kind {
        Kind::Row | Kind::Scroll { across: true } => Some(X),
        Kind::Column | Kind::Box | Kind::Scroll { across: false } => Some(Y),
        Kind::Stack | Kind::Grid(_) | Kind::Space | Kind::Own | Kind::Labels => None,
    }
}

/// What `lengths` works with. It only keeps its room.
#[derive(Default)]
pub(super) struct Line {
    fillers: Vec<(usize, f64, Span)>,
    takers: Vec<Taker>,
    /// Where one of the takers begins or stops to rise.
    turns: Vec<(f64, f64)>,
    places: Vec<usize>,
}

/// One that takes a part of the room.
struct Taker {
    weight: f64,
    least: f64,
    most: f64,
}

/// Finds the level at which `level * weight`, kept between `least` and `most`, uses up the room. Like water in
/// glasses that are joined.
fn level(room: f64, takers: &[Taker], turns: &mut Vec<(f64, f64)>) -> f64 {
    let mut used: f64 = takers.iter().map(|t| t.least).sum();
    if used >= room {
        return 0.0;
    }
    turns.clear();
    for t in takers {
        turns.push((t.least / t.weight, t.weight));
        turns.push((t.most / t.weight, -t.weight));
    }
    turns.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut at, mut rising) = (0.0, 0.0);
    for &mut (turn, change) in turns {
        // Only the ones that still rise use up room, and one without a `most` rises for ever.
        if turn > at {
            let more = if rising > 1e-9 {
                rising * (turn - at)
            } else {
                0.0
            };
            if used + more >= room {
                return at + (room - used) / rising;
            }
            used += more;
            at = turn;
        }
        rising += change;
    }
    at
}

impl Tree {
    pub(super) fn px(&self, units: f32) -> f64 {
        let pixels = f64::from(units) * f64::from(self.unit);
        if pixels.is_finite() {
            pixels.clamp(0.0, 1e6)
        } else {
            0.0
        }
    }

    /// Whole pixels, so that the same pad and gap look the same everywhere.
    pub(super) fn pads(&self, n: usize, axis: usize) -> [f64; 2] {
        let mut pads = self.nodes[n].values.pad[axis].map(|side| whole(self.px(side)));
        if self.nodes[n].clear {
            let [left, top, right, bottom] = self.covered;
            let covered = match axis {
                Y => [top, bottom],
                _ if self.right_to_left => [right, left],
                _ => [left, right],
            };
            for (pad, covered) in pads.iter_mut().zip(covered) {
                *pad += f64::from(covered);
            }
        }
        pads
    }

    /// Whether this is the only part of a page, and has a colour from edge to edge. Then nothing else can be seen behind the bars.
    pub(super) fn fills_page(&self, n: usize) -> bool {
        let node = &self.nodes[n];
        if node.parent == NOBODY || node.parent == WINDOW {
            return false;
        }
        let page = &self.nodes[slot(node.parent)];
        let colored = |look: &Look| look.fill != Color::None && look.corners == [0.0; 4];
        let across = match node.values.size[X] {
            Size::Fill(_) => true,
            Size::Fit => page.kind == Some(Kind::Column) && page.values.align.is_none(),
            _ => false,
        };
        page.parent == WINDOW
            && page.kids.len() == 1
            && matches!(page.kind, Some(Kind::Column | Kind::Stack))
            && page.values.pad == [[0.0; 2]; 2]
            && matches!(
                node.kind,
                Some(Kind::Column | Kind::Row | Kind::Stack | Kind::Grid(_) | Kind::Box)
            )
            && across
            && matches!(node.values.size[Y], Size::Fill(_))
            && node.values.largest == [f32::INFINITY; 2]
            && self.paint[n].content.now.is_none()
            && self.paint[n].look.now.as_deref().is_some_and(colored)
    }

    pub(super) fn gap(&self, n: usize) -> f64 {
        whole(self.px(self.nodes[n].values.gap))
    }

    pub(super) fn limits(&self, n: usize, axis: usize) -> (f64, f64) {
        let values = &self.nodes[n].values;
        let least = self.px(values.smallest[axis]);
        let most = if values.largest[axis].is_finite() {
            self.px(values.largest[axis])
        } else {
            f64::INFINITY
        };
        (least, most.max(least))
    }

    pub(super) fn is_image(&self, n: usize) -> bool {
        matches!(self.paint[n].content.now, Some(Content::Image { .. }))
    }

    /// The share of a child that takes what is left along the axis of its parent.
    pub(super) fn share(&self, n: usize, axis: usize) -> Option<f64> {
        let node = &self.nodes[n];
        match node.values.size[axis] {
            Size::Fill(share) if share > 0.0 => Some(f64::from(share).clamp(1e-3, 1e3)),
            Size::Fill(_) => Some(1.0),
            Size::Fit if node.kind == Some(Kind::Space) => Some(1.0),
            _ => None,
        }
    }

    pub(super) fn span(&mut self, n: usize, axis: usize, with: &mut dyn Measure) -> Span {
        if let Some(known) = self.nodes[n].span[axis] {
            return known;
        }
        if self.nodes[n].values.size[axis] == Size::Least {
            let least = self.least_span(n, axis, with);
            let span = Span {
                natural: least,
                least,
            };
            self.nodes[n].span[axis] = Some(span);
            return span;
        }
        self.visited += 1;
        let limits = self.limits(n, axis);
        let (natural, least) = if let Size::Fixed(units) = self.nodes[n].values.size[axis] {
            (self.px(units), self.px(units))
        } else {
            let pads: f64 = self.pads(n, axis).iter().sum();
            let (natural, least) = match self.kind_now(n) {
                _ if self.nodes[n].sized_fill[axis] => (0.0, 0.0),
                None => self.leaf(n, axis),
                Some(kind) => {
                    let kids = std::mem::take(&mut self.nodes[n].kids);
                    let found = self.content(n, kind, &kids, axis, with);
                    self.nodes[n].kids = kids;
                    found
                }
            };
            (up(natural) + pads, up(least) + pads)
        };
        let span = Span {
            natural: limit(natural, limits),
            least: limit(least, limits),
        };
        self.nodes[n].span[axis] = Some(span);
        span
    }

    fn leaf(&self, n: usize, axis: usize) -> (f64, f64) {
        let node = &self.nodes[n];
        let own = node.own.unwrap_or_default().map(f64::from);
        let keeps_shape = own[X] > 0.0 && own[Y] > 0.0 && self.is_image(n);
        if axis == X {
            // Its height is known before its width only when it's a fixed one.
            let natural = match node.values.size[Y] {
                Size::Fixed(units) if keeps_shape => {
                    let pads: f64 = self.pads(n, Y).iter().sum();
                    (self.px(units) - pads).max(0.0) * own[X] / own[Y]
                }
                _ => own[X],
            };
            return (natural, 0.0);
        }
        let tall = if self.is_text(n) {
            f64::from(node.tall)
        } else if keeps_shape {
            self.inner(n, X) * own[Y] / own[X]
        } else {
            own[Y]
        };
        (tall, tall)
    }

    /// The room for what is inside a node, without its pad.
    fn content(
        &mut self,
        n: usize,
        kind: Kind,
        kids: &[Id],
        axis: usize,
        with: &mut dyn Measure,
    ) -> (f64, f64) {
        if kids.is_empty() && self.nodes[n].rest == [0; 2] {
            return (0.0, 0.0);
        }
        if kind == Kind::Own {
            if let Some(found) = self.own_content(n, kids, axis, with) {
                return found;
            }
            return self.content(n, Kind::Column, kids, axis, with);
        }
        if let Kind::Grid(columns) = kind {
            return self.grid_content(n, columns, kids, axis, with);
        }
        let (mut natural, mut least) = (0.0f64, 0.0f64);
        if axis == Y && kind == Kind::Row && self.nodes[n].values.align == Some(Align::Baseline) {
            // As much as sticks out above the line of writing, and below it.
            let (mut above, mut below) = (0.0f64, 0.0f64);
            for &kid in kids {
                let span = self.span(slot(kid), Y, with);
                let base = self.base(slot(kid), with);
                above = above.max(base);
                below = below.max(span.natural - base);
                least = least.max(span.least - base);
            }
            return (above + below, above + least);
        }
        if axis_of(kind) != Some(axis) {
            for &kid in kids {
                let span = self.span(slot(kid), axis, with);
                natural = natural.max(span.natural);
                least = least.max(span.least);
            }
            return (natural, least);
        }
        let scrolls = matches!(kind, Kind::Scroll { .. });
        // Children that share what is left get enough for the one that needs the most.
        let (mut shares, mut one_share) = (0.0, 0.0f64);
        for &kid in kids {
            let span = self.span(slot(kid), axis, with);
            if let Some(share) = self.share(slot(kid), axis) {
                shares += share;
                one_share = one_share.max(span.natural / share);
            } else {
                natural += if scrolls {
                    whole(span.natural)
                } else {
                    span.natural
                };
            }
            least += span.least;
        }
        let gaps = self.gap(n) * kids.len().saturating_sub(1) as f64;
        let rest = self.nodes[n].rest;
        natural += up(one_share) * shares + gaps + rest[0] as f64 + rest[1] as f64;
        (natural, if scrolls { 0.0 } else { least + gaps })
    }

    /// From the top of a node to its first line of writing, when it's as tall as it wants to be. What has no words stands on the line.
    pub(super) fn base(&mut self, n: usize, with: &mut dyn Measure) -> f64 {
        let tall = self.span(n, Y, with).natural;
        let pads = self.pads(n, Y);
        let kind = self.kind_now(n);
        let node = &self.nodes[n];
        let (kind, first) = (kind, node.kids.first().map(|&kid| slot(kid)));
        let (Some(kind), Some(first)) = (kind, first) else {
            let has_words = self.is_text(n) && node.base > 0;
            return if has_words {
                (pads[0] + f64::from(node.base)).min(tall)
            } else {
                tall
            };
        };
        // Where its first child is.
        let kids = std::mem::take(&mut self.nodes[n].kids);
        let inner = (tall - pads[0] - pads[1]).max(0.0);
        let values = &self.nodes[n].values;
        let (align, justify) = (values.align, values.justify);
        let spots = self.room.spots.len();
        // Each child is asked once, or rows inside each other would take longer and longer.
        let base = match kind {
            Kind::Row if align == Some(Align::Baseline) => {
                let bases = kids.iter().map(|&kid| self.base(slot(kid), with));
                bases.fold(0.0, f64::max)
            }
            Kind::Row | Kind::Stack | Kind::Labels => {
                let align = match kind {
                    Kind::Row => align.unwrap_or(Align::Centre),
                    _ => justify.as_align(),
                };
                let from = self.across(first, Y, inner, align, false, with).0;
                from + self.base(first, with)
            }
            Kind::Scroll { .. } => self.base(first, with),
            _ => {
                match kind {
                    // After a bug it's laid out once more anyway.
                    Kind::Own => _ = self.own_spots(n, &kids, Y, inner, with),
                    Kind::Grid(columns) => self.cells(n, columns, &kids, Y, inner, with),
                    _ => _ = self.line(n, kind, &kids, Y, inner, with),
                }
                let from = self.room.spots.get(spots).map_or(0.0, |it| it.0);
                self.room.spots.truncate(spots);
                from + self.base(first, with)
            }
        };
        self.nodes[n].kids = kids;
        (pads[0] + base).min(tall)
    }

    fn grid_content(
        &mut self,
        n: usize,
        columns: Columns,
        kids: &[Id],
        axis: usize,
        with: &mut dyn Measure,
    ) -> (f64, f64) {
        let gap = self.gap(n);
        if axis == X {
            let (mut natural, mut least) = (0.0f64, 0.0f64);
            for &kid in kids {
                let span = self.span(slot(kid), X, with);
                natural = natural.max(span.natural);
                least = least.max(span.least);
            }
            return match columns {
                Columns::Count(count) => {
                    let count = f64::from(count.max(1));
                    let gaps = gap * (count - 1.0);
                    (natural * count + gaps, least * count + gaps)
                }
                Columns::Smallest(units) => {
                    let count = kids.len() as f64;
                    (
                        natural.max(self.px(units)) * count + gap * (count - 1.0),
                        least,
                    )
                }
            };
        }
        let count = self.columns(n, columns);
        let gaps = gap * (kids.len().div_ceil(count) - 1) as f64;
        let (mut natural, mut least) = (gaps, gaps);
        for row in kids.chunks(count) {
            let spans = row.iter().map(|&kid| self.span(slot(kid), Y, with));
            let (tallest, smallest) = spans.fold((0.0f64, 0.0f64), |(a, b), span| {
                (a.max(span.natural), b.max(span.least))
            });
            natural += tallest;
            least += smallest;
        }
        (natural, least)
    }

    /// Minimum intrinsic size along `axis`, in pixels: as small as it goes without breaking a word.
    pub(super) fn least_span(&mut self, n: usize, axis: usize, with: &mut dyn Measure) -> f64 {
        if let Some(known) = self.nodes[n].least_span[axis] {
            return known;
        }
        self.visited += 1;
        let limits = self.limits(n, axis);
        let size = if let Size::Fixed(units) = self.nodes[n].values.size[axis] {
            self.px(units)
        } else {
            let pads: f64 = self.pads(n, axis).iter().sum();
            let inner = match self.kind_now(n) {
                _ if self.nodes[n].sized_fill[axis] => 0.0,
                None => self.least_leaf(n, axis),
                Some(kind) => {
                    let kids = std::mem::take(&mut self.nodes[n].kids);
                    let found = self.least_content(n, kind, &kids, axis, with);
                    self.nodes[n].kids = kids;
                    found
                }
            };
            up(inner) + pads
        };
        let size = limit(size, limits);
        self.nodes[n].least_span[axis] = Some(size);
        size
    }

    fn least_leaf(&self, n: usize, axis: usize) -> f64 {
        if axis == X {
            if self.is_text(n) {
                let own = self.nodes[n].own.unwrap_or_default();
                let word = self.nodes[n].word.unwrap_or(own[X]);
                f64::from(word.min(own[X]))
            } else {
                0.0
            }
        } else {
            self.leaf(n, Y).1
        }
    }

    fn least_content(
        &mut self,
        n: usize,
        kind: Kind,
        kids: &[Id],
        axis: usize,
        with: &mut dyn Measure,
    ) -> f64 {
        if kids.is_empty() && self.nodes[n].rest == [0; 2] {
            return 0.0;
        }
        if kind == Kind::Own {
            if let Some((_, least)) = self.own_content(n, kids, axis, with) {
                return least;
            }
            return self.least_content(n, Kind::Column, kids, axis, with);
        }
        if let Kind::Grid(columns) = kind {
            return self.least_grid_content(n, columns, kids, axis, with);
        }
        if matches!(kind, Kind::Scroll { .. }) && axis_of(kind) == Some(axis) {
            return 0.0;
        }
        if axis == Y && kind == Kind::Row && self.nodes[n].values.align == Some(Align::Baseline) {
            let (mut above, mut below) = (0.0f64, 0.0f64);
            for &kid in kids {
                let min = self.least_span(slot(kid), Y, with);
                let base = self.base(slot(kid), with);
                above = above.max(base);
                below = below.max(min - base);
            }
            return above + below;
        }
        if axis_of(kind) != Some(axis) {
            let mut widest = 0.0f64;
            for &kid in kids {
                widest = widest.max(self.least_span(slot(kid), axis, with));
            }
            return widest;
        }
        let mut sum = 0.0f64;
        for &kid in kids {
            sum += self.least_span(slot(kid), axis, with);
        }
        sum + self.gap(n) * kids.len().saturating_sub(1) as f64
    }

    fn least_grid_content(
        &mut self,
        n: usize,
        columns: Columns,
        kids: &[Id],
        axis: usize,
        with: &mut dyn Measure,
    ) -> f64 {
        let gap = self.gap(n);
        if axis == X {
            let mut widest = 0.0f64;
            for &kid in kids {
                widest = widest.max(self.least_span(slot(kid), X, with));
            }
            return match columns {
                Columns::Count(count) => {
                    let count = f64::from(count.max(1));
                    widest * count + gap * (count - 1.0)
                }
                Columns::Smallest(_) => widest,
            };
        }
        let count = self.columns(n, columns);
        let gaps = gap * (kids.len().div_ceil(count) - 1) as f64;
        let mut total = gaps;
        for row in kids.chunks(count) {
            let tallest = row
                .iter()
                .map(|&kid| self.least_span(slot(kid), Y, with))
                .fold(0.0f64, f64::max);
            total += tallest;
        }
        total
    }

    /// How many columns a grid has at the width it was given.
    fn columns(&self, n: usize, columns: Columns) -> usize {
        match columns {
            Columns::Count(count) => usize::from(count.max(1)),
            Columns::Smallest(units) => {
                let gap = self.gap(n);
                let one = (self.px(units) + gap).max(1.0);
                ((self.inner(n, X) + gap + 1e-6) / one)
                    .floor()
                    .clamp(1.0, MOST_COLUMNS) as usize
            }
        }
    }

    /// The room inside the pad.
    fn inner(&self, n: usize, axis: usize) -> f64 {
        let pads: f64 = self.pads(n, axis).iter().sum();
        (f64::from(self.nodes[n].size[axis]) - pads).max(0.0)
    }

    /// Gives a node its size, and the ones inside it their size and place.
    pub(super) fn arrange(&mut self, n: usize, axis: usize, size: i32, with: &mut dyn Measure) {
        let kind = self.kind_now(n);
        let node = &mut self.nodes[n];
        if node.size[axis] == size {
            return;
        }
        self.visited += 1;
        node.size[axis] = size;
        node.stale = true;
        if axis == X {
            node.dirty = false;
            node.span[Y] = None;
            node.least_span[Y] = None;
            node.size[Y] = -1;
        }
        let Some(mut kind) = kind else {
            if axis == X {
                self.wrap(n);
            }
            return;
        };
        let inner = self.inner(n, axis);
        let pads = self.pads(n, axis);
        let kids = std::mem::take(&mut self.nodes[n].kids);
        let mut inside = size;
        if kind == Kind::Labels {
            self.nodes[n].inside[axis] = inside;
            if axis == X {
                for &kid in &kids {
                    let k = slot(kid);
                    let w = self.span(k, X, with).natural.min(inner).max(0.0);
                    self.nodes[k].at[X] = 0;
                    self.arrange(k, X, whole(w) as i32, with);
                }
            } else {
                let inner_x = self.inner(n, X);
                self.place_labels(n, &kids, inner_x, inner, with);
            }
            self.nodes[n].kids = kids;
            return;
        }
        let first = self.room.spots.len();
        if kind == Kind::Own
            && !kids.is_empty()
            && self.own_spots(n, &kids, axis, inner, with).is_none()
        {
            // It had a bug just now, and is laid out once more after this.
            kind = Kind::Column;
        }
        match kind {
            Kind::Own => {}
            Kind::Grid(columns) => self.cells(n, columns, &kids, axis, inner, with),
            _ if axis_of(kind) == Some(axis) => {
                let used = self.line(n, kind, &kids, axis, inner, with);
                if matches!(kind, Kind::Scroll { .. }) && used > inner {
                    inside = (used + pads[0] + pads[1]).min(1e9) as i32;
                }
            }
            _ => {
                let align = self.nodes[n].values.align;
                let (align, stretch) = match (kind, axis) {
                    (Kind::Stack, Y) => (self.nodes[n].values.justify.as_align(), false),
                    (_, X) => (align.unwrap_or(Align::Start), align.is_none()),
                    _ => (align.unwrap_or(Align::Centre), false),
                };
                let line = kind == Kind::Row && align == Align::Baseline;
                let mut lowest = 0.0f64;
                for &kid in kids.iter().filter(|_| line) {
                    lowest = lowest.max(self.base(slot(kid), with));
                }
                for &kid in &kids {
                    let mut spot = self.across(slot(kid), axis, inner, align, stretch, with);
                    if line {
                        spot.0 = lowest - self.base(slot(kid), with);
                    }
                    self.room.spots.push(spot);
                }
            }
        }
        self.nodes[n].inside[axis] = inside;
        for (i, &kid) in kids.iter().enumerate() {
            let (start, length) = self.room.spots[first + i];
            // Edges are rounded and not sizes, so neighbours touch.
            let from = whole(pads[0] + start).min(1e9);
            let to = whole(pads[0] + start + length).min(1e9);
            let length = (to - from) as i32;
            let at = if axis == X && self.right_to_left {
                inside - to as i32
            } else {
                from as i32
            };
            self.nodes[slot(kid)].at[axis] = at;
            self.arrange(slot(kid), axis, length, with);
        }
        self.room.spots.truncate(first);
        self.nodes[n].kids = kids;
    }

    /// The height of a text follows from its width. Asks for it when the text needs more than one try.
    fn wrap(&mut self, n: usize) {
        if !self.is_text(n) {
            return;
        }
        let own = self.nodes[n].own.unwrap_or_default();
        let width = self.inner(n, X) as i32;
        self.nodes[n].tall = own[Y];
        self.nodes[n].shrunk = 1.0;
        // Nobody sees a text without any width, and one letter on each line would only push the others away.
        if width <= 0 {
            return;
        }
        if self.wants_shrink(n) {
            self.shrink_asks.push((self.nodes[n].id, width));
        } else if width < own[X] {
            self.asks.push((self.nodes[n].id, width));
        }
    }

    /// Start and length of a child across the direction of its parent, in a room of `inner`.
    fn across(
        &mut self,
        kid: usize,
        axis: usize,
        inner: f64,
        align: Align,
        stretch: bool,
        with: &mut dyn Measure,
    ) -> (f64, f64) {
        let length = match self.nodes[kid].values.size[axis] {
            Size::Fill(_) => inner,
            Size::Part(part) => part_of(inner, part),
            Size::Fit if stretch && !self.is_image(kid) => inner,
            Size::Fit | Size::Fixed(_) | Size::Least => {
                let span = self.span(kid, axis, with);
                span.natural.min(inner.max(span.least))
            }
        };
        let length = limit(length, self.limits(kid, axis));
        let free = (inner - length).max(0.0);
        let start = match align {
            Align::Start | Align::Baseline => 0.0,
            Align::Centre => free / 2.0,
            Align::End => free,
        };
        (start, length)
    }

    /// Puts start and length of children one after the other into `spots`, and gives how much room they use.
    fn line(
        &mut self,
        n: usize,
        kind: Kind,
        kids: &[Id],
        axis: usize,
        inner: f64,
        with: &mut dyn Measure,
    ) -> f64 {
        let scrolls = matches!(kind, Kind::Scroll { .. });
        let rest = self.nodes[n].rest.map(|pixels| pixels as f64);
        let mut gap = self.gap(n);
        let gaps = gap * kids.len().saturating_sub(1) as f64;
        let usable = (inner - gaps - rest[0] - rest[1]).max(0.0);
        // The gaps of a scroll go past its edge, so they take nothing from a part of it.
        let whole_room = if scrolls { inner } else { usable };
        let floor_words = !scrolls && self.nodes[n].least_span[axis].is_some();
        let mut lengths = self.lengths(kids, axis, usable, whole_room, scrolls, floor_words, with);
        if scrolls {
            // Each on its own, so that a row of a list has the same height wherever it is.
            lengths
                .iter_mut()
                .for_each(|length| *length = whole(*length));
        }
        let used = lengths.iter().sum::<f64>() + gaps + rest[0] + rest[1];
        let free = (inner - used).max(0.0);
        let mut at = rest[0]
            + match self.nodes[n].values.justify {
                Justify::Start => 0.0,
                Justify::Centre => free / 2.0,
                Justify::End => free,
                Justify::Between => {
                    gap += if kids.len() > 1 {
                        free / (kids.len() - 1) as f64
                    } else {
                        0.0
                    };
                    0.0
                }
            };
        for length in lengths.drain(..) {
            self.room.spots.push((at, length));
            at += length + gap;
        }
        self.room.lengths = lengths;
        used
    }

    /// `whole_room` is what a `Part` is a part of.
    #[allow(clippy::too_many_arguments)]
    fn lengths(
        &mut self,
        kids: &[Id],
        axis: usize,
        usable: f64,
        whole_room: f64,
        scrolls: bool,
        floor_words: bool,
        with: &mut dyn Measure,
    ) -> Vec<f64> {
        let mut lengths = std::mem::take(&mut self.room.lengths);
        let mut line = std::mem::take(&mut self.room.line);
        // What fits without giving way, and the ones that take what is left.
        let mut used = 0.0;
        let fillers = &mut line.fillers;
        fillers.clear();
        for (i, &kid) in kids.iter().enumerate() {
            let kid = slot(kid);
            let span = self.span(kid, axis, with);
            let length = if let Some(share) = self.share(kid, axis) {
                fillers.push((i, share, span));
                0.0
            } else if let Size::Part(part) = self.nodes[kid].values.size[axis] {
                limit(part_of(whole_room, part), self.limits(kid, axis))
            } else {
                span.natural
            };
            used += length;
            lengths.push(length);
        }
        let use_floor = floor_words && {
            let mut floor_sum = 0.0;
            for (i, &kid) in kids.iter().enumerate() {
                let k = slot(kid);
                if matches!(self.nodes[k].values.size[axis], Size::Part(_)) {
                    floor_sum += lengths[i];
                } else {
                    let span = self.span(k, axis, with);
                    floor_sum += self.nodes[k].least_span[axis]
                        .unwrap_or(span.least)
                        .max(span.least);
                }
            }
            floor_sum <= usable + 1e-3
        };
        if !scrolls {
            // Something with words in it that takes what is left doesn't vanish next to a long text.
            let quarter = usable / 4.0 / fillers.len().max(1) as f64;
            let kept: f64 = fillers
                .iter()
                .map(|&(i, _, span)| {
                    let base = span.natural.min(quarter).max(span.least);
                    if use_floor {
                        let k = slot(kids[i]);
                        base.max(self.nodes[k].least_span[axis].unwrap_or(span.least))
                    } else {
                        base
                    }
                })
                .sum();
            if used + kept > usable + 1e-3 {
                self.shrink(
                    kids,
                    axis,
                    usable - kept,
                    use_floor,
                    &mut lengths,
                    &mut line,
                    with,
                );
                used = lengths.iter().sum();
            }
        }
        line.takers.clear();
        for &(i, weight, span) in &line.fillers {
            let k = slot(kids[i]);
            let most = self.limits(k, axis).1;
            let least = if scrolls {
                span.natural
            } else if use_floor {
                self.nodes[k].least_span[axis]
                    .unwrap_or(span.least)
                    .max(span.least)
            } else {
                span.least
            };
            line.takers.push(Taker {
                weight,
                least,
                most: most.max(least),
            });
        }
        let level = level(usable - used, &line.takers, &mut line.turns);
        for ((i, ..), t) in line.fillers.iter().zip(&line.takers) {
            lengths[*i] = limit(level * t.weight, (t.least, t.most));
        }
        self.room.line = line;
        lengths
    }

    /// Makes the longest children shorter until all fit in `room`.
    #[allow(clippy::too_many_arguments)]
    fn shrink(
        &mut self,
        kids: &[Id],
        axis: usize,
        room: f64,
        use_floor: bool,
        lengths: &mut [f64],
        line: &mut Line,
        with: &mut dyn Measure,
    ) {
        let mut fixed = 0.0;
        let Line {
            takers,
            turns,
            places,
            ..
        } = line;
        takers.clear();
        places.clear();
        for (i, &kid) in kids.iter().enumerate() {
            let k = slot(kid);
            let span = self.span(k, axis, with);
            let floor = if use_floor {
                self.nodes[k].least_span[axis]
                    .unwrap_or(span.least)
                    .max(span.least)
            } else {
                span.least
            };
            let gives_way = self.nodes[k].values.size[axis] == Size::Fit && floor < lengths[i];
            if gives_way {
                takers.push(Taker {
                    weight: 1.0,
                    least: floor,
                    most: lengths[i],
                });
                places.push(i);
            } else {
                fixed += lengths[i];
            }
        }
        let level = level(room - fixed, takers, turns);
        for (&mut i, t) in places.iter_mut().zip(takers) {
            lengths[i] = limit(level, (t.least, t.most));
        }
    }

    /// Puts start and length of each child in the cells of a grid into `spots`.
    fn cells(
        &mut self,
        n: usize,
        columns: Columns,
        kids: &[Id],
        axis: usize,
        inner: f64,
        with: &mut dyn Measure,
    ) {
        let count = self.columns(n, columns);
        let gap = self.gap(n);
        if axis == X {
            let align = self.nodes[n].values.align;
            let cell = ((inner - gap * (count - 1) as f64) / count as f64).max(0.0);
            for (i, &kid) in kids.iter().enumerate() {
                let align_or = align.unwrap_or(Align::Start);
                let (start, length) =
                    self.across(slot(kid), X, cell, align_or, align.is_none(), with);
                let start = (i % count) as f64 * (cell + gap) + start;
                self.room.spots.push((start, length));
            }
            return;
        }
        let mut tall = std::mem::take(&mut self.room.lengths);
        tall.clear();
        for row in kids.chunks(count) {
            tall.push(
                row.iter()
                    .map(|&kid| self.span(slot(kid), Y, with).natural)
                    .fold(0.0, f64::max),
            );
        }
        let used = tall.iter().sum::<f64>() + gap * tall.len().saturating_sub(1) as f64;
        let free = (inner - used).max(0.0);
        let (mut at, more) = match self.nodes[n].values.justify {
            Justify::Start => (0.0, 0.0),
            Justify::Centre => (free / 2.0, 0.0),
            Justify::End => (free, 0.0),
            Justify::Between => (
                0.0,
                if tall.len() > 1 {
                    free / (tall.len() - 1) as f64
                } else {
                    0.0
                },
            ),
        };
        for (row, tall) in kids.chunks(count).zip(tall.drain(..)) {
            for &kid in row {
                let (start, length) = self.across(slot(kid), Y, tall, Align::Start, false, with);
                self.room.spots.push((at + start, length));
            }
            at += tall + gap + more;
        }
        self.room.lengths = tall;
    }
}

fn part_of(room: f64, part: f32) -> f64 {
    if part.is_finite() {
        room * f64::from(part).clamp(0.0, 1e3)
    } else {
        0.0
    }
}
