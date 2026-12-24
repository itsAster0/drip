//! The rows of a `list`: which view belongs to which item. Only those near what can be seen are in the tree.

use super::*;
use crate::layout::{List, Refused};
use std::collections::HashMap;
use std::ops::Range;

/// Pixels of a row before any was laid out.
const GUESS: i32 = 60;

pub(super) struct Rows {
    /// The view that told the list.
    pub owner: u32,
    pub node: Id,
    /// `None` before the first row, and while it makes some.
    pub list: Option<List>,
    /// It's in another scroll than before, which has to go to the same place.
    pub moved: bool,
    /// The start that draws a row from the function and an item.
    pub start: u32,
    pub function: Held,
    /// The list that was told last. The others here are from it.
    pub told: Held,
    items: Vec<Held>,
    /// A number that finds each item again.
    keys: Vec<u64>,
    /// `NONE` for a row that was never drawn, or has no state and is far away.
    views: Vec<u32>,
    pub worn: Worn,
    /// Which rows stay at the top until the next one of them comes, in order.
    pub stays: Vec<usize>,
    /// Which rows are for a new item, until they are made. Empty when none is.
    pub came: Vec<bool>,
    /// The rows that were in the tree when the list left it, because another screen is over it.
    left: Range<usize>,
}

/// Where the item of a row was before.
#[derive(Clone, Copy, PartialEq)]
enum Was {
    New,
    Stays(usize),
    /// Its row is made again.
    Moves(usize),
}

/// What a new list means for the rows, first to last.
#[derive(Debug)]
enum Change {
    Remove(Range<usize>),
    Insert(usize, usize),
}

