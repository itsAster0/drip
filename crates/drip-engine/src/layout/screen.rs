//! The renderer for tests: reads `present` back into a tree, and refuses what the one on the phone refuses.

use super::moves::{Along, Follow};
use super::wire::{
    Count, Effect, Input, Limited, Look, MOST_EFFECTS, Mistake, Motion, Outline, Paragraph, Reader,
    Says, ShaderFill, ShaderUniform, Wire, get_short,
};
use super::write::{VERSION, change};
use super::{Content, FAR, Id, KEYBOARD_MOTION, MAX_DEPTH, Reach, WINDOW, hears};
use std::collections::BTreeMap;

/// A node as a renderer has it.
#[derive(Clone, PartialEq, Debug)]
pub struct Shown {
    pub part: u8,
    /// `None` for the window and for one that isn't in the screen yet.
    pub parent: Option<Id>,
    pub kids: Vec<Id>,
    /// x, y, width, height.
    pub place: [i32; 4],
    pub content: Option<Content>,
    pub look: Look,
    pub hears: u16,
    pub says: Says,
    /// What else can be done with it, by name.
    pub offers: Vec<String>,
    /// What the phone shows about it after a long press.
    pub tip: String,
    pub carries: String,
    /// The largest scale of what is in it, and the one that it has.
    pub zoom: [f32; 2],
    /// Visual effects on a box or holder.
    pub effects: Vec<Effect>,
    /// Across or down, whether the cross axis is clipped, whether Android's scroll bar is shown, and the size of what is inside.
    pub scroll: Option<(bool, bool, bool, [i32; 2])>,
    pub scrolled: [i32; 2],
    /// What changes by itself or with a finger.
    pub follows: Vec<Follow>,
    /// When the current opacity track began on the test clock.
    pub(crate) fade_start: std::time::Duration,
    /// The places where it can rest, and which one it's at.
    pub tick: bool,
    pub settle: u16,
    pub rest: Option<(Vec<f32>, u16)>,
    /// Scroll thresholds in pixels, and whether each is currently past.
    pub marks: Vec<(i32, bool)>,
    /// How far a bar can go away with the scrolls in here, and whether it has.
    pub slip: f32,
    pub slipped: bool,
    pub slip_first: bool,
    pub slip_stay: bool,
    /// Last programmatic cursor/selection sent to an input: `(run, from, to)`.
    pub selection: Option<(u32, i32, i32)>,
    /// Clip path (and optional target path) for a box.
    pub outline: Option<Outline>,
    /// Kept drawn above flying `shared` parts while they move.
    pub above_flights: bool,
}

pub struct Screen {
    pub nodes: BTreeMap<Id, Shown>,
    pub now: std::time::Duration,
    pub colors: Vec<u32>,
    pub motions: Vec<Motion>,
    pub shaders: Vec<String>,
    pub shaders_dev: bool,
    pub paints: Vec<ShaderFill>,
    pub focus: Id,
    /// Whether the page is light.
    pub light: Option<bool>,
    /// Whether any `behind_bars` part is on the screen.
    pub behind_bars: bool,
    /// Whether the app wants the phone's back. Else Android leaves the app.
    pub takes_back: bool,
    /// Effective `(unit, font_scale)` from `scale` changes.
    pub scale: Option<[f32; 2]>,
    /// The names of the views that plugins bring. `None` allows all.
    pub phones: Option<Vec<String>>,
    /// What plugins sent for what follows it.
    pub events: BTreeMap<u32, f32>,
    /// How many changes were read, over all blocks.
    pub changes: usize,
    /// Shared-element flights seen in the last applied block: `(to, from, motion, along)`.
    pub shared: Vec<(Id, Id, u16, u8)>,
    /// Scroll commands seen in the last applied block: `(node, [x, y], way)`.
    pub scroll_to: Vec<(Id, [i32; 2], u8)>,
    /// Capture commands seen in the last applied block: `(token, node)`.
    pub captures: Vec<(u32, Id)>,
    /// Nodes moved with `KEYBOARD_MOTION` (65535) in the last applied block.
    pub keyboard_moved: Vec<Id>,
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    pub fn new() -> Self {
        let mut nodes = BTreeMap::new();
        nodes.insert(WINDOW, new_node(1));
        Screen {
            nodes,
            now: std::time::Duration::ZERO,
            colors: Vec::new(),
            motions: Vec::new(),
            shaders: Vec::new(),
            shaders_dev: false,
            paints: Vec::new(),
            focus: WINDOW,
            light: None,
            behind_bars: false,
            takes_back: false,
            scale: None,
            phones: None,
            events: BTreeMap::new(),
            changes: 0,
            shared: Vec::new(),
            scroll_to: Vec::new(),
            captures: Vec::new(),
            keyboard_moved: Vec::new(),
        }
    }

