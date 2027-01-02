//! Screens: which views there are, what each one told and read, and what to draw again. `docs/views.md` says how it works.

mod backs;
mod capture;
mod clipped;
mod draw;
mod kept;
mod list;
mod measure;
mod ons;
mod reads;
mod sized;
mod still;
mod tree;

use super::looks::{Kind as LookKind, Looks, Trail};
use super::sources::Seen;
use super::told::Tale;
use super::way::{Step, Way};
use crate::layout::{self, Content, Follow, Id, Places, Rest, Tree, WINDOW};
use clipped::Clipped;
use drip_code::border::{Cell, Interpreter, Value};
use drip_code::told::{self, above, action, button, hold, input, link, pages, swipe, tap, tap_at};
use drip_code::views::Held;
use kept::{Kept, Works};
use list::Rows;
use ons::{On, When};
use reads::Reads;
use sized::SizedBox;
use std::rc::Rc;
pub use still::{Paper, Scale};

/// The start that calls a function which takes nothing, as buttons and screens have.
const CALL: &str = "call () -> nil";
/// The one for the block of a field.
const TYPED: &str = "call (text) -> nil";
/// The one for a function that takes the number of a page.
const PAGED: &str = "call (int) -> nil";
/// The one for the function that hears the scale of a zoom.
const SCALED: &str = "call (num) -> nil";

/// What the native view of a plugin may call.
struct Native {
    node: Id,
    view: u32,
    functions: Vec<Function>,
}

struct Function {
    /// What the native view calls it. No other function ever has it, so one from before does nothing.
    number: i64,
    held: Held,
    /// The start that calls it.
    start: u32,
    /// What is private in what it gets, as [`marks`](drip_code::needs::marks), or nothing.
    private: String,
    /// The last one that it began.
    task: u64,
}

/// The functions of an `arranged`, which say where its parts go.
struct Arranged {
    node: Id,
    view: u32,
    /// Across, then down.
    functions: [Held; 2],
    /// The start that calls them.
    start: u32,
    version: u64,
    /// What they read, besides what they got.
    reads: Vec<Cell>,
}

/// The function of a `labels` container, which places its children once `(width, height)` is known.
struct Labels {
    node: Id,
    view: u32,
    function: Held,
    /// The start that calls it.
    start: u32,
    version: u64,
    /// What it read, besides what it got.
    reads: Vec<Cell>,
}

/// The function of a `canvas`, which gives the figures to draw once its size is known.
struct Canvas {
    node: Id,
    view: u32,
    function: Held,
    /// The start that calls it.
    start: u32,
    version: u64,
    /// The theme of its view, to resolve named colours.
    theme: i64,
    /// Inner size in pixels, pixels per unit, and direction for which it was drawn last.
    size: [i32; 2],
    unit: f32,
    right_to_left: bool,
    stale: bool,
    /// Whether this canvas already logged a warning about skipped figures.
    warned_bad: bool,
    /// What it read, besides what it got.
    reads: Vec<Cell>,
}

/// What follows a track in one box. What it runs along is looked up when everything is there.
struct Trails {
    node: Id,
    view: u32,
    follows: Vec<(Trail, Follow)>,
}

/// One live shader paint slot in `Tree::paints`, owned by a box or canvas node.
struct LivePaint {
    node: Id,
    view: u32,
    theme: i64,
    spec: super::looks::ShaderSpec,
}

/// A sheet is where it belongs, and a finger can pull it to where nobody sees it.
const AWAY: Rest = Rest {
    places: Places::Away,
    tick: false,
    settle: 0,
    at: 0,
};

/// No node, no view.
const NONE: u32 = u32::MAX;

/// For how many views that are gone the room is kept: more than a screen has rows.
const SPARE: usize = 64;

/// How many milliseconds a toast stays.
const TOAST: i64 = 4_000;

/// The most views at once, and the most inside each other. One that draws itself would never end.
const MOST_VIEWS: usize = 20_000;
const DEEPEST: u16 = 100;
/// The most lines that all of them can tell, so that a phone has room for the parts. What a view tells after that is left out.
const MOST_LINES: usize = 100_000;

/// A view keeps so many cells of one column before it keeps the column.
const MOST_CELLS: usize = 64;

/// What the effects of screens mean.
#[derive(Clone, Copy, PartialEq)]
enum Means {
    /// Holds what comes until the next `End` that is left over.
    Holder(layout::Kind),
    Card,
    /// The box around a view that has a look.
    Dressed,
    /// Another theme counts inside.
    Themed,
    /// Lies over the whole screen, wherever it was told.
    Above,
    End,
    Text,
    /// Measures a text with a look of `text` and gives its size and lines.
    TextMeasure,
    /// Holds texts and links, which are pieces of one text.
    Paragraph,
    /// A number that counts to its new value.
    Counting,
    /// A text that does something when it's tapped, alone or in a paragraph.
    Link,
    /// Something else that can be done with the part around it, by name.
    Action,
    /// What the phone shows about the part around it.
    Tip,
    Space,
    Button,
    Input,
    Icon,
    Image,
    /// A native view of a plugin.
    Phone,
    /// One that has other parts inside.
    PhoneHolder,
    /// Functions of the app say where its parts go.
    Arranged,
    /// What such a function said.
    Placed,
    /// A function of the app gives figures to draw.
    Canvas,
    /// What such a function gave.
    Shapes,
    /// A function of the app gives anchors for its children.
    Labels,
    /// What such a function gave.
    Anchors,
    Tap,
    /// The same, for a block that gets the place.
    TapAt,
    /// Finger down and up on the part around it.
    Touch,
    /// Two taps in a row on the part around it.
    TapTwice,
    /// A long press on the part around it.
    Hold,
    /// Text dragged out of the part around it by a long press.
    Carry,
    /// Plain text dropped onto the part around it.
    Takes,
    /// Finger points collected once a frame on the part around it.
    Strokes,
    /// What the part around it is.
    Says,
    /// A look for the part around it.
    Wears,
    On(When),
    /// A finger moves the part around it.
    Drag,
    /// The scrolls in the part around it take a bar along.
    Slip,
    /// A finger pulls the part around it away.
    Swipe,
    /// Rests at each of its children.
    Pages,
    /// Two fingers make what is in it larger.
    Zoom,
    List,
    /// A keyed `for` loop in a view, matched by site; holds `Item` parts with no layout node.
    Loop,
    /// One item of a keyed `for` loop, matched by its item key in `Part::site`; holds no layout node.
    Item,
    /// A view of the app, which has a start of the same name.
    View,
    Look(LookKind),
    Theme,
    Go,
    Open,
    Ask,
    Back,
    Toast,
    /// A picture of a view that is on no screen.
    Still,
    /// A picture of a marked part on screen.
    Capture,
    /// The next part or view shows something `private`.
    Private,
    /// Keeps the page below drawn when this screen opens.
    Over,
    /// The block of something open is over.
    Close,
    /// The block of an `exclusive` is over.
    Unlock,
    /// Scrolls a `scroll` or `list` to a marked part or row.
    ScrollShow,
    /// Brings back what went along with a scroll.
    SlipShow,
    /// Changes the display size preset while running.
    DisplaySize,
    /// Content inside goes behind the phone's bars and keyboard.
    BehindBars,
    /// Keeps the enclosing part above the keyboard while a field inside has the focus.
    InSight,
    /// Builds its body once its own inner width and height are known.
    Sized,
    /// Cuts the enclosing box by a path, optionally morphing to a second path along a track.
    Clipped,
    /// What a `clipped` path function gave.
    Outline,
    Nothing,
}

