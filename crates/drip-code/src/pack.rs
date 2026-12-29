//! Values copied between the app and a worker in packed blocks instead of a tree of
//! [`Value`](crate::border::Value)s. Numbers, handles, list items, map entries and record columns
//! live in one `Vec<u64>` (by column for records), and all text bytes live in a second `Vec<u8>`.
//! Nothing is shared between threads.

#![forbid(unsafe_code)]

/// Sentinel for `Some` of a zero-encoded reference (empty text, list or map) in `Opt` slots.
pub const SOME_ZERO: u64 = u64::MAX;

/// One non-empty packed list's slice in [`Packed::words`] (handle `i >= 1` is `lists[i - 1]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListSpan {
    pub start: u32,
    pub len: u32,
}

/// One non-empty packed map's key and value slices in [`Packed::words`] (handle `i >= 1` is `maps[i - 1]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSpan {
    pub keys: u32,
    pub values: u32,
    pub len: u32,
}

/// One record table's columns in [`Packed::words`].
/// Column `f` (`0 <= f < width`) is `words[start + f * rows .. start + (f + 1) * rows]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSpan {
    pub start: u32,
    pub rows: u32,
    pub width: u16,
}

/// Local type table inside a [`Packed`] block so the receiver can check types in O(types)
/// even when type or record numbers differ across loaded versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackedType {
    Int,
    Num,
    Bool,
    Text,
    List(u16),
    Map(u16, u16),
    /// Index into [`Packed::tables`].
    Record(u16),
    Opt(u16),
    Scope,
    Func,
}

/// Values packed for a worker call or answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packed {
    /// All 64-bit numbers and packed handles:
    /// - `[0..roots.len()]`: root values
    /// - list items, map keys and values, and record columns (column by column)
    pub words: Vec<u64>,
    /// All non-empty text bytes, valid UTF-8.
    pub texts: Vec<u8>,
    /// End byte offset in `texts` for each packed text (`text_ends[0] == 0`;
    /// handle `i >= 1` is `texts[text_ends[i - 1]..text_ends[i]]`).
    pub text_ends: Vec<u32>,
    /// Non-empty lists (`handle >= 1` indexes `lists[handle - 1]`).
    pub lists: Vec<ListSpan>,
    /// Non-empty maps (`handle >= 1` indexes `maps[handle - 1]`).
    pub maps: Vec<MapSpan>,
    /// Record tables, indexed by `PackedType::Record(idx)` (`handle >= 1` is row `handle - 1`).
    pub tables: Vec<TableSpan>,
    /// Local type table.
    pub types: Vec<PackedType>,
    /// Field type indices into `types` for every table, concatenated in table order.
    pub field_types: Vec<u16>,
    /// Type index in `types` for each root value in `words[0..roots.len()]`.
    pub roots: Vec<u16>,
}

impl Packed {
    /// An empty block with zero root values.
    pub fn empty() -> Self {
        Self {
            text_ends: vec![0],
            ..Self::default()
        }
    }

    /// Bytes held by this packed block, counted against the worker pool budget.
    pub fn bytes(&self) -> usize {
        self.words.len() * size_of::<u64>()
            + self.texts.len()
            + self.text_ends.len() * size_of::<u32>()
            + self.lists.len() * size_of::<ListSpan>()
            + self.maps.len() * size_of::<MapSpan>()
            + self.tables.len() * size_of::<TableSpan>()
            + self.types.len() * size_of::<PackedType>()
            + self.field_types.len() * size_of::<u16>()
            + self.roots.len() * size_of::<u16>()
    }
}
