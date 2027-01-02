//! The screen as a tree of nodes. Someone changes the tree, `present` lays it out by the rules of docs/layout.md and gives
//! the changes for the renderer as the bytes of docs/screen.md. Only what changed is worked out again.

mod counting;
mod deliver;
mod list;
mod moves;
mod own;
mod screen;
mod show;
mod shrink;
mod solve;
#[cfg(test)]
mod tests;
mod ways;
mod wire;
mod write;

pub use counting::{Reach, fits};
pub use list::List;
pub(crate) use moves::normalize_points;
pub use moves::{Along, Changes, Follow, Places, Rest};
pub use own::{Area, LabelAnchor, Piece as OwnPiece, Placed};
pub use screen::{Screen, Shown, measure_text, read_questions, write_answers};
pub use ways::{LONGEST, Way, Ways};
pub use wire::{
    Color, Count, Dash, DragState, Effect, Enter, Event, Fit, Form, Gradient, InlinePicture, Input,
    InputKind, Joining, Look, MOST_DROPPED, MOST_EFFECTS, MOST_MOVING_OUTLINE_STEPS,
    MOST_OUTLINE_STEPS, MOST_STROKE_POINTS, Mistake, Motion, Outline, Paragraph, Piece, Pressed,
    Purpose, Role, Says, ShaderFill, ShaderTrack, ShaderUniform, Shape, Step, Stop, StrokePoint,
    Style, TextAlign, Window,
};
pub(crate) use write::only_longest_rising;

use solve::{Span, X, Y};
use std::collections::HashMap;
use wire::{Reader, Wire};

/// A node, with the same number as in docs/screen.md. The lower 20 bits are its slot in the tree. The upper 12 count how
/// often the slot was used before, so that a late event for a dropped node doesn't reach the next one. They come round after
/// 4096 uses, and the renderer has to hear of each of those first. No event waits that long.
pub type Id = u32;

/// The most nodes at once.
const SLOTS: u32 = 1 << 20;

/// Motion number in `place` meaning the move happens along with the phone's keyboard.
pub const KEYBOARD_MOTION: u16 = u16::MAX;

fn slot(id: Id) -> usize {
    (id % SLOTS) as usize
}

/// The box that always exists. Its children lie on top of each other, each as wide as the window.
pub const WINDOW: Id = 0;

/// The most nodes inside each other, with the window. Laying out calls itself once for each, so without a limit a script
/// could use up the stack.
pub const MAX_DEPTH: usize = 200;

/// What a node hears.
pub mod hears {
    pub const TAP: u16 = 1;
    pub const LONG: u16 = 2;
    pub const DRAG_ACROSS: u16 = 4;
    pub const DRAG_DOWN: u16 = 8;
    /// The only one for a scroll, and only for a scroll.
    pub const SCROLLING: u16 = 16;
    /// A drag only gets what a scroll inside doesn't need, as a sheet around a list.
    pub const AFTER_SCROLLS: u16 = 32;
    /// Finger down and up on a box.
    pub const TOUCH: u16 = 64;
    /// Two taps in a row on a box.
    pub const TAP_TWICE: u16 = 128;
    /// Finger strokes collected once a frame on a box.
    pub const STROKES: u16 = 256;
    /// Dropped plain text on a box.
    pub const TAKES: u16 = 512;
    /// Everything a box or holder can hear.
    pub const BOX: u16 =
        TAP | LONG | DRAG_ACROSS | DRAG_DOWN | AFTER_SCROLLS | TOUCH | TAP_TWICE | STROKES | TAKES;
}

/// Answers of `measure` that are remembered: this many, and as many older ones.
const REMEMBERED: usize = 2048;

/// Its slot is never used.
const NOBODY: Id = Id::MAX;

/// Places and sizes stay between this and its negative, so that the renderer can add them up.
const FAR: i32 = 1 << 29;

/// What holds other nodes. The renderer only hears of a `Box`, a `Scroll`, and of others once they have a look, hear
/// something or say something.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Column,
    Row,
    /// On top of each other, the last one in front.
    Stack,
    Grid(Columns),
    /// Takes what is left between its neighbours.
    Space,
    /// A row when it goes across, or else a column.
    Scroll {
        across: bool,
    },
    /// A column that is always drawn.
    Box,
    /// A function outside says where everything goes: [`Measure::place`].
    Own,
    /// Places children at points of `(width, height)`, clamping inside the box and hiding overlapping ones: [`Measure::anchors`].
    Labels,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Columns {
    Count(u16),
    /// As many as fit when each has at least this many units.
    Smallest(f32),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Size {
    /// As large as what is inside.
    #[default]
    Fit,
    /// A share of what the others leave.
    Fill(f32),
    /// Units.
    Fixed(f32),
    /// 0.5 is half of the parent, without its pad and gaps.
    Part(f32),
    /// As small as it goes without breaking a word.
    Least,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Start,
    Centre,
    End,
    /// The children of a row stand on one line of writing. For any other it's the start.
    Baseline,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Justify {
    #[default]
    Start,
    Centre,
    End,
    Between,
}

impl Justify {
    fn as_align(self) -> Align {
        match self {
            Justify::Start | Justify::Between => Align::Start,
            Justify::Centre => Align::Centre,
            Justify::End => Align::End,
        }
    }
}

/// Lengths are units of a script. Each pair is first across, then down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Values {
    /// Start and end, then top and bottom.
    pub pad: [[f32; 2]; 2],
    pub gap: f32,
    pub size: [Size; 2],
    pub smallest: [f32; 2],
    pub largest: [f32; 2],
    /// Across the direction of the children. `None` is what docs/layout.md says for each kind.
    pub align: Option<Align>,
    /// Along the direction of the children.
    pub justify: Justify,
}

impl Default for Values {
    fn default() -> Self {
        Values {
            pad: [[0.0; 2]; 2],
            gap: 0.0,
            size: [Size::Fit; 2],
            smallest: [0.0; 2],
            largest: [f32::INFINITY; 2],
            align: None,
            justify: Justify::Start,
        }
    }
}

/// What a node without children shows. A native view can also be around some.
#[derive(Clone, PartialEq, Debug)]
pub enum Content {
    Text(Paragraph),
    Image {
        source: String,
        fit: Fit,
        tint: Color,
        corners: [f32; 4],
    },
    Canvas(Vec<Shape>),
    Input(Input),
    Phone {
        name: String,
        data: Vec<u8>,
    },
    /// A text with a number that counts to a new one.
    Counting {
        words: Paragraph,
        count: Box<Count>,
        reach: Reach,
    },
}

impl Content {
    /// The text that decides how large it is. One line of an input is as tall as its hint, so typing moves nothing, and
    /// a password isn't kept in more places.
    fn measured(&self) -> Option<Paragraph> {
        match self {
            Content::Text(paragraph) => Some(paragraph.clone()),
            Content::Counting {
                words,
                count,
                reach,
            } => Some(counting::widest(words, count, reach)),
            Content::Input(input) => {
                let (text, lines) = input.measured();
                Some(Paragraph {
                    style: input.style.clone(),
                    align: TextAlign::Start,
                    lines,
                    selectable: false,
                    pieces: vec![Piece {
                        text: text.to_owned(),
                        style: input.style.clone(),
                        link: 0,
                        picture: None,
                    }],
                })
            }
            _ => None,
        }
    }

    /// Whether a text in it is as large as in the other one, which is of the same sort. It can say no when it is.
    fn same_size(&self, other: &Content) -> bool {
        match (self, other) {
            (Content::Text(_), _) => false,
            // Typing in one line changes its value, but not its size.
            (Content::Input(old), Content::Input(new)) => {
                old.measured() == new.measured() && old.style == new.style
            }
            (old, new) => old.measured() == new.measured(),
        }
    }

    fn colors(&self) -> usize {
        match self {
            Content::Text(words) | Content::Counting { words, .. } => words.colors(),
            Content::Image { tint, .. } => tint.colors(),
            Content::Canvas(shapes) => shapes.colors(),
            Content::Input(input) => input.colors(),
            Content::Phone { .. } => 0,
        }
    }
}

/// Why the tree wasn't changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// More than `MAX_DEPTH` inside each other.
    TooDeep,
    /// No node has this number.
    NoNode,
    /// A text or an image can't hold others.
    HoldsNothing,
    /// A node can't be inside itself.
    InsideItself,
    /// A node can't turn into another part of docs/screen.md. That needs a new node.
    OtherPart,
}

impl Input {
    /// The text that decides how large it is, and in how many lines.
    fn measured(&self) -> (&str, u16) {
        let one_line = self.lines == 1 || self.is_hidden();
        if one_line || self.value.is_empty() {
            (&self.hint, if one_line { 1 } else { self.lines })
        } else {
            (&self.value, self.lines)
        }
    }
}

/// Something that is sent when it differs from what the renderer has.
struct Field<T> {
    now: T,
    sent: Option<T>,
    /// What was sent before, only for its room.
    spare: T,
}

impl<T: PartialEq + Default> Field<T> {
    fn new(now: T) -> Self {
        Field {
            now,
            sent: None,
            spare: T::default(),
        }
    }

    /// For something else than now. `write` gets an old value and changes all of it, so that this needs no new memory.
    fn write(&mut self, write: impl FnOnce(&mut T)) {
        if self.sent.is_none() {
            let spare = std::mem::take(&mut self.spare);
            self.sent = Some(std::mem::replace(&mut self.now, spare));
        }
        write(&mut self.now);
    }

    fn set(&mut self, new: T) -> bool {
        if self.now == new {
            return false;
        }
        let old = std::mem::replace(&mut self.now, new);
        self.sent.get_or_insert(old);
        true
    }

    /// Whether it has to be sent, which then counts as done.
    fn take_changed(&mut self) -> bool {
        let Some(sent) = self.sent.take() else {
            return false;
        };
        let differs = sent != self.now;
        self.spare = sent;
        differs
    }
}

