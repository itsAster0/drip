//! `drip check --ui`: draws each screen that the tests of an app reach on other phones, and looks for what nobody can read, tap or hear there.
//! `docs/checks.md` says how, and which findings there are.

mod checks;
mod colors;
mod settings;

use crate::app::App;
use crate::json;
use crate::live::{Eyes, Outcome, Stage, show};
use crate::load;
use crate::look::theme::theme_lines;
use crate::look::{Sight, wanted};
use crate::paint;
use crate::run::{checked_test, run_looked_part, test_groups, tests_of};
use checks::Page;
use drip_compiler::{
    Error, Note, ScreenPart, ScreenWarning, Spot, build_to_run, check_screens, place, quoted,
    screen_checks, typed::Id,
};
use drip_engine::live::Live;
use drip_engine::window::{Part, Seen, Want, Window};
use drip_vm::Vm;
use settings::Phone;
use std::collections::{BTreeSet, HashMap, hash_map::Entry};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    Cut,
    Covered,
    Contrast,
    Tap,
    Name,
}

const CHECKS: [Check; 5] = [
    Check::Cut,
    Check::Covered,
    Check::Contrast,
    Check::Tap,
    Check::Name,
];

impl Check {
    fn name(self) -> &'static str {
        match self {
            Check::Cut => "cut",
            Check::Covered => "covered",
            Check::Contrast => "contrast",
            Check::Tap => "tap",
            Check::Name => "name",
        }
    }
}

pub struct Finding {
    /// The name of a check, such as `contrast`, or `design/1` for one of a plugin.
    code: String,
    spot: Spot,
    message: String,
    /// One way to mend it. Only a plugin may not know any.
    fix: Option<String>,
    /// Findings of one check with the same text here have one cause. Without a text, the line is the cause.
    by: String,
    how_bad: f64,
}

/// A finding with everywhere it was found.
struct Whole {
    worst: Finding,
    phones: BTreeSet<usize>,
    test: String,
    /// The other lines with the same cause.
    others: Vec<Spot>,
}

/// More lines than this at once help nobody.
const SHOWN: usize = 20;
/// So many phones and other lines are named.
const NAMED: usize = 3;

/// `drip check --ui app.drip`. Gives whether the app could be drawn. A finding is a warning.
pub fn check(files: &[String], as_json: bool) -> bool {
    let began = Instant::now();
    let (apps, problems) = load(files);
    problems.iter().for_each(paint::err);
    let mut good = problems.is_empty();
    let (mut messages, mut ends) = (vec![], vec![]);
    for app in &apps {
        match look_at(app) {
            Ok((errors, end)) => {
                let shown = app.shown();
                messages.extend(errors.iter().map(|it| match as_json {
                    true => json::message(it, &shown),
                    false => it.show_in(&shown),
                }));
                ends.push(end);
            }
            Err(why) => {
                why.iter().for_each(paint::err);
                good = false;
            }
        }
    }
    if as_json {
        println!("{}", json::messages(good, &messages));
        return good;
    }
    messages.iter().take(SHOWN).for_each(paint::out);
    if messages.len() > SHOWN {
        println!("And {} more", messages.len() - SHOWN);
    }
    if let Some((last, others)) = ends.split_last() {
        others.iter().for_each(|it| println!("{it}"));
        anstream::println!("{last}{}", paint::took(began));
    }
    good
}

/// The findings of an app as warnings, and what was looked at.
fn look_at(app: &App) -> Result<(Vec<Error>, String), Vec<String>> {
    // Each test has an app of its own in memory, which took Mate 0.4 GB. More threads than this are hardly quicker, because one long test
    // takes as long as all others together.
    let threads = thread::available_parallelism().map_or(1, usize::from);
    look_at_in(app, threads.min(4), false)
}

