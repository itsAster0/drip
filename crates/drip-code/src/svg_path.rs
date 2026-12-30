//! SVG path data parser (SVG 1.1 / SVG 2): turns `M L H V C S Q T A Z` (absolute and relative)
//! into [`Step`]s (`Move`, `Line`, `Curve`, `Close`) with no external crates.

use std::f64::consts::{FRAC_PI_4, PI};

/// Largest number of output steps, matching the canvas path step limit.
pub const MOST_STEPS: usize = 50_000;

/// One step of a path, matching `PathStep` in `language.drip`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Move(f64, f64),
    Line(f64, f64),
    Curve(f64, f64, f64, f64, f64, f64),
    Close,
}

/// Where and why an SVG path string could not be parsed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParseError {
    /// Byte offset in the input where the error starts.
    pub at: usize,
    /// Byte offset where the offending token ends (at least `at`).
    pub end: usize,
    /// Short, plain description of what went wrong.
    pub message: String,
}

/// Parses an SVG path string into `Move`, `Line`, `Curve`, and `Close` steps.
pub fn parse(input: &str) -> Result<Vec<Step>, ParseError> {
    let mut parser = Parser {
        source: input,
        bytes: input.as_bytes(),
        at: 0,
        steps: Vec::new(),
        now: (0.0, 0.0),
        start: (0.0, 0.0),
        last_command: 0,
        last_control: (0.0, 0.0),
        started: false,
    };
    parser.run()?;
    Ok(parser.steps)
}

struct Parser<'a> {
    source: &'a str,
    bytes: &'a [u8],
    at: usize,
    steps: Vec<Step>,
    now: (f64, f64),
    start: (f64, f64),
    last_command: u8,
    last_control: (f64, f64),
    started: bool,
}

impl<'a> Parser<'a> {
    fn error(&self, at: usize, end: usize, message: impl Into<String>) -> ParseError {
        ParseError {
            at,
            end: end.max(at),
            message: message.into(),
        }
    }

    fn char_end(&self, at: usize) -> usize {
        self.source[at..]
            .chars()
            .next()
            .map_or(at, |letter| at + letter.len_utf8())
    }

    fn skip_space(&mut self) {
        while self.at < self.bytes.len() && is_space(self.bytes[self.at]) {
            self.at += 1;
        }
    }

    fn skip_comma(&mut self) {
        self.skip_space();
        if self.at < self.bytes.len() && self.bytes[self.at] == b',' {
            self.at += 1;
            self.skip_space();
        }
    }

    fn push(&mut self, step: Step, at: usize, end: usize) -> Result<(), ParseError> {
        if self.steps.len() >= MOST_STEPS {
            return Err(self.error(at, end, "SVG path has more than 50,000 steps"));
        }
        let finite = match step {
            Step::Move(x, y) | Step::Line(x, y) => x.is_finite() && y.is_finite(),
            Step::Curve(x1, y1, x2, y2, x, y) => {
                x1.is_finite()
                    && y1.is_finite()
                    && x2.is_finite()
                    && y2.is_finite()
                    && x.is_finite()
                    && y.is_finite()
            }
            Step::Close => true,
        };
        if !finite {
            return Err(self.error(at, end, "SVG path coordinates are too large"));
        }
        self.steps.push(step);
        Ok(())
    }

    fn read_number(&mut self) -> Result<f64, ParseError> {
        let start = self.at;
        let length = self.bytes.len();
        if self.at >= length {
            return Err(self.error(start, start, "Expected a number in SVG path"));
        }
        if matches!(self.bytes[self.at], b'+' | b'-') {
            self.at += 1;
        }
        let mut digits = false;
        while self.at < length && self.bytes[self.at].is_ascii_digit() {
            digits = true;
            self.at += 1;
        }
        if self.at < length && self.bytes[self.at] == b'.' {
            self.at += 1;
            while self.at < length && self.bytes[self.at].is_ascii_digit() {
                digits = true;
                self.at += 1;
            }
        }
        if !digits {
            let end = self.char_end(start);
            return Err(self.error(start, end, "Expected a number in SVG path"));
        }
        if self.at < length && matches!(self.bytes[self.at], b'e' | b'E') {
            self.at += 1;
            if self.at < length && matches!(self.bytes[self.at], b'+' | b'-') {
                self.at += 1;
            }
            let power_start = self.at;
            while self.at < length && self.bytes[self.at].is_ascii_digit() {
                self.at += 1;
            }
            if self.at == power_start {
                return Err(self.error(
                    start,
                    self.at,
                    "Expected digits after exponent in SVG path",
                ));
            }
        }
        let slice = &self.source[start..self.at];
        let value = slice
            .parse::<f64>()
            .map_err(|_| self.error(start, self.at, "Invalid number in SVG path"))?;
        if !value.is_finite() {
            return Err(self.error(start, self.at, "Number in SVG path is too large"));
        }
        Ok(value)
    }

