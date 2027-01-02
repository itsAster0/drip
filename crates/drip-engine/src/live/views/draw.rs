//! Runs the views that have to be drawn, and compares what they tell with what they told before.

use super::super::{APP, End, Here, Job, Live, Out, Outside, Task, Value, Wait};
use super::list::Seek;
use super::*;
use crate::layout::{
    Align, Along, Area, Changes, Color, Content, Dash, Event, Form, Gradient, Joining, LabelAnchor,
    Look, Measure, Mistake, Outline, Placed, ScrollWay, Shape, Step, Stop, StrokePoint, hears,
};
use crate::values;
use drip_code::border::{Engine, Kept, More, Rest as Left, Row};
use drip_code::host::Host;
use drip_code::told::{self, EACH_VALUE, VALUES};
use drip_code::views::{Draws, Hears, Told, named};
use std::cell::RefCell;

/// From how many units across a window is wide.
const WIDE_FROM: f32 = 600.0;

/// How often what drawing changed may lead to more drawing in one frame. A view only sets its own state, so once is usual.
const ROUNDS: usize = 8;

/// What the tree needs while it works out where everything is: the letters of the phone, and the layouts of the app. It takes the engine only
/// for as long as it asks, because a list also makes its rows meanwhile.
pub(super) struct Hands<'a, 'b, I, O> {
    pub(super) live: &'a RefCell<(&'b mut Live<I>, &'b mut O)>,
    pub(super) measure: &'a mut dyn Measure,
}

impl<I: Interpreter + Draws, O: Outside> Measure for Hands<'_, '_, I, O> {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        self.measure.measure(questions)
    }

    fn place(&mut self, node: Id, down: bool, area: Area) -> Option<Placed> {
        let (live, out) = &mut *self.live.borrow_mut();
        live.arrange(*out, node, down, area)
    }

    fn anchors(&mut self, node: Id, width: f64, height: f64) -> Option<Vec<LabelAnchor>> {
        let (live, out) = &mut *self.live.borrow_mut();
        live.anchors(*out, node, width, height)
    }
}

/// The engine for a run that draws, which also hears what is read.
struct Drawing<'a>(Here<'a>);

impl Hears for Drawing<'_> {
    const READS: bool = true;

    fn reads(&mut self, cell: Cell) {
        self.0.views.reads.note(cell);
    }

    fn reads_rows(&mut self, column: u32, count: usize, rows: impl Iterator<Item = u32>) {
        self.0.views.reads.note_rows(column, count, rows);
    }

    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
        if !self.0.views.told_kept(effect, inputs) {
            self.0.tells(effect, inputs);
        }
    }

    fn differs(&mut self, cell: Cell) {
        // What it keeps of an answer is no news to anybody.
        if !self.0.views.works.are_open() {
            self.0.differs(cell);
        }
    }

    fn host(&mut self) -> Option<&mut Host> {
        self.0.host()
    }

    fn held(&self, each: &mut dyn FnMut(Held)) {
        self.0.held(each);
    }
}

impl Engine for Drawing<'_> {
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>) {
        self.0.changes(cell, old, more);
        if let Some(store) = &mut self.0.store {
            store.begins(cell);
        }
    }

    fn noted(&self, cell: Cell) -> bool {
        self.0.noted(cell)
    }

    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        self.0.current(parent, kind)
    }

    fn saved(&self, scope: u64, first: u32) -> Option<&Kept> {
        self.0.saved(scope, first)
    }

    fn rows(&self, each: &mut dyn FnMut(Row)) {
        self.0.rows(each);
    }

    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        self.0.notes(each);
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// What a task told counts when it comes to rest.
    pub(in super::super) fn heard(&mut self, out: &mut impl Outside, task: &Task) {
        let (version, from) = (task.version, task.screen);
        let told = std::mem::take(&mut self.views.told);
        for line in 0..told.len() {
            let means = self.views.means(&self.vm, told.to(line));
            match means {
                // Nobody is there who could answer.
                Means::Ask if self.views.screens.is_empty() => self.views.asked = Some(0),
                Means::Go | Means::Open | Means::Ask => {
                    self.views.peeks = None;
                    self.views.peeking_back = false;
                    if means == Means::Open && !self.views.screens.is_empty() {
                        self.views.replaced = true;
                    } else if means != Means::Open {
                        self.views.replaced = false;
                    }
                    while means == Means::Open && !self.views.screens.is_empty() {
                        let last = self.views.screens.len() - 1;
                        self.close_screen(out, last, None);
                    }
                    let new = self.new_screen(told.held(line, told::go::SCREEN), version);
                    self.views.screens.extend(new);
                    if means == Means::Ask {
                        self.views.asked = Some(new.map_or(0, |it| it.number));
                    }
                }
                Means::Toast => {
                    self.end_toast(out);
                    let new = self.new_screen(told.held(line, told::go::SCREEN), version);
                    self.views.toast = new.map(|new| (new, self.sources.now + TOAST));
                }
                Means::Still => self.views.asks_still(&told, line, version),
                Means::Capture => self.views.asks_capture(&told, line),
                Means::TextMeasure => self.views.asks_measure(&told, line),
                Means::Theme => {
                    self.views
                        .looks
                        .ask(told.text(line, told::theme_use::THEME));
                    self.views.dress = true;
                }
                Means::DisplaySize => {
                    let width = match told.int(line, told::display::SIZE) {
                        1 => 452,
                        2 => 412,
                        3 => 372,
                        _ => 0,
                    };
                    self.views.display_override = Some(width);
                    let (wide_changed, edges_changed) = self.apply_display_window();
                    if wide_changed {
                        self.queue_wide();
                    }
                    if edges_changed {
                        self.queue_edges();
                    }
                }
                Means::Back => self.go_back(out, from, told.held(line, told::back::ANSWER)),
                Means::Unlock => {
                    self.unlock(task.number, Some(told.text(line, told::unlock::NAME)))
                }
                Means::Close => self.close_open(out, told.int(line, told::close::HANDLE) as u64),
                Means::ScrollShow => {
                    let scroll =
                        u32::try_from(told.int(line, told::scroll_show::NUMBER)).unwrap_or(0);
                    let key = match told.input(line, told::scroll_show::KEY) {
                        Told::Text(text) if !text.is_empty() => format!("t:{text}"),
                        Told::Int(number) => format!("i:{number}"),
                        _ => String::new(),
                    };
                    let at = told.int(line, told::scroll_show::AT).clamp(0, 2) as u8;
                    let inset = told.num(line, told::scroll_show::INSET);
                    let is_private = told.is_true(line, told::scroll_show::PRIVATE);
                    let req = ScrollShow {
                        view: task.view,
                        screen: from,
                        scroll,
                        key,
                        at,
                        inset,
                        is_private,
                    };
                    self.views.scroll_shows.retain(|it| {
                        (it.view, it.screen, it.scroll) != (req.view, req.screen, req.scroll)
                    });
                    self.views.scroll_shows.push(req);
                }
                Means::SlipShow => {
                    let show = (task.view, told.int(line, told::slip_show::NUMBER));
                    self.views.slip_shows.push(show);
                }
                _ => {}
            }
        }
        // It keeps its room.
        self.views.told = told;
        self.views.told.clear();
    }

    /// Computes effective display `(unit, font_scale)` from `raw_window` and `display width` / `Display.use`,
    /// preserving physical letter size and leaving tablets (>= 600 units) untouched. Says whether `App.wide` or `edges()` changed.
    pub(super) fn apply_display_window(&mut self) -> (bool, bool) {
        let Some(window) = self.views.raw_window.clone() else {
            return (false, false);
        };
        let target = self
            .views
            .display_override
            .unwrap_or(self.settings.display_width);
        let (unit, font_scale) = effective_display(
            window.unit,
            window.font_scale,
            window.short_side,
            window.width,
            window.height,
            target,
            self.settings.display_limit,
        );
        if let Some(tree) = self.views.tree.as_mut() {
            tree.set_window(window.width, window.height, unit, window.right_to_left);
            if (unit - window.unit).abs() > 1e-6
                || (font_scale - window.font_scale).abs() > 1e-6
                || tree.has_scale()
            {
                tree.set_scale(unit, font_scale);
            }
        }
        let was = self.views.is_wide();
        let wide = window.width as f32 >= WIDE_FROM * unit;
        self.views.set_now(window.dark, wide, window.less_motion);
        self.views.font_scale = font_scale;
        self.views.dress = true;
        let scale = f64::from(unit.max(f32::MIN_POSITIVE));
        let to_units = |pixels: i32| f64::from(pixels.clamp(0, 1_000_000)) / scale;
        let [left, top, right, bottom] = window.free_edges;
        let (start, end) = if window.right_to_left {
            (to_units(right), to_units(left))
        } else {
            (to_units(left), to_units(right))
        };
        let next_edges = [
            to_units(top),
            to_units(bottom),
            start,
            end,
            to_units(window.keyboard),
        ];
        let edges_changed = next_edges != self.views.edges_units;
        self.views.edges_units = next_edges;
        (wide != was, edges_changed)
    }

    pub(super) fn new_screen(&mut self, shows: Option<Held>, version: u64) -> Option<Screen> {
        let start = self.vm.name(CALL);
        let view = self
            .views
            .add(start, shows.into_iter().collect(), NONE, NONE)?;
        self.views.last += 1;
        Some(Screen {
            number: self.views.last,
            view,
            is: Is::Asked(version),
            call: None,
            over: false,
            awake: false,
        })
    }

    /// Closes the screen `from`, or the last one for 0. When that one is gone already, someone was quicker, and no other screen has to go
    /// for it.
    pub(super) fn go_back(&mut self, out: &mut impl Outside, from: u64, answer: Option<Held>) {
        let screens = &self.views.screens;
        let at = match from {
            0 => screens.len().checked_sub(1),
            _ => screens.iter().position(|it| it.number == from),
        };
        match at {
            // Whoever asked the last one may open another.
            Some(at) if screens.len() > 1 || screens[at].call.is_some() => {
                self.close_screen(out, at, answer);
            }
            None if from != 0 => {}
            _ => out.say(Out::Leave),
        }
    }

    /// Closes one of the open screens, and gives its answer to whoever waits for that.
    fn close_screen(&mut self, out: &mut impl Outside, at: usize, answer: Option<Held>) {
        let screen = self.views.screens.remove(at);
        if at == self.views.screens.len() && self.views.peeks.take().is_some() {
            self.views.peeking_back = true;
        }
        self.drop_view(out, screen.view);
        self.views.bury();
        if let Some(call) = screen.call {
            self.answer_screen(call, answer);
        }
    }

    /// The task that just asked a screen waits for its answer.
    pub(in super::super) fn wait_for_screen(&mut self, number: u64, call: u64) {
        let mut screens = self.views.screens.iter_mut();
        match screens.find(|it| it.number == number) {
            Some(screen) => screen.call = Some(call),
            None => self.answer_screen(call, None),
        }
    }

    fn answer_screen(&mut self, call: u64, answer: Option<Held>) {
        let waits = |t: &&mut Task| matches!(t.wait, Wait::Call(n) if n == call);
        let Some(task) = self.tasks.iter_mut().find(waits) else {
            return;
        };
        let number = task.number;
        let good = answer.is_some_and(|it| self.vm.answer_held(number, it))
            // No record is the one that reads as `nil`.
            || self.vm.answer(number, vec![Value::Nil]);
        task.wait = if good { Wait::Go } else { Wait::Bug };
    }

    pub(in super::super) fn end_toast(&mut self, out: &mut impl Outside) {
        if let Some((toast, _)) = self.views.toast.take() {
            self.drop_view(out, toast.view);
            self.views.bury();
        }
    }

    /// A view is gone, with those inside it. Whoever calls it lets go of the nodes too, before there are new ones.
    pub(super) fn drop_view(&mut self, out: &mut impl Outside, v: u32) {
        let view = self.views.all[v as usize].take();
        let view = view.expect("a view goes once");
        self.views.free.push(v);
        self.views.lines -= view.tale.len();
        // The part around a behaviour can stay, and the renderer has to hear that it does less now.
        let heard = self.views.hears.iter().filter(|it| it.1 == v);
        self.views.was.extend(heard.map(|it| it.0));
        self.views.hears.retain(|it| it.1 != v);
        self.views.says.retain(|it| it.1 != v);
        self.views.tips.retain(|it| it.1 != v);
        self.views.carries.retain(|it| it.1 != v);
        self.views.in_sights.retain(|it| it.1 != v);
        self.views.slips.retain(|it| it.1 != v);
        self.views.private_views.remove(&v);
        let nodes = view.parts.iter().map(|it| it.node).chain([view.root]);
        for node in nodes {
            self.views.part_marks.remove(&node);
            self.views.dead.push(node);
        }
        for part in view.parts {
            self.drop_inside(out, part);
        }
        if let Some(scope) = view.scope {
            self.leave_scope(out, scope);
            self.views.left = true;
        }
        if self.views.spare.len() < SPARE {
            let mut tale = view.tale;
            tale.clear();
            self.views.spare.push(tale);
        }
    }

    fn drop_inside(&mut self, out: &mut impl Outside, part: Part) {
        if part.means == Means::Wears {
            self.views.wearing -= 1;
        }
        if part.of == NONE {
            return;
        }
        if let Means::On(_) = part.means {
            // Nobody sees any more what it would still do.
            let task = self.views.drop_on(part.of);
            self.stop(out, |_, t| t.number == task);
        } else if matches!(part.means, Means::Phone | Means::PhoneHolder) {
            self.views.natives[part.of as usize] = None;
            self.views.free_natives.push(part.of);
        } else if part.means == Means::Arranged {
            self.views.arranged[part.of as usize] = None;
            self.views.free_arranged.push(part.of);
        } else if part.means == Means::Canvas {
            self.views.canvases[part.of as usize] = None;
            self.views.free_canvases.push(part.of);
        } else if part.means == Means::Labels {
            self.views.labels[part.of as usize] = None;
            self.views.free_labels.push(part.of);
        } else if part.means == Means::Clipped {
            self.views.clips[part.of as usize] = None;
            self.views.free_clips.push(part.of);
        } else if part.means == Means::View {
            self.drop_view(out, part.of);
        } else if part.means == Means::List {
            let rows = self.views.lists[part.of as usize].take();
            let rows = rows.expect("a list goes once");
            for row in 0..rows.len() {
                if rows.view(row) != NONE {
                    self.drop_view(out, rows.view(row));
                }
            }
        } else if part.means == Means::Sized {
            let one = self.views.sized[part.of as usize].take();
            self.views.free_sized.push(part.of);
            if let Some(one) = one
                && one.view != NONE
            {
                self.drop_view(out, one.view);
            }
        }
    }
}

/// What the renderer hears, and what it says.
impl<I: Interpreter + Draws> Live<I> {
    /// Draws what changed since the last time, and gives the changes for the renderer as docs/screen.md says. When `measure` fails, the
    /// next call tries again.
    pub fn present(
        &mut self,
        out: &mut impl Outside,
        measure: &mut dyn Measure,
    ) -> Result<Vec<u8>, Mistake> {
        let mut good = Ok(());
        for one in self.views.sized.iter_mut().flatten() {
            one.rebuilt = 0;
        }
        self.back_again(out);
        for _ in 0..ROUNDS {
            // Before drawing takes the tree, because screens that close leave it. Whoever asked one goes on right away.
            for _ in 0..ROUNDS {
                if !self.find_screens(out) {
                    break;
                }
                self.settle(out);
            }
            self.settle_fields();
            self.settle_drags();
            let mut tree = self.views.tree.take().expect("no frame is inside another");
            tree.set_now(self.sources.now);
            good = self.draw(out, &mut tree, measure);
            self.views.tree = Some(tree);
            let ended_touch = self.release_gone_touches(out);
            // What an `on` does and a fetch that begins now are on the screen in the same frame.
            if good.is_err()
                || self.views.is_still()
                || !(ended_touch | self.run_ons(out) | self.show_sources(out))
            {
                break;
            }
        }
        let curr_page = self.views.top_page(&self.vm);
        let shown_page = self.views.shown_page;
        let peeks = self.views.peeks;
        let peeking_back = std::mem::take(&mut self.views.peeking_back);
        let replaced = std::mem::take(&mut self.views.replaced);
        let preview = if peeks.is_some()
            && self.views.on_top().is_none()
            && let [.., below, top] = self.views.screens.as_slice()
            && !below.over
            && !top.over
        {
            layout::CrossShare::Peek {
                from: top.number,
                to: below.number,
            }
        } else {
            layout::CrossShare::None
        };
        let less_motion = self.views.less_motion();
        let takes_back = self.views.takes_back();
        let mut tree = self.views.tree.take().expect("drawing gave it back");
        tree.set_takes_back(takes_back);
        if std::mem::take(&mut self.views.shaders_dirty) {
            tree.set_shaders(self.views.looks.shaders.clone(), self.views.warn_shaders);
        }
        self.views.sync_paints(&mut tree);
        tree.set_colors(self.views.looks.colors());
        tree.set_light(self.views.looks.is_light(tree.behind_bars()));
        let cross = if peeks.is_none()
            && let (Some((from_num, from_root, from_look)), Some((to_num, to_root, to_look))) =
                (shown_page, curr_page)
            && from_num != to_num
        {
            let back = !replaced && to_num < from_num;
            let governing = if back { from_look } else { to_look };
            let (way, configured) = self.views.screen_transition(&mut tree, governing);
            let needs_motion = !less_motion
                && (tree.has_shared()
                    || (back && peeking_back)
                    || (!replaced && way != layout::Way::None));
            let fade_motion = if less_motion {
                0
            } else if let Some(m) = configured {
                m
            } else if needs_motion {
                Views::usual_motion(&mut tree)
            } else {
                0
            };
            let page = if replaced || fade_motion == 0 {
                layout::PageMove::None
            } else if !back {
                if way != layout::Way::None {
                    layout::PageMove::Forward {
                        way,
                        motion: fade_motion,
                    }
                } else {
                    layout::PageMove::None
                }
            } else if way != layout::Way::None {
                layout::PageMove::Back {
                    way,
                    motion: fade_motion,
                }
            } else if peeking_back {
                layout::PageMove::Back {
                    way: layout::Way::Fade,
                    motion: fade_motion,
                }
            } else {
                layout::PageMove::None
            };
            layout::CrossShare::Plain {
                from: from_num,
                to: to_num,
                from_root: (from_root != NONE).then_some(from_root),
                to_root: (to_root != NONE).then_some(to_root),
                fade_motion,
                page,
            }
        } else {
            preview
        };
        tree.set_cross_share(cross);
        let capture_answers = if good.is_ok() && !self.views.is_still() {
            self.prepare_captures(&mut tree)
        } else {
            Vec::new()
        };
        let bytes = good.and_then(|()| {
            let live = &RefCell::new((&mut *self, &mut *out));
            tree.present(&mut Hands { live, measure })
        });
        if bytes.is_ok() {
            self.views.prune_private_nodes(&tree);
        }
        self.views.tree = Some(tree);
        if bytes.is_ok() {
            self.views.shown_page = curr_page;
        }
        if !capture_answers.is_empty() {
            for (call, values) in capture_answers {
                self.answer(out, call, values);
            }
            self.settle(out);
        }
        if self.views.always.has_left() {
            // A view that went away stopped a task. Its blocks run while its state is there, and the next frame shows what they change.
            self.settle(out);
        }
        if std::mem::take(&mut self.views.left) {
            self.tidy(out);
        }
        if self.store.as_ref().is_some_and(|store| store.has_touched()) {
            let (sources, tasks) = (&self.sources, &self.tasks);
            let waits = |event| tasks.iter().any(|t| t.event() == event);
            let now = sources.now;
            if let Some(store) = &mut self.store
                && let Err(error) = store.write(&self.vm, |store| sources.shown(store), waits, now)
            {
                out.say(Out::NotSaved(error));
            }
        }
        bytes
    }

