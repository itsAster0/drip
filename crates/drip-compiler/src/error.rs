use std::fmt;

/// A place in the source, in bytes.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl fmt::Debug for Span {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Error {
    pub span: Span,
    pub message: String,
    /// What to do about it, when that is clear.
    pub fix: Option<String>,
}

impl Error {
    /// Line and column, counted from 1. A column is one character.
    pub fn place(&self, source: &str) -> (usize, usize) {
        let before = &source[..self.span.start];
        let line_start = before.rfind('\n').map_or(0, |at| at + 1);
        (
            before.matches('\n').count() + 1,
            before[line_start..].chars().count() + 1,
        )
    }

    /// The message with its place, the line itself and the fix.
    pub fn show(&self, file: &str, source: &str) -> String {
        let (line, column) = self.place(source);
        let text = source.split('\n').nth(line - 1).unwrap_or("").trim_end();
        // A tab or a control character would move the marks, or do something to the terminal.
        let clean: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let marked = source[self.span.start..self.span.end]
            .split('\n')
            .next()
            .unwrap_or("")
            .chars()
            .count();
        let number = line.to_string();
        let mut out = format!("{file}:{line}:{column}: {}\n", self.message);
        out += &format!("  {number} | {clean}\n");
        let (margin, before) = (" ".repeat(number.len()), " ".repeat(column - 1));
        out += &format!("  {margin} | {before}{}\n", "^".repeat(marked.max(1)));
        if let Some(fix) = &self.fix {
            out += &format!("  Fix: {fix}\n");
        }
        out
    }
}