impl Means {
    /// The number of the function that a part calls when somebody taps it, holds it or pulls it away.
    fn function(self) -> u16 {
        const _: () = assert!(tap::RUN == tap_at::RUN && tap::RUN == hold::RUN);
        match self {
            Means::Link => link::RUN,
            Means::Action => action::RUN,
            Means::Button => button::RUN,
            Means::Above => above::CLOSE,
            Means::Swipe => swipe::CLOSE,
            Means::Input => input::SUBMIT,
            Means::Pages => pages::SET,
            _ => tap::RUN,
        }
    }

    fn holds(self) -> bool {
        use Means::*;
        matches!(
            self,
            Holder(_)
                | Card
                | Dressed
                | Themed
                | Above
                | BehindBars
                | Pages
                | Zoom
                | Paragraph
                | PhoneHolder
                | Arranged
                | Labels
                | Loop
                | Item
        )
    }
}

/// All that drawing understands. A view of the app is told as `view home.Row`, and isn't here.
const MEANS: [(&str, Means); 88] = {
    use layout::{Columns, Kind};
    [
        ("draw.end", Means::End),
        ("draw.box", Means::Holder(Kind::Box)),
        ("draw.column", Means::Holder(Kind::Column)),
        ("draw.row", Means::Holder(Kind::Row)),
        ("draw.stack", Means::Holder(Kind::Stack)),
        ("draw.scroll", Means::Holder(Kind::Scroll { across: false })),
        ("draw.grid", Means::Holder(Kind::Grid(Columns::Count(1)))),
        ("draw.card", Means::Card),
        ("draw.dressed", Means::Dressed),
        ("draw.above", Means::Above),
        ("draw.behind_bars", Means::BehindBars),
        ("draw.in_sight", Means::InSight),
        ("draw.sized", Means::Sized),
        ("draw.clipped", Means::Clipped),
        ("draw.outline", Means::Outline),
        ("draw.text", Means::Text),
        ("draw.paragraph", Means::Paragraph),
        ("draw.link", Means::Link),
        ("draw.action", Means::Action),
        ("draw.tip", Means::Tip),
        ("draw.space", Means::Space),
        ("draw.button", Means::Button),
        ("draw.input", Means::Input),
        ("draw.icon", Means::Icon),
        ("draw.image", Means::Image),
        ("draw.phone", Means::Phone),
        ("draw.holder", Means::PhoneHolder),
        ("draw.arranged", Means::Arranged),
        ("draw.placed", Means::Placed),
        ("draw.canvas", Means::Canvas),
        ("draw.shapes", Means::Shapes),
        ("draw.labels", Means::Labels),
        ("draw.anchors", Means::Anchors),
        ("draw.tap", Means::Tap),
        ("draw.tap_at", Means::TapAt),
        ("draw.touch", Means::Touch),
        ("draw.tap_twice", Means::TapTwice),
        ("draw.hold", Means::Hold),
        ("draw.carry", Means::Carry),
        ("draw.takes", Means::Takes),
        ("draw.strokes", Means::Strokes),
        ("draw.says", Means::Says),
        ("draw.wears", Means::Wears),
        ("draw.drag", Means::Drag),
        ("draw.slip", Means::Slip),
        ("draw.swipe", Means::Swipe),
        ("draw.pages", Means::Pages),
        ("draw.zooms", Means::Zoom),
        ("on.open", Means::On(When::Open)),
        ("on.every", Means::On(When::Every)),
        ("on.change", Means::On(When::Change)),
        ("on.sent", Means::On(When::Sent)),
        ("on.drag", Means::On(When::Drag)),
        ("on.past", Means::On(When::Past)),
        ("on.turned", Means::On(When::Turned)),
        ("on.first", Means::On(When::First)),
        ("on.back", Means::On(When::Back)),
        ("draw.list", Means::List),
        ("draw.loop", Means::Loop),
        ("draw.item", Means::Item),
        ("theme", Means::Look(LookKind::Theme)),
        ("theme.color", Means::Look(LookKind::Color)),
        ("theme.space", Means::Look(LookKind::Space)),
        ("theme.corner", Means::Look(LookKind::Corner)),
        ("theme.font", Means::Look(LookKind::Font)),
        ("theme.view", Means::Look(LookKind::View)),
        ("look", Means::Look(LookKind::Look)),
        ("look.set", Means::Look(LookKind::Set)),
        ("shader.def", Means::Look(LookKind::ShaderDef)),
        ("event.def", Means::Look(LookKind::EventDef)),
        ("theme.use", Means::Theme),
        ("draw.themed", Means::Themed),
        ("screen.go", Means::Go),
        ("screen.open", Means::Open),
        ("screen.ask", Means::Ask),
        ("screen.back", Means::Back),
        ("screen.toast", Means::Toast),
        ("screen.still", Means::Still),
        ("text.measure", Means::TextMeasure),
        ("screen.capture", Means::Capture),
        ("draw.private", Means::Private),
        ("screen.over", Means::Over),
        ("close", Means::Close),
        ("lock.give", Means::Unlock),
        ("scroll.show", Means::ScrollShow),
        ("slip.show", Means::SlipShow),
        ("display.size", Means::DisplaySize),
        ("draw.counting", Means::Counting),
    ]
};

fn means(name: &str) -> Means {
    if name.starts_with("view ") {
        return Means::View;
    }
    let known = MEANS.iter().find(|it| it.0 == name);
    known.map_or(Means::Nothing, |it| it.1)
}

/// What a module may ask for or tell without an effect in the source, because the engine itself does it.
pub fn own_effects() -> impl Iterator<Item = &'static str> {
    let asked = [
        "wait",
        "every",
        super::LOCK,
        super::always::UNTIL,
        "word.done",
        "word.failed",
        "worker",
        "screen.answer",
        "screen.captured",
        "screen.drawn_still",
        "text.measured",
    ];
    told::THINGS.iter().map(|it| it.name).chain(asked)
}