    /// The next block can have the room of this one, once the renderer has it.
    pub fn reuse(&mut self, block: Vec<u8>) {
        let tree = self.views.tree.as_mut().expect("it's there between frames");
        tree.reuse(block);
    }

    /// The renderer begins again, and gets everything in the next `present`. Its first event has to be the size of the window.
    pub fn begin_again(&mut self) {
        let tree = self.views.tree.as_mut().expect("it's there between frames");
        tree.begin_again();
        self.views.hidden = false;
        self.views.peeks = None;
        for rows in self.views.lists.iter_mut().flatten() {
            rows.seeking = None;
        }
        // It starts with each pager at its page.
        self.views.turns.clear();
        self.views.peeking_back = false;
        self.views.replaced = false;
        for active in self.views.captures_active.drain(..) {
            self.views.captures_abandoned.push(active.call);
        }
    }

    /// The user has left, and nobody draws the screens until [`begin_again`](Self::begin_again). They stay as they are, but what they show
    /// isn't fetched any more.
    pub fn hide_all(&mut self, out: &mut impl Outside) {
        self.views.hidden = true;
        self.views.peeks = None;
        self.views.peeking_back = false;
        self.views.replaced = false;
        self.fail_active_captures(out, "the screen closed before the capture finished");
        self.cover_sources(out);
        // Nobody sees what one that stays connected would bring.
        self.disconnect(out);
        self.settle(out);
    }

    /// Whether nothing is there for the user, and nothing runs that could bring it.
    pub fn is_blank(&self) -> bool {
        self.views.screens.is_empty() && self.tasks.is_empty()
    }

    /// Whether any screen is open.
    pub fn has_screen(&self) -> bool {
        !self.views.screens.is_empty()
    }

    /// Whether the screen that was drawn last has anything in it. One is empty after a bug in its own view.
    pub fn shows_something(&self) -> bool {
        let screen = self.views.screens.last().filter(|it| it.view != NONE);
        let tree = self.views.tree.as_ref();
        screen.zip(tree).is_some_and(|(it, tree)| {
            if it.over {
                self.views.has_nodes(it.view, tree)
            } else {
                !tree.kids(self.views.view(it.view).root).is_empty()
            }
        })
    }

