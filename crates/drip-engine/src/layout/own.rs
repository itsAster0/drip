//! A layout that isn't ours: a function outside says where the parts go. docs/open.md says what it gets and what holds for it.

use super::solve::{X, Y, limit, up, whole};
use super::{Align, Columns, Id, Kind, Measure, Size, Tree, slot};

/// Where one child of [`Kind::Labels`] sits relative to `(x, y)` in units (from reading start and from top).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LabelAnchor {
    pub x: f64,
    pub y: f64,
    pub across: Align,
    /// 0 = above, 1 = centre, 2 = below.
    pub down: u8,
}

/// Cached anchors of a [`Kind::Labels`] node for a given `(width, height)` in units.
#[derive(Default)]
pub(super) struct LabelsCache {
    size: [f64; 2],
    anchors: Vec<LabelAnchor>,
}

/// So many bugs with the same function, and it isn't asked any more.
const MOST_BUGS: u8 = 3;

/// What the function is asked, along one way. Lengths are units.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Area {
    /// Nothing asks how much it would like to have.
    pub room: Option<f64>,
    pub gap: f64,
    pub parts: Vec<Piece>,
}

/// One of the parts to place.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Piece {
    pub wants: f64,
    /// It can't get smaller.
    pub least: f64,
    /// Across: smallest width that keeps every word inside unbroken (0 without wrapping text, or for down).
    pub word: f64,
    /// It takes what is left.
    pub fills: bool,
    /// Which part of the room it takes, or 0.
    pub part: f64,
    /// Nothing says how large it is, so it may as well be larger.
    pub bends: bool,
    /// Down: from its top to its first line of writing.
    pub base: f64,
    /// Down: where it is across, from where reading begins, and how wide.
    pub at: f64,
    pub size: f64,
}

/// What the function said: start and length of each part, and how much room it takes when that is more than the parts do.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Placed {
    pub parts: Vec<[f64; 2]>,
    pub size: f64,
}

impl Placed {
    /// How much room it takes.
    fn length(&self) -> f64 {
        let ends = self.parts.iter().map(|[at, size]| at + size.max(0.0));
        ends.fold(self.size.max(0.0), f64::max)
    }
}

/// The questions about one way.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Asks {
    /// How much it would like to have.
    Wants,
    /// How much it needs, when each part is as small as it can be.
    Least,
    /// Where everything goes in so much room, in pixels.
    Room(f64),
}

/// What is known about a node with a layout of its own.
#[derive(Default)]
pub(super) struct Own {
    ways: [Known; 2],
    bugs: u8,
    /// It had a bug, so its parts are below each other until something about it changes.
    broken: bool,
}

/// The last answers for one way, all for the same parts.
#[derive(Default)]
struct Known {
    gap: f64,
    parts: Vec<Piece>,
    wants: Option<Placed>,
    least: Option<Placed>,
    /// For so many units, as the answer is in units too: with another display size the same pixels are other units.
    room: Option<(f64, Placed)>,
}

impl Tree {
    /// The kind that counts now. After a bug it's a column, so that everything in it can still be seen.
    pub(super) fn kind_now(&self, n: usize) -> Option<Kind> {
        match self.nodes[n].kind {
            Some(Kind::Own) if self.is_broken(n) => Some(Kind::Column),
            kind => kind,
        }
    }

    fn is_broken(&self, n: usize) -> bool {
        self.paint[n].own.as_ref().is_some_and(|it| it.broken)
    }

    /// The function is another one, or what it read has changed. So all it said is out of date.
    pub fn arrange_again(&mut self, id: Id) {
        let Ok(n) = self.known(id) else { return };
        if self.paint[n].own.take().is_some() {
            self.mark_dirty(id);
        }
    }

    /// The `at` function of a `labels` node or what it read has changed, so re-place its labels.
    pub fn labels_again(&mut self, id: Id) {
        let Ok(n) = self.known(id) else { return };
        self.paint[n].labels = None;
        self.mark_dirty(id);
    }