/// What layout reads all the time. The rest is in `Paint`, so that this stays close together in memory.
struct Node {
    id: Id,
    /// `None` shows something and holds nothing.
    kind: Option<Kind>,
    alive: bool,
    values: Values,
    parent: Id,
    kids: Vec<Id>,
    /// Has to be laid out. Then all the ones around it have to be, too.
    dirty: bool,
    /// Has to be looked at by `present`. Then all the ones around it have to be, too.
    stale: bool,
    /// The room of the phone's bars is in its pads: see `keep_clear`.
    clear: bool,
    /// Opted out of automatic bar/keyboard clearance via `behind_bars { .. }`.
    behind_bars: bool,
    sized_fill: [bool; 2],
    span: [Option<Span>; 2],
    /// Minimum intrinsic size along each axis, populated under `Size::Least`.
    least_span: [Option<f64>; 2],
    /// -1 when it isn't known.
    size: [i32; 2],
    /// From the left and the top of the parent, or of what is inside a scroll.
    at: [i32; 2],
    /// How large the inside of a scroll is.
    inside: [i32; 2],
    /// The size from outside: of the text on as few lines as possible, or of the picture.
    own: Option<[i32; 2]>,
    /// How tall the text is at the width it got.
    tall: i32,
    /// From the top of the text to its first line of writing.
    base: i32,
    /// Width of the longest unbroken word of a text, in pixels (measured under `Kind::Own` or `Size::Least`).
    word: Option<i32>,
    /// Smallest font size in pixels for `shrink_to` (0 when unset).
    shrink_to: f32,
    /// Optional height limit in pixels for `shrink_to` (e.g. from a `button`'s fixed height; 0 means use this node's own height).
    shrink_height: f32,
    /// Chosen scale ratio in `(0, 1]` from `shrink_to`.
    shrunk: f32,
    /// Pixels in a scroll before and after its children, for rows that aren't in the tree.
    rest: [i64; 2],
    /// Where it was at the last `present`, in the closest one around it that the renderer knows: x, y, width, height.
    place: Option<[i32; 4]>,
}

/// What only the renderer needs, and what it has.
struct Paint {
    /// `None` for a node that holds others, unless a native view is around them.
    content: Field<Option<Content>>,
    look: Field<Option<Box<Look>>>,
    hears: Field<u16>,
    says: Field<Option<Box<Says>>>,
    /// What else can be done with it, by name. Few have any.
    offers: Field<Vec<String>>,
    tip: Field<String>,
    /// Plain text dragged away by a long press. Empty is none.
    carries: Field<String>,
    /// How much larger two fingers can make what is in it, and how much larger it is. 1 is as it is.
    zoom: Field<[f32; 2]>,
    /// Programmatic selection for an `input`, in Unicode code points: `[from, to]`.
    selection: Field<Option<[i32; 2]>>,
    /// Visual effects applied to the box and its content. Few have any.
    effects: Field<Vec<Effect>>,
    /// Clip path (and optional target path) for a box, sent in change 37 (`outline`).
    outline: Field<Option<Box<Outline>>>,
    /// Kept drawn above flying `shared` parts while they move, sent in change 40 (`above_flights`).
    above_flights: Field<bool>,
    motion: u16,
    ways: Ways,
    /// What it follows, and where it rests. Few have any.
    moves: Option<Box<moves::Moves>>,
    /// What a function outside said about the places in it.
    own: Option<Box<own::Own>>,
    /// Cached anchors for a [`Kind::Labels`] node.
    labels: Option<Box<own::LabelsCache>>,
    /// It has to be sent as it begins, and it isn't only out of sight when it's removed.
    comes: bool,
    goes: bool,
    /// It was removed, and the renderer still shows how it goes.
    leaving: bool,
    /// Whole-page exit: only the page root plays its exit motion, not children inside it.
    page_exit: bool,
    /// The renderer has it.
    made: bool,
    /// It was made just now and only has its default values.
    fresh: bool,
    /// The one the renderer has it in.
    host: Id,
    /// The ones the renderer has in it.
    kids: Vec<Id>,
    /// Its children have to be compared with `kids`.
    regroup: bool,
    /// A place in a list, only used while comparing.
    slot: u32,
    /// The last `place` it was sent, which for a leaf is inside its pad.
    place: Option<[i32; 4]>,
    /// Whether a scroll clips across its scroll axis (true by default).
    clip_cross: bool,
    /// Whether a scroll shows Android's scroll bar (false by default).
    bars: bool,
    scroll: Option<(bool, bool, bool, [i32; 2])>,
    /// Where a scroll is, from the left and the top: as the renderer said, or as it was told since then. It may be closed before it
    /// shows that and says so.
    scrolled: Option<[i32; 2]>,
    /// How far the inside of a scroll moves, for `scroll_by`.
    shift: [i32; 2],
    /// How far a scroll across can go.
    furthest: i32,
    /// Owning screen scope, `shared: key` and its motion for pairing a leaving node with an arriving one.
    shared: Option<(u64, String, u16)>,
    /// The `shrunk` ratio that was last written to the renderer for this text node.
    sent_shrunk: f32,
    /// True when another node earlier on the same screen already owns this key.
    shared_dup: bool,
}

/// How a whole-page transition moves between `from` and `to` when no `shared` part flies.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum PageMove {
    #[default]
    None,
    /// `to` enters on top of `from` with `(way, motion)` while `from` holds underneath.
    Forward { way: Way, motion: u16 },
    /// `from` exits on top of `to` with `(way, motion)`.
    Back { way: Way, motion: u16 },
}

/// Cross-screen pairing and whole-page transition mode for the next `present()`.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CrossShare {
    #[default]
    None,
    /// Both pages stay on screen while the finger moves.
    Peek { from: u64, to: u64 },
    /// Plain screen change (`go`, `back`, `open`): pair departing nodes on `from` with arriving nodes on `to` (`along = 0`).
    /// When at least one pair flies and `fade_motion != 0`, `from_root` fades out over the arriving page.
    /// Otherwise, `page` runs the whole-page transition.
    Plain {
        from: u64,
        to: u64,
        from_root: Option<Id>,
        to_root: Option<Id>,
        fade_motion: u16,
        page: PageMove,
    },
}

/// How `scroll_to` moves a scroll on the renderer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScrollWay {
    /// Jump at once and end a drag or fling (first drawing, recreate).
    Jump = 0,
    /// Move smoothly (or jump with "Remove animations") and yield to an active finger drag.
    Smooth = 1,
    /// Refine a running smooth `scroll.show` as unknown `list` heights become known; ignored once a user touch intervenes.
    Refine = 2,
}

pub struct Tree {
    nodes: Vec<Node>,
    paint: Vec<Paint>,
    free: Vec<Id>,
    /// Removed, but the renderer still has them. Their numbers can't be used before it drops them.
    gone: Vec<Id>,
    unit: f32,
    window: [i32; 2],
    /// What the bars of the phone and the keyboard cover: left, top, right, bottom.
    covered: [i32; 4],
    /// Last keyboard height delivered by the renderer, and whether the next `present` moves places along with it.
    last_keyboard: i32,
    keyboard_move: bool,
    right_to_left: bool,
    colors: Field<Vec<u32>>,
    /// How many places in the table of colours were ever used, and how many the renderer has.
    colors_used: usize,
    colors_sent: usize,
    motions: Field<Vec<Motion>>,
    shaders: Field<Vec<String>>,
    /// Whether shader refusals log a warning on the phone (true while developing, false in releases).
    shaders_dev: bool,
    paints: Field<Vec<ShaderFill>>,
    /// Whether the page is light, for the letters of the phone's own bars. Not known before the first theme.
    light: Field<Option<bool>>,
    /// Whether any `behind_bars` subtree is currently attached to the window.
    behind_bars: Field<bool>,
    /// Live nodes marked with `behind_bars`, empty for apps that never use it.
    behind_bars_nodes: Vec<Id>,
    /// Whether the app does something with the phone's back.
    takes_back: Field<bool>,
    /// Effective `(unit, font_scale)` sent to the renderer when display scaling is active.
    scale: Field<Option<[f32; 2]>>,
    /// The renderer has begun again and has no tables.
    bare: bool,
    focus: Option<Id>,
    /// The field that has the keyboard, as the renderer said, or that was told to take it since then.
    typing: Option<Id>,
    /// That one has left the screen in this block.
    lost: bool,
    now: i64,
    /// What the renderer keeps until its way out has ended, and when that is.
    leaving: Vec<(Id, i64)>,
    scroll_to: Vec<(Id, [i32; 2], ScrollWay)>,
    /// Pending screen captures to emit in the next `present` block: `(token, node)`.
    captures: Vec<(u32, Id)>,
    /// The number of each event of a plugin that something follows, its last value, and whether the renderer has that.
    told: Vec<(u32, f32, bool)>,
    /// Those with `moves`.
    movers: Vec<Id>,
    /// Nodes carrying a `shared` key (or that did before leaving).
    shared_nodes: Vec<Id>,
    /// Cross-screen pairing mode for the next `present()`.
    cross_share: CrossShare,
    /// When a new page enters on top of a holding page, `regroup(WINDOW)` places `to` after `from`.
    to_on_top: Option<(Id, Id)>,
    /// Drop leaving pages on the next `present()` (e.g. after window resize or `less_motion`).
    drop_leaving_pages: bool,
    peeking: std::collections::HashMap<Id, Id>,
    /// Texts that need an answer for a width.
    asks: Vec<(Id, i32)>,
    /// Texts with `shrink_to` that need fitting at their arranged width.
    shrink_asks: Vec<(Id, i32)>,
    answers: HashMap<Vec<u8>, [i32; 3]>,
    older_answers: HashMap<Vec<u8>, [i32; 3]>,
    shrunk_answers: HashMap<Vec<u8>, (f32, [i32; 3])>,
    older_shrunk_answers: HashMap<Vec<u8>, (f32, [i32; 3])>,
    visited: usize,
    /// Those whose function had a bug just now.
    failed: Vec<Id>,
    room: Room,
}

/// Lists that are empty between two calls and only keep their room, so that a frame asks the system for no memory.
#[derive(Default)]
struct Room {
    out: Vec<u8>,
    left_over: Vec<Id>,
    question: Vec<u8>,
    /// Start and length of the children of each node that is being arranged, the innermost last.
    spots: Vec<(f64, f64)>,
    lengths: Vec<f64>,
    line: solve::Line,
    /// The children of a node as the renderer should have them, and where each one is now.
    wanted: Vec<Id>,
    slots: Vec<Option<u32>>,
    /// Of parts that are gone, only for their room.
    texts: Vec<Content>,
    #[expect(clippy::vec_box, reason = "the box is the room")]
    looks: Vec<Box<Look>>,
    pieces: Vec<own::Piece>,
}

/// What a part is to a screen reader, as in [`Says`].
#[derive(Clone, Copy)]
pub struct Saying<'a> {
    pub role: Role,
    pub state: u8,
    pub label: &'a str,
    pub value: &'a str,
}

