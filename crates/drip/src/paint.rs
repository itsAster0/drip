//! Colours for people. The words are the same with and without them, and `anstream` takes the colours out for a file, another program and
//! `NO_COLOR`. What other programs read is printed without this.

use anstream::{AutoStream, ColorChoice};
use clap::builder::styling::{AnsiColor, Style};
use std::fmt::Display;
use std::io::{IsTerminal, Write, stderr, stdout};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

pub const BAD: Style = AnsiColor::Red.on_default().bold();
pub const WARN: Style = AnsiColor::Yellow.on_default().bold();
pub const GOOD: Style = AnsiColor::Green.on_default().bold();
pub const HEAD: Style = AnsiColor::Green.on_default().bold();
const PLACE: Style = AnsiColor::Cyan.on_default();
const EDGE: Style = AnsiColor::Blue.on_default().bold();
const BOLD: Style = Style::new().bold();
const PALE: Style = Style::new().dimmed();

/// Whether the last thing that was said ended with an empty line, as mistakes do.
static HAS_GAP: AtomicBool = AtomicBool::new(false);
/// Whether the command's output is one JSON object on standard output.
static JSON: AtomicBool = AtomicBool::new(false);

/// Keeps the human words on standard error while one JSON object goes to standard output.
pub fn json_mode(on: bool) {
    JSON.store(on, Relaxed);
}

pub fn is_json() -> bool {
    JSON.load(Relaxed)
}

pub fn paint(style: Style, text: impl Display) -> String {
    format!("{style}{text}{style:#}")
}

pub fn head(text: &str) -> String {
    paint(HEAD, format!("{text}:"))
}

/// Says something on standard output, with colours for its places, lines of code and fixes.
pub fn out(text: impl Display) {
    let text = text.to_string();
    HAS_GAP.store(text.ends_with('\n'), Relaxed);
    if is_json() {
        anstream::eprintln!("{}", marked(&text));
    } else {
        anstream::println!("{}", marked(&text));
    }
}

/// The same without the end of a line.
pub fn put(text: impl Display) {
    let text = text.to_string();
    HAS_GAP.store(text.ends_with("\n\n"), Relaxed);
    if is_json() {
        anstream::eprint!("{}", marked(&text));
    } else {
        anstream::print!("{}", marked(&text));
    }
}

/// The same for what went wrong.
pub fn err(text: impl Display) {
    let text = text.to_string();
    HAS_GAP.store(text.ends_with('\n'), Relaxed);
    anstream::eprintln!("{}", marked(&text));
}

/// The same with an empty line before it.
pub fn err_apart(text: impl Display) {
    let gap = if HAS_GAP.load(Relaxed) { "" } else { "\n" };
    err(format!("{gap}{text}"));
}

/// A longer text. A reader such as `head` may stop early, which is no mistake.
pub fn page(text: &str) {
    let _ = anstream::stdout().write_all(text.as_bytes());
}

/// Whether a person reads standard output. Hints and times are only for them, so that what a script compares stays as it is.
pub fn person() -> bool {
    stdout().is_terminal()
}

/// ` in 0.42s`, for the last line of a command.
pub fn took(began: Instant) -> String {
    if !person() {
        return String::new();
    }
    let text = format!(" in {:.2}s", began.elapsed().as_secs_f64());
    paint(PALE, text)
}

/// What to do now, for a person.
pub fn next(steps: &[(&str, &str)]) {
    if !person() || is_json() {
        return;
    }
    anstream::println!("\n{}", head("Next"));
    steps_of(steps);
}

pub fn steps_of(steps: &[(&str, &str)]) {
    let wide = steps.iter().map(|it| it.0.chars().count()).max();
    let wide = wide.unwrap_or(0);
    for (command, what) in steps {
        let gap = match what.is_empty() {
            true => 0,
            false => wide + 2 - command.chars().count(),
        };
        let command = paint(PLACE.bold(), command);
        anstream::println!("  {command}{}{what}", " ".repeat(gap));
    }
}

/// A question, in bold where it can be.
pub fn ask(question: &str, on_errors: bool) {
    let text = paint(BOLD, question);
    if on_errors {
        let mut to = AutoStream::new(stderr(), ColorChoice::Auto);
        let _ = write!(to, "{text} ").and_then(|()| to.flush());
    } else {
        let mut to = AutoStream::new(stdout(), ColorChoice::Auto);
        let _ = write!(to, "{text} ").and_then(|()| to.flush());
    }
}

