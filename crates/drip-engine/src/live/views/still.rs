//! Pictures of a view that is on no screen, for `still` of the language. Each is drawn in views of its own, which take the place of those of
//! the screen for as long as that takes. So the screen doesn't change, and nothing of the picture stays.

use super::super::{Live, Outside, Task, Value, Wait};
use super::*;
use crate::layout::{Content, Measure, Paragraph, Window};
use drip_code::views::Draws;

/// The longest side in units, and the most pixels, which take four bytes each.
pub(super) const LONGEST: f64 = 4_000.0;
pub(super) const MOST_PIXELS: i64 = 16_000_000;

/// The bit of `Says::state` for what no screen reader says.
const HIDDEN: u8 = 16;

/// How the phone shows things, for a picture as on its screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scale {
    /// Pixels for one unit.
    pub unit: f32,
    pub font_scale: f32,
    /// The short side of the display in pixels. 0 when nobody knows.
    pub short_side: i32,
    pub right_to_left: bool,
}

/// What pictures are drawn on.
pub trait Paper: Measure {
    fn scale(&mut self) -> Scale;
    /// How large this image is in pixels. It's loaded right now.
    fn image(&mut self, source: &str) -> Option<[i32; 2]>;
    /// Draws a block of docs/screen.md, and gives the name of the file with the picture, as an `Image` has it.
    fn paint(&mut self, size: [i32; 2], block: &[u8]) -> Result<String, String>;
}

/// A picture that a task asked for.
pub(super) struct Asked {
    /// The function that tells the page, as for a screen.
    shows: Held,
    version: u64,
    size: [f64; 2],
    dark: bool,
    /// The call that waits for it. Until the task has asked, it's `None`.
    call: Option<u64>,
}

/// Only for the views of a picture.
pub(super) struct Still {
    /// Those of the screen, which come back after it.
    behind: Box<Views>,
    /// Something in it had a bug or has nowhere to be.
    failed: bool,
    /// It shows something that is `private`.
    private: bool,
}

impl Views {
    /// Another picture. The task that told it asks for it next.
    pub(super) fn asks_still(&mut self, told: &Tale, line: usize, version: u64) {
        use drip_code::told::still::{DARK, HEIGHT, SCREEN, WIDTH};
        if let Some(shows) = told.held(line, SCREEN) {
            self.stills.push(Asked {
                shows,
                version,
                size: [told.num(line, WIDTH), told.num(line, HEIGHT)],
                dark: told.is_true(line, DARK),
                call: None,
            });
        }
    }

    /// The task waits with this call now, or can't.
    pub(in crate::live) fn still_waits(&mut self, call: Option<u64>) {
        match (self.stills.last_mut(), call) {
            (Some(asked), Some(_)) => asked.call = call,
            _ => _ = self.stills.pop(),
        }
    }

    /// Whether the last picture is one that no task waits for yet.
    pub(in crate::live) fn has_new_still(&self) -> bool {
        self.stills.last().is_some_and(|it| it.call.is_none())
    }

    pub fn has_stills(&self) -> bool {
        !self.stills.is_empty()
    }

    pub(super) fn is_still(&self) -> bool {
        self.still.is_some()
    }

    pub(super) fn still_failed(&mut self) {
        if let Some(still) = &mut self.still {
            still.failed = true;
        }
    }

    /// Something `private` is drawn.
    pub(in crate::live) fn shows_private(&mut self) {
        if let Some(still) = &mut self.still {
            still.private = true;
        }
    }

    pub(super) fn behind(&self) -> Option<&Views> {
        self.still.as_ref().map(|it| &*it.behind)
    }

    pub(super) fn behind_mut(&mut self) -> Option<&mut Views> {
        self.still.as_mut().map(|it| &mut *it.behind)
    }

    pub(super) fn stills_held(&self, each: &mut dyn FnMut(Held)) {
        self.stills.iter().for_each(|it| each(it.shows));
    }

    pub(super) fn stills_need(&self, version: u64) -> bool {
        self.stills.iter().any(|it| it.version == version)
    }
}

/// What the script gets, in the order of the fields of `StillDrawn`.
pub(super) struct Drawn {
    pub(super) wrong: String,
    pub(super) image: String,
    pub(super) words: String,
    pub(super) spots: Vec<Value>,
}

impl Drawn {
    pub(super) fn wrong(why: &str) -> Drawn {
        Drawn {
            wrong: why.into(),
            image: String::new(),
            words: String::new(),
            spots: vec![],
        }
    }