    fn read_flag(&mut self) -> Result<bool, ParseError> {
        let start = self.at;
        if self.at >= self.bytes.len() {
            return Err(self.error(start, start, "Expected arc flag `0` or `1` in SVG path"));
        }
        match self.bytes[self.at] {
            b'0' => {
                self.at += 1;
                Ok(false)
            }
            b'1' => {
                self.at += 1;
                Ok(true)
            }
            _ => {
                let end = self.char_end(start);
                Err(self.error(start, end, "Arc flag in SVG path must be `0` or `1`"))
            }
        }
    }

    fn run(&mut self) -> Result<(), ParseError> {
        self.skip_space();
        while self.at < self.bytes.len() {
            let command_at = self.at;
            let byte = self.bytes[self.at];
            if !byte.is_ascii_alphabetic() {
                let end = self.char_end(command_at);
                let message = if self.started {
                    "Expected an SVG path command letter"
                } else {
                    "SVG path must begin with `M` or `m`"
                };
                return Err(self.error(command_at, end, message));
            }
            if !matches!(
                byte,
                b'M' | b'm'
                    | b'L'
                    | b'l'
                    | b'H'
                    | b'h'
                    | b'V'
                    | b'v'
                    | b'C'
                    | b'c'
                    | b'S'
                    | b's'
                    | b'Q'
                    | b'q'
                    | b'T'
                    | b't'
                    | b'A'
                    | b'a'
                    | b'Z'
                    | b'z'
            ) {
                return Err(self.error(
                    command_at,
                    command_at + 1,
                    format!("Unknown SVG path command `{}`", byte as char),
                ));
            }
            if !self.started && !matches!(byte, b'M' | b'm') {
                return Err(self.error(
                    command_at,
                    command_at + 1,
                    "SVG path must begin with `M` or `m`",
                ));
            }
            self.started = true;
            self.at += 1;
            self.skip_space();

            if matches!(byte, b'Z' | b'z') {
                self.push(Step::Close, command_at, command_at + 1)?;
                self.now = self.start;
                self.last_command = 0;
                continue;
            }

            if self.at < self.bytes.len() && self.bytes[self.at] == b',' {
                return Err(self.error(
                    self.at,
                    self.at + 1,
                    "Unexpected comma right after SVG path command",
                ));
            }

            let mut command = byte;
            loop {
                self.step_one(command, command_at)?;
                self.skip_space();
                if self.at >= self.bytes.len() {
                    break;
                }
                let next = self.bytes[self.at];
                if next.is_ascii_alphabetic() {
                    break;
                }
                if next == b',' {
                    let comma_at = self.at;
                    self.at += 1;
                    self.skip_space();
                    if self.at >= self.bytes.len() || self.bytes[self.at].is_ascii_alphabetic() {
                        return Err(self.error(
                            comma_at,
                            comma_at + 1,
                            "Unexpected comma in SVG path",
                        ));
                    }
                }
                // After M/m, subsequent pairs are implicit L/l.
                command = match command {
                    b'M' => b'L',
                    b'm' => b'l',
                    other => other,
                };
            }
        }
        Ok(())
    }

