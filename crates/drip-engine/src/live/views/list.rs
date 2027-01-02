//! The rows of a `list`: which view belongs to which item. Only those near what can be seen are in the tree.

use super::*;
use crate::layout::{List, Refused, only_longest_rising};
use std::collections::HashMap;
use std::ops::Range;

/// Pixels of a row before any was laid out.
const GUESS: i32 = 60;

/// An in-progress smooth `scroll.show` on a `list` whose target row wasn't measured yet.
pub(super) struct Seek {
    pub row: usize,
    pub key: String,
    pub at: u8,
    pub inset: f64,
    pub sent_to: i64,
    pub refines: u8,
}

pub(super) struct Rows {
    /// The view that told the list.
    pub owner: u32,
    pub node: Id,
    /// `None` before the first row, and while it makes some.
    pub list: Option<List>,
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
    /// Which slot of each item holds its key for `scroll.show`: `-1` item itself, `>= 0` record slot, `-2` none.
    pub key_slot: i32,
    /// Active smooth `scroll.show` target while unknown heights are still being measured.
    pub seeking: Option<Seek>,
}

/// Where the item of a row was before.
#[derive(Clone, Copy, PartialEq)]
enum Was {
    New,
    Stays(usize),
    /// To another place among those that stay.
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
            key_slot: -2,
            seeking: None,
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