/// Runs the UI checks across up to `threads` threads. With `reverse`, higher-numbered tests are
/// handed out first so tests can exercise ownership handoff when a lower test arrives later.
fn look_at_in(
    app: &App,
    threads: usize,
    reverse: bool,
) -> Result<(Vec<Error>, String), Vec<String>> {
    let settings = settings::read(app).map_err(|why| vec![why])?;
    let mut typed = checked_test(app).ok_or(vec![])?;
    // So that nothing private is in a message, nor how long it is.
    typed.looked_into = true;
    let typed = &typed;
    let wanted = wanted(typed);
    let themes = theme_lines(app, typed);
    let tests = tests_of(app, typed);
    if tests.is_empty() {
        let why = format!(
            "{} has no tests, and only what a test opens is looked at. `drip guide tests` says how to write one",
            app.files[0].path
        );
        return Err(vec![why]);
    }
    let windows: Vec<Vec<u8>> = settings.phones.iter().map(Phone::window).collect();
    let plugins = screen_checks(typed);
    let has_plugins = !plugins.is_empty();

    struct Task<'a> {
        index: usize,
        at: usize,
        id: Id,
        name: &'a str,
    }
    struct StepDone {
        look: LookKey,
        findings: Vec<(Finding, usize)>,
        asked: Vec<Asked>,
    }
    struct TestDone {
        outcome: Outcome,
        steps: Vec<StepDone>,
    }

    // Maps each screen's look to the lowest test index that has reached it. A test skips any
    // screen already owned by an equal or lower test, and takes over when its own index is lower.
    // Because the owner can only move downward, the lowest test that ever reaches a screen always
    // inspects it on its first visit, and later tests' duplicate inspections are dropped on merge.
    let owners: Mutex<HashMap<LookKey, usize>> = Mutex::new(HashMap::new());
    let mut all: Vec<Whole> = vec![];
    let (mut screens, mut failed) = (0, vec![]);
    let mut asked: Vec<Asked> = vec![];
    let mut base = 0usize;

    for group in test_groups(typed, &tests) {
        let mut built = build_to_run(typed, group).map_err(|errors| {
            let shown = app.shown();
            errors
                .iter()
                .map(|it| it.show_in(&shown))
                .collect::<Vec<_>>()
        })?;
        // Keep only one `Built` alive at a time; worker threads borrow its `Sync` pieces.
        let drawn: HashMap<i64, (Spot, bool)> = built.drawn_all().collect();
        let mut tasks: Vec<Task<'_>> = vec![];
        for (at, &id) in group.iter().enumerate() {
            if built.runs[at].func.is_err() {
                continue;
            }
            tasks.push(Task {
                index: base + tasks.len(),
                at,
                id,
                name: &typed.decls[id].name,
            });
        }
        base += tasks.len();
        if tasks.is_empty() {
            continue;
        }
        let module = &built.module;
        let starts: Vec<(&[String], &str)> = tasks
            .iter()
            .map(|task| {
                let run = &built.runs[task.at];
                (run.earlier.as_slice(), run.start.as_str())
            })
            .collect();
        let done: Mutex<Vec<Option<TestDone>>> =
            Mutex::new((0..tasks.len()).map(|_| None).collect());
        let next = AtomicUsize::new(0);
        let workers = threads.min(tasks.len()).max(1);

        let work = || {
            loop {
                let slot = next.fetch_add(1, Ordering::Relaxed);
                if slot >= tasks.len() {
                    return;
                }
                let local_idx = if reverse {
                    tasks.len() - 1 - slot
                } else {
                    slot
                };
                let task = &tasks[local_idx];
                let task_idx = task.index;
                let (earlier, start) = starts[local_idx];
                let mut steps = vec![];
                let mut step = |stage: &mut Stage| {
                    let look = looks_like(stage.live, stage.window);
                    let take = {
                        let mut map = owners.lock().unwrap_or_else(PoisonError::into_inner);
                        match map.entry(look.clone()) {
                            Entry::Vacant(entry) => {
                                entry.insert(task_idx);
                                true
                            }
                            Entry::Occupied(mut entry) if task_idx < *entry.get() => {
                                *entry.get_mut() = task_idx;
                                true
                            }
                            Entry::Occupied(_) => false,
                        }
                    };
                    if !take {
                        return;
                    }
                    let has_keyboard = stage.window.screen.focus != drip_engine::layout::WINDOW;
                    let mut larger = false;
                    let mut findings = vec![];
                    let mut step_asked = vec![];
                    for (which, phone) in settings.phones.iter().enumerate() {
                        // A test with large letters of its own needs none of the phone, and no other size: only one thing differs at a time.
                        if larger && (phone.letters != 1.0 || phone.size != settings.phones[0].size)
                        {
                            continue;
                        }
                        let keyboard = if has_keyboard {
                            phone.size[1] * 35 / 100
                        } else {
                            0
                        };
                        let mut win = windows[which].clone();
                        if keyboard > 0 {
                            win[33..37].copy_from_slice(&keyboard.to_le_bytes());
                        }
                        stage.on(&win, &phone.language);
                        let cuts = stage.window.cut([phone.size[0], phone.size[1] - keyboard]);
                        let sight = Sight::of(stage.live, stage.window, &wanted);
                        larger |= sight
                            .theme
                            .1
                            .lines()
                            .any(|it| it.starts_with("fonts=") && it != "fonts=1");
                        let parts = parts_of(stage);
                        let page = Page {
                            app,
                            themes: &themes,
                            drawn: &drawn,
                            sight: &sight,
                            parts: &parts,
                            cuts: &cuts,
                            phone,
                            settings: &settings,
                        };
                        if has_plugins {
                            step_asked.push(page.asked(which, task.name));
                        }
                        for it in page.findings() {
                            if !is_fine(app, &it) {
                                findings.push((it, which));
                            }
                        }
                    }
                    stage.back();
                    steps.push(StepDone {
                        look,
                        findings,
                        asked: step_asked,
                    });
                };
                let eyes = Eyes {
                    end: None,
                    step: Some(&mut step),
                };
                let (outcome, _) = run_looked_part(module, earlier, start, Want::Texts, eyes);
                let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                done[local_idx] = Some(TestDone { outcome, steps });
            }
        };

        if workers == 1 {
            work();
        } else {
            thread::scope(|scope| {
                for _ in 1..workers {
                    // Without one more thread the others still finish all tests.
                    let _ = thread::Builder::new().spawn_scoped(scope, work);
                }
                work();
            });
        }

        let map = owners.lock().unwrap_or_else(PoisonError::into_inner);
        let done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
        for (task, result) in tasks.iter().zip(done) {
            let result = result.expect("every test ran");
            for step in result.steps {
                if map.get(&step.look) != Some(&task.index) {
                    continue;
                }
                screens += 1;
                asked.extend(step.asked);
                for (it, which) in step.findings {
                    add(&mut all, it, which, task.name);
                }
            }
            let good = matches!(
                &result.outcome,
                Outcome::Gave(results) if built.failed(task.id, results).is_none()
            );
            if !good {
                failed.push(task.name);
            }
        }
    }
    let mut stopped = vec![];
    let screens_of: Vec<Vec<ScreenPart>> = (asked.iter_mut())
        .map(|it| std::mem::take(&mut it.parts))
        .collect();
    let made = app.made.get().map_or(&[][..], |all| all);
    for by in plugins {
        let plugin = &typed.files[typed.decls[by].file].name;
        let sources = app.sources();
        let said = check_screens(typed, &sources, made, by, &screens_of, &crate::maker::run);
        let said = match said {
            Ok(said) => said,
            Err(why) => {
                stopped.push(format!(
                    "The check `{plugin}.{}` stopped: {}",
                    typed.decls[by].name, why.why
                ));
                continue;
            }
        };
        for (of, warnings) in asked.iter().zip(said) {
            for it in warnings {
                let finding = of.finding(plugin, it);
                let finding = finding.filter(|it| !app.ignored.contains(&it.code));
                if let Some(it) = finding.filter(|it| !is_fine(app, it)) {
                    add(&mut all, it, of.phone, &of.test);
                }
            }
        }
    }
    let errors = all.iter().map(|it| it.error(&settings.phones));
    let mut errors: Vec<Error> = errors.collect();
    errors.sort_by_key(|it| (it.file, it.span.start));
    let mut end = format!(
        "{} of {} on {}: {}",
        crate::count(screens, "screen"),
        crate::count(tests.len(), "test"),
        crate::count(settings.phones.len(), "phone"),
        match errors.len() {
            0 => "nothing found".into(),
            some => crate::count(some, "finding"),
        }
    );
    if !failed.is_empty() {
        let names: Vec<String> = failed.iter().map(|it| quoted(it)).collect();
        end += &format!(
            "\nThese tests didn't come to their end here, so what comes later in them wasn't looked at: {}",
            names.join(", ")
        );
    }
    stopped.iter().for_each(|it| end += &format!("\n{it}"));
    Ok((errors, end))
}