    /// Something from the renderer, as the bytes of `deliver`.
    pub fn deliver(&mut self, out: &mut impl Outside, bytes: &[u8]) -> Result<(), Mistake> {
        let tree = self.views.tree.as_mut().expect("it's there between frames");
        match tree.deliver(bytes)? {
            Some(Event::Tap { node, at }) => self.tap(out, node, at),
            Some(Event::Long(node)) => self.hold(out, node),
            Some(Event::Backs { on, from_right }) => {
                // What lies over a screen just closes, and after an `on back` the page is still there.
                let shows = on
                    && self.views.screens.len() > 1
                    && self.views.on_top().is_none()
                    && !self.views.has_on_back();
                self.views.peeks = shows.then_some(from_right);
            }
            Some(Event::Arrives(node)) => self.arrived(out, node),
            Some(Event::Back) => self.press_back(out),
            Some(Event::Drag {
                node,
                state,
                by,
                speed,
                from,
            }) => self.dragged(out, node, state, by, speed, from),
            Some(Event::Rests { node, place }) => self.rested(out, node, place),
            Some(Event::Stands { node, place }) => {
                let turn = self.views.turns.iter_mut().find(|it| it.node == node);
                if let Some(turn) = turn {
                    turn.stands(usize::from(place));
                }
            }
            Some(Event::Zoomed { node, scale }) => self.zoomed(out, node, scale),
            Some(Event::Link { node, link }) => {
                let line = self.views.link(node, link);
                self.call_only(out, node, line);
            }
            Some(Event::Offer { node, which }) => {
                let line = self.views.actions(node).nth(usize::from(which));
                self.call_only(out, node, line);
            }
            Some(Event::Typed { node, value, .. }) => self.typed(out, node, value),
            Some(Event::Selected { node, from, to, .. }) => self.selected(out, node, from, to),
            Some(Event::Submit(node)) => self.submit(out, node),
            Some(Event::Called {
                node,
                function,
                inputs,
            }) => self.called(out, node, function, inputs),
            Some(Event::Focus { node, on }) => self.focus(out, node, on),
            Some(Event::Scrolled { node, to }) => {
                let tree = self.views.tree.as_ref().expect("it's there between frames");
                let mut lists = self.views.lists.iter_mut().flatten();
                if let Some(rows) = lists.find(|it| it.node == node)
                    && let Some(list) = &mut rows.list
                {
                    list.scrolled(tree, to);
                }
            }
            Some(Event::Passed { node, which, past }) => self.passed(out, node, which, past),
            Some(Event::Captured { token, ok, text }) => self.captured(out, token, ok, text),
            Some(Event::Touched { node, down, at }) => self.touched(out, node, down, at),
            Some(Event::TappedTwice { node, at }) => self.tapped_twice(out, node, at),
            Some(Event::Dropped { node, words }) => self.dropped(out, node, words),
            Some(Event::Strokes { node, points }) => self.strokes(out, node, points),
            Some(Event::Window(window)) => {
                let size = [window.width, window.height];
                if size != self.views.last_window {
                    self.views.last_window = size;
                    for rows in self.views.lists.iter_mut().flatten() {
                        rows.seeking = None;
                    }
                }
                self.views.raw_window = Some(window);
                let (wide_changed, edges_changed) = self.apply_display_window();
                if wide_changed {
                    self.tell_wide(out);
                }
                if edges_changed {
                    self.tell_edges(out);
                }
                if wide_changed || edges_changed {
                    self.settle(out);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn tap(&mut self, out: &mut impl Outside, node: Id, at: [f32; 2]) {
        if self
            .views
            .heard_by(node)
            .is_some_and(|it| it.2 == Means::Input)
        {
            // The edge around a field is part of it.
            let tree = self.views.tree.as_mut().expect("it's there between frames");
            let field = tree.kids(node).first().copied();
            field.map(|field| tree.set_focus(field));
            return;
        }
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let unit = tree.unit().max(f32::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or_default().map(|it| it as f32);
        let spot = [at[0], at[1], size[0], size[1]].map(|it| f64::from(it / unit));
        self.views.spot = spot;
        self.call_part(out, node);
    }

    /// Whether something that began with this node still runs.
    fn is_busy(&mut self, node: Id) -> bool {
        let waits = |task: u64| self.tasks.iter().any(|it| it.number == task);
        self.views.busy.retain(|it| waits(it.1));
        self.views.busy.iter().any(|it| it.0 == node)
    }

    /// Calls the function of one line, for a link or an action. It takes no second one while that runs.
    fn call_only(&mut self, out: &mut impl Outside, node: Id, line: Option<(u32, u32)>) {
        if self.is_busy(node) {
            return;
        }
        let task = line.and_then(|(v, line)| {
            let means = self.views.means_of(v, line);
            if means == Means::TapTwice {
                let tree = self.views.tree.as_ref().expect("it's there between frames");
                let size = tree.size(node).unwrap_or([1, 1]);
                let spot = self.spot_of(node, [size[0] as f32 / 2.0, size[1] as f32 / 2.0]);
                let start = self
                    .views
                    .view(v)
                    .tale
                    .start(line as usize, told::tap_twice::START)?;
                let inputs = vec![Value::Record(spot.map(Value::Num).to_vec())];
                self.call_at(out, (v, line), told::tap_twice::RUN, start, inputs, false)
            } else {
                let start = self.vm.name(CALL);
                self.call_at(out, (v, line), means.function(), start, Vec::new(), false)
            }
        });
        self.views.busy.extend(task.map(|task| (node, task)));
        self.settle(out);
    }

    /// Calls what a part does when it's tapped. It takes no second tap while that runs.
    pub(super) fn call_part(&mut self, out: &mut impl Outside, node: Id) {
        if self.is_busy(node) {
            return;
        }
        // A behaviour can hear the taps of a part that hears them itself.
        for at in 0.. {
            // One of them can close the screen that the others are on.
            let place = self.views.all_heard_by(node).nth(at);
            let Some((v, line)) = place else { break };
            let means = self.views.means_of(v, line);
            let (start, inputs) = if means == Means::TapAt {
                let spot = self.views.spot.map(Value::Num).to_vec();
                let start = self
                    .views
                    .view(v)
                    .tale
                    .start(line as usize, told::tap_at::START);
                (start.unwrap_or(0), vec![Value::Record(spot)])
            } else {
                (self.vm.name(CALL), Vec::new())
            };
            if let Some(task) = self.call_at(out, (v, line), means.function(), start, inputs, false)
            {
                self.views.busy.push((node, task));
            }
        }
        self.settle(out);
    }

    /// A long press. As for a tap, all behaviours of the part hear it, and none while the last one still runs.
    fn hold(&mut self, out: &mut impl Outside, node: Id) {
        if self.is_busy(node) {
            return;
        }
        for at in 0.. {
            let Some(place) = self.views.long_by(node).nth(at) else {
                break;
            };
            let start = self.vm.name(CALL);
            let task = self.call_at(out, place, told::hold::RUN, start, Vec::new(), false);
            self.views.busy.extend(task.map(|task| (node, task)));
        }
        self.settle(out);
    }

    /// Two taps in a row on a part. Takes no second one while it still runs.
    fn tapped_twice(&mut self, out: &mut impl Outside, node: Id, at: [f32; 2]) {
        if self.is_busy(node) {
            return;
        }
        let spot = self.spot_of(node, at);
        for at in 0.. {
            let Some((v, line)) = self.views.tap_twice_by(node).nth(at) else {
                break;
            };
            let Some(start) = self
                .views
                .view(v)
                .tale
                .start(line as usize, told::tap_twice::START)
            else {
                continue;
            };
            let inputs = vec![Value::Record(spot.map(Value::Num).to_vec())];
            let task = self.call_at(out, (v, line), told::tap_twice::RUN, start, inputs, false);
            self.views.busy.extend(task.map(|task| (node, task)));
        }
        self.settle(out);
    }

    /// Plain text dropped onto a part with `takes`.
    fn dropped(&mut self, out: &mut impl Outside, node: Id, words: String) {
        if self.is_busy(node) {
            return;
        }
        for at in 0.. {
            let Some((v, line)) = self.views.takes_by(node).nth(at) else {
                break;
            };
            let Some(start) = self
                .views
                .view(v)
                .tale
                .start(line as usize, told::takes::START)
            else {
                continue;
            };
            let inputs = vec![Value::Text(words.clone())];
            let task = self.call_at(out, (v, line), told::takes::RUN, start, inputs, false);
            self.views.busy.extend(task.map(|task| (node, task)));
        }
        self.settle(out);
    }

    /// One frame's batch of finger points on a part with `strokes`.
    fn strokes(&mut self, out: &mut impl Outside, node: Id, points: Vec<StrokePoint>) {
        let unit = self
            .views
            .tree
            .as_ref()
            .map_or(1.0, |tree| f64::from(tree.unit().max(f32::MIN_POSITIVE)));
        let items: Vec<Value> = points
            .into_iter()
            .map(|point| {
                Value::Record(vec![
                    Value::Num(f64::from(point.x) / unit),
                    Value::Num(f64::from(point.y) / unit),
                    Value::Num(f64::from(point.force)),
                    Value::Int(i64::from(point.time)),
                ])
            })
            .collect();
        for at in 0.. {
            let Some((v, line)) = self.views.strokes_by(node).nth(at) else {
                break;
            };
            let Some(start) = self
                .views
                .view(v)
                .tale
                .start(line as usize, told::strokes::START)
            else {
                continue;
            };
            let inputs = vec![Value::List(items.clone())];
            self.call_at(out, (v, line), told::strokes::RUN, start, inputs, false);
        }
        self.settle(out);
    }

    /// Finger down or up on a part with `touch(down:, up:)`. Guarantees `up` runs once after every `down`.
    fn touched(&mut self, out: &mut impl Outside, node: Id, down: bool, at: [f32; 2]) {
        let spot = self.spot_of(node, at);
        if down {
            if self.views.touched_down.iter().any(|it| it.node == node) {
                return;
            }
            let mut ups = Vec::new();
            let mut downs = Vec::new();
            let places: Vec<(u32, u32)> = self.views.touch_by(node).collect();
            for (v, line) in places {
                let tale = &self.views.view(v).tale;
                let Some(start) = tale.start(line as usize, told::touch::START) else {
                    continue;
                };
                let screen = self.views.screen_of(v);
                if let Some(up) = tale.held(line as usize, told::touch::UP) {
                    ups.push((screen, v, start, up));
                }
                if let Some(down) = tale.held(line as usize, told::touch::DOWN) {
                    downs.push((screen, v, start, down));
                }
            }
            self.views
                .touched_down
                .push(TouchedDown { node, spot, ups });
            for (screen, v, start, down) in downs {
                let inputs = vec![Value::Record(spot.map(Value::Num).to_vec())];
                self.begin_call_on(out, screen, v, down, start, inputs, false);
            }
            self.settle(out);
            return;
        }
        let Some(at) = self
            .views
            .touched_down
            .iter()
            .position(|it| it.node == node)
        else {
            return;
        };
        let entry = self.views.touched_down.remove(at);
        for (screen, v, start, up) in entry.ups {
            let inputs = vec![Value::Record(spot.map(Value::Num).to_vec())];
            self.begin_call_on(out, screen, v, up, start, inputs, false);
        }
        self.settle(out);
    }

    fn spot_of(&self, node: Id, at: [f32; 2]) -> [f64; 4] {
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let unit = f64::from(tree.unit()).max(f64::MIN_POSITIVE);
        let size = tree.size(node).unwrap_or([1, 1]);
        [
            f64::from(at[0]) / unit,
            f64::from(at[1]) / unit,
            f64::from(size[0].max(1)) / unit,
            f64::from(size[1].max(1)) / unit,
        ]
    }

    /// Fires saved `up` handlers for any active `touch` whose node left the screen or stopped hearing `touch`.
    fn release_gone_touches(&mut self, out: &mut impl Outside) -> bool {
        if self.views.touched_down.is_empty() {
            return false;
        }
        let mut gone = Vec::new();
        {
            let tree = self.views.tree.as_ref().expect("it's there between frames");
            let mut i = 0;
            while i < self.views.touched_down.len() {
                let node = self.views.touched_down[i].node;
                if tree.hears(node) & hears::TOUCH == 0 {
                    gone.push(self.views.touched_down.remove(i));
                } else {
                    i += 1;
                }
            }
        }
        if gone.is_empty() {
            return false;
        }
        for entry in gone {
            for (screen, v, start, up_fn) in entry.ups {
                let inputs = vec![Value::Record(entry.spot.map(Value::Num).to_vec())];
                self.begin_call_on(out, screen, v, up_fn, start, inputs, false);
            }
        }
        self.settle(out);
        true
    }

    /// Fires saved `up` handlers for all active `touch` presses (e.g. when the app goes to the background).
    pub(in super::super) fn release_all_touches(&mut self, out: &mut impl Outside) {
        if self.views.touched_down.is_empty() {
            return;
        }
        let all = std::mem::take(&mut self.views.touched_down);
        for entry in all {
            for (screen, v, start, up_fn) in entry.ups {
                let inputs = vec![Value::Record(entry.spot.map(Value::Num).to_vec())];
                self.begin_call_on(out, screen, v, up_fn, start, inputs, false);
            }
        }
    }

    /// The enter key. When a field does nothing with it, the user is done typing.
    fn submit(&mut self, out: &mut impl Outside, field: Id) {
        let multiline = self
            .views
            .tree
            .as_ref()
            .and_then(|tree| tree.content_of(field))
            .is_some_and(
                |c| matches!(c, Content::Input(input) if input.lines != 1 && !input.is_hidden()),
            );
        if multiline {
            return;
        }
        let line = self.views.heard_by(field);
        let submits = |(v, line, _): (u32, u32, _)| {
            let tale = &self.views.view(v).tale;
            tale.held(line as usize, told::input::SUBMIT).is_some()
        };
        if line.is_some_and(submits) {
            return self.call_part(out, field);
        }
        let tree = self.views.tree.as_mut().expect("it's there between frames");
        tree.set_focus(WINDOW).expect("the window is always there");
    }

    /// The field shows it already. Its block hears of each change, also while the one before it still runs.
    fn typed(&mut self, out: &mut impl Outside, node: Id, value: String) {
        let heard = self.views.heard_by(node);
        let start = self.vm.name(TYPED);
        let task = heard.and_then(|(v, line, _)| {
            let value = vec![Value::Text(value)];
            self.call_at(out, (v, line), told::input::SET, start, value, false)
        });
        self.views.typing.extend(task.map(|task| (node, task)));
        self.settle(out);
    }

    /// The cursor or marked range of an input changed.
    fn selected(&mut self, out: &mut impl Outside, node: Id, from: i32, to: i32) {
        let Some((v, line, _)) = self.views.heard_by(node) else {
            return;
        };
        let Some(start) = self
            .views
            .view(v)
            .tale
            .start(line as usize, told::input::SELECT_START)
        else {
            return;
        };
        let selection = Value::Record(vec![Value::Int(i64::from(from)), Value::Int(i64::from(to))]);
        if self
            .call_at(
                out,
                (v, line),
                told::input::SELECT,
                start,
                vec![selection],
                false,
            )
            .is_some()
        {
            self.settle(out);
        }
    }

    /// A zoom came to rest at this scale and tells the script.
    fn zoomed(&mut self, out: &mut impl Outside, node: Id, scale: f32) {
        let found = self.views.hears.iter().find_map(|&(of, v, line)| {
            let parts = &self.views.view(v).parts;
            let means = parts.iter().find(|it| it.line == line)?.means;
            (of == node && means == Means::Zoom).then_some((v, line))
        });
        let Some((v, line)) = found else {
            return;
        };
        let scale = vec![Value::Num(f64::from(scale))];
        let start = self.vm.name(SCALED);
        self.call_at(out, (v, line), told::zooms::SET, start, scale, false);
        self.settle(out);
    }

    /// A pager shows another page, or a sheet was pulled away.
    fn rested(&mut self, out: &mut impl Outside, node: Id, place: u16) {
        let found = self.views.hears.iter().find_map(|&(of, v, line)| {
            let parts = &self.views.view(v).parts;
            let means = parts.iter().find(|it| it.line == line)?.means;
            (of == node && matches!(means, Means::Pages | Means::Swipe)).then_some((v, line, means))
        });
        let Some((v, line, means)) = found else {
            return self.drag_rested(out, node, place);
        };
        if means == Means::Pages {
            let page = vec![Value::Int(i64::from(place))];
            let start = self.vm.name(PAGED);
            self.call_at(out, (v, line), told::pages::SET, start, page, false);
            self.settle(out);
        } else if place > 0 {
            let (start, close) = (self.vm.name(CALL), told::swipe::CLOSE);
            self.call_at(out, (v, line), close, start, Vec::new(), false);
            self.settle(out);
            // A sheet that stays after all comes back. One that is gone hears nothing of this.
            let tree = self.views.tree.as_mut().expect("it's there between frames");
            let _ = tree.set_places(node, Some(AWAY));
        }
    }

    fn focus(&mut self, out: &mut impl Outside, node: Id, on: bool) {
        if on {
            self.views.focused = node;
        } else if self.views.focused == node {
            self.views.focused = NONE;
        }
        // Looks can depend on that.
        let mut tree = self.views.tree.take().expect("it's there between frames");
        let mut others = self.views.lit.clone();
        self.views.light(&tree);
        others.extend(&self.views.lit);
        for v in 0..self.views.all.len() {
            let lit = |view: &View| view.parts.iter().any(|it| others.contains(&it.node));
            let view = self.views.all[v].as_ref();
            if view.is_some_and(|view| !view.stale && lit(view)) {
                self.views.dress(&mut tree, v as u32);
            }
        }
        self.views.tree = Some(tree);
        let heard = self.views.heard_by(node);
        let Some((v, line, _)) = heard.filter(|it| it.2 == Means::Input) else {
            return;
        };
        let function = if on {
            told::input::FOCUS
        } else {
            told::input::LEAVE
        };
        let start = self.vm.name(CALL);
        // Most fields have neither.
        let task = self.call_at(out, (v, line), function, start, Vec::new(), false);
        if task.is_some() {
            self.settle(out);
        }
    }

    /// Starts an event with the function that this line of a view told with this number, and gives its task. With `quiet`, what it changes starts no
    /// `on change` of a file.
    pub(super) fn call_at(
        &mut self,
        out: &mut impl Outside,
        (v, line): (u32, u32),
        function: u16,
        start: u32,
        inputs: Vec<Value>,
        quiet: bool,
    ) -> Option<u64> {
        let function = self.views.view(v).tale.held(line as usize, function)?;
        self.begin_call(out, v, function, start, inputs, quiet)
    }

    fn begin_call(
        &mut self,
        out: &mut impl Outside,
        v: u32,
        function: Held,
        start: u32,
        inputs: Vec<Value>,
        quiet: bool,
    ) -> Option<u64> {
        let screen = self.views.screen_of(v);
        self.begin_call_on(out, screen, v, function, start, inputs, quiet)
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_call_on(
        &mut self,
        out: &mut impl Outside,
        screen: u64,
        v: u32,
        function: Held,
        start: u32,
        inputs: Vec<Value>,
        quiet: bool,
    ) -> Option<u64> {
        let (task, version) = (self.next, self.versions[0].number);
        if !(self.vm).begin_held(task, version, start, APP, &[function], inputs) {
            out.say(Out::Refused);
            return None;
        }
        let mut task = self.task(Job::Event, version, APP, start);
        (task.screen, task.view, task.quiet) = (screen, v, quiet);
        let number = task.number;
        out.say(Out::Began {
            task: number,
            version,
        });
        self.go(out, task);
        Some(number)
    }

    /// A native view calls a function. It can be one from before, or of a view that is gone, and then nobody is there to hear it.
    fn called(&mut self, out: &mut impl Outside, node: Id, number: i64, inputs: Vec<Value>) {
        let mut natives = self.views.natives.iter().enumerate();
        let found = natives.find_map(|(at, it)| {
            let native = it.as_ref().filter(|it| it.node == node)?;
            let which = native.functions.iter().position(|it| it.number == number)?;
            let Function {
                held, start, task, ..
            } = native.functions[which];
            Some((at, which, native.view, held, start, task))
        });
        let Some((at, which, v, held, start, last)) = found else {
            return;
        };
        // Like that of a button, one that takes nothing runs once at a time. One that hears of values gets them all.
        let runs = |task: u64| self.tasks.iter().any(|it| it.number == task);
        if inputs.is_empty() && runs(last) {
            return;
        }
        let task = self.begin_call(out, v, held, start, inputs, false);
        // It can have closed the screen.
        let native = self.views.natives[at].as_mut();
        let function = native.and_then(|it| it.functions.get_mut(which));
        if let (Some(function), Some(task)) = (function, task) {
            function.task = task;
        }
        self.settle(out);
    }

    /// A field whose block is over shows what the view says, so what the block didn't take goes. Until then it keeps what was typed.
    fn settle_fields(&mut self) {
        let mut typing = std::mem::take(&mut self.views.typing);
        let is_over = |task: u64| !self.tasks.iter().any(|it| it.number == task);
        let mut over: Vec<Id> = Vec::new();
        typing.retain(|&(node, task)| {
            let gone = is_over(task);
            if gone {
                over.push(node);
            }
            !gone
        });
        self.views.typing = typing;
        for node in over {
            self.views.show_told(node);
        }
    }

    /// Tells the store what the open screens read of the cache, so that this doesn't leave the phone.
    fn show_cached(&mut self) {
        let Some(store) = self.store.as_mut().filter(|store| store.has_cached()) else {
            return;
        };
        let mut shown = vec![];
        for screen in &self.views.screens {
            self.views
                .each_read(screen.view, &mut |cell| shown.extend(store.cached(cell)));
        }
        shown.sort_unstable();
        shown.dedup();
        store.shows(shown, self.sources.now);
    }

    /// Tells the sources which of them the open screens read, and says whether that changed something to draw. Only the last screen can be
    /// seen.
    fn show_sources(&mut self, out: &mut impl Outside) -> bool {
        self.show_cached();
        if !self.sources.any() {
            return false;
        }
        let mut shown = std::mem::take(&mut self.views.shown);
        shown.clear();
        let mut seen = Seen::Now;
        for screen in self.views.screens.iter().rev() {
            self.views.each_read(screen.view, &mut |cell| {
                let found = self.sources.of_cell(cell);
                shown.extend(found.map(|(scope, fetch)| (scope, fetch, seen)));
            });
            seen = Seen::Covered;
        }
        // One that both read counts as seen, because that comes first.
        shown.sort_unstable();
        shown.dedup_by_key(|it| (it.0, it.1));
        self.show_only(out, &shown);
        self.views.shown = shown;
        !self.views.changed.is_empty()
    }

    fn draw(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        self.learn_looks(out);
        self.views.keep_themes();
        if std::mem::take(&mut self.views.dress) {
            self.views.dress_all(tree);
        }
        if self.views.screens.is_empty() {
            return Ok(());
        }
        let toast = self.views.toast.map(|it| it.0.view);
        if let Some(toast) = toast {
            self.views.place_toast(tree, toast);
        }
        for _ in 0..2 {
            let len = self.views.screens.len();
            let top_idx = len - 1;
            if top_idx == 0 || self.views.screens[top_idx].over {
                self.views.peeks = None;
            }
            let first = if self.views.screens[top_idx].over || self.views.peeks.is_some() {
                (0..top_idx)
                    .rev()
                    .find(|&at| !self.views.screens[at].over)
                    .unwrap_or(0)
            } else {
                top_idx
            };
            for at in 0..first {
                if self.views.screens[at].awake {
                    let screen = self.views.screens[at].view;
                    self.views.remember_scrolls(tree, screen);
                    self.views.sleep(tree, screen);
                    self.views.screens[at].awake = false;
                }
            }
            let mut base_made = false;
            for at in first..len {
                let screen = self.views.screens[at];
                if !screen.over {
                    if self.views.view(screen.view).root == NONE {
                        let page = self.views.page(tree);
                        self.views.view_mut(screen.view).root = page;
                    }
                    if at == first {
                        base_made = tree.is_made(self.views.view(screen.view).root);
                    }
                }
                self.views.screens[at].awake = true;
            }
            let top = self.views.screens[top_idx];
            if !top.over {
                let below = self
                    .views
                    .peeks
                    .map(|_| self.views.screens[first].view)
                    .filter(|&v| !self.views.screens[first].over && v != top.view);
                self.views.follow_back(&self.vm, tree, top.view, below);
            } else if !self.views.screens[first].over {
                self.views
                    .follow_back(&self.vm, tree, self.views.screens[first].view, None);
            }
            let mut flipped = false;
            for _ in 0..ROUNDS {
                self.mark(tree);
                for at in first..len {
                    let screen = self.views.screens[at];
                    self.views.coming = if screen.over {
                        if first < at && !self.views.screens[first].over {
                            base_made
                        } else {
                            self.views.view(screen.view).version != u64::MAX
                        }
                    } else {
                        tree.is_made(self.views.view(screen.view).root)
                    };
                    self.redraw(out, tree, screen.view, false);
                    let now_over = self.views.view(screen.view).over;
                    if now_over != screen.over {
                        self.views.screens[at].over = now_over;
                        if now_over {
                            let root =
                                std::mem::replace(&mut self.views.view_mut(screen.view).root, NONE);
                            let _ = tree.remove(root);
                        } else {
                            self.views.view_mut(screen.view).stale = true;
                        }
                        flipped = true;
                    }
                }
                if let Some(toast) = toast {
                    self.views.coming = base_made || tree.is_made(self.views.view(toast).root);
                    self.redraw(out, tree, toast, false);
                }
                self.views.dress_those_again(tree);
                self.views.close_up();
                // A row can have a list of its own, which comes after this one.
                let mut at = 0;
                while at < self.views.lists.len() {
                    self.draw_list(out, tree, at as u32, measure)?;
                    at += 1;
                }
                let mut at = 0;
                while at < self.views.sized.len() {
                    self.draw_sized(out, tree, at as u32, measure)?;
                    at += 1;
                }
                if flipped || self.views.changed.is_empty() {
                    break;
                }
            }
            if self.views.peeks.is_some() && !self.views.screens[top_idx].over {
                let root = self.views.view(self.views.screens[top_idx].view).root;
                let toast_root = toast.map(|it| self.views.view(it).root);
                let kids = tree.kids(WINDOW);
                let place = kids
                    .iter()
                    .position(|it| Some(*it) == toast_root)
                    .unwrap_or(kids.len());
                let at = kids.iter().position(|&it| it == root);
                if at.is_some_and(|at| at + 1 < place) {
                    let _ = tree.insert(WINDOW, place - 1, root);
                }
            }
            if !flipped {
                break;
            }
        }
        if self.views.focused != NONE {
            // It can be gone, or around something else.
            self.views.light(tree);
        }
        self.views.send_trails(tree);
        self.views.send_marks(tree);
        self.views.send_tips(tree);
        self.views.send_carries(tree);
        self.views.send_slips(tree);
        self.resolve_shared(out, tree);
        // What a layout read counts for the sources too, so it's asked before those are looked at.
        self.layout(out, tree, measure)?;
        self.run_scroll_shows(out, tree, measure)?;
        self.keep_in_sight(tree);
        self.paint_canvases(out, tree);
        self.paint_clips(out, tree);
        self.place_beside(out, tree, measure)?;
        self.lift_toast(out, tree, measure)?;
        self.check_first(tree);
        Ok(())
    }

    /// Scrolls an enclosing upright scroll so the whole `in_sight()` part stays above the keyboard while a field in it has the focus.
    fn keep_in_sight(&mut self, tree: &mut Tree) {
        let focused = self.views.focused;
        let keyboard = self
            .views
            .raw_window
            .as_ref()
            .map_or(0, |window| window.keyboard);
        if focused == NONE || keyboard <= 0 || self.views.in_sights.is_empty() {
            self.views.in_sight_seen = None;
            return;
        }
        let mut part = NONE;
        let mut scroll = NONE;
        let mut step = focused;
        while let Some(parent) = tree.parent(step) {
            if self.views.in_sights.iter().any(|&(node, _)| node == step) {
                part = step;
            }
            if tree.scroll_axis(parent) == Some(1) {
                scroll = parent;
                break;
            }
            step = parent;
        }
        if part == NONE || scroll == NONE {
            self.views.in_sight_seen = None;
            return;
        }
        let Some([_, scroll_height]) = tree.size(scroll) else {
            return;
        };
        let Some([_, inside_height]) = tree.scroll_inside(scroll) else {
            return;
        };
        let Some(([_, part_top], [_, part_height])) = tree.in_scroll(part, scroll, &[]) else {
            return;
        };
        let Some(([_, field_top], [_, field_height])) = tree.in_scroll(focused, scroll, &[]) else {
            return;
        };
        let seen = (
            focused,
            part,
            [
                keyboard,
                scroll_height,
                part_top,
                part_height,
                field_top,
                field_height,
            ],
        );
        if self.views.in_sight_seen == Some(seen) {
            return;
        }
        self.views.in_sight_seen = Some(seen);

        let [pad_top, pad_bottom] = tree.scroll_pads_y(scroll);
        let window_height = tree.size(WINDOW).map_or(i32::MAX, |size| size[1]);
        let scroll_y = tree.in_window(scroll).map_or(0, |place| place[1]);
        let above_keyboard = (window_height - keyboard - scroll_y).max(pad_top);
        let band_bottom = (scroll_height - pad_bottom).min(above_keyboard);
        let band_height = (band_bottom - pad_top).max(0);
        let now = tree.scroll_offset(scroll).unwrap_or(0) as i32;
        let visible_top = now + pad_top;
        let visible_bottom = now + band_bottom;
        let part_bottom = part_top + part_height;
        let field_bottom = field_top + field_height;

        let target = if part_height <= band_height {
            if part_bottom > visible_bottom {
                part_bottom - band_bottom
            } else if part_top < visible_top {
                part_top - pad_top
            } else {
                return;
            }
        } else if field_height >= band_height {
            field_top - pad_top
        } else if field_bottom > visible_bottom {
            field_bottom - band_bottom
        } else if field_top < visible_top {
            field_top - pad_top
        } else {
            return;
        };
        let limit = (inside_height - scroll_height).max(0);
        let target = target.clamp(0, limit);
        if target == now {
            return;
        }
        let smooth = !self.views.is_less_motion();
        let _ = tree.scroll_to(scroll, [0, target], smooth);
        if let Some(rows) = self
            .views
            .lists
            .iter_mut()
            .flatten()
            .find(|rows| rows.node == scroll)
            && let Some(list) = rows.list.as_mut()
        {
            list.jump_to(i64::from(target));
        }
    }

    /// Resolves pending `where.show(key, at:)` requests and refines in-flight smooth `list` scrolls as unknown heights become known.
    fn run_scroll_shows(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        let requests = std::mem::take(&mut self.views.scroll_shows);
        // First refine any active smooth `list` seeks whose scroll isn't being superseded by a fresh request.
        for list_idx in 0..self.views.lists.len() {
            let Some(rows) = self.views.lists[list_idx].as_ref() else {
                continue;
            };
            let Some(seek) = rows.seeking.as_ref() else {
                continue;
            };
            if rows.node == NONE || rows.list.is_none() || tree.in_window(rows.node).is_none() {
                if let Some(rows) = self.views.lists[list_idx].as_mut() {
                    rows.seeking = None;
                }
                continue;
            }
            let (node, told, key_slot, key, at, inset, sent_to, refines) = (
                rows.node,
                rows.told,
                rows.key_slot,
                seek.key.clone(),
                seek.at,
                seek.inset,
                seek.sent_to,
                seek.refines,
            );
            let Some(row) = self.find_list_row(tree, list_idx, told, key_slot, &key) else {
                if let Some(rows) = self.views.lists[list_idx].as_mut() {
                    rows.seeking = None;
                }
                continue;
            };
            let sub = self.mark_sub_offset(tree, list_idx, row, &key);
            let (made, exact, list_at, speed, to_xy) = {
                let rows = self.views.lists[list_idx].as_ref().expect("its rows");
                let list = rows.list.as_ref().expect("its list");
                let Some(exact) = list.target_for(tree, row, at, sub, inset) else {
                    continue;
                };
                (
                    list.made().contains(&row),
                    exact,
                    list.at(),
                    list.speed(),
                    list.offset_to_xy(exact),
                )
            };
            let rows = self.views.lists[list_idx].as_mut().expect("its rows");
            if made && (exact - list_at).abs() <= 1 {
                rows.seeking = None;
            } else if (exact - sent_to).abs() > 1 && refines < 8 {
                if let Some(seek) = rows.seeking.as_mut() {
                    seek.row = row;
                    seek.sent_to = exact;
                    seek.refines += 1;
                }
                let _ = tree.scroll_to_way(node, to_xy, ScrollWay::Refine);
            } else if refines >= 8 || (speed == 0 && (list_at - sent_to).abs() <= 1) {
                rows.seeking = None;
            }
        }
        if requests.is_empty() {
            return Ok(());
        }
        let mut rebuilt = false;
        for req in requests {
            let Some(scroll_node) =
                self.resolve_scroll_node(tree, req.view, req.screen, req.scroll)
            else {
                self.warn_scroll(
                    out,
                    "no-scroll",
                    "scroll.show: no scroll or list is attached to this Scrolled",
                );
                continue;
            };
            if req.key.is_empty() {
                self.warn_missing_key(out, &req.key, req.is_private);
                continue;
            }
            let was_made = tree.is_made(scroll_node);
            let smooth = was_made && !self.views.is_less_motion();
            if let Some(list_idx) = self
                .views
                .lists
                .iter()
                .position(|it| it.as_ref().is_some_and(|r| r.node == scroll_node))
            {
                let (told, key_slot) = {
                    let rows = self.views.lists[list_idx].as_ref().expect("its rows");
                    (rows.told, rows.key_slot)
                };
                let Some(row) = self.find_list_row(tree, list_idx, told, key_slot, &req.key) else {
                    self.warn_missing_key(out, &req.key, req.is_private);
                    continue;
                };
                rebuilt |= self.scroll_list_to(
                    out, tree, measure, list_idx, row, &req.key, req.at, req.inset, was_made,
                    smooth,
                )?;
                continue;
            }
            // Plain `scroll` (vertical or sideways): search descendants for `mark: key` (or an unbuilt inner `list` row).
            let mut inner_list_node = None;
            let mut target = self.find_marked_in(tree, scroll_node, &req.key);
            if target.is_none()
                && let Some((inner_idx, row)) =
                    self.find_inner_list_row(tree, scroll_node, &req.key)
            {
                let inner_node = self.views.lists[inner_idx].as_ref().expect("its rows").node;
                let inner_made = tree.is_made(inner_node);
                let inner_smooth = inner_made && !self.views.is_less_motion();
                rebuilt |= self.scroll_list_to(
                    out,
                    tree,
                    measure,
                    inner_idx,
                    row,
                    &req.key,
                    req.at,
                    0.0,
                    inner_made,
                    inner_smooth,
                )?;
                inner_list_node = Some(inner_node);
                target = self.views.lists[inner_idx]
                    .as_ref()
                    .and_then(|r| r.list.as_ref()?.row(row))
                    .or(Some(inner_node));
            }
            let Some(target) = target else {
                self.warn_missing_key(out, &req.key, req.is_private);
                continue;
            };
            // Align any intermediate scroll ancestors between `target` and `scroll_node` first, innermost out.
            let mut mids = Vec::new();
            let mut up = tree.parent(target);
            while let Some(node) = up {
                if node == scroll_node {
                    break;
                }
                if tree.scroll_axis(node).is_some() && Some(node) != inner_list_node {
                    mids.push(node);
                }
                up = tree.parent(node);
            }
            let mut overrides: Vec<(Id, [i32; 2])> = Vec::new();
            for mid in mids {
                if let Some(logical) =
                    self.scroll_node_target(tree, mid, target, req.at, 0.0, &overrides)
                {
                    let mid_way = if tree.is_made(mid) {
                        ScrollWay::Smooth
                    } else {
                        ScrollWay::Jump
                    };
                    let _ = tree.scroll_to_way(mid, logical, mid_way);
                    overrides.push((mid, tree.physical_scroll(mid, logical)));
                }
            }
            if let Some(logical) =
                self.scroll_node_target(tree, scroll_node, target, req.at, req.inset, &overrides)
            {
                let way = if smooth {
                    ScrollWay::Smooth
                } else {
                    ScrollWay::Jump
                };
                let _ = tree.scroll_to_way(scroll_node, logical, way);
            }
        }
        if rebuilt {
            self.views.send_trails(tree);
            self.views.send_marks(tree);
            self.views.send_tips(tree);
            self.views.send_slips(tree);
            self.layout(out, tree, measure)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn scroll_list_to(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
        list_idx: usize,
        row: usize,
        key: &str,
        at: u8,
        inset: f64,
        was_made: bool,
        smooth: bool,
    ) -> Result<bool, Mistake> {
        let scroll_node = self.views.lists[list_idx].as_ref().expect("its rows").node;
        if smooth {
            let sub = self.mark_sub_offset(tree, list_idx, row, key);
            let (made, goal, to_xy) = {
                let rows = self.views.lists[list_idx].as_ref().expect("its rows");
                let Some(list) = rows.list.as_ref() else {
                    return Ok(false);
                };
                let Some(goal) = list.target_for(tree, row, at, sub, inset) else {
                    return Ok(false);
                };
                (list.made().contains(&row), goal, list.offset_to_xy(goal))
            };
            let rows = self.views.lists[list_idx].as_mut().expect("its rows");
            rows.seeking = (!made).then(|| Seek {
                row,
                key: key.to_owned(),
                at,
                inset,
                sent_to: goal,
                refines: 0,
            });
            let _ = tree.scroll_to_way(scroll_node, to_xy, ScrollWay::Smooth);
            return Ok(false);
        }
        if let Some(rows) = self.views.lists[list_idx].as_mut() {
            rows.seeking = None;
        }
        let mut rebuilt = false;
        for _ in 0..4 {
            let sub = self.mark_sub_offset(tree, list_idx, row, key);
            let (done, goal) = {
                let rows = self.views.lists[list_idx].as_ref().expect("its rows");
                let Some(list) = rows.list.as_ref() else {
                    return Ok(rebuilt);
                };
                let Some(goal) = list.target_for(tree, row, at, sub, inset) else {
                    return Ok(rebuilt);
                };
                (
                    list.made().contains(&row) && (goal - list.at()).abs() <= 1,
                    goal,
                )
            };
            if done {
                break;
            }
            if let Some(list) = self.views.lists[list_idx]
                .as_mut()
                .and_then(|r| r.list.as_mut())
            {
                list.jump_to(goal);
            }
            self.draw_list(out, tree, list_idx as u32, measure)?;
            self.layout(out, tree, measure)?;
            rebuilt = true;
        }
        let sub = self.mark_sub_offset(tree, list_idx, row, key);
        let to_xy = {
            let rows = self.views.lists[list_idx].as_mut().expect("its rows");
            let Some(list) = rows.list.as_mut() else {
                return Ok(rebuilt);
            };
            let Some(goal) = list.target_for(tree, row, at, sub, inset) else {
                return Ok(rebuilt);
            };
            list.jump_to(goal);
            list.offset_to_xy(goal)
        };
        let way = if was_made {
            ScrollWay::Smooth
        } else {
            ScrollWay::Jump
        };
        let _ = tree.scroll_to_way(scroll_node, to_xy, way);
        Ok(rebuilt)
    }

    fn resolve_scroll_node(&self, tree: &Tree, view: u32, screen: u64, number: u32) -> Option<Id> {
        let found = if view != NONE
            && self
                .views
                .all
                .get(view as usize)
                .and_then(|it| it.as_ref())
                .is_some()
        {
            self.views.scroll(view, number)
        } else {
            None
        };
        let found = found.or_else(|| {
            let root = if screen != 0 {
                self.views
                    .screens
                    .iter()
                    .find(|it| it.number == screen && it.awake)
                    .map(|it| it.view)
            } else {
                self.views
                    .screens
                    .iter()
                    .rev()
                    .find(|it| it.awake)
                    .map(|it| it.view)
            }?;
            self.views.scroll_in(root, number)
        })?;
        tree.in_window(found).map(|_| found)
    }

    fn find_list_row(
        &self,
        tree: &Tree,
        list_idx: usize,
        told: Held,
        key_slot: i32,
        key: &str,
    ) -> Option<usize> {
        if let Some(row) = self.vm.find_item(told, key_slot, key) {
            return Some(row);
        }
        let rows = self.views.lists[list_idx].as_ref()?;
        let mark_node = self.find_marked_in(tree, rows.node, key)?;
        rows.list.as_ref()?.row_of_node(tree, mark_node)
    }

    fn mark_sub_offset(
        &self,
        tree: &Tree,
        list_idx: usize,
        row: usize,
        key: &str,
    ) -> Option<(i64, i64)> {
        let rows = self.views.lists[list_idx].as_ref()?;
        let list = rows.list.as_ref()?;
        let row_node = list.row(row)?;
        let mark_node = self.find_marked_in(tree, row_node, key)?;
        if mark_node == row_node {
            return None;
        }
        let (pos, size) = tree.in_scroll(mark_node, row_node, &[])?;
        let row_size = tree.size(row_node)?;
        let axis = list.axis();
        let start = if axis == 0 && tree.right_to_left() {
            i64::from(row_size[0] - (pos[0] + size[0]))
        } else {
            i64::from(pos[axis])
        };
        Some((start, i64::from(size[axis])))
    }

    fn find_marked_in(&self, tree: &Tree, root: Id, key: &str) -> Option<Id> {
        if self.views.part_marks.is_empty() {
            return None;
        }
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if node != root && self.views.part_marks.get(&node).is_some_and(|k| k == key) {
                return Some(node);
            }
            for &kid in tree.kids(node).iter().rev() {
                stack.push(kid);
            }
        }
        None
    }

    fn find_inner_list_row(&self, tree: &Tree, outer: Id, key: &str) -> Option<(usize, usize)> {
        let mut stack = vec![outer];
        while let Some(node) = stack.pop() {
            if node != outer
                && let Some(idx) = self
                    .views
                    .lists
                    .iter()
                    .position(|it| it.as_ref().is_some_and(|r| r.node == node))
            {
                let rows = self.views.lists[idx].as_ref().expect("its rows");
                if let Some(row) = self.vm.find_item(rows.told, rows.key_slot, key) {
                    return Some((idx, row));
                }
            }
            for &kid in tree.kids(node).iter().rev() {
                stack.push(kid);
            }
        }
        None
    }

    fn scroll_node_target(
        &self,
        tree: &Tree,
        scroll: Id,
        target: Id,
        at: u8,
        inset: f64,
        overrides: &[(Id, [i32; 2])],
    ) -> Option<[i32; 2]> {
        let axis = tree.scroll_axis(scroll)?;
        let inside = tree.scroll_inside(scroll)?[axis];
        let (pos, size) = tree.in_scroll(target, scroll, overrides)?;
        let (start, len) = if axis == 0 && tree.right_to_left() {
            (i64::from(inside - (pos[0] + size[0])), i64::from(size[0]))
        } else {
            (i64::from(pos[axis]), i64::from(size[axis]))
        };
        let goal = tree.scroll_target(scroll, start, len, at, 0, inset)?;
        let mut to = [0; 2];
        to[axis] = goal.clamp(0, 1 << 29) as i32;
        Some(to)
    }

    fn warn_missing_key(&mut self, out: &mut impl Outside, key: &str, is_private: bool) {
        if !self.views.warn_scroll {
            return;
        }
        let (dedup, text) = if is_private {
            (
                "missing:private".to_owned(),
                "scroll.show: no part found for a private key".to_owned(),
            )
        } else if key.is_empty() {
            (
                "missing:empty".to_owned(),
                "scroll.show: empty key matches no part".to_owned(),
            )
        } else {
            let shown = key.get(2..).unwrap_or(key);
            (
                format!("missing:{key}"),
                format!("scroll.show: no part with mark {shown:?} found"),
            )
        };
        self.warn_scroll(out, &dedup, &text);
    }

    fn warn_scroll(&mut self, out: &mut impl Outside, dedup: &str, text: &str) {
        if self.views.warn_scroll && self.views.warned_scroll.insert(dedup.to_owned()) {
            out.say(Out::Log {
                text: text.to_owned(),
            });
        }
    }

    /// Resolves duplicate `shared` keys per screen in drawing order (including `above` panels and `over` screens):
    /// the first one counts, later ones stay normal parts and log once in dev mode.
    fn resolve_shared(&mut self, out: &mut impl Outside, tree: &mut Tree) {
        if !tree.has_shared() {
            self.views.warned_shared.clear();
            return;
        }
        let toast_root = self.views.toast.map(|it| self.views.view(it.0.view).root);
        let mut seen = std::collections::HashSet::new();
        let mut dups = std::collections::HashSet::new();
        let mut stack: Vec<Id> = tree
            .kids(WINDOW)
            .iter()
            .rev()
            .copied()
            .filter(|&kid| Some(kid) != toast_root)
            .collect();
        while let Some(node) = stack.pop() {
            if let Some((scope, key)) = tree.shared_scope(node).map(|(s, k)| (s, k.to_owned())) {
                let entry = (scope, key);
                if seen.insert(entry.clone()) {
                    tree.set_shared_dup(node, false);
                } else {
                    tree.set_shared_dup(node, true);
                    dups.insert(entry.clone());
                    if self.views.warn_shared && self.views.warned_shared.insert(entry.clone()) {
                        let shown = entry.1.get(2..).unwrap_or(&entry.1);
                        out.say(Out::Log {
                            text: format!(
                                "Two parts on this screen share the key {shown:?}; only the first one counts"
                            ),
                        });
                    }
                }
            }
            for &kid in tree.kids(node).iter().rev() {
                stack.push(kid);
            }
        }
        self.views
            .warned_shared
            .retain(|entry| dups.contains(entry));
    }

    /// Finds the view of each screen that was asked for. In a new version, everything is drawn again, and a screen that isn't there any
    /// more or takes something else is closed. So is one whose answer nobody waits for any more. Says whether one that somebody waits
    /// for was closed.
    pub(in super::super) fn find_screens(&mut self, out: &mut impl Outside) -> bool {
        let newest = self.versions[0].number;
        let other = self.views.dressed.is_some_and(|it| it != newest);
        if other {
            for view in self.views.all.iter_mut().flatten() {
                view.stale = true;
            }
        }
        let had = self.views.screens.len();
        let mut answered = false;
        for at in (0..had).rev() {
            let screen = self.views.screens[at];
            let waits = |t: &Task, call: u64| matches!(t.wait, Wait::Call(n) if n == call);
            let asked = |call: u64| self.tasks.iter().any(|t| waits(t, call));
            if screen.call.is_none_or(asked)
                && let Some((is, over)) = self.found(out, screen, other)
            {
                self.views.screens[at].is = is;
                if let Some(over) = over {
                    self.views.screens[at].over = over;
                }
            } else {
                answered |= screen.call.is_some();
                self.close_screen(out, at, None);
            }
        }
        if let Some((toast, end)) = self.views.toast {
            match self.found(out, toast, other) {
                Some((is, _)) => self.views.toast = Some((Screen { is, ..toast }, end)),
                None => self.end_toast(out),
            }
        }
        if had > 0 && self.views.screens.is_empty() && !self.views.is_still() {
            out.say(Out::Leave);
        }
        answered
    }

    /// Whether the newest version has the view of this screen, and whether a newly found screen opens over the page.
    fn found(
        &mut self,
        out: &mut impl Outside,
        screen: Screen,
        other: bool,
    ) -> Option<(Is, Option<bool>)> {
        let (types, over) = match screen.is {
            Is::Found(_) if !other => return Some((screen.is, None)),
            Is::Found(types) => (types, None),
            Is::Asked(version) => {
                // The version may have stayed only for this.
                self.views.left = true;
                let (types, over) = self.find_screen(out, screen.view, version)?;
                (types, Some(over))
            }
        };
        let start = self.versions[0].start(self.views.view(screen.view).start)?;
        (start.inputs == types).then_some((Is::Found(types), over))
    }

    /// Runs the function of a screen, and gives the types of what its view takes and whether it told `screen.over`.
    fn find_screen(&mut self, out: &mut impl Outside, v: u32, version: u64) -> Option<(u32, bool)> {
        let (call, inputs) = (self.views.view(v).start, self.views.view(v).inputs.clone());
        if !self.run_told(out, version, call, APP, &inputs) || self.views.told.len() == 0 {
            return None;
        }
        let start = self.views.told.to(0);
        let inputs = self.views.told.passed(0).collect();
        let over = self.views.told.len() > 1
            && self.views.means(&self.vm, self.views.told.to(1)) == Means::Over;
        let view = self.views.view_mut(v);
        (view.start, view.inputs, view.over) = (start, inputs, over);
        let version = self.versions.iter().find(|it| it.number == version)?;
        Some((version.start(start)?.inputs, over))
    }

    /// Runs the looks and themes of a new version once.
    fn learn_looks(&mut self, out: &mut impl Outside) {
        let version = self.versions[0].number;
        if self.views.dressed == Some(version) || self.views.screens.is_empty() {
            return;
        }
        let was_dressed = self.views.dressed.is_some();
        self.views.dressed = Some(version);
        self.views.looks.clear();
        self.views.live_paints.clear();
        self.views.free_paints.clear();
        if was_dressed {
            for view in self.views.all.iter_mut().flatten() {
                view.stale = true;
            }
            for canvas in self.views.canvases.iter_mut().flatten() {
                canvas.stale = true;
            }
        }
        for at in 0.. {
            let start = self.vm.name(&format!("look {at}"));
            if self.versions[0].start(start).is_none()
                || !self.run_told(out, version, start, APP, &[])
            {
                break;
            }
            let told = std::mem::take(&mut self.views.told);
            let mut looks = std::mem::take(&mut self.views.looks);
            looks.learn(&told, |effect| match self.views.means(&self.vm, effect) {
                Means::Look(kind) => Some(kind),
                _ => None,
            });
            self.views.looks = looks;
            self.views.told = told;
        }
        let once = self.vm.name("once");
        if self.versions[0].start(once).is_some() && self.run_told(out, version, once, APP, &[]) {
            let told = std::mem::take(&mut self.views.told);
            let mut looks = std::mem::take(&mut self.views.looks);
            looks.learn(&told, |effect| match self.views.means(&self.vm, effect) {
                Means::Look(kind) => Some(kind),
                _ => None,
            });
            self.views.looks = looks;
            self.views.told = told;
        }
        self.views.shaders_dirty = true;
        self.views.told.clear();
        self.find_built();
        self.views.looks.choose();
        self.views.dress = true;
    }

    /// Finds the starts of the views that a theme builds. A view for any type has one for each.
    fn find_built(&mut self) {
        for (theme, view, own) in std::mem::take(&mut self.views.looks.told) {
            self.views.built = true;
            let (view, own) = (format!("view {view}"), format!("view {own}"));
            for start in &self.versions[0].starts {
                let types = self.vm.text(start.name).strip_prefix(&*view);
                let types = types.filter(|it| it.is_empty() || it.starts_with('<'));
                let own = types.map(|types| format!("{own}{types}"));
                if let Some(own) = own {
                    let built = (theme, start.name, self.vm.name(&own));
                    self.views.looks.built.push(built);
                }
            }
        }
    }

    /// Whether the theme that counts for the view in this part builds it in another way than the last one. Then it begins again.
    fn begins_again(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32, at: usize) -> bool {
        let view = self.views.view(v);
        let part = view.parts[at];
        let told = view.tale.to(part.line as usize);
        let child = self.views.view(part.of);
        let start = self.views.looks.builds(child.worn.theme, told);
        let start = start.unwrap_or(told);
        if child.start == start {
            return false;
        }
        if child.version == u64::MAX {
            self.views.view_mut(part.of).start = start;
            return false;
        }
        let (inputs, worn) = (child.inputs.clone(), child.worn);
        self.drop_view(out, part.of);
        self.views.bury_in(tree);
        let new = self.views.add(start, inputs, v, NONE).unwrap_or(NONE);
        if new != NONE {
            self.views.view_mut(new).worn = worn;
        }
        self.views.view_mut(v).parts[at].of = new;
        new != NONE
    }

    /// Runs a start that only tells. What it told is in `told` after this. It takes no part in anything else that goes on.
    pub(in super::super) fn run_told(
        &mut self,
        out: &mut impl Outside,
        version: u64,
        start: u32,
        scope: u64,
        inputs: &[Held],
    ) -> bool {
        self.run_told_with(out, version, start, scope, inputs, Vec::new())
    }

    /// The same, with values from here after those that were kept.
    fn run_told_with(
        &mut self,
        out: &mut impl Outside,
        version: u64,
        start: u32,
        scope: u64,
        inputs: &[Held],
        others: Vec<Value>,
    ) -> bool {
        self.views.told.clear();
        self.views.reads.begin();
        self.views.works.begin();
        let number = self.next;
        if !(self.vm).begin_held(number, version, start, scope, inputs, others) {
            return false;
        }
        let mut task = self.task(Job::Event, version, scope, start);
        let mut used = 0;
        let rest = loop {
            let here = Here {
                scopes: &self.scopes,
                notes: &mut self.notes,
                store: &mut self.store,
                views: &mut self.views,
                sources: None,
                stashed: &[],
                task: Some(&mut task),
                lines: self.lines,
                host: &mut self.host,
                out: Some(out),
            };
            match self.vm.run(number, &mut used, &mut Drawing(here)) {
                // The place of a source for its inputs. The check lets nothing else open here.
                Left::Open { parent, kind, key } => {
                    if let Err(end) = self.open(out, number, parent, kind, key) {
                        break end;
                    }
                }
                rest => break rest,
            }
        };
        if rest == Left::Done {
            self.notes.settle(task.notes);
            self.vm.free(number);
            if let Some(store) = &mut self.store {
                store.begin(&self.vm);
            }
            return true;
        }
        self.views.told.clear();
        // Nobody can wait for a view, so it doesn't build when it pauses.
        let bug = rest == Left::Bug;
        self.views.still_failed();
        self.end(out, task, if bug { End::Bug } else { End::Stopped });
        false
    }

    /// The scope that a view runs in. The first time, that opens the one for its own state.
    fn scope_of(&mut self, out: &mut impl Outside, v: u32) -> Option<u64> {
        let view = self.views.view(v);
        let had = view.scope;
        let start = *self.versions[0].start(view.start)?;
        if start.kind == 0 {
            return Some(APP);
        }
        let kinds = &self.versions[0].kinds;
        let kind = *kinds.iter().find(|it| it.kind == start.kind)?;
        let own = self.vm.text(start.name).strip_prefix("view ") == Some(self.vm.text(kind.name));
        if !own {
            return self.scope_for(kind.kind);
        }
        // The one that it had is closed when a version between had no state here.
        if let Some(scope) = had.filter(|&it| self.scopes.is_open(it)) {
            return Some(scope);
        }
        let parent = self.scope_for(kind.parent)?;
        let scope = self.add_scope(out, parent, kind.kind, 0)?;
        self.views.view_mut(v).scope = Some(scope);
        Some(scope)
    }

    /// The open scope of this kind, such as that of the account.
    fn scope_for(&self, kind: u32) -> Option<u64> {
        if kind == 0 {
            return Some(APP);
        }
        let kinds = &self.versions[0].kinds;
        let parent = kinds.iter().find(|it| it.kind == kind)?.parent;
        let scope = self.scopes.current(self.scope_for(parent)?, kind)?;
        Some(scope.number)
    }

    /// Draws a view again when it has to be, and those inside it. `placed` says that whoever called puts its nodes in their place.
    fn redraw(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32, placed: bool) {
        let stale = self.views.view(v).stale;
        let wore = self.views.wearing > 0;
        if stale {
            self.run_view(out, tree, v);
            self.views.dress(tree, v);
        }
        let mut pager: Option<Pager> = None;
        for at in 0..self.views.view(v).parts.len() {
            let part = self.views.view(v).parts[at];
            if part.means == Means::Pages {
                // Whoever calls it can give it a height, or take that away, without another word to the pager.
                let tall = self.views.has_height(tree, v, at);
                let was = tree
                    .values(part.node)
                    .map(|it| !matches!(it.size[1], layout::Size::Fit | layout::Size::Least));
                if was.is_some_and(|it| it != tall) {
                    self.views.dress(tree, v);
                }
                let pages = self.views.view(v).pages(at);
                pager = Some(Pager {
                    near: self.views.pages_near(tree, part.node, pages),
                    end: part.end as usize,
                    page: None,
                    next: at + 1,
                });
                continue;
            }
            pager = pager.filter(|it| at < it.end);
            if let Some(pager) = &mut pager
                && at >= pager.next
                && !matches!(part.means, Means::Loop | Means::Item)
            {
                pager.page = Some(pager.page.map_or(0, |it| it + 1));
                pager.next = part.end as usize;
            }
            if part.of == NONE {
                continue;
            }
            if part.means == Means::View {
                if pager.is_some_and(|it| it.is_far()) {
                    self.send_away(tree, part.of);
                    continue;
                }
                // It was there all along, as a row that is scrolled into sight.
                if std::mem::take(&mut self.views.view_mut(part.of).away) {
                    let coming = std::mem::replace(&mut self.views.coming, false);
                    let around = std::mem::replace(&mut self.views.in_old_row, true);
                    let _ = self.views.built && self.begins_again(out, tree, v, at);
                    let of = self.views.view(v).parts[at].of;
                    if of != NONE {
                        self.redraw(out, tree, of, stale);
                    }
                    self.views.in_old_row = around;
                    self.views.coming = coming;
                    continue;
                }
                let again = self.views.built && self.begins_again(out, tree, v, at);
                let of = self.views.view(v).parts[at].of;
                if of != NONE {
                    // It was there before, so it doesn't come in.
                    let coming = self.views.coming;
                    self.views.coming &= !again;
                    self.redraw(out, tree, of, stale);
                    self.views.coming = coming;
                }
            } else if part.means == Means::List {
                for row in 0..self.views.rows(part.of).len() {
                    if self.views.rows(part.of).is_made(row) {
                        self.redraw(out, tree, self.views.rows(part.of).view(row), false);
                    }
                }
            } else if part.means == Means::Sized
                && let Some(one) = self.views.sized[part.of as usize].as_ref()
                && one.view != NONE
                && one.node != NONE
                // After a sleep the box is a new one, and `draw_sized` puts the body in as soon as its size is known.
                && self.views.view(one.view).root == one.node
            {
                let child = one.view;
                self.redraw(out, tree, child, false);
            }
        }
        if stale {
            self.views.put_parts(tree, v);
            if !placed {
                self.views.put_view(tree, v);
            }
            self.hear_parts(tree, v);
            self.hear_inside(tree, v, true);
            if wore || self.views.wearing > 0 {
                let around = self.views.around(v);
                self.views.dress_again.push(around);
            }
        }
    }

    /// The page of a pager is too far away to be seen. Its state stays, and so do the places of its scrolls.
    fn send_away(&mut self, tree: &mut Tree, v: u32) {
        if self.views.view(v).away {
            return;
        }
        self.views.remember_scrolls(tree, v);
        self.views.sleep(tree, v);
        self.views.view_mut(v).away = true;
    }

    /// The behaviours that stand in parts of this view listen again, because those can be off or on now.
    fn hear_inside(&mut self, tree: &mut Tree, v: u32, all: bool) {
        let mut at = 0;
        while let Some(&part) = self.views.view(v).parts.get(at) {
            // Of a view inside this one, only what isn't in a part of its own.
            let step_in = all || matches!(part.means, Means::Loop | Means::Item);
            at = if step_in { at + 1 } else { part.end as usize };
            if part.means != Means::View || part.of == NONE {
                continue;
            }
            let mut inside = 0;
            let parts = &self.views.view(part.of).parts;
            while let Some(one) = parts.get(inside) {
                if matches!(
                    one.means,
                    Means::Tap
                        | Means::TapAt
                        | Means::Touch
                        | Means::TapTwice
                        | Means::Hold
                        | Means::Carry
                        | Means::Takes
                        | Means::Strokes
                        | Means::Drag
                        | Means::Action
                ) {
                    self.hear_parts(tree, part.of);
                    break;
                }
                inside = if matches!(one.means, Means::Loop | Means::Item) {
                    inside + 1
                } else {
                    one.end as usize
                };
            }
            self.hear_inside(tree, part.of, false);
        }
    }

    /// Which nodes react to something because of this view.
    fn hear_parts(&mut self, tree: &mut Tree, v: u32) {
        let views = &mut self.views;
        let of_view = views.hears.iter().filter(|it| it.1 == v);
        let mut was = std::mem::take(&mut views.was);
        was.extend(of_view.map(|it| it.0));
        views.hears.retain(|it| it.1 != v);
        let of_view = views.says.iter().filter(|it| it.1 == v);
        let mut said = std::mem::take(&mut views.said);
        said.extend(of_view.map(|it| it.0));
        views.says.retain(|it| it.1 != v);
        views.tips.retain(|it| it.1 != v);
        views.carries.retain(|it| it.1 != v);
        views.in_sights.retain(|it| it.1 != v);
        views.slips.retain(|it| it.1 != v);
        for at in 0..views.view(v).parts.len() {
            let part = views.view(v).parts[at];
            let node = match part.means {
                Means::Button | Means::Input | Means::Above => part.node,
                Means::Tap
                | Means::TapAt
                | Means::Touch
                | Means::TapTwice
                | Means::Hold
                | Means::Takes
                | Means::Strokes
                | Means::Drag
                | Means::Swipe
                | Means::Says
                | Means::Action => views.tapped(v, at),
                Means::Carry => {
                    let node = views.tapped(v, at);
                    if !views.is_off(v, at) {
                        views.carries.push((node, v, part.line));
                    }
                    continue;
                }
                Means::Link => {
                    let node = if part.node == NONE {
                        views.tapped(v, at)
                    } else {
                        part.node
                    };
                    if !views.is_off(v, at) {
                        views.hears.push((node, v, part.line));
                    }
                    continue;
                }
                Means::Tip => {
                    let node = views.tapped(v, at);
                    views.tips.push((node, v, part.line));
                    continue;
                }
                Means::InSight => {
                    let node = views.tapped(v, at);
                    if node != NONE {
                        views.in_sights.push((node, v));
                    }
                    continue;
                }
                Means::Slip => {
                    let node = views.tapped(v, at);
                    views.slips.push((node, v, part.line));
                    continue;
                }
                Means::Pages => {
                    // It hears nothing while it moves, only where it comes to rest.
                    views.hears.push((part.node, v, part.line));
                    continue;
                }
                Means::Zoom => {
                    // It hears only where the fingers leave it.
                    views.hears.push((part.node, v, part.line));
                    continue;
                }
                _ => continue,
            };
            if part.means == Means::Says {
                let says = views.said(v, part.line);
                if node != NONE && tree.say(node, says).is_ok() {
                    views.says.push((node, v));
                }
                continue;
            }
            if matches!(
                part.means,
                Means::Button
                    | Means::Tap
                    | Means::TapAt
                    | Means::Touch
                    | Means::TapTwice
                    | Means::Hold
                    | Means::Takes
                    | Means::Strokes
                    | Means::Drag
                    | Means::Action
            ) && views.is_off(v, at)
            {
                continue;
            }
            if part.means == Means::Drag && node != NONE {
                let raw_stops = views.rest_stops(v, part.line);
                let has_parts = raw_stops.iter().any(|it| it.0);
                let unit = tree.unit();
                let (tick, settle) = views.rest_options(tree, v, part.line);
                let old = tree.rest(node);
                // Drawn again, it stays where the finger has brought it, unless the script says another place than before.
                let mut at = old.map_or(0, |it| it.at);
                let mut want_pixels: Option<f32> = None;
                let told_key = if has_parts {
                    views
                        .want_place(v, part.line)
                        .map(|target| (target.to_bits() as i64, target))
                } else {
                    views
                        .wants_in(tree, node, v, part.line)
                        .map(|index| (index as i64, index as f64))
                };
                let told = views.paged.iter_mut().find(|it| it.0 == node);
                let other = told_key.map(|it| it.0) != told.as_ref().map(|it| it.1);
                if let Some((key, value)) = told_key.filter(|_| other) {
                    if has_parts {
                        want_pixels = Some(value as f32 * unit);
                    } else {
                        at = usize::try_from(key).unwrap_or(0);
                    }
                    match told {
                        Some(told) => told.1 = key,
                        None => views.paged.push((node, key)),
                    }
                } else if told_key.is_none() {
                    views.paged.retain(|it| it.0 != node);
                }
                let at = at.min(raw_stops.len().saturating_sub(1));
                let places = if has_parts {
                    let stops: Vec<(bool, f32)> = raw_stops
                        .iter()
                        .map(|&(is_part, value)| {
                            let scaled = if is_part {
                                value as f32
                            } else {
                                value as f32 * unit
                            };
                            (is_part, scaled)
                        })
                        .collect();
                    Places::Stops {
                        stops,
                        want: want_pixels,
                    }
                } else {
                    Places::At(raw_stops.iter().map(|it| it.1 as f32 * unit).collect())
                };
                let same_places = match (old.map(|it| &it.places), &places) {
                    (Some(Places::At(a)), Places::At(b)) => a == b,
                    (
                        Some(Places::Stops { stops: a, .. }),
                        Places::Stops {
                            stops: b,
                            want: None,
                        },
                    ) => a == b,
                    _ => false,
                };
                let same = same_places
                    && old.is_some_and(|it| it.at == at && it.tick == tick && it.settle == settle);
                if !same && !(raw_stops.is_empty() && old.is_none()) {
                    let rest = Rest {
                        places,
                        settle,
                        tick,
                        at,
                    };
                    let _ = tree.set_places(node, (!raw_stops.is_empty()).then_some(rest));
                }
            }
            if part.means == Means::Swipe && node != NONE {
                let follow = Follow {
                    what: Changes::Down,
                    along: Along::FingerDown(node),
                    again: false,
                    points: Vec::new(),
                };
                let _ = tree.set_follows(node, vec![follow]);
                if tree.rest(node).is_none() {
                    let _ = tree.set_places(node, Some(AWAY));
                }
            }
            // The window itself takes none.
            if node == NONE {
                continue;
            }
            views.hears.push((node, v, part.line));
            if tree.set_hears(node, views.bits(node)).is_err() {
                // What scrolls or is only a text takes no taps, and neither does the window.
                views.hears.pop();
            } else if part.means == Means::Input {
                views.hears.push((tree.kids(node)[0], v, part.line));
            }
        }
        views.sort_hears(v);
        let mut at = 0;
        while let Some(&(node, of, line)) = views.hears.get(at) {
            if of == v && matches!(views.means_of(v, line), Means::Action | Means::TapTwice) {
                let _ = tree.set_offers(node, views.offers(node));
            }
            at += 1;
        }
        for node in was.drain(..) {
            // Another view can still listen to the same part.
            let _ = tree.set_hears(node, views.bits(node));
            let _ = tree.set_offers(node, views.offers(node));
        }
        for node in said.drain(..) {
            if !views.says.iter().any(|it| it.0 == node) {
                let _ = tree.set_says(node, None);
            }
        }
        (views.was, views.said) = (was, said);
    }

    /// Runs a view, and changes its parts. After a bug it's empty.
    fn run_view(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32) {
        self.views.drawn += 1;
        let version = self.versions[0].number;
        let view = self.views.view_mut(v);
        let (start, new) = (view.start, view.version == u64::MAX);
        let other = !new && view.version != version;
        (view.stale, view.version) = (false, version);
        if let Some(watch) = &mut self.views.watch {
            // The first reason is enough, and none of them is one for the next time.
            let marked = watch.marked.iter().find(|it| it.0 == v).map(|it| it.1);
            watch.marked.retain(|it| it.0 != v);
            let why = if new {
                Why::New
            } else {
                marked.unwrap_or(Why::Again)
            };
            watch.drawn.push((start, why));
        }
        if other {
            self.lose_kept(v);
        }
        self.views.drawing = v;
        let scope = self.scope_of(out, v);
        // The view keeps its own, because the task forgets those that it doesn't need any more.
        let mut inputs = std::mem::take(&mut self.views.passed);
        inputs.clear();
        inputs.extend(&self.views.view(v).inputs);
        let start = self.views.view(v).start;
        // The new ones take the place of those that it told before.
        let others = self.views.lines - self.views.view(v).tale.len();
        self.views.room = MOST_LINES - others;
        let values = self.views.view(v).values.clone();
        let good = scope
            .is_some_and(|scope| self.run_told_with(out, version, start, scope, &inputs, values));
        self.views.room = MOST_LINES;
        self.views.passed = inputs;
        self.views.drawing = NONE;
        if good {
            self.keep_answers(v);
        } else {
            self.views.told.clear();
            self.views.still_failed();
        }
        let mut reads = std::mem::take(&mut self.views.view_mut(v).reads);
        self.views.reads.end(&mut reads);
        self.views.view_mut(v).reads = reads;
        self.compare(out, tree, v);
    }

    /// Goes through the new parts and the old ones side by side. The same site is the same part.
    fn compare(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32) {
        let mut fresh = std::mem::take(&mut self.views.fresh);
        let old = std::mem::take(&mut self.views.view_mut(v).parts);
        let mut open = std::mem::take(&mut self.views.open);
        let mut gone = std::mem::take(&mut self.views.gone);
        let mut over = false;
        let mut next_private = false;
        open.push(Open {
            holder: NONE,
            from: 0,
            to: old.len() as u32,
            by_key: None,
        });
        for line in 0..self.views.told.len() as u32 {
            let to = self.views.told.to(line as usize);
            let means = self.views.means(&self.vm, to);
            let at = fresh.len() as u32;
            match means {
                Means::Private => {
                    next_private = true;
                    continue;
                }
                Means::End => {
                    next_private = false;
                    if open.len() > 1 {
                        let closed = open.pop().expect("more than one");
                        let holder: &mut Part = &mut fresh[closed.holder as usize];
                        holder.end = at;
                        close_open(closed, &old, &mut gone);
                    }
                    continue;
                }
                Means::Over => {
                    over = true;
                    continue;
                }
                Means::Look(_)
                | Means::Theme
                | Means::Go
                | Means::Open
                | Means::Ask
                | Means::Back
                | Means::Toast
                | Means::Still
                | Means::Capture
                | Means::ScrollShow
                | Means::SlipShow
                | Means::DisplaySize
                | Means::Nothing => continue,
                _ => {}
            }
            let tale = &self.views.view(v).tale;
            let top = open.last_mut().expect("the first one stays");
            let in_loop = top.holder != NONE && fresh[top.holder as usize].means == Means::Loop;
            let (site, matched) = if means == Means::Item && in_loop {
                let key = item_key(&self.views.told, line as usize);
                let found = if let Some(map) = &mut top.by_key {
                    map.get_mut(&key).and_then(Vec::pop)
                } else if top.from < top.to
                    && old[top.from as usize].means == Means::Item
                    && old[top.from as usize].site == key
                {
                    let was = top.from;
                    top.from = old[was as usize].end;
                    Some(was)
                } else if top.from < top.to {
                    // First mismatch: index remaining old items in reverse so `pop` keeps order.
                    let mut items = Vec::new();
                    let mut cursor = top.from;
                    while cursor < top.to {
                        let p = old[cursor as usize];
                        if p.means == Means::Item {
                            items.push((p.site, cursor));
                        } else {
                            gone.push((cursor, p.end));
                        }
                        cursor = p.end;
                    }
                    top.from = top.to;
                    let mut map: std::collections::HashMap<i64, Vec<u32>> =
                        std::collections::HashMap::with_capacity(items.len());
                    for (k, cursor) in items.into_iter().rev() {
                        map.entry(k).or_default().push(cursor);
                    }
                    let found = map.get_mut(&key).and_then(Vec::pop);
                    top.by_key = Some(map);
                    found
                } else {
                    None
                };
                (key, found.map(|was| (was, old[was as usize])))
            } else {
                let site = if means == Means::Item {
                    item_key(&self.views.told, line as usize)
                } else {
                    self.views.told.site(line as usize)
                };
                let mut was = top.from;
                while was < top.to {
                    let part = old[was as usize];
                    if part.site == site && tale.to(part.line as usize) == to {
                        break;
                    }
                    was = part.end;
                }
                let found = (was < top.to).then(|| {
                    let part = old[was as usize];
                    gone.push((top.from, was));
                    top.from = part.end;
                    (was, part)
                });
                (site, found)
            };
            let before = matched.map(|it| it.1);
            let inside = matched.map_or((0, 0), |(was, part)| (was + 1, part.end));
            let mut part = Part {
                site,
                line,
                means,
                end: at + 1,
                node: before.map_or(NONE, |it| it.node),
                of: before.map_or(NONE, |it| it.of),
            };
            // The pieces of a paragraph are one text, even when told inside a keyed `for`.
            let is_piece = matches!(
                means,
                Means::Text | Means::Link | Means::Icon | Means::Image
            ) && open
                .iter()
                .rev()
                .find(|it| {
                    it.holder != NONE
                        && !matches!(fresh[it.holder as usize].means, Means::Loop | Means::Item)
                })
                .is_some_and(|it| fresh[it.holder as usize].means == Means::Paragraph);
            if part.node == NONE && !is_piece {
                part.node = self.views.node(tree, means);
                if part.of != NONE
                    && let Some(old) = before
                {
                    let was = old.line as usize;
                    let now = line as usize;
                    match means {
                        Means::Holder(layout::Kind::Scroll { .. }) => {
                            let across = self.views.told.is_true(now, told::scroll::ACROSS);
                            if tale.is_true(was, told::scroll::ACROSS) == across {
                                let mut to = [0; 2];
                                to[usize::from(!across)] = part.of as i32;
                                tree.scroll_to(part.node, to, false).expect("new scroll");
                            }
                            part.of = NONE;
                        }
                        Means::Pages => {
                            let at = |tale: &Tale, line| tale.int(line, told::pages::AT);
                            if at(tale, was) != at(&self.views.told, now) {
                                part.of = NONE;
                            }
                        }
                        _ => {}
                    }
                }
                if means == Means::Counting {
                    // Only a new one can begin at its `from`.
                    let old = before.is_some() || self.views.in_old_row;
                    part.of = if old { tree::RESTS } else { NONE };
                }
                if self.views.coming {
                    let _ = tree.comes(part.node);
                }
            }
            let focuses =
                |tale: &Tale, line: u32| tale.is_true(line as usize, told::input::AUTOFOCUS);
            if means == Means::Input
                && focuses(&self.views.told, line)
                && !before.is_some_and(|it| focuses(tale, it.line))
            {
                let field = tree.kids(part.node)[0];
                tree.set_focus(field).expect("it was just made");
            }
            if means == Means::View {
                self.told_view(v, &mut part, to);
            }
            let part_private = std::mem::take(&mut next_private);
            if means == Means::Paragraph && part.node != NONE {
                if part_private {
                    self.views.private_direct.insert(part.node);
                } else {
                    self.views.private_direct.remove(&part.node);
                }
            } else if is_piece {
                if part_private
                    && let Some(holder) = open.iter().rev().find(|it| {
                        it.holder != NONE && fresh[it.holder as usize].means == Means::Paragraph
                    })
                {
                    let paragraph_node = fresh[holder.holder as usize].node;
                    if paragraph_node != NONE {
                        self.views.private_direct.insert(paragraph_node);
                    }
                }
            } else if part.node != NONE {
                if part_private {
                    self.views.private_direct.insert(part.node);
                } else {
                    self.views.private_direct.remove(&part.node);
                }
            }
            if means == Means::View && part.of != NONE {
                let was_private = self.views.private_views.contains(&part.of);
                if part_private {
                    self.views.private_views.insert(part.of);
                } else {
                    self.views.private_views.remove(&part.of);
                }
                if was_private != part_private {
                    self.views.dress_again.push(part.of);
                }
            }
            if means == Means::Wears && before.is_none() {
                self.views.wearing += 1;
            }
            fresh.push(part);
            if means.holds() {
                open.push(Open {
                    holder: at,
                    from: inside.0,
                    to: inside.1,
                    by_key: None,
                });
            }
        }
        for closed in open.drain(..) {
            if closed.holder != NONE {
                fresh[closed.holder as usize].end = fresh.len() as u32;
            }
            close_open(closed, &old, &mut gone);
        }
        let mut nodes = std::mem::take(&mut self.views.kids);
        for (from, to) in gone.drain(..) {
            let mut around = from;
            for at in from..to {
                let part = old[at as usize];
                self.drop_inside(out, part);
                self.views.bury_in(tree);
                let _ = tree.goes(part.node);
                // What is inside another one that is gone goes with it, except what lies over the screen.
                if at >= around || part.means == Means::Above {
                    nodes.push(part.node);
                }
                if at >= around && part.node != NONE {
                    around = part.end;
                }
            }
            // The last one first, which is quick for thousands.
            for node in nodes.drain(..).rev() {
                self.views.part_marks.remove(&node);
                let _ = tree.remove(node);
            }
        }
        self.views.kids = nodes;
        (self.views.open, self.views.gone) = (open, gone);
        let mut told = std::mem::take(&mut self.views.told);
        let view = self.views.view_mut(v);
        std::mem::swap(&mut told, &mut view.tale);
        view.parts = fresh;
        view.over = over;
        self.views.lines += self.views.view(v).tale.len();
        self.views.lines -= told.len();
        told.clear();
        self.views.told = told;
        self.views.fresh = old;
        self.views.fresh.clear();
        for at in 0..self.views.view(v).parts.len() {
            match self.views.view(v).parts[at].means {
                Means::List => self.told_list(out, tree, v, at),
                Means::Sized => self.told_sized(v, at),
                Means::On(when) => self.views.told_on(v, at, when, self.sources.now),
                Means::Phone | Means::PhoneHolder => self.told_phone(out, tree, v, at),
                Means::Arranged => self.told_arranged(tree, v, at),
                Means::Canvas => self.told_canvas(v, at),
                Means::Labels => self.told_labels(tree, v, at),
                Means::Clipped => self.told_clipped(v, at),
                _ => {}
            }
        }
    }

    /// The view that a part stands for gets its inputs. When they say the same as before, it isn't drawn.
    fn told_view(&mut self, v: u32, part: &mut Part, start: u32) {
        let line = part.line as usize;
        if part.of == NONE {
            let inputs = self.views.told.passed(line).collect();
            part.of = self.views.add(start, inputs, v, NONE).unwrap_or(NONE);
            return;
        }
        let views = &mut self.views;
        let child = views.all[part.of as usize].as_mut();
        let child = child.expect("its parent knows it");
        // In a new version it may take more or fewer.
        let same = child.inputs.len() == views.told.passed(line).count()
            && (child.inputs.iter().zip(views.told.passed(line)))
                .all(|(&old, new)| self.vm.alike(old, new));
        if !same {
            child.inputs.clear();
            child.inputs.extend(views.told.passed(line));
            child.stale = true;
            if let Some(watch) = &mut views.watch {
                watch.marked.push((part.of, Why::Inputs));
            }
            self.let_go_of_inputs(part.of);
        }
    }

    /// A list was told, maybe with other items.
    fn told_list(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let tale = &self.views.view(v).tale;
        let line = part.line as usize;
        let (Some(told), Some(function)) = (
            tale.held(line, told::list::ITEMS),
            tale.held(line, told::list::ROW),
        ) else {
            return;
        };
        let new = part.of == NONE;
        if new {
            let start = tale.start(line, told::list::START).unwrap_or(0);
            let worn = self.views.view(v).worn;
            let rows = Rows::new(v, part.node, start, function, told, worn);
            self.views.lists.push(Some(rows));
            self.views.view_mut(v).parts[at].of = self.views.lists.len() as u32 - 1;
        }
        let of = self.views.view(v).parts[at].of;
        let rows = self.views.lists[of as usize].as_mut().expect("its rows");
        rows.put_in(part.node);
        let tale = &self.views.all[v as usize].as_ref().expect("it's there");
        rows.stays.clear();
        let stays = tale.tale.nums(line, told::list::STAYS);
        rows.stays.extend(stays.map(|row| row as usize));
        // They are in order, unless the module is a bad one.
        rows.stays.sort_unstable();
        rows.stays.dedup();
        rows.key_slot = tale.tale.int(line, told::list::KEY) as i32;
        let other = !self.vm.alike(rows.function, function);
        if other {
            rows.function = function;
        }
        let (mut gone, mut asleep) = (Vec::new(), Vec::new());
        if new || rows.told != told {
            rows.told = told;
            let (mut items, mut keys) = (Vec::new(), Vec::new());
            self.vm.items(told, &mut |item, key| {
                items.push(item);
                keys.push(key);
            });
            rows.change(tree, items, keys, &mut gone, &mut asleep);
            if !self.views.coming {
                rows.came.clear();
            }
        }
        for view in gone {
            self.drop_view(out, view);
            self.views.bury_in(tree);
        }
        for view in asleep {
            self.views.sleep(tree, view);
        }
        for row in 0..self.views.rows(of).len() {
            let rows = self.views.rows(of);
            let (view, item) = (rows.view(row), rows.item(row));
            if view == NONE {
                continue;
            }
            let function = rows.function;
            let had = self.views.view(view).inputs[1];
            let same = !other && self.vm.alike(had, item);
            let v = view;
            let view = self.views.view_mut(v);
            if !same {
                view.inputs[0] = function;
                view.stale = true;
            }
            // Also when it says the same, because the list doesn't have the old one any more.
            view.inputs[1] = item;
            if let Some(watch) = self.views.watch.as_mut().filter(|_| !same) {
                watch.marked.push((v, Why::Inputs));
            }
        }
    }

    /// A native view was told. It gets its values as bytes, and a number for each function.
    fn told_phone(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let (line, mut of) = (part.line as usize, part.of);
        if of == NONE {
            let new = Native {
                node: part.node,
                view: v,
                functions: Vec::new(),
            };
            of = put(&mut self.views.natives, &mut self.views.free_natives, new);
            self.views.view_mut(v).parts[at].of = of;
        }
        let native = self.views.natives[of as usize]
            .as_mut()
            .expect("its part knows it");
        native.node = part.node;
        let functions = &mut native.functions;
        let view = self.views.all[v as usize].as_ref();
        let tale = &view.expect("a view that is there").tale;
        let (mut data, mut reads, mut good) = (Vec::new(), Vec::new(), true);
        // Each value comes with the start that calls it when it's a function, and what is private in what that gets.
        let mut inputs = tale.inputs(line, VALUES).peekable();
        let count = tale.inputs(line, VALUES).last();
        let count = count.map_or(0, |it| (it.0 - VALUES) / EACH_VALUE + 1);
        values::put_count(&mut data, count.into());
        let mut which = 0;
        for first in (0..count).map(|it| VALUES + it * EACH_VALUE) {
            let mut value = [Told::Nil; EACH_VALUE as usize];
            while let Some((at, told)) = inputs.next_if(|it| it.0 < first + EACH_VALUE) {
                value[usize::from(at - first)] = told;
            }
            let value = match value {
                [Told::Held(held), Told::Start(start), private] => {
                    let old = functions.get(which);
                    let (same, task) = old.map_or((None, 0), |it| {
                        let same = self.vm.alike(it.held, held);
                        (same.then_some(it.number), it.task)
                    });
                    let number = same.unwrap_or_else(|| {
                        self.views.functions += 1;
                        self.views.functions
                    });
                    let private = match private {
                        Told::Text(marks) => marks.to_owned(),
                        _ => String::new(),
                    };
                    let new = Function {
                        number,
                        held,
                        start,
                        private,
                        task,
                    };
                    match functions.get_mut(which) {
                        Some(old) => *old = new,
                        None => functions.push(new),
                    }
                    which += 1;
                    Value::Int(number)
                }
                [Told::Held(held), ..] => {
                    let copy = self.vm.copied(held, &mut |cell| reads.push(cell));
                    good &= copy.is_some();
                    copy.unwrap_or(Value::Nil)
                }
                [Told::Int(value), ..] => Value::Int(value),
                [Told::Num(value), ..] => Value::Num(value),
                [Told::Bool(value), ..] => Value::Bool(value),
                [Told::Text(text), ..] => Value::Text(text.into()),
                [Told::Nil | Told::Start(_) | Told::Nums(_), ..] => Value::Nil,
            };
            values::put(&mut data, &value);
        }
        drop(inputs);
        functions.truncate(which);
        let content = Content::Phone {
            name: tale.text(line, told::phone::CLASS).to_owned(),
            data,
        };
        if good {
            let good = tree.set_content(part.node, content);
            good.expect("it's a native view");
        } else {
            out.say(Out::Refused);
        }
        if !reads.is_empty() {
            // It has to be drawn again when one of these changes, although the script never looked at it.
            let view = self.views.view_mut(v);
            reads.append(&mut view.reads);
            keep_reads(&mut reads, &mut view.reads);
        }
    }

    /// An `arranged` was told. When its functions say the same as before, nobody asks them.
    fn told_arranged(&mut self, tree: &mut Tree, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let (line, version) = (part.line as usize, self.versions[0].number);
        let tale = &self.views.view(v).tale;
        let (Some(across), Some(down)) = (
            tale.held(line, told::arranged::ACROSS),
            tale.held(line, told::arranged::DOWN),
        ) else {
            return;
        };
        let new = Arranged {
            node: part.node,
            view: v,
            functions: [across, down],
            start: tale.start(line, told::arranged::START).unwrap_or(0),
            version,
            reads: Vec::new(),
        };
        if part.of == NONE {
            let of = put(&mut self.views.arranged, &mut self.views.free_arranged, new);
            self.views.view_mut(v).parts[at].of = of;
            return;
        }
        let old = self.views.arranged[part.of as usize].as_mut();
        let old = old.expect("its part knows it");
        let mut pairs = old.functions.iter().zip(&new.functions);
        let same = old.node == new.node
            && old.version == version
            && pairs.all(|(&old, &new)| self.vm.alike(old, new));
        if same {
            old.functions = new.functions;
        } else {
            *old = new;
            tree.arrange_again(part.node);
        }
    }

    /// Asks a function of an `arranged` where its parts go. It draws nothing and changes nothing. Nothing after a bug.
    fn arrange(
        &mut self,
        out: &mut impl Outside,
        node: Id,
        down: bool,
        area: Area,
    ) -> Option<Placed> {
        let mut all = self.views.arranged.iter();
        let at = all.position(|it| it.as_ref().is_some_and(|it| it.node == node))?;
        let one = self.views.arranged[at].as_ref()?;
        let (function, start) = (one.functions[usize::from(down)], one.start);
        let (version, view) = (one.version, one.view);
        let parts = area.parts.iter().map(|it| {
            Value::Record(vec![
                Value::Num(it.wants),
                Value::Num(it.least),
                Value::Num(it.word),
                Value::Bool(it.fills),
                Value::Num(it.part),
                Value::Bool(it.bends),
                Value::Num(it.base),
                Value::Num(it.at),
                Value::Num(it.size),
            ])
        });
        let area = Value::Record(vec![
            // A `num?` takes two places.
            Value::Bool(area.room.is_some()),
            Value::Num(area.room.unwrap_or_default()),
            Value::Num(area.gap),
            Value::List(parts.collect()),
        ]);
        self.views.arranges += 1;
        let was = std::mem::replace(&mut self.views.drawing, view);
        let good = self.run_told_with(out, version, start, APP, &[function], vec![area]);
        self.views.drawing = was;
        let mut read = Vec::new();
        self.views.reads.end(&mut read);
        if let Some(one) = &mut self.views.arranged[at] {
            read.append(&mut one.reads);
            keep_reads(&mut read, &mut one.reads);
        }
        let told = if good && self.views.told.len() > 0 {
            self.views.told.held(0, told::placed::PLACED)
        } else {
            None
        };
        self.views.told.clear();
        let Some(Value::Record(placed)) = told.and_then(|it| self.vm.copied(it, &mut |_| {}))
        else {
            return None;
        };
        let [Value::List(parts), Value::Num(size)] = &placed[..] else {
            return None;
        };
        let part = |it: &Value| match it {
            Value::Record(it) => match it[..] {
                [Value::Num(at), Value::Num(size)] => Some([at, size]),
                _ => None,
            },
            _ => None,
        };
        let parts = parts.iter().map(part).collect::<Option<Vec<_>>>()?;
        Some(Placed { parts, size: *size })
    }

    /// A `canvas` was told. When its function says the same as before, it isn't painted again.
    fn told_canvas(&mut self, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let (line, version) = (part.line as usize, self.versions[0].number);
        let tale = &self.views.view(v).tale;
        let Some(function) = tale.held(line, told::canvas::DRAW) else {
            return;
        };
        let start = tale.start(line, told::canvas::START).unwrap_or(0);
        let theme = self.views.view(v).worn.theme;
        if part.of == NONE {
            let new = Canvas {
                node: part.node,
                view: v,
                function,
                start,
                version,
                theme,
                size: [0, 0],
                unit: 0.0,
                right_to_left: false,
                stale: true,
                warned_bad: false,
                reads: Vec::new(),
            };
            let of = put(&mut self.views.canvases, &mut self.views.free_canvases, new);
            self.views.view_mut(v).parts[at].of = of;
            return;
        }
        let old = self.views.canvases[part.of as usize].as_mut();
        let old = old.expect("its part knows it");
        let same = old.node == part.node
            && old.version == version
            && self.vm.alike(old.function, function);
        old.function = function;
        if !same {
            old.node = part.node;
            old.start = start;
            old.version = version;
            old.stale = true;
            old.reads.clear();
        }
    }

    fn told_clipped(&mut self, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let node = self.views.tapped(v, at);
        let (line, version) = (part.line as usize, self.versions[0].number);
        let tale = &self.views.view(v).tale;
        let Some(by) = tale.held(line, told::clipped::BY) else {
            return;
        };
        let to = tale.held(line, told::clipped::TO);
        let start = tale.start(line, told::clipped::START).unwrap_or(0);
        let (at_value, track) = if tale.int(line, told::clipped::AT_CASE) == 1 {
            let mut nums = tale.nums(line, told::clipped::AT_TRACK);
            let parsed = super::super::looks::Track::read(&mut nums).map(|track| {
                let points = if track.points.is_empty() {
                    vec![[0.0, 0.0], [1.0, 1.0]]
                } else {
                    track.points
                };
                let follow = Follow {
                    what: Changes::Outline,
                    along: Along::Time(track.run),
                    again: track.again,
                    points,
                };
                (track.along, follow)
            });
            (0.0f32, parsed)
        } else {
            let given = tale.num(line, told::clipped::AT_NUM) as f32;
            let clamped = if given.is_finite() {
                given.clamp(0.0, 1.0)
            } else {
                0.0
            };
            (clamped, None)
        };
        if part.of == NONE {
            let new = clipped::Clipped {
                node,
                view: v,
                by,
                to,
                start,
                version,
                at: at_value,
                track,
                size: [0, 0],
                unit: 0.0,
                right_to_left: false,
                stale: true,
                reads: Vec::new(),
            };
            let of = put(&mut self.views.clips, &mut self.views.free_clips, new);
            self.views.view_mut(v).parts[at].of = of;
            return;
        }
        let (old_node, old_version, old_by, old_to, old_at) = {
            let one = self.views.clips[part.of as usize]
                .as_ref()
                .expect("its part knows it");
            (one.node, one.version, one.by, one.to, one.at)
        };
        let same_to = match (old_to, to) {
            (None, None) => true,
            (Some(a), Some(b)) => self.vm.alike(a, b),
            _ => false,
        };
        let same = old_node == node
            && old_version == version
            && old_at == at_value
            && self.vm.alike(old_by, by)
            && same_to;
        let one = self.views.clips[part.of as usize]
            .as_mut()
            .expect("its part knows it");
        one.node = node;
        one.by = by;
        one.to = to;
        one.at = at_value;
        one.track = track;
        if !same {
            one.start = start;
            one.version = version;
            one.stale = true;
            one.reads.clear();
        }
    }

    /// A `labels` was told. When its function says the same as before, nobody asks it again.
    fn told_labels(&mut self, tree: &mut Tree, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let (line, version) = (part.line as usize, self.versions[0].number);
        let tale = &self.views.view(v).tale;
        let Some(function) = tale.held(line, told::labels::AT) else {
            return;
        };
        let new = Labels {
            node: part.node,
            view: v,
            function,
            start: tale.start(line, told::labels::START).unwrap_or(0),
            version,
            reads: Vec::new(),
        };
        if part.of == NONE {
            let of = put(&mut self.views.labels, &mut self.views.free_labels, new);
            self.views.view_mut(v).parts[at].of = of;
            return;
        }
        let old = self.views.labels[part.of as usize].as_mut();
        let old = old.expect("its part knows it");
        let same = old.node == new.node
            && old.version == version
            && self.vm.alike(old.function, new.function);
        if same {
            old.function = new.function;
        } else {
            *old = new;
            tree.labels_again(part.node);
        }
    }

    /// Asks the function of a `labels` container for anchors at `(width, height)` in units.
    fn anchors(
        &mut self,
        out: &mut impl Outside,
        node: Id,
        width: f64,
        height: f64,
    ) -> Option<Vec<LabelAnchor>> {
        let mut all = self.views.labels.iter();
        let at = all.position(|it| it.as_ref().is_some_and(|it| it.node == node))?;
        let one = self.views.labels[at].as_ref()?;
        let (function, start, version, view) = (one.function, one.start, one.version, one.view);
        let was = std::mem::replace(&mut self.views.drawing, view);
        let good = self.run_told_with(
            out,
            version,
            start,
            APP,
            &[function],
            vec![Value::Num(width), Value::Num(height)],
        );
        self.views.drawing = was;
        let mut read = Vec::new();
        self.views.reads.end(&mut read);
        if let Some(one) = &mut self.views.labels[at] {
            keep_reads(&mut read, &mut one.reads);
        }
        let told = if good && self.views.told.len() > 0 {
            self.views.told.held(0, told::anchors::ANCHORS)
        } else {
            None
        };
        self.views.told.clear();
        let Some(Value::List(items)) = told.and_then(|it| self.vm.copied(it, &mut |_| {})) else {
            return None;
        };
        if items.len() > MOST_FIGURES {
            return None;
        }
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let Value::Record(fields) = item else {
                return None;
            };
            let [
                Value::Num(x),
                Value::Num(y),
                Value::Int(across),
                Value::Int(down),
            ] = &fields[..]
            else {
                return None;
            };
            let across = match *across {
                1 => Align::Centre,
                2 => Align::End,
                _ => Align::Start,
            };
            let down = match *down {
                0 => 0,
                1 => 1,
                _ => 2,
            };
            out.push(LabelAnchor {
                x: *x,
                y: *y,
                across,
                down,
            });
        }
        Some(out)
    }

    /// Paints every `canvas` attached to the window (including list rows made ahead of the scroll) whose function, size, scale, direction or reads changed.
    fn paint_canvases(&mut self, out: &mut impl Outside, tree: &mut Tree) {
        let unit = tree.unit().max(f32::MIN_POSITIVE);
        let rtl = tree.right_to_left();
        for at in 0..self.views.canvases.len() {
            let Some(one) = self.views.canvases[at].as_ref() else {
                continue;
            };
            let (node, view, function, start, version, theme) = (
                one.node,
                one.view,
                one.function,
                one.start,
                one.version,
                one.theme,
            );
            if tree.in_window(node).is_none() {
                continue;
            }
            let Some(size) = tree.drawn_size(node) else {
                continue;
            };
            let needs =
                one.stale || one.size != size || one.unit != unit || one.right_to_left != rtl;
            if !needs {
                continue;
            }
            if let Some(one) = self.views.canvases[at].as_mut() {
                (one.stale, one.size, one.unit, one.right_to_left) = (false, size, unit, rtl);
            }
            if size[0] <= 0 || size[1] <= 0 {
                self.views.release_paints(node);
                let _ = tree.set_content(node, Content::Canvas(Vec::new()));
                continue;
            }
            let width = f64::from(size[0]) / f64::from(unit);
            let height = f64::from(size[1]) / f64::from(unit);
            self.views.painted += 1;
            let script_start = self.views.watch.is_some().then(std::time::Instant::now);
            let was = std::mem::replace(&mut self.views.drawing, view);
            let good = self.run_told_with(
                out,
                version,
                start,
                APP,
                &[function],
                vec![Value::Num(width), Value::Num(height)],
            );
            self.views.drawing = was;
            let mut read = Vec::new();
            self.views.reads.end(&mut read);
            if let Some(one) = &mut self.views.canvases[at] {
                keep_reads(&mut read, &mut one.reads);
            }
            let told = if good && self.views.told.len() > 0 {
                self.views.told.held(0, told::shapes::FIGURES)
            } else {
                None
            };
            self.views.told.clear();
            let copied = told.and_then(|held| self.vm.copied(held, &mut |_| {}));
            if let (Some(t0), Some(watch)) = (script_start, self.views.watch.as_mut()) {
                watch.canvas_script += t0.elapsed();
            }
            let shapes_start = self.views.watch.is_some().then(std::time::Instant::now);
            self.views.release_paints(node);
            let (shapes, skipped) = copied
                .and_then(|value| {
                    canvas_shapes(
                        &value,
                        &mut self.views,
                        node,
                        view,
                        theme,
                        unit,
                        size[0] as f32,
                        rtl,
                    )
                })
                .unwrap_or_default();
            if let (Some(t0), Some(watch)) = (shapes_start, self.views.watch.as_mut()) {
                watch.canvas_shapes += t0.elapsed();
            }
            if skipped > 0
                && self.views.warn_canvas
                && let Some(one) = &mut self.views.canvases[at]
                && !one.warned_bad
            {
                one.warned_bad = true;
                let word = if skipped == 1 { "figure" } else { "figures" };
                out.say(Out::Log {
                    text: format!(
                        "canvas skipped {skipped} {word} with a number that can't be drawn (NaN, infinity, or out of range)"
                    ),
                });
            }
            let _ = tree.set_content(node, Content::Canvas(shapes));
        }
    }

    /// Runs `clipped` path functions whose size or reads changed, never in a frame, and updates `Tree::set_outline`.
    fn paint_clips(&mut self, out: &mut impl Outside, tree: &mut Tree) {
        let unit = tree.unit().max(f32::MIN_POSITIVE);
        let right_to_left = tree.right_to_left();
        let mut old = std::mem::take(&mut self.views.clipped_nodes);
        for at in 0..self.views.clips.len() {
            let Some(one) = self.views.clips[at].as_ref() else {
                continue;
            };
            let (node, view, by, to, start, version, at_value) = (
                one.node,
                one.view,
                one.by,
                one.to,
                one.start,
                one.version,
                one.at,
            );
            if node == NONE || tree.parent(node).is_none() {
                continue;
            }
            old.retain(|&id| id != node);
            self.views.clipped_nodes.push(node);
            let Some(size) = tree.drawn_size(node) else {
                continue;
            };
            let needs = one.stale
                || one.size != size
                || one.unit != unit
                || one.right_to_left != right_to_left;
            if !needs {
                continue;
            }
            if let Some(one) = self.views.clips[at].as_mut() {
                (one.stale, one.size, one.unit, one.right_to_left) =
                    (false, size, unit, right_to_left);
            }
            if size[0] <= 0 || size[1] <= 0 {
                let _ = tree.set_outline(node, None);
                continue;
            }
            let width = f64::from(size[0]) / f64::from(unit);
            let height = f64::from(size[1]) / f64::from(unit);
            let mut all_reads = Vec::new();
            let mut run_path = |live: &mut Self, function: Held, most: usize| -> Vec<Step> {
                let was = std::mem::replace(&mut live.views.drawing, view);
                let good = live.run_told_with(
                    out,
                    version,
                    start,
                    APP,
                    &[function],
                    vec![
                        Value::Num(width),
                        Value::Num(height),
                        Value::Int(most as i64),
                    ],
                );
                live.views.drawing = was;
                let mut read = Vec::new();
                live.views.reads.end(&mut read);
                all_reads.extend(read);
                let told = if good && live.views.told.len() > 0 {
                    live.views.told.held(0, told::outline::STEPS)
                } else {
                    None
                };
                live.views.told.clear();
                let copied = told.and_then(|held| live.vm.copied(held, &mut |_| {}));
                copied
                    .and_then(|value| {
                        clipped::decode_steps(&value, unit, size[0] as f32, right_to_left)
                    })
                    .unwrap_or_default()
            };
            let first_limit = if to.is_some() {
                crate::layout::MOST_MOVING_OUTLINE_STEPS
            } else {
                crate::layout::MOST_OUTLINE_STEPS
            };
            let first = run_path(self, by, first_limit);
            let second = match to {
                Some(to) if !first.is_empty() => {
                    let left = crate::layout::MOST_MOVING_OUTLINE_STEPS.saturating_sub(first.len());
                    run_path(self, to, left)
                }
                _ => Vec::new(),
            };
            if let Some(one) = self.views.clips[at].as_mut() {
                keep_reads(&mut all_reads, &mut one.reads);
            }
            let outline = (!first.is_empty()).then_some(Outline {
                at: at_value,
                first,
                second,
            });
            let _ = tree.set_outline(node, outline);
        }
        for node in old {
            let _ = tree.set_outline(node, None);
        }
    }

    /// Makes the rows that can be seen, and lets the others go.
    fn draw_list(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        at: u32,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        let Some(rows) = &mut self.views.lists[at as usize] else {
            return Ok(());
        };
        if rows.node == NONE || rows.begin(tree).is_err() {
            return Ok(());
        }
        let Some(mut list) = rows.list.take() else {
            return Ok(());
        };
        list.set_stays(&rows.stays);
        let live = &RefCell::new((&mut *self, &mut *out));
        let mut make = |tree: &mut Tree, row, node| {
            let (live, out) = &mut *live.borrow_mut();
            live.make_row(*out, tree, at, row, node);
        };
        let good = list.update(tree, &mut make, &mut Hands { live, measure });
        let shift = list.last_shift();
        let rows = self.views.lists[at as usize].as_mut().expect("its rows");
        rows.came.clear();
        if let Some(seek) = rows.seeking.as_mut() {
            seek.sent_to += shift;
        }
        rows.list = Some(list);
        for row in 0..rows.len() {
            let rows = self.views.rows(at);
            let view = rows.view(row);
            if view != NONE && !rows.is_made(row) && !self.views.sleep(tree, view) {
                self.drop_view(out, view);
                self.views.bury_in(tree);
                let rows = self.views.lists[at as usize].as_mut();
                rows.expect("its rows").set_view(row, NONE);
            }
        }
        good
    }

    fn make_row(&mut self, out: &mut impl Outside, tree: &mut Tree, at: u32, row: usize, node: Id) {
        let rows = self.views.rows(at);
        let mut view = rows.view(row);
        let (worn, owner) = (rows.worn, rows.owner);
        let stays = rows.stays.binary_search(&row).is_ok();
        // One that only scrolls into view was there before.
        let came = rows.came.get(row).is_some_and(|came| *came);
        if stays {
            // The others pass below it, and nobody could read it then.
            let look = Look {
                fill: self.views.looks.color_of(worn.theme, named("page")),
                ..Look::default()
            };
            let _ = tree.set_look(node, Some(look));
        }
        let rows = self.views.rows(at);
        if view == NONE {
            let inputs = vec![rows.function, rows.item(row)];
            let Some(new) = self.views.add(rows.start, inputs, owner, node) else {
                return;
            };
            view = new;
            let rows = self.views.lists[at as usize].as_mut();
            rows.expect("its rows").set_view(row, view);
        } else {
            self.views.sleep(tree, view);
        }
        let one = self.views.view_mut(view);
        (one.root, one.worn) = (node, worn);
        let coming = std::mem::replace(&mut self.views.coming, came);
        let around = std::mem::replace(&mut self.views.in_old_row, !came);
        self.redraw(out, tree, view, false);
        self.views.dress_those_again(tree);
        self.views.in_old_row = around;
        self.views.coming = coming;
    }

    fn told_sized(&mut self, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let tale = &self.views.view(v).tale;
        let line = part.line as usize;
        let Some(function) = tale.held(line, told::sized::BODY) else {
            return;
        };
        if part.of == NONE {
            let start = tale.start(line, told::sized::START).unwrap_or(0);
            let worn = self.views.view(v).worn;
            let one = SizedBox::new(v, part.node, start, function, worn);
            let place = put(&mut self.views.sized, &mut self.views.free_sized, one);
            self.views.view_mut(v).parts[at].of = place;
            return;
        }
        let of = part.of as usize;
        let old = self.views.sized[of].as_ref().expect("its sized").function;
        let changed = !self.vm.alike(old, function);
        let one = self.views.sized[of].as_mut().expect("its sized");
        one.put_in(part.node);
        if changed {
            one.function = function;
            one.function_changed = true;
        }
    }

    /// Builds or updates the body of a `sized` box once its own inner size is known.
    fn draw_sized(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        at: u32,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        let Some(node) = self.views.sized[at as usize]
            .as_ref()
            .map(|one| one.node)
            .filter(|&node| node != NONE)
        else {
            return Ok(());
        };
        if tree.parent(node).is_none() {
            return Ok(());
        }
        self.layout(out, tree, measure)?;
        let Some(size) = tree.inner_size(node) else {
            return Ok(());
        };
        let unit = tree.unit().max(f32::MIN_POSITIVE);
        let needs = {
            let Some(one) = self.views.sized[at as usize].as_ref() else {
                return Ok(());
            };
            one.rebuilt < 2
                && (one.view == NONE
                    || one.last_size != Some(size)
                    || one.last_unit != unit
                    || one.function_changed)
        };
        if !needs {
            return Ok(());
        }
        let width = f64::from(size[0]) / f64::from(unit);
        let height = f64::from(size[1]) / f64::from(unit);
        let (owner, start, function, worn, existing) = {
            let one = self.views.sized[at as usize].as_mut().expect("its sized");
            one.last_size = Some(size);
            one.last_unit = unit;
            one.function_changed = false;
            one.rebuilt += 1;
            (one.owner, one.start, one.function, one.worn, one.view)
        };
        let view = if existing == NONE {
            let Some(new) = self.views.add(start, vec![function], owner, node) else {
                return Ok(());
            };
            if let Some(one) = self.views.sized[at as usize].as_mut() {
                one.view = new;
            }
            new
        } else {
            let child = self.views.view_mut(existing);
            child.inputs.clear();
            child.inputs.push(function);
            child.stale = true;
            existing
        };
        let child = self.views.view_mut(view);
        child.values = vec![Value::Num(width), Value::Num(height)];
        child.root = node;
        child.worn = worn;
        self.redraw(out, tree, view, false);
        self.views.dress_those_again(tree);
        Ok(())
    }
}

/// The pager whose parts are gone through.
#[derive(Clone, Copy)]
struct Pager {
    /// The first and the last page that have to be there.
    near: (usize, usize),
    end: usize,
    /// Which page the parts are on now, and where the next one begins.
    page: Option<usize>,
    next: usize,
}

impl Pager {
    fn is_far(&self) -> bool {
        self.page
            .is_some_and(|page| page < self.near.0 || page > self.near.1)
    }
}

/// Pushes any unmatched old parts of a closed holder onto `gone`.
fn close_open(open: Open, old: &[Part], gone: &mut Vec<(u32, u32)>) {
    if let Some(map) = open.by_key {
        let mut left: Vec<u32> = map.into_values().flatten().collect();
        left.sort_unstable();
        for at in left {
            gone.push((at, old[at as usize].end));
        }
    } else if open.from < open.to {
        gone.push((open.from, open.to));
    }
}

/// Computes the 64-bit matching key for one `draw.item` line.
fn item_key(tale: &Tale, line: usize) -> i64 {
    let mut inputs = tale.inputs(line, 0).map(|it| it.1);
    let Some(first) = inputs.next() else {
        return 0;
    };
    let second = inputs.next();
    if second.is_none() {
        return match first {
            Told::Int(v) => v,
            Told::Num(v) => {
                let v = if v == 0.0 { 0.0 } else { v };
                v.to_bits().cast_signed()
            }
            Told::Bool(v) => i64::from(v),
            Told::Text(s) => mix_bytes(0xcbf2_9ce4_8422_2325, s.as_bytes()).cast_signed(),
            Told::Nil | Told::Start(_) | Told::Nums(_) => 0,
            Told::Held(h) => h.value.cast_signed(),
        };
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for input in [first].into_iter().chain(second).chain(inputs) {
        hash = match input {
            Told::Nil | Told::Start(_) | Told::Nums(_) => mix_bytes(hash, &[0]),
            Told::Int(v) => mix_bytes(hash, &v.to_le_bytes()),
            Told::Num(v) => {
                let v = if v == 0.0 { 0.0 } else { v };
                mix_bytes(hash, &v.to_bits().to_le_bytes())
            }
            Told::Bool(v) => mix_bytes(hash, &[u8::from(v)]),
            Told::Text(s) => {
                let hash = mix_bytes(hash, &(s.len() as u64).to_le_bytes());
                mix_bytes(hash, s.as_bytes())
            }
            Told::Held(h) => mix_bytes(hash, &h.value.to_le_bytes()),
        };
    }
    hash.cast_signed()
}

fn mix_bytes(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The limits checked both in Drip and here for a damaged module.
const MOST_FIGURES: usize = 10_000;
const MOST_STEPS: usize = 50_000;
const MOST_STOPS: usize = 32;
const MOST_DASH: usize = 32;
/// Largest coordinate, radius or stroke in pixels that may reach the renderer (matches Android's `100_000f` limit).
const MOST_PX: f64 = 100_000.0;

fn ok_px(v: f64, unit: f64) -> Option<f32> {
    if !v.is_finite() {
        return None;
    }
    let p = v * unit;
    (p.is_finite() && p.abs() <= MOST_PX).then_some(p as f32)
}

fn ok_x(x: f64, unit: f64, width_px: f64, rtl: bool) -> Option<f32> {
    let p = f64::from(ok_px(x, unit)?);
    let out = if rtl { width_px - p } else { p };
    (out.is_finite() && out.abs() <= MOST_PX).then_some(out as f32)
}

/// Turns `[Figure]` from the VM into shapes in pixels, mirroring across `width_px` when reading goes from right to left.
/// Any figure with a non-finite or out-of-range coordinate, radius, dimension or stroke is skipped so nothing undrawable reaches the renderer,
/// and the number of skipped figures is returned alongside the shapes.
#[allow(clippy::too_many_arguments)]
fn canvas_shapes(
    value: &Value,
    views: &mut Views,
    node: Id,
    view: u32,
    theme: i64,
    unit: f32,
    width_px: f32,
    rtl: bool,
) -> Option<(Vec<Shape>, usize)> {
    let Value::List(items) = value else {
        return None;
    };
    if items.len() > MOST_FIGURES {
        return None;
    }
    let unit = f64::from(unit);
    let width_px = f64::from(width_px);
    let px = |v: f64| ok_px(v, unit);
    let px_x = |x: f64| ok_x(x, unit, width_px, rtl);
    let mut out = Vec::with_capacity(items.len());
    let mut skipped = 0usize;
    let mut total_steps = 0usize;
    'figures: for item in items {
        let Value::Record(fields) = item else {
            return None;
        };
        let [
            Value::Int(tag),
            Value::Num(a),
            Value::Num(b),
            Value::Num(c),
            Value::Num(d),
            Value::Num(e),
            steps,
            fill_brush,
            line_brush,
            Value::Num(stroke),
            Value::Bool(round),
            dash_raw,
            ops_raw,
        ] = &fields[..]
        else {
            return None;
        };
        let Some(width) = px(*stroke).filter(|&w| w >= 0.0) else {
            skipped += 1;
            continue;
        };
        let Some(dash) = decode_dash(dash_raw, unit) else {
            skipped += 1;
            continue;
        };
        let form = match *tag {
            0 => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (px_x(*a), px(*b), px_x(*c), px(*d))
                else {
                    skipped += 1;
                    continue;
                };
                Form::Line([x1, y1, x2, y2])
            }
            1 => {
                let (Some(x0), Some(y), Some(w), Some(h), Some(corners)) =
                    (px(*a), px(*b), px(*c), px(*d), px(*e))
                else {
                    skipped += 1;
                    continue;
                };
                if w < 0.0 || h < 0.0 || corners < 0.0 {
                    skipped += 1;
                    continue;
                }
                let x = if rtl {
                    width_px - f64::from(x0) - f64::from(w)
                } else {
                    f64::from(x0)
                };
                if !x.is_finite() || x.abs() > MOST_PX {
                    skipped += 1;
                    continue;
                }
                Form::Rectangle([x as f32, y, w, h, corners])
            }
            2 => {
                let (Some(cx), Some(cy), Some(r)) = (px_x(*a), px(*b), px(*c)) else {
                    skipped += 1;
                    continue;
                };
                if r <= 0.0 {
                    skipped += 1;
                    continue;
                }
                Form::Circle([cx, cy, r])
            }
            3 => {
                let Some(arc) = arc_steps(*a, *b, *c, *d, *e, unit, width_px, rtl) else {
                    skipped += 1;
                    continue;
                };
                Form::Path(arc)
            }
            4 => {
                let Value::List(raw) = steps else { continue };
                match decode_path_steps(raw, &mut total_steps, &px_x, &px) {
                    StepDecode::Ok(path) => Form::Path(path),
                    StepDecode::Skipped => {
                        skipped += 1;
                        continue 'figures;
                    }
                    StepDecode::Stop => return None,
                }
            }
            5 => {
                let Value::List(raw) = steps else { continue };
                let first = match decode_path_steps(raw, &mut total_steps, &px_x, &px) {
                    StepDecode::Ok(path) => path,
                    StepDecode::Skipped => {
                        skipped += 1;
                        continue 'figures;
                    }
                    StepDecode::Stop => return None,
                };
                match ops_raw {
                    Value::List(raw_joinings) if !raw_joinings.is_empty() => {
                        if raw_joinings.len() > 64 {
                            return None;
                        }
                        let mut joinings = Vec::with_capacity(raw_joinings.len());
                        for raw_joining in raw_joinings {
                            let Value::Record(parts) = raw_joining else {
                                return None;
                            };
                            let [Value::Int(kind), Value::List(steps)] = &parts[..] else {
                                return None;
                            };
                            let joining = match *kind {
                                0 => Joining::And,
                                1 => Joining::Without,
                                2 => Joining::Common,
                                3 => Joining::Either,
                                _ => return None,
                            };
                            match decode_path_steps(steps, &mut total_steps, &px_x, &px) {
                                StepDecode::Ok(path) => joinings.push((joining, path)),
                                StepDecode::Skipped => {
                                    skipped += 1;
                                    continue 'figures;
                                }
                                StepDecode::Stop => return None,
                            }
                        }
                        Form::Joined { first, joinings }
                    }
                    _ => Form::Path(first),
                }
            }
            _ => return None,
        };
        let Some((fill, fill_gradient)) =
            decode_brush(fill_brush, views, node, view, theme, unit, width_px, rtl)
        else {
            skipped += 1;
            continue;
        };
        let Some((line, line_gradient)) =
            decode_brush(line_brush, views, node, view, theme, unit, width_px, rtl)
        else {
            skipped += 1;
            continue;
        };
        out.push(Shape {
            form,
            fill,
            line,
            width,
            round: *round,
            fill_gradient,
            line_gradient,
            dash,
        });
    }
    Some((out, skipped))
}

enum StepDecode {
    Ok(Vec<Step>),
    Skipped,
    Stop,
}

fn decode_path_steps(
    raw: &[Value],
    total_steps: &mut usize,
    px_x: &impl Fn(f64) -> Option<f32>,
    px: &impl Fn(f64) -> Option<f32>,
) -> StepDecode {
    *total_steps = total_steps.saturating_add(raw.len());
    if *total_steps > MOST_STEPS {
        return StepDecode::Stop;
    }
    let mut path = Vec::with_capacity(raw.len());
    for step in raw {
        let Value::Record(parts) = step else {
            return StepDecode::Stop;
        };
        let [
            Value::Int(kind),
            Value::Num(x1),
            Value::Num(y1),
            Value::Num(x2),
            Value::Num(y2),
            Value::Num(x3),
            Value::Num(y3),
        ] = &parts[..]
        else {
            return StepDecode::Stop;
        };
        match *kind {
            0 => {
                let (Some(x), Some(y)) = (px_x(*x1), px(*y1)) else {
                    return StepDecode::Skipped;
                };
                path.push(Step::Move([x, y]));
            }
            1 => {
                let (Some(x), Some(y)) = (px_x(*x1), px(*y1)) else {
                    return StepDecode::Skipped;
                };
                path.push(Step::Line([x, y]));
            }
            2 => {
                let (Some(a1), Some(b1), Some(a2), Some(b2), Some(a3), Some(b3)) =
                    (px_x(*x1), px(*y1), px_x(*x2), px(*y2), px_x(*x3), px(*y3))
                else {
                    return StepDecode::Skipped;
                };
                path.push(Step::Curve([a1, b1, a2, b2, a3, b3]));
            }
            3 => path.push(Step::Close),
            _ => return StepDecode::Stop,
        }
    }
    StepDecode::Ok(path)
}

/// Decodes a `Brush?` into a solid `Color`, a `Color::Shader`, or a `Gradient` in pixels (mirrored for RTL). Returns `None` when undrawable.
#[allow(clippy::too_many_arguments)]
fn decode_brush(
    brush: &Value,
    views: &mut Views,
    node: Id,
    view: u32,
    theme: i64,
    unit: f64,
    width_px: f64,
    rtl: bool,
) -> Option<(Color, Gradient)> {
    let Value::Record(fields) = brush else {
        return Some((Color::None, Gradient::None));
    };
    let [
        Value::Int(tag),
        Value::Int(color),
        Value::Num(a),
        Value::Num(b),
        Value::Num(c),
        Value::Num(d),
        colors_val,
        stops_val,
        spec_val,
    ] = &fields[..]
    else {
        return None;
    };
    if *tag == 0 {
        return Some((views.looks.color_of(theme, *color), Gradient::None));
    }
    if *tag == 4 {
        let Value::List(spec) = spec_val else {
            return None;
        };
        let mut nums = spec.iter().map(|it| match it {
            Value::Num(it) => *it,
            _ => f64::NAN,
        });
        return match super::super::looks::ShaderSpec::read(&mut nums) {
            Some(spec) => Some((views.alloc_paint(node, view, theme, spec), Gradient::None)),
            None => Some((Color::None, Gradient::None)),
        };
    }
    let looks = &mut views.looks;
    let Value::List(raw_colors) = colors_val else {
        return Some((Color::None, Gradient::None));
    };
    if raw_colors.is_empty() {
        return Some((Color::None, Gradient::None));
    }
    if raw_colors.len() > MOST_STOPS {
        return None;
    }
    let mut resolved = Vec::with_capacity(raw_colors.len());
    for item in raw_colors {
        let Value::Int(col) = item else { return None };
        resolved.push(looks.color_of(theme, *col));
    }
    if resolved.len() == 1 {
        return Some((resolved[0], Gradient::None));
    }
    let positions: Vec<f32> = match stops_val {
        Value::Nil => {
            let last = (resolved.len() - 1) as f32;
            (0..resolved.len()).map(|i| i as f32 / last).collect()
        }
        Value::List(raw_stops) if raw_stops.is_empty() => {
            let last = (resolved.len() - 1) as f32;
            (0..resolved.len()).map(|i| i as f32 / last).collect()
        }
        Value::List(raw_stops) if raw_stops.len() == resolved.len() => {
            let mut out = Vec::with_capacity(raw_stops.len());
            let mut prev = 0.0f32;
            for item in raw_stops {
                let Value::Num(p) = item else { return None };
                if !p.is_finite() {
                    return None;
                }
                let pos = (*p as f32).clamp(0.0, 1.0).max(prev);
                prev = pos;
                out.push(pos);
            }
            out
        }
        _ => return None,
    };
    let stops: Vec<Stop> = positions
        .into_iter()
        .zip(resolved)
        .map(|(at, color)| Stop { at, color })
        .collect();
    let gradient = match *tag {
        1 => {
            let x1 = ok_x(*a, unit, width_px, rtl)?;
            let y1 = ok_px(*b, unit)?;
            let x2 = ok_x(*c, unit, width_px, rtl)?;
            let y2 = ok_px(*d, unit)?;
            Gradient::Linear {
                points: [x1, y1, x2, y2],
                stops,
            }
        }
        2 => {
            let cx = ok_x(*a, unit, width_px, rtl)?;
            let cy = ok_px(*b, unit)?;
            let radius = ok_px(*c, unit).filter(|&r| r >= 0.001)?;
            Gradient::Radial {
                center: [cx, cy],
                radius,
                stops,
            }
        }
        3 => {
            let cx = ok_x(*a, unit, width_px, rtl)?;
            let cy = ok_px(*b, unit)?;
            if !c.is_finite() || !d.is_finite() || c.abs() > 1e6 || d.abs() > 1e6 {
                return None;
            }
            let mut from = *c;
            let mut by = d.clamp(-360.0, 360.0);
            if by.abs() < 0.001 {
                return None;
            }
            if rtl {
                from = 180.0 - from;
                by = -by;
            }
            Gradient::Sweep {
                center: [cx, cy],
                from: from as f32,
                by: by as f32,
                stops,
            }
        }
        _ => return None,
    };
    Some((Color::None, gradient))
}

/// Decodes `dash: [num]?` into an even list of pixel lengths (`<= 32`), returning `None` for non-finite, negative or out-of-range values.
fn decode_dash(value: &Value, unit: f64) -> Option<Dash> {
    let Value::List(raw) = value else {
        return Some(Dash::default());
    };
    if raw.is_empty() {
        return Some(Dash::default());
    }
    let mut lengths = Vec::with_capacity(raw.len() * if raw.len() % 2 == 1 { 2 } else { 1 });
    for item in raw {
        let Value::Num(v) = item else { return None };
        let px = ok_px(*v, unit).filter(|&p| p >= 0.0)?;
        lengths.push(px);
    }
    if lengths.len() % 2 == 1 {
        lengths.extend_from_within(..);
    }
    if lengths.len() > MOST_DASH {
        return None;
    }
    if lengths.iter().map(|&v| f64::from(v)).sum::<f64>() < 1.0 {
        return Some(Dash::default());
    }
    Some(Dash(lengths))
}

/// Turns a circular arc into cubic curves of at most 45 degrees each (under 0.0004% off a circle).
#[allow(clippy::too_many_arguments)]
fn arc_steps(
    cx: f64,
    cy: f64,
    r: f64,
    from_deg: f64,
    by_deg: f64,
    unit: f64,
    width_px: f64,
    rtl: bool,
) -> Option<Vec<Step>> {
    if ![cx, cy, r, from_deg, by_deg]
        .into_iter()
        .all(f64::is_finite)
        || r <= 0.0
        || by_deg == 0.0
        || from_deg.abs() > 1e6
        || by_deg.abs() > 1e6
    {
        return None;
    }
    // Check center and radius bounds before generating curves.
    ok_x(cx, unit, width_px, rtl)?;
    ok_px(cy, unit)?;
    ok_px(r, unit)?;
    let sweep = by_deg.clamp(-360.0, 360.0);
    let count = (sweep.abs() / 45.0).ceil().clamp(1.0, 8.0) as usize;
    let a0 = from_deg.to_radians();
    let step = sweep.to_radians() / count as f64;
    let k = (4.0 / 3.0) * (step / 4.0).tan();
    let px = |v: f64| ok_px(v, unit);
    let px_x = |x: f64| ok_x(x, unit, width_px, rtl);
    let mut out = Vec::with_capacity(count + 2);
    let (sin0, cos0) = a0.sin_cos();
    out.push(Step::Move([px_x(cx + r * cos0)?, px(cy + r * sin0)?]));
    for i in 0..count {
        let a1 = a0 + i as f64 * step;
        let a2 = a1 + step;
        let (sin1, cos1) = a1.sin_cos();
        let (sin2, cos2) = a2.sin_cos();
        let (x0, y0) = (cx + r * cos1, cy + r * sin1);
        let (x3, y3) = (cx + r * cos2, cy + r * sin2);
        let (x1, y1) = (x0 - k * r * sin1, y0 + k * r * cos1);
        let (x2, y2) = (x3 + k * r * sin2, y3 - k * r * cos2);
        out.push(Step::Curve([
            px_x(x1)?,
            px(y1)?,
            px_x(x2)?,
            px(y2)?,
            px_x(x3)?,
            px(y3)?,
        ]));
    }
    if sweep.abs() >= 360.0 {
        out.push(Step::Close);
    }
    Some(out)
}