    /// Places children of a [`Kind::Labels`] node at `(x, y)` anchors, clamping inside the box and hiding overlapping later labels.
    pub(super) fn place_labels(
        &mut self,
        n: usize,
        kids: &[Id],
        inner_x: f64,
        inner_y: f64,
        with: &mut dyn Measure,
    ) {
        let id = self.nodes[n].id;
        let unit = f64::from(self.unit).max(f64::MIN_POSITIVE);
        let width_u = inner_x / unit;
        let height_u = inner_y / unit;
        let cached = self
            .paint[n]
            .labels
            .as_ref()
            .is_some_and(|c| c.size == [width_u, height_u]);
        if !cached {
            let anchors = if inner_x > 0.0 && inner_y > 0.0 {
                with.anchors(id, width_u, height_u).unwrap_or_default()
            } else {
                Vec::new()
            };
            self.paint[n].labels = Some(Box::new(LabelsCache {
                size: [width_u, height_u],
                anchors,
            }));
        }
        let anchors = self.paint[n]
            .labels
            .as_ref()
            .map(|c| c.anchors.clone())
            .unwrap_or_default();
        let pads_x = self.pads(n, X);
        let pads_y = self.pads(n, Y);
        let inside_x = self.nodes[n].inside[X];
        let gap = if self.gap(n) > 0.0 {
            self.gap(n)
        } else {
            whole(self.px(2.0))
        };
        let mut kept: Vec<[f64; 4]> = Vec::with_capacity(kids.len());
        for (i, &kid) in kids.iter().enumerate() {
            let k = slot(kid);
            let Some(&anchor) = anchors.get(i) else {
                self.hide_label(k, with);
                continue;
            };
            if !anchor.x.is_finite()
                || !anchor.y.is_finite()
                || anchor.x.abs() > 100_000.0
                || anchor.y.abs() > 100_000.0
            {
                self.hide_label(k, with);
                continue;
            }
            let cw = self.span(k, X, with).natural.min(inner_x).max(0.0);
            let ch = self.span(k, Y, with).natural.max(0.0);
            let ax = anchor.x * unit;
            let ay = anchor.y * unit;
            let left = match anchor.across {
                Align::Centre => ax - cw / 2.0,
                Align::End => ax - cw,
                _ => ax,
            };
            let top = match anchor.down {
                0 => ay - ch,
                1 => ay - ch / 2.0,
                _ => ay,
            };
            let left = left.clamp(0.0, (inner_x - cw).max(0.0));
            let top = top.clamp(0.0, (inner_y - ch).max(0.0));
            let right = left + cw;
            let bottom = top + ch;
            let collides = kept.iter().any(|&[kl, kt, kr, kb]| {
                left < kr + gap && right + gap > kl && top < kb + gap && bottom + gap > kt
            });
            if collides {
                self.hide_label(k, with);
                continue;
            }
            kept.push([left, top, right, bottom]);
            let from_x = whole(pads_x[0] + left).min(1e9);
            let to_x = whole(pads_x[0] + right).min(1e9);
            let len_x = (to_x - from_x).max(0.0) as i32;
            let at_x = if self.right_to_left {
                inside_x - to_x as i32
            } else {
                from_x as i32
            };
            self.nodes[k].at[X] = at_x;
            self.nodes[k].stale = true;
            if self.nodes[k].size[X] != len_x {
                self.arrange(k, X, len_x, with);
            }
            let from_y = whole(pads_y[0] + top).min(1e9);
            let to_y = whole(pads_y[0] + bottom).min(1e9);
            let len_y = (to_y - from_y).max(0.0) as i32;
            self.nodes[k].at[Y] = from_y as i32;
            self.arrange(k, Y, len_y, with);
        }
    }

    fn hide_label(&mut self, k: usize, with: &mut dyn Measure) {
        self.nodes[k].at = [0, 0];
        self.nodes[k].stale = true;
        self.arrange(k, X, 0, with);
        self.arrange(k, Y, 0, with);
    }

    /// After a change of what is in it, one with a bug gets another chance.
    pub(super) fn try_own_again(&mut self, n: usize) {
        if let Some(own) = &mut self.paint[n].own {
            own.broken = own.bugs >= MOST_BUGS;
        }
    }

    /// These are columns for now.
    pub(super) fn break_own(&mut self, failed: &[Id]) {
        for &id in failed {
            if let Some(own) = &mut self.paint[slot(id)].own {
                own.broken = true;
            }
        }
    }

