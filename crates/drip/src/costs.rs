//! What `drip profile` says: which steps and lines take the time.

use crate::app::App;
use drip_code::Op;
use drip_compiler::{Built, place};
use drip_engine::window::Cost;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

/// More lines than this at once help nobody.
const SHOWN: usize = 12;
/// Which part of the time a line has to take to be shown.
const LEAST: f64 = 0.01;
/// The most letters of a line of source.
const LONG: usize = 60;

fn ms(time: Duration) -> String {
    format!("{:.3} ms", time.as_secs_f64() * 1000.0)
}

fn size(bytes: u64) -> String {
    match bytes {
        0..10_000 => format!("{bytes} bytes"),
        10_000..10_000_000 => format!("{} kB", bytes / 1000),
        _ => format!("{} MB", bytes / 1_000_000),
    }
}

/// Each step of the test, with the views that it drew and the sources that it fetched. The same ones for the same reason are one line.
pub fn steps(steps: &[Cost]) -> String {
    let mut out = String::new();
    for step in steps {
        out += &format!(
            "{}  {}: script {}, layout {}, made {}\n",
            step.what,
            ms(step.time),
            ms(step.script),
            ms(step.layout),
            size(step.made)
        );
        for (did, all) in [("drew", &step.drawn), ("fetched", &step.fetched)] {
            let mut each: Vec<(&(String, String), usize)> = vec![];
            for it in all {
                match each.iter_mut().find(|other| other.0 == it) {
                    Some(other) => other.1 += 1,
                    None => each.push((it, 1)),
                }
            }
            for ((name, why), times) in each {
                let times = match times {
                    1 => String::new(),
                    _ => format!(" {times} times"),
                };
                out += &format!("  {did} {name}{times}: {why}\n");
            }
        }
    }
    out
}

/// The lines of the app that took the most time in the script. What the language does itself counts for the line that it's built into,
/// or has a line of its own.
pub fn lines(app: &App, built: &Built, spent: &[(usize, usize, Duration, u64)]) -> String {
    let places = built.lines(&app.shown());
    // The time of each line, and how often its busiest instruction ran.
    let mut all: HashMap<Option<(usize, usize)>, (Duration, u64)> = HashMap::new();
    for &(func, at, time, times) in spent {
        let line = places.lines(&[(func, at)]).first().map(|(spot, _)| {
            let text = &app.files[spot.file].text;
            (spot.file, place(text, spot.span.start).0)
        });
        let sum = all.entry(line).or_default();
        sum.0 += time;
        sum.1 = sum.1.max(times);
    }
    let total: Duration = all.values().map(|it| it.0).sum();
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(line, (time, _))| (std::cmp::Reverse(*time), *line));
    let mut out = format!("The script by line, {} in all:\n", ms(total));
    let share = |time: Duration| time.as_secs_f64() / total.as_secs_f64().max(f64::MIN_POSITIVE);
    let shown = all.iter().take(SHOWN);
    let shown = shown.take_while(|it| share(it.1.0) >= LEAST).count();
    for (line, (time, times)) in &all[..shown] {
        let share = share(*time);
        let (from, code) = match line {
            Some((file, line)) => {
                let file = &app.files[*file];
                let code = file.text.lines().nth(line - 1).unwrap_or("").trim();
                (format!("{}:{line}", file.path), code)
            }
            None => ("the language itself".into(), ""),
        };
        let code: String = code.chars().take(LONG).collect();
        let line = format!(
            "  {:>3.0}%  {:>10}  {times:>8} times  {from}  {code}",
            share * 100.0,
            ms(*time)
        );
        out += line.trim_end();
        out += "\n";
    }
    if all.len() > shown {
        out += &format!("  and {} more, which took less\n", all.len() - shown);
    }
    out
}