/// One line of what a view told, and what became of it. Those inside it come right after it.
#[derive(Clone, Copy)]
struct Part {
    /// Which call in the source it was.
    site: i64,
    line: u32,
    means: Means,
    /// Where those that aren't inside it go on.
    end: u32,
    /// In the tree, or `NONE` while it isn't there.
    node: Id,
    /// The view, the list, the `on`, the native view or the `arranged` that it stands for.
    /// While covered, a scroll offset or page index for a scroll or pager. For a `counting`, `COUNTS`, `RESTS` or `NONE`.
    of: u32,
}

/// What passes down to the parts inside.
#[derive(Clone, Copy, PartialEq)]
struct Worn {
    /// 0 is the theme of the app.
    theme: i64,
    ink: i64,
    font: Option<super::looks::Got>,
    slanted: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    even_digits: Option<bool>,
    /// Which of `WHENS` hold because of a part around it, such as `selected`.
    when: i64,
    /// It's inside a part too small for larger letters.
    symbol: bool,
    /// An enclosing view received something `private`.
    private: bool,
}

impl Worn {
    fn of(theme: i64) -> Worn {
        Worn {
            when: 0,
            theme,
            ink: drip_code::views::named("ink"),
            font: None,
            slanted: None,
            underline: None,
            strike: None,
            even_digits: None,
            symbol: false,
            private: false,
        }
    }
}

/// A finger currently down on a node with `touch`, with its saved `up` handlers so `up` always runs once.
struct TouchedDown {
    node: Id,
    spot: [f64; 4],
    /// `(screen, view, start, up_fn)` active when `down` ran.
    ups: Vec<(u64, u32, u32, Held)>,
}

/// A finger on a part that follows it.
#[derive(Clone, Copy)]
struct Slid {
    node: Id,
    /// How far it is, across and down.
    by: [f64; 2],
    /// Which way the drag goes. Not known before it moved, when the part hears both `.Across` and `.Down`.
    way: Option<ons::Axis>,
}

struct View {
    /// The name of its start, and what that gets. For a row, the function comes first and then the item.
    start: u32,
    inputs: Vec<Held>,
    /// Plain values passed after `inputs` (used by `sized` for `(width, height)` in units).
    values: Vec<Value>,
    /// The one that told it, or `NONE` for a screen.
    parent: u32,
    depth: u16,
    /// For a screen and a row: the node that its parts go into. For others it's somewhere in their parent.
    root: Id,
    /// With the state that it has.
    scope: Option<u64>,
    tale: Tale,
    parts: Vec<Part>,
    /// Sorted, each once. Row 0 stands for the whole column.
    reads: Vec<Cell>,
    /// The answers that it keeps.
    kept: Vec<Kept>,
    worn: Worn,
    /// The version that drew it last.
    version: u64,
    /// Has to be drawn again.
    stale: bool,
    /// Told `screen.over` the last time it drew.
    over: bool,
    /// The page of a pager, too far from the one that is seen to be in the tree.
    away: bool,
}

/// How many pages a jump glides past at most. A longer one begins that close to its goal, which the renderer does by the same number.
const MOST_PASSED: usize = 7;

/// Which pages of a pager can be seen until it stands still.
#[derive(Clone, Copy)]
struct Turn {
    node: Id,
    at: usize,
    from: usize,
    to: usize,
}

impl View {
    /// How many pages are in this pager.
    fn pages(&self, pager: usize) -> usize {
        let mut at = pager + 1;
        let mut count = 0;
        while at < self.parts[pager].end as usize {
            let part = self.parts[at];
            if matches!(part.means, Means::Loop | Means::Item) {
                at += 1;
            } else {
                count += 1;
                at = part.end as usize;
            }
        }
        count
    }
}

impl Turn {
    fn goes_to(&mut self, at: usize) {
        if self.at.abs_diff(at) > MOST_PASSED {
            (self.from, self.to) = (at, at);
            if self.at < at {
                self.from = at - MOST_PASSED;
            } else {
                self.to = at + MOST_PASSED;
            }
        } else if self.at != at {
            // A finger that turns page after page never lets it stand still.
            self.from = self.from.min(at).max(at.saturating_sub(MOST_PASSED));
            self.to = self.to.max(at).min(at + MOST_PASSED);
        }
        self.at = at;
    }

    fn stands(&mut self, at: usize) {
        // It can be on its way to another one again.
        if self.at == at {
            (self.from, self.to) = (at, at);
        }
    }
}

#[derive(Clone, Copy)]
struct Screen {
    /// No other one ever has it.
    number: u64,
    view: u32,
    is: Is,
    /// The call that waits for its answer.
    call: Option<u64>,
    /// Lies over the page below instead of hiding it.
    over: bool,
    /// Has parts in the tree right now.
    awake: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Is {
    /// Only the function that `go` got, which tells the view of the screen. It belongs to this version.
    Asked(u64),
    /// The view, with the types of what it takes as in `Start::inputs`.
    Found(u32),
}

/// Why a view was drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// It wasn't there before.
    New,
    /// It read this, and it changed.
    Read(Cell),
    /// What it gets from the view around it is another value.
    Inputs,
    /// Its screen can be seen again, or there is a new version.
    Again,
}

/// Why a source was fetched. All but the last two only happen while a screen shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WhyFetched {
    /// There was nothing yet, or `keep for` was over.
    Empty,
    /// The last time it failed.
    Failed,
    /// `fresh for` is over.
    Late,
    /// `expire()` said so.
    Expired,
    /// `refresh()`
    Refresh,
    /// `get()`
    Get,
    /// It stayed connected before, and that ended.
    Apart,
}

pub struct Fetched {
    /// The name of its start.
    pub fetch: u32,
    pub why: WhyFetched,
    /// The starts of the views that show it, from the screen to the one that reads it.
    pub shown: Vec<u32>,
}

/// The views that were drawn and what was fetched, for `drip profile`.
#[derive(Default)]
pub struct Watch {
    pub fetched: Vec<Fetched>,
    /// The name of the start of each, and why.
    pub drawn: Vec<(u32, Why)>,
    /// Those that wait for it.
    marked: Vec<(u32, Why)>,
    /// Time spent running canvas script functions and converting figures to shapes.
    pub canvas_script: std::time::Duration,
    pub canvas_shapes: std::time::Duration,
}

/// One pending `where.show(key, at:, inset:)` request from an event.
pub(super) struct ScrollShow {
    pub view: u32,
    pub screen: u64,
    pub scroll: u32,
    pub key: String,
    pub at: u8,
    pub inset: f64,
    pub is_private: bool,
}

