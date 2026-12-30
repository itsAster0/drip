//! Screen part captures for `capture("mark")`: validates marks, size limits, privacy, secret fields and plugin views on the engine before
//! asking the renderer via change 39 (`capture`), and answers the waiting task when event 26 (`captured`) returns.

use super::super::{Live, Outside, Value, Wait};
use super::still::{Drawn, LONGEST, MOST_PIXELS, words_in};
use super::*;
use crate::layout::{Content, Id, Tree, WINDOW};
use drip_code::views::Draws;

/// A capture that a task asked for and that hasn't been checked and sent to the renderer yet.
pub(super) struct PendingCapture {
    mark: String,
    call: Option<u64>,
}

/// A capture whose change 39 was sent to the renderer and is waiting for event 26.
pub(super) struct ActiveCapture {
    token: u32,
    pub(super) call: u64,
    words: String,
    spots: Vec<Value>,
}

impl Views {
    /// Queues a new capture. The task that told it asks for `"screen.captured"` next.
    pub(super) fn asks_capture(&mut self, told: &Tale, line: usize) {
        let mark = told.text(line, told::capture::MARK).to_owned();
        self.captures_pending
            .push(PendingCapture { mark, call: None });
    }

    /// Whether the last queued capture has no waiting call yet.
    pub(in crate::live) fn has_new_capture(&self) -> bool {
        self.captures_pending
            .last()
            .is_some_and(|it| it.call.is_none())
    }

    /// Connects the waiting task's call number to the last queued capture, or drops it if the task can't wait.
    pub(in crate::live) fn capture_waits(&mut self, call: Option<u64>) {
        match (self.captures_pending.last_mut(), call) {
            (Some(pending), Some(_)) => pending.call = call,
            _ => _ = self.captures_pending.pop(),
        }
    }

    /// Whether `node` holds private data directly or through an enclosing view.
    pub(super) fn is_node_private(&self, node: Id) -> bool {
        self.private_direct.contains(&node) || self.private_inherited.contains(&node)
    }

    /// Removes per-node privacy bookkeeping only once the renderer no longer holds the node.
    pub(super) fn prune_private_nodes(&mut self, tree: &Tree) {
        self.private_direct
            .retain(|&node| tree.is_alive_or_made(node));
        self.private_inherited
            .retain(|&node| tree.is_alive_or_made(node));
    }

    /// Finds the topmost visible node on screen with `mark` (`t:<mark>`).
    fn find_marked_node(&self, tree: &Tree, mark: &str) -> Option<Id> {
        if mark.is_empty() {
            return None;
        }
        let wanted = format!("t:{mark}");
        let mut stack: Vec<Id> = tree.kids(WINDOW).to_vec();
        while let Some(node) = stack.pop() {
            if self.part_marks.get(&node).is_some_and(|it| it == &wanted)
                && tree.in_window(node).is_some()
            {
                return Some(node);
            }
            for &kid in tree.kids(node).iter().rev() {
                stack.push(kid);
            }
        }
        None
    }

    /// Checks whether every node inside `root` (including `root` itself and any exiting descendants
    /// still visible on screen) may appear in a picture.
    fn check_capture_tree(&self, tree: &Tree, root: Id) -> Result<(), &'static str> {
        let mut stack = vec![(root, false)];
        while let Some((node, exiting)) = stack.pop() {
            if self.is_node_private(node) {
                return Err("can't capture something that is private");
            }
            match tree.rendered_content_of(node) {
                Some(Content::Phone { .. }) => {
                    return Err("can't capture a native view of a plugin");
                }
                Some(Content::Input(input)) if input.is_hidden() && !input.value.is_empty() => {
                    return Err("can't capture a secret field with text in it");
                }
                _ => {}
            }
            if exiting {
                for &kid in tree.rendered_kids(node) {
                    stack.push((kid, true));
                }
            } else {
                for &kid in tree.kids(node) {
                    stack.push((kid, false));
                }
                for &kid in tree.rendered_kids(node) {
                    if tree.will_exit(kid) {
                        stack.push((kid, true));
                    }
                }
            }
        }
        Ok(())
    }

    fn next_capture_token(&mut self) -> u32 {
        self.next_capture = self.next_capture.wrapping_add(1);
        if self.next_capture == 0 {
            self.next_capture = 1;
        }
        self.next_capture
    }
}