    pub(super) fn values(self) -> Vec<Value> {
        let texts = [self.wrong, self.image, self.words].map(Value::Text);
        let all = texts.into_iter().chain([Value::List(self.spots)]);
        vec![Value::Record(all.collect())]
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Draws the picture that was asked first, and gives it to its task. Says whether there was one. Between frames, with a screen or without.
    /// There is no `paper` where nobody can draw one.
    pub fn draw_still(&mut self, out: &mut impl Outside, paper: Option<&mut dyn Paper>) -> bool {
        if !self.views.measures.is_empty() {
            let asked = self.views.measures.remove(0);
            let waits =
                |t: &Task, call: u64| matches!(t.wait, Wait::Call(number) if number == call);
            let is_waited_for = |call: &u64| self.tasks.iter().any(|t| waits(t, *call));
            let Some(call) = asked.call.filter(is_waited_for) else {
                return true;
            };
            let values = match paper {
                Some(paper) => self.measure_asked(paper, &asked),
                None => vec![Value::Record(vec![
                    Value::Num(0.0),
                    Value::Num(0.0),
                    Value::Int(0),
                ])],
            };
            self.answer(out, call, values);
            return true;
        }
        if self.views.stills.is_empty() {
            return false;
        }
        let asked = self.views.stills.remove(0);
        let waits = |t: &Task, call: u64| matches!(t.wait, Wait::Call(number) if number == call);
        let is_waited_for = |call: &u64| self.tasks.iter().any(|t| waits(t, *call));
        let Some(call) = asked.call.filter(is_waited_for) else {
            return true;
        };
        let drawn = match paper {
            Some(paper) => self.still(out, paper, &asked),
            None => Err("nothing here draws a picture".into()),
        };
        let values = drawn.unwrap_or_else(|why| Drawn::wrong(&why)).values();
        self.answer(out, call, values);
        true
    }

    fn still(
        &mut self,
        out: &mut impl Outside,
        paper: &mut dyn Paper,
        asked: &Asked,
    ) -> Result<Drawn, String> {
        let scale = paper.scale();
        let fits = |it: f64| (1.0..=LONGEST).contains(&it);
        if !asked.size.into_iter().all(fits) {
            return Err(format!(
                "a picture is from 1 to {LONGEST} units long and wide"
            ));
        }
        let size = asked
            .size
            .map(|it| ((it * f64::from(scale.unit)).round() as i32).max(1));
        if i64::from(size[0]) * i64::from(size[1]) > MOST_PIXELS {
            return Err("the picture has too many pixels".into());
        }
        let window = Window {
            width: size[0],
            height: size[1],
            unit: scale.unit,
            font_scale: scale.font_scale,
            free_edges: [0; 4],
            keyboard: 0,
            dark: asked.dark,
            // It's drawn as it is in the end.
            less_motion: true,
            right_to_left: scale.right_to_left,
            short_side: scale.short_side,
        };
        let fresh = Views::new(&mut self.vm);
        let behind = Box::new(std::mem::replace(&mut self.views, fresh));
        self.views.looks.ask(behind.looks.asked());
        self.views.display_override = behind.display_override;
        self.views.warn_canvas = behind.warn_canvas;
        self.views.still = Some(Still {
            behind,
            failed: false,
            private: false,
        });
        self.views.raw_window = Some(window);
        self.apply_display_window();
        let new = self.new_screen(Some(asked.shows), asked.version);
        self.views.screens.extend(new);
        let drawn = self.paint_still(out, paper, size);
        while let Some(screen) = self.views.screens.pop() {
            self.drop_view(out, screen.view);
        }
        let still = self.views.still.take().expect("it's put there above");
        let (arranges, painted, drawn_views) =
            (self.views.arranges, self.views.painted, self.views.drawn);
        let to_plugins = std::mem::take(&mut self.views.to_plugins);
        self.views = *still.behind;
        self.views.arranges += arranges;
        self.views.painted += painted;
        self.views.drawn += drawn_views;
        self.views.to_plugins.extend(to_plugins);
        self.tidy(out);
        drawn
    }

    /// Draws what is in the views of a picture, and reads what it shows.
    fn paint_still(
        &mut self,
        out: &mut impl Outside,
        paper: &mut dyn Paper,
        size: [i32; 2],
    ) -> Result<Drawn, String> {
        let wrong = |why| format!("the picture can't be laid out: {why:?}");
        let mut block = self.present(out, paper).map_err(wrong)?;
        let images = self.views.images()?;
        let mut resized = false;
        for (node, source) in &images {
            // One that isn't there has no size, as on a screen.
            if let Some(size) = paper.image(source)
                && let Some(node) = node
            {
                let tree = self.views.tree.as_mut().expect("it's there between frames");
                let _ = tree.set_own_size(*node, size);
                resized = true;
            }
        }
        if resized {
            // All of it once more, because a picture gets one block.
            let tree = self.views.tree.as_mut().expect("it's there between frames");
            tree.begin_again();
            block = self.present(out, paper).map_err(wrong)?;
        }
        let still = self.views.still.as_ref().expect("a picture is drawn");
        if still.failed || !self.shows_something() {
            return Err("the view has a bug, or nothing is in it".into());
        }
        if still.private {
            return Err("the view shows something that is private".into());
        }
        let spots = self.views.spots();
        let tree = self.views.tree.as_ref().expect("it's there between frames");
        let words = words_in(tree, WINDOW);
        Ok(Drawn {
            wrong: String::new(),
            image: paper.paint(size, &block)?,
            words,
            spots,
        })
    }
}

impl Views {
    /// The images in the tree and where they come from.
    fn images(&self) -> Result<Vec<(Option<Id>, String)>, String> {
        let tree = self.tree.as_ref().expect("it's there between frames");
        let mut images = vec![];
        let mut open = vec![WINDOW];
        while let Some(node) = open.pop() {
            open.extend(tree.kids(node));
            match tree.content_of(node) {
                Some(Content::Image { source, .. }) => images.push((Some(node), source.clone())),
                Some(Content::Text(paragraph)) => {
                    for piece in &paragraph.pieces {
                        if let Some(picture) = &piece.picture {
                            images.push((None, picture.source.clone()));
                        }
                    }
                }
                Some(Content::Phone { .. }) => {
                    return Err("a picture can't show a native view of a plugin".into());
                }
                _ => {}
            }
        }
        Ok(images)
    }