/// A text with one style.
pub struct Plain<'a> {
    pub text: &'a str,
    pub font: &'a str,
    pub size: f32,
    pub weight: u16,
    pub slanted: bool,
    pub line_height: f32,
    pub spacing: f32,
    pub color: Color,
    pub behind: Color,
    pub bits: u8,
    pub align: TextAlign,
    pub lines: u16,
    pub selectable: bool,
}

impl Plain<'_> {
    fn is(&self, old: &Paragraph) -> bool {
        let same = |style: &Style| {
            (
                &*style.font,
                style.size,
                style.weight,
                style.slanted,
                style.line_height,
                style.spacing,
                style.color,
                style.behind,
                style.lines,
            ) == (
                self.font,
                self.size,
                self.weight,
                self.slanted,
                self.line_height,
                self.spacing,
                self.color,
                self.behind,
                self.bits,
            )
        };
        let [piece] = &*old.pieces else { return false };
        (old.align, old.lines, old.selectable, &*piece.text)
            == (self.align, self.lines, self.selectable, self.text)
            && same(&old.style)
            && same(&piece.style)
            && piece.link == 0
            && piece.picture.is_none()
    }

    fn write(&self, now: &mut Paragraph) {
        let dress = |style: &mut Style| {
            let mut font = std::mem::take(&mut style.font);
            put_text(&mut font, self.font);
            *style = Style {
                font,
                size: self.size,
                weight: self.weight,
                slanted: self.slanted,
                line_height: self.line_height,
                spacing: self.spacing,
                color: self.color,
                behind: self.behind,
                lines: self.bits,
            };
        };
        (now.align, now.lines, now.selectable) = (self.align, self.lines, self.selectable);
        dress(&mut now.style);
        now.pieces.resize_with(1, Piece::default);
        put_text(&mut now.pieces[0].text, self.text);
        now.pieces[0].link = 0;
        now.pieces[0].picture = None;
        dress(&mut now.pieces[0].style);
    }
}

/// Takes over a text into the room of another one.
fn put_text(to: &mut String, text: &str) {
    to.clear();
    to.push_str(text);
}

/// The phone's half of `measure` in docs/screen.md. Gets the bytes of the questions and gives those of the answers. When it
/// can't, it gives none, and `present` fails without having changed anything.
pub trait Measure {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8>;

    /// Where the parts of a [`Kind::Own`] go, across or down. Nothing when nobody knows, and then they are below each other.
    fn place(&mut self, _node: Id, _down: bool, _area: Area) -> Option<Placed> {
        None
    }

    /// Where the children of a [`Kind::Labels`] sit, in units of `(width, height)`.
    fn anchors(&mut self, _node: Id, _width: f64, _height: f64) -> Option<Vec<LabelAnchor>> {
        None
    }
}

impl<F: FnMut(&[u8]) -> Vec<u8>> Measure for F {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        self(questions)
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    /// A window without a size. The first `Event::Window` brings it.
    pub fn new() -> Self {
        let mut tree = Tree {
            nodes: Vec::new(),
            paint: Vec::new(),
            free: Vec::new(),
            gone: Vec::new(),
            unit: 1.0,
            window: [0; 2],
            covered: [0; 4],
            last_keyboard: 0,
            keyboard_move: false,
            right_to_left: false,
            colors: Field::new(Vec::new()),
            colors_used: 0,
            colors_sent: 0,
            motions: Field::new(Vec::new()),
            shaders: Field::new(Vec::new()),
            shaders_dev: false,
            paints: Field::new(Vec::new()),
            light: Field::new(None),
            behind_bars: Field::new(false),
            behind_bars_nodes: Vec::new(),
            takes_back: Field::new(false),
            scale: Field::new(None),
            bare: false,
            focus: None,
            typing: None,
            lost: false,
            now: 0,
            leaving: Vec::new(),
            scroll_to: Vec::new(),
            captures: Vec::new(),
            told: Vec::new(),
            movers: Vec::new(),
            shared_nodes: Vec::new(),
            cross_share: CrossShare::None,
            to_on_top: None,
            drop_leaving_pages: false,
            peeking: Default::default(),
            asks: Vec::new(),
            shrink_asks: Vec::new(),
            answers: HashMap::new(),
            older_answers: HashMap::new(),
            shrunk_answers: HashMap::new(),
            older_shrunk_answers: HashMap::new(),
            visited: 0,
            failed: Vec::new(),
            room: Room::default(),
        };
        tree.new_node(Some(Kind::Stack), None);
        // Everybody has it from the start.
        tree.paint[0].made = true;
        tree
    }

    fn new_node(&mut self, kind: Option<Kind>, content: Option<Content>) -> Id {
        // `free` has numbers that were used. The next one for the same slot is a new one.
        let old = self.free.pop();
        let id = old.map_or(self.nodes.len() as Id, |old| old.wrapping_add(SLOTS));
        assert!(slot(id) < slot(NOBODY), "too many nodes");
        // Rows come and go while a list moves. A new part takes the room that old ones had for their children, their text and their look.
        let (mut kids, mut shown) = (Vec::new(), Vec::new());
        let (mut content, mut look) = (Field::new(content), Field::new(None));
        if old.is_some() {
            let (node, paint) = (&mut self.nodes[slot(id)], &mut self.paint[slot(id)]);
            kids = std::mem::take(&mut node.kids);
            shown = std::mem::take(&mut paint.kids);
            kids.clear();
            shown.clear();
            if let text @ Some(Content::Text(_)) = &mut paint.content.now {
                self.room.texts.extend(text.take());
            }
            self.room.looks.extend(paint.look.now.take());
        }
        if let Some(Content::Text(_)) = content.now {
            content.spare = self.room.texts.pop();
        } else if kind.is_some() {
            look.spare = self.room.looks.pop();
        }
        let node = Node {
            id,
            kind,
            alive: true,
            values: Values::default(),
            parent: NOBODY,
            kids,
            dirty: true,
            stale: true,
            clear: false,
            behind_bars: false,
            sized_fill: [false; 2],
            span: [None; 2],
            least_span: [None; 2],
            size: [-1; 2],
            at: [0; 2],
            inside: [0; 2],
            own: None,
            tall: 0,
            base: 0,
            word: None,
            shrink_to: 0.0,
            shrink_height: 0.0,
            shrunk: 1.0,
            rest: [0; 2],
            place: None,
        };
        let paint = Paint {
            content,
            look,
            hears: Field::new(0),
            says: Field::new(None),
            offers: Field::new(Vec::new()),
            tip: Field::new(String::new()),
            carries: Field::new(String::new()),
            zoom: Field::new([1.0; 2]),
            selection: Field::new(None),
            effects: Field::new(Vec::new()),
            outline: Field::new(None),
            above_flights: Field::new(false),
            motion: 0,
            ways: Ways::default(),
            moves: None,
            own: None,
            labels: None,
            comes: false,
            goes: false,
            leaving: false,
            page_exit: false,
            made: false,
            fresh: false,
            host: NOBODY,
            kids: shown,
            regroup: true,
            slot: 0,
            place: None,
            clip_cross: true,
            bars: false,
            scroll: None,
            scrolled: None,
            shift: [0; 2],
            furthest: 0,
            shared: None,
            sent_shrunk: 1.0,
            shared_dup: false,
        };
        if old.is_some() {
            self.nodes[slot(id)] = node;
            self.paint[slot(id)] = paint;
        } else {
            self.nodes.push(node);
            self.paint.push(paint);
        }
        id
    }

    /// A new node that holds others. It isn't on the screen before `insert`. It is quickest to put it in its place first,
    /// and then the ones inside it.
    pub fn add(&mut self, kind: Kind) -> Id {
        self.new_node(Some(kind), None)
    }

    /// A new node that shows something.
    pub fn add_leaf(&mut self, content: Content) -> Id {
        self.new_node(None, Some(content))
    }

    /// A new node like a box, whose children are inside a native view.
    pub fn add_holder(&mut self) -> Id {
        let content = Content::Phone {
            name: String::new(),
            data: vec![],
        };
        self.new_node(Some(Kind::Box), Some(content))
    }

    fn known(&self, id: Id) -> Result<usize, Refused> {
        let n = slot(id);
        if self
            .nodes
            .get(n)
            .is_some_and(|node| node.alive && node.id == id)
        {
            Ok(n)
        } else {
            Err(Refused::NoNode)
        }
    }

    /// Puts a node before the child that is at `index` when the node isn't there, or at the end. Moves it when it is
    /// already somewhere.
    pub fn insert(&mut self, parent: Id, index: usize, id: Id) -> Result<(), Refused> {
        let (p, n) = (self.known(parent)?, self.known(id)?);
        if matches!(self.nodes[p].kind, None | Some(Kind::Space)) {
            return Err(Refused::HoldsNothing);
        }
        let (mut above, mut up) = (0, parent);
        while up != NOBODY {
            if up == id {
                return Err(Refused::InsideItself);
            }
            above += 1;
            up = self.nodes[slot(up)].parent;
        }
        if id == WINDOW {
            return Err(Refused::InsideItself);
        }
        if above + self.height(n) > MAX_DEPTH {
            return Err(Refused::TooDeep);
        }
        let was = self.nodes[n].parent;
        self.unlink(id);
        let kids = &mut self.nodes[p].kids;
        kids.insert(index.min(kids.len()), id);
        self.nodes[n].parent = parent;
        self.mark_dirty(parent);
        if (was == WINDOW) != (parent == WINDOW) {
            // Only there does it keep clear of the bars.
            self.mark_dirty(id);
        }
        self.keep_clear(id);
        self.mark_regroup(parent);
        Ok(())
    }

    /// How many nodes are inside each other. No tree is deeper than `MAX_DEPTH`, also one that isn't on the screen. A
    /// scroll counts as two, so that a list always has room for its rows.
    fn height(&self, n: usize) -> usize {
        let node = &self.nodes[n];
        let least = if matches!(node.kind, Some(Kind::Scroll { .. })) {
            1
        } else {
            0
        };
        1 + node
            .kids
            .iter()
            .map(|&kid| self.height(slot(kid)))
            .max()
            .unwrap_or(least)
    }

    fn unlink(&mut self, id: Id) {
        let parent = std::mem::replace(&mut self.nodes[slot(id)].parent, NOBODY);
        if parent != NOBODY {
            let kids = &mut self.nodes[slot(parent)].kids;
            // Many that go at once go from the last one on.
            if kids.last() == Some(&id) {
                kids.pop();
            } else if let Some(at) = kids.iter().position(|&kid| kid == id) {
                kids.remove(at);
            }
            self.mark_dirty(parent);
            self.keep_clear(parent);
            self.mark_regroup(parent);
        }
    }

