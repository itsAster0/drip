use std::borrow::Cow;
use std::fmt;

/// A place in the source, in bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl fmt::Debug for Span {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// Something to take out of the source and what to put there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edit {
    /// Which of the checked files.
    pub file: usize,
    pub span: Span,
    pub text: String,
}

/// Another place that has to do with an error, such as a step on the way to a pause.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Note {
    pub file: usize,
    pub span: Span,
    pub message: String,
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Error {
    /// `E001` for everything that can't be read. `drip explain` has something about each one. A warning of a plugin has the plugin's name in
    /// it, as in `http/1`.
    pub code: Cow<'static, str>,
    /// It builds all the same.
    pub warning: bool,
    /// Which of the checked files.
    pub file: usize,
    pub span: Span,
    pub message: String,
    /// What to do about it, when that is clear.
    pub fix: Option<String>,
    /// The exact change, only when there is one right answer.
    pub edits: Vec<Edit>,
    pub notes: Vec<Note>,
}

/// Line and column of a byte, counted from 1. A column is one character.
pub fn place(source: &str, at: usize) -> (usize, usize) {
    let before = &source[..at];
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    (
        before.matches('\n').count() + 1,
        before[line_start..].chars().count() + 1,
    )
}

/// The line of a place with marks below it.
fn quote(source: &str, span: Span) -> String {
    let (line, column) = place(source, span.start);
    let text = source.split('\n').nth(line - 1).unwrap_or("").trim_end();
    // A tab or a control character would move the marks, or do something to the terminal.
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let marked = source[span.start..span.end]
        .split('\n')
        .next()
        .unwrap_or("")
        .chars()
        .count();
    let number = line.to_string();
    let (margin, before) = (" ".repeat(number.len()), " ".repeat(column - 1));
    format!(
        "  {number} | {clean}\n  {margin} | {before}{}\n",
        "^".repeat(marked.max(1))
    )
}

/// A message about a place, with the line itself. `files` has names and sources.
pub fn show_place(files: &[(&str, &str)], file: usize, span: Span, message: &str) -> String {
    let Some(&(file, source)) = files.get(file) else {
        // It's in the language itself.
        return format!("{message}\n");
    };
    let (line, column) = place(source, span.start);
    format!("{file}:{line}:{column}: {message}\n") + &quote(source, span)
}

impl Error {
    /// Line and column, counted from 1. A column is one character.
    pub fn place(&self, source: &str) -> (usize, usize) {
        place(source, self.span.start)
    }

    /// The message with its place, the line itself and the fix.
    pub fn show(&self, file: &str, source: &str) -> String {
        let (line, column) = self.place(source);
        let mut out = format!("{file}:{line}:{column}: {}\n", self.message);
        out += &quote(source, self.span);
        if let Some(fix) = &self.fix {
            out += &format!("  Fix: {fix}\n");
        }
        out
    }

    /// The same for one of several files, with its code and the other places. `files` has names and sources.
    pub fn show_in(&self, files: &[(&str, &str)]) -> String {
        // Only someone who changes the language sees a mistake in its own file, which comes after all others.
        let language = ("language", crate::check::LANGUAGE);
        let (file, source) = files.get(self.file).copied().unwrap_or(language);
        let (line, column) = self.place(source);
        let kind = if self.warning { "warning " } else { "" };
        let mut out = format!(
            "{file}:{line}:{column}: {kind}{}: {}\n",
            self.code, self.message
        );
        out += &quote(source, self.span);
        for note in &self.notes {
            // A place in the language itself is no help.
            let Some(&(file, source)) = files.get(note.file) else {
                out += &format!("  {}\n", note.message);
                continue;
            };
            let (line, column) = place(source, note.span.start);
            out += &format!("  {file}:{line}:{column}: {}\n", note.message);
            out += &quote(source, note.span);
        }
        if let Some(fix) = &self.fix {
            out += &format!("  Fix: {fix}\n");
        }
        out
    }
}
