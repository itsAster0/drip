//! Screen context for slow-run warnings while developing. Never compiled into a release build.

use super::{Is, Means, NONE, Views};
use crate::layout::{Content, Id, Kind, Tree};
use drip_code::border::Interpreter;

/// A non-list column or vertical scroll with at least this many children suggests `list`.
const LARGE_COLUMN: usize = 50;

/// Maximum characters kept from a button or field label in a warning.
const MAX_LABEL: usize = 32;

/// Private text marker used by the test window (`\u{fdd0}`). Kept local so app code never imports `window`.
const VEIL: char = '\u{fdd0}';

/// Shortens a text label cleanly without splitting a UTF-8 character.
fn clean_label(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with(VEIL) {
        return None;
    }
    let single: String = trimmed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_LABEL)
        .collect();
    let single = single.trim();
    (!single.is_empty()).then(|| single.to_owned())
}

fn text_of(tree: &Tree, node: Id) -> Option<String> {
    if let Some(says) = tree.says(node)
        && let Some(label) = clean_label(&says.label)
    {
        return Some(label);
    }
    match tree.content_of(node)? {
        Content::Text(paragraph)
        | Content::Counting {
            words: paragraph, ..
        } => {
            let mut combined = String::new();
            for piece in &paragraph.pieces {
                if piece.text.starts_with(VEIL) {
                    return None;
                }
                combined.push_str(&piece.text);
            }
            clean_label(&combined)
        }
        // Only the hint, never what the user typed.
        Content::Input(input) => clean_label(&input.hint),
        _ => None,
    }
}

impl Views {
    fn is_private_node(&self, node: Id) -> bool {
        let way = self.way_of(node);
        way.steps.is_empty()
            || way
                .steps
                .iter()
                .any(|step| step.site & 1 == 1 || step.site == 0)
    }

    /// A short, non-private label for `node` (button text, input hint, or screen-reader label).
    pub fn node_label(&self, node: Id) -> Option<String> {
        if self.is_private_node(node) {
            return None;
        }
        let tree = self.tree.as_ref()?;
        if let Some(label) = text_of(tree, node) {
            return Some(label);
        }
        // A button, card or input wraps its label or field inside a box.
        for &kid in tree.kids(node) {
            if self.is_private_node(kid) {
                continue;
            }
            if let Some(label) = text_of(tree, kid) {
                return Some(label);
            }
            for &grand in tree.kids(kid) {
                if self.is_private_node(grand) {
                    continue;
                }
                if let Some(label) = text_of(tree, grand) {
                    return Some(label);
                }
            }
        }
        None
    }

    /// Number and short name of the screen currently on top, once resolved.
    pub fn top_screen(&self, vm: &impl Interpreter) -> Option<(u64, String)> {
        let screen = self.screens.last()?;
        let Is::Found(_) = screen.is else {
            return Some((screen.number, String::new()));
        };
        let start = vm.text(self.view(screen.view).start);
        let name = start.strip_prefix("view ").unwrap_or(start);
        let name = name.rsplit_once('.').map_or(name, |(_, short)| short);
        Some((screen.number, name.to_owned()))
    }

    /// Whether any visible `column` or vertical `scroll` (not a `list`) holds many children directly.
    pub fn has_large_column(&self) -> bool {
        let Some(tree) = &self.tree else {
            return false;
        };
        for view in self.all.iter().flatten() {
            for part in &view.parts {
                if part.node == NONE {
                    continue;
                }
                if matches!(
                    part.means,
                    Means::Holder(Kind::Column | Kind::Scroll { across: false })
                ) && tree.kids(part.node).len() >= LARGE_COLUMN
                {
                    return true;
                }
            }
        }
        false
    }
}
