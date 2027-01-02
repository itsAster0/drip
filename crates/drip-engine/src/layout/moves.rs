//! What moves without the engine: values that follow a track, and places where a part comes to rest. The renderer gets all of it as data
//! in advance, so nothing here runs in a frame.

use super::solve::{X, Y};
use super::wire::{Limited, Mistake, Reader, Wire, get_short, put_short};
use super::write::{change, start};
use super::{Id, Kind, Refused, ShaderUniform, Tree, WINDOW, hears, slot};

/// The part of a box that changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Changes {
    Opacity,
    Scale,
    /// Pixels to the right.
    Across,
    /// Pixels down.
    Down,
    /// Degrees, clockwise around the middle.
    Turn,
    /// Pixels hidden at the top edge.
    CutTop,
    /// Pixels hidden at the bottom edge.
    CutBottom,
    /// How far an `outline` is on its way from the first path to the second, from 0 to 1.
    Outline,
    /// Value of an effect in `effects`, by its 0-based index (`0..8`).
    Effect(u8),
}

/// What a track runs along.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Along {
    /// Milliseconds since it was told. Another number begins it again.
    Time(u32),
    /// How far a finger has moved this box to the right, in pixels, and where the box rests.
    FingerAcross(Id),
    /// The same down.
    FingerDown(Id),
    /// How far this scroll is from its left or its top, in pixels.
    Scroll(Id),
    /// How far the phone's back gesture is, from 0 to 1.
    Back,
    /// How far what goes along with the scrolls in this box has gone away, in pixels. See [`Tree::set_slip`].
    Slip(Id),
    /// What a plugin sent last with an event, by a number for that event. Only its sender knows the unit, and it begins at 0. See
    /// [`Tree::set_event`].
    Event(u32),
    /// How far a pager is across its pages, where 1.0 is one page.
    Pages(Id),
}

impl Along {
    fn source(self) -> Option<Id> {
        match self {
            Along::Time(_) | Along::Back | Along::Event(_) => None,
            Along::FingerAcross(id)
            | Along::FingerDown(id)
            | Along::Scroll(id)
            | Along::Slip(id)
            | Along::Pages(id) => Some(id),
        }
    }
}

/// One value of a box that follows a track.
#[derive(Clone, PartialEq, Debug)]
pub struct Follow {
    pub what: Changes,
    pub along: Along,
    /// After the last point it begins again at the first one.
    pub again: bool,
    /// Where on the way, and the value there. In between it goes straight, and outside it stays at the last one. Without any point the
    /// value is the way itself.
    pub points: Vec<[f32; 2]>,
}

/// How large a number of a track can be. As far as a place, because a header in a long list has a track there.
const MOST: f32 = super::FAR as f32;

fn limited(number: f32) -> f32 {
    if number.is_nan() {
        0.0
    } else {
        number.clamp(-MOST, MOST)
    }
}

/// Limits track points to `[-MOST, MOST]`, sorts by place, and keeps at most `u16::MAX`.
pub(crate) fn normalize_points(points: &mut Vec<[f32; 2]>) {
    for number in points.iter_mut().flatten() {
        *number = limited(*number);
    }
    points.sort_by(|a, b| a[0].total_cmp(&b[0]));
    points.truncate(u16::MAX as usize);
}

pub(super) fn put_track(along: Along, again: bool, points: &[[f32; 2]], out: &mut Vec<u8>) {
    let (kind, source) = match along {
        Along::Time(run) => (0u8, run),
        Along::FingerAcross(id) => (1, id),
        Along::FingerDown(id) => (2, id),
        Along::Scroll(id) => (3, id),
        Along::Back => (4, 0),
        Along::Slip(id) => (5, id),
        Along::Event(number) => (6, number),
        Along::Pages(id) => (7, id),
    };
    kind.put(out);
    source.put(out);
    again.put(out);
    put_short(points, out);
}

