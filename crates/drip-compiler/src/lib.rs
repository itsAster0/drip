//! The compiler of Drip. It reads source into a tree, formats it, and works out its names and types.

mod assets;
mod at;
mod build;
mod check;
pub mod core_tree;
mod docs;
mod emit;
pub mod environment;
mod error;
mod explains;
mod fix;
mod format;
mod growth;
pub mod improve;
mod ir;
mod lines;
mod lower;
mod made;
mod meaning;
mod memo;
pub mod native;
mod outline;
mod parts;
mod read;
mod rename;
mod screens_asked;
pub mod settings;
pub mod shader;
mod show;
mod ssa;
pub mod svg_path;
#[cfg(test)]
mod tests;
mod texts;
pub mod tree;
pub mod typed;
mod uses;
mod words;

pub use assets::{AssetUse, NonImagePicture, named_assets, non_image_pictures};
pub use at::{Choice, Fit, Place, at, choices};
pub use build::{
    Ask, Built, Run, SavedType, build, build_exports, build_for, build_for_assets, build_for_caps,
    build_for_prefixes, build_to_run, cannot_run, saved,
};
pub use check::{Checked, Source, Written, check, closest};
pub use docs::{Docs, Offer, built_in, docs};
pub use error::{Edit, Error, Note, Span, place, show_place};
pub use fix::fix;
pub use format::format;
pub use ir::Place as Spot;
pub use lines::Lines;
pub use lower::NOT_YET;
pub use made::{Begun, Runs, Stopped, check_and_make, check_types};
pub use meaning::{Home, Meaning, Use, meaning, uses};
pub use memo::{read_once, rest};
pub use outline::{Outline, outline};
pub use parts::{Filled, Said, asks_for_parts, filled_in, parts_needed, texts_said};
pub use rename::{Renamed, Renames};
pub use screens_asked::{ScreenPart, ScreenWarning, check_screens, screen_checks};
pub use show::{Half, Looked, Why, duration, quoted};
pub use texts::{IN_TEXTS, Missing, ORIGINAL, Texts, form_names, missing, translate, untranslated};
pub use tree::AssetKind;
pub use uses::{ignored, targets, warnings};

/// Every target name that `targets` in `app.drip` knows.
pub const KNOWN_TARGETS: &[&str] = &["android-arm64", "android-arm32", "android-x86", "ios"];

/// The effect by which a function that was built to run tells what it gave.
pub const GAVE: &str = "gave";

/// The effect of a test by which the engine starts an event of its own, and the name of its start. It waits until nothing goes on
/// any more without time going by, and gives whether that event came to its end.
pub const EVENT: &str = "event";

/// Before the name of what a test answers. It has the time until the answer and then what [`Built::asked`] shows, and waits like a `wait`.
/// One that nobody waits for has no time and is told.
pub const ANSWERED: &str = "answered ";

/// Before the name of what a [`Now`](drip_code::host::Now) reads. A test asks this for `calls(..)`, and the answer is how often it was read.
pub const READS: &str = "reads ";

/// Before the name of an effect that a test gave no `answer(..)` for, only in `drip sim`.
pub const SIM_MISSING: &str = "sim.missing ";

/// Told by a plugin's `pub fn ...(s: Sim)` hook for `s.errors(effect, [..])`, only in `drip sim`.
pub const SIM_ERROR: &str = "sim.error ";

/// Told by a plugin's `pub fn ...(s: Sim)` hook for `s.event(event, value)`, only in `drip sim`.
pub const SIM_EVENT: &str = "sim.event ";

/// Before the name of what a test answered, in an app that is looked into. It's told, with the number that the question got as its
/// answer, and then what [`Built::came`] shows.
pub const CAME: &str = "came ";

/// What a private text begins with on the screen of an app that is looked into. No text of an app has it, because it stands for no letter.
/// What measures and shows texts knows by it that nobody may see this one, nor how long it is.
pub const VEIL: char = '\u{fdd0}';

/// A test that makes one happen waits like at an [`EVENT`].
pub use drip_code::needs::HAPPEN;

/// The name of a `saved` that a test sets with `older` begins with this. Then come its name in the older release, a space and its type.
pub const OLDER: &str = "older ";

/// What was read. The tree is whole only when there are no errors.
#[derive(Clone)]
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

pub(crate) fn read_language(source: &str) -> Read {
    let (file, errors, _) = read::read_language(source);
    Read { file, errors }
}

/// Whether the language itself brings this effect, as it does `Bugs`.
pub fn brings_effect(name: &str) -> bool {
    let language = memo::read_language_once(check::LANGUAGE);
    let mut items = language.file.items.iter();
    items.any(|item| {
        item.public && matches!(&item.kind, tree::ItemKind::Effect(it) if it.name.text == name)
    })
}

/// Reads a piece of code from a document, where statements can stand beside functions and types.
pub fn read_fragment(source: &str) -> Read {
    let (file, errors, _) = read::read(source, true);
    Read { file, errors }
}