/// All that the engine keeps for screens.
pub struct Views {
    /// Nothing on a phone.
    pub watch: Option<Watch>,
    /// Log once per canvas when a figure with undrawable numbers is skipped. Off on a phone.
    pub warn_canvas: bool,
    /// Log once per key when two parts on the same screen use the same `shared` key. Off in release on a phone.
    pub warn_shared: bool,
    /// Log once per missing key when `scroll.show` finds no matching part or scroll. Off in release on a phone.
    pub warn_scroll: bool,
    /// Log once per refused shader on the renderer. Off in release on a phone.
    pub warn_shaders: bool,
    /// Keys that already logged a duplicate-shared warning on their screen.
    warned_shared: std::collections::HashSet<(u64, String)>,
    /// Missing-key messages already logged by `scroll.show`.
    warned_scroll: std::collections::HashSet<String>,
    /// Pixel sizes `[width, height]` of pictures shipped over the air, so `image` reserves its box before they arrive.
    pub air_sizes: std::collections::BTreeMap<String, [i32; 2]>,
    /// Explicit `mark: key` attached to layout nodes.
    part_marks: std::collections::HashMap<Id, String>,
    /// Pending `scroll.show` requests from events, resolved on the next `draw`.
    scroll_shows: Vec<ScrollShow>,
    /// What tasks changed, for a recording of what a user did. Nothing when nobody writes that down.
    pub set: Option<Vec<Cell>>,
    /// Nobody calls `present`.
    pub(super) hidden: bool,
    all: Vec<Option<View>>,
    free: Vec<u32>,
    /// What views that are gone told, only for its room.
    spare: Vec<Tale>,
    /// How many lines all views told together, and how many the one that is drawn may tell.
    lines: usize,
    pub(super) room: usize,
    /// One in the row of another list comes after that, also when many are gone.
    lists: Vec<Option<Rows>>,
    ons: Vec<Option<On>>,
    free_ons: Vec<u32>,
    /// How many mounted views listen to each effect event (`When::Sent`).
    sent_counts: std::collections::BTreeMap<String, usize>,
    natives: Vec<Option<Native>>,
    free_natives: Vec<u32>,
    arranged: Vec<Option<Arranged>>,
    free_arranged: Vec<u32>,
    canvases: Vec<Option<Canvas>>,
    free_canvases: Vec<u32>,
    labels: Vec<Option<Labels>>,
    free_labels: Vec<u32>,
    sized: Vec<Option<SizedBox>>,
    free_sized: Vec<u32>,
    clips: Vec<Option<Clipped>>,
    free_clips: Vec<u32>,
    /// Nodes that currently have a clip outline set in `Tree`, so removed clips clear cleanly.
    clipped_nodes: Vec<Id>,
    /// The number of the last function that a native view got.
    functions: i64,
    /// How many lines of `look { }` in behaviours there are.
    wearing: usize,
    /// The views that get their looks again, because a behaviour in them says something else now.
    dress_again: Vec<u32>,
    /// The open screens. Only the last one is drawn.
    screens: Vec<Screen>,
    /// The number of the last screen.
    last: u64,
    /// The screen that a task just asked, which waits for its answer next. 0 when none could open.
    pub(super) asked: Option<u64>,
    /// What lies over the screen for a moment, and when it goes.
    toast: Option<(Screen, i64)>,
    /// The pictures that tasks asked for, and what only the views of one have.
    stills: Vec<still::Asked>,
    still: Option<still::Still>,
    /// Measurements of texts that tasks asked for.
    measures: Vec<measure::Asked>,
    /// Marked screen captures queued for the next `present`, in flight on the renderer, or dropped on reset.
    captures_pending: Vec<capture::PendingCapture>,
    captures_active: Vec<capture::ActiveCapture>,
    captures_abandoned: Vec<u64>,
    next_capture: u32,
    /// Nodes marked `private` directly by `draw.private`, or inherited through a private enclosing view.
    private_direct: std::collections::HashSet<Id>,
    private_inherited: std::collections::HashSet<Id>,
    private_views: std::collections::HashSet<u32>,
    /// Without one, everything has to be drawn for the first time.
    tree: Option<Tree>,
    /// What the run told so far.
    pub(super) told: Tale,
    /// The same for the plugins: an effect, the scope that told it, and what it gets.
    pub(super) to_plugins: Vec<(u32, u64, Vec<Value>)>,
    /// The blocks of each `always` that has to run.
    pub(super) always: super::always::Blocks,
    /// How often anything changed. Whoever waits for a change compares two of these.
    pub(super) changes: u64,
    /// What it read, while it draws.
    pub(super) reads: Reads,
    /// The answers that the view works out now.
    works: Works,
    /// What changed since the last drawing, and which view did it.
    changed: Vec<(Cell, u32)>,
    /// The view that draws now.
    drawing: u32,
    looks: Looks,
    /// The version that `looks` come from.
    dressed: Option<u64>,
    /// Shaders changed since the last frame and must be pushed to `Tree`.
    shaders_dirty: bool,
    /// Active shader fills indexed by their wire paint slot.
    live_paints: Vec<Option<LivePaint>>,
    free_paints: Vec<u32>,
    /// Everything gets its look again before the next frame.
    dress: bool,
    /// Some theme builds a view in its own way, or did in an older version
    built: bool,
    font_scale: f32,
    /// Last window width and height seen in `Event::Window`, to end list seeks on resize.
    last_window: [i32; 2],
    /// Last raw `Event::Window` from the renderer, before display-size scaling.
    raw_window: Option<layout::Window>,
    /// Current `[top, bottom, start, end, keyboard]` insets in effective units.
    pub(super) edges_units: [f64; 5],
    /// Runtime target phone width from `Display.use(...)`, or `None` to use `app.drip`.
    display_override: Option<u32>,
    /// By the number of an effect, once it was asked for.
    meanings: Vec<Option<Means>>,
    /// Which nodes hear something: the view and its line.
    hears: Vec<(Id, u32, u32)>,
    /// Nodes that a view said something about.
    says: Vec<(Id, u32)>,
    /// The parts that a `tooltip` is about, each with the view that says so and its line
    tips: Vec<(Id, u32, u32)>,
    /// The parts marked with `in_sight()`, each with the view that told it.
    in_sights: Vec<(Id, u32)>,
    /// Last focus and part bounds already scrolled into sight, so manual scrolling isn't undone.
    in_sight_seen: Option<(Id, Id, [i32; 6])>,
    /// The nodes that have one, which can be a button inside of such a part
    tipped: Vec<Id>,
    /// The parts that `carry` text out on a long press, each with the view that says so and its line.
    carries: Vec<(Id, u32, u32)>,
    /// The nodes that currently carry text.
    carried: Vec<Id>,
    /// The parts whose scrolls take a bar along, each with the view that says so and its line, and those that the tree knows
    slips: Vec<(Id, u32, u32)>,
    slipping: Vec<Id>,
    /// The view and the number of each `show` of a slip, for the next drawing
    slip_shows: Vec<(u32, i64)>,
    /// What a finger moves now.
    /// Active `touch` presses waiting for their `up`.
    touched_down: Vec<TouchedDown>,
    slid: Option<Slid>,
    /// Where the finger went down and its release speed for the last ended drag, in units, for `on drag.end` / `on drag.rested`.
    drag_end: Option<(Id, [f64; 2], [f64; 2])>,
    trails: Vec<Trails>,
    /// The events of plugins that something has followed. Their places are the numbers that the renderer knows.
    events: Vec<Rc<str>>,
    /// Active `on scroll.past(..)` handlers per scroll node, in the order sent in `marks`.
    scroll_marks: Vec<(Id, Vec<u32>)>,
    /// The page that each pager was told last, and the place of a drag. A finger can have gone on to another one since then.
    paged: Vec<(Id, i64)>,
    /// The scale that each zoom was told last.
    zoomed: Vec<(Id, f32)>,
    turns: Vec<Turn>,
    press: backs::Press,
    /// The back gesture that goes on, and whether it came from the right. The screen below can be seen then.
    peeks: Option<bool>,
    /// True when the top screen was closed while a back gesture was active.
    peeking_back: bool,
    /// True when `open` replaced existing screens since the last presented frame.
    replaced: bool,
    /// The top non-`over` page shown in the last presented frame: `(screen_number, page_root_node, look_number)`.
    shown_page: Option<(u64, Id, i64)>,
    /// Where the last tap was, and how large its part is.
    spot: [f64; 4],
    /// Parts that a finger has let go of, until every block that hears of it is over.
    let_go: Vec<Id>,
    /// Fields that someone typed into, and the task that hears of it.
    typing: Vec<(Id, u64)>,
    /// The field with the keyboard.
    focused: Id,
    /// The nodes that `focused` in a look counts for now
    lit: Vec<Id>,
    /// A button and the task that it began.
    busy: Vec<(Id, u64)>,
    /// Views that are gone have left their scopes.
    left: bool,
    /// The screen can be seen already, so a new part in it comes in the way that its look says.
    coming: bool,
    /// This row of a list was there before and only comes into sight, so its numbers don't count.
    in_old_row: bool,
    /// How often a layout of the app was asked where its parts go.
    pub arranges: usize,
    /// How often a `canvas` of the app was asked for its figures.
    pub painted: usize,
    /// How often a view was drawn.
    pub drawn: usize,
    /// The nodes of views that are gone.
    dead: Vec<Id>,
    // These only keep their room.
    fresh: Vec<Part>,
    kids: Vec<Id>,
    passed: Vec<Held>,
    was: Vec<Id>,
    said: Vec<Id>,
    shown: Vec<(u64, u32, Seen)>,
    /// The new holders that are open, and which of the old parts are still to come in each.
    open: Vec<Open>,
    gone: Vec<(u32, u32)>,
}