/// A screen for the checks of plugins.
struct Asked {
    parts: Vec<ScreenPart>,
    /// The lines that drew them.
    spots: Vec<Option<Spot>>,
    phone: usize,
    test: String,
}

impl Asked {
    fn finding(&self, plugin: &str, it: ScreenWarning) -> Option<Finding> {
        Some(Finding {
            code: format!("{plugin}/{}", it.code),
            spot: (*self.spots.get(it.part)?)?,
            message: line(&it.message),
            fix: it.fix.as_deref().map(line),
            by: String::new(),
            how_bad: 0.0,
        })
    }
}

/// One line of a plugin, without what could do something to a terminal.
fn line(text: &str) -> String {
    let clean = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    clean.take(500).collect()
}

/// Each part with its sites and those of its text.
fn parts_of(stage: &Stage) -> Vec<(Part, Vec<i64>, Vec<i64>)> {
    let mut seen = Seen {
        want: Want::Screen,
        ..Seen::default()
    };
    show(&stage.live.views, stage.window, &mut seen);
    seen.parts
}

type LookKey = Vec<(Vec<i64>, String)>;

/// The same for two screens with the same parts and texts.
fn looks_like(live: &Live<Vm>, window: &Window) -> LookKey {
    let texts = window.texts();
    let mut all: Vec<_> = texts
        .into_iter()
        .map(|(node, text)| (live.views.sites(node), text))
        .collect();
    let taps = window.finds(false).into_iter();
    all.extend(taps.map(|(node, _)| (live.views.sites(node), String::new())));
    all
}

