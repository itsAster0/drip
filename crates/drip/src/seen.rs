//! What a failed test says about its screen.

use crate::app::App;
use drip_compiler::{Built, Half, Looked, Spot, duration, place, quoted};
use drip_engine::window::{Came, PHONES, Part, Seen, Text};
use std::collections::HashMap;
use std::time::Duration;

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

/// Looks up the source place and privacy flag of a drawn part site.
pub trait Drawn {
    fn drawn(&self, site: i64) -> Option<(Spot, bool)>;
}

impl Drawn for Built<'_> {
    fn drawn(&self, site: i64) -> Option<(Spot, bool)> {
        Built::drawn(self, site)
    }
}

impl Drawn for HashMap<i64, (Spot, bool)> {
    fn drawn(&self, site: i64) -> Option<(Spot, bool)> {
        self.get(&site).copied()
    }
}

/// The line of the app that drew this, and whether it got something private.
pub fn drawn(app: &App, built: &(impl Drawn + ?Sized), sites: &[i64]) -> (String, bool) {
    let mut calls = sites.iter().map(|&site| built.drawn(site));
    // The call of the part itself says whether it's private. One that isn't known may be.
    let private = calls.clone().next().flatten().is_none_or(|it| it.1);
    let from = calls.find_map(|call| {
        let (spot, _) = call?;
        let file = app.files.get(spot.file)?;
        let line = place(&file.text, spot.span.start).0;
        Some(format!("{}:{line}", file.path))
    });
    (from.unwrap_or("a toast".into()), private)
}

fn lines<'a>(app: &App, built: &Built, texts: &'a [Text]) -> Vec<Line<'a>> {
    let line = |of: &'a Text| {
        let (from, private) = drawn(app, built, &of.sites);
        Line {
            from,
            text: &of.text,
            private,
        }
    };
    texts.iter().map(line).collect()
}

/// A part as a line has it.
pub struct Told {
    /// The line that drew it.
    pub from: String,
    /// What it is with what it shows, and then its states. Nothing private is in there.
    pub what: Vec<String>,
}

pub fn told(app: &App, built: &Built, (part, own, of_text): &(Part, Vec<i64>, Vec<i64>)) -> Told {
    let (from, mut private) = drawn(app, built, own);
    let mut what = vec![part.kind.clone()];
    let mut shown = "";
    if let Some((_, text)) = &part.text {
        private |= drawn(app, built, of_text).1;
        shown = text;
        what.push(if private {
            "a private text".into()
        } else {
            quoted(text)
        });
    }
    what.retain(|it| !it.is_empty());
    let mut what = vec![what.join(" ")];
    // A state can be a value, such as how far a slider is.
    what.extend(part.states.iter().filter(|_| !private).cloned());
    if !private && !part.says.is_empty() && part.says != shown {
        what.push(format!("says {}", quoted(&part.says)));
    }
    Told { from, what }
}

/// The whole screen, for `drip show`: a line for each part, with where it comes from, its place and what it is.
pub fn screen(app: &App, built: &Built, seen: &Seen) -> String {
    let mut out = String::new();
    if seen.texts.is_none() {
        out += "No screen is open\n";
    } else if seen.parts.is_empty() {
        out += "The screen is empty\n";
    }
    let mut lines = vec![];
    for it in &seen.parts {
        let Told { from, mut what } = told(app, built, it);
        let part = &it.0;
        let [x, y, width, height] = part.place;
        if width == 0 || height == 0 {
            what.push("has no room".into());
        } else if part.away {
            what.push("out of sight".into());
        }
        let place = format!("{x},{y} {width}x{height}");
        lines.push((from, place, part.depth, what.join(", ")));
    }
    let widest = |of: fn(&(String, String, usize, String)) -> &str| {
        let all = lines.iter().map(|it| of(it).chars().count());
        all.max().unwrap_or(0)
    };
    let (from, place) = (widest(|it| &it.0), widest(|it| &it.1));
    for line in &lines {
        let deep = line.2 * 2;
        out += &format!(
            "{:from$}  {:place$}  {:deep$}{}\n",
            line.0, line.1, "", line.3
        );
    }
    let mut waits: Vec<(&str, usize)> = vec![];
    for effect in &seen.waits {
        // A test writes it without its file.
        let effect = match effect.split_once('.') {
            Some((_, name)) if name.contains('.') => name,
            _ => effect,
        };
        match waits.iter_mut().find(|it| it.0 == effect) {
            Some(it) => it.1 += 1,
            None => waits.push((effect, 1)),
        }
    }
    if !waits.is_empty() {
        out += "Still waits for an answer, which a test can give with `answer(..)`:\n";
    }
    for (effect, times) in waits {
        match times {
            1 => out += &format!("  {effect}\n"),
            _ => out += &format!("  {effect}, {times} times\n"),
        }
    }
    out
}