    /// Reads one block of `present`. Nothing at all is fine, too.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<(), Mistake> {
        self.shared.clear();
        self.scroll_to.clear();
        self.captures.clear();
        self.keyboard_moved.clear();
        if bytes.is_empty() {
            return Ok(());
        }
        let r = &mut Reader::new(bytes);
        if u8::get(r)? != VERSION {
            return r.wrong(0, "another version");
        }
        let (mut count, mut dropped) = (self.nodes.len(), false);
        while !r.is_done() {
            self.change(r)?;
            self.changes += 1;
            dropped |= self.nodes.len() < count;
            count = self.nodes.len();
        }
        for &(to, from, _, along) in &self.shared {
            if !self.nodes.contains_key(&to) || self.nodes.contains_key(&from) != (along == 1) {
                return r.wrong(r.at, "the wrong shared boxes stayed on screen");
            }
        }
        if dropped {
            // Nothing moves any more what followed one of those that were dropped. No other node ever gets their number.
            let nodes: Vec<Id> = self.nodes.keys().copied().collect();
            for node in self.nodes.values_mut() {
                node.follows.retain(|it| match it.along {
                    Along::Time(_) | Along::Back | Along::Event(_) => true,
                    Along::FingerAcross(id)
                    | Along::FingerDown(id)
                    | Along::Scroll(id)
                    | Along::Slip(id)
                    | Along::Pages(id) => nodes.binary_search(&id).is_ok(),
                });
            }
        }
        if let Some((place, at)) = r.highest_color
            && place as usize >= self.colors.len()
        {
            return r.wrong(at, "a place that isn't in the table of colours");
        }
        if let Some((place, at)) = r.highest_paint
            && place as usize >= self.paints.len()
        {
            return r.wrong(at, "a place that isn't in the table of shaders");
        }
        // Only now, because a scroll can move before or after what is inside changes its size.
        for node in self.nodes.values_mut() {
            if let Some((_, _, _, inside)) = node.scroll {
                for axis in 0..2 {
                    let furthest = (inside[axis] - node.place[2 + axis]).max(0);
                    node.scrolled[axis] = node.scrolled[axis].clamp(0, furthest);
                }
            }
        }
        Ok(())
    }

    fn node(&mut self, r: &mut Reader, parts: &[u8]) -> Result<&mut Shown, Mistake> {
        let at = r.at;
        let id = Id::get(r)?;
        match self.nodes.get_mut(&id) {
            None => r.wrong(at, "a node that doesn't exist"),
            Some(node) if !parts.is_empty() && !parts.contains(&node.part) => {
                r.wrong(at, "a node of another part")
            }
            Some(node) => Ok(node),
        }
    }

    /// Any node but the window, which stays where it is.
    fn child(&mut self, r: &mut Reader) -> Result<&mut Shown, Mistake> {
        if self.window_is_next(r) {
            return r.wrong(r.at, "the window can't be changed like this");
        }
        self.node(r, &[])
    }

    fn window_is_next(&self, r: &Reader) -> bool {
        r.bytes[r.at..].starts_with(&WINDOW.to_le_bytes())
    }

    fn motion(&self, r: &mut Reader) -> Result<(), Mistake> {
        let at = r.at;
        if usize::from(u16::get(r)?) > self.motions.len() {
            return r.wrong(at, "a motion that isn't in the table");
        }
        Ok(())
    }

    /// How many nodes are inside each other, with this one.
    fn height(&self, id: Id) -> usize {
        let kids = self.nodes[&id].kids.iter();
        1 + kids.map(|&kid| self.height(kid)).max().unwrap_or(0)
    }

    fn change(&mut self, r: &mut Reader) -> Result<(), Mistake> {
        let start = r.at;
        // In `a = b`, `b` runs first. So the node is always read in a line of its own.
        match u8::get(r)? {
            change::MAKE => {
                let (id, part) = (Id::get(r)?, u8::get(r)?);
                if self.nodes.contains_key(&id) {
                    return r.wrong(start, "a node that exists already");
                }
                if !(1..=9).contains(&part) {
                    return r.wrong(start, "an unknown part");
                }
                self.nodes.insert(id, new_node(part));
            }
            change::PUT => {
                self.node(r, &[1, 6, 8])?;
                r.at -= 4;
                let (parent, id, index) = (Id::get(r)?, Id::get(r)?, u32::get(r)? as usize);
                let (mut above, mut up) = (0, Some(parent));
                while let Some(one) = up {
                    if one == id {
                        return r.wrong(start, "a node inside itself");
                    }
                    above += 1;
                    up = self.nodes[&one].parent;
                }
                if id == WINDOW || !self.nodes.contains_key(&id) {
                    return r.wrong(start, "can't put this node anywhere");
                }
                if above + self.height(id) > MAX_DEPTH + 1 {
                    return r.wrong(start, "too many nodes inside each other");
                }
                let node = self.nodes.get_mut(&id).expect("it was looked up");
                if let Some(old) = node.parent.replace(parent) {
                    self.nodes
                        .get_mut(&old)
                        .expect("a parent exists")
                        .kids
                        .retain(|&kid| kid != id);
                }
                let kids = &mut self.nodes.get_mut(&parent).expect("it was looked up").kids;
                if index > kids.len() {
                    return r.wrong(start, "an index after the end");
                }
                kids.insert(index, id);
            }
            change::DROP => {
                let id = Id::get(r)?;
                if id == WINDOW || !self.nodes.contains_key(&id) {
                    return r.wrong(start, "can't drop this node");
                }
                if let Some(parent) = self.nodes[&id].parent {
                    let parent = self.nodes.get_mut(&parent).expect("a parent exists");
                    parent.kids.retain(|&kid| kid != id);
                }
                let mut left = vec![id];
                while let Some(id) = left.pop() {
                    left.extend(self.nodes.remove(&id).expect("a child exists").kids);
                }
            }
            change::PLACE => {
                self.child(r)?;
                r.at -= 4;
                let id = Id::get(r)?;
                let (at, size) = (far(r)?, size(r)?);
                let motion_at = r.at;
                let motion = u16::get(r)?;
                if motion == KEYBOARD_MOTION {
                    self.keyboard_moved.push(id);
                } else if usize::from(motion) > self.motions.len() {
                    return r.wrong(motion_at, "a motion that isn't in the table");
                }
                self.nodes.get_mut(&id).expect("it was looked up").place =
                    [at[0], at[1], size[0], size[1]];
            }
            change::LOOK => {
                let node = self.node(r, &[1, 2, 4, 8, 9])?;
                node.look = Wire::get(r)?;
                self.motion(r)?;
            }
            change::TEXT => {
                let node = self.node(r, &[2])?;
                node.content = Some(Content::Text(Wire::get(r)?));
            }
            change::COUNTING => {
                let motions = self.motions.len();
                let node = self.node(r, &[9])?;
                let words = Wire::get(r)?;
                let at = r.at;
                let count = Count::get(r)?;
                if usize::from(count.motion) > motions {
                    return r.wrong(at + 4, "a motion that isn't in the table");
                }
                if count.digits.chars().count() != 10 {
                    return r.wrong(at, "a count without ten digits");
                }
                node.content = Some(Content::Counting {
                    words,
                    count: Box::new(count),
                    reach: Reach::default(),
                });
            }
            change::IMAGE => {
                let node = self.node(r, &[3])?;
                node.content = Some(Content::Image {
                    source: Wire::get(r)?,
                    fit: Wire::get(r)?,
                    tint: Wire::get(r)?,
                    corners: Limited::get_within(r, 0.0, 100_000.0)?,
                });
            }
            change::CANVAS => {
                let node = self.node(r, &[4])?;
                node.content = Some(Content::Canvas(Wire::get(r)?));
            }
            change::INPUT => {
                let node = self.node(r, &[5])?;
                node.content = Some(Content::Input(Input::get(r)?));
            }
            change::SCROLL => {
                let node = self.node(r, &[6])?;
                let flags_at = r.at;
                let flags = u8::get(r)?;
                if flags > 7 {
                    return r.wrong(flags_at, "a flags byte that isn't 0 to 7");
                }
                let inside = size(r)?;
                node.scroll = Some((flags & 1 != 0, flags & 2 != 0, flags & 4 != 0, inside));
            }
            change::SCROLL_TO => {
                let node = self.node(r, &[6])?;
                r.at -= 4;
                let node_id = Id::get(r)?;
                let to = far(r)?;
                node.scrolled = to;
                let at = r.at;
                let way = u8::get(r)?;
                if way > 2 {
                    return r.wrong(at, "an unknown scroll way");
                }
                self.scroll_to.push((node_id, to, way));
            }
            change::SCROLL_BY => {
                let node = self.node(r, &[6])?;
                let by = far(r)?;
                node.scrolled = [0, 1].map(|axis| node.scrolled[axis].saturating_add(by[axis]));
            }
            change::HEARS => {
                let node = self.node(r, &[])?;
                let able = match node.part {
                    1 | 8 => hears::BOX,
                    6 => hears::SCROLLING,
                    _ => 0,
                };
                let bits = u16::get(r)?;
                if able == 0 || bits & !able != 0 {
                    return r.wrong(start, "something this part can't hear");
                }
                node.hears = bits;
            }
            change::FOLLOW => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't follow anything");
                }
                let part = self.node(r, &[1, 2, 4, 8, 9])?.part;
                r.at -= 4;
                let (id, count) = (Id::get(r)?, u8::get(r)?);
                let mut follows = Vec::new();
                for _ in 0..count {
                    let at = r.at;
                    let follow = Follow::get(r)?;
                    if !matches!(part, 1 | 8) && follow.what != super::Changes::Opacity {
                        return r.wrong(at, "this part follows only opacity");
                    }
                    let (source, parts): (_, &[u8]) = match follow.along {
                        Along::Time(_) | Along::Back | Along::Event(_) => (id, &[1, 2, 4, 8, 9]),
                        Along::FingerAcross(id) | Along::FingerDown(id) | Along::Slip(id) => {
                            (id, &[1, 8])
                        }
                        Along::Scroll(id) | Along::Pages(id) => (id, &[6]),
                    };
                    let source = self.nodes.get(&source);
                    if source.is_none_or(|it| !parts.contains(&it.part)) {
                        return r.wrong(at, "nothing there that it can follow");
                    }
                    follows.push(follow);
                }
                let node = self.nodes.get_mut(&id).expect("it was looked up");
                let opacity = |f: &&Follow| f.what == super::Changes::Opacity;
                if node.follows.iter().find(opacity) != follows.iter().find(opacity) {
                    node.fade_start = self.now;
                }
                node.follows = follows;
            }
            kind @ (change::REST | change::REST_TICK) => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window rests nowhere");
                }
                let count = self.motions.len();
                let node = self.node(r, &[1, 6, 8])?;
                let at = r.at;
                let (places, now): (Vec<f32>, u16) = (get_short(r)?, u16::get(r)?);
                if places.windows(2).any(|it| it[0] > it[1]) {
                    return r.wrong(at, "places that aren't in order");
                }
                if usize::from(now) >= places.len().max(1) {
                    return r.wrong(at, "a place that isn't there");
                }
                node.settle = u16::get(r)?;
                if usize::from(node.settle) > count {
                    return r.wrong(r.at - 2, "a motion that isn't in the table");
                }
                node.tick = kind == change::REST_TICK;
                node.rest = (!places.is_empty()).then_some((places, now));
            }
            change::SAYS => {
                let node = self.child(r)?;
                node.says = Wire::get(r)?;
            }
            change::ZOOM => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't be zoomed");
                }
                let node = self.node(r, &[1])?;
                let most = f32::get_within(r, 1.0, 100.0)?;
                node.zoom = [most, f32::get_within(r, 1.0, most)?];
            }
            change::EFFECTS => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't have effects");
                }
                let node = self.node(r, &[1, 8])?;
                let count_at = r.at;
                let count = usize::from(u8::get(r)?);
                if count > MOST_EFFECTS {
                    return r.wrong(count_at, "too many effects");
                }
                let mut effects = Vec::with_capacity(count);
                for _ in 0..count {
                    effects.push(Effect::get(r)?);
                }
                node.effects = effects;
            }
            change::CAPTURE => {
                let token_at = r.at;
                let token = u32::get(r)?;
                if token == 0 {
                    return r.wrong(token_at, "a capture token can't be 0");
                }
                let node_at = r.at;
                self.child(r)?;
                r.at = node_at;
                let node = Id::get(r)?;
                self.captures.push((token, node));
            }
            change::OFFERS => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window offers nothing");
                }
                let node = self.node(r, &[1, 8])?;
                let count = u8::get(r)?;
                node.offers = (0..count).map(|_| Wire::get(r)).collect::<Result<_, _>>()?;
            }
            change::TIP => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "nothing is said about the window");
                }
                let node = self.node(r, &[1, 8])?;
                node.tip = Wire::get(r)?;
            }
            change::CARRIES => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window carries nothing");
                }
                let node = self.node(r, &[1, 8])?;
                node.carries = Wire::get(r)?;
            }
            change::SHARE => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't be shared");
                }
                self.node(r, &[1, 8])?;
                r.at -= 4;
                let to = Id::get(r)?;
                let from_at = r.at;
                if self.window_is_next(r) {
                    return r.wrong(from_at, "the window can't be shared");
                }
                self.node(r, &[1, 8])?;
                r.at -= 4;
                let from = Id::get(r)?;
                if from == to {
                    return r.wrong(from_at, "a node can't be shared with itself");
                }
                let motion_at = r.at;
                let motion = u16::get(r)?;
                if usize::from(motion) > self.motions.len() {
                    return r.wrong(motion_at, "a motion that isn't in the table");
                }
                let along_at = r.at;
                let along = u8::get(r)?;
                if along > 1 {
                    return r.wrong(along_at, "an unknown shared way");
                }
                self.shared.push((to, from, motion, along));
            }
            change::MARKS => {
                let node = self.node(r, &[6])?;
                let count = u16::get(r)?;
                let mut marks = Vec::with_capacity(usize::from(count).min(16));
                for _ in 0..count {
                    let place = i32::get_within(r, -FAR, FAR)?;
                    let past = bool::get(r)?;
                    marks.push((place, past));
                }
                node.marks = marks;
            }
            change::SLIP => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't let a bar go away");
                }
                let node = self.node(r, &[1, 8])?;
                let height = f32::get_within(r, 0.0, FAR as f32)?;
                let at = r.at;
                node.slipped = match u8::get(r)? {
                    0 => node.slipped && height > 0.0,
                    1 => true,
                    2 => false,
                    _ => return r.wrong(at, "an unknown place for a bar"),
                };
                let flags_at = r.at;
                let flags = u8::get(r)?;
                if flags > 3 {
                    return r.wrong(flags_at, "a flags byte that isn't 0 to 3");
                }
                node.slip = height;
                node.slip_first = flags & 1 != 0 && height > 0.0;
                node.slip_stay = flags & 2 != 0 && height > 0.0;
            }
            change::EVENT => {
                let (number, value) = (u32::get(r)?, f32::get_within(r, -FAR as f32, FAR as f32)?);
                self.events.insert(number, value);
            }
            change::OUTLINE => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't have an outline");
                }
                let node = self.node(r, &[1, 8])?;
                let outline = Outline::get(r)?;
                node.outline = (!outline.first.is_empty()).then_some(outline);
            }
            change::ABOVE_FLIGHTS => {
                if self.window_is_next(r) {
                    return r.wrong(r.at, "the window can't stay above flights");
                }
                let node = self.node(r, &[1, 8])?;
                node.above_flights = bool::get(r)?;
            }
            change::COLORS => self.colors = get_short(r)?,
            change::LIGHT => {
                let flags_at = r.at;
                let flags = u8::get(r)?;
                if flags > 3 {
                    return r.wrong(flags_at, "a light byte that isn't 0 to 3");
                }
                self.light = Some(flags & 1 != 0);
                self.behind_bars = flags & 2 != 0;
            }
            change::TAKES_BACK => self.takes_back = bool::get(r)?,
            change::SCALE => {
                let unit = f32::get_within(r, 0.001, 100.0)?;
                let font_scale = f32::get_within(r, 0.001, 100.0)?;
                self.scale = Some([unit, font_scale]);
            }
            change::MOTIONS => self.motions = get_short(r)?,
            change::SHADERS => {
                self.shaders_dev = bool::get(r)?;
                self.shaders = get_short(r)?;
            }
            change::PAINTS => {
                let at = r.at;
                let paints: Vec<ShaderFill> = get_short(r)?;
                for paint in &paints {
                    if usize::from(paint.program) >= self.shaders.len() {
                        return r.wrong(at, "a shader that isn't in the table");
                    }
                    for uniform in &paint.uniforms {
                        if let ShaderUniform::Track(track) = uniform {
                            let (source, parts): (_, &[u8]) = match track.along {
                                Along::Time(_) | Along::Back | Along::Event(_) => continue,
                                Along::FingerAcross(id)
                                | Along::FingerDown(id)
                                | Along::Slip(id) => (id, &[1, 8]),
                                Along::Scroll(id) | Along::Pages(id) => (id, &[6]),
                            };
                            if self
                                .nodes
                                .get(&source)
                                .is_none_or(|it| !parts.contains(&it.part))
                            {
                                return r.wrong(at, "nothing there that a shader track can follow");
                            }
                        }
                    }
                }
                self.paints = paints;
            }
            change::FOCUS => {
                self.node(r, &[])?;
                r.at -= 4;
                self.focus = Wire::get(r)?;
            }
            change::PHONE => {
                self.node(r, &[7, 8])?;
                r.at -= 4;
                let (id, name) = (Id::get(r)?, String::get(r)?);
                if self
                    .phones
                    .as_ref()
                    .is_some_and(|phones| !phones.contains(&name))
                {
                    return r.wrong(start, "a view that no plugin brings");
                }
                let data = Wire::get(r)?;
                self.nodes.get_mut(&id).expect("it was looked up").content =
                    Some(Content::Phone { name, data });
            }
            change::SELECT => {
                let node = self.node(r, &[5])?;
                let run = u32::get(r)?;
                let from = i32::get_within(r, 0, FAR)?;
                let to = i32::get_within(r, 0, FAR)?;
                node.selection = Some((run, from, to));
            }
            _ => return r.wrong(start, "an unknown change"),
        }
        Ok(())
    }
}