impl<I: Interpreter + Draws> Live<I> {
    fn capture_waiting(&self, call: u64) -> bool {
        self.tasks
            .iter()
            .any(|task| matches!(task.wait, Wait::Call(number) if number == call))
    }

    /// Validates queued captures against the laid-out tree before writing the `present` block.
    /// Returns any immediate failure answers `(call, values)` to deliver once the tree is put back.
    pub(super) fn prepare_captures(&mut self, tree: &mut Tree) -> Vec<(u64, Vec<Value>)> {
        let mut answers = Vec::new();
        // Fail any active captures abandoned by a renderer reset (`begin_again`).
        let abandoned = std::mem::take(&mut self.views.captures_abandoned);
        for call in abandoned {
            if self.capture_waiting(call) {
                answers.push((
                    call,
                    Drawn::wrong("the screen closed before the capture finished").values(),
                ));
            }
        }
        if self.views.captures_pending.is_empty() {
            return answers;
        }
        let pending = std::mem::take(&mut self.views.captures_pending);
        for item in pending {
            let Some(call) = item.call.filter(|&call| self.capture_waiting(call)) else {
                continue;
            };
            let checked = self.validate_capture(tree, &item.mark);
            match checked {
                Ok((node, origin)) => {
                    let words = words_in(tree, node);
                    let spots = self.views.spots_in(tree, node, origin);
                    let token = self.views.next_capture_token();
                    if tree.request_capture(token, node).is_ok() {
                        self.views.captures_active.push(ActiveCapture {
                            token,
                            call,
                            words,
                            spots,
                        });
                    } else {
                        answers.push((
                            call,
                            Drawn::wrong("the marked part can't be captured").values(),
                        ));
                    }
                }
                Err(message) => {
                    answers.push((call, Drawn::wrong(&message).values()));
                }
            }
        }
        answers
    }

    fn validate_capture(&self, tree: &Tree, mark: &str) -> Result<(Id, [i32; 2]), String> {
        let Some(node) = self.views.find_marked_node(tree, mark) else {
            return Err("no part on the screen has that mark".into());
        };
        let Some(origin) = tree.in_window(node) else {
            return Err("no part on the screen has that mark".into());
        };
        let [width, height] = tree.size(node).unwrap_or([0, 0]);
        if width <= 0 || height <= 0 {
            return Err("the marked part has no size".into());
        }
        let unit = f64::from(tree.unit().max(f32::MIN_POSITIVE));
        if f64::from(width) / unit > LONGEST || f64::from(height) / unit > LONGEST {
            return Err(format!(
                "a picture is at most {LONGEST} units wide and tall"
            ));
        }
        if i64::from(width) * i64::from(height) > MOST_PIXELS {
            return Err("the picture has too many pixels".into());
        }
        self.views
            .check_capture_tree(tree, node)
            .map_err(str::to_owned)?;
        Ok((node, origin))
    }

    /// Delivers event 26 (`captured`) from the renderer to its waiting task.
    pub(super) fn captured(&mut self, out: &mut impl Outside, token: u32, ok: bool, text: String) {
        let Some(at) = self
            .views
            .captures_active
            .iter()
            .position(|it| it.token == token)
        else {
            return;
        };
        let active = self.views.captures_active.remove(at);
        if !self.capture_waiting(active.call) {
            return;
        }
        let drawn = if ok {
            Drawn {
                wrong: String::new(),
                image: text,
                words: active.words,
                spots: active.spots,
            }
        } else {
            Drawn::wrong(&text)
        };
        self.answer(out, active.call, drawn.values());
        self.settle(out);
    }

    /// Fails all in-flight captures immediately when the screen hides or closes.
    pub(super) fn fail_active_captures(&mut self, out: &mut impl Outside, why: &str) {
        let active = std::mem::take(&mut self.views.captures_active);
        let pending = std::mem::take(&mut self.views.captures_pending);
        let mut answered = false;
        for item in active {
            if self.capture_waiting(item.call) {
                self.answer(out, item.call, Drawn::wrong(why).values());
                answered = true;
            }
        }
        for item in pending {
            if let Some(call) = item.call
                && self.capture_waiting(call)
            {
                self.answer(out, call, Drawn::wrong(why).values());
                answered = true;
            }
        }
        if answered {
            self.settle(out);
        }
    }
}
