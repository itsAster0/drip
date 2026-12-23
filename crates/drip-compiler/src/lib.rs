//! The compiler of Drip. It reads source into a tree, formats it, and works out its names and types.

mod at;
mod build;
mod check;
mod docs;
mod emit;
mod error;
mod fix;
mod format;
mod inline;
mod ir;
mod lower;
mod read;
mod show;
#[cfg(test)]
mod tests;
pub mod tree;
pub mod typed;
mod words;

pub use at::{Fit, Place, at};
pub use build::{Ask, Built, Line, Run, build, build_for, build_to_run};
pub use check::{Checked, Source, check};
pub use docs::{Docs, Offer, docs};
pub use error::{Edit, Error, Note, Span, place, show_place};
pub use fix::fix;
pub use format::format;
pub use ir::Place as Spot;
pub use show::Why;

/// The effect by which a function that was built to run tells what it gave.
pub const GAVE: &str = "gave";
/// The effect by which a test tells the engine what time it is now.
pub const TIME: &str = "time";

/// What was read. The tree is whole only when there are no errors.
pub struct Read {
    pub file: tree::File,
    /// In the order of the source, and one for each line at most.
    pub errors: Vec<Error>,
}

/// Reads a file.
pub fn read(source: &str) -> Read {
    let (file, errors, _) = read::read(source, false);
    Read { file, errors }
}

/// Reads a piece of code from a document, where statements can stand beside functions and types.
pub fn read_fragment(source: &str) -> Read {
    let (file, errors, _) = read::read(source, true);
    Read { file, errors }
}
