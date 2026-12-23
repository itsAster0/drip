//! The renderer for tests: reads `present` back into a tree, and is as strict as docs/screen.md allows.

use super::wire::{Input, Look, Mistake, Motion, Paragraph, Reader, Says, Wire, get_short};
use super::write::{VERSION, change};
use super::{Content, Id, WINDOW};
use std::collections::BTreeMap;

/// A node as a renderer has it.
#[derive(Clone, PartialEq, Debug)]
pub struct Shown {
    pub part: u8,
    /// `None` for the window and for one that isn't in the screen yet.
    pub parent: Option<Id>,
    pub kids: Vec<Id>,
    /// x, y, width, height.
    pub place: [i32; 4],
    pub content: Option<Content>,
    pub look: Look,
    pub hears: u8,
    pub says: Says,
    /// Across or down, and the size of what is inside.
    pub scroll: Option<(bool, [i32; 2])>,
    pub scrolled: [i32; 2],
}

pub struct Screen {
    pub nodes: BTreeMap<Id, Shown>,
    pub colors: Vec<u32>,
    pub motions: Vec<Motion>,
    pub focus: Id,
    /// How many changes were read, over all blocks.
    pub changes: usize,
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    pub fn new() -> Self {
        let mut nodes = BTreeMap::new();
        nodes.insert(WINDOW, new_node(1));
        Screen {
            nodes,
            colors: Vec::new(),
            motions: Vec::new(),
            focus: WINDOW,
            changes: 0,
        }
    }

