//! What is kept from one check to the next, so that an editor has its answer while someone types: the trees of files, and what plugins
//! wrote. Both follow from their input alone, so nothing here can be out of date.

use crate::Read;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// What wasn't needed in so many rounds goes, for a program that checks one app after another and never calls [`rest`].
const ROUNDS: usize = 8;

struct Memo<T> {
    /// The mark of the input, what follows from it, and the round that needed it last.
    all: HashMap<u64, (T, usize)>,
    round: usize,
    /// The round of the last [`rest`].
    rested: usize,
}

impl<T: Clone> Memo<T> {
    fn new() -> Self {
        Memo {
            all: HashMap::new(),
            round: 0,
            rested: 0,
        }
    }

    fn get(&mut self, mark: u64) -> Option<T> {
        let there = self.all.get_mut(&mark)?;
        there.1 = self.round;
        Some(there.0.clone())
    }

    fn insert(&mut self, mark: u64, value: T) {
        self.all.insert(mark, (value, self.round));
    }

    fn next_round(&mut self) {
        self.round += 1;
        let round = self.round;
        self.all.retain(|_, (_, used)| *used + ROUNDS > round);
    }

    fn rest(&mut self) {
        let before = std::mem::take(&mut self.rested);
        self.all.retain(|_, (_, used)| *used > before);
        self.rested = self.round;
    }
}

thread_local! {
    static TREES: RefCell<Memo<Rc<Read>>> = RefCell::new(Memo::new());
    static WRITTEN: RefCell<Memo<Rc<[String]>>> = RefCell::new(Memo::new());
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
    TREES.with_borrow_mut(|it| it.insert(mark, read.clone()));
    read
}

/// Reads `language.drip`, or gives what was read before.
pub(crate) fn read_language_once(text: &str) -> Rc<Read> {
    let mark = mark(&("language", text));
    if let Some(read) = TREES.with_borrow_mut(|it| it.get(mark)) {
        return read;
    }
    let read = Rc::new(crate::read_language(text));
    TREES.with_borrow_mut(|it| it.insert(mark, read.clone()));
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
    WRITTEN.with_borrow_mut(|it| it.insert(mark, texts));
}
