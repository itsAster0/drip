//! Screens: which views there are, what each one told and read, and what to draw again. `docs/views.md` says how it works.

mod draw;
mod list;
mod tree;

use super::looks::{Kind as LookKind, Looks};
use super::sources::Seen;
use super::told::Tale;
use crate::layout::{self, Id, Tree, WINDOW};
use drip_code::border::{Cell, Interpreter};
use drip_code::views::Held;
use list::Rows;

/// The start that calls a function which takes nothing, as buttons and screens have.
const CALL: &str = "call () -> nil";

/// No node, no view.
const NONE: u32 = u32::MAX;

/// The most views at once, and the most inside each other. One that draws itself would never end.
const MOST_VIEWS: usize = 20_000;
const DEEPEST: u16 = 100;

/// A view keeps so many cells of one column before it keeps the column.
const MOST_CELLS: usize = 64;

/// What the effects of screens mean.
#[derive(Clone, Copy, PartialEq)]
enum Means {
    /// Holds what comes until the next `End` that is left over.
    Holder(layout::Kind),
    Card,
    /// Another theme counts inside.
    Themed,
    End,
    Text,
    Space,
    Button,
    Tap,
    List,
    /// A view of the app, which has a start of the same name.
    View,
    Look(LookKind),
    Theme,
    Go,
    Open,
    Back,
    Nothing,
}

impl Means {
    fn holds(self) -> bool {
        matches!(self, Means::Holder(_) | Means::Card | Means::Themed)
    }
}

fn means(name: &str) -> Means {
    use layout::Kind;
    match name {
        "draw.end" => Means::End,
        "draw.box" => Means::Holder(Kind::Box),
        "draw.column" => Means::Holder(Kind::Column),
        "draw.row" => Means::Holder(Kind::Row),
        "draw.stack" => Means::Holder(Kind::Stack),
        "draw.card" => Means::Card,
        "draw.text" => Means::Text,
        "draw.space" => Means::Space,
        "draw.button" => Means::Button,
        "draw.tap" => Means::Tap,
        "draw.list" => Means::List,
        "theme" => Means::Look(LookKind::Theme),
        "theme.color" => Means::Look(LookKind::Color),
        "theme.space" => Means::Look(LookKind::Space),
        "theme.corner" => Means::Look(LookKind::Corner),
        "theme.font" => Means::Look(LookKind::Font),
        "look" => Means::Look(LookKind::Look),
        "look.set" => Means::Look(LookKind::Set),
        "theme.use" => Means::Theme,
        "draw.themed" => Means::Themed,
        "screen.go" => Means::Go,
        "screen.open" => Means::Open,
        "screen.back" => Means::Back,
        _ if name.starts_with("view ") => Means::View,
        _ => Means::Nothing,
    }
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
    /// The view or the list that it stands for.
    of: u32,
}

/// What passes down to the parts inside.
#[derive(Clone, Copy, PartialEq)]
struct Worn {
    /// 0 is the theme of the app.
    theme: i64,
    ink: i64,
    font: Option<super::looks::Got>,
}

impl Worn {
    fn of(theme: i64) -> Worn {
        Worn {
            theme,
            ink: drip_code::views::named("ink"),
            font: None,
        }
    }
}

struct View {
    /// The name of its start, and what that gets. For a row, the function comes first and then the item.
    start: u32,
    inputs: Vec<Held>,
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
    worn: Worn,
    /// Has to be drawn again.
    stale: bool,
}