/// Adds a finding, or only where it was found once more.
fn add(all: &mut Vec<Whole>, new: Finding, phone: usize, test: &str) {
    let same = |it: &&mut Whole| {
        let old = &it.worst;
        let cause = match new.by.is_empty() {
            true => old.spot == new.spot,
            false => old.by == new.by,
        };
        old.code == new.code && cause
    };
    let Some(old) = all.iter_mut().find(same) else {
        return all.push(Whole {
            worst: new,
            phones: [phone].into(),
            test: test.into(),
            others: vec![],
        });
    };
    old.phones.insert(phone);
    for spot in [old.worst.spot, new.spot] {
        if !old.others.contains(&spot) {
            old.others.push(spot);
        }
    }
    if new.how_bad > old.worst.how_bad {
        (old.worst, old.test) = (new, test.into());
    }
}

impl Whole {
    fn error(&self, phones: &[Phone]) -> Error {
        let it = &self.worst;
        let names: Vec<&str> = (self.phones.iter())
            .map(|&at| &*phones[at].name)
            .filter(|it| !it.is_empty())
            .collect();
        // The first one is the usual phone, so it's always wrong and not only on some.
        let seen = match self.phones.contains(&0) {
            true => String::new(),
            false => {
                let first = names[..names.len().min(NAMED)].join(", ");
                let more = names.len().saturating_sub(NAMED);
                let more = if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                };
                format!(", {first}{more}")
            }
        };
        let others = self.others.iter().filter(|spot| **spot != it.spot);
        let count = others.clone().count();
        let notes = others.take(NAMED).enumerate().map(|(at, spot)| {
            let more = if at + 1 == NAMED && count > NAMED {
                format!(", and {} more", count - NAMED)
            } else {
                String::new()
            };
            Note {
                file: spot.file,
                span: spot.span,
                message: format!("here too{more}"),
            }
        });
        Error {
            code: match it.code.contains('/') {
                true => it.code.clone().into(),
                false => format!("ui/{}", it.code).into(),
            },
            warning: true,
            file: it.spot.file,
            span: it.spot.span,
            message: format!(
                "{}{seen}. Seen in the test {}",
                it.message,
                quoted(&self.test)
            ),
            fix: it.fix.clone(),
            notes: notes.collect(),
            ..Error::default()
        }
    }
}