    /// For a renderer that begins again and has only the window. The next `present` sends all there is, without the motions of
    /// what comes or goes. Fields keep the keyboard, and scrolls stay where they are.
    pub fn begin_again(&mut self) {
        self.gone.clear();
        self.leaving.clear();
        self.captures.clear();
        self.cross_share = CrossShare::None;
        self.to_on_top = None;
        self.drop_leaving_pages = false;
        self.keyboard_move = false;
        self.lost = false;
        self.typing = self.typing.filter(|&id| self.known(id).is_ok());
        self.bare = true;
        self.colors_sent = 0;
        let mut places = Vec::new();
        for (node, paint) in self.nodes.iter_mut().zip(&mut self.paint) {
            let was_made = std::mem::replace(&mut paint.made, node.id == WINDOW);
            if !node.alive {
                if was_made {
                    self.free.push(node.id);
                }
                continue;
            }
            if let Some([x, y]) = paint.scrolled.take() {
                let [x, y] = [
                    x.saturating_add(paint.shift[X]),
                    y.saturating_add(paint.shift[Y]),
                ];
                let from_start = if self.right_to_left {
                    paint.furthest.saturating_sub(x)
                } else {
                    x
                };
                places.push((node.id, [from_start, y], ScrollWay::Jump));
            }
            if let Some(Content::Counting { count, .. }) = &mut paint.content.now {
                count.motion = 0;
            }
            paint.fresh = node.id == WINDOW;
            paint.comes = false;
            paint.goes = false;
            paint.leaving = false;
            paint.page_exit = false;
            paint.host = NOBODY;
            paint.kids.clear();
            paint.regroup = true;
            paint.place = None;
            paint.scroll = None;
            paint.shift = [0; 2];
            paint.furthest = 0;
            paint.shared_dup = false;
            paint.sent_shrunk = 1.0;
            node.shrunk = 1.0;
            if let Some(moves) = &mut paint.moves {
                moves.forget();
            }
            node.place = None;
            // It may have other letters.
            if matches!(
                paint.content.now,
                Some(Content::Text(_) | Content::Input(_) | Content::Counting { .. })
            ) {
                node.own = None;
                node.word = None;
            }
        }
        self.answers.clear();
        self.older_answers.clear();
        self.shrunk_answers.clear();
        self.older_shrunk_answers.clear();
        self.forget();
        // What the script asked for since then comes after it.
        places.append(&mut self.scroll_to);
        self.scroll_to = places;
        self.focus = self.focus.or(self.typing);
    }

    /// Whether the renderer has this node.
    pub fn is_made(&self, id: Id) -> bool {
        self.known(id).is_ok_and(|n| self.paint[n].made)
    }

    /// Removes a node and everything in it.
    pub fn remove(&mut self, id: Id) -> Result<(), Refused> {
        self.known(id)?;
        if id == WINDOW {
            return Err(Refused::OtherPart);
        }
        self.unlink(id);
        let mut left = vec![id];
        while let Some(id) = left.pop() {
            let n = slot(id);
            self.nodes[n].alive = false;
            if self.nodes[n].behind_bars {
                self.nodes[n].behind_bars = false;
                self.behind_bars_nodes.retain(|&kept| kept != id);
            }
            left.append(&mut self.nodes[n].kids);
            if self.paint[n].made {
                self.gone.push(id);
            } else {
                self.free.push(id);
            }
        }
        self.scroll_to
            .retain(|&(id, ..)| self.nodes[slot(id)].alive);
        self.focus = self.focus.filter(|&id| self.nodes[slot(id)].alive);
        Ok(())
    }

    pub fn kids(&self, id: Id) -> &[Id] {
        self.known(id).map_or(&[], |n| &self.nodes[n].kids)
    }

    fn mark_dirty(&mut self, id: Id) {
        self.mark_stale(id);
        let mut up = id;
        while up != NOBODY {
            let node = &mut self.nodes[slot(up)];
            if node.dirty {
                break;
            }
            node.dirty = true;
            node.span = [None; 2];
            node.least_span = [None; 2];
            node.size = [-1; 2];
            let own = node.kind == Some(Kind::Own);
            let at = std::mem::replace(&mut up, node.parent);
            if own {
                self.try_own_again(slot(at));
            }
        }
    }

    /// After a change of a node, or of what is in it. A page has the room of the bars in its pads, or else the one part that
    /// fills it has. Inside `behind_bars`, neither keeps clear of them. Each node knows which, because `arrange` takes the
    /// children out of a node while it is at work on them.
    fn keep_clear(&mut self, id: Id) {
        if id != NOBODY && id != WINDOW {
            self.clear_or_not(id);
            let parent = self.nodes[slot(id)].parent;
            if parent != NOBODY && parent != WINDOW {
                self.clear_or_not(parent);
            }
        }
        let mut page = id;
        while page != NOBODY && self.nodes[slot(page)].parent != WINDOW {
            page = self.nodes[slot(page)].parent;
        }
        if page == NOBODY || page == WINDOW {
            return;
        }
        self.clear_or_not(page);
        for index in 0..self.nodes[slot(page)].kids.len() {
            let kid = self.nodes[slot(page)].kids[index];
            self.clear_or_not(kid);
            if self.nodes[slot(kid)].kind == Some(Kind::Stack) {
                for nested in 0..self.nodes[slot(kid)].kids.len() {
                    let grandkid = self.nodes[slot(kid)].kids[nested];
                    self.clear_or_not(grandkid);
                }
            }
        }
    }

    fn is_behind(&self, id: Id) -> bool {
        let mut step = id;
        let mut steps = 0;
        while steps < 8 {
            let node = &self.nodes[slot(step)];
            if node.behind_bars {
                return true;
            }
            if node.kind == Some(Kind::Column)
                && node.values.pad == [[0.0; 2]; 2]
                && let [only] = node.kids[..]
            {
                step = only;
                steps += 1;
            } else {
                return false;
            }
        }
        false
    }

    fn stack_with_behind(&self, id: Id) -> bool {
        let node = &self.nodes[slot(id)];
        node.parent != NOBODY
            && self.nodes[slot(node.parent)].parent == WINDOW
            && self.nodes[slot(node.parent)].kids.len() == 1
            && node.kind == Some(Kind::Stack)
            && node.values.pad == [[0.0; 2]; 2]
            && node.kids.iter().any(|&kid| self.is_behind(kid))
    }

    fn clear_or_not(&mut self, id: Id) {
        let node = &self.nodes[slot(id)];
        let clear = if node.parent == WINDOW {
            match node.kids[..] {
                [kid] if self.is_behind(kid) || self.stack_with_behind(kid) => false,
                [kid] if self.fills_page(slot(kid)) => false,
                _ => true,
            }
        } else if self.is_behind(id) || self.stack_with_behind(id) {
            false
        } else if node.parent != NOBODY && self.stack_with_behind(node.parent) {
            true
        } else {
            self.fills_page(slot(id)) && !matches!(node.kids[..], [only] if self.is_behind(only))
        };
        if node.clear != clear {
            self.nodes[slot(id)].clear = clear;
            self.mark_dirty(id);
        }
    }

    /// Opts a subtree out of automatic bar and keyboard clearance (`behind_bars { .. }`).
    pub fn set_behind_bars(&mut self, id: Id, on: bool) -> Result<(), Refused> {
        let n = self.known(id)?;
        if self.nodes[n].behind_bars != on {
            self.nodes[n].behind_bars = on;
            if on {
                self.behind_bars_nodes.push(id);
            } else {
                self.behind_bars_nodes.retain(|&kept| kept != id);
            }
            self.keep_clear(id);
            self.mark_dirty(id);
        }
        Ok(())
    }

    pub(super) fn has_behind_bars(&self) -> bool {
        self.behind_bars_nodes.iter().any(|&id| {
            let mut step = id;
            while step != NOBODY && step != WINDOW {
                let node = &self.nodes[slot(step)];
                if !node.alive {
                    return false;
                }
                step = node.parent;
            }
            step == WINDOW
        })
    }

    fn mark_stale(&mut self, id: Id) {
        let mut up = id;
        while up != NOBODY && !self.nodes[slot(up)].stale {
            self.nodes[slot(up)].stale = true;
            up = self.nodes[slot(up)].parent;
        }
    }

    /// The children of the first one around it that the renderer knows have changed.
    fn mark_regroup(&mut self, id: Id) {
        self.mark_stale(id);
        let mut up = id;
        while up != NOBODY {
            self.paint[slot(up)].regroup = true;
            if self.is_shown(slot(up)) {
                break;
            }
            up = self.nodes[slot(up)].parent;
        }
    }

    /// Whether the renderer has to know it. Once it does, it stays, because taking it out again would move everything
    /// that is inside.
    fn is_shown(&self, n: usize) -> bool {
        let paint = &self.paint[n];
        matches!(
            self.nodes[n].kind,
            None | Some(Kind::Box | Kind::Scroll { .. })
        ) || paint.made
            || paint.look.now.is_some()
            || paint.hears.now != 0
            || paint.says.now.is_some()
            || !paint.offers.now.is_empty()
            || !paint.tip.now.is_empty()
            || !paint.carries.now.is_empty()
            || paint.zoom.now[0] > 1.0
            || !paint.effects.now.is_empty()
            || self.captures.iter().any(|it| it.1 == self.nodes[n].id)
            || paint.outline.now.is_some()
            || paint.above_flights.now
            || paint.ways.any()
            || paint.moves.is_some()
            || paint.motion != 0
            || paint.shared.is_some()
    }