/// One open holder while comparing new parts with old ones.
pub(super) struct Open {
    pub holder: u32,
    pub from: u32,
    pub to: u32,
    /// Built lazily on the first mismatch inside a `Means::Loop`: item key -> old item indices (last first, so pop() keeps order).
    pub by_key: Option<std::collections::HashMap<i64, Vec<u32>>>,
}

impl Views {
    pub(super) fn new(vm: &mut impl Interpreter) -> Self {
        Views {
            watch: None,
            warn_canvas: false,
            warn_shared: false,
            warn_scroll: false,
            warn_shaders: false,
            warned_shared: std::collections::HashSet::new(),
            warned_scroll: std::collections::HashSet::new(),
            air_sizes: std::collections::BTreeMap::new(),
            part_marks: std::collections::HashMap::new(),
            scroll_shows: Vec::new(),
            set: None,
            all: Vec::new(),
            free: Vec::new(),
            spare: Vec::new(),
            lines: 0,
            room: MOST_LINES,
            lists: Vec::new(),
            ons: Vec::new(),
            free_ons: Vec::new(),
            sent_counts: std::collections::BTreeMap::new(),
            natives: Vec::new(),
            free_natives: Vec::new(),
            arranged: Vec::new(),
            free_arranged: Vec::new(),
            canvases: Vec::new(),
            free_canvases: Vec::new(),
            labels: Vec::new(),
            free_labels: Vec::new(),
            sized: Vec::new(),
            free_sized: Vec::new(),
            clips: Vec::new(),
            free_clips: Vec::new(),
            clipped_nodes: Vec::new(),
            functions: 0,
            wearing: 0,
            dress_again: Vec::new(),
            screens: Vec::new(),
            last: 0,
            asked: None,
            toast: None,
            stills: Vec::new(),
            still: None,
            measures: Vec::new(),
            captures_pending: Vec::new(),
            captures_active: Vec::new(),
            captures_abandoned: Vec::new(),
            next_capture: 0,
            private_direct: std::collections::HashSet::new(),
            private_inherited: std::collections::HashSet::new(),
            private_views: std::collections::HashSet::new(),
            tree: Some(Tree::new()),
            told: Tale::default(),
            to_plugins: Vec::new(),
            always: Default::default(),
            changes: 0,
            reads: Reads::default(),
            works: Works::new(vm),
            changed: Vec::new(),
            drawing: NONE,
            looks: Looks::default(),
            dressed: None,
            shaders_dirty: false,
            live_paints: Vec::new(),
            free_paints: Vec::new(),
            dress: false,
            built: false,
            font_scale: 1.0,
            last_window: [0, 0],
            raw_window: None,
            edges_units: [0.0; 5],
            display_override: None,
            meanings: Vec::new(),
            hears: Vec::new(),
            says: Vec::new(),
            tips: Vec::new(),
            tipped: Vec::new(),
            carries: Vec::new(),
            carried: Vec::new(),
            in_sights: Vec::new(),
            in_sight_seen: None,
            slips: Vec::new(),
            slipping: Vec::new(),
            slip_shows: Vec::new(),
            touched_down: Vec::new(),
            slid: None,
            drag_end: None,
            trails: Vec::new(),
            events: Vec::new(),
            scroll_marks: Vec::new(),
            paged: Vec::new(),
            zoomed: Vec::new(),
            turns: Vec::new(),
            peeks: None,
            peeking_back: false,
            press: backs::Press::default(),
            replaced: false,
            shown_page: None,
            spot: [0.0; 4],
            let_go: Vec::new(),
            typing: Vec::new(),
            focused: NONE,
            lit: Vec::new(),
            busy: Vec::new(),
            left: false,
            coming: false,
            in_old_row: false,
            arranges: 0,
            painted: 0,
            drawn: 0,
            hidden: false,
            dead: Vec::new(),
            fresh: Vec::new(),
            kids: Vec::new(),
            passed: Vec::new(),
            was: Vec::new(),
            said: Vec::new(),
            shown: Vec::new(),
            open: Vec::new(),
            gone: Vec::new(),
        }
    }