pub(super) fn get_track(r: &mut Reader) -> Result<(Along, bool, Vec<[f32; 2]>), Mistake> {
    let at = r.at;
    let (kind, source) = (u8::get(r)?, u32::get(r)?);
    let along = match kind {
        0 => Along::Time(source),
        1 => Along::FingerAcross(source),
        2 => Along::FingerDown(source),
        3 => Along::Scroll(source),
        4 => Along::Back,
        5 => Along::Slip(source),
        6 => Along::Event(source),
        7 => Along::Pages(source),
        _ => return r.wrong(at, "an unknown way of a track"),
    };
    let again = bool::get(r)?;
    let at = r.at;
    let points: Vec<[f32; 2]> = get_short(r)?;
    if points.iter().flatten().any(|it| it.abs() > MOST) {
        return r.wrong(at, "a number outside its limits");
    }
    if points.windows(2).any(|it| it[0][0] > it[1][0]) {
        return r.wrong(at, "points that aren't in order");
    }
    if kind == 0 && points.is_empty() {
        return r.wrong(at, "a time without points");
    }
    Ok((along, again, points))
}

impl Wire for Follow {
    fn put(&self, out: &mut Vec<u8>) {
        match self.what {
            Changes::Opacity => 0u8.put(out),
            Changes::Scale => 1u8.put(out),
            Changes::Across => 2u8.put(out),
            Changes::Down => 3u8.put(out),
            Changes::Turn => 4u8.put(out),
            Changes::CutTop => 5u8.put(out),
            Changes::CutBottom => 6u8.put(out),
            Changes::Outline => 7u8.put(out),
            Changes::Effect(which) => {
                8u8.put(out);
                which.within(0, 7).put(out);
            }
        }
        put_track(self.along, self.again, &self.points, out);
    }

    fn get(r: &mut Reader) -> Result<Self, Mistake> {
        let at = r.at;
        let what = match u8::get(r)? {
            0 => Changes::Opacity,
            1 => Changes::Scale,
            2 => Changes::Across,
            3 => Changes::Down,
            4 => Changes::Turn,
            5 => Changes::CutTop,
            6 => Changes::CutBottom,
            7 => Changes::Outline,
            8 => Changes::Effect(u8::get_within(r, 0, 7)?),
            _ => return r.wrong(at, "an unknown value that follows"),
        };
        let (along, again, points) = get_track(r)?;
        Ok(Follow {
            what,
            along,
            again,
            points,
        })
    }
}

