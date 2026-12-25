//! What is kept from one check to the next, so that an editor has its answer while someone types: the trees of files, and what plugins
//! wrote. Both follow from their input alone, so nothing here can be out of date.

use crate::Read;
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// What wasn't needed in so many rounds goes, for a program that checks one app after another and never calls [`rest`].
const ROUNDS: usize = 8;

struct Memo<T> {
    /// The mark of the input, what follows from it, and the round that needed it last.
    all: Vec<(u64, T, usize)>,
    round: usize,
    /// The round of the last [`rest`].
    rested: usize,
}

impl<T: Clone> Memo<T> {
    const fn new() -> Self {
        Memo {
            all: vec![],
            round: 0,
            rested: 0,
        }
    }

    fn get(&mut self, mark: u64) -> Option<T> {
        let there = self.all.iter_mut().find(|it| it.0 == mark)?;
        there.2 = self.round;
        Some(there.1.clone())
    }

    fn next_round(&mut self) {
        self.round += 1;
        let round = self.round;
        self.all.retain(|it| it.2 + ROUNDS > round);
    }

    fn rest(&mut self) {
        let before = std::mem::take(&mut self.rested);
        self.all.retain(|it| it.2 > before);
        self.rested = self.round;
    }
}

thread_local! {
    static TREES: RefCell<Memo<Rc<Read>>> = const { RefCell::new(Memo::new()) };
    static WRITTEN: RefCell<Memo<Rc<[String]>>> = const { RefCell::new(Memo::new()) };
}

/// Drops what no check needed since this was called the last time. An editor does it after each answer: to give a large tree back takes a
/// tenth as long as the check, and nobody has to wait for it.
pub fn rest() {
    TREES.with_borrow_mut(Memo::rest);
    WRITTEN.with_borrow_mut(Memo::rest);
}

pub(crate) fn mark(of: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// Reads a file, or gives what was read before from the same text.
pub fn read_once(text: &str) -> Rc<Read> {
    let mark = mark(&text);
    if let Some(read) = TREES.with_borrow_mut(|it| it.get(mark)) {
        return read;
    }
    let read = Rc::new(crate::read(text));
    TREES.with_borrow_mut(|it| it.all.push((mark, read.clone(), it.round)));
    read
}

/// The next app is read now.
pub(crate) fn next_round() {
    TREES.with_borrow_mut(Memo::next_round);
}

/// The next batch of generated code is looked up now.
pub(crate) fn next_written_round() {
    WRITTEN.with_borrow_mut(Memo::next_round);
}

/// What the functions of a plugin wrote for the same question.
pub(crate) fn written(mark: u64) -> Option<Rc<[String]>> {
    WRITTEN.with_borrow_mut(|it| it.get(mark))
}

pub(crate) fn keep_written<'t>(mark: u64, texts: impl Iterator<Item = &'t String>) {
    let texts = texts.cloned().collect();
    WRITTEN.with_borrow_mut(|it| it.all.push((mark, texts, it.round)));
}
