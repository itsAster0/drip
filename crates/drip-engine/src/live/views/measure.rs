//! Measuring a text for `measure`: the look of a `text` and a width, answered by the phone's own measure.

use super::super::looks::Set;
use super::super::{Live, Value};
use super::*;
use crate::layout::{Color, Paragraph, Piece, Style, TextAlign, measure_text};
use drip_code::told::{self, field};
use drip_code::views::{Draws, number_of};

/// A text measurement that a task asked for and that hasn't been answered yet.
pub(super) struct Asked {
    pub(super) text: String,
    pub(super) width: f64,
    /// The number of the named look of `text`, or -1.
    pub(super) name: i64,
    pub(super) set: Set,
    /// The call that waits for it. Until the task has asked, it's `None`.
    pub(super) call: Option<u64>,
}

impl Views {
    /// Queues the measurement that a task told. It asks for `"text.measured"` next.
    pub(super) fn asks_measure(&mut self, tale: &Tale, line: usize) {
        use drip_code::told::measure;
        let mut set = Set::NOTHING;
        self.looks.read(tale.inputs(line, told::LOOKS), &mut set);
        self.measures.push(Asked {
            text: tale.text(line, measure::VALUE).to_owned(),
            width: tale.num(line, measure::WIDTH),
            name: tale.int(line, measure::NAMED),
            set,
            call: None,
        });
    }

    /// The task waits with this call now, or can't.
    pub(in crate::live) fn measure_waits(&mut self, call: Option<u64>) {
        match (self.measures.last_mut(), call) {
            (Some(asked), Some(_)) => asked.call = call,
            _ => _ = self.measures.pop(),
        }
    }

    /// Whether the last measurement has no waiting call yet.
    pub(in crate::live) fn has_new_measure(&self) -> bool {
        self.measures.last().is_some_and(|it| it.call.is_none())
    }

    /// Whether any measurement waits for its answer.
    pub fn has_measures(&self) -> bool {
        !self.measures.is_empty()
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Measures one text with the look and width that the task asked for, and gives the record of `TextSize`.
    pub(super) fn measure_asked(&mut self, paper: &mut dyn Paper, asked: &Asked) -> Vec<Value> {
        let (unit, font_scale) = if self.views.raw_window.is_some() {
            let unit = self.views.tree.as_ref().map_or(1.0, |it| it.unit());
            (unit.max(f32::MIN_POSITIVE), self.views.font_scale)
        } else {
            let scale = paper.scale();
            (scale.unit.max(f32::MIN_POSITIVE), scale.font_scale)
        };
        let scale = unit * font_scale;
        let mut set = asked.set;
        let looks = &mut self.views.looks;
        looks.fill(&mut set, 0, number_of("text"), asked.name, looks.now);
        let font = looks.font_of(0, set.got(field::FONT));
        let mut bits = 0;
        if set.bool(field::UNDERLINE) == Some(true) {
            bits |= Style::UNDERLINE;
        }
        if set.bool(field::STRIKE) == Some(true) {
            bits |= Style::STRIKE;
        }
        if set.bool(field::EVEN_DIGITS) == Some(true) {
            bits |= Style::SAME_WIDTH;
        }
        let style = Style {
            font: font.family.to_owned(),
            size: font.size * scale,
            weight: font.weight,
            slanted: set.bool(field::SLANTED).unwrap_or(font.slanted),
            line_height: font.line_height * scale,
            spacing: font.letter_spacing * scale,
            color: Color::None,
            behind: Color::None,
            lines: bits,
        };
        let align = match set.int(field::TEXT_ALIGN) {
            Some(1) => TextAlign::Centre,
            Some(2) => TextAlign::End,
            _ => TextAlign::Start,
        };
        let lines = set.int(field::LINES).unwrap_or(0).clamp(0, 1000) as u16;
        let paragraph = Paragraph {
            style: style.clone(),
            align,
            lines,
            selectable: false,
            pieces: vec![Piece {
                text: asked.text.clone(),
                style,
                link: 0,
                picture: None,
            }],
        };
        let width = if asked.width > 0.0 && asked.width.is_finite() {
            (asked.width * f64::from(unit))
                .round()
                .clamp(1.0, f64::from(i32::MAX / 2)) as i32
        } else {
            -1
        };
        let [wide, tall, count] = measure_text(&paragraph, width, paper).unwrap_or([0, 0, 0]);
        let units = f64::from(unit);
        vec![Value::Record(vec![
            Value::Num(f64::from(wide) / units),
            Value::Num(f64::from(tall) / units),
            Value::Int(i64::from(count)),
        ])]
    }
}