    /// The room for what is in it, as for any other kind: what it wants and what it needs. Pixels.
    pub(super) fn own_content(
        &mut self,
        n: usize,
        kids: &[Id],
        axis: usize,
        with: &mut dyn Measure,
    ) -> Option<(f64, f64)> {
        self.look_at_parts(n, kids, axis, with);
        let unit = f64::from(self.unit);
        let wants = self.own_answer(n, axis, Asks::Wants, with)?.length() * unit;
        // How short it can get only matters when a part of it can be shorter.
        let own = self.paint[n].own.as_ref()?;
        let gives_way = |it: &Piece| it.least < it.wants || it.fills || it.part > 0.0;
        if axis == Y && !own.ways[axis].parts.iter().any(gives_way) {
            return Some((wants, wants));
        }
        let least = self.own_answer(n, axis, Asks::Least, with)?.length() * unit;
        Some((wants, least.min(wants)))
    }

    /// Puts start and length of each part into `spots`.
    pub(super) fn own_spots(
        &mut self,
        n: usize,
        kids: &[Id],
        axis: usize,
        inner: f64,
        with: &mut dyn Measure,
    ) -> Option<()> {
        self.look_at_parts(n, kids, axis, with);
        let unit = f64::from(self.unit);
        let known = &self.paint[n].own.as_ref()?.ways[axis];
        let shares = known.parts.iter().any(|it| it.fills || it.part > 0.0);
        // It said already where everything goes when it gets what it wants.
        let as_wanted = known
            .wants
            .as_ref()
            .is_some_and(|it| !shares && (it.length() * unit - inner).abs() < 1e-6);
        let asks = if as_wanted {
            Asks::Wants
        } else {
            Asks::Room(inner)
        };
        let mut spots = std::mem::take(&mut self.room.spots);
        let placed = self.own_answer(n, axis, asks, with);
        let good = placed.map(|placed| {
            spots.extend(
                placed
                    .parts
                    .iter()
                    .map(|[at, size]| (at * unit, size.max(0.0) * unit)),
            );
        });
        self.room.spots = spots;
        good
    }

    /// Looks at the parts. When something about them is different, the old answers go.
    fn look_at_parts(&mut self, n: usize, kids: &[Id], axis: usize, with: &mut dyn Measure) {
        let unit = f64::from(self.unit);
        let mut parts = std::mem::take(&mut self.room.pieces);
        parts.clear();
        let from = self.pads(n, X)[0];
        for &kid in kids {
            let k = slot(kid);
            let span = self.span(k, axis, with);
            let base = if axis == Y { self.base(k, with) } else { 0.0 };
            let node = &self.nodes[k];
            let size = node.values.size[axis];
            let (at, wide) = if axis == Y {
                let (at, wide) = (node.at[X], node.size[X]);
                let start = if self.right_to_left {
                    self.nodes[n].inside[X] - at - wide
                } else {
                    at
                };
                (f64::from(start) - from, f64::from(wide))
            } else {
                (0.0, 0.0)
            };
            let word = if axis == X {
                self.word_span(k, with).unwrap_or(0.0).min(span.natural) / unit
            } else {
                0.0
            };
            parts.push(Piece {
                wants: span.natural / unit,
                least: span.least / unit,
                word,
                fills: self.share(k, axis).is_some(),
                part: match size {
                    Size::Part(part) if part.is_finite() => f64::from(part).clamp(0.0, 1e3),
                    _ => 0.0,
                },
                bends: size == Size::Fit && !self.is_image(k),
                base: base / unit,
                at: at / unit,
                size: wide / unit,
            });
        }
        let gap = self.gap(n) / unit;
        let known = &mut self.paint[n].own.get_or_insert_default().ways[axis];
        if known.gap != gap || known.parts != parts {
            *known = Known {
                gap,
                parts: std::mem::replace(&mut parts, std::mem::take(&mut known.parts)),
                ..Known::default()
            };
        }
        self.room.pieces = parts;
    }