/// Where a part comes to rest when the finger lets go.
#[derive(Clone, PartialEq, Debug)]
pub enum Places {
    /// Pixels in the direction of reading, or down.
    At(Vec<f32>),
    /// Pixels (`false`) or parts of this node's size along its drag axis (`true`). `want` picks the closest stop after layout.
    Stops {
        stops: Vec<(bool, f32)>,
        want: Option<f32>,
    },
    /// Where each child of a scroll begins.
    Children,
    /// For a box: where it is, and as far down as it is tall, which is out of sight at the bottom of the window.
    Away,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Rest {
    pub places: Places,
    pub tick: bool,
    pub settle: u16,
    /// The number of the place where it is now.
    pub at: usize,
}

/// How far a bar can go away with the scrolls of a box, in pixels, and where it is. Only the renderer knows the way in between.
#[derive(Clone, Copy, Default)]
pub(super) struct Slip {
    pub height: f32,
    /// It has gone all the way, or goes there now.
    pub away: bool,
    /// The script wants it back.
    shows: bool,
    /// Takes the finger's vertical way before the scroll moves, in both directions.
    pub first: bool,
    /// Stays where the finger leaves it, and comes back only at the top of a page or with `show`.
    pub stay: bool,
}

#[derive(Default)]
pub(super) struct Moves {
    pub follows: Vec<Follow>,
    pub rest: Option<Rest>,
    /// Scroll thresholds in pixels, each with the engine's last known `past` state.
    pub marks: Vec<(i32, bool)>,
    /// Without a height there is none.
    pub slip: Slip,
    /// What the renderer has.
    pub follows_sent: Vec<Follow>,
    pub rest_sent: Option<(Vec<f32>, u16, bool, u16)>,
    pub marks_sent: Vec<(i32, bool)>,
    pub slip_sent: f32,
    pub slip_first_sent: bool,
    pub slip_stay_sent: bool,
}

impl Moves {
    /// The renderer has dropped the node.
    pub fn forget(&mut self) {
        self.follows_sent.clear();
        self.rest_sent = None;
        self.marks_sent.clear();
        self.slip_sent = 0.0;
        self.slip_first_sent = false;
        self.slip_stay_sent = false;
    }
}

impl Tree {
    /// For a box or holder, or for opacity on a text, counting or canvas. The numbers are as the renderer needs them, so whoever tells them
    /// turns them around where reading goes from right to left. A `Scroll` or a box that hears no drag, and one that isn't on the screen,
    /// changes nothing.
    pub fn set_follows(&mut self, id: Id, mut follows: Vec<Follow>) -> Result<(), Refused> {
        let n = self.known(id)?;
        let leaf_fade = self.nodes[n].kind.is_none() && self.can_fade(n);
        if id == WINDOW
            || matches!(self.nodes[n].kind, Some(Kind::Scroll { .. }))
            || self.nodes[n].kind.is_none() && !leaf_fade
        {
            return Err(Refused::OtherPart);
        }
        if leaf_fade && follows.iter().any(|it| it.what != Changes::Opacity) {
            return Err(Refused::OtherPart);
        }
        for follow in &mut follows {
            normalize_points(&mut follow.points);
        }
        follows.retain(|it| !matches!(it.along, Along::Time(_)) || !it.points.is_empty());
        follows.truncate(u8::MAX as usize);
        if self.moves(n, !follows.is_empty(), |moves| moves.follows = follows) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Something that follows this event goes to another place. The renderer glides there.
    pub fn set_event(&mut self, number: u32, value: f32) {
        self.told.retain(|it| it.0 != number);
        self.told.push((number, limited(value), false));
    }

    /// The numbers of the events that something follows which the renderer has.
    pub fn events(&self) -> Vec<u32> {
        let mut all = Vec::new();
        let mut add = |along: &Along| {
            if let Along::Event(number) = along
                && !all.contains(number)
            {
                all.push(*number);
            }
        };
        for &id in &self.movers {
            let moves = self
                .known(id)
                .ok()
                .and_then(|n| self.paint[n].moves.as_ref());
            for follow in moves.iter().flat_map(|it| &it.follows_sent) {
                add(&follow.along);
            }
        }
        for uniform in self.paints.now.iter().flat_map(|it| &it.uniforms) {
            if let ShaderUniform::Track(track) = uniform {
                add(&track.along);
            }
        }
        all
    }

    pub(super) fn write_events(&mut self, bare: bool, out: &mut Vec<u8>) {
        for (number, value, sent) in &mut self.told {
            if !*sent || bare {
                change::EVENT.put(out);
                number.put(out);
                value.put(out);
                *sent = true;
            }
        }
    }

    pub fn rest(&self, id: Id) -> Option<&Rest> {
        let n = self.known(id).ok()?;
        self.paint[n].moves.as_ref()?.rest.as_ref()
    }

    /// For a scroll, and for a box that hears drags one way.
    pub fn set_places(&mut self, id: Id, rest: Option<Rest>) -> Result<(), Refused> {
        let n = self.known(id)?;
        let scrolls = matches!(self.nodes[n].kind, Some(Kind::Scroll { .. }));
        let children = matches!(&rest, Some(rest) if rest.places == Places::Children);
        if id == WINDOW || self.nodes[n].kind.is_none() || children && !scrolls {
            return Err(Refused::OtherPart);
        }
        if self.moves(n, rest.is_some(), |moves| moves.rest = rest) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Scroll thresholds in pixels, each with whether the engine currently considers it past. One below 0 is how far the scroll has to go
    /// the other way, and with it whether it went down last.
    pub fn set_marks(&mut self, id: Id, mut marks: Vec<(i32, bool)>) -> Result<(), Refused> {
        let n = self.known(id)?;
        if !matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        for (place, _) in &mut marks {
            *place = (*place).clamp(-super::FAR, super::FAR);
        }
        marks.truncate(u16::MAX as usize);
        if self.moves(n, !marks.is_empty(), |moves| moves.marks = marks) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Lets a bar go away by up to so many pixels with the upright scrolls in this box, or with 0 no more. What follows it runs along
    /// [`Along::Slip`]. `away` is where a new one begins. With `first`, the bar takes the finger's way before the scroll moves. With
    /// `stay`, it rests where the finger leaves it instead of going to an end.
    pub fn set_slip(
        &mut self,
        id: Id,
        height: f32,
        away: bool,
        first: bool,
        stay: bool,
    ) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        let height = limited(height).max(0.0);
        let change = |moves: &mut Moves| {
            if moves.slip.height == 0.0 && moves.slip_sent == 0.0 {
                moves.slip.away = away;
            }
            moves.slip.height = height;
            moves.slip.first = first && height > 0.0;
            moves.slip.stay = stay && height > 0.0;
        };
        if self.moves(n, height > 0.0, change) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Brings it back.
    pub fn show_slip(&mut self, id: Id) {
        if let Ok(n) = self.known(id)
            && let Some(moves) = &mut self.paint[n].moves
        {
            (moves.slip.away, moves.slip.shows) = (false, true);
        }
    }

    /// Whether what goes along with the scrolls of this box is away.
    pub fn is_slipped(&self, id: Id) -> bool {
        let moves = self
            .known(id)
            .ok()
            .and_then(|n| self.paint[n].moves.as_ref());
        moves.is_some_and(|it| it.slip.away)
    }

    /// The renderer has brought it to one of its ends.
    pub(super) fn slipped(&mut self, n: usize, away: bool) {
        if let Some(moves) = &mut self.paint[n].moves {
            moves.slip.away = away && moves.slip.height > 0.0;
        }
    }

    /// Says whether there is something to change.
    fn moves(&mut self, n: usize, some: bool, change: impl FnOnce(&mut Moves)) -> bool {
        if self.paint[n].moves.is_none() {
            if !some {
                return false;
            }
            self.movers.push(self.nodes[n].id);
        }
        change(self.paint[n].moves.get_or_insert_default());
        true
    }

    /// The places as the renderer has them, from the smallest, each with its number for the script.
    pub(super) fn places(&self, n: usize) -> Vec<(f32, usize)> {
        let rest = self.paint[n].moves.as_ref().and_then(|it| it.rest.as_ref());
        let node = &self.nodes[n];
        let mut found: Vec<(f32, usize)> = match (rest.map(|it| &it.places), node.kind) {
            (None, _) => return Vec::new(),
            (Some(Places::At(places)), _) => {
                let mirrored =
                    self.right_to_left && self.paint[n].hears.now & hears::DRAG_ACROSS != 0;
                let way = if mirrored { -1.0 } else { 1.0 };
                places
                    .iter()
                    .map(|&at| limited(at * way))
                    .zip(0..)
                    .collect()
            }
            (Some(Places::Stops { stops, .. }), _) => {
                let across = self.paint[n].hears.now & hears::DRAG_ACROSS != 0;
                let axis = if across { X } else { Y };
                let span = node.size[axis] as f32;
                let mirrored = self.right_to_left && across;
                let way = if mirrored { -1.0 } else { 1.0 };
                stops
                    .iter()
                    .map(|&(is_part, value)| {
                        let pixels = if is_part { value * span } else { value };
                        limited(pixels * way)
                    })
                    .zip(0..)
                    .collect()
            }
            (Some(Places::Children), Some(Kind::Scroll { across })) => {
                let axis = if across { X } else { Y };
                let furthest = (node.inside[axis] - node.size[axis]).max(0);
                let start = self.pads(n, axis)[0] as i32;
                let kids = node.kids.iter().map(|&kid| {
                    let kid = &self.nodes[slot(kid)];
                    let at = if across && self.right_to_left {
                        kid.at[axis] + kid.size[axis] + start - node.size[axis]
                    } else {
                        kid.at[axis] - start
                    };
                    at.clamp(0, furthest) as f32
                });
                kids.zip(0..).collect()
            }
            (Some(Places::Away), Some(Kind::Scroll { .. })) => return Vec::new(),
            (Some(Places::Away), _) => vec![(0.0, 0), (node.size[Y] as f32, 1)],
            (Some(Places::Children), _) => return Vec::new(),
        };
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.truncate(u16::MAX as usize);
        found
    }

    /// What follows something that the renderer has.
    pub(super) fn follows(&self, n: usize) -> Vec<Follow> {
        let Some(moves) = &self.paint[n].moves else {
            return Vec::new();
        };
        let there = |follow: &&Follow| {
            let Some(source) = follow.along.source() else {
                return true;
            };
            let Ok(n) = self.known(source) else {
                return false;
            };
            let scrolls = matches!(self.nodes[n].kind, Some(Kind::Scroll { .. }));
            let holds = self.nodes[n].kind.is_some();
            holds
                && self.paint[n].made
                && scrolls == matches!(follow.along, Along::Scroll(_) | Along::Pages(_))
        };
        moves.follows.iter().filter(there).cloned().collect()
    }

    /// Comes after all that is made and dropped in this block, because a part can follow one that comes after it.
    pub(super) fn write_moves(&mut self, out: &mut Vec<u8>) {
        let mut movers = std::mem::take(&mut self.movers);
        movers.retain(|&id| self.known(id).is_ok());
        for &id in &movers {
            let n = slot(id);
            if !self.paint[n].made {
                continue;
            }
            let follows = self.follows(n);
            let places = self.places(n);
            let mirrored = self.right_to_left && self.paint[n].hears.now & hears::DRAG_ACROSS != 0;
            let moves = self.paint[n].moves.as_mut().expect("it's a mover");
            if let Some(Rest {
                places: Places::Stops { want, .. },
                at,
                ..
            }) = moves.rest.as_mut()
                && let Some(target) = want.take()
                && !places.is_empty()
            {
                let goal = if mirrored { -target } else { target };
                if let Some(&(_, chosen)) = places
                    .iter()
                    .min_by(|a, b| (a.0 - goal).abs().total_cmp(&(b.0 - goal).abs()))
                {
                    *at = chosen;
                }
            }
            if follows != moves.follows_sent {
                start(out, change::FOLLOW, id);
                (follows.len() as u8).put(out);
                follows.iter().for_each(|it| it.put(out));
                moves.follows_sent = follows;
            }
            let rest = moves.rest.as_ref().filter(|_| !places.is_empty());
            let rest = rest.map(|rest| {
                let now = places.iter().position(|it| it.1 == rest.at);
                let all: Vec<f32> = places.iter().map(|it| it.0).collect();
                (all, now.unwrap_or(0) as u16, rest.tick, rest.settle)
            });
            if rest != moves.rest_sent {
                let (places, at, tick, settle) = rest.clone().unwrap_or_default();
                start(
                    out,
                    if tick {
                        change::REST_TICK
                    } else {
                        change::REST
                    },
                    id,
                );
                put_short(&places, out);
                at.put(out);
                settle.put(out);
                moves.rest_sent = rest;
            }
            if moves.marks != moves.marks_sent {
                start(out, change::MARKS, id);
                (moves.marks.len() as u16).put(out);
                for &(place, past) in &moves.marks {
                    place.put(out);
                    past.put(out);
                }
                moves.marks_sent = moves.marks.clone();
            }
            let Slip {
                height,
                away,
                shows,
                first,
                stay,
            } = moves.slip;
            let is_new = moves.slip_sent == 0.0;
            if height != moves.slip_sent
                || first != moves.slip_first_sent
                || stay != moves.slip_stay_sent
                || shows && !is_new
            {
                start(out, change::SLIP, id);
                height.put(out);
                // Otherwise it stays where the renderer has it.
                let to = if is_new && away {
                    1u8
                } else if shows && !is_new {
                    2
                } else {
                    0
                };
                to.put(out);
                let flags = u8::from(first) | (u8::from(stay) << 1);
                flags.put(out);
                moves.slip_sent = height;
                moves.slip_first_sent = first;
                moves.slip_stay_sent = stay;
            }
            moves.slip.shows = false;
            moves.slip.away &= height > 0.0;
        }
        self.movers = movers;
    }

    /// The renderer crossed a scroll mark. Keeps the engine's sent table in sync.
    pub(super) fn passed(&mut self, n: usize, which: u16, past: bool) -> bool {
        let Some(moves) = self.paint[n].moves.as_mut() else {
            return false;
        };
        let at = usize::from(which);
        let Some(sent) = moves.marks_sent.get_mut(at) else {
            return false;
        };
        sent.1 = past;
        if let Some(now) = moves.marks.get_mut(at) {
            now.1 = past;
        }
        true
    }

    /// The renderer has gone to a place by itself. Gives its number for the script.
    pub(super) fn rests(&mut self, n: usize, place: u16) -> Option<usize> {
        let at = self.places(n).get(usize::from(place))?.1;
        let moves = self.paint[n].moves.as_mut()?;
        let rest = moves.rest.as_mut()?;
        rest.at = at;
        if let Places::Stops { want, .. } = &mut rest.places {
            *want = None;
        }
        if let Some(sent) = &mut moves.rest_sent {
            sent.1 = place;
        }
        Some(at)
    }
}
