//! A number that counts. The renderer draws the way there by itself, so here is only how much space the way needs.

use super::wire::{Count, Motion, Paragraph};
use super::{Id, Tree};
use crate::layout::Content;

/// The space that stays free while a number counts, so that its width never changes on the way.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Reach {
    pub least: f64,
    pub most: f64,
    pub decimals: u8,
    /// When the count has ended. One that begins before it can still show what this one shows.
    until: i64,
}

/// Whether `show` writes this number digit by digit. Larger ones have no way to count to.
pub fn fits(number: f64, decimals: u8) -> bool {
    number.abs() * 10f64.powi(decimals.into()) < 9e18
}

impl Reach {
    /// What `count` needs, after another one with the reach `before`.
    pub fn new(tree: &Tree, count: &Count, before: Option<Reach>) -> Reach {
        let past = count.to + (count.to - count.from) * tree.overshoot(count.motion);
        let mut reach = Reach {
            least: count.from.min(count.to).min(past),
            most: count.from.max(count.to).max(past),
            decimals: count.decimals,
            until: tree.now + tree.length(count.motion),
        };
        if let Some(before) = before.filter(|it| tree.now < it.until) {
            reach.least = reach.least.min(before.least);
            reach.most = reach.most.max(before.most);
            reach.decimals = reach.decimals.max(before.decimals);
        }
        reach
    }
}

/// `words` with the longest number that the count can show, where every digit is an 8.
pub(super) fn widest(words: &Paragraph, count: &Count, reach: &Reach) -> Paragraph {
    let mut words = words.clone();
    let size = reach.least.abs().max(reach.most.abs());
    let Some(last) = words.pieces.first_mut() else {
        return words;
    };
    if !fits(size, reach.decimals) {
        return words;
    }
    let ten = 10_i64.pow(reach.decimals.into());
    let whole = ((size * ten as f64).round() as i64 / ten).to_string().len();
    let eight = count.digits.chars().nth(8).unwrap_or('8');
    let [end, others, least] = count.groups.map(usize::from);
    let mut text = count.before.clone();
    if reach.least < 0.0 {
        text += &count.minus;
    }
    for right in (0..whole).rev() {
        text.push(eight);
        if end > 0
            && whole >= end + least
            && right >= end
            && (right - end).is_multiple_of(others.max(1))
        {
            text += &count.group;
        }
    }
    if reach.decimals > 0 {
        text += &count.point;
        text.extend(std::iter::repeat_n(eight, reach.decimals.into()));
    }
    text += &count.after;
    if text.chars().count() >= last.text.chars().count() {
        last.text = text;
    }
    words
}

impl Tree {
    /// What the number at `id` shows now.
    pub fn count_of(&self, id: Id) -> Option<(&Count, Reach)> {
        match self.content_of(id)? {
            Content::Counting { count, reach, .. } => Some((count, *reach)),
            _ => None,
        }
    }

    /// How far a motion goes past its goal, as a part of the way.
    fn overshoot(&self, motion: u16) -> f64 {
        let at = usize::from(motion).checked_sub(1);
        let Some(Motion::Spring { stiffness, damping }) =
            at.and_then(|at| self.motions.now.get(at))
        else {
            return 0.0;
        };
        let ratio = f64::from(*damping) / (2.0 * f64::from(*stiffness).sqrt());
        if ratio < 1.0 {
            (-std::f64::consts::PI * ratio / (1.0 - ratio * ratio).sqrt()).exp()
        } else {
            0.0
        }
    }
}