fn far(r: &mut Reader) -> Result<[i32; 2], Mistake> {
    Ok([
        i32::get_within(r, -FAR, FAR)?,
        i32::get_within(r, -FAR, FAR)?,
    ])
}

fn size(r: &mut Reader) -> Result<[i32; 2], Mistake> {
    Ok([i32::get_within(r, 0, FAR)?, i32::get_within(r, 0, FAR)?])
}

fn new_node(part: u8) -> Shown {
    Shown {
        part,
        parent: None,
        kids: Vec::new(),
        place: [0; 4],
        content: None,
        look: Look::default(),
        hears: 0,
        says: Says::default(),
        offers: Vec::new(),
        tip: String::new(),
        carries: String::new(),
        zoom: [1.0; 2],
        effects: Vec::new(),
        scroll: None,
        scrolled: [0; 2],
        follows: Vec::new(),
        fade_start: std::time::Duration::ZERO,
        tick: false,
        settle: 0,
        rest: None,
        marks: Vec::new(),
        slip: 0.0,
        slipped: false,
        slip_first: false,
        slip_stay: false,
        selection: None,
        outline: None,
        above_flights: false,
    }
}

/// The questions of `measure`: the greatest width, -1 for no limit, or -2 for the widest unbroken word, and the text.
pub fn read_questions(bytes: &[u8]) -> Result<Vec<(i32, Paragraph)>, Mistake> {
    let r = &mut Reader::new(bytes);
    let count = u32::get(r)?;
    let questions = (0..count)
        .map(|_| Ok((i32::get_within(r, -2, FAR)?, Wire::get(r)?)))
        .collect::<Result<_, _>>()?;
    r.done()?;
    Ok(questions)
}

/// The answers of `measure`: width, height, first baseline and number of lines of each (or `[word, 0, 0, 0]` for -2).
pub fn write_answers(answers: &[[i32; 4]]) -> Vec<u8> {
    let mut out = Vec::new();
    answers.iter().for_each(|answer| answer.put(&mut out));
    out
}

/// Measures one text at a width (pixels, negative for no limit): width, height and lines in pixels. None when the answer is bad.
pub fn measure_text(
    paragraph: &Paragraph,
    width: i32,
    measure: &mut dyn crate::layout::Measure,
) -> Option<[i32; 3]> {
    let mut block = Vec::new();
    1u32.put(&mut block);
    width.min(1 << 29).put(&mut block);
    paragraph.put(&mut block);
    let bytes = measure.measure(&block);
    let r = &mut Reader::new(&bytes);
    let [wide, tall, _, lines] = <[i32; 4]>::get(r).ok()?;
    if wide < 0 || tall < 0 || lines < 0 {
        return None;
    }
    r.done().ok()?;
    Some([wide, tall, lines])
}