#[derive(Clone, Copy)]
struct Screen {
    view: u32,
    is: Is,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Is {
    /// Only the function that `go` got, which tells the view of the screen. It belongs to this version.
    Asked(u64),
    /// The view, with the types of what it takes as in `Start::inputs`.
    Found(u32),
}

/// All that the engine keeps for screens.
pub struct Views {
    all: Vec<Option<View>>,
    free: Vec<u32>,
    lists: Vec<Option<Rows>>,
    /// The open screens. Only the last one is drawn.
    screens: Vec<Screen>,
    /// Without one, everything has to be drawn for the first time.
    tree: Option<Tree>,
    /// What the run told so far.
    pub(super) told: Tale,
    /// What it read, while it draws.
    pub(super) reads: Vec<Cell>,
    /// What changed since the last drawing, and which view did it.
    changed: Vec<(Cell, u32)>,
    /// The view that draws now.
    drawing: u32,
    looks: Looks,
    /// The version that `looks` come from.
    dressed: Option<u64>,
    /// Everything gets its look again before the next frame.
    dress: bool,
    font_scale: f32,
    /// By the number of an effect, once it was asked for.
    meanings: Vec<Option<Means>>,
    /// Which nodes hear a tap: the view and its line.
    taps: Vec<(Id, u32, u32)>,
    /// A button and the task that it began.
    busy: Vec<(Id, u64)>,
    /// Views that are gone have left their scopes.
    left: bool,
    /// How often a view was drawn.
    pub drawn: usize,
    /// The nodes of views that are gone.
    dead: Vec<Id>,
    // These only keep their room.
    fresh: Vec<Part>,
    kids: Vec<Id>,
    passed: Vec<Held>,
    shown: Vec<(u64, u32, Seen)>,
    /// The new holders that are open, and which of the old parts are still to come in each.
    open: Vec<(u32, u32, u32)>,
    gone: Vec<(u32, u32)>,
}

impl Views {
    pub(super) fn new() -> Self {
        Views {
            all: Vec::new(),
            free: Vec::new(),
            lists: Vec::new(),
            screens: Vec::new(),
            tree: Some(Tree::new()),
            told: Tale::default(),
            reads: Vec::new(),
            changed: Vec::new(),
            drawing: NONE,
            looks: Looks::default(),
            dressed: None,
            dress: false,
            font_scale: 1.0,
            meanings: Vec::new(),
            taps: Vec::new(),
            busy: Vec::new(),
            left: false,
            drawn: 0,
            dead: Vec::new(),
            fresh: Vec::new(),
            kids: Vec::new(),
            passed: Vec::new(),
            shown: Vec::new(),
            open: Vec::new(),
            gone: Vec::new(),
        }
    }

    /// The node around this one.
    pub fn parent(&self, node: Id) -> Option<Id> {
        self.tree.as_ref()?.parent(node)
    }

    /// Something is about to change, or a scope opens or closes.
    pub(super) fn change(&mut self, cell: Cell) {
        if !self.screens.is_empty() {
            self.changed.push((cell, self.drawing));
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
            let _ = tree.remove(node);
        }
    }

    /// What this view and those inside it read. A row that is far from what can be seen isn't there.
    fn each_read(&self, v: u32, each: &mut dyn FnMut(Cell)) {
        let view = self.view(v);
        view.reads.iter().copied().for_each(&mut *each);
        for part in view.parts.iter().filter(|it| it.of != NONE) {
            if part.means == Means::View {
                self.each_read(part.of, each);
            } else if part.means == Means::List {
                let rows = self.rows(part.of);
                for row in (0..rows.len()).filter(|&row| rows.is_near(row)) {
                    self.each_read(rows.view(row), each);
                }
            }
        }
    }

    pub(super) fn each_held(&self, each: &mut dyn FnMut(Held)) {
        self.told.each_held(each);
        for view in self.all.iter().flatten() {
            view.inputs.iter().copied().for_each(&mut *each);
            view.tale.each_held(each);
        }
        for list in self.lists.iter().flatten() {
            list.each_held(each);
        }
    }

    pub(super) fn has_told(&self) -> bool {
        self.told.len() > 0
    }

    /// Whether a screen that was asked for still needs this version.
    pub(super) fn waits_for(&self, version: u64) -> bool {
        self.screens.iter().any(|it| it.is == Is::Asked(version))
    }

    pub(super) fn forget_told(&mut self) {
        self.told.clear();
    }

    fn view(&self, v: u32) -> &View {
        self.all[v as usize].as_ref().expect("a view that is there")
    }

    fn view_mut(&mut self, v: u32) -> &mut View {
        self.all[v as usize].as_mut().expect("a view that is there")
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
            parent,
            depth,
            root,
            scope: None,
            tale: Tale::default(),
            parts: Vec::new(),
            reads: Vec::new(),
            worn: Worn::of(0),
            stale: true,
        };
        Some(put(&mut self.all, &mut self.free, view))
    }

    /// Marks the views that read something that changed.
    fn mark(&mut self) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable_by_key(|it| (order(it.0), it.1));
        changed.dedup();
        for (v, view) in self.all.iter_mut().enumerate() {
            let Some(view) = view.as_mut().filter(|view| !view.stale) else {
                continue;
            };
            view.stale = view.reads.iter().any(|&cell| {
                let from = order(cell);
                let at = changed.partition_point(|it| order(it.0) < from);
                let mut found = changed[at..].iter().take_while(|it| match (cell, it.0) {
                    (Cell::Field { column, row: 0 }, Cell::Field { column: other, .. }) => {
                        column == other
                    }
                    (cell, other) => cell == other,
                });
                // The first values of its own state are no news to a view.
                found.any(|it| it.1 != v as u32)
            });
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
