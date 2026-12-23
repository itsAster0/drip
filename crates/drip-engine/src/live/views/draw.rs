//! Runs the views that have to be drawn, and compares what they tell with what they told before.

use super::super::{APP, End, Here, Job, Live, Out, Outside};
use super::*;
use crate::layout::{Event, Measure, Mistake};
use drip_code::border::{Engine, Kept, Rest, Row};
use drip_code::views::{Draws, Hears, Told};

/// How often what drawing changed may lead to more drawing in one frame. A view only sets its own state, so once is usual.
const ROUNDS: usize = 8;

/// The engine for a run that draws, which also hears what is read.
struct Drawing<'a>(Here<'a>);

impl Hears for Drawing<'_> {
    const READS: bool = true;

    fn reads(&mut self, cell: Cell) {
        self.0.views.reads.push(cell);
    }

    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = Told<'_>>) {
        self.0.tells(effect, inputs);
    }

    fn held(&self, each: &mut dyn FnMut(Held)) {
        self.0.held(each);
    }
}

impl Engine for Drawing<'_> {
    fn changes(&mut self, cell: Cell, old: u64) {
        self.0.changes(cell, old);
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

/// What a task told counts when it comes to rest.
impl<I: Interpreter> Live<I> {
    pub(in super::super) fn heard(&mut self, out: &mut impl Outside) {
        let told = std::mem::take(&mut self.views.told);
        for line in 0..told.len() {
            let means = self.views.means(&self.vm, told.effect(line));
            match means {
                Means::Go | Means::Open => {
                    let screens = self.views.screens.len();
                    if means == Means::Open {
                        self.close_screens(out, screens);
                    }
                    let start = self.vm.name(CALL);
                    let input = told.held(line, 0).into_iter().collect();
                    let screen = self.views.add(start, input, NONE, NONE);
                    self.views.screens.extend(screen);
                }
                Means::Back if self.views.screens.len() > 1 => self.close_screens(out, 1),
                Means::Back => out.say(Out::Leave),
                _ => {}
            }
        }
        // It keeps its room.
        self.views.told = told;
        self.views.told.clear();
    }

    /// Closes this many screens, the last one first.
    fn close_screens(&mut self, out: &mut impl Outside, count: usize) {
        for _ in 0..count {
            if let Some(screen) = self.views.screens.pop() {
                self.drop_view(out, screen);
            }
        }
    }

    /// A view is gone, with those inside it. Its nodes go from the tree when it's drawn next.
    fn drop_view(&mut self, out: &mut impl Outside, v: u32) {
        let view = self.views.all[v as usize].take();
        let view = view.expect("a view goes once");
        self.views.free.push(v);
        self.views.taps.retain(|it| it.1 != v);
        if view.root != NONE
            && let Some(tree) = &mut self.views.tree
        {
            // A row may be gone already, with the list.
            let _ = tree.remove(view.root);
        }
        for part in view.parts {
            self.drop_inside(out, part);
        }
        if let Some(scope) = view.scope {
            self.leave_scope(out, scope);
            self.views.left = true;
        }
    }

    fn drop_inside(&mut self, out: &mut impl Outside, part: Part) {
        if part.of == NONE {
            return;
        }
        if part.means == Means::View {
            self.drop_view(out, part.of);
        } else if part.means == Means::List {
            let rows = self.views.lists[part.of as usize].take();
            let rows = rows.expect("a list goes once");
            for row in 0..rows.len() {
                if rows.view(row) != NONE {
                    self.drop_view(out, rows.view(row));
                }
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
        let mut tree = self.views.tree.take().expect("no frame is inside another");
        let good = self.draw(out, &mut tree, measure);
        let colors = self.views.looks.colors();
        tree.set_colors(colors);
        let bytes = good.and_then(|()| tree.present(measure));
        self.views.tree = Some(tree);
        if std::mem::take(&mut self.views.left) {
            self.tidy(out);
        }
        bytes
    }

    /// Something from the renderer, as the bytes of `deliver`.
    pub fn deliver(&mut self, out: &mut impl Outside, bytes: &[u8]) -> Result<(), Mistake> {
        let tree = self.views.tree.as_mut().expect("it's there between frames");
        match tree.deliver(bytes)? {
            Some(Event::Tap(node)) => self.tap(out, node),
            Some(Event::Back) => {
                if self.views.screens.len() > 1 {
                    self.close_screens(out, 1);
                    self.settle(out);
                } else {
                    out.say(Out::Leave);
                }
            }
            Some(Event::Scrolled { node, to }) => {
                let tree = self.views.tree.as_ref().expect("it's there between frames");
                let mut lists = self.views.lists.iter_mut().flatten();
                if let Some(rows) = lists.find(|it| it.node == node)
                    && let Some(list) = &mut rows.list
                {
                    list.scrolled(tree, to);
                }
            }
            Some(Event::Window(window)) => {
                self.views.set_now(window.dark, window.less_motion);
                self.views.font_scale = window.font_scale;
                self.dress_all();
            }
            _ => {}
        }
        Ok(())
    }

    fn dress_all(&mut self) {
        let mut tree = self.views.tree.take().expect("no frame is inside another");
        self.views.dress_all(&mut tree);
        self.views.tree = Some(tree);
    }

    /// Calls what a button or a `tap` has. It takes no second tap while that runs.
    fn tap(&mut self, out: &mut impl Outside, node: Id) {
        let waits = |task: u64| self.tasks.iter().any(|it| it.number == task);
        self.views.busy.retain(|it| waits(it.1));
        let mut taps = self.views.taps.iter();
        let Some(&(_, v, line)) = taps.find(|it| it.0 == node) else {
            return;
        };
        if self.views.busy.iter().any(|it| it.0 == node) {
            return;
        }
        // The only function that it was told.
        let tale = &self.views.view(v).tale;
        let Some(function) = tale.passed(line as usize).next() else {
            return;
        };
        let (task, version) = (self.next, self.versions[0].number);
        let start = self.vm.name(CALL);
        if !(self.vm).begin_held(task, version, start, APP, &[function], Vec::new()) {
            out.say(Out::Refused);
            return;
        }
        let task = self.task(Job::Event, version, APP, start);
        self.views.busy.push((node, task.number));
        out.say(Out::Began {
            task: task.number,
            version,
        });
        self.go(out, task);
        self.settle(out);
    }

    fn draw(
        &mut self,
        out: &mut impl Outside,
        tree: &mut Tree,
        measure: &mut dyn Measure,
    ) -> Result<(), Mistake> {
        self.learn_looks(out);
        let Some((&top, others)) = self.views.screens.split_last() else {
            return Ok(());
        };
        for screen in others.to_vec() {
            self.sleep(out, tree, screen);
        }
        if self.views.view(top).root == NONE {
            let page = self.views.page(tree);
            self.views.view_mut(top).root = page;
        }
        for _ in 0..ROUNDS {
            self.views.mark();
            self.redraw(out, tree, top, false);
            // A row can have a list of its own, which comes after this one.
            let mut at = 0;
            while at < self.views.lists.len() {
                self.draw_list(out, tree, at as u32, measure)?;
                at += 1;
            }
            if self.views.changed.is_empty() {
                break;
            }
        }
        Ok(())
    }

    /// Runs the looks and themes of a new version once.
    fn learn_looks(&mut self, out: &mut impl Outside) {
        let version = self.versions[0].number;
        if self.views.dressed == Some(version) || self.views.screens.is_empty() {
            return;
        }
        self.views.dressed = Some(version);
        self.views.looks.clear();
        for at in 0.. {
            let start = self.vm.name(&format!("look {at}"));
            if self.versions[0].start(start).is_none() || !self.run_told(out, start, APP, &[]) {
                break;
            }
            let told = std::mem::take(&mut self.views.told);
            let mut looks = std::mem::take(&mut self.views.looks);
            looks.learn(&told, |effect| {
                match self.views.means(&self.vm, effect) {
                    Means::Look(kind) => Some(kind),
                    _ => None,
                }
            });
            self.views.looks = looks;
            self.views.told = told;
        }
        self.views.told.clear();
        self.views.looks.choose();
    }

    /// Runs a start that only tells. What it told is in `told` after this. It takes no part in anything else that goes on.
    fn run_told(&mut self, out: &mut impl Outside, start: u32, scope: u64, inputs: &[Held]) -> bool {
        self.views.told.clear();
        self.views.reads.clear();
        let (number, version) = (self.next, self.versions[0].number);
        if !(self.vm).begin_held(number, version, start, scope, inputs, Vec::new()) {
            return false;
        }
        let mut task = self.task(Job::Event, version, scope, start);
        let mut used = 0;
        let here = Here {
            scopes: &self.scopes,
            notes: &mut self.notes,
            store: &mut self.store,
            views: &mut self.views,
            task: Some(&mut task),
        };
        let rest = self.vm.run(number, &mut used, &mut Drawing(here));
        if rest == Rest::Done {
            self.notes.settle(task.notes);
            self.vm.free(number);
            return true;
        }
        self.views.told.clear();
        // Nobody can wait for a view, so it doesn't build when it pauses.
        let bug = rest == Rest::Bug;
        self.end(out, task, if bug { End::Bug } else { End::Stopped });
        false
    }

    /// The scope that a view runs in. The first time, that opens the one for its own state.
    fn scope_of(&mut self, out: &mut impl Outside, v: u32) -> Option<u64> {
        let view = self.views.view(v);
        if let Some(scope) = view.scope {
            return Some(scope);
        }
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
        if stale {
            self.run_view(out, tree, v);
            self.views.dress(tree, v);
        }
        for at in 0..self.views.view(v).parts.len() {
            let part = self.views.view(v).parts[at];
            if part.of == NONE {
                continue;
            }
            if part.means == Means::View {
                self.redraw(out, tree, part.of, stale);
            } else {
                for row in 0..self.views.rows(part.of).len() {
                    if self.views.rows(part.of).is_made(row) {
                        self.redraw(out, tree, self.views.rows(part.of).view(row), false);
                    }
                }
            }
        }
        if stale {
            self.views.put_parts(tree, v);
            if !placed {
                self.views.put_view(tree, v);
            }
            self.hear_taps(tree, v);
        }
    }

    /// Which nodes react to a tap because of this view.
    fn hear_taps(&mut self, tree: &mut Tree, v: u32) {
        let views = &mut self.views;
        // A button always does.
        let was: Vec<Id> = views.taps.iter().filter(|it| it.1 == v).map(|it| it.0).collect();
        views.taps.retain(|it| it.1 != v);
        for at in 0..views.view(v).parts.len() {
            let part = views.view(v).parts[at];
            let node = match part.means {
                Means::Button => part.node,
                Means::Tap => views.tapped(v, at),
                _ => continue,
            };
            // The window itself takes none.
            if node != NONE && tree.set_hears(node, layout::hears::TAP).is_ok() {
                views.taps.push((node, v, part.line));
            }
        }
        for node in was {
            if !views.taps.iter().any(|it| it.0 == node) {
                let _ = tree.set_hears(node, 0);
            }
        }
    }

    /// Runs a view, and changes its parts. After a bug it's empty.
    fn run_view(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32) {
        self.views.drawn += 1;
        self.views.view_mut(v).stale = false;
        self.views.drawing = v;
        let scope = self.scope_of(out, v);
        // The view keeps its own, because the task forgets those that it doesn't need any more.
        let mut inputs = std::mem::take(&mut self.views.passed);
        inputs.clear();
        inputs.extend(&self.views.view(v).inputs);
        let start = self.views.view(v).start;
        let good = scope.is_some_and(|scope| self.run_told(out, start, scope, &inputs));
        self.views.passed = inputs;
        self.views.drawing = NONE;
        if !good {
            self.views.told.clear();
        }
        let mut reads = std::mem::take(&mut self.views.reads);
        keep_reads(&mut reads, &mut self.views.view_mut(v).reads);
        self.views.reads = reads;
        self.compare(out, tree, v);
    }

    /// Goes through the new parts and the old ones side by side. The same site is the same part.
    fn compare(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32) {
        let mut fresh = std::mem::take(&mut self.views.fresh);
        let old = std::mem::take(&mut self.views.view_mut(v).parts);
        // The new holders that are open, and which of the old parts are still to come in each.
        let mut open = vec![(NONE, 0, old.len() as u32)];
        let mut gone = Vec::new();
        for line in 0..self.views.told.len() as u32 {
            let effect = self.views.told.effect(line as usize);
            let means = self.views.means(&self.vm, effect);
            let at = fresh.len() as u32;
            match means {
                Means::End => {
                    if open.len() > 1 {
                        let (holder, from, to) = open.pop().expect("more than one");
                        let holder: &mut Part = &mut fresh[holder as usize];
                        holder.end = at;
                        gone.push((from, to));
                    }
                    continue;
                }
                Means::Look(_) | Means::Go | Means::Open | Means::Back | Means::Nothing => continue,
                _ => {}
            }
            let site = self.views.told.site(line as usize);
            let tale = &self.views.view(v).tale;
            let (_, from, to) = open.last_mut().expect("the first one stays");
            let mut was = *from;
            while was < *to {
                let part = old[was as usize];
                if part.site == site && tale.effect(part.line as usize) == effect {
                    break;
                }
                was = part.end;
            }
            let before = (was < *to).then(|| old[was as usize]);
            let mut inside = (0, 0);
            if let Some(before) = before {
                gone.push((*from, was));
                *from = before.end;
                inside = (was + 1, before.end);
            }
            let mut part = Part {
                site,
                line,
                means,
                end: at + 1,
                node: before.map_or(NONE, |it| it.node),
                of: before.map_or(NONE, |it| it.of),
            };
            if part.node == NONE {
                part.node = self.views.node(tree, means);
            }
            if means == Means::View {
                self.told_view(v, &mut part, effect);
            }
            fresh.push(part);
            if matches!(means, Means::Holder(_) | Means::Card) {
                open.push((at, inside.0, inside.1));
            }
        }
        for (holder, from, to) in open {
            if holder != NONE {
                fresh[holder as usize].end = fresh.len() as u32;
            }
            gone.push((from, to));
        }
        for (from, to) in gone {
            for part in &old[from as usize..to as usize] {
                self.drop_inside(out, *part);
                // What was inside another one that is gone went with it.
                let _ = tree.remove(part.node);
            }
        }
        let mut told = std::mem::take(&mut self.views.told);
        let view = self.views.view_mut(v);
        std::mem::swap(&mut told, &mut view.tale);
        view.parts = fresh;
        told.clear();
        self.views.told = told;
        self.views.fresh = old;
        self.views.fresh.clear();
        for at in 0..self.views.view(v).parts.len() {
            if self.views.view(v).parts[at].means == Means::List {
                self.told_list(out, tree, v, at);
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
        let mut both = child.inputs.iter().zip(views.told.passed(line));
        if !both.all(|(&old, new)| self.vm.alike(old, new)) {
            child.inputs.clear();
            child.inputs.extend(views.told.passed(line));
            child.stale = true;
        }
    }

    /// A list was told, maybe with other items.
    fn told_list(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32, at: usize) {
        let part = self.views.view(v).parts[at];
        let tale = &self.views.view(v).tale;
        let line = part.line as usize;
        let (Some(told), Some(function)) = (tale.held(line, 2), tale.held(line, 3)) else {
            return;
        };
        let new = part.of == NONE;
        if new {
            let start = self.vm.name(tale.text(line, 4));
            let worn = self.views.view(v).worn;
            let rows = Rows::new(v, part.node, start, function, told, worn);
            self.views.lists.push(Some(rows));
            self.views.view_mut(v).parts[at].of = self.views.lists.len() as u32 - 1;
        }
        let of = self.views.view(v).parts[at].of;
        let rows = self.views.lists[of as usize].as_mut().expect("its rows");
        rows.node = part.node;
        let other = !self.vm.alike(rows.function, function);
        if other {
            rows.function = function;
        }
        let (mut gone, mut moved) = (Vec::new(), Vec::new());
        if new || rows.told != told {
            rows.told = told;
            let (mut items, mut keys) = (Vec::new(), Vec::new());
            self.vm.items(told, &mut |item, key| {
                items.push(item);
                keys.push(key);
            });
            rows.change(tree, items, keys, &mut gone, &mut moved);
        }
        for view in gone {
            self.drop_view(out, view);
        }
        for view in moved {
            self.sleep(out, tree, view);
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
            let view = self.views.view_mut(view);
            if !same {
                view.inputs[0] = function;
                view.stale = true;
            }
            // Also when it says the same, because the list doesn't have the old one any more.
            view.inputs[1] = item;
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
        let mut make = |tree: &mut Tree, row, node| self.make_row(out, tree, at, row, node);
        let good = list.update(tree, &mut make, measure);
        let rows = self.views.lists[at as usize].as_mut().expect("its rows");
        rows.list = Some(list);
        for row in 0..rows.len() {
            let rows = self.views.rows(at);
            let view = rows.view(row);
            if view != NONE && !rows.is_made(row) && !self.sleep(out, tree, view) {
                self.drop_view(out, view);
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
        if view == NONE {
            let inputs = vec![rows.function, rows.item(row)];
            let Some(new) = self.views.add(rows.start, inputs, owner, node) else {
                return;
            };
            view = new;
            let rows = self.views.lists[at as usize].as_mut();
            rows.expect("its rows").set_view(row, view);
        } else {
            self.sleep(out, tree, view);
        }
        let one = self.views.view_mut(view);
        (one.root, one.worn) = (node, worn);
        self.redraw(out, tree, view, false);
    }

    /// Takes a view out of the tree, with those inside it. Their state stays. Says whether there is any.
    fn sleep(&mut self, out: &mut impl Outside, tree: &mut Tree, v: u32) -> bool {
        let view = self.views.view_mut(v);
        view.stale = true;
        let mut any = view.scope.is_some();
        let _ = tree.remove(std::mem::replace(&mut view.root, NONE));
        for at in 0..self.views.view(v).parts.len() {
            let part = &mut self.views.view_mut(v).parts[at];
            let (node, of, means) = (part.node, part.of, part.means);
            part.node = NONE;
            let _ = tree.remove(node);
            if of == NONE {
                continue;
            }
            if means == Means::View {
                any |= self.sleep(out, tree, of);
                continue;
            }
            let rows = self.views.lists[of as usize].as_mut().expect("its rows");
            (rows.node, rows.list) = (NONE, None);
            for row in 0..rows.len() {
                let view = self.views.rows(of).view(row);
                any |= view != NONE && self.sleep(out, tree, view);
            }
        }
        self.views.taps.retain(|it| it.1 != v);
        any
    }
}