    /// How many places there are for lists, for a test: those that are gone don't stay.
    pub fn lists(&self) -> usize {
        self.lists.len()
    }

    /// How many mounted views listen to each effect event.
    pub fn sent_events(&self) -> &std::collections::BTreeMap<String, usize> {
        &self.sent_counts
    }

    /// Whether something that the renderer has now moves with this event of a plugin.
    pub fn is_followed(&self, event: &str) -> bool {
        self.followed().any(|it| it == event)
    }

    /// The events of plugins that move something now. None when nothing is to move.
    pub fn followed(&self) -> impl Iterator<Item = &str> {
        let still = self.events.is_empty() || self.is_less_motion();
        let tree = self.tree.as_ref().filter(|_| !still);
        let numbers = tree.map(Tree::events).unwrap_or_default();
        (numbers.into_iter()).filter_map(|it| self.events.get(it as usize).map(|it| &**it))
    }

    /// The node around this one.
    pub fn parent(&self, node: Id) -> Option<Id> {
        self.tree.as_ref()?.parent(node)
    }

    /// The sites of the calls that drew a node: of its part, and of each view around that. For messages about a screen.
    pub fn sites(&self, node: Id) -> Vec<i64> {
        self.way_of(node)
            .steps
            .iter()
            .rev()
            .map(|it| it.site)
            .collect()
    }

    /// The way to a node from the outside in. Empty for one that belongs to no part.
    pub fn way_of(&self, mut node: Id) -> Way {
        let mut way = Way::default();
        let step = |view: &View, at: usize, row| {
            let site = view.parts[at].site;
            let same = view.parts[..at]
                .iter()
                .filter(|it| it.means != Means::Item && it.site == site);
            Step {
                site,
                nth: same.count(),
                row,
            }
        };
        let views = || {
            (0..)
                .zip(&self.all)
                .filter_map(|(v, it)| Some((v, it.as_ref()?)))
        };
        let mut at = loop {
            let part = views().find_map(|(v, view)| {
                let part = view.parts.iter().position(|it| it.node == node)?;
                Some((v, step(view, part, None)))
            });
            match (part, self.parent(node)) {
                (Some((v, step)), _) => {
                    way.steps.push(step);
                    break v;
                }
                (None, Some(parent)) => {
                    let tree = self.tree.as_ref().expect("it has the parent");
                    let kids = tree.kids(parent);
                    let child = kids.iter().position(|&it| it == node);
                    way.inside.push(child.unwrap_or(0));
                    node = parent;
                }
                (None, None) => return Way::default(),
            }
        };
        while self.view(at).parent != NONE {
            let parent = self.view(at).parent;
            let view = self.view(parent);
            let told = (0..).zip(&view.parts).find_map(|(i, it)| match it.means {
                Means::View if it.of == at => Some(step(view, i, None)),
                Means::List if it.of != NONE => {
                    let rows = self.rows(it.of);
                    let row = (0..rows.len()).find(|&row| rows.view(row) == at)?;
                    Some(step(view, i, Some(row)))
                }
                Means::Sized if it.of != NONE => {
                    let one = self.sized[it.of as usize].as_ref()?;
                    (one.view == at).then(|| step(view, i, None))
                }
                _ => None,
            });
            way.steps.extend(told);
            at = parent;
        }
        way.steps.reverse();
        way.inside.reverse();
        way
    }

    /// The first row of a list that can be seen, and how much of it is scrolled away, in thousandths. Nothing when the node is no list.
    pub fn list_top(&self, node: Id) -> Option<(usize, u16)> {
        let mut lists = self.lists.iter().flatten();
        let list = lists.find(|it| it.node == node)?.list.as_ref()?;
        list.top(self.tree.as_ref()?)
    }

    /// Where a list has to be scrolled to for that, as the renderer says it.
    pub fn list_place(&self, node: Id, top: (usize, u16)) -> Option<[i32; 2]> {
        let mut lists = self.lists.iter().flatten();
        let list = lists.find(|it| it.node == node)?.list.as_ref()?;
        Some(list.scroll_for(self.tree.as_ref()?, top))
    }

    /// The functions that a native view can call: what it calls each, and the name of its start, and its [`marks`](drip_code::needs::marks).
    pub fn functions(&self, node: Id) -> Vec<(i64, u32, String)> {
        let mut natives = self.natives.iter().flatten();
        let native = natives.find(|it| it.node == node);
        let functions = native.map_or(&[][..], |it| &it.functions);
        let function = |it: &Function| (it.number, it.start, it.private.clone());
        functions.iter().map(function).collect()
    }

    /// The size of a node, and what it shows.
    pub fn size_and_content(&self, node: Id) -> Option<([i32; 2], Option<&Content>)> {
        let tree = self.tree.as_ref()?;
        Some((tree.size(node)?, tree.content_of(node)))
    }

    /// Something is about to change, or a scope opens or closes.
    pub(super) fn change(&mut self, cell: Cell) {
        self.changes += 1;
        if !self.screens.is_empty() {
            self.changed.push((cell, self.drawing));
        }
        if let Some(behind) = self.behind_mut() {
            behind.change(cell);
        }
    }

    /// Takes the nodes of views that are gone out of the tree. Between frames.
    fn bury(&mut self) {
        let mut tree = self.tree.take().expect("it's there between frames");
        self.bury_in(&mut tree);
        self.tree = Some(tree);
    }

    fn bury_in(&mut self, tree: &mut Tree) {
        for node in self.dead.drain(..) {
            // One that was inside another one went with it.
            let _ = tree.goes(node);
            let _ = tree.remove(node);
        }
    }