    /// Turns a row into a column, for example. A scroll stays a scroll, and a holder a box.
    pub fn set_kind(&mut self, id: Id, kind: Kind) -> Result<(), Refused> {
        let n = self.known(id)?;
        let Some(old) = self.nodes[n].kind else {
            return Err(Refused::OtherPart);
        };
        let scrolls = |kind| matches!(kind, Kind::Scroll { .. });
        let holder = self.paint[n].content.now.is_some();
        if scrolls(old) != scrolls(kind) || id == WINDOW || holder {
            return Err(Refused::OtherPart);
        }
        if kind == Kind::Space && !self.nodes[n].kids.is_empty() {
            return Err(Refused::HoldsNothing);
        }
        if old != kind {
            self.nodes[n].kind = Some(kind);
            self.mark_dirty(id);
            self.keep_clear(id);
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// After a change that can make the renderer know a node.
    fn shown_or_not(&mut self, id: Id) {
        self.mark_stale(id);
        if !self.paint[slot(id)].made {
            self.paint[slot(id)].regroup = true;
            let parent = self.nodes[slot(id)].parent;
            if parent != NOBODY {
                self.mark_regroup(parent);
            }
        }
    }

    pub(crate) fn values(&self, id: Id) -> Option<&Values> {
        self.known(id).ok().map(|n| &self.nodes[n].values)
    }

    /// On these axes a sized body learns its room from outside, even if it overflows.
    pub(crate) fn set_sized_fill(&mut self, id: Id, axes: [bool; 2]) {
        let node = &mut self.nodes[slot(id)];
        if node.sized_fill != axes {
            node.sized_fill = axes;
            self.mark_dirty(id);
        }
    }

    pub fn set_values(&mut self, id: Id, values: Values) -> Result<(), Refused> {
        let n = self.known(id)?;
        if self.nodes[n].values != values {
            self.nodes[n].values = values;
            self.mark_dirty(id);
            self.keep_clear(id);
        }
        Ok(())
    }

    /// Sets `shrink_to` (minimum font size in pixels, 0 disables) and optional height bound in pixels for a text node.
    pub fn set_shrink(
        &mut self,
        id: Id,
        shrink_to: f32,
        shrink_height: f32,
    ) -> Result<(), Refused> {
        let n = self.known(id)?;
        let shrink_to = if shrink_to.is_finite() && shrink_to > 0.0 {
            shrink_to
        } else {
            0.0
        };
        let shrink_height = if shrink_height.is_finite() && shrink_height > 0.0 {
            shrink_height
        } else {
            0.0
        };
        let node = &mut self.nodes[n];
        if node.shrink_to != shrink_to || node.shrink_height != shrink_height {
            node.shrink_to = shrink_to;
            node.shrink_height = shrink_height;
            self.mark_dirty(id);
        }
        Ok(())
    }

    /// The same as `set_content` for a text with one style, without new memory when there is room.
    pub fn set_plain(&mut self, id: Id, plain: &Plain) -> Result<(), Refused> {
        let n = self.known(id)?;
        let content = &mut self.paint[n].content;
        let Some(Content::Text(old)) = &content.now else {
            return Err(Refused::OtherPart);
        };
        if plain.is(old) {
            return Ok(());
        }
        content.write(|now| {
            if let Some(Content::Text(now)) = now {
                return plain.write(now);
            }
            let mut text = Paragraph::default();
            plain.write(&mut text);
            *now = Some(Content::Text(text));
        });
        self.nodes[n].own = None;
        self.nodes[n].word = None;
        self.mark_stale(id);
        self.mark_dirty(id);
        Ok(())
    }

    /// Shows something else of the same sort: another text, but not an image instead of a text.
    pub fn set_content(&mut self, id: Id, content: Content) -> Result<(), Refused> {
        let n = self.known(id)?;
        let paint = &mut self.paint[n];
        let same_size = match (&paint.content.now, &content) {
            (Some(old), new) if std::mem::discriminant(old) != std::mem::discriminant(new) => {
                return Err(Refused::OtherPart);
            }
            (None, _) => return Err(Refused::OtherPart),
            (Some(old), new) => old.same_size(new),
        };
        if paint.content.set(Some(content)) {
            self.mark_stale(id);
            if !same_size {
                self.nodes[n].own = None;
                self.nodes[n].word = None;
                self.mark_dirty(id);
            }
        }
        Ok(())
    }

    /// What holds others has one, and a text, a picture or a field has none.
    pub(crate) fn kind(&self, id: Id) -> Option<Kind> {
        self.nodes[self.known(id).ok()?].kind
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        let parent = self.nodes[self.known(id).ok()?].parent;
        (parent != NOBODY).then_some(parent)
    }

    pub fn content_of(&self, id: Id) -> Option<&Content> {
        self.paint[self.known(id).ok()?].content.now.as_ref()
    }

    /// Whether `id` is still alive or still kept on the renderer (for example while exiting).
    pub fn is_alive_or_made(&self, id: Id) -> bool {
        let index = slot(id);
        index < self.nodes.len()
            && self.nodes[index].id == id
            && (self.nodes[index].alive || self.paint[index].made)
    }

    /// Content of `id` while it is alive or still rendered on screen, including while exiting.
    pub fn rendered_content_of(&self, id: Id) -> Option<&Content> {
        let index = slot(id);
        if index < self.nodes.len()
            && self.nodes[index].id == id
            && (self.nodes[index].alive || self.paint[index].made)
        {
            self.paint[index].content.now.as_ref()
        } else {
            None
        }
    }

    /// Children of `id` that the renderer currently holds, including exiting nodes.
    pub fn rendered_kids(&self, id: Id) -> &[Id] {
        let index = slot(id);
        if index < self.nodes.len() && self.nodes[index].id == id && self.paint[index].made {
            &self.paint[index].kids
        } else {
            &[]
        }
    }

    /// Whether `id` is leaving or will stay visible on the renderer for an `exit` motion in the next `present`.
    pub fn will_exit(&self, id: Id) -> bool {
        let index = slot(id);
        if index >= self.nodes.len() || self.nodes[index].id != id || !self.paint[index].made {
            return false;
        }
        let paint = &self.paint[index];
        if paint.leaving {
            let now = self.now;
            return self
                .leaving
                .iter()
                .any(|&(leaving_id, end)| leaving_id == id && now < end && end <= now + LONGEST);
        }
        if self.nodes[index].alive || !paint.goes || paint.ways.exit == Way::None {
            return false;
        }
        let mut remaining = vec![id];
        while let Some(node) = remaining.pop() {
            let at = slot(node);
            if self.nodes[at].alive {
                continue;
            }
            let Ways { exit, motion, .. } = self.paint[at].ways;
            if exit != Way::None && self.length(motion) > 0 {
                return true;
            }
            remaining.extend(&self.paint[at].kids);
        }
        false
    }

    /// How many pixels one unit of a script has.
    pub fn unit(&self) -> f32 {
        self.unit
    }

    pub fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    /// As it was told: left, top, right, bottom.
    pub fn covered(&self) -> [i32; 4] {
        self.covered
    }

    /// The renderer has this value already, so it isn't sent back.
    fn typed(&mut self, id: Id, run: u32, value: &str) -> Result<(), Refused> {
        let n = self.known(id)?;
        let Some(Content::Input(input)) = &self.paint[n].content.now else {
            return Err(Refused::OtherPart);
        };
        let typed = |input: &Input| Input {
            run,
            value: value.to_owned(),
            ..input.clone()
        };
        let now = Content::Input(typed(input));
        let sent = match &self.paint[n].content.sent {
            Some(Some(Content::Input(sent))) => typed(sent),
            _ => typed(input),
        };
        self.set_content(id, now)?;
        self.paint[n].content.sent = Some(Some(Content::Input(sent)));
        Ok(())
    }

    /// Sets the cursor or marked range of an `input`, in Unicode code points. Places outside the text are moved to its end.
    pub fn set_selection(&mut self, id: Id, selection: Option<[i32; 2]>) -> Result<(), Refused> {
        let n = self.known(id)?;
        let Some(Content::Input(input)) = &self.paint[n].content.now else {
            return Err(Refused::OtherPart);
        };
        let next = if input.is_hidden() {
            None
        } else {
            selection.map(|[from, to]| {
                let len = input.value.chars().count().min(FAR as usize) as i32;
                [from.clamp(0, len), to.clamp(0, len)]
            })
        };
        if self.paint[n].selection.set(next) {
            self.mark_stale(id);
        }
        Ok(())
    }

    /// Records a selection reported by the renderer when its run matches the engine's text.
    fn selected(&mut self, id: Id, run: u32, from: i32, to: i32) -> Option<(i32, i32)> {
        let n = self.known(id).ok()?;
        let Some(Content::Input(input)) = &self.paint[n].content.now else {
            return None;
        };
        if input.is_hidden() || input.bits & Input::HEARS_SELECT == 0 || run != input.run {
            return None;
        }
        let len = input.value.chars().count().min(FAR as usize) as i32;
        let pair = [from.clamp(0, len), to.clamp(0, len)];
        self.paint[n].selection.now = Some(pair);
        self.paint[n].selection.sent = Some(Some(pair));
        Some((pair[0], pair[1]))
    }

    /// The size of an image, a canvas or a view from the phone, in pixels. A text is measured.
    pub fn set_own_size(&mut self, id: Id, size: [i32; 2]) -> Result<(), Refused> {
        let n = self.known(id)?;
        if self.is_text(n) || self.nodes[n].kind.is_some() {
            return Err(Refused::OtherPart);
        }
        let size = Some(size.map(|pixels| pixels.clamp(0, 1_000_000)));
        if self.nodes[n].own != size {
            self.nodes[n].own = size;
            self.mark_dirty(id);
        }
        Ok(())
    }

    /// Whether a leaf part can change its opacity.
    pub(super) fn can_fade(&self, n: usize) -> bool {
        matches!(
            self.paint[n].content.now,
            Some(Content::Text(_) | Content::Canvas(_) | Content::Counting { .. })
        )
    }

    /// Only for a box, holder, text, counting or canvas. Leaves take opacity only.
    pub fn set_look(&mut self, id: Id, look: Option<Look>) -> Result<(), Refused> {
        let n = self.known(id)?;
        let leaf_fade = self.nodes[n].kind.is_none() && self.can_fade(n);
        if matches!(self.nodes[n].kind, Some(Kind::Scroll { .. }))
            || self.nodes[n].kind.is_none() && !leaf_fade
        {
            return Err(Refused::OtherPart);
        }
        if leaf_fade
            && look.as_ref().is_some_and(|it| {
                *it != Look {
                    opacity: it.opacity,
                    ..Look::default()
                }
            })
        {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].look.now.as_deref() != look.as_ref() {
            self.paint[n].look.write(|now| match (now, look) {
                (Some(now), Some(look)) => **now = look,
                (now, look) => *now = look.map(Box::new),
            });
            let page = self.nodes[n].parent;
            if page != NOBODY && self.nodes[slot(page)].parent == WINDOW {
                self.keep_clear(id);
            }
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// The bits of `hears` in docs/screen.md, which are in [`hears`]. The renderer refuses those that a part can't hear, so they stop here.
    pub fn set_hears(&mut self, id: Id, bits: u16) -> Result<(), Refused> {
        let n = self.known(id)?;
        let able = match self.nodes[n].kind {
            None => 0,
            Some(Kind::Scroll { .. }) => hears::SCROLLING,
            Some(_) => hears::BOX,
        };
        if bits & !able != 0 {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].hears.set(bits) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    pub fn hears(&self, id: Id) -> u16 {
        self.known(id).map_or(0, |n| self.paint[n].hears.now)
    }

    /// What someone can do with a box besides a tap, by name. Not more than 255, and the renderer shows them in this order.
    pub fn set_offers(&mut self, id: Id, mut names: Vec<String>) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        names.truncate(usize::from(u8::MAX));
        if self.paint[n].offers.set(names) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// What the phone shows about a box after a long press, or while a mouse rests on it. Empty is nothing.
    pub fn set_tip(&mut self, id: Id, words: &str) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].tip.now != words && self.paint[n].tip.set(words.into()) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Plain text that a long press drags away from a box. Empty ends it.
    pub fn set_carries(&mut self, id: Id, words: &str) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].carries.now != words && self.paint[n].carries.set(words.into()) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Lets two fingers make the only child of a box so much larger. It stays as large as they made it.
    pub fn set_zoom(&mut self, id: Id, most: f32) -> Result<(), Refused> {
        let n = self.known(id)?;
        let now = self.paint[n].zoom.now[1];
        self.set_zoom_to(id, most, now)
    }

    /// The same, and makes it this large now.
    pub fn set_zoom_to(&mut self, id: Id, most: f32, now: f32) -> Result<(), Refused> {
        let n = self.known(id)?;
        let holder = self.paint[n].content.now.is_some();
        if id == WINDOW || holder || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. }))
        {
            return Err(Refused::OtherPart);
        }
        // Also what isn't a number becomes 1.
        let most = if most > 1.0 { most.min(100.0) } else { 1.0 };
        let now = if now.is_finite() {
            now.clamp(1.0, most)
        } else {
            1.0
        };
        if self.paint[n].zoom.set([most, now]) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Sets visual effects on a box or holder (blur, colour matrix, effect shader). Empty clears effects.
    pub fn set_effects(&mut self, id: Id, mut effects: Vec<Effect>) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        effects.truncate(MOST_EFFECTS);
        if self.paint[n].effects.set(effects) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Schedules a `capture` change (39) for `id` in the next `present` block, making sure the renderer has a view for it.
    pub fn request_capture(&mut self, token: u32, id: Id) -> Result<(), Refused> {
        let _ = self.known(id)?;
        if id == WINDOW || token == 0 {
            return Err(Refused::OtherPart);
        }
        self.captures.push((token, id));
        self.shown_or_not(id);
        Ok(())
    }

    pub fn says(&self, id: Id) -> Option<&Says> {
        self.paint[self.known(id).ok()?].says.now.as_deref()
    }

    /// Not for the window. Screen readers go straight to what is in it.
    pub fn set_says(&mut self, id: Id, says: Option<Says>) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].says.set(says.map(Box::new)) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// The same as `set_says`, without new memory when there is room.
    pub fn say(&mut self, id: Id, says: Saying) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW {
            return Err(Refused::OtherPart);
        }
        let Saying {
            role,
            state,
            label,
            value,
        } = says;
        let same = |now: &Says| {
            (now.role, now.state, &*now.label, &*now.value) == (role, state, label, value)
        };
        if !self.paint[n].says.now.as_deref().is_some_and(same) {
            self.paint[n].says.write(|now| {
                let now = now.get_or_insert_default();
                (now.role, now.state) = (role, state);
                put_text(&mut now.label, label);
                put_text(&mut now.value, value);
            });
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// How changes of its place and look are shown from now on. 0 is at once.
    pub fn set_motion(&mut self, id: Id, motion: u16) -> Result<(), Refused> {
        let n = self.known(id)?;
        if self.paint[n].motion != motion {
            self.paint[n].motion = motion;
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// Sets the `shared` key and motion for pairing a leaving box with an arriving one.
    pub fn set_shared(&mut self, id: Id, shared: Option<(String, u16)>) -> Result<(), Refused> {
        self.set_shared_in(id, shared.map(|(key, motion)| (0, key, motion)))
    }

    /// Sets the `shared` key, owning screen scope and motion for pairing within that screen.
    pub fn set_shared_in(
        &mut self,
        id: Id,
        shared: Option<(u64, String, u16)>,
    ) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].shared != shared {
            let was = self.paint[n].shared.is_some();
            let now = shared.is_some();
            self.paint[n].shared = shared;
            self.paint[n].shared_dup = false;
            if now && !was && !self.shared_nodes.contains(&id) {
                self.shared_nodes.push(id);
            }
            if was != now {
                self.shown_or_not(id);
            }
        }
        Ok(())
    }

    /// Keeps this box drawn above flying `shared` parts while they move.
    pub fn set_above_flights(&mut self, id: Id, above: bool) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        if self.paint[n].above_flights.set(above) {
            self.shown_or_not(id);
        }
        Ok(())
    }