/// Where the message of a place begins, as after `main.drip:3:7: `. Gives how long the place is.
fn place(line: &str) -> Option<usize> {
    let is_place = |text: &str| {
        let mut parts = text.rsplitn(3, ':');
        let mut number = || parts.next().is_some_and(|it| it.parse::<u32>().is_ok());
        number() && number() && parts.next().is_some_and(|it| !it.is_empty())
    };
    let mut ends = line.match_indices(": ").map(|it| it.0);
    ends.find(|&end| is_place(&line[..end]))
}

/// `E006`, `W09`, or `design/1` for one of a plugin.
fn is_code(word: &str) -> bool {
    let number = |it: &str| !it.is_empty() && it.bytes().all(|b| b.is_ascii_digit());
    match word.split_once('/') {
        Some((plugin, it)) => !plugin.contains(' ') && number(it),
        None => word.strip_prefix(['E', 'W']).is_some_and(number),
    }
}

/// The same text with colours. It knows the lines that the compiler writes: a place with its message, a line of code, the marks below it, a
/// fix. All others stay as they are.
pub fn marked(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    // The marks have the colour of their message.
    let mut marks = BAD;
    for line in text.split_inclusive('\n') {
        let (line, end) = line.strip_suffix('\n').map_or((line, ""), |it| (it, "\n"));
        let text = line.trim_start();
        let gap = &line[..line.len() - text.len()];
        out += gap;
        if let Some(at) = place(text) {
            let message = &text[at + 2..];
            out += &format!("{}: ", paint(PLACE, &text[..at]));
            let (kind, words) = message.split_once(": ").unwrap_or(("", message));
            let warning = kind.starts_with("warning ");
            if warning || is_code(kind) {
                marks = if warning { WARN } else { BAD };
                out += &format!("{}: {}", paint(marks, kind), paint(BOLD, words));
            } else {
                marks = if gap.is_empty() { BAD } else { EDGE };
                out += &paint(BOLD, message);
            }
        } else if let Some((edge, code)) = edge(text) {
            out += &paint(EDGE, edge);
            let only_marks = code.contains('^') && code.trim_matches([' ', '^']).is_empty();
            out += &match only_marks {
                true => paint(marks, code),
                false => code.into(),
            };
        } else if let Some((word, rest)) = known(text) {
            out += &format!("{word}{rest}");
        } else {
            out += text;
        }
        out += end;
    }
    out
}

/// `12 |` or `|`, and the rest of the line.
fn edge(text: &str) -> Option<(&str, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let bar = if digits > 0 { " |" } else { "|" };
    text[digits..].starts_with(bar).then(|| {
        let at = digits + bar.len();
        (&text[..at], &text[at..])
    })
}

/// The words that say what kind of line it is.
fn known(text: &str) -> Option<(String, &str)> {
    let all = [
        ("Fix:", GOOD),
        ("passed:", GOOD),
        ("failed:", BAD),
        ("fault", BAD),
        ("error:", BAD),
        ("can't run yet:", WARN),
        ("warning:", WARN),
        ("Warning:", WARN),
        ("Wrong:", BAD),
        ("Right:", GOOD),
    ];
    let (word, style) = all.into_iter().find(|(word, _)| {
        let rest = text.strip_prefix(word);
        rest.is_some_and(|it| it.is_empty() || it.starts_with(' '))
    })?;
    Some((paint(style, word), &text[word.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "a b.drip:5:23: E006: There is no `totl` in `stops`
  5 | fn f() -> int { stops.totl(2) }
    |                       ^^^^
  stops.drip:1:1: It's made here
  1 | pub fn total(n: int) -> int { n }
  Fix: write `stops.total`

app.drip:2:1: warning design/1: Pale: on white
passed: 3 | 4: 5
  Left:  \"10:20: 30\"
";

    #[test]
    fn colours_change_no_word() {
        let marked = marked(TEXT);
        assert_eq!(anstream::adapter::strip_str(&marked).to_string(), TEXT);
        for part in [
            paint(PLACE, "a b.drip:5:23"),
            paint(BAD, "E006"),
            paint(BAD, "                       ^^^^"),
            paint(EDGE, "5 |"),
            paint(PLACE, "stops.drip:1:1"),
            paint(GOOD, "Fix:"),
            paint(WARN, "warning design/1"),
            paint(BOLD, "Pale: on white"),
            paint(GOOD, "passed:"),
        ] {
            assert!(marked.contains(&part), "{part} isn't in\n{marked}");
        }
        assert!(marked.ends_with("  Left:  \"10:20: 30\"\n"));
    }
}