/// What ends outside of the window of a phone, over all tests of an app.
#[derive(Default)]
pub struct Cuts(Vec<CutOff>);

struct CutOff {
    phone: usize,
    from: String,
    what: String,
    over: i32,
    below: bool,
    test: String,
}

impl Cuts {
    /// A line of the app is there once for each phone, with the test where it's furthest outside.
    pub fn add(&mut self, app: &App, built: &Built, seen: &Seen, test: &str) {
        for cut in &seen.cuts {
            let (from, mut private) = drawn(app, built, &cut.sites);
            let what = cut.text.as_ref().map_or(String::new(), |(text, sites)| {
                private |= drawn(app, built, sites).1;
                match text.char_indices().nth(LONG) {
                    _ if private => "a private text".into(),
                    Some((end, _)) => format!("{}..", quoted(&text[..end])),
                    None => quoted(text),
                }
            });
            let new = CutOff {
                phone: cut.phone,
                from,
                what,
                over: cut.over,
                below: cut.below,
                test: test.into(),
            };
            let same = |it: &&mut CutOff| it.phone == new.phone && it.from == new.from;
            match self.0.iter_mut().find(same) {
                Some(it) if it.over < new.over => *it = new,
                Some(_) => {}
                None => self.0.push(new),
            }
        }
    }

    /// Nothing when all of it fits.
    pub fn shown(&self) -> String {
        let mut out = String::new();
        for (at, phone) in PHONES.iter().enumerate() {
            let all: Vec<&CutOff> = self.0.iter().filter(|it| it.phone == at).collect();
            if all.is_empty() {
                continue;
            }
            out += &format!("Cut off on {}, and nothing scrolls there:\n", phone.name);
            let first = &all[..all.len().min(SHOWN)];
            let width = first.iter().map(|it| it.from.chars().count()).max();
            for it in first {
                let place = if it.below { "below" } else { "beside" };
                let what = Some(&it.what).filter(|it| !it.is_empty());
                let what = what.map_or(String::new(), |it| format!("{it}, "));
                let test = match it.test.is_empty() {
                    true => String::new(),
                    false => format!(", in {}", quoted(&it.test)),
                };
                let (from, width) = (&it.from, width.unwrap_or(0));
                out += &format!(
                    "  {from:width$}  {what}{} units {place} the window{test}\n",
                    it.over
                );
            }
            if all.len() > SHOWN {
                out += &format!("  and {} more\n", all.len() - SHOWN);
            }
        }
        if !out.is_empty() {
            out += "Put a `scroll` around it, or let one part take the room that is left with `height: .fill`\n";
        }
        out
    }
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

/// The time in a test.
fn time(at: Duration) -> String {
    match at.as_millis() as i64 {
        0 => "0s".into(),
        time => duration(time),
    }
}

/// What a failed test asked for, in this order, and what became of each. Only the last ones when there are many: the others went well.
pub fn asked(built: &mut Built, seen: &Seen) -> String {
    let all = &seen.asked;
    if all.is_empty() {
        return String::new();
    }
    let mut out = "  What was asked for, by the time in the test:\n".to_string();
    let first = all.len().saturating_sub(SHOWN);
    if first > 0 {
        out += &format!("    {first} more before these\n");
    }
    let times: Vec<String> = all[first..].iter().map(|it| time(it.at)).collect();
    let width = times.iter().map(String::len).max().unwrap_or(0);
    for (at, from) in (first..).zip(&times) {
        let it = &all[at];
        let call = built.asked(&it.name, &it.inputs);
        let mut call = call.unwrap_or_else(|| it.name.clone());
        if let Some((end, _)) = call.char_indices().nth(LONG) {
            call.truncate(end);
            call += "..)";
        }
        let when = |then: Duration| match then == it.at {
            true => "at once".to_string(),
            false => format!("at {}", time(then)),
        };
        let came = match &it.came {
            Came::Not => "no answer yet".into(),
            Came::Told => "told, needs no answer".into(),
            Came::Answered(then, turn) => {
                let newer = |other: &drip_engine::window::Asked| {
                    let first = matches!(other.came, Came::Answered(_, its) if its < *turn);
                    first && other.name == it.name
                };
                let late = if all[at + 1..].iter().any(newer) {
                    ", after a newer one, and used because nothing had stopped its event"
                } else {
                    ""
                };
                format!("answered {}{late}", when(*then))
            }
            Came::Dropped(then, why) => {
                let why = why.as_deref();
                let why =
                    why.unwrap_or("nothing on the screen or in its event waits for it any more");
                format!("dropped {}: {why}", when(*then))
            }
        };
        out += &format!("    {from:width$}  {call}  {came}\n");
    }
    out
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