/// Whether the code says that it's right here, in a comment on the line or on the one above: `// ui: contrast ok, the words are only an ornament`.
/// It needs a reason.
fn is_fine(app: &App, it: &Finding) -> bool {
    let text = &app.files[it.spot.file].text;
    let line = place(text, it.spot.span.start).0;
    let lines = text
        .lines()
        .skip(line.saturating_sub(2))
        .take(if line > 1 { 2 } else { 1 });
    lines.enumerate().any(|(at, code)| {
        let Some((before, comment)) = code.split_once("// ui: ") else {
            return false;
        };
        // One behind other code is only about that line.
        let is_above = at == 0 && line > 1;
        if is_above && !before.trim().is_empty() {
            return false;
        }
        let Some(rest) = comment.strip_prefix(&*it.code) else {
            return false;
        };
        rest.strip_prefix(" ok, ")
            .is_some_and(|why| !why.trim().is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_app(name: &str, files: &[(&str, &str)]) -> App {
        let dir = std::env::temp_dir()
            .join("drip-ui-par-test")
            .join(format!("{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, text) in files {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let main = dir.join("a.drip").to_string_lossy().into_owned();
        let (mut apps, problems) = load(&[main]);
        assert!(problems.is_empty(), "{problems:?}");
        apps.pop().unwrap()
    }

    /// Any thread count or arrival order gives the exact same findings, owners, screen count,
    /// plugin order, and failed test list, and never drops a screen when a later test sees it first.
    #[test]
    fn parallel_ownership_and_order_match_single_thread() {
        let plugin = "
pub fn capitals(all: [ScreenPart]) -> [ScreenWarning] {
  var found: [ScreenWarning] = []
  for it, at in all {
    if it.kind == \"button\" && it.taps && it.text != \"\" && it.text.slice(0, 1).upper() != it.text.slice(0, 1) {
      found.push(ScreenWarning { part: at, code: 1, message: \"`{it.text}` begins small\", fix: \"begin it with a capital\" })
    }
  }
  return found
}
";
        let app_code = "
use words
state page = 0
theme Base {
  colors { page: #FFFFFF  ink: #111111 }
  dark { page: #000000  ink: #EEEEEE }
}
screen Home() {
  text(\"Home\", ink: #999999)
  button(\"go second\") { page = 1 }
  button(\"go third\") { page = 2 }
  button(\"go back\") { page = 0 }
  if page == 1 {
    text(\"Second\", ink: #888888)
    button(\"only second\") { page = 3 }
  }
  if page == 2 {
    text(\"Third\", ink: #AAAAAA)
  }
  if page == 3 {
    text(\"Only second\", ink: #BBBBBB)
    button(\"only third\") { page = 4 }
  }
  if page == 4 {
    text(\"Only third\", ink: #999999)
    text(\"Fourth color\", ink: #CCCCCC)
  }
}
fn main() { open(Home()) }
test \"first\" {
  open(Home())
  press(\"go second\")
  press(\"go back\")
  press(\"go third\")
}
test \"second\" {
  open(Home())
  press(\"go second\")
  press(\"only second\")
}
test \"third\" {
  open(Home())
  press(\"go second\")
  press(\"only second\")
  press(\"only third\")
  check(false)
}
test \"fourth\" {
  open(Home())
  check(false)
}
";
        let app = temp_app(
            "ownership",
            &[
                ("a.drip", app_code),
                ("plugins/words.drip", plugin),
                (
                    "ui.txt",
                    "dark no\nletters\nright_to_left no\nphones 320x640\n",
                ),
            ],
        );
        let baseline = look_at_in(&app, 1, false).expect("baseline succeeds");
        let (base_errors, base_end) = &baseline;

        // Verify ownership and counts in the baseline first.
        let shown = app.shown();
        let text: String = base_errors.iter().map(|it| it.show_in(&shown)).collect();
        assert!(
            text.contains("\"Home\" is #999999") && text.contains("Seen in the test \"first\""),
            "{text}"
        );
        assert!(
            text.contains("\"Only second\" is #BBBBBB")
                && text.contains("Seen in the test \"second\""),
            "{text}"
        );
        assert!(
            text.contains("\"Fourth color\" is #CCCCCC")
                && text.contains("Seen in the test \"third\""),
            "{text}"
        );
        assert!(
            text.contains("`only third` begins small")
                && text.contains("Seen in the test \"second\""),
            "{text}"
        );
        assert!(
            base_end.contains("5 screens of 4 tests on 2 phones:"),
            "{base_end}"
        );
        assert!(base_end.contains("\"third\", \"fourth\""), "{base_end}");

        // Reverse order (1 thread) forces higher tests to claim every shared screen before lower
        // tests arrive, proving no screen is lost and ownership always falls back to the lowest test.
        for (threads, reverse) in [
            (1, true),
            (2, false),
            (2, true),
            (4, false),
            (4, true),
            (8, true),
        ] {
            let got = look_at_in(&app, threads, reverse).expect("run succeeds");
            assert_eq!(
                got, baseline,
                "mismatch for threads={threads} reverse={reverse}"
            );
        }

        let _ = std::fs::remove_dir_all(PathBuf::from(&app.folder));
    }
}