    pub fn set_shared_dup(&mut self, id: Id, dup: bool) {
        if let Ok(n) = self.known(id) {
            self.paint[n].shared_dup = dup;
        }
    }

    pub fn shared_key(&self, id: Id) -> Option<&str> {
        let n = self.known(id).ok()?;
        self.paint[n].shared.as_ref().map(|it| it.1.as_str())
    }

    pub fn shared_scope(&self, id: Id) -> Option<(u64, &str)> {
        let n = self.known(id).ok()?;
        self.paint[n]
            .shared
            .as_ref()
            .map(|it| (it.0, it.1.as_str()))
    }

    pub fn has_shared(&self) -> bool {
        !self.shared_nodes.is_empty()
    }

    /// Sets cross-screen pairing for the next `present()`.
    pub fn set_cross_share(&mut self, cross: CrossShare) {
        self.cross_share = cross;
    }

    /// The window of the phone, in pixels. `unit` is how many pixels one unit of a script has.
    pub fn set_window(&mut self, width: i32, height: i32, unit: f32, right_to_left: bool) {
        if self.unit != unit || self.right_to_left != right_to_left {
            self.unit = unit;
            self.right_to_left = right_to_left;
            self.forget();
        }
        if self.window != [width, height] {
            self.window = [width, height];
            self.mark_dirty(WINDOW);
        }
    }

    /// What the bars of the phone and the keyboard cover, in pixels: left, top, right, bottom. What lies on the window goes on behind them, and
    /// what is inside keeps clear of them. When a single part with a colour fills it, that part goes on behind them too.
    pub fn set_covered(&mut self, covered: [i32; 4]) {
        let covered = covered.map(|side| side.clamp(0, 1_000_000));
        if self.covered == covered {
            return;
        }
        self.covered = covered;
        self.mark_dirty(WINDOW);
        for page_index in 0..self.nodes[0].kids.len() {
            let id = self.nodes[0].kids[page_index];
            self.mark_dirty(id);
            for index in 0..self.nodes[slot(id)].kids.len() {
                let kid = self.nodes[slot(id)].kids[index];
                self.mark_dirty(kid);
                if self.nodes[slot(kid)].kind == Some(Kind::Stack) {
                    for nested in 0..self.nodes[slot(kid)].kids.len() {
                        let grandkid = self.nodes[slot(kid)].kids[nested];
                        if self.nodes[slot(grandkid)].clear {
                            self.mark_dirty(grandkid);
                        }
                    }
                }
            }
        }
    }

    pub fn set_colors<C: IntoIterator<Item = u32, IntoIter: Clone>>(&mut self, colors: C) {
        let colors = colors.into_iter();
        if !self.colors.now.iter().copied().eq(colors.clone()) {
            self.colors.write(|now| {
                now.clear();
                now.extend(colors);
            });
        }
    }

    /// Sets the AGSL shader program table (empty for apps without shaders).
    pub fn set_shaders(&mut self, shaders: Vec<String>, developing: bool) {
        self.shaders_dev = developing;
        self.shaders.set(shaders);
    }

    /// Replaces the shader fills table (empty for apps without shaders).
    pub fn set_paints(&mut self, mut paints: Vec<ShaderFill>) {
        for paint in &mut paints {
            for uniform in &mut paint.uniforms {
                if let ShaderUniform::Track(track) = uniform {
                    normalize_points(&mut track.points);
                    if matches!(track.along, Along::Time(_)) && track.points.is_empty() {
                        *uniform = ShaderUniform::Float(0.0);
                    }
                }
            }
        }
        self.paints.set(paints);
    }

    /// Fallback colour of a shader fill, or the colour itself when plain.
    pub fn fallback_of(&self, color: Color) -> Color {
        match color {
            Color::Shader(at) => self
                .paints
                .now
                .get(at as usize)
                .map_or(Color::None, |p| p.fallback),
            other => other,
        }
    }

    /// The colour behind the phone's bar at the top, when a part of the page that is in front gives it.
    pub fn behind_bars(&self) -> Option<Color> {
        let mut pages = self.nodes[0].kids.iter().rev();
        pages.find_map(|&page| {
            let mut step = *self.nodes[slot(page)].kids.first()?;
            let mut steps = 0;
            while steps < 8 {
                let n = slot(step);
                if let Some(look) = self.paint[n].look.now.as_deref()
                    && look.fill != Color::None
                    && (self.nodes[n].clear || self.nodes[n].behind_bars || self.is_behind(step))
                {
                    return Some(self.fallback_of(look.fill));
                }
                if self.nodes[n].behind_bars || self.stack_with_behind(step) {
                    step = *self.nodes[n].kids.first()?;
                    steps += 1;
                } else {
                    return None;
                }
            }
            None
        })
    }

    pub fn set_light(&mut self, light: bool) {
        self.light.set(Some(light));
    }

    pub fn set_takes_back(&mut self, takes: bool) {
        self.takes_back.set(takes);
    }

    pub fn set_scale(&mut self, unit: f32, font_scale: f32) {
        self.scale.set(Some([unit, font_scale]));
    }

    pub fn has_scale(&self) -> bool {
        self.scale.now.is_some()
    }

    /// The next block that `present` gives can have the room of this one.
    pub fn reuse(&mut self, block: Vec<u8>) {
        self.room.out = block;
    }

    pub fn set_motions(&mut self, motions: Vec<Motion>) {
        self.motions.set(motions);
    }

    /// Its place in the table of motions, for [`set_motion`](Self::set_motion).
    pub fn motion_for(&mut self, motion: Motion) -> u16 {
        let place = self.motions.now.iter().position(|it| *it == motion);
        let place = place.unwrap_or_else(|| {
            let mut all = self.motions.now.clone();
            all.push(motion);
            self.motions.set(all);
            self.motions.now.len() - 1
        });
        u16::try_from(place + 1).unwrap_or(0)
    }

