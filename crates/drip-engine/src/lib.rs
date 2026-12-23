//! What the phone runs around the interpreter. Each part stands alone until steps 6 and 7 of docs/plan.md join them.

#![forbid(unsafe_code)]

/// Works out where everything on a screen goes, and writes the changes as docs/screen.md says.
pub mod layout;
/// Keeps the values of `saved` in files that survive a crash at any point.
pub mod saved;
