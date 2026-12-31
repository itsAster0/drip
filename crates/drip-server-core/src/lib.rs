//! Storage for signed updates.
mod store;

pub use store::{Dated, Folder, Meta, Store, is_plain, try_out};
