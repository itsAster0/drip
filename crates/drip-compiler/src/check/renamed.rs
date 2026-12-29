//! Old names that were renamed in the language, kept in one small table so they can be removed later.
//! Each entry gives the replacement that `drip fix` writes.

use crate::error::Span;
use crate::tree::{self, ExprKind, Unary};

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

/// For `drag(..., rest: [a, b], at: 1)` when both `rest` and `at` are literals, returns the span of the chosen item in `rest`.
pub(super) fn drag_at_literal(args: &[tree::Arg], at_value: &tree::Expr) -> Option<Span> {
    let ExprKind::Int(index) = at_value.kind else {
        return None;
    };
    let index = usize::try_from(index).ok()?;
    let rest = args
        .iter()
        .find(|arg| arg.name.as_ref().is_some_and(|n| n.text == "rest"))
        .or_else(|| args.get(1).filter(|arg| arg.name.is_none()))?;
    let ExprKind::List(items) = &rest.value.kind else {
        return None;
    };
    let item = items.get(index)?;
    is_number_literal(item).then_some(item.span)
}

fn is_number_literal(expr: &tree::Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(_) | ExprKind::Num(_) => true,
        ExprKind::Unary(Unary::Minus, value) => {
            matches!(value.kind, ExprKind::Int(_) | ExprKind::Num(_))
        }
        _ => false,
    }
}