    /// What this view and those inside it read. A row that is far from what can be seen isn't there.
    fn each_read(&self, v: u32, each: &mut dyn FnMut(Cell)) {
        let view = self.view(v);
        view.reads.iter().copied().for_each(&mut *each);
        for part in view.parts.iter().filter(|it| it.of != NONE) {
            if part.means == Means::View {
                if !self.view(part.of).away {
                    self.each_read(part.of, each);
                }
            } else if part.means == Means::List {
                let rows = self.rows(part.of);
                for row in (0..rows.len()).filter(|&row| rows.is_near(row)) {
                    self.each_read(rows.view(row), each);
                }
            } else if part.means == Means::Sized {
                if let Some(one) = self.sized[part.of as usize].as_ref()
                    && one.view != NONE
                {
                    self.each_read(one.view, each);
                }
            } else if part.means == Means::Arranged {
                let arranged = self.arranged[part.of as usize].as_ref();
                let reads = arranged.map_or(&[][..], |it| &it.reads);
                reads.iter().copied().for_each(&mut *each);
            } else if part.means == Means::Canvas {
                let canvas = self.canvases[part.of as usize].as_ref();
                let reads = canvas.map_or(&[][..], |it| &it.reads);
                reads.iter().copied().for_each(&mut *each);
            } else if part.means == Means::Labels {
                let labels = self.labels[part.of as usize].as_ref();
                let reads = labels.map_or(&[][..], |it| &it.reads);
                reads.iter().copied().for_each(&mut *each);
            } else if part.means == Means::Clipped {
                let clipped = self.clips[part.of as usize].as_ref();
                let reads = clipped.map_or(&[][..], |it| &it.reads);
                reads.iter().copied().for_each(&mut *each);
            }
        }
    }

    /// The starts of the views from the last screen to the first one that reads something like this.
    pub(super) fn way_to(&self, is: &dyn Fn(Cell) -> bool) -> Vec<u32> {
        let mut way = vec![];
        if let Some(screen) = self.screens.last() {
            self.way_from(screen.view, is, &mut way);
        }
        way
    }

    fn way_from(&self, v: u32, is: &dyn Fn(Cell) -> bool, way: &mut Vec<u32>) -> bool {
        let view = self.view(v);
        way.push(view.start);
        if view.reads.iter().any(|&cell| is(cell)) {
            return true;
        }
        for part in view.parts.iter().filter(|it| it.of != NONE) {
            let inside = match part.means {
                Means::View => self.way_from(part.of, is, way),
                Means::List => {
                    let rows = self.rows(part.of);
                    let mut near = (0..rows.len()).filter(|&row| rows.is_near(row));
                    near.any(|row| self.way_from(rows.view(row), is, way))
                }
                Means::Sized => self.sized[part.of as usize]
                    .as_ref()
                    .filter(|one| one.view != NONE)
                    .is_some_and(|one| self.way_from(one.view, is, way)),
                _ => false,
            };
            if inside {
                return true;
            }
        }
        way.pop();
        false
    }

    pub(super) fn each_held(&self, each: &mut dyn FnMut(Held)) {
        self.told.each_held(each);
        self.always.each_held(each);
        for view in self.all.iter().flatten() {
            view.inputs.iter().copied().for_each(&mut *each);
            view.tale.each_held(each);
        }
        for list in self.lists.iter().flatten() {
            list.each_held(each);
        }
        for native in self.natives.iter().flatten() {
            native.functions.iter().for_each(|it| each(it.held));
        }
        for arranged in self.arranged.iter().flatten() {
            arranged.functions.iter().for_each(|it| each(*it));
        }
        for canvas in self.canvases.iter().flatten() {
            each(canvas.function);
        }
        for labels in self.labels.iter().flatten() {
            each(labels.function);
        }
        for down in &self.touched_down {
            for &(_, _, _, up) in &down.ups {
                each(up);
            }
        }
        for one in self.sized.iter().flatten() {
            one.each_held(each);
        }
        for clip in self.clips.iter().flatten() {
            each(clip.by);
            if let Some(to) = clip.to {
                each(to);
            }
        }
        self.stills_held(each);
        if let Some(behind) = self.behind() {
            behind.each_held(each);
        }
    }

    pub(super) fn has_told(&self) -> bool {
        self.told_so_far() > 0
    }

    pub(super) fn told_so_far(&self) -> usize {
        self.told.len() + self.to_plugins.len()
    }

    /// Whether a screen that was asked for still needs this version.
    pub(super) fn waits_for(&self, version: u64) -> bool {
        let toast = self.toast.iter().map(|it| &it.0);
        let mut all = self.screens.iter().chain(toast);
        all.any(|it| it.is == Is::Asked(version))
            || self.stills_need(version)
            || self.behind().is_some_and(|it| it.waits_for(version))
    }

    /// Whether a screen gives the answer to this call.
    pub(super) fn answers(&self, call: u64) -> bool {
        self.screens.iter().any(|it| it.call == Some(call))
            || self.behind().is_some_and(|it| it.answers(call))
    }

    pub(super) fn toast_ends(&self) -> Option<i64> {
        self.toast.map(|it| it.1)
    }

    /// The clock was set back to this time.
    pub(super) fn shorten_toast(&mut self, now: i64) {
        if let Some((_, end)) = &mut self.toast {
            *end = (*end).min(now + TOAST);
        }
    }

    pub(super) fn next_end(&self) -> Option<i64> {
        self.tree.as_ref()?.next_end()
    }

    pub(super) fn forget_told(&mut self) {
        self.told.clear();
        self.to_plugins.clear();
        self.always.forget_told();
    }

    /// Whether a view is currently being drawn.
    pub(in crate::live) fn is_drawing(&self) -> bool {
        self.drawing != NONE
    }

    fn view(&self, v: u32) -> &View {
        self.all[v as usize].as_ref().expect("a view that is there")
    }

    fn view_mut(&mut self, v: u32) -> &mut View {
        self.all[v as usize].as_mut().expect("a view that is there")
    }

    /// Whether this view or anything inside it has a node in the tree.
    pub(super) fn has_nodes(&self, v: u32, tree: &Tree) -> bool {
        let view = self.view(v);
        view.parts.iter().any(|part| {
            (part.node != NONE && tree.parent(part.node).is_some())
                || (part.means == Means::View && part.of != NONE && self.has_nodes(part.of, tree))
        })
    }

    /// Takes out the places of lists that are gone, when those are most of them. The others stay in their order.
    fn close_up(&mut self) {
        let there = self.lists.iter().flatten().count();
        if self.lists.len() < 16 + 2 * there {
            return;
        }
        let mut owners: Vec<u32> = self.lists.iter().flatten().map(|it| it.owner).collect();
        owners.sort_unstable();
        owners.dedup();
        let mut next = 0;
        let mut places = vec![NONE; self.lists.len()];
        for (place, list) in places.iter_mut().zip(&self.lists) {
            if list.is_some() {
                *place = next;
                next += 1;
            }
        }
        for v in owners {
            for part in &mut self.view_mut(v).parts {
                if part.means == Means::List && part.of != NONE {
                    part.of = places[part.of as usize];
                }
            }
        }
        self.lists.retain(Option::is_some);
    }