impl Rows {
    pub fn new(owner: u32, node: Id, start: u32, function: Held, told: Held, worn: Worn) -> Self {
        Rows {
            owner,
            node,
            list: None,
            moved: false,
            start,
            function,
            told,
            items: Vec::new(),
            keys: Vec::new(),
            views: Vec::new(),
            worn,
            stays: Vec::new(),
            came: Vec::new(),
            left: 0..0,
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn item(&self, row: usize) -> Held {
        self.items[row]
    }

    pub fn view(&self, row: usize) -> u32 {
        self.views[row]
    }

    pub fn set_view(&mut self, row: usize, view: u32) {
        self.views[row] = view;
    }

    pub fn each_held(&self, each: &mut dyn FnMut(Held)) {
        [self.function, self.told].into_iter().for_each(&mut *each);
        // They are in the list, but a list of small records can be packed in another way one day.
        self.items.iter().copied().for_each(each);
    }

    /// The scroll that the list is in from now on.
    pub fn put_in(&mut self, node: Id) {
        if self.node != node {
            self.node = node;
            self.left = 0..0;
            if let Some(list) = &mut self.list {
                list.begin_in(node);
                self.moved = true;
            }
        }
    }

    /// Gives the list to the layout, when it isn't there yet.
    pub fn begin(&mut self, tree: &Tree) -> Result<(), Refused> {
        if self.list.is_none() {
            self.list = Some(List::new(tree, self.node, self.items.len(), GUESS)?);
        }
        Ok(())
    }

    /// Takes over new items. `gone` gets the views whose item isn't there any more, and `moved` those whose row has to be made again.
    pub fn change(
        &mut self,
        tree: &mut Tree,
        items: Vec<Held>,
        keys: Vec<u64>,
        gone: &mut Vec<u32>,
        moved: &mut Vec<u32>,
    ) {
        let same = |pair: &(&u64, &u64)| pair.0 == pair.1;
        let front = self.keys.iter().zip(&keys).take_while(same).count();
        let (old, new) = (&self.keys[front..], &keys[front..]);
        let back = old.iter().rev().zip(new.iter().rev());
        let back = back.take_while(same).count();
        let (old, new) = (&old[..old.len() - back], &new[..new.len() - back]);

        let mut changes = Vec::new();
        let mut views = Vec::with_capacity(new.len());
        // The nodes of rows whose item is gone. Those of the others only go somewhere else.
        let mut goes = |was: usize| {
            if let Some(node) = self.list.as_ref().and_then(|list| list.row(front + was)) {
                tree.goes(node).expect("the list made it");
            }
        };
        self.came.clear();
        self.came.resize(keys.len(), false);
        if old.is_empty() || new.is_empty() {
            gone.extend(&self.views[front..][..old.len()]);
            (0..old.len()).for_each(&mut goes);
            self.came[front..][..new.len()].fill(true);
            views.resize(new.len(), NONE);
            changes.push(Change::Remove(front..front + old.len()));
            changes.push(Change::Insert(front, new.len()));
        } else {
            let (rows, left) = places(old, new, front, &mut changes);
            for (at, was) in rows.into_iter().enumerate() {
                self.came[front + at] = was == Was::New;
                views.push(match was {
                    Was::New => NONE,
                    Was::Stays(was) | Was::Moves(was) => self.views[front + was],
                });
                if let Was::Moves(was) = was {
                    moved.push(self.views[front + was]);
                }
            }
            for was in left {
                goes(was);
                gone.push(self.views[front + was]);
            }
        }
        gone.retain(|&view| view != NONE);
        moved.retain(|&view| view != NONE);
        if let Some(list) = &mut self.list {
            for change in changes {
                match change {
                    Change::Remove(rows) if !rows.is_empty() => list.remove(tree, rows),
                    Change::Insert(row, count) if count > 0 => list.insert(tree, row, count),
                    _ => {}
                }
            }
        }
        self.views.splice(front..front + old.len(), views);
        self.items = items;
        self.keys = keys;
    }

    /// The tree doesn't have the list any more. All that is known about it stays.
    pub fn leave(&mut self) {
        if self.node == NONE {
            return;
        }
        self.node = NONE;
        if let Some(list) = &mut self.list {
            self.left = list.made();
            list.leave();
        }
    }

    /// Whether a row can be seen or is close to that, or was when the list left the tree.
    pub fn is_near(&self, row: usize) -> bool {
        self.is_made(row) || self.left.contains(&row) && self.views[row] != NONE
    }

    /// Whether a row is in the tree.
    pub fn is_made(&self, row: usize) -> bool {
        let list = self.list.as_ref();
        list.is_some_and(|list| list.row(row).is_some())
    }
}

/// Finds the new keys among the old ones, and gives those that are gone. The rows that stay in the tree keep their order. The others are
/// taken out, and go in again where they are now. Both lists begin at `front`.
fn places(
    old: &[u64],
    new: &[u64],
    front: usize,
    changes: &mut Vec<Change>,
) -> (Vec<Was>, Vec<usize>) {
    // Where each key was, the last one first. The same one twice counts by order.
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for (at, &key) in old.iter().enumerate().rev() {
        places.entry(key).or_default().push(at);
    }
    let mut next = 0;
    let mut rows = Vec::with_capacity(new.len());
    for (at, key) in new.iter().enumerate() {
        let place = front + at;
        let was = places.get_mut(key).and_then(Vec::pop);
        rows.push(match was {
            Some(was) if was >= next => {
                if was > next {
                    changes.push(Change::Remove(place..place + was - next));
                }
                next = was + 1;
                Was::Stays(was)
            }
            was => {
                // Each change moves all rows after it, and a new order puts in nearly all of them.
                match changes.last_mut() {
                    Some(Change::Insert(from, count)) if *from + *count == place => *count += 1,
                    _ => changes.push(Change::Insert(place, 1)),
                }
                was.map_or(Was::New, Was::Moves)
            }
        });
        // Those that were passed over come later, or are gone.
    }
    let end = front + new.len();
    changes.push(Change::Remove(end..end + old.len() - next));
    (rows, places.into_values().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does the changes to the old rows, where a new one or one that moved is `None`.
    fn after(old: &[u64], new: &[u64]) -> (Vec<Option<u64>>, usize) {
        let mut changes = vec![];
        let (rows, left) = places(old, new, 0, &mut changes);
        let mut now: Vec<Option<u64>> = old.iter().copied().map(Some).collect();
        for change in &changes {
            match change {
                Change::Remove(rows) => drop(now.drain(rows.clone())),
                Change::Insert(row, count) => {
                    now.splice(row..row, std::iter::repeat_n(None, *count));
                }
            }
        }
        for (was, key) in rows.iter().zip(new) {
            match was {
                Was::New => {}
                Was::Stays(was) | Was::Moves(was) => assert_eq!(old[*was], *key),
            }
        }
        let kept = rows.iter().filter(|it| **it != Was::New).count();
        assert_eq!(kept + left.len(), old.len());
        (now, changes.len())
    }

    #[test]
    fn rows_that_stay_are_where_the_new_list_has_them() {
        let mut n = 7_u32;
        let mut random = |below: u32| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            u64::from((n >> 16) % below)
        };
        for _ in 0..2000 {
            let (many, more) = (random(12), random(12));
            let old: Vec<u64> = (0..many).map(|_| random(9)).collect();
            let new: Vec<u64> = (0..more).map(|_| random(9)).collect();
            let (rows, _) = after(&old, &new);
            assert_eq!(rows.len(), new.len(), "{old:?} {new:?}");
            for (row, key) in rows.iter().zip(&new) {
                assert!(row.is_none_or(|row| row == *key), "{old:?} {new:?}");
            }
        }
    }

    /// Each change moves all rows after it, so 10,000 of them would take longer than the sort.
    #[test]
    fn a_new_order_takes_few_changes() {
        let old: Vec<u64> = (0..10_000).collect();
        let new: Vec<u64> = (0..10_000).rev().collect();
        assert!(after(&old, &new).1 <= 3);
        // Every seventh row goes to the end of what it was among.
        let new: Vec<u64> = (0..10_000).map(|at| at * 7 % 10_000).collect();
        assert!(after(&old, &new).1 < 3_000);
    }
}
