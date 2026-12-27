//! What the phone runs around the interpreter. Each part stands alone until steps 6 and 7 of docs/plan.md join them.

#![forbid(unsafe_code)]

/// Engine capability table generated from `language.drip` and module load checks.
pub mod capabilities;
/// Works out where everything on a screen goes, and writes the changes as docs/screen.md says.
pub mod layout;
/// Scopes, tasks, versions of the code and undo, by the rules of docs/live.md.
pub mod live;
/// Checks an update from the network before any of it is used, and goes back when it's bad.
pub mod release;
/// Keeps the values of `saved` in files that survive a crash at any point.
pub mod saved;
/// What scripts wait for: `wait`, `every`, and the time of a test.
pub mod timers;
/// Values as bytes, for native code.
pub mod values;
/// The window of a test.
pub mod window;