    /// Reads one block of `present`. Nothing at all is fine, too.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<(), Mistake> {
        if bytes.is_empty() {
            return Ok(());
        }
        let r = &mut Reader::new(bytes);
        if u8::get(r)? != VERSION {
            return r.wrong(0, "another version");
        }
        while !r.is_done() {
            self.change(r)?;
            self.changes += 1;
        }
        // Only now, because a scroll can move before or after what is inside changes its size.
        for node in self.nodes.values_mut() {
            if let Some((_, inside)) = node.scroll {
                for axis in 0..2 {
                    let furthest = (inside[axis] - node.place[2 + axis]).max(0);
                    node.scrolled[axis] = node.scrolled[axis].clamp(0, furthest);
                }
            }
        }
        for node in self.nodes.keys() {
            if *node != WINDOW && self.nodes[node].parent.is_none() {
                return r.wrong(r.at, "a node that was made but never put anywhere");
            }
        }
        Ok(())
    }

    fn node(&mut self, r: &mut Reader, parts: &[u8]) -> Result<&mut Shown, Mistake> {
        let at = r.at;
        let id = Id::get(r)?;
        match self.nodes.get_mut(&id) {
            None => r.wrong(at, "a node that doesn't exist"),
            Some(node) if !parts.is_empty() && !parts.contains(&node.part) => {
                r.wrong(at, "a node of another part")
            }
            Some(node) => Ok(node),
        }
    }

    fn change(&mut self, r: &mut Reader) -> Result<(), Mistake> {
        let start = r.at;
        // In `a = b`, `b` runs first. So the node is always read in a line of its own.
        match u8::get(r)? {
            change::MAKE => {
                let (id, part) = (Id::get(r)?, u8::get(r)?);
                if self.nodes.contains_key(&id) {
                    return r.wrong(start, "a node that exists already");
                }
                if !(1..=7).contains(&part) {
                    return r.wrong(start, "an unknown part");
                }
                self.nodes.insert(id, new_node(part));
            }
            change::PUT => {
                self.node(r, &[1, 6])?;
                r.at -= 4;
                let (parent, id, index) = (Id::get(r)?, Id::get(r)?, u32::get(r)? as usize);
                let mut up = Some(parent);
                while let Some(one) = up {
                    if one == id {
                        return r.wrong(start, "a node inside itself");
                    }
                    up = self.nodes[&one].parent;
                }
                let Some(node) = self.nodes.get_mut(&id) else {
                    return r.wrong(start, "a node that doesn't exist");
                };
                if let Some(old) = node.parent.replace(parent) {
                    self.nodes
                        .get_mut(&old)
                        .expect("a parent exists")
                        .kids
                        .retain(|&kid| kid != id);
                }
                let kids = &mut self.nodes.get_mut(&parent).expect("it was looked up").kids;
                if index > kids.len() {
                    return r.wrong(start, "an index after the end");
                }
                kids.insert(index, id);
            }
            change::DROP => {
                let id = Id::get(r)?;
                let Some(parent) = self.nodes.get(&id).and_then(|node| node.parent) else {
                    return r.wrong(start, "can't drop this node");
                };
                self.nodes
                    .get_mut(&parent)
                    .expect("a parent exists")
                    .kids
                    .retain(|&kid| kid != id);
                let mut left = vec![id];
                while let Some(id) = left.pop() {
                    left.extend(self.nodes.remove(&id).expect("a child exists").kids);
                }
            }
            change::PLACE => {
                let node = self.node(r, &[])?;
                node.place = Wire::get(r)?;
                u16::get(r)?;
                if node.place[2] < 0 || node.place[3] < 0 {
                    return r.wrong(start, "a size below 0");
                }
            }
            change::LOOK => {
                let node = self.node(r, &[1])?;
                node.look = Wire::get(r)?;
                u16::get(r)?;
            }
            change::TEXT => {
                let node = self.node(r, &[2])?;
                node.content = Some(Content::Text(Wire::get(r)?));
            }
            change::IMAGE => {
                let node = self.node(r, &[3])?;
                node.content = Some(Content::Image {
                    source: Wire::get(r)?,
                    fit: Wire::get(r)?,
                    tint: Wire::get(r)?,
                });
            }
            change::CANVAS => {
                let node = self.node(r, &[4])?;
                node.content = Some(Content::Canvas(Wire::get(r)?));
            }
            change::INPUT => {
                let node = self.node(r, &[5])?;
                node.content = Some(Content::Input(Input::get(r)?));
            }
            change::SCROLL => {
                let node = self.node(r, &[6])?;
                node.scroll = Some((Wire::get(r)?, Wire::get(r)?));
            }
            change::SCROLL_TO => {
                let node = self.node(r, &[6])?;
                node.scrolled = Wire::get(r)?;
                bool::get(r)?;
            }
            change::SCROLL_BY => {
                let node = self.node(r, &[6])?;
                let by = <[i32; 2]>::get(r)?;
                node.scrolled = [0, 1].map(|axis| node.scrolled[axis].saturating_add(by[axis]));
            }
            change::HEARS => {
                let node = self.node(r, &[])?;
                node.hears = Wire::get(r)?;
            }
            change::SAYS => {
                let node = self.node(r, &[])?;
                node.says = Wire::get(r)?;
            }
            change::COLORS => self.colors = get_short(r)?,
            change::MOTIONS => self.motions = get_short(r)?,
            change::FOCUS => {
                self.node(r, &[])?;
                r.at -= 4;
                self.focus = Wire::get(r)?;
            }
            change::PHONE => {
                let node = self.node(r, &[7])?;
                node.content = Some(Content::Phone {
                    name: Wire::get(r)?,
                    data: Wire::get(r)?,
                });
            }
            _ => return r.wrong(start, "an unknown change"),
        }
        Ok(())
    }
}

fn new_node(part: u8) -> Shown {
    Shown {
        part,
        parent: None,
        kids: Vec::new(),
        place: [0; 4],
        content: None,
        look: Look::default(),
        hears: 0,
        says: Says::default(),
        scroll: None,
        scrolled: [0; 2],
    }
}

/// The questions of `measure`: the greatest width, or -1, and the text.
pub fn read_questions(bytes: &[u8]) -> Result<Vec<(i32, Paragraph)>, Mistake> {
    let r = &mut Reader::new(bytes);
    let count = u32::get(r)?;
    let questions = (0..count)
        .map(|_| Ok((Wire::get(r)?, Wire::get(r)?)))
        .collect::<Result<_, _>>()?;
    r.done()?;
    Ok(questions)
}

/// The answers of `measure`: width, height and first baseline of each.
pub fn write_answers(answers: &[[i32; 3]]) -> Vec<u8> {
    let mut out = Vec::new();
    answers.iter().for_each(|answer| answer.put(&mut out));
    out
}
