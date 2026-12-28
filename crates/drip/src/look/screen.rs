//! The screen with everything that arranges it, why somebody can't see a part, and what was drawn again.

use super::{Look, Sight, view_named};
use crate::app::App;
use crate::json;
use crate::seen::{self, Told};
use drip_compiler::Built;
use drip_engine::layout::{Color, Content, Id, Shown, WINDOW};
use drip_engine::window::{Cost, Part, lines_of};
use std::collections::HashMap;

struct Row {
    /// How many rows are around it.
    depth: usize,
    from: String,
    place: [i32; 4],
    /// Such as `button "Add", disabled`, or `row`.
    what: String,
    /// Why nobody can see it.
    why: Option<String>,
}

/// The parts of the screen and what is around them.
pub struct Tree<'a, 'b> {
    app: &'a App,
    built: &'a Built<'b>,
    sight: &'a Sight,
    /// For each of those the one around it.
    around: Vec<Option<usize>>,
}

impl<'a, 'b> Tree<'a, 'b> {
    pub fn new(app: &'a App, built: &'a Built<'b>, sight: &'a Sight) -> Self {
        let mut around = vec![];
        // Those that are open, from the outside in.
        let mut open: Vec<usize> = vec![];
        for (i, (laid, _)) in sight.laid.iter().enumerate() {
            open.truncate(laid.depth);
            around.push(open.last().copied());
            open.push(i);
        }
        Tree {
            app,
            built,
            sight,
            around,
        }
    }

    pub fn line(&self, i: usize) -> String {
        seen::drawn(self.app, self.built, &self.sight.laid[i].1).0
    }

    pub fn is_private(&self, i: usize) -> bool {
        seen::drawn(self.app, self.built, &self.sight.laid[i].1).1
    }

    pub fn place(&self, i: usize) -> [i32; 4] {
        self.sight.laid[i].0.place
    }