    /// `WINDOW` takes the focus away.
    pub fn set_focus(&mut self, id: Id) -> Result<(), Refused> {
        self.known(id)?;
        self.focus = Some(id);
        Ok(())
    }

    /// Distance from the reading edge, before a covered screen leaves the tree.
    pub(crate) fn scroll_offset(&self, id: Id) -> Option<u32> {
        let n = self.known_scroll(id).ok()?;
        let paint = &self.paint[n];
        let [x, y] = paint.scrolled?;
        let offset = match self.nodes[n].kind {
            Some(Kind::Scroll { across: true }) if self.right_to_left => {
                paint.furthest.saturating_sub(x)
            }
            Some(Kind::Scroll { across: true }) => x,
            _ => y,
        };
        Some(offset.max(0) as u32)
    }

    /// How far a scroll shows from reading start now, or where it is about to jump.
    pub fn shown_scroll(&self, id: Id) -> i32 {
        if let Some(&(_, to, way)) = self.scroll_to.iter().rev().find(|it| it.0 == id)
            && way == ScrollWay::Jump
        {
            return to[self.scroll_axis(id).unwrap_or(1)];
        }
        self.scroll_offset(id).map_or(0, |it| it as i32)
    }

    /// Pixels from the start and the top of what is inside a scroll.
    pub fn scroll_to(&mut self, id: Id, to: [i32; 2], smooth: bool) -> Result<(), Refused> {
        let way = if smooth {
            ScrollWay::Smooth
        } else {
            ScrollWay::Jump
        };
        self.scroll_to_way(id, to, way)
    }

    /// Pixels from the start and the top of what is inside a scroll, with an explicit [`ScrollWay`].
    pub fn scroll_to_way(&mut self, id: Id, to: [i32; 2], way: ScrollWay) -> Result<(), Refused> {
        let n = self.known_scroll(id)?;
        // The place counts with all that has moved so far. Only what moves from here on comes on top of it.
        self.paint[n].shift = [0; 2];
        // A later `scroll_to` in the same block supersedes an earlier one (such as a remembered scroll position).
        self.scroll_to.retain(|&(scroll, ..)| scroll != id);
        self.scroll_to.push((id, to, way));
        Ok(())
    }

    /// Which axis a scroll moves along (`Some(0)` across, `Some(1)` down).
    pub fn scroll_axis(&self, id: Id) -> Option<usize> {
        let n = self.known(id).ok()?;
        match self.nodes[n].kind {
            Some(Kind::Scroll { across: true }) => Some(X),
            Some(Kind::Scroll { across: false }) => Some(Y),
            _ => None,
        }
    }