    /// Takes over new items. `gone` gets the views whose item isn't there any more, and `asleep` those that have
    /// another place now and whose row isn't in the tree.
    pub fn change(
        &mut self,
        tree: &mut Tree,
        items: Vec<Held>,
        keys: Vec<u64>,
        gone: &mut Vec<u32>,
        asleep: &mut Vec<u32>,
    ) {
        let same = |pair: &(&u64, &u64)| pair.0 == pair.1;
        let front = self.keys.iter().zip(&keys).take_while(same).count();
        let (old, new) = (&self.keys[front..], &keys[front..]);
        let back = old.iter().rev().zip(new.iter().rev());
        let back = back.take_while(same).count();
        let (old, new) = (&old[..old.len() - back], &new[..new.len() - back]);

        let mut changes = Vec::new();
        let mut lifted = Vec::new();
        let mut views = Vec::with_capacity(new.len());
        // The nodes of rows whose item is gone. Those of the others only go somewhere else.
        let goes = |list: &Option<List>, tree: &mut Tree, was: usize| {
            if let Some(node) = list.as_ref().and_then(|list| list.row(front + was)) {
                tree.goes(node).expect("the list made it");
            }
        };
        self.came.clear();
        self.came.resize(keys.len(), false);
        if old.is_empty() || new.is_empty() {
            gone.extend(&self.views[front..][..old.len()]);
            (0..old.len()).for_each(|was| goes(&self.list, tree, was));
            self.came[front..][..new.len()].fill(true);
            views.resize(new.len(), NONE);
            changes.push(Change::Remove(front..front + old.len()));
            changes.push(Change::Insert(front, new.len()));
        } else {
            let is_made = |was: usize| {
                let list = self.list.as_ref();
                list.is_some_and(|list| list.row(front + was).is_some())
            };
            let (rows, left) = places(old, new, front, is_made, &mut changes);
            for (at, was) in rows.into_iter().enumerate() {
                self.came[front + at] = was == Was::New;
                views.push(match was {
                    Was::New => NONE,
                    Was::Stays(was) | Was::Moves(was) => self.views[front + was],
                });
                if let Was::Moves(was) = was {
                    let list = self.list.as_mut();
                    match list.and_then(|list| list.lift(tree, front + was)) {
                        Some(node) => lifted.push((front + at, node)),
                        None => asleep.push(self.views[front + was]),
                    }
                }
            }
            for was in left {
                goes(&self.list, tree, was);
                gone.push(self.views[front + was]);
            }
        }
        gone.retain(|&view| view != NONE);
        asleep.retain(|&view| view != NONE);
        if let Some(list) = &mut self.list {
            for change in changes {
                match change {
                    Change::Remove(rows) if !rows.is_empty() => list.remove(tree, rows),
                    Change::Insert(row, count) if count > 0 => list.insert(tree, row, count),
                    _ => {}
                }
            }
            list.put(lifted);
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

/// With fewer rows it takes no time to find all that can stay.
const LONG: usize = 500;

/// Finds the new keys among the old ones, and gives those that are gone. As many rows as possible stay where they are. The others are
/// taken out, and go in again where they are now. Both lists begin at `front`.
///
/// In a long list that was sorted anew, only rows that are in the tree stay, which `is_made` says. Among 10,000 others some 200 are in the same order
/// by chance. Nobody sees them, and finding them and changing the list around each one takes longer than the rest.
fn places(
    old: &[u64],
    new: &[u64],
    front: usize,
    is_made: impl Fn(usize) -> bool,
    changes: &mut Vec<Change>,
) -> (Vec<Was>, Vec<usize>) {
    // Where each key was first, and for each row the next one with the same key. The same one twice counts by order.
    let mut first: HashMap<u64, u32> = HashMap::with_capacity(old.len());
    let mut then = vec![NONE; old.len()];
    for (at, &key) in old.iter().enumerate().rev() {
        then[at] = first.insert(key, at as u32).unwrap_or(NONE);
    }
    let mut left = vec![true; old.len()];
    let was = new.iter().map(|key| {
        let first = first.get_mut(key).filter(|it| **it != NONE)?;
        let was = std::mem::replace(first, then[*first as usize]);
        left[was as usize] = false;
        Some(was)
    });
    let was: Vec<Option<u32>> = was.collect();
    let mut stays = was.clone();
    let falls = was.windows(2).filter(|it| it[0] > it[1] && it[1].is_some());
    if was.len() > LONG && falls.count() * 8 > was.len() {
        for stays in &mut stays {
            *stays = stays.filter(|&was| is_made(was as usize));
        }
    }
    only_longest_rising(&mut stays);
    let mut next = 0;
    let mut rows = Vec::with_capacity(new.len());
    for (at, was) in was.into_iter().enumerate() {
        let place = front + at;
        let Some(was) = was.map(|was| was as usize) else {
            put_in(changes, place);
            rows.push(Was::New);
            continue;
        };
        if stays[at].is_none() {
            put_in(changes, place);
            rows.push(Was::Moves(was));
            continue;
        }
        if was > next {
            changes.push(Change::Remove(place..place + was - next));
        }
        next = was + 1;
        rows.push(Was::Stays(was));
    }
    let end = front + new.len();
    changes.push(Change::Remove(end..end + old.len() - next));
    let left = (0..old.len()).filter(|&was| left[was]).collect();
    (rows, left)
}

/// Each change moves all rows after it, and a new order puts in nearly all of them.
fn put_in(changes: &mut Vec<Change>, place: usize) {
    match changes.last_mut() {
        Some(Change::Insert(from, count)) if *from + *count == place => *count += 1,
        _ => changes.push(Change::Insert(place, 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does the changes to the old rows, where a new one or one that moved is `None`.
    fn after(old: &[u64], new: &[u64]) -> (Vec<Option<u64>>, usize) {
        let mut changes = vec![];
        let (rows, left) = places(old, new, 0, |was| was % 3 != 1, &mut changes);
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
        // Sorted by something else. Of 40 rows in the tree some stay, and none of the others.
        let new: Vec<u64> = (0..10_000).map(|at| at * 7919 % 10_000).collect();
        let (now, _) = after(&old, &new);
        assert!(
            now.iter()
                .zip(&new)
                .all(|(now, new)| now.is_none_or(|now| now == *new))
        );
        assert!(now.len() == new.len() && now.iter().flatten().count() > 20);
        let mut changes = vec![];
        let (rows, _) = places(&old, &new, 0, |was| (500..540).contains(&was), &mut changes);
        let stay = |it: &Was| matches!(it, Was::Stays(was) if (500..540).contains(was));
        let stays = rows.iter().filter(|it| matches!(it, Was::Stays(_))).count();
        assert!(stays > 3 && stays == rows.iter().filter(|it| stay(it)).count());
        assert!(changes.len() < 100);
        // When a single row moves, all others stay, wherever they are.
        let new: Vec<u64> = (1..10_000).chain([0]).collect();
        let (rows, _) = places(&old, &new, 0, |_| false, &mut vec![]);
        let moved = rows.iter().filter(|it| !matches!(it, Was::Stays(_)));
        assert_eq!(moved.count(), 1);
    }
}