    fn rows(&self, list: u32) -> &Rows {
        let rows = self.lists[list as usize].as_ref();
        rows.expect("a list that is there")
    }

    /// What an effect means. The names are only compared once.
    fn means(&mut self, vm: &impl Interpreter, effect: u32) -> Means {
        let at = effect as usize;
        if self.meanings.len() <= at {
            self.meanings.resize(at + 1, None);
        }
        *self.meanings[at].get_or_insert_with(|| means(vm.text(effect)))
    }

    fn add(&mut self, start: u32, inputs: Vec<Held>, parent: u32, root: Id) -> Option<u32> {
        let depth = if parent == NONE {
            0
        } else {
            self.view(parent).depth + 1
        };
        if depth > DEEPEST || self.all.len() - self.free.len() >= MOST_VIEWS {
            return None;
        }
        let view = View {
            start,
            inputs,
            values: Vec::new(),
            parent,
            depth,
            root,
            scope: None,
            tale: self.spare.pop().unwrap_or_default(),
            parts: Vec::new(),
            reads: Vec::new(),
            kept: Vec::new(),
            worn: Worn::of(0),
            version: u64::MAX,
            stale: true,
            over: false,
            away: false,
        };
        Some(put(&mut self.all, &mut self.free, view))
    }

    /// Marks the views that read something that changed. `lost` gets the answers that they can't keep: the view and the place among its own.
    /// The layouts that read such a thing are asked again, without drawing their view.
    fn mark(&mut self, lost: &mut Vec<(u32, usize)>, tree: &mut Tree) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable_by_key(|it| (order(it.0), it.1));
        changed.dedup();
        // The first values of its own state are no news to a view.
        let news = |v: Option<u32>, reads: &[Cell]| {
            let new = |&cell: &Cell| {
                let from = order(cell);
                let at = changed.partition_point(|it| order(it.0) < from);
                let mut found = changed[at..].iter().take_while(|it| match (cell, it.0) {
                    (Cell::Field { column, row: 0 }, Cell::Field { column: other, .. }) => {
                        column == other
                    }
                    (cell, other) => cell == other,
                });
                found.any(|it| Some(it.1) != v)
            };
            reads.iter().copied().find(new)
        };
        for arranged in self.arranged.iter().flatten() {
            if news(None, &arranged.reads).is_some() {
                tree.arrange_again(arranged.node);
            }
        }
        for canvas in self.canvases.iter_mut().flatten() {
            if news(None, &canvas.reads).is_some() {
                canvas.stale = true;
            }
        }
        for clip in self.clips.iter_mut().flatten() {
            if news(None, &clip.reads).is_some() {
                clip.stale = true;
            }
        }
        for labels in self.labels.iter().flatten() {
            if news(None, &labels.reads).is_some() {
                tree.labels_again(labels.node);
            }
        }
        for (v, view) in self.all.iter_mut().enumerate() {
            let Some(view) = view else { continue };
            // Each by what it read itself. The last drawing may not have come to it, and then the view doesn't know these cells.
            for (at, kept) in view.kept.iter().enumerate() {
                if kept.good && news(Some(v as u32), &kept.reads).is_some() {
                    lost.push((v as u32, at));
                }
            }
            if view.stale {
                continue;
            }
            let Some(cell) = news(Some(v as u32), &view.reads) else {
                continue;
            };
            view.stale = true;
            if let Some(watch) = &mut self.watch {
                watch.marked.push((v as u32, Why::Read(cell)));
            }
        }
        changed.clear();
        self.changed = changed;
    }
}

/// Puts something into the first free place.
fn put<T>(all: &mut Vec<Option<T>>, free: &mut Vec<u32>, one: T) -> u32 {
    if let Some(at) = free.pop() {
        all[at as usize] = Some(one);
        return at;
    }
    all.push(Some(one));
    all.len() as u32 - 1
}

/// Cells of a column are next to each other.
fn order(cell: Cell) -> (u64, u32, u32) {
    match cell {
        Cell::Field { column, row } => (0, column, row),
        Cell::State { scope, value } => (scope, value, 0),
    }
}

/// What a view keeps of what it read.
fn keep_reads(read: &mut Vec<Cell>, keeps: &mut Vec<Cell>) {
    read.sort_unstable_by_key(|&cell| order(cell));
    read.dedup();
    keeps.clear();
    let same = |a: &Cell, b: &Cell| match (a, b) {
        (Cell::Field { column: a, .. }, Cell::Field { column: b, .. }) => a == b,
        _ => false,
    };
    for cells in read.chunk_by(same) {
        match cells[0] {
            Cell::Field { column, row } if row == 0 || cells.len() > MOST_CELLS => {
                keeps.push(Cell::Field { column, row: 0 });
            }
            _ => keeps.extend(cells),
        }
    }
    read.clear();
}

/// Effective `(unit, font_scale)` for phones below 600 units wide. Preserves physical letter size (`unit * font_scale`) and leaves tablets untouched.
pub fn effective_display(
    raw_unit: f32,
    raw_font_scale: f32,
    short_side: i32,
    width: i32,
    height: i32,
    target_width: u32,
    limit_percent: u32,
) -> (f32, f32) {
    if target_width == 0 || raw_unit <= 0.0 {
        return (raw_unit, raw_font_scale);
    }
    let short_px = if short_side > 0 {
        short_side
    } else {
        width.min(height)
    };
    if short_px <= 0 {
        return (raw_unit, raw_font_scale);
    }
    let short_dp = short_px as f32 / raw_unit;
    if short_dp >= 600.0 {
        return (raw_unit, raw_font_scale);
    }
    let limit = (limit_percent.min(25) as f32) / 100.0;
    let factor = (short_dp / target_width as f32).clamp(1.0 - limit, 1.0 + limit);
    (raw_unit * factor, raw_font_scale / factor)
}

// At the end, so that the lines before it keep their numbers, which are in the library of a phone.
#[cfg(feature = "look")]
mod look;
#[cfg(feature = "look")]
pub use look::Laid;
#[cfg(feature = "slow")]
mod slow;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_can_be_told_means_something() {
        // These never come to a view.
        let others = [
            "log",
            "span.begins",
            "span.ends",
            "word",
            "word.field",
            "draw.joined",
            "window.edges",
            super::super::always::BEGINS,
            super::super::always::ENDS,
        ];
        let known = MEANS.iter().map(|it| it.0).chain(others);
        let mut known: Vec<&str> = known.chain(kept::EFFECTS).collect();
        let mut things: Vec<&str> = told::THINGS.iter().map(|it| it.name).collect();
        known.sort_unstable();
        things.sort_unstable();
        assert_eq!(known, things);
    }
}