    /// Each part with a `mark` inside `root` (or the whole window), with positions relative to `origin` in units.
    pub(super) fn spots_in(&self, tree: &Tree, root: Id, origin: [i32; 2]) -> Vec<Value> {
        let unit = f64::from(tree.unit().max(f32::MIN_POSITIVE));
        let mut spots = vec![];
        let mut open = vec![root];
        while let Some(node) = open.pop() {
            open.extend(tree.kids(node).iter().rev());
            let Some(mark) = self.part_marks.get(&node) else {
                continue;
            };
            let (Some([x, y]), Some([width, height])) = (tree.in_window(node), tree.size(node))
            else {
                continue;
            };
            // A text and a number have a letter before them, which tells them apart.
            let mark = mark.split_once(':').map_or(&**mark, |it| it.1);
            let units = |pixels: i32| Value::Num(f64::from(pixels) / unit);
            spots.push(Value::Record(vec![
                Value::Text(mark.into()),
                Value::Text(words_in(tree, node)),
                Value::Record(vec![
                    units(x - origin[0]),
                    units(y - origin[1]),
                    units(width),
                    units(height),
                ]),
            ]));
        }
        spots
    }

    /// Each part with a `mark`, from the outside in: its mark, its words and where it is, in units.
    fn spots(&self) -> Vec<Value> {
        let tree = self.tree.as_ref().expect("it's there between frames");
        self.spots_in(tree, WINDOW, [0, 0])
    }
}

/// What a screen reader would say about a part, in the order of reading.
pub(super) fn words_in(tree: &Tree, node: Id) -> String {
    let mut words = vec![];
    let mut open = vec![node];
    while let Some(node) = open.pop() {
        if let Some(says) = tree.says(node) {
            if says.state & HIDDEN != 0 {
                continue;
            }
            if !says.label.is_empty() {
                words.push(says.label.clone());
                continue;
            }
        }
        match tree.content_of(node) {
            Some(Content::Text(it) | Content::Counting { words: it, .. }) => words.push(all_of(it)),
            Some(Content::Input(it)) if !it.is_hidden() => words.push(if it.value.is_empty() {
                it.hint.clone()
            } else {
                it.value.clone()
            }),
            _ => open.extend(tree.kids(node).iter().rev()),
        }
    }
    words.retain(|it| !it.trim().is_empty());
    words.join(", ")
}

fn all_of(paragraph: &Paragraph) -> String {
    paragraph.pieces.iter().map(|it| &*it.text).collect()
}