    /// It and those around it.
    pub fn holders(&self, i: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(i), |&i| self.around[i])
    }

    pub fn node(&self, i: usize) -> Option<&Shown> {
        self.sight.nodes.get(&self.sight.laid[i].0.node)
    }

    /// The place of a node in `Sight::laid`.
    pub fn at(&self, node: Id) -> Option<usize> {
        self.sight.laid.iter().position(|it| it.0.node == node)
    }

    /// All that is inside of it.
    pub fn inside(&self, i: usize) -> std::ops::Range<usize> {
        let depth = self.sight.laid[i].0.depth;
        let later = self.sight.laid[i + 1..].iter();
        i + 1..i + 1 + later.take_while(|it| it.0.depth > depth).count()
    }

    pub fn opacity(&self, i: usize) -> f64 {
        self.node(i).map_or(1.0, |it| f64::from(it.look.opacity))
    }

    /// Its text is empty.
    pub fn is_empty(&self, i: usize) -> bool {
        match self.node(i).and_then(|it| it.content.as_ref()) {
            Some(Content::Text(text) | Content::Counting { words: text, .. }) => {
                text.pieces.iter().all(|it| it.text.trim().is_empty())
            }
            _ => false,
        }
    }

    /// It or something around it is disabled.
    pub fn is_off(&self, i: usize) -> bool {
        let off = |it: &Shown| {
            let field = matches!(&it.content, Some(Content::Input(input)) if !input.on);
            it.says.state & 8 != 0 || field
        };
        self.holders(i).any(|it| self.node(it).is_some_and(off))
    }

    /// A screen reader leaves it out.
    pub fn is_silent(&self, i: usize) -> bool {
        let silent = |it: &Shown| it.says.state & 16 != 0;
        self.holders(i).any(|it| self.node(it).is_some_and(silent))
    }

    /// Neither the script nor a finger moves it or what is around it.
    pub fn is_still(&self, i: usize) -> bool {
        let still = |it: &Shown| {
            let look = &it.look;
            look.shift == [0.0; 2] && look.turn == 0.0 && look.scale == 1.0 && it.follows.is_empty()
        };
        self.holders(i).all(|it| self.node(it).is_none_or(still))
    }

    /// The part around it that lies over the whole screen, such as a question.
    pub fn over_the_screen(&self, i: usize) -> Option<usize> {
        self.holders(i).find(|&it| self.is_over(it))
    }

    fn is_over(&self, i: usize) -> bool {
        self.node(i).is_some_and(|it| it.says.state & 32 != 0)
    }

    /// Something as large as the screen that only waits for a tap next to what lies over it.
    pub fn is_scrim(&self, i: usize) -> bool {
        self.over_the_screen(i).is_some() && self.place(i)[2..] == self.sight.size[..]
    }

    pub fn same_scroll(&self, a: usize, b: usize) -> bool {
        let of = |i: usize| {
            let mut around = self.holders(i).skip(1);
            around.find(|&it| self.node(it).is_some_and(|it| it.scroll.is_some()))
        };
        of(a) == of(b)
    }

    /// The part of it that the scrolls around it and the window leave to see.
    pub fn seen(&self, i: usize) -> Option<[i32; 4]> {
        let around = self.holders(i).skip(1);
        let mut around = around.filter(|&it| {
            let scrolls = self.node(it).is_some_and(|it| it.scroll.is_some());
            scrolls || self.sight.laid[it].0.node == WINDOW
        });
        around.try_fold(self.place(i), |own, it| {
            let place = self.place(it);
            let from = [0, 1].map(|axis| own[axis].max(place[axis]));
            let to =
                [0, 1].map(|axis| (own[axis] + own[axis + 2]).min(place[axis] + place[axis + 2]));
            let size = [to[0] - from[0], to[1] - from[1]];
            (size[0] > 0 && size[1] > 0).then_some([from[0], from[1], size[0], size[1]])
        })
    }

    /// Nothing between two parts hides the first one where the second one is.
    pub fn sees_through(&self, i: usize, other: usize) -> bool {
        let around: Vec<usize> = self.holders(i).collect();
        !self
            .holders(other)
            .any(|it| !around.contains(&it) && it > i && self.is_full(it))
            && !(i + 1..other).any(|it| {
                let place = self.place(other);
                let [x, y, width, height] = self.place(it);
                let over = x <= place[0]
                    && y <= place[1]
                    && x + width >= place[0] + place[2]
                    && y + height >= place[1] + place[3];
                over && !around.contains(&it) && self.is_full(it)
            })
    }

    /// Why somebody can't see all of a part, when that has a reason that can be told.
    fn why(&self, i: usize) -> Option<String> {
        let place = self.place(i);
        if place[2] == 0 || place[3] == 0 {
            return Some(self.no_room(i, usize::from(place[2] != 0)));
        }
        self.out_of_sight(i)
            .or_else(|| self.invisible(i))
            .or_else(|| self.covered(i))
            .or_else(|| self.shortened(i))
    }

    fn no_room(&self, i: usize, axis: usize) -> String {
        let empty = match self.node(i).and_then(|it| it.content.as_ref()) {
            Some(Content::Text(text) | Content::Counting { words: text, .. }) => {
                text.pieces.iter().all(|it| it.text.is_empty())
            }
            _ => false,
        };
        if empty && !self.is_private(i) {
            return "no room: its text is empty".into();
        }
        let size = |i: usize| self.place(i)[2 + axis];
        let mut child = i;
        let holder = self.holders(i).skip(1).find(|&holder| {
            let has = size(holder) > 0;
            if !has {
                child = holder;
            }
            has
        });
        let long = ["wide", "tall"][axis];
        let Some(holder) = holder else {
            return format!("no room: nothing around it is {long}");
        };
        let of = &self.sight.laid[holder].0;
        let kind = of.holds.unwrap_or("part");
        let head = format!(
            "no room: the {kind} at {} is {} {long}",
            self.line(holder),
            size(holder)
        );
        // Only those along the way take room from each other.
        let along = (kind == "row") == (axis == 0) && kind != "stack";
        let others = (0..self.around.len()).filter(|&it| self.around[it] == Some(holder));
        let largest = others.filter(|&it| it != child).max_by_key(|&it| size(it));
        match largest.filter(|&it| along && size(it) > 0) {
            Some(it) if size(it) >= size(holder) => {
                format!("{head}, and {} takes all of it", self.line(it))
            }
            Some(it) => format!("{head}, and {} takes {} of it", self.line(it), size(it)),
            None => format!("{head}, but nothing says how {long} this is"),
        }
    }

    pub fn out_of_sight(&self, i: usize) -> Option<String> {
        let own = self.place(i);
        for holder in self.holders(i).skip(1) {
            let scrolls = self.node(holder).and_then(|it| it.scroll);
            let is_window = self.sight.laid[holder].0.node == WINDOW;
            if scrolls.is_none() && !is_window {
                continue;
            }
            let shows = self.place(holder);
            let far = [0, 1].map(|axis| {
                let before = shows[axis] - (own[axis] + own[2 + axis]);
                let after = own[axis] - (shows[axis] + shows[2 + axis]);
                (before, after)
            });
            let names = [["left of", "right of"], ["above", "below"]];
            let found = (0..2).find_map(|axis| match far[axis] {
                (before, _) if before >= 0 => Some((names[axis][0], before)),
                (_, after) if after >= 0 => Some((names[axis][1], after)),
                _ => None,
            });
            if let Some((way, far)) = found {
                let of = match is_window {
                    true => "the window".to_string(),
                    false => format!("what the scroll at {} shows", self.line(holder)),
                };
                let far = if far == 0 {
                    "just ".into()
                } else {
                    format!("{far} ")
                };
                return Some(format!("out of sight: {far}{way} {of}"));
            }
        }
        None
    }

    pub fn invisible(&self, i: usize) -> Option<String> {
        let is = |it: &usize| self.node(*it).is_some_and(|it| it.look.opacity == 0.0);
        let holder = self.holders(i).find(is)?;
        Some(match holder == i {
            true => "invisible: its `opacity` is 0".into(),
            false => format!("invisible: the `opacity` at {} is 0", self.line(holder)),
        })
    }

    /// Something that comes later has a full colour and is over all of it.
    pub fn covered(&self, i: usize) -> Option<String> {
        let own = self.place(i);
        // What is inside of it comes first.
        let cover = (self.inside(i).end..self.sight.laid.len()).find(|&other| {
            let [x, y, width, height] = self.place(other);
            let over = x <= own[0]
                && y <= own[1]
                && x + width >= own[0] + own[2]
                && y + height >= own[1] + own[3];
            over && self.is_full(other)
        })?;
        Some(format!("covered by {}", self.line(cover)))
    }

    /// Nothing can be seen through it.
    fn is_full(&self, i: usize) -> bool {
        let Some(node) = self.node(i) else {
            return false;
        };
        let look = &node.look;
        let moves = look.shift != [0.0; 2] || look.turn != 0.0 || look.scale < 1.0;
        let resolve = |c: Color| match c {
            Color::None => 0,
            Color::Is(color) => color,
            Color::Named(at) => self.sight.colors.get(at as usize).copied().unwrap_or(0),
            Color::Shader(_) => 0,
        };
        let color = match look.fill {
            Color::Shader(at) => self
                .sight
                .paints
                .get(at as usize)
                .map_or(0, |p| resolve(p.fallback)),
            other => resolve(other),
        };
        let clear = |it: usize| self.node(it).is_some_and(|it| it.look.opacity < 1.0);
        color >> 24 == 0xff && !moves && !self.holders(i).any(clear)
    }

    fn shortened(&self, i: usize) -> Option<String> {
        let (Content::Text(text) | Content::Counting { words: text, .. }) =
            self.node(i)?.content.as_ref()?
        else {
            return None;
        };
        let needs = lines_of(text, self.place(i)[2]);
        (text.lines > 0 && needs > i32::from(text.lines) && !self.is_private(i)).then(|| {
            let lines = crate::count(usize::from(text.lines), "line");
            format!("cut after {lines}, and all of it needs {needs}")
        })
    }
}

