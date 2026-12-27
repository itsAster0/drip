//! What `drip look` asks about the screen that is open. No app for a phone is built with this.

use super::super::looks::{Looks, Placed};
use super::{Means, NONE, Views};
use crate::layout::{Id, Kind, WINDOW};

/// A part as the engine has it, also one that only arranges others, which no renderer hears of.
pub struct Laid {
    pub node: Id,
    /// How many others are around it.
    pub depth: usize,
    /// Such as `row`, for one that arranges others.
    pub holds: Option<&'static str>,
    /// x, y, width and height in the window. What is scrolled counts.
    pub place: [i32; 4],
    /// The `shared` key of this part, if any.
    pub shared: Option<String>,
}

impl Views {
    /// All parts, in the order of reading.
    pub fn laid(&self) -> Vec<Laid> {
        let Some(tree) = &self.tree else {
            return vec![];
        };
        let mut found = vec![];
        let mut left: Vec<(Id, usize)> = vec![(WINDOW, 0)];
        while let Some((node, depth)) = left.pop() {
            let kids = tree.kids(node).iter().rev();
            left.extend(kids.map(|&kid| (kid, depth + 1)));
            // The window itself has no place. All others in it have one.
            let [x, y] = tree.in_window(node).unwrap_or([0; 2]);
            let [width, height] = tree.size(node).unwrap_or([0; 2]);
            found.push(Laid {
                node,
                depth,
                holds: self.holds(node),
                place: [x, y, width, height],
                shared: tree
                    .shared_key(node)
                    .map(|k| k.get(2..).unwrap_or(k).to_owned()),
            });
        }
        found
    }

    fn holds(&self, node: Id) -> Option<&'static str> {
        let mut parts = self.all.iter().flatten().flat_map(|it| &it.parts);
        let part = parts.find(|it| it.node == node && it.node != NONE)?;
        match part.means {
            Means::Holder(Kind::Box) => Some("box"),
            Means::Holder(Kind::Column) => Some("column"),
            Means::Holder(Kind::Row) => Some("row"),
            Means::Holder(Kind::Stack) => Some("stack"),
            Means::Holder(Kind::Grid(_)) => Some("grid"),
            Means::Card => Some("card"),
            _ => None,
        }
    }

    /// The themes, and what they say now.
    pub fn looks(&self) -> &Looks {
        &self.looks
    }

    /// Which name of which theme a place in the table of colours has.
    pub fn color_at(&self, place: u32) -> Option<Placed> {
        self.looks.placed(place)
    }
}