    /// Smallest width of `n` (pixels) that keeps every word inside unbroken, or nothing when there is no text to break.
    fn word_span(&mut self, n: usize, with: &mut dyn Measure) -> Option<f64> {
        if matches!(self.nodes[n].values.size[X], Size::Fixed(_)) {
            return None;
        }
        let pads: f64 = self.pads(n, X).iter().sum();
        let limits = self.limits(n, X);
        let inner = match self.kind_now(n) {
            None => {
                let word = self.nodes[n].word.unwrap_or(0);
                (self.is_text(n) && word > 0).then(|| f64::from(word))?
            }
            Some(Kind::Scroll { across: true } | Kind::Space) => return None,
            Some(kind) => {
                let kids = std::mem::take(&mut self.nodes[n].kids);
                let found = match kind {
                    Kind::Row => {
                        let mut any = false;
                        let mut sum = 0.0f64;
                        for &kid in &kids {
                            let k = slot(kid);
                            let least = self.span(k, X, with).least;
                            if let Some(word) = self.word_span(k, with) {
                                any = true;
                                sum += word.max(least);
                            } else {
                                sum += least;
                            }
                        }
                        let gaps = self.gap(n) * kids.len().saturating_sub(1) as f64;
                        any.then_some(sum + gaps)
                    }
                    Kind::Grid(columns) => {
                        let mut widest: Option<f64> = None;
                        for &kid in &kids {
                            if let Some(word) = self.word_span(slot(kid), with) {
                                widest = Some(widest.map_or(word, |best| best.max(word)));
                            }
                        }
                        widest.map(|word| match columns {
                            Columns::Count(count) => {
                                let count = f64::from(count.max(1));
                                word * count + self.gap(n) * (count - 1.0)
                            }
                            Columns::Smallest(_) => word,
                        })
                    }
                    Kind::Column
                    | Kind::Box
                    | Kind::Stack
                    | Kind::Scroll { across: false }
                    | Kind::Own
                    | Kind::Labels => {
                        let mut widest: Option<f64> = None;
                        for &kid in &kids {
                            if let Some(word) = self.word_span(slot(kid), with) {
                                widest = Some(widest.map_or(word, |best| best.max(word)));
                            }
                        }
                        widest
                    }
                    Kind::Scroll { across: true } | Kind::Space => None,
                };
                self.nodes[n].kids = kids;
                found?
            }
        };
        Some(limit(up(inner) + pads, limits))
    }

    /// Asks the function, unless the answer is known. Nothing when it has a bug, and then the whole tree is laid out once more.
    fn own_answer(
        &mut self,
        n: usize,
        axis: usize,
        asks: Asks,
        with: &mut dyn Measure,
    ) -> Option<&Placed> {
        let (id, unit) = (self.nodes[n].id, f64::from(self.unit));
        let own = self.paint[n].own.as_mut()?;
        if own.broken {
            return None;
        }
        let known = &mut own.ways[axis];
        let is_known = match asks {
            Asks::Wants => known.wants.is_some(),
            Asks::Least => known.least.is_some(),
            Asks::Room(room) => known.room.as_ref().is_some_and(|it| it.0 == room / unit),
        };
        if !is_known {
            self.visited += 1;
            let mut area = Area {
                room: match asks {
                    Asks::Wants => None,
                    Asks::Least => Some(0.0),
                    Asks::Room(room) => Some(room / unit),
                },
                gap: known.gap,
                parts: known.parts.clone(),
            };
            if asks == Asks::Least {
                for part in &mut area.parts {
                    (part.wants, part.part) = (part.least, 0.0);
                    (part.fills, part.bends) = (false, false);
                }
            }
            let count = area.parts.len();
            let placed = with.place(id, axis == Y, area);
            let is_good = |it: &Placed| {
                let numbers = it.parts.iter().flatten().chain([&it.size]);
                it.parts.len() == count && numbers.copied().all(f64::is_finite)
            };
            let Some(placed) = placed.filter(is_good) else {
                own.bugs = own.bugs.saturating_add(1);
                own.broken = true;
                self.failed.push(id);
                return None;
            };
            match asks {
                Asks::Wants => known.wants = Some(placed),
                Asks::Least => known.least = Some(placed),
                Asks::Room(room) => known.room = Some((room / unit, placed)),
            }
        }
        match asks {
            Asks::Wants => known.wants.as_ref(),
            Asks::Least => known.least.as_ref(),
            Asks::Room(_) => known.room.as_ref().map(|it| &it.1),
        }
    }
}
