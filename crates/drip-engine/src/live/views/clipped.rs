//! Clip paths (`clipped(by:)` and `clipped(by:, to:, at:)`): runs path functions when size or reads change, never in a frame.

use super::*;
use crate::layout::{MOST_OUTLINE_STEPS, Step};

/// A `clipped` line on an enclosing box node.
pub(super) struct Clipped {
    pub node: Id,
    pub view: u32,
    pub by: Held,
    pub to: Option<Held>,
    pub start: u32,
    pub version: u64,
    /// Static morph position in `0.0..=1.0` when `track` is `None`.
    pub at: f32,
    /// Live track driving follow value 7 (`Changes::Outline`), when `at` is a track.
    pub track: Option<(Trail, Follow)>,
    /// Box pixel size, pixel scale, and text direction for which the paths were built last.
    pub size: [i32; 2],
    pub unit: f32,
    pub right_to_left: bool,
    pub stale: bool,
    /// State cells read by `by` or `to`, so changes rebuild the outline.
    pub reads: Vec<Cell>,
}

/// Decodes `[PathStep]` returned by `by` or `to` into pixel steps, mirroring `x` in RTL and checking all limits.
pub(super) fn decode_steps(
    value: &Value,
    unit: f32,
    width_pixels: f32,
    right_to_left: bool,
) -> Option<Vec<Step>> {
    let Value::List(list) = value else {
        return None;
    };
    let to_pixels = |units: f64| -> Option<f32> {
        let pixels = (units as f32) * unit;
        (pixels.is_finite() && pixels.abs() <= 100_000.0).then_some(pixels)
    };
    let to_x = |units: f64| -> Option<f32> {
        let pixels = to_pixels(units)?;
        let placed = if right_to_left {
            width_pixels - pixels
        } else {
            pixels
        };
        (placed.is_finite() && placed.abs() <= 100_000.0).then_some(placed)
    };
    let mut steps = Vec::with_capacity(list.len().min(MOST_OUTLINE_STEPS));
    for item in list.iter().take(MOST_OUTLINE_STEPS) {
        let Value::Record(parts) = item else {
            return None;
        };
        let [
            Value::Int(kind),
            Value::Num(x1),
            Value::Num(y1),
            Value::Num(x2),
            Value::Num(y2),
            Value::Num(x3),
            Value::Num(y3),
        ] = &parts[..]
        else {
            return None;
        };
        match *kind {
            0 => steps.push(Step::Move([to_x(*x1)?, to_pixels(*y1)?])),
            1 => steps.push(Step::Line([to_x(*x1)?, to_pixels(*y1)?])),
            2 => steps.push(Step::Curve([
                to_x(*x1)?,
                to_pixels(*y1)?,
                to_x(*x2)?,
                to_pixels(*y2)?,
                to_x(*x3)?,
                to_pixels(*y3)?,
            ])),
            3 => steps.push(Step::Close),
            _ => return None,
        }
    }
    Some(steps)
}