fn rows(look: &Look, sight: &Sight) -> Vec<Row> {
    let tree = Tree::new(look.app, look.built, sight);
    let parts: HashMap<Id, Told> = (look.seen.parts.iter())
        .map(|it| (it.0.node, seen::told(look.app, look.built, it)))
        .collect();
    // A person sees a button with its text as one thing, so nothing inside of it has a row.
    let is_one = |part: &Part| part.text.as_ref().is_some_and(|it| it.0 != part.node);
    let whole: Vec<Id> = (look.seen.parts.iter())
        .filter(|it| is_one(&it.0))
        .map(|it| it.0.node)
        .collect();
    let mut rows = vec![];
    let mut depths: Vec<usize> = vec![];
    for (i, (laid, _)) in sight.laid.iter().enumerate() {
        let around = tree.around[i].map_or(0, |it| depths[it]);
        let mut holders = tree.holders(i).skip(1);
        let hidden = holders.any(|it| whole.contains(&sight.laid[it].0.node));
        let part = parts.get(&laid.node);
        let mut what = match (part, laid.holds) {
            (Some(part), _) => part.what.join(", "),
            (None, Some(kind)) if !hidden && laid.node != WINDOW => kind.into(),
            _ => {
                depths.push(around);
                continue;
            }
        };
        if let Some(key) = &laid.shared {
            what.push_str(&format!(", shared {key:?}"));
        }
        depths.push(around + 1);
        rows.push(Row {
            depth: around,
            from: tree.line(i),
            place: laid.place,
            what,
            why: part.and_then(|_| tree.why(i)),
        });
    }
    rows
}

