//! Writes source the one way it should look. It never changes the words, except for a comma before a closing bracket
//! and a name that says the same twice: `Row(name: name)` becomes `Row(name:)`.
//!
//! Something stays on one line when it was on one and fits. Otherwise it breaks at its points: a list after each
//! thing, a block after each statement, signs after each sign. A broken list was written with line breaks the next
//! time, so it breaks again, and formatting twice changes nothing more.

use crate::error::Error;
use crate::read::{Layout, Part, PartKind, read};
use crate::words::Kind;

pub(crate) const WIDTH: usize = 110;
const STEP: usize = 2;

/// Formats a file, or gives what is wrong with it. Only a long text, name or comment can go past column 110.
pub fn format(source: &str) -> Result<String, Vec<Error>> {
    let (_, errors, layout) = read(source, false);
    if errors.is_empty() {
        Ok(write(source, layout))
    } else {
        Err(errors)
    }
}

struct Writer<'a> {
    source: &'a str,
    layout: Layout,
    /// The parts right inside each part, in order.
    inside: Vec<Vec<usize>>,
    /// It has a line break or a comment inside, so it can't be on one line.
    broken: Vec<bool>,
    /// The branches of an `if` that all get lines of their own.
    open: Vec<bool>,
    /// The first word of a statement.
    first: Vec<bool>,
    /// Words that are left out.
    dropped: Vec<bool>,
    /// The width of all words before this one, with their spaces, as if they were on one line.
    widths: Vec<usize>,
    /// The number of comments before each word, counted from the start of the file.
    comments: Vec<usize>,
    out: String,
    column: usize,
    /// How far the line that is being written is moved in.
    indent: usize,
    /// The last word that has to fit on the line of the part being written.
    last: usize,
    line_start: bool,
    /// The comments before this word are written.
    commented: usize,
    /// Comments after code: where they start in `out`, and their column.
    trailing: Vec<(usize, usize)>,
}

pub(crate) fn write(source: &str, mut layout: Layout) -> String {
    let count = layout.words.len();
    // Parts from the outside in. One that starts and ends with another was noted after what is inside it.
    let mut parts: Vec<(usize, Part)> = layout.parts.drain(..).enumerate().collect();
    parts.sort_by_key(|(at, part)| (part.start, usize::MAX - part.end, usize::MAX - at));
    layout.parts = parts.into_iter().map(|(_, part)| part).collect();

    let (mut first, mut dropped) = (vec![false; count], vec![false; count]);
    layout.short.iter().for_each(|&at| dropped[at] = true);
    for part in &layout.parts {
        if part.kind == PartKind::Block {
            part.points.iter().for_each(|&at| first[at] = true);
        }
        if part.kind == PartKind::List && layout.words[part.end - 1].kind == Kind::Comma {
            dropped[part.end - 1] = true;
        }
    }

    let mut inside = vec![vec![]; layout.parts.len()];
    let mut above: Vec<usize> = vec![];
    let mut parents = vec![0; layout.parts.len()];
    for (at, part) in layout.parts.iter().enumerate() {
        while above
            .last()
            .is_some_and(|&last| layout.parts[last].end < part.start)
        {
            above.pop();
        }
        if let Some(&parent) = above.last() {
            inside[parent].push(at);
            parents[at] = parent;
        }
        above.push(at);
    }

    let mut writer = Writer {
        source,
        layout,
        inside,
        broken: vec![],
        open: vec![false; count],
        first,
        dropped,
        widths: vec![0],
        comments: vec![0],
        out: String::new(),
        column: 0,
        indent: 0,
        last: count - 1,
        line_start: true,
        commented: 0,
        trailing: vec![],
    };
    for at in 0..count {
        let width = writer.widths[at] + writer.space(at) + writer.width(at);
        writer.widths.push(width);
        let (from, to) = writer.layout.words[at].comments;
        writer.comments.push(writer.comments[at] + to - from);
    }
    writer.broken = writer
        .layout
        .parts
        .iter()
        .map(|part| writer.breaks(part))
        .collect();
    for at in (1..writer.broken.len()).rev() {
        if writer.broken[at] {
            writer.broken[parents[at]] = true;
        }
    }
    writer.file();
    writer.align_comments()
}

