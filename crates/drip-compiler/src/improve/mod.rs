//! What makes the code better without changing what it does. Each can be turned off, and the tests run with all of them on and off.
//! What each one gave is in `docs/speed.md`.

pub(crate) mod branch;
pub(crate) mod known;

use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Improvement {
    /// Puts small functions in the place of their calls.
    Inline,
    /// Calls a function that is a value directly, where it's known which one it is.
    Known,
    /// Goes right on to where a test leads, when its answer is known on the way to it.
    Branch,
    /// Keeps the answers of long work in a view until something in it changes.
    Kept,
}

pub const ALL: [Improvement; 4] = [
    Improvement::Inline,
    Improvement::Known,
    Improvement::Branch,
    Improvement::Kept,
];

thread_local! {
    static OFF: RefCell<Vec<Improvement>> = RefCell::new(match all_off() {
        true => ALL.to_vec(),
        false => vec![],
    });
}

/// `DRIP_OFF=1` turns all of them off for the tests, also in the command that these start. A release has to be the same everywhere, so a
/// finished `drip` doesn't look at it.
fn all_off() -> bool {
    cfg!(debug_assertions) && std::env::var_os("DRIP_OFF").is_some()
}

/// Builds in `build` don't use these.
pub fn without<T>(off: &[Improvement], build: impl FnOnce() -> T) -> T {
    let before = OFF.replace(off.to_vec());
    let built = build();
    OFF.set(before);
    built
}

pub(crate) fn is_on(which: Improvement) -> bool {
    OFF.with_borrow(|off| !off.contains(&which))
}