    /// Content size inside a scroll, after `layout`.
    pub fn scroll_inside(&self, id: Id) -> Option<[i32; 2]> {
        let n = self.known(id).ok()?;
        matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })).then_some(self.nodes[n].inside)
    }

    /// Top and bottom padding of a scroll in pixels, including bars and keyboard when clear.
    pub fn scroll_pads_y(&self, scroll: Id) -> [i32; 2] {
        let Ok(n) = self.known(scroll) else {
            return [0, 0];
        };
        self.pads(n, Y).map(|side| side as i32)
    }

    /// Converts logical reading-start scroll coordinates to physical `[x, y]` for the renderer.
    pub fn physical_scroll(&self, id: Id, logical: [i32; 2]) -> [i32; 2] {
        let Ok(n) = self.known(id) else {
            return logical;
        };
        let x = if self.right_to_left {
            let furthest = (self.nodes[n].inside[X] - self.nodes[n].size[X]).max(0);
            furthest.saturating_sub(logical[X])
        } else {
            logical[X]
        };
        [x, logical[Y]]
    }

    /// Physical `[x, y]` and `[width, height]` of `id` relative to ancestor `scroll`'s content origin, after `layout`.
    /// Intermediate scrolls use `overrides` if present, otherwise their last known physical scroll offset.
    pub fn in_scroll(
        &self,
        id: Id,
        scroll: Id,
        overrides: &[(Id, [i32; 2])],
    ) -> Option<([i32; 2], [i32; 2])> {
        let size = self.size(id)?;
        let mut place = self.at(id)?;
        let mut up = self.parent(id)?;
        while up != scroll {
            let n = self.known(up).ok()?;
            let at = self.nodes[n].at;
            let mut moved = [0; 2];
            if matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })) {
                if let Some(&(_, over)) = overrides.iter().find(|it| it.0 == up) {
                    moved = over;
                } else {
                    let begins = if self.right_to_left {
                        (self.nodes[n].inside[X] - self.nodes[n].size[X]).max(0)
                    } else {
                        0
                    };
                    moved = self.paint[n].scrolled.unwrap_or([begins, 0]);
                }
            }
            for axis in [X, Y] {
                place[axis] = place[axis]
                    .saturating_add(at[axis])
                    .saturating_sub(moved[axis]);
            }
            up = self.parent(up)?;
        }
        Some((place, size))
    }

    /// Whether a scroll clips across its scroll axis (default `true`).
    pub fn set_scroll_clip(&mut self, id: Id, clip_cross: bool) -> Result<(), Refused> {
        let n = self.known_scroll(id)?;
        if self.paint[n].clip_cross != clip_cross {
            self.paint[n].clip_cross = clip_cross;
            self.mark_stale(id);
        }
        Ok(())
    }

    /// Whether a scroll shows Android's scroll bar (default `false`).
    pub fn set_scroll_bars(&mut self, id: Id, bars: bool) -> Result<(), Refused> {
        let n = self.known_scroll(id)?;
        if self.paint[n].bars != bars {
            self.paint[n].bars = bars;
            self.mark_stale(id);
        }
        Ok(())
    }

    /// Converts a non-negative finite `inset` in Drip units into whole pixels.
    pub(super) fn inset_px(&self, inset: f64) -> i64 {
        let pixels = inset * f64::from(self.unit);
        if pixels.is_finite() && pixels > 0.0 {
            solve::whole(pixels).min(1e6) as i64
        } else {
            0
        }
    }

    /// Computes the logical scroll offset along `scroll`'s axis to align `[start .. start + len]` at `at` (`0` Start, `1` Center, `2` End).
    /// Accounts for `scroll`'s padding (including bars and keyboard when `clear`), `sticky` header height, `inset` in units, and clamping to `[0, max_scroll]`.
    pub fn scroll_target(
        &self,
        scroll: Id,
        start: i64,
        len: i64,
        at: u8,
        sticky: i64,
        inset: f64,
    ) -> Option<i64> {
        let n = self.known(scroll).ok()?;
        let axis = match self.nodes[n].kind {
            Some(Kind::Scroll { across: true }) => X,
            Some(Kind::Scroll { across: false }) => Y,
            _ => return None,
        };
        let view = i64::from(self.nodes[n].size[axis]).max(0);
        let inside = i64::from(self.nodes[n].inside[axis]).max(0);
        let max_scroll = (inside - view).max(0);
        let pads = self.pads(n, axis);
        let inset_px = self.inset_px(inset);
        let vis_start = pads[0] as i64 + sticky + inset_px;
        let vis_end = (view - pads[1] as i64 - inset_px).max(vis_start);
        let goal = match at {
            1 => start + len / 2 - (vis_start + (vis_end - vis_start) / 2),
            2 => start + len - vis_end,
            _ => start - vis_start,
        };
        Some(goal.clamp(0, max_scroll))
    }

    fn known_scroll(&self, id: Id) -> Result<usize, Refused> {
        let n = self.known(id)?;
        if matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })) {
            Ok(n)
        } else {
            Err(Refused::OtherPart)
        }
    }

    /// Width and height in pixels, after `layout`.
    pub fn size(&self, id: Id) -> Option<[i32; 2]> {
        self.known(id).ok().map(|n| self.nodes[n].size)
    }

    /// Width and height of a leaf inside its pad, in pixels, after `layout`.
    pub fn drawn_size(&self, id: Id) -> Option<[i32; 2]> {
        let n = self.known(id).ok()?;
        let size = self.nodes[n].size;
        if self.nodes[n].kind.is_some() {
            return Some(size);
        }
        let [start, end] = self.pads(n, X).map(|side| side as i32);
        let [top, bottom] = self.pads(n, Y).map(|side| side as i32);
        Some([
            (size[X] - start - end).max(0),
            (size[Y] - top - bottom).max(0),
        ])
    }

    /// Sets or clears the clip outline on a box or holder (never the window or a leaf).
    pub fn set_outline(&mut self, id: Id, outline: Option<Outline>) -> Result<(), Refused> {
        let n = self.known(id)?;
        if id == WINDOW || matches!(self.nodes[n].kind, None | Some(Kind::Scroll { .. })) {
            return Err(Refused::OtherPart);
        }
        let clean_step = |step: Step| -> Option<Step> {
            let finite = |value: f32| {
                value
                    .is_finite()
                    .then(|| value.clamp(-100_000.0, 100_000.0))
            };
            match step {
                Step::Move([x, y]) => Some(Step::Move([finite(x)?, finite(y)?])),
                Step::Line([x, y]) => Some(Step::Line([finite(x)?, finite(y)?])),
                Step::Curve([x1, y1, x2, y2, x3, y3]) => Some(Step::Curve([
                    finite(x1)?,
                    finite(y1)?,
                    finite(x2)?,
                    finite(y2)?,
                    finite(x3)?,
                    finite(y3)?,
                ])),
                Step::Close => Some(Step::Close),
            }
        };
        let cleaned = outline.and_then(|mut outline| {
            outline.at = if outline.at.is_finite() {
                outline.at.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let moving = !outline.second.is_empty();
            let first_limit = if moving {
                MOST_MOVING_OUTLINE_STEPS
            } else {
                MOST_OUTLINE_STEPS
            };
            let first: Vec<Step> = outline
                .first
                .into_iter()
                .take(first_limit)
                .filter_map(clean_step)
                .collect();
            if first.is_empty() {
                return None;
            }
            let second_limit = MOST_MOVING_OUTLINE_STEPS.saturating_sub(first.len());
            let second: Vec<Step> = outline
                .second
                .into_iter()
                .take(second_limit)
                .filter_map(clean_step)
                .collect();
            Some(Box::new(Outline {
                at: outline.at,
                first,
                second,
            }))
        });
        if self.paint[n].outline.set(cleaned) {
            self.shown_or_not(id);
            self.mark_stale(id);
        }
        Ok(())
    }

    /// Width and height inside the node's own padding, in pixels, after `layout`.
    pub fn inner_size(&self, id: Id) -> Option<[i32; 2]> {
        let n = self.known(id).ok()?;
        let size = self.nodes[n].size;
        let [start, end] = self.pads(n, X).map(|side| side as i32);
        let [top, bottom] = self.pads(n, Y).map(|side| side as i32);
        Some([
            (size[X] - start - end).max(0),
            (size[Y] - top - bottom).max(0),
        ])
    }

    /// x and y in pixels from the left and the top of the window, after `layout`. A scroll around it is where the renderer last said that it is.
    pub fn in_window(&self, id: Id) -> Option<[i32; 2]> {
        let mut place = self.at(id)?;
        let mut up = self.parent(id)?;
        while up != WINDOW {
            let n = self.known(up).ok()?;
            let at = self.nodes[n].at;
            let mut moved = [0; 2];
            if matches!(self.nodes[n].kind, Some(Kind::Scroll { .. })) {
                // From right to left it begins at the right.
                let begins = if self.right_to_left {
                    self.paint[n].furthest
                } else {
                    0
                };
                moved = self.paint[n].scrolled.unwrap_or([begins, 0]);
            }
            for axis in [X, Y] {
                place[axis] = place[axis]
                    .saturating_add(at[axis])
                    .saturating_sub(moved[axis]);
            }
            up = self.parent(up)?;
        }
        Some(place)
    }

    /// x and y in pixels from the left and the top of the parent, after `layout`.
    pub fn at(&self, id: Id) -> Option<[i32; 2]> {
        self.known(id).ok().map(|n| self.nodes[n].at)
    }

    /// How much of the window a bar at the bottom of this page takes, in pixels and with what the phone covers there. A bar is what comes after the
    /// part of a column that takes all the room that is left, after `layout`. More than half of the window is no bar.
    pub fn bar(&self, page: Id) -> i32 {
        let (mut at, mut top) = (page, 0);
        while let Ok(n) = self.known(at) {
            let node = &self.nodes[n];
            top += node.at[Y];
            let grows = |&kid: &Id| {
                let kid = &self.nodes[slot(kid)];
                let scrolls = matches!(kid.kind, Some(Kind::Scroll { across: false }));
                scrolls
                    || matches!(kid.values.size[Y], Size::Fill(_))
                    || kid.kind == Some(Kind::Space)
            };
            let found = match node.kind {
                Some(Kind::Scroll { .. } | Kind::Row) | None => return 0,
                Some(Kind::Column | Kind::Box) => node.kids.iter().rposition(grows),
                Some(_) => None,
            };
            let last = node.kids.len().wrapping_sub(1);
            at = match (found, &node.kids[..]) {
                (Some(found), kids) if found < last => {
                    top += self.nodes[slot(kids[found + 1])].at[Y];
                    let bar = self.window[Y] - top;
                    return if bar * 2 < self.window[Y] {
                        bar.max(0)
                    } else {
                        0
                    };
                }
                (Some(found), kids) => kids[found],
                (None, &[only]) => only,
                (None, _) => return 0,
            };
        }
        0
    }

    /// How many nodes were worked out, over the whole life of the tree. One counts again for each pass that has to work
    /// on it, but not when a pass only reads what is known about it.
    pub fn visited(&self) -> usize {
        self.visited
    }

    /// Works out where everything is. `measure` is called at most twice: for how wide texts want to be, and then for how
    /// tall they are at the width they got. `present` does this by itself.
    pub fn layout(&mut self, measure: &mut dyn Measure) -> Result<(), Mistake> {
        if !self.nodes[0].dirty {
            return Ok(());
        }
        let result = self.solve(measure);
        if result.is_err() {
            // Half of it is done. The next try starts again.
            self.asks.clear();
            self.shrink_asks.clear();
            self.failed.clear();
            self.forget();
        }
        result
    }

    fn solve(&mut self, measure: &mut dyn Measure) -> Result<(), Mistake> {
        loop {
            self.collect(0, false);
            self.ask(measure)?;
            self.arrange(0, X, self.window[X].max(0), measure);
            self.ask(measure)?;
            self.resolve_shrinks(measure)?;
            self.arrange(0, Y, self.window[Y].max(0), measure);
            if self.failed.is_empty() {
                return Ok(());
            }
            // They are columns now, and each has only a few bugs before it stays one. So this ends.
            let failed = std::mem::take(&mut self.failed);
            for &id in &failed {
                self.mark_dirty(id);
            }
            self.break_own(&failed);
        }
    }

    fn forget(&mut self) {
        for node in &mut self.nodes {
            node.dirty = true;
            node.stale = true;
            node.span = [None; 2];
            node.least_span = [None; 2];
            node.size = [-1; 2];
        }
    }

    /// Finds the texts whose own size (or widest word under `Kind::Own` or `Size::Least`) isn't known.
    fn collect(&mut self, n: usize, under_word: bool) {
        self.visited += 1;
        let asks_word = under_word || self.nodes[n].values.size[X] == Size::Least;
        if self.nodes[n].kind.is_none() {
            if self.is_text(n) {
                if self.nodes[n].own.is_none() {
                    self.asks.push((self.nodes[n].id, -1));
                }
                if asks_word
                    && self.nodes[n].word.is_none()
                    && !matches!(self.nodes[n].values.size[X], Size::Fixed(_))
                {
                    self.asks.push((self.nodes[n].id, -2));
                }
            }
            return;
        }
        let kind = self.kind_now(n);
        let under = (asks_word || kind == Some(Kind::Own))
            && !matches!(self.nodes[n].values.size[X], Size::Fixed(_))
            && !matches!(kind, Some(Kind::Scroll { across: true } | Kind::Space));
        let kids = std::mem::take(&mut self.nodes[n].kids);
        for &kid in &kids {
            let k = slot(kid);
            if self.nodes[k].dirty {
                self.collect(k, under);
            } else if under {
                self.collect_words(k);
            }
        }
        self.nodes[n].kids = kids;
    }

    fn collect_words(&mut self, n: usize) {
        if matches!(self.nodes[n].values.size[X], Size::Fixed(_)) {
            return;
        }
        match self.kind_now(n) {
            None => {
                if self.is_text(n) && self.nodes[n].word.is_none() {
                    self.asks.push((self.nodes[n].id, -2));
                }
            }
            Some(Kind::Scroll { across: true } | Kind::Space) => {}
            Some(_) => {
                let kids = std::mem::take(&mut self.nodes[n].kids);
                for &kid in &kids {
                    self.collect_words(slot(kid));
                }
                self.nodes[n].kids = kids;
            }
        }
    }

    fn is_text(&self, n: usize) -> bool {
        matches!(
            self.paint[n].content.now,
            Some(Content::Text(_) | Content::Input(_) | Content::Counting { .. })
        )
    }

    /// Answers `asks`, all of them with at most one call. The same text at the same width is only asked once.
    fn ask(&mut self, measure: &mut dyn Measure) -> Result<(), Mistake> {
        if self.asks.is_empty() {
            return Ok(());
        }
        let mut asks = std::mem::take(&mut self.asks);
        let mut block = Vec::new();
        let mut new: HashMap<Vec<u8>, usize> = HashMap::new();
        let mut waiting = Vec::new();
        let mut question = std::mem::take(&mut self.room.question);
        for (id, width) in asks.drain(..) {
            question.clear();
            width.min(FAR).put(&mut question);
            match &self.paint[slot(id)].content.now {
                Some(Content::Text(paragraph)) => paragraph.put(&mut question),
                other => other
                    .as_ref()
                    .and_then(Content::measured)
                    .unwrap_or_default()
                    .put(&mut question),
            }
            if let Some(size) = self.remembered(&question) {
                self.answer(id, width, size);
            } else if let Some(&number) = new.get(&question) {
                waiting.push((id, width, number));
            } else {
                if block.is_empty() {
                    // The count, which is known at the end.
                    block.extend([0; 4]);
                }
                block.extend(&question);
                waiting.push((id, width, new.len()));
                new.insert(question.clone(), new.len());
            }
        }
        (self.asks, self.room.question) = (asks, question);
        if new.is_empty() {
            return Ok(());
        }
        block[..4].copy_from_slice(&(new.len() as u32).to_le_bytes());
        let bytes = measure.measure(&block);
        let r = &mut Reader::new(&bytes);
        let mut sizes = Vec::with_capacity(new.len());
        for _ in 0..new.len() {
            let at = r.at;
            let [width, height, base, lines] = <[i32; 4]>::get(r)?;
            if width < 0 || height < 0 || lines < 0 {
                return r.wrong(at, "a text without a size");
            }
            sizes.push([width, height, base]);
        }
        r.done()?;
        for (id, width, number) in waiting {
            self.answer(id, width, sizes[number]);
        }
        for (question, number) in new {
            self.remember(question, sizes[number]);
        }
        Ok(())
    }

    fn answer(&mut self, id: Id, width: i32, size: [i32; 3]) {
        let node = &mut self.nodes[slot(id)];
        if width == -2 {
            node.word = Some(size[X]);
            return;
        }
        if width < 0 {
            node.own = Some([size[X], size[Y]]);
        } else {
            node.tall = size[Y];
        }
        node.base = size[2];
    }

    fn remembered(&mut self, question: &[u8]) -> Option<[i32; 3]> {
        if let Some(&size) = self.answers.get(question) {
            return Some(size);
        }
        let (question, size) = self.older_answers.remove_entry(question)?;
        self.remember(question, size);
        Some(size)
    }

    fn remember(&mut self, question: Vec<u8>, size: [i32; 3]) {
        if self.answers.len() >= REMEMBERED {
            self.older_answers = std::mem::take(&mut self.answers);
        }
        self.answers.insert(question, size);
    }

    /// Room in a scroll before and after its children.
    fn set_rest(&mut self, scroll: Id, rest: [i64; 2]) {
        if self.nodes[slot(scroll)].rest != rest {
            self.nodes[slot(scroll)].rest = rest;
            self.mark_dirty(scroll);
        }
    }

    /// Moves what is inside a scroll without the user seeing it, because its place there has changed.
    fn shift(&mut self, scroll: Id, axis: usize, by: i32) {
        let shift = &mut self.paint[slot(scroll)].shift[axis];
        *shift += if axis == X && self.right_to_left {
            -by
        } else {
            by
        };
        self.mark_stale(scroll);
    }
}
