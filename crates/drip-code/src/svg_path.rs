//! SVG path data parser (SVG 1.1 / SVG 2): turns `M L H V C S Q T A Z` (absolute and relative)
//! into [`Step`]s (`Move`, `Line`, `Curve`, `Close`) with no external crates.

use std::f64::consts::{FRAC_PI_4, PI};

/// Maximum number of output steps, matching the canvas path step limit.
pub const MAX_STEPS: usize = 50_000;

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
    let mut p = Parser {
        src: input,
        bytes: input.as_bytes(),
        at: 0,
        steps: Vec::new(),
        cur: (0.0, 0.0),
        start: (0.0, 0.0),
        last_cmd: 0,
        last_ctrl: (0.0, 0.0),
        started: false,
    };
    p.run()?;
    Ok(p.steps)
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    at: usize,
    steps: Vec<Step>,
    cur: (f64, f64),
    start: (f64, f64),
    last_cmd: u8,
    last_ctrl: (f64, f64),
    started: bool,
}

impl<'a> Parser<'a> {
    fn err(&self, at: usize, end: usize, message: impl Into<String>) -> ParseError {
        ParseError {
            at,
            end: end.max(at),
            message: message.into(),
        }
    }

    fn char_end(&self, at: usize) -> usize {
        self.src[at..]
            .chars()
            .next()
            .map_or(at, |ch| at + ch.len_utf8())
    }

    fn skip_ws(&mut self) {
        while self.at < self.bytes.len() && is_ws(self.bytes[self.at]) {
            self.at += 1;
        }
    }

    fn skip_ws_comma(&mut self) {
        self.skip_ws();
        if self.at < self.bytes.len() && self.bytes[self.at] == b',' {
            self.at += 1;
            self.skip_ws();
        }
    }

    fn push(&mut self, step: Step, at: usize, end: usize) -> Result<(), ParseError> {
        if self.steps.len() >= MAX_STEPS {
            return Err(self.err(at, end, "SVG path has more than 50,000 steps"));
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
            return Err(self.err(at, end, "SVG path coordinates are too large"));
        }
        self.steps.push(step);
        Ok(())
    }

    fn read_num(&mut self) -> Result<f64, ParseError> {
        let start = self.at;
        let len = self.bytes.len();
        if self.at >= len {
            return Err(self.err(start, start, "Expected a number in SVG path"));
        }
        if matches!(self.bytes[self.at], b'+' | b'-') {
            self.at += 1;
        }
        let mut digits = false;
        while self.at < len && self.bytes[self.at].is_ascii_digit() {
            digits = true;
            self.at += 1;
        }
        if self.at < len && self.bytes[self.at] == b'.' {
            self.at += 1;
            while self.at < len && self.bytes[self.at].is_ascii_digit() {
                digits = true;
                self.at += 1;
            }
        }
        if !digits {
            let end = self.char_end(start);
            return Err(self.err(start, end, "Expected a number in SVG path"));
        }
        if self.at < len && matches!(self.bytes[self.at], b'e' | b'E') {
            self.at += 1;
            if self.at < len && matches!(self.bytes[self.at], b'+' | b'-') {
                self.at += 1;
            }
            let exp_start = self.at;
            while self.at < len && self.bytes[self.at].is_ascii_digit() {
                self.at += 1;
            }
            if self.at == exp_start {
                return Err(self.err(start, self.at, "Expected digits after exponent in SVG path"));
            }
        }
        let slice = &self.src[start..self.at];
        let val = slice
            .parse::<f64>()
            .map_err(|_| self.err(start, self.at, "Invalid number in SVG path"))?;
        if !val.is_finite() {
            return Err(self.err(start, self.at, "Number in SVG path is too large"));
        }
        Ok(val)
    }

