//! What a failed test says about its screen.

use crate::app::App;
use drip_compiler::{Built, Half, Looked, place, quoted};
use drip_engine::window::{Seen, Text};

/// More texts than this at once help nobody.
const SHOWN: usize = 12;
/// The most letters of one of them.
const LONG: usize = 60;

/// A text as a message has it.
struct Line<'a> {
    /// The line that drew it. No line of the app draws a toast.
    from: String,
    text: &'a str,
    private: bool,
}

impl Line<'_> {
    fn is(&self, what: &str) -> bool {
        !self.private && self.text == what
    }

    fn shown(&self) -> String {
        if self.private {
            "a private text".into()
        } else {
            quoted(self.text)
        }
    }
}

fn lines<'a>(app: &App, built: &Built, texts: &'a [Text]) -> Vec<Line<'a>> {
    let line = |of: &'a Text| {
        let mut calls = of.sites.iter().map(|&site| built.drawn(site));
        // The call of the part itself says whether it's private. One that isn't known may be.
        let private = calls.clone().next().flatten().is_none_or(|it| it.1);
        let from = calls.find_map(|call| {
            let (spot, _) = call?;
            let file = app.files.get(spot.file)?;
            Some(format!(
                "{}:{}",
                file.path,
                place(&file.text, spot.span.start).0
            ))
        });
        Line {
            from: from.unwrap_or("a toast".into()),
            text: &of.text,
            private,
        }
    };
    texts.iter().map(line).collect()
}

fn list(title: &str, lines: &[Line]) -> String {
    let mut out = format!("  {title}:\n");
    let shown = &lines[..lines.len().min(SHOWN)];
    let width = shown.iter().map(|it| it.from.chars().count()).max();
    for line in shown {
        let text = match line.text.char_indices().nth(LONG) {
            Some((end, _)) if !line.private => format!("{}..", quoted(&line.text[..end])),
            _ => line.shown(),
        };
        out += &format!("    {:1$}  {text}\n", line.from, width.unwrap_or(0));
    }
    if lines.len() > SHOWN {
        out += &format!("    and {} more\n", lines.len() - SHOWN);
    }
    out
}

/// How many letters have to change until some part of the text is this.
fn distance(what: &str, text: &str) -> usize {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    // It may begin and end anywhere in it.
    let mut row = vec![0; text.len() + 1];
    for letter in what.to_lowercase().chars() {
        let mut corner = row[0];
        row[0] += 1;
        for (at, other) in text.iter().enumerate() {
            let changed = corner + usize::from(letter != *other);
            corner = row[at + 1];
            row[at + 1] = changed.min(corner + 1).min(row[at] + 1);
        }
    }
    row.into_iter().min().unwrap_or(0)
}

/// The text that is most like this one, when more than half of its letters are right.
fn closest(what: &str, lines: &[Line]) -> String {
    let near = lines.iter().filter(|line| !line.private);
    let near = near.map(|line| (distance(what, line.text), line));
    match near.min_by_key(|it| it.0) {
        Some((far, line)) if far * 2 < what.chars().count() => {
            let (what, text) = (quoted(what), line.shown());
            format!("  Closest to {what}: {text}, from {}\n", line.from)
        }
        _ => String::new(),
    }
}

/// What the screen showed, for a failed `check` that looked at it. One that only got a `bool` may have looked as well.
pub fn looked(app: &App, built: &Built, seen: &Seen, halves: &[Half]) -> String {
    let mut looks = halves.iter().map(|half| &half.looked);
    if looks.clone().all(|it| matches!(it, Looked::Sides(..))) {
        return String::new();
    }
    let Some(texts) = &seen.texts else {
        return if looks.any(|it| matches!(it, Looked::Screen(_))) {
            "  No screen is open. A test opens one with `open(Home())`\n".into()
        } else {
            String::new()
        };
    };
    let lines = lines(app, built, texts);
    if lines.is_empty() {
        return "  The screen shows no text\n".into();
    }
    let mut out = list("The screen shows", &lines);
    for half in halves {
        let Looked::Screen(what) = &half.looked else {
            continue;
        };
        match lines.iter().find(|line| line.text.contains(what)) {
            Some(line) => {
                let (what, text) = (quoted(what), line.shown());
                out += &format!("  {what} is in {text}, from {}\n", line.from);
            }
            None => out += &closest(what, &lines),
        }
    }
    out
}

/// What a `press` or a `write` could have found instead.
pub fn missed(app: &App, built: &Built, seen: &Seen) -> String {
    let Some(missed) = &seen.missed else {
        return String::new();
    };
    let Some(texts) = &seen.texts else {
        return "  No screen is open. A test opens one with `open(Home())`\n".into();
    };
    let among = lines(app, built, &missed.among);
    let all = lines(app, built, texts);
    let does = if missed.types {
        "be written into"
    } else {
        "be pressed"
    };
    if among.is_empty() {
        return format!("  Nothing on the screen can {does}\n");
    }
    // What it is about is there, so it's the text next to it that isn't.
    if missed.types || among.iter().any(|it| it.is(&missed.what)) {
        let by = quoted(&missed.by);
        let title = format!("Nothing shows exactly {by}. The screen shows");
        return list(&title, &all) + &closest(&missed.by, &all);
    }
    let mut out = list("These can be pressed", &among);
    match all.iter().find(|it| it.is(&missed.what)) {
        Some(line) => {
            let what = quoted(&missed.what);
            out += &format!("  {what} from {} takes no tap\n", line.from);
        }
        None => out += &closest(&missed.what, &among),
    }
    out
}
