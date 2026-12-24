//! What `drip profile` says: which steps and lines take the time.

use crate::app::App;
use drip_compiler::{Built, place};
use drip_engine::window::Cost;
use std::collections::HashMap;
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

fn size(bytes: usize) -> String {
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