    fn read_flag(&mut self) -> Result<bool, ParseError> {
        let start = self.at;
        if self.at >= self.bytes.len() {
            return Err(self.err(start, start, "Expected arc flag `0` or `1` in SVG path"));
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
                Err(self.err(start, end, "Arc flag in SVG path must be `0` or `1`"))
            }
        }
    }

    fn run(&mut self) -> Result<(), ParseError> {
        self.skip_ws();
        while self.at < self.bytes.len() {
            let cmd_at = self.at;
            let b = self.bytes[self.at];
            if !b.is_ascii_alphabetic() {
                let end = self.char_end(cmd_at);
                let msg = if self.started {
                    "Expected an SVG path command letter"
                } else {
                    "SVG path must begin with `M` or `m`"
                };
                return Err(self.err(cmd_at, end, msg));
            }
            if !matches!(
                b,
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
                return Err(self.err(
                    cmd_at,
                    cmd_at + 1,
                    format!("Unknown SVG path command `{}`", b as char),
                ));
            }
            if !self.started && !matches!(b, b'M' | b'm') {
                return Err(self.err(cmd_at, cmd_at + 1, "SVG path must begin with `M` or `m`"));
            }
            self.started = true;
            self.at += 1;
            self.skip_ws();

            if matches!(b, b'Z' | b'z') {
                self.push(Step::Close, cmd_at, cmd_at + 1)?;
                self.cur = self.start;
                self.last_cmd = 0;
                continue;
            }

            if self.at < self.bytes.len() && self.bytes[self.at] == b',' {
                return Err(self.err(
                    self.at,
                    self.at + 1,
                    "Unexpected comma right after SVG path command",
                ));
            }

            let mut cmd = b;
            loop {
                self.exec_one(cmd, cmd_at)?;
                self.skip_ws();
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
                    self.skip_ws();
                    if self.at >= self.bytes.len() || self.bytes[self.at].is_ascii_alphabetic() {
                        return Err(self.err(
                            comma_at,
                            comma_at + 1,
                            "Unexpected comma in SVG path",
                        ));
                    }
                }
                // After M/m, subsequent pairs are implicit L/l.
                cmd = match cmd {
                    b'M' => b'L',
                    b'm' => b'l',
                    other => other,
                };
            }
        }
        Ok(())
    }

    fn exec_one(&mut self, cmd: u8, cmd_at: usize) -> Result<(), ParseError> {
        let rel = cmd.is_ascii_lowercase();
        let ox = if rel { self.cur.0 } else { 0.0 };
        let oy = if rel { self.cur.1 } else { 0.0 };
        match cmd {
            b'M' | b'm' => {
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push(Step::Move(x, y), cmd_at, end)?;
                self.cur = (x, y);
                self.start = (x, y);
                self.last_cmd = 0;
            }
            b'L' | b'l' => {
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push(Step::Line(x, y), cmd_at, end)?;
                self.cur = (x, y);
                self.last_cmd = 0;
            }
            b'H' | b'h' => {
                let x = self.read_num()? + ox;
                let y = self.cur.1;
                let end = self.at;
                self.push(Step::Line(x, y), cmd_at, end)?;
                self.cur = (x, y);
                self.last_cmd = 0;
            }
            b'V' | b'v' => {
                let x = self.cur.0;
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push(Step::Line(x, y), cmd_at, end)?;
                self.cur = (x, y);
                self.last_cmd = 0;
            }
            b'C' | b'c' => {
                let x1 = self.read_num()? + ox;
                self.skip_ws_comma();
                let y1 = self.read_num()? + oy;
                self.skip_ws_comma();
                let x2 = self.read_num()? + ox;
                self.skip_ws_comma();
                let y2 = self.read_num()? + oy;
                self.skip_ws_comma();
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push(Step::Curve(x1, y1, x2, y2, x, y), cmd_at, end)?;
                self.cur = (x, y);
                self.last_ctrl = (x2, y2);
                self.last_cmd = b'C';
            }
            b'S' | b's' => {
                let (x1, y1) = if self.last_cmd == b'C' {
                    (
                        2.0 * self.cur.0 - self.last_ctrl.0,
                        2.0 * self.cur.1 - self.last_ctrl.1,
                    )
                } else {
                    self.cur
                };
                let x2 = self.read_num()? + ox;
                self.skip_ws_comma();
                let y2 = self.read_num()? + oy;
                self.skip_ws_comma();
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push(Step::Curve(x1, y1, x2, y2, x, y), cmd_at, end)?;
                self.cur = (x, y);
                self.last_ctrl = (x2, y2);
                self.last_cmd = b'C';
            }
            b'Q' | b'q' => {
                let qx = self.read_num()? + ox;
                self.skip_ws_comma();
                let qy = self.read_num()? + oy;
                self.skip_ws_comma();
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push_quad(qx, qy, x, y, cmd_at, end)?;
            }
            b'T' | b't' => {
                let (qx, qy) = if self.last_cmd == b'Q' {
                    (
                        2.0 * self.cur.0 - self.last_ctrl.0,
                        2.0 * self.cur.1 - self.last_ctrl.1,
                    )
                } else {
                    self.cur
                };
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push_quad(qx, qy, x, y, cmd_at, end)?;
            }
            b'A' | b'a' => {
                let rx = self.read_num()?;
                self.skip_ws_comma();
                let ry = self.read_num()?;
                self.skip_ws_comma();
                let rot = self.read_num()?;
                self.skip_ws_comma();
                let large = self.read_flag()?;
                self.skip_ws_comma();
                let sweep = self.read_flag()?;
                self.skip_ws_comma();
                let x = self.read_num()? + ox;
                self.skip_ws_comma();
                let y = self.read_num()? + oy;
                let end = self.at;
                self.push_arc(rx, ry, rot, large, sweep, x, y, cmd_at, end)?;
                self.cur = (x, y);
                self.last_cmd = 0;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn push_quad(
        &mut self,
        qx: f64,
        qy: f64,
        x: f64,
        y: f64,
        at: usize,
        end: usize,
    ) -> Result<(), ParseError> {
        let cx1 = self.cur.0 + (2.0 / 3.0) * (qx - self.cur.0);
        let cy1 = self.cur.1 + (2.0 / 3.0) * (qy - self.cur.1);
        let cx2 = x + (2.0 / 3.0) * (qx - x);
        let cy2 = y + (2.0 / 3.0) * (qy - y);
        self.push(Step::Curve(cx1, cy1, cx2, cy2, x, y), at, end)?;
        self.cur = (x, y);
        self.last_ctrl = (qx, qy);
        self.last_cmd = b'Q';
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn push_arc(
        &mut self,
        rx_in: f64,
        ry_in: f64,
        rot_deg: f64,
        large: bool,
        sweep: bool,
        x: f64,
        y: f64,
        at: usize,
        end: usize,
    ) -> Result<(), ParseError> {
        let (x0, y0) = self.cur;
        if !x.is_finite() || !y.is_finite() {
            return Err(self.err(at, end, "SVG path coordinates are too large"));
        }
        if x0 == x && y0 == y {
            return Ok(());
        }
        let mut rx = rx_in.abs();
        let mut ry = ry_in.abs();
        if rx == 0.0 || ry == 0.0 {
            return self.push(Step::Line(x, y), at, end);
        }

        let phi = (rot_deg % 360.0) * (PI / 180.0);
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();

        let dx2 = (x0 - x) * 0.5;
        let dy2 = (y0 - y) * 0.5;
        let x1p = cos_phi * dx2 + sin_phi * dy2;
        let y1p = -sin_phi * dx2 + cos_phi * dy2;

        let ux0 = x1p / rx;
        let uy0 = y1p / ry;
        let lambda = ux0 * ux0 + uy0 * uy0;
        if !lambda.is_finite() || lambda == 0.0 {
            return self.push(Step::Line(x, y), at, end);
        }
        if lambda > 1.0 {
            let s = lambda.sqrt();
            rx *= s;
            ry *= s;
            if !rx.is_finite() || !ry.is_finite() {
                return self.push(Step::Line(x, y), at, end);
            }
        }

        let ux1 = x1p / rx;
        let uy1 = y1p / ry;
        let r2 = ux1 * ux1 + uy1 * uy1;
        let factor = if r2 <= 0.0 || !r2.is_finite() {
            0.0
        } else {
            ((1.0 - r2) / r2).max(0.0).sqrt()
        };
        let sign = if large == sweep { -1.0 } else { 1.0 };
        let cxp = sign * factor * rx * uy1;
        let cyp = -sign * factor * ry * ux1;

        let cx = cos_phi * cxp - sin_phi * cyp + (x0 + x) * 0.5;
        let cy = sin_phi * cxp + cos_phi * cyp + (y0 + y) * 0.5;

        let ux = (x1p - cxp) / rx;
        let uy = (y1p - cyp) / ry;
        let vx = (-x1p - cxp) / rx;
        let vy = (-y1p - cyp) / ry;

        let theta1 = uy.atan2(ux);
        let mut dtheta = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if !sweep && dtheta > 0.0 {
            dtheta -= 2.0 * PI;
        } else if sweep && dtheta < 0.0 {
            dtheta += 2.0 * PI;
        }
        if !theta1.is_finite() || !dtheta.is_finite() {
            return self.push(Step::Line(x, y), at, end);
        }

        let mut pieces = 1usize;
        while pieces < 8 && dtheta.abs() > FRAC_PI_4 * pieces as f64 {
            pieces += 1;
        }
        let delta = dtheta / pieces as f64;
        let alpha = (4.0 / 3.0) * (delta * 0.25).sin() / (delta * 0.25).cos();

        let map = |px: f64, py: f64| -> (f64, f64) {
            (
                cos_phi * (rx * px) - sin_phi * (ry * py) + cx,
                sin_phi * (rx * px) + cos_phi * (ry * py) + cy,
            )
        };

        for i in 0..pieces {
            let t0 = theta1 + delta * i as f64;
            let t1 = theta1 + delta * (i + 1) as f64;
            let (c0, s0) = (t0.cos(), t0.sin());
            let (c1, s1) = (t1.cos(), t1.sin());
            let (x1, y1) = map(c0 - alpha * s0, s0 + alpha * c0);
            let (x2, y2) = map(c1 + alpha * s1, s1 - alpha * c1);
            let (ex, ey) = if i + 1 == pieces { (x, y) } else { map(c1, s1) };
            self.push(Step::Curve(x1, y1, x2, y2, ex, ey), at, end)?;
        }
        Ok(())
    }
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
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
        // Semicircle from (0, 10) to (20, 10) with r=10, sweep=1
        let steps = parse("M0 10A10 10 0 0120 10").unwrap();
        assert_eq!(steps[0], Step::Move(0.0, 10.0));
        assert!(steps.len() >= 5); // 180 deg / 45 deg = 4 cubics + move
        let last = *steps.last().unwrap();
        let Step::Curve(_, _, _, _, ex, ey) = last else {
            panic!("expected curve");
        };
        assert!(approx(ex, 20.0) && approx(ey, 10.0));
        // Midpoint of upper semicircle (y goes down in SVG, sweep=1 clockwise goes through top (10, 0))
        let Step::Curve(_, _, _, _, mx, my) = steps[2] else {
            panic!("expected curve");
        };
        assert!(approx(mx, 10.0) && approx(my, 0.0));

        // Degenerate zero radius -> line
        assert_eq!(
            parse("M0 0 A0 10 0 0010 20").unwrap(),
            vec![Step::Move(0.0, 0.0), Step::Line(10.0, 20.0)]
        );
        // Zero-length arc -> omitted
        assert_eq!(
            parse("M5 5 A10 10 0 115 5").unwrap(),
            vec![Step::Move(5.0, 5.0)]
        );
    }

    #[test]
    fn errors_point_at_exact_offset() {
        let err = parse("L10 20").unwrap_err();
        assert_eq!((err.at, err.end), (0, 1));

        let err = parse("M0 0 X10").unwrap_err();
        assert_eq!((err.at, err.end), (5, 6));

        let err = parse("M0 0 A10 10 0 2 0 10 10").unwrap_err();
        assert_eq!((err.at, err.end), (14, 15));

        let err = parse("M0 0,").unwrap_err();
        assert_eq!((err.at, err.end), (4, 5));

        let err = parse("M0 0 L10").unwrap_err();
        assert_eq!(err.at, 8);

        let err = parse("M1e999 0").unwrap_err();
        assert_eq!((err.at, err.end), (1, 6));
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
        let mut buf = String::new();
        for case in 0..20_000 {
            buf.clear();
            let len = (next() % 64) as usize;
            if case % 3 == 0 {
                buf.push('M');
            }
            for _ in 0..len {
                let b = alphabet[(next() as usize) % alphabet.len()];
                buf.push(b as char);
            }
            if let Ok(steps) = parse(&buf) {
                assert!(steps.len() <= MAX_STEPS);
                for s in steps {
                    match s {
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
        // Extreme arc radii & exponents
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