/// A view, why it was drawn again, and how often.
type Again<'a> = (&'a String, &'a String, usize);

/// For each step the views that were drawn again. The same ones for the same reason are one. One that is new was never there before.
fn again(steps: &[Cost]) -> Vec<(&str, Vec<Again<'_>>)> {
    let mut all = vec![];
    for step in steps {
        let mut each: Vec<Again> = vec![];
        for (name, why) in step.drawn.iter() {
            // What the language draws for a `page` isn't a view that somebody wrote.
            if why == "it's new" || name.starts_with("page_") {
                continue;
            }
            match each.iter_mut().find(|it| (it.0, it.1) == (name, why)) {
                Some(it) => it.2 += 1,
                None => each.push((name, why, 1)),
            }
        }
        if !each.is_empty() {
            all.push((&*step.what, each));
        }
    }
    all
}

pub fn text(look: &mut Look) -> String {
    let Some(sight) = look.sight.take() else {
        return "No screen is open\n".into();
    };
    let rows = rows(look, &sight);
    if rows.is_empty() {
        return "No screen is open\n".into();
    }
    let place = |it: &Row| {
        let [x, y, width, height] = it.place;
        format!("{x},{y} {width}x{height}")
    };
    let from = rows
        .iter()
        .map(|it| it.from.chars().count())
        .max()
        .unwrap_or(0);
    let wide = rows.iter().map(|it| place(it).len()).max().unwrap_or(0);
    let mut out = String::new();
    for row in &rows {
        let deep = row.depth * 2;
        let what = look.cut(&row.what);
        let line = format!(
            "{:from$}  {:wide$}  {:deep$}{what}",
            row.from,
            place(row),
            ""
        );
        out += line.trim_end();
        out += "
";
        if let Some(why) = &row.why {
            let deep = from + wide + deep + 6;
            out += &format!("{:deep$}{why}\n", "");
        }
    }
    let steps = look.seen.costs.take().unwrap_or_default();
    let again = again(&steps);
    if !again.is_empty() {
        out += "\nDrawn again:\n";
    }
    for (step, each) in again {
        out += &format!("  {}\n", look.cut(step));
        for (name, why, times) in each {
            let at = view_named(look, name).map_or(String::new(), |it| format!(" of {it}"));
            let times = if times > 1 {
                format!(", {times} times")
            } else {
                String::new()
            };
            out += &format!("    {name}{at}{times}: {why}\n");
        }
    }
    out
}

pub fn json(look: &mut Look) -> String {
    let Some(sight) = look.sight.take() else {
        return "\"screen\":null,\"drawn_again\":[]".into();
    };
    let rows = rows(look, &sight);
    let rows = rows.iter().map(|it| {
        let [x, y, width, height] = it.place;
        format!(
            "{{\"depth\":{},\"from\":{},\"x\":{x},\"y\":{y},\"width\":{width},\"height\":{height},\"what\":{},\"why\":{}}}",
            it.depth,
            json::text(&it.from),
            json::text(&look.cut(&it.what)),
            json::or_null(it.why.as_deref())
        )
    });
    let rows = json::list(rows);
    let steps = look.seen.costs.take().unwrap_or_default();
    let again = again(&steps);
    let again = again.iter().flat_map(|(step, each)| {
        each.iter().map(|(name, why, times)| {
            format!(
                "{{\"step\":{},\"view\":{},\"at\":{},\"times\":{times},\"why\":{}}}",
                json::text(&look.cut(step)),
                json::text(name),
                json::or_null(view_named(look, name).as_deref()),
                json::text(why)
            )
        })
    });
    let again = json::list(again);
    format!("\"screen\":{rows},\"drawn_again\":{again}")
}
