//! How a part comes and goes. A new one is sent as it begins and again as it is, with a motion, both in one block. One that is gone stays
//! with the renderer until its motion has ended, which the engine's own clock says. So the renderer needs to know nothing of this.

use super::wire::{Color, Look, Motion, Wire};
use super::write::{change, near, start};
use super::{Id, Refused, Tree, slot};

/// How much smaller a part is that starts to grow.
const SMALL: f32 = 0.8;

/// The longest motion, in milliseconds.
pub const LONGEST: i64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Way {
    #[default]
    None,
    /// Only a box can fade or grow, because nothing else has a look.
    Fade,
    /// Only the shade of an `above` fades; what lies in it keeps its opacity and moves by its own way.
    FadeShade,
    Grow,
    /// From below, by its own height.
    Slide,
    /// From the reading end, by its own width (right in LTR, left in RTL).
    SlideEnd,
    /// Keeps a departing page visible in place while the arriving page enters on top.
    Hold,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Ways {
    pub enter: Way,
    pub exit: Way,
    /// The place of their motion in the table.
    pub motion: u16,
}

impl Ways {
    pub(super) fn any(self) -> bool {
        (self.enter, self.exit) != (Way::None, Way::None)
    }
}

impl Tree {
    /// They count for a part that [`comes`](Self::comes) or [`goes`](Self::goes), and not for one that only scrolls into view.
    pub fn set_ways(&mut self, id: Id, ways: Ways) -> Result<(), Refused> {
        let n = self.known(id)?;
        if self.paint[n].ways != ways {
            self.paint[n].ways = ways;
            self.shown_or_not(id);
        }
        Ok(())
    }

    /// This new node wasn't on a screen that could be seen already.
    pub fn comes(&mut self, id: Id) -> Result<(), Refused> {
        let n = self.known(id)?;
        self.paint[n].comes = true;
        Ok(())
    }

    /// This node and all in it are about to be removed for good.
    pub fn goes(&mut self, id: Id) -> Result<(), Refused> {
        self.known(id)?;
        let mut left = vec![id];
        while let Some(id) = left.pop() {
            self.paint[slot(id)].goes = true;
            left.extend(&self.nodes[slot(id)].kids);
        }
        Ok(())
    }

    /// The time, in milliseconds.
    pub fn set_now(&mut self, now: i64) {
        self.now = now;
    }

    /// When the next part that is gone has to leave the renderer too, by a `present`.
    pub fn next_end(&self) -> Option<i64> {
        self.leaving.iter().map(|it| it.1).min()
    }

    /// Those that have moved out. When the clock was turned back, nobody knows, and all have.
    pub(super) fn take_ended(&mut self, ended: &mut Vec<Id>) {
        let now = self.now;
        let paint = &mut self.paint;
        self.leaving.retain(|&(id, end)| {
            let waits = now < end && end <= now + LONGEST;
            if !waits {
                paint[slot(id)].leaving = false;
                paint[slot(id)].goes = false;
                ended.push(id);
            }
            waits
        });
    }

    /// The look and the place that a way starts or ends with.
    fn far(&self, n: usize, way: Way) -> (Option<Look>, Option<[i32; 4]>) {
        let paint = &self.paint[n];
        let is_box = self.part(n) == 1;
        let look = || paint.look.now.as_deref().cloned().unwrap_or_default();
        match way {
            Way::Fade if is_box || self.can_fade(n) => (
                Some(Look {
                    opacity: 0.0,
                    ..look()
                }),
                None,
            ),
            Way::FadeShade if is_box => {
                let current = look();
                let fill = match current.fill {
                    Color::Is(argb) => Color::Is(argb & 0x00ff_ffff),
                    other => other,
                };
                (
                    Some(Look {
                        fill,
                        ..current
                    }),
                    None,
                )
            }
            Way::Grow if is_box => {
                let mut look = Look {
                    opacity: 0.0,
                    ..look()
                };
                look.scale *= SMALL;
                (Some(look), None)
            }
            Way::Slide => {
                let down = |[x, y, width, height]: [i32; 4]| {
                    [x, near(y.saturating_add(height)), width, height]
                };
                (None, paint.place.map(down))
            }
            Way::SlideEnd => {
                let side = |[x, y, width, height]: [i32; 4]| {
                    let dx = if self.right_to_left { -width } else { width };
                    [near(x.saturating_add(dx)), y, width, height]
                };
                (None, paint.place.map(side))
            }
            Way::Hold => (None, None),
            _ => (None, None),
        }
    }

    fn write_far(&mut self, n: usize, way: Way, motion: u16, out: &mut Vec<u8>) {
        let (id, motion) = (self.nodes[n].id, self.in_table(motion));
        let (look, place) = self.far(n, way);
        if let Some(look) = look {
            self.colors_used = self.colors_used.max(look.colors());
            start(out, change::LOOK, id);
            look.put(out);
            motion.put(out);
        }
        if let Some(place) = place {
            start(out, change::PLACE, id);
            place.put(out);
            motion.put(out);
        }
    }

    /// Where a new node starts from. After this it goes where it belongs.
    pub(super) fn write_enter(&mut self, n: usize, out: &mut Vec<u8>) {
        let Ways { enter, motion, .. } = self.paint[n].ways;
        let motion = self.in_table(motion);
        self.write_far(n, enter, 0, out);
        let id = self.nodes[n].id;
        let (look, place) = self.far(n, enter);
        if look.is_some() {
            start(out, change::LOOK, id);
            self.paint[n]
                .look
                .now
                .as_deref()
                .unwrap_or(&Look::default())
                .put(out);
            motion.put(out);
        }
        if place.is_some() {
            start(out, change::PLACE, id);
            self.paint[n].place.expect("it has one").put(out);
            motion.put(out);
        }
    }

    /// Sends a node that is gone on its way out, when it has one. Says whether the renderer keeps it for that.
    pub(super) fn write_exit(&mut self, n: usize, out: &mut Vec<u8>) -> bool {
        let paint = &self.paint[n];
        if paint.leaving {
            return true;
        }
        if self.nodes[n].alive || !paint.goes || paint.ways.exit == Way::None {
            return false;
        }
        let page_exit = paint.page_exit;
        let root = self.nodes[n].id;
        let mut exiting = Vec::new();
        let mut left = vec![root];
        while let Some(id) = left.pop() {
            let n = slot(id);
            if self.nodes[n].alive {
                // It only is in here until it's put somewhere else.
                continue;
            }
            left.extend(&self.paint[n].kids);
            exiting.push(id);
        }
        let mut longest = 0;
        for &id in &exiting {
            let n = slot(id);
            if !page_exit || id == root {
                let Ways { exit, motion, .. } = self.paint[n].ways;
                if exit != Way::None {
                    let (had_follows, has_other_follows) =
                        self.paint[n].moves.as_ref().map_or((false, false), |m| {
                            (
                                !m.follows_sent.is_empty(),
                                m.follows_sent.iter().any(|it| {
                                    !matches!(
                                        it.what,
                                        super::Changes::Across | super::Changes::Down
                                    )
                                }),
                            )
                        });
                    if had_follows
                        && matches!(
                            exit,
                            Way::Slide | Way::SlideEnd | Way::Fade | Way::FadeShade | Way::Grow
                        )
                    {
                        start(out, change::FOLLOW, id);
                        0u8.put(out);
                        if let Some(moves) = &mut self.paint[n].moves {
                            moves.follows_sent.clear();
                        }
                    }
                    self.write_far(n, exit, motion, out);
                    if had_follows
                        && has_other_follows
                        && matches!(exit, Way::Slide | Way::SlideEnd)
                    {
                        let look = self.paint[n]
                            .look
                            .now
                            .as_deref()
                            .cloned()
                            .unwrap_or_default();
                        self.colors_used = self.colors_used.max(look.colors());
                        start(out, change::LOOK, id);
                        look.put(out);
                        self.in_table(motion).put(out);
                    }
                    longest = longest.max(self.length(motion));
                }
            }
        }
        if longest == 0 {
            return false;
        }
        // Hide the exiting subtree from screen readers, Tab and fingers from the first frame.
        start(out, change::SAYS, root);
        super::wire::Says {
            role: super::Role::None,
            state: 24,
            label: String::new(),
            value: String::new(),
        }
        .put(out);
        // Stop input after follows and exit motions so dragged parts leave from where the finger let go.
        for &id in &exiting {
            let n = slot(id);
            if self.paint[n].hears.now != 0 {
                start(out, change::HEARS, id);
                0u16.put(out);
            }
            if self.typing == Some(id) {
                self.typing = None;
                start(out, change::FOCUS, 0);
            }
        }
        self.paint[n].leaving = true;
        self.leaving.push((root, self.now + longest));
        true
    }

    /// How long a motion of the table takes, in milliseconds.
    pub(super) fn length(&self, motion: u16) -> i64 {
        let at = usize::from(motion).checked_sub(1);
        match at.and_then(|at| self.motions.now.get(at)) {
            Some(Motion::Time { ms, .. }) => (ms.ceil() as i64).clamp(0, LONGEST),
            Some(Motion::Spring { stiffness, damping }) => spring_ms(*stiffness, *damping),
            None => 0,
        }
    }
}

/// How long a spring of mass 1 takes to settle within a thousandth of the way, capped at 10 seconds. Matches the renderer.
pub fn spring_ms(stiffness: f32, damping: f32) -> i64 {
    let pull = stiffness.sqrt();
    let ratio = damping / (2.0 * pull);
    let slowest = if ratio <= 1.0 {
        ratio * pull
    } else {
        stiffness / (ratio * pull + pull * (ratio * ratio - 1.0).sqrt())
    };
    let seconds = if slowest > 0.0 && slowest.is_finite() {
        (7.0 / slowest).min(10.0)
    } else {
        10.0
    };
    ((seconds * 1000.0).ceil() as i64).clamp(1, LONGEST)
}
