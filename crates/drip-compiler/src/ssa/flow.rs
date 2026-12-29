//! How the blocks of a function hang together.

use super::{B, Func};

pub struct Flow {
    /// The blocks that can be reached. Each comes after all that go to it, except for the end of a loop.
    pub order: Vec<B>,
    /// The place of each block in `order`. `u32::MAX` when it can't be reached.
    pub place: Vec<u32>,
    /// The blocks that go to each one, by an edge each, so one can be there twice.
    pub before: Vec<Vec<B>>,
    /// The closest block that every way to this one goes through. The first one has itself.
    above: Vec<B>,
}

impl Flow {
    pub fn new(func: &Func) -> Flow {
        let count = func.blocks.len();
        let mut place = vec![u32::MAX; count];
        let mut before = vec![vec![]; count];
        let mut order = vec![];
        let next = |block: B| func.blocks[block.at()].end.edges();
        let mut seen = vec![false; count];
        seen[0] = true;
        let mut open = vec![(B(0), next(B(0)))];
        while let Some((block, left)) = open.last_mut() {
            match left.next() {
                Some((edge, _)) => {
                    before[edge.to.at()].push(*block);
                    if !std::mem::replace(&mut seen[edge.to.at()], true) {
                        open.push((edge.to, next(edge.to)));
                    }
                }
                None => {
                    order.push(*block);
                    open.pop();
                }
            }
        }
        order.reverse();
        for (at, block) in order.iter().enumerate() {
            place[block.at()] = at as u32;
        }

        let mut above = vec![B(u32::MAX); count];
        above[0] = B(0);
        let mut again = true;
        while again {
            again = false;
            for &block in &order[1..] {
                let mut known = before[block.at()]
                    .iter()
                    .copied()
                    .filter(|it| above[it.at()].0 != u32::MAX);
                let mut both = known.next().expect("one comes before it in the order");
                for mut other in known {
                    while both != other {
                        while place[other.at()] > place[both.at()] {
                            other = above[other.at()];
                        }
                        while place[both.at()] > place[other.at()] {
                            both = above[both.at()];
                        }
                    }
                }
                if above[block.at()] != both {
                    above[block.at()] = both;
                    again = true;
                }
            }
        }
        Flow {
            order,
            place,
            before,
            above,
        }
    }

    pub fn is_reached(&self, block: B) -> bool {
        self.place[block.at()] != u32::MAX
    }

    /// Whether every way to `block` goes through `of`, which can be the same one.
    pub fn is_after(&self, block: B, of: B) -> bool {
        let mut at = block;
        while self.place[at.at()] > self.place[of.at()] {
            at = self.above[at.at()];
        }
        at == of
    }

    /// The only block that goes to this one.
    pub fn only_before(&self, block: B) -> Option<B> {
        match *self.before[block.at()] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Whether something goes back to it.
    pub fn is_again(&self, block: B) -> bool {
        let mut before = self.before[block.at()].iter();
        before.any(|it| self.place[it.at()] >= self.place[block.at()])
    }
}
