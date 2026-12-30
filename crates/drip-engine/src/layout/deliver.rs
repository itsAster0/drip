//! What the user did, on its way from the renderer to the script.

use super::wire::{Event, Mistake};
use super::{Content, Kind, Tree, hears};

impl Tree {
    /// Reads one block of `deliver` and checks it. What the renderer already shows is taken over here: the size of the window,
    /// what was typed and the size of a picture.
    ///
    /// The renderer doesn't wait for the engine. So the node of an event can be gone, or doesn't hear it any more. That is no
    /// mistake, and there is nothing to do.
    pub fn deliver(&mut self, bytes: &[u8]) -> Result<Option<Event>, Mistake> {
        let mut event = Event::read(bytes)?;
        // Forwards is where reading goes, as for everything that the tree places.
        if self.right_to_left
            && let Event::Drag { by, speed, .. } = &mut event
        {
            by[0] = -by[0];
            speed[0] = -speed[0];
        }
        let id = match event {
            Event::Back | Event::Backs { .. } | Event::Captured { .. } => return Ok(Some(event)),
            Event::Window(ref window) => {
                let resized = self.window != [0, 0] && self.window != [window.width, window.height];
                let keyboard_changed = self.window != [0, 0]
                    && !resized
                    && !window.less_motion
                    && window.keyboard != self.last_keyboard;
                self.last_keyboard = window.keyboard;
                self.keyboard_move = keyboard_changed;
                if resized || window.less_motion {
                    self.drop_leaving_pages = true;
                }
                self.set_window(
                    window.width,
                    window.height,
                    window.unit,
                    window.right_to_left,
                );
                let [left, top, right, bottom] = window.free_edges;
                self.set_covered([left, top, right, bottom.max(window.keyboard)]);
                return Ok(Some(event));
            }
            Event::Long(node) | Event::Submit(node) | Event::Arrives(node) => node,
            Event::Tap { node, .. }
            | Event::Drag { node, .. }
            | Event::Scrolled { node, .. }
            | Event::Typed { node, .. }
            | Event::Focus { node, .. }
            | Event::Pictured { node, .. }
            | Event::Rests { node, .. }
            | Event::Link { node, .. }
            | Event::Offer { node, .. }
            | Event::Zoomed { node, .. }
            | Event::Called { node, .. }
            | Event::Passed { node, .. }
            | Event::Slipped { node, .. }
            | Event::Stands { node, .. }
            | Event::Selected { node, .. }
            | Event::Touched { node, .. }
            | Event::TappedTwice { node, .. }
            | Event::Dropped { node, .. }
            | Event::Strokes { node, .. } => node,
        };
        let Ok(n) = self.known(id) else {
            return Ok(None);
        };
        let (kind, paint) = (self.nodes[n].kind, &self.paint[n]);
        if !paint.made {
            return Ok(None);
        }
        let scrolls = matches!(kind, Some(Kind::Scroll { .. }));
        let bits = match event {
            Event::Tap { .. } => hears::TAP,
            Event::Long(_) => hears::LONG,
            Event::Drag { .. } => hears::DRAG_ACROSS | hears::DRAG_DOWN,
            Event::Rests { .. } | Event::Arrives(_) if !scrolls => {
                hears::DRAG_ACROSS | hears::DRAG_DOWN
            }
            Event::Scrolled { .. } => hears::SCROLLING,
            Event::Touched { .. } => hears::TOUCH,
            Event::TappedTwice { .. } => hears::TAP_TWICE,
            Event::Dropped { .. } => hears::TAKES,
            Event::Strokes { .. } => hears::STROKES,
            _ => 0,
        };
        let fits = match event {
            Event::Scrolled { .. } | Event::Passed { .. } | Event::Stands { .. } => scrolls,
            Event::Rests { .. } => kind.is_some(),
            // A button can have it from a keyboard, and a field in any way.
            Event::Focus { .. } if kind.is_some() => !scrolls,
            Event::Offer { .. } | Event::Zoomed { .. } | Event::Slipped { .. } => {
                kind.is_some() && !scrolls
            }
            Event::Link { .. } => matches!(paint.content.now, Some(Content::Text(_))),
            Event::Pictured { .. } => matches!(paint.content.now, Some(Content::Image { .. })),
            Event::Called { .. } => matches!(paint.content.now, Some(Content::Phone { .. })),
            _ if bits != 0 => kind.is_some() && !scrolls,
            _ => matches!(paint.content.now, Some(Content::Input(_))),
        };
        if !fits {
            return Err(Mistake {
                at: 1,
                what: "a node that can't send this event",
            });
        }
        let hears = bits == 0 || paint.hears.now & bits != 0;
        if let Event::Slipped { away, .. } = event {
            // No script hears of it. It only has to be there again after another screen.
            self.slipped(n, away);
            return Ok(None);
        }
        if let Event::Scrolled { to, .. } = event {
            self.paint[n].scrolled = Some(to);
        }
        if !hears {
            return Ok(None);
        }
        match &mut event {
            // From where reading begins, as for everything that the tree places.
            Event::Tap { at, .. } if self.right_to_left => {
                at[0] = self.nodes[n].size[0] as f32 - at[0];
            }
            Event::Drag { from, .. } if self.right_to_left => {
                from[0] = self.nodes[n].size[0] as f32 - from[0];
            }
            Event::Touched { at, .. } | Event::TappedTwice { at, .. } if self.right_to_left => {
                at[0] = self.nodes[n].size[0] as f32 - at[0];
            }
            Event::Strokes { points, .. } if self.right_to_left => {
                let width = self.nodes[n].size[0] as f32;
                for point in points {
                    point.x = width - point.x;
                }
            }
            Event::Rests { place, .. } => match self.rests(n, *place) {
                Some(at) => *place = at as u16,
                None => return Ok(None),
            },
            Event::Stands { place, .. } => match self.places(n).get(usize::from(*place)) {
                Some((_, at)) => *place = *at as u16,
                None => return Ok(None),
            },
            Event::Passed { which, past, .. } => {
                if !self.passed(n, *which, *past) {
                    return Ok(None);
                }
            }
            Event::Zoomed { scale, .. } => {
                // The renderer has it already. Only another one has to hear of it.
                let zoom = &mut self.paint[n].zoom.now;
                zoom[1] = scale.min(zoom[0]);
            }
            Event::Typed { run, value, .. } => {
                self.typed(id, *run, value).expect("it is an input");
            }
            Event::Selected { run, from, to, .. } => {
                let Some((clamped_from, clamped_to)) = self.selected(id, *run, *from, *to) else {
                    return Ok(None);
                };
                *from = clamped_from;
                *to = clamped_to;
            }
            Event::Pictured {
                size: Some(size), ..
            } => self.set_own_size(id, *size).expect("it is an image"),
            Event::Focus { on, .. } if kind.is_none() => {
                if *on {
                    self.typing = Some(id);
                } else if self.typing == Some(id) {
                    self.typing = None;
                }
            }
            _ => {}
        }
        Ok(Some(event))
    }
}