impl Writer<'_> {
    fn text(&self, at: usize) -> &str {
        let word = self.layout.words[at];
        &self.source[word.start..word.end]
    }

    fn width(&self, at: usize) -> usize {
        if self.dropped[at] {
            0
        } else {
            self.text(at).chars().count()
        }
    }

    /// The spaces before a word when it isn't the first on its line.
    fn space(&self, at: usize) -> usize {
        if at == 0 || self.layout.tight[at] || self.dropped[at] {
            return 0;
        }
        let (before, kind) = (self.layout.words[at - 1].kind, self.layout.words[at].kind);
        let closes = matches!(
            kind,
            Kind::Comma | Kind::Colon | Kind::ParenClose | Kind::BracketClose | Kind::End
        );
        if closes || matches!(before, Kind::ParenOpen | Kind::BracketOpen) {
            0
        } else if self.first[at] && before != Kind::BraceOpen && before != Kind::FatArrow {
            2
        } else {
            1
        }
    }

    /// The width of these words on one line, without the space before the first.
    fn flat_width(&self, from: usize, to: usize) -> usize {
        self.widths[to + 1] - self.widths[from] - self.space(from)
    }

    fn has_comments(&self, from: usize, to: usize) -> bool {
        self.comments[to + 1] > self.comments[from]
    }

    /// The source has a line break or a comment at a place where this part breaks.
    fn breaks(&self, part: &Part) -> bool {
        if part.kind == PartKind::Text {
            return false;
        }
        if part.start < part.end && self.has_comments(part.start + 1, part.end) {
            return true;
        }
        let line = |at: usize| self.layout.words[at].line;
        match part.kind {
            PartKind::List | PartKind::Block => {
                !part.points.is_empty()
                    && (line(part.end) || part.points.iter().any(|&at| line(at)))
            }
            // An `if` that is a statement breaks in its blocks and not before its `else`.
            PartKind::If if self.first[part.start] => false,
            _ => part.points.iter().any(|&at| line(at)),
        }
    }

    /// The words that come after a part on its line, up to the next bracket that can break.
    fn after(&self, end: usize) -> usize {
        let (mut width, mut names) = (0, 0);
        for at in end + 1..=self.last {
            if width > WIDTH || self.has_comments(at, at) {
                break;
            }
            width += self.space(at) + self.width(at);
            // The names in `{ a, b =>` stay behind the brace, so the break comes after them.
            if self.layout.words[at].kind == Kind::BraceOpen {
                names = self.names_end(at);
            }
            if at < names {
                continue;
            }
            // Empty brackets never break.
            let empty = |close| {
                self.layout.words[at + 1].kind == close && !self.has_comments(at + 1, at + 1)
            };
            let breaks = match self.layout.words[at].kind {
                Kind::ParenOpen => !empty(Kind::ParenClose),
                Kind::BracketOpen => !empty(Kind::BracketClose),
                Kind::BraceOpen => !empty(Kind::BraceClose),
                _ => at == names,
            };
            if breaks {
                break;
            }
        }
        width
    }

    /// The `=>` of a block that starts with names, or 0.
    fn names_end(&self, open: usize) -> usize {
        let words = &self.layout.words[open + 1..];
        let count = words
            .iter()
            .take_while(|word| matches!(word.kind, Kind::Name | Kind::Comma))
            .count();
        if count > 0 && words[count].kind == Kind::FatArrow {
            open + 1 + count
        } else {
            0
        }
    }

    fn fits(&self, from: usize, to: usize) -> bool {
        let space = if self.line_start { 0 } else { self.space(from) };
        self.column + space + self.flat_width(from, to) + self.after(to) <= WIDTH
    }

    // Writing.

    fn put(&mut self, text: &str) {
        self.out.push_str(text);
        self.column += text.chars().count();
    }

    fn new_line(&mut self, blank: bool) {
        if !self.out.is_empty() {
            self.out.push_str(if blank { "\n\n" } else { "\n" });
        }
        self.out.extend(std::iter::repeat_n(' ', self.indent));
        self.column = self.indent;
        self.line_start = true;
    }

    /// Writes the comments before a word. `blank` keeps an empty line before the first one.
    fn write_comments(&mut self, at: usize, mut blank: bool) {
        self.commented = at;
        let (from, to) = self.layout.words[at].comments;
        for index in from..to {
            let comment = self.layout.comments[index];
            if comment.line {
                self.new_line(blank && comment.blank);
            } else {
                self.trailing.push((self.out.len(), self.column));
                self.put(" ");
            }
            let source = self.source;
            self.put(&source[comment.start..comment.end]);
            blank = true;
        }
    }

    /// Starts a line for a word, after its comments.
    fn start_line(&mut self, at: usize, blank: bool) {
        self.write_comments(at, blank);
        let (from, to) = self.layout.words[at].comments;
        self.new_line((blank || from < to) && self.layout.words[at].blank);
    }

    fn word(&mut self, at: usize) {
        if self.dropped[at] {
            return;
        }
        if self.commented != at && self.has_comments(at, at) {
            self.indent += STEP;
            self.start_line(at, false);
            self.indent -= STEP;
        }
        if !self.line_start {
            self.put(&" ".repeat(self.space(at)));
        }
        self.line_start = false;
        let word = self.layout.words[at];
        let source = self.source;
        self.put(&source[word.start..word.end]);
    }

    /// Writes words, and the parts of `part` among them.
    fn words(&mut self, part: usize, from: usize, to: usize) {
        let mut next = self.inside[part].partition_point(|&at| self.layout.parts[at].start < from);
        let mut at = from;
        while at <= to {
            match self.inside[part].get(next) {
                Some(&inner) if self.layout.parts[inner].start == at => {
                    self.part(inner);
                    at = self.layout.parts[inner].end + 1;
                    next += 1;
                }
                _ => {
                    self.word(at);
                    at += 1;
                }
            }
        }
    }

    /// The same, where nothing after `to` has to fit on the line.
    fn line(&mut self, part: usize, from: usize, to: usize) {
        let last = std::mem::replace(&mut self.last, to);
        self.words(part, from, to);
        self.last = last;
    }

    fn flat(&mut self, from: usize, to: usize) {
        (from..=to).for_each(|at| self.word(at));
    }

    fn part(&mut self, index: usize) {
        let Part {
            kind, start, end, ..
        } = self.layout.parts[index];
        let open = kind == PartKind::Block && self.open[start];
        if kind == PartKind::Text || !open && !self.broken[index] && self.fits(start, end) {
            return self.flat(start, end);
        }
        let points = self.layout.parts[index].points.clone();
        match kind {
            PartKind::Text => {}
            PartKind::List if self.last_breaks(index, &points) => self.words(index, start, end),
            PartKind::List => self.list(index, &points),
            PartKind::Block => self.block(index, &points),
            PartKind::Signs => self.pieces(index, &points, 2 * STEP),
            PartKind::Dots => self.pieces(index, &points, STEP),
            PartKind::If => self.if_(index, &points),
        }
    }

    /// Breaks before each point, with everything after the first moved in.
    fn pieces(&mut self, index: usize, points: &[usize], step: usize) {
        let Part { start, end, .. } = self.layout.parts[index];
        let Some(&first) = points.first() else {
            return self.words(index, start, end);
        };
        self.line(index, start, first - 1);
        self.indent += step;
        for (at, &point) in points.iter().enumerate() {
            self.start_line(point, false);
            match points.get(at + 1) {
                Some(next) => self.line(index, point, next - 1),
                None => self.words(index, point, end),
            }
        }
        self.indent -= step;
    }

    fn list(&mut self, index: usize, points: &[usize]) {
        let Part { start, end, .. } = self.layout.parts[index];
        self.word(start);
        if points.is_empty() && !self.has_comments(end, end) {
            return self.word(end);
        }
        self.indent += STEP;
        for (at, &point) in points.iter().enumerate() {
            self.start_line(point, at > 0);
            self.line(index, point, points.get(at + 1).unwrap_or(&end) - 1);
        }
        self.close(end, !points.is_empty());
    }

    /// Writes a closing bracket on its own line. The comments before it still belong to what is inside.
    fn close(&mut self, end: usize, blank: bool) {
        self.write_comments(end, blank);
        self.indent -= STEP;
        self.new_line(false);
        self.word(end);
    }

    /// Only the last thing in a list has line breaks, so the rest can stay on one line: `post(url, form: [`.
    fn last_breaks(&self, index: usize, points: &[usize]) -> bool {
        let part = &self.layout.parts[index];
        let line = |at: usize| self.layout.words[at].line;
        let Some(&last) = self.inside[index].last() else {
            return false;
        };
        let inner = &self.layout.parts[last];
        let end = if self.dropped[part.end - 1] {
            part.end - 2
        } else {
            part.end - 1
        };
        let others = &self.inside[index][..self.inside[index].len() - 1];
        matches!(inner.kind, PartKind::List | PartKind::Block)
            && !inner.points.is_empty()
            && inner.end == end
            && (self.broken[last] || points.len() == 1)
            && !line(part.end)
            && !points.iter().any(|&at| line(at))
            && !others.iter().any(|&at| self.broken[at])
            && !self.has_comments(part.start + 1, inner.start)
            && !self.has_comments(end + 1, part.end)
            && self.column + self.space(part.start) + self.flat_width(part.start, inner.start)
                <= WIDTH
    }

    fn block(&mut self, index: usize, points: &[usize]) {
        let Part { start, end, .. } = self.layout.parts[index];
        if points.is_empty() && !self.has_comments(start + 1, end) {
            return self.flat(start, end);
        }
        // With `{ a, b =>` the names stay behind the brace.
        self.line(index, start, points.first().unwrap_or(&end) - 1);
        self.indent += STEP;
        self.statements(index, points, end);
        self.close(end, !points.is_empty());
    }

    /// Each statement on its line. What shared a line in the source still does when it fits.
    fn statements(&mut self, index: usize, points: &[usize], end: usize) {
        let mut shares = false;
        for (at, &point) in points.iter().enumerate() {
            let last = points.get(at + 1).unwrap_or(&end) - 1;
            let whole = !self.has_comments(point + 1, last) && !self.is_broken(index, point, last);
            let width = self.flat_width(point, last);
            if shares && whole && !self.layout.words[point].line && self.column + 2 + width <= WIDTH
            {
                self.flat(point, last);
                continue;
            }
            self.start_line(point, at > 0);
            shares = whole && self.column + width <= WIDTH;
            self.line(index, point, last);
        }
    }

    fn is_broken(&self, index: usize, from: usize, to: usize) -> bool {
        let parts = &self.inside[index];
        let first = parts.partition_point(|&at| self.layout.parts[at].start < from);
        parts[first..]
            .iter()
            .take_while(|&&at| self.layout.parts[at].start <= to)
            .any(|&at| self.broken[at])
    }

    fn if_(&mut self, index: usize, points: &[usize]) {
        let Part { start, end, .. } = self.layout.parts[index];
        let blocks = self.layout.parts[index].blocks.clone();
        // As a value, each branch can have a line. Every line has to fit, or the blocks break.
        let mut from = start;
        let mut fits =
            !self.first[start] && !points.is_empty() && !blocks.iter().any(|&at| self.open[at]);
        for (at, &to) in points.iter().chain([&(end + 1)]).enumerate() {
            let space = if self.line_start {
                0
            } else {
                self.space(start)
            };
            let column = if at == 0 {
                self.column + space
            } else {
                self.indent + STEP
            };
            let after = if to > end { self.after(end) } else { 0 };
            fits = fits
                && !(from < to - 1 && self.has_comments(from + 1, to - 1))
                && !self.is_broken(index, from, to - 1)
                && column + self.flat_width(from, to - 1) + after <= WIDTH;
            from = to;
        }
        if fits {
            return self.pieces(index, points, STEP);
        }
        blocks.iter().for_each(|&at| self.open[at] = true);
        // Comments before an `else` give it a line of its own.
        let mut from = start;
        for &point in points
            .iter()
            .filter(|&&at| self.has_comments(at, at))
            .collect::<Vec<_>>()
        {
            self.line(index, from, point - 1);
            self.start_line(point, false);
            from = point;
        }
        self.words(index, from, end);
    }

    fn file(&mut self) {
        let end = self.layout.words.len() - 1;
        let points = self.layout.parts[0].points.clone();
        self.statements(0, &points, end);
        self.write_comments(end, !points.is_empty());
        if !self.out.is_empty() {
            self.out.push('\n');
        }
    }

    /// Comments after code start in the same column when their lines follow each other.
    fn align_comments(self) -> String {
        let (mut out, mut copied) = (String::new(), 0);
        let mut rest = &self.trailing[..];
        while let Some(&(start, _)) = rest.first() {
            let mut count = 1;
            let mut line_end = self.line_end(start);
            while rest
                .get(count)
                .is_some_and(|&(at, _)| at <= self.line_end(line_end + 1))
            {
                line_end = self.line_end(line_end + 1);
                count += 1;
            }
            let (run, others) = rest.split_at(count);
            let column = run.iter().map(|&(_, column)| column).max().unwrap_or(0);
            let longest = run
                .iter()
                .map(|&(at, _)| self.out[at..self.line_end(at)].chars().count())
                .max()
                .unwrap_or(0);
            for &(at, from) in run {
                out += &self.out[copied..at];
                if column + longest <= WIDTH {
                    out.extend(std::iter::repeat_n(' ', column - from));
                }
                copied = at;
            }
            rest = others;
        }
        out + &self.out[copied..]
    }

    fn line_end(&self, from: usize) -> usize {
        self.out
            .get(from..)
            .and_then(|rest| rest.find('\n'))
            .map_or(self.out.len(), |at| from + at)
    }
}
