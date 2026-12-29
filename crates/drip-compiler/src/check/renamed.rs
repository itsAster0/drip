//! Old names that were renamed in the language, kept in one small table so they can be removed later.
//! Each entry gives the replacement that `drip fix` writes.

const WAY_CASES: [(&str, &str); 4] = [
    ("Sideways", "Across"),
    ("sideways", "Across"),
    ("Upright", "Down"),
    ("upright", "Down"),
];

const LOOK_FIELDS: [(&str, &str); 2] = [("move", "move_x"), ("move_down", "move_y")];

/// Replacement for an old `Way` case name.
pub(super) fn way_case(name: &str) -> Option<&'static str> {
    WAY_CASES
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, new)| *new)
}

/// Replacement for an old `Look` field name.
pub(super) fn look_field(name: &str) -> Option<&'static str> {
    LOOK_FIELDS
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, new)| *new)
}