    fn step_one(&mut self, command: u8, command_at: usize) -> Result<(), ParseError> {
        let relative = command.is_ascii_lowercase();
        let from_x = if relative { self.now.0 } else { 0.0 };
        let from_y = if relative { self.now.1 } else { 0.0 };
        match command {
            b'M' | b'm' => {
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push(Step::Move(x, y), command_at, end)?;
                self.now = (x, y);
                self.start = (x, y);
                self.last_command = 0;
            }
            b'L' | b'l' => {
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push(Step::Line(x, y), command_at, end)?;
                self.now = (x, y);
                self.last_command = 0;
            }
            b'H' | b'h' => {
                let x = self.read_number()? + from_x;
                let y = self.now.1;
                let end = self.at;
                self.push(Step::Line(x, y), command_at, end)?;
                self.now = (x, y);
                self.last_command = 0;
            }
            b'V' | b'v' => {
                let x = self.now.0;
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push(Step::Line(x, y), command_at, end)?;
                self.now = (x, y);
                self.last_command = 0;
            }
            b'C' | b'c' => {
                let x1 = self.read_number()? + from_x;
                self.skip_comma();
                let y1 = self.read_number()? + from_y;
                self.skip_comma();
                let x2 = self.read_number()? + from_x;
                self.skip_comma();
                let y2 = self.read_number()? + from_y;
                self.skip_comma();
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push(Step::Curve(x1, y1, x2, y2, x, y), command_at, end)?;
                self.now = (x, y);
                self.last_control = (x2, y2);
                self.last_command = b'C';
            }
            b'S' | b's' => {
                let (x1, y1) = if self.last_command == b'C' {
                    (
                        2.0 * self.now.0 - self.last_control.0,
                        2.0 * self.now.1 - self.last_control.1,
                    )
                } else {
                    self.now
                };
                let x2 = self.read_number()? + from_x;
                self.skip_comma();
                let y2 = self.read_number()? + from_y;
                self.skip_comma();
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push(Step::Curve(x1, y1, x2, y2, x, y), command_at, end)?;
                self.now = (x, y);
                self.last_control = (x2, y2);
                self.last_command = b'C';
            }
            b'Q' | b'q' => {
                let control_x = self.read_number()? + from_x;
                self.skip_comma();
                let control_y = self.read_number()? + from_y;
                self.skip_comma();
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push_quadratic(control_x, control_y, x, y, command_at, end)?;
            }
            b'T' | b't' => {
                let (control_x, control_y) = if self.last_command == b'Q' {
                    (
                        2.0 * self.now.0 - self.last_control.0,
                        2.0 * self.now.1 - self.last_control.1,
                    )
                } else {
                    self.now
                };
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push_quadratic(control_x, control_y, x, y, command_at, end)?;
            }
            b'A' | b'a' => {
                let radius_x = self.read_number()?;
                self.skip_comma();
                let radius_y = self.read_number()?;
                self.skip_comma();
                let turn_degrees = self.read_number()?;
                self.skip_comma();
                let large = self.read_flag()?;
                self.skip_comma();
                let sweep = self.read_flag()?;
                self.skip_comma();
                let x = self.read_number()? + from_x;
                self.skip_comma();
                let y = self.read_number()? + from_y;
                let end = self.at;
                self.push_arc(
                    radius_x,
                    radius_y,
                    turn_degrees,
                    large,
                    sweep,
                    x,
                    y,
                    command_at,
                    end,
                )?;
                self.now = (x, y);
                self.last_command = 0;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn push_quadratic(
        &mut self,
        control_x: f64,
        control_y: f64,
        x: f64,
        y: f64,
        at: usize,
        end: usize,
    ) -> Result<(), ParseError> {
        let first_x = self.now.0 + (2.0 / 3.0) * (control_x - self.now.0);
        let first_y = self.now.1 + (2.0 / 3.0) * (control_y - self.now.1);
        let second_x = x + (2.0 / 3.0) * (control_x - x);
        let second_y = y + (2.0 / 3.0) * (control_y - y);
        self.push(
            Step::Curve(first_x, first_y, second_x, second_y, x, y),
            at,
            end,
        )?;
        self.now = (x, y);
        self.last_control = (control_x, control_y);
        self.last_command = b'Q';
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn push_arc(
        &mut self,
        radius_x_in: f64,
        radius_y_in: f64,
        turn_degrees: f64,
        large: bool,
        sweep: bool,
        x: f64,
        y: f64,
        at: usize,
        end: usize,
    ) -> Result<(), ParseError> {
        let (start_x, start_y) = self.now;
        if !x.is_finite() || !y.is_finite() {
            return Err(self.error(at, end, "SVG path coordinates are too large"));
        }
        if start_x == x && start_y == y {
            return Ok(());
        }
        let mut radius_x = radius_x_in.abs();
        let mut radius_y = radius_y_in.abs();
        if radius_x == 0.0 || radius_y == 0.0 {
            return self.push(Step::Line(x, y), at, end);
        }

        let turn = (turn_degrees % 360.0) * (PI / 180.0);
        let cos_turn = turn.cos();
        let sin_turn = turn.sin();

        let half_x = (start_x - x) * 0.5;
        let half_y = (start_y - y) * 0.5;
        let rotated_x = cos_turn * half_x + sin_turn * half_y;
        let rotated_y = -sin_turn * half_x + cos_turn * half_y;

        let unit_x = rotated_x / radius_x;
        let unit_y = rotated_y / radius_y;
        let stretch = unit_x * unit_x + unit_y * unit_y;
        if !stretch.is_finite() || stretch == 0.0 {
            return self.push(Step::Line(x, y), at, end);
        }
        if stretch > 1.0 {
            let scale = stretch.sqrt();
            radius_x *= scale;
            radius_y *= scale;
            if !radius_x.is_finite() || !radius_y.is_finite() {
                return self.push(Step::Line(x, y), at, end);
            }
        }

        let scaled_x = rotated_x / radius_x;
        let scaled_y = rotated_y / radius_y;
        let ratio = scaled_x * scaled_x + scaled_y * scaled_y;
        let factor = if ratio <= 0.0 || !ratio.is_finite() {
            0.0
        } else {
            ((1.0 - ratio) / ratio).max(0.0).sqrt()
        };
        let sign = if large == sweep { -1.0 } else { 1.0 };
        let middle_x = sign * factor * radius_x * scaled_y;
        let middle_y = -sign * factor * radius_y * scaled_x;

        let center_x = cos_turn * middle_x - sin_turn * middle_y + (start_x + x) * 0.5;
        let center_y = sin_turn * middle_x + cos_turn * middle_y + (start_y + y) * 0.5;

        let from_unit_x = (rotated_x - middle_x) / radius_x;
        let from_unit_y = (rotated_y - middle_y) / radius_y;
        let to_unit_x = (-rotated_x - middle_x) / radius_x;
        let to_unit_y = (-rotated_y - middle_y) / radius_y;

        let begin_angle = from_unit_y.atan2(from_unit_x);
        let mut sweep_angle = (from_unit_x * to_unit_y - from_unit_y * to_unit_x)
            .atan2(from_unit_x * to_unit_x + from_unit_y * to_unit_y);
        if !sweep && sweep_angle > 0.0 {
            sweep_angle -= 2.0 * PI;
        } else if sweep && sweep_angle < 0.0 {
            sweep_angle += 2.0 * PI;
        }
        if !begin_angle.is_finite() || !sweep_angle.is_finite() {
            return self.push(Step::Line(x, y), at, end);
        }

        let mut pieces = 1usize;
        while pieces < 8 && sweep_angle.abs() > FRAC_PI_4 * pieces as f64 {
            pieces += 1;
        }
        let step_angle = sweep_angle / pieces as f64;
        let handle = (4.0 / 3.0) * (step_angle * 0.25).sin() / (step_angle * 0.25).cos();

        let place = |local_x: f64, local_y: f64| -> (f64, f64) {
            (
                cos_turn * (radius_x * local_x) - sin_turn * (radius_y * local_y) + center_x,
                sin_turn * (radius_x * local_x) + cos_turn * (radius_y * local_y) + center_y,
            )
        };

        for part in 0..pieces {
            let angle_from = begin_angle + step_angle * part as f64;
            let angle_to = begin_angle + step_angle * (part + 1) as f64;
            let (cos_from, sin_from) = (angle_from.cos(), angle_from.sin());
            let (cos_to, sin_to) = (angle_to.cos(), angle_to.sin());
            let (x1, y1) = place(cos_from - handle * sin_from, sin_from + handle * cos_from);
            let (x2, y2) = place(cos_to + handle * sin_to, sin_to - handle * cos_to);
            let (end_x, end_y) = if part + 1 == pieces {
                (x, y)
            } else {
                place(cos_to, sin_to)
            };
            self.push(Step::Curve(x1, y1, x2, y2, end_x, end_y), at, end)?;
        }
        Ok(())
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(first: f64, second: f64) -> bool {
        (first - second).abs() < 1e-6
    }

    #[test]
    fn empty_and_basic_commands() {
        assert_eq!(parse("").unwrap(), vec![]);
        assert_eq!(parse(" \t\n\r ").unwrap(), vec![]);
        assert_eq!(
            parse("M4 4h16v16z").unwrap(),
            vec![
                Step::Move(4.0, 4.0),
                Step::Line(20.0, 4.0),
                Step::Line(20.0, 20.0),
                Step::Close,
            ]
        );
    }

    #[test]
    fn compact_numbers_and_implicit_lines() {
        assert_eq!(
            parse("M.5.5 1-2+3.5e1-4.25").unwrap(),
            vec![
                Step::Move(0.5, 0.5),
                Step::Line(1.0, -2.0),
                Step::Line(35.0, -4.25),
            ]
        );
        assert_eq!(
            parse("m10 20 5-5 -2 3Z").unwrap(),
            vec![
                Step::Move(10.0, 20.0),
                Step::Line(15.0, 15.0),
                Step::Line(13.0, 18.0),
                Step::Close,
            ]
        );
    }

    #[test]
    fn curves_smooth_and_quadratic() {
        let steps = parse("M0 0 C10 0 20 10 20 20 S30 40 40 40").unwrap();
        assert_eq!(steps.len(), 3);
        // S reflects (20, 10) across (20, 20) -> (20, 30)
        assert_eq!(steps[2], Step::Curve(20.0, 30.0, 30.0, 40.0, 40.0, 40.0));

        // S without preceding C uses current point
        let steps = parse("M0 0 L10 10 S20 30 40 50").unwrap();
        assert_eq!(steps[2], Step::Curve(10.0, 10.0, 20.0, 30.0, 40.0, 50.0));

        // Q and T
        let steps = parse("M0 0 Q30 60 60 0 T120 0").unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[1], Step::Curve(20.0, 40.0, 40.0, 40.0, 60.0, 0.0));
        // T reflects (30, 60) across (60, 0) -> (90, -60)
        assert_eq!(steps[2], Step::Curve(80.0, -40.0, 100.0, -40.0, 120.0, 0.0));
    }

    #[test]
    fn arc_flags_without_spaces_and_geometry() {
        // Semicircle from (0, 10) to (20, 10) with radius 10 and sweep 1.
        let steps = parse("M0 10A10 10 0 0120 10").unwrap();
        assert_eq!(steps[0], Step::Move(0.0, 10.0));
        assert!(steps.len() >= 5);
        let last = *steps.last().unwrap();
        let Step::Curve(_, _, _, _, end_x, end_y) = last else {
            panic!("expected curve");
        };
        assert!(close(end_x, 20.0) && close(end_y, 10.0));
        // Midpoint of upper semicircle (y goes down in SVG, sweep 1 goes through top (10, 0)).
        let Step::Curve(_, _, _, _, middle_x, middle_y) = steps[2] else {
            panic!("expected curve");
        };
        assert!(close(middle_x, 10.0) && close(middle_y, 0.0));

        // Degenerate zero radius becomes a line.
        assert_eq!(
            parse("M0 0 A0 10 0 0010 20").unwrap(),
            vec![Step::Move(0.0, 0.0), Step::Line(10.0, 20.0)]
        );
        // Zero-length arc is omitted.
        assert_eq!(
            parse("M5 5 A10 10 0 115 5").unwrap(),
            vec![Step::Move(5.0, 5.0)]
        );
    }

    #[test]
    fn errors_point_at_exact_offset() {
        let error = parse("L10 20").unwrap_err();
        assert_eq!((error.at, error.end), (0, 1));

        let error = parse("M0 0 X10").unwrap_err();
        assert_eq!((error.at, error.end), (5, 6));

        let error = parse("M0 0 A10 10 0 2 0 10 10").unwrap_err();
        assert_eq!((error.at, error.end), (14, 15));

        let error = parse("M0 0,").unwrap_err();
        assert_eq!((error.at, error.end), (4, 5));

        let error = parse("M0 0 L10").unwrap_err();
        assert_eq!(error.at, 8);

        let error = parse("M1e999 0").unwrap_err();
        assert_eq!((error.at, error.end), (1, 6));
    }

    #[test]
    fn fuzz_random_inputs_never_panic_and_finish_fast() {
        let mut seed: u64 = 0x5EED_CAFE_1234_5678;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let alphabet = b"MmLlHhVvCcSsQqTtAaZz0123456789.,+-eE \t\n!?@#";
        let mut buffer = String::new();
        for case in 0..20_000 {
            buffer.clear();
            let length = (next() % 64) as usize;
            if case % 3 == 0 {
                buffer.push('M');
            }
            for _ in 0..length {
                let byte = alphabet[(next() as usize) % alphabet.len()];
                buffer.push(byte as char);
            }
            if let Ok(steps) = parse(&buffer) {
                assert!(steps.len() <= MOST_STEPS);
                for step in steps {
                    match step {
                        Step::Move(x, y) | Step::Line(x, y) => {
                            assert!(x.is_finite() && y.is_finite());
                        }
                        Step::Curve(x1, y1, x2, y2, x, y) => {
                            assert!(
                                x1.is_finite()
                                    && y1.is_finite()
                                    && x2.is_finite()
                                    && y2.is_finite()
                                    && x.is_finite()
                                    && y.is_finite()
                            );
                        }
                        Step::Close => {}
                    }
                }
            }
        }
        // Extreme arc radii and exponents.
        for tricky in [
            "M0 0 A1e300 1e300 45 11100 100",
            "M0 0 A1e-300 1e-300 45 11100 100",
            "M1e308 0 l1e308 0",
            "M0 0 A10 10 1e20 0110 10",
            "M0 0\u{00E9}",
        ] {
            let _ = parse(tricky);
        }
    }
}