/// The instructions that took the most time, for whoever works on the language: how often each ran says more than its time, because asking
/// for the time takes longer than most of them.
pub fn instructions(built: &Built, spent: &[(usize, usize, Duration, u64)]) -> String {
    let mut all: HashMap<String, (Duration, u64)> = HashMap::new();
    for &(func, at, time, times) in spent {
        let op = built.module.funcs[func].code[at].op;
        let sum = all.entry(format!("{op:?}")).or_default();
        (sum.0, sum.1) = (sum.0 + time, sum.1 + times);
    }
    let total: u64 = all.values().map(|it| it.1).sum();
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(op, (_, times))| (std::cmp::Reverse(*times), op.clone()));
    let mut out = format!("By instruction, {total} in all:\n");
    for (op, (time, times)) in all.iter().take(SHOWN) {
        let share = *times as f64 / total.max(1) as f64 * 100.0;
        out += &format!(
            "  {share:>3.0}%  {times:>9} times  {:>10}  {op}\n",
            ms(*time)
        );
    }
    out
}

/// One 60 Hz frame is 16.7 ms. A step already over 16 ms on a computer is sure to be late on a phone.
const SLOW_LIMIT: Duration = Duration::from_millis(16);
const LARGE_MADE: u64 = 4 << 20;

fn loop_sets_state(built: &Built, func: usize, at: usize) -> bool {
    let Some(code) = built.module.funcs.get(func).map(|it| &it.code) else {
        return false;
    };
    if at >= code.len() {
        return false;
    }
    let is_back = |op| matches!(op, Op::Back | Op::Loop | Op::Each);
    let range = if is_back(code[at].op) {
        let target = usize::try_from(code[at].k).unwrap_or(at);
        target.min(at)..=at
    } else if let Some((end, target)) = code[at..].iter().enumerate().find_map(|(d, ins)| {
        if !is_back(ins.op) {
            return None;
        }
        let target = usize::try_from(ins.k).ok()?;
        (target <= at).then_some((at + d, target))
    }) {
        target..=end
    } else {
        0..=code.len() - 1
    };
    code[range]
        .iter()
        .any(|ins| matches!(ins.op, Op::SetS | Op::AddS))
}

/// Warns when any step's fastest run on this computer already exceeds one 60 Hz frame.
pub fn slow(
    app: &App,
    built: &Built,
    steps: &[Cost],
    spent: &[(usize, usize, Duration, u64)],
) -> String {
    struct Hot {
        total: Duration,
        func: usize,
        at: usize,
        best: Duration,
    }
    let places = built.lines(&app.shown());
    // Hottest source line and its busiest `(func, at)`.
    let mut by_line: HashMap<(usize, usize), Hot> = HashMap::new();
    for &(func, at, time, _) in spent {
        let Some((spot, _)) = places.lines(&[(func, at)]).first().copied() else {
            continue;
        };
        let line = place(&app.files[spot.file].text, spot.span.start).0;
        let entry = by_line.entry((spot.file, line)).or_insert(Hot {
            total: Duration::ZERO,
            func,
            at,
            best: Duration::ZERO,
        });
        entry.total += time;
        if time > entry.best {
            (entry.func, entry.at, entry.best) = (func, at, time);
        }
    }
    let hottest = by_line
        .into_iter()
        .max_by_key(|(_, hot)| hot.total)
        .map(|((file, line), hot)| (file, line, hot.func, hot.at));
    let mut seen = BTreeSet::new();
    let mut out = String::new();
    for step in steps.iter().filter(|it| it.time >= SLOW_LIMIT) {
        let place_text =
            hottest.map(|(file, line, _, _)| format!("{}:{line}", app.files[file].path));
        let key = (step.what.clone(), place_text.clone());
        if !seen.insert(key) {
            continue;
        }
        let way_out = if step.layout >= step.script && step.drawn.len() >= 50 {
            "use `list` in place of a loop in a `column`"
        } else if step.made >= LARGE_MADE || step.layout >= step.script {
            "load less at once"
        } else if hottest.is_some_and(|(_, _, func, at)| loop_sets_state(built, func, at)) {
            "add `wait(1ms)` now and then"
        } else {
            "use a worker fn"
        };
        let ms = step.time.as_millis();
        match place_text {
            Some(at) => {
                out += &format!(
                    "warning: {} held up the screen for {ms} ms on this computer (a phone is slower), at {at}: {way_out}\n",
                    step.what
                );
            }
            None => {
                out += &format!(
                    "warning: {} held up the screen for {ms} ms on this computer (a phone is slower): {way_out}\n",
                    step.what
                );
            }
        }
    }
    out
}
