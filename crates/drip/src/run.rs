//! `drip run` and `drip test`: builds an app and runs it on this computer.

use crate::app::App;
use crate::costs;
use crate::count;
use crate::live::{self, Eyes, MadeUp, Outcome, Time};
use crate::load;
use crate::native::unanswered;
use crate::needs;
use crate::older::shown;
use crate::paint::{self, BAD, GOOD, WARN, paint};
use crate::rollback::lines_of;
use crate::seen;
use clap::builder::styling::Style;
use drip_code::Bug;
use drip_compiler::environment::Mode;
use drip_compiler::typed::{self, DeclKind, Id};
use drip_compiler::{
    Built, Error, Lines, Looked, Spot, Why, build_for_assets, build_to_run, duration, show_place,
};
use drip_engine::window::{Seen, Want};
use drip_vm::{Failure, Limits};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Enough for a test that works hard for about a second. A script that never ends stops here.
const LIMITS: Limits = Limits {
    steps: 200_000_000,
    depth: 10_000,
    copies: 200_000_000,
    bytes: 1 << 28,
    event: 1 << 20,
};

/// The app with its types, after its mistakes were shown when it has any.
pub fn checked(app: &App) -> Option<typed::App> {
    checked_with(app, Mode::Build, false)
}

/// The same in test mode, ignoring process environment and `.env`.
pub fn checked_test(app: &App) -> Option<typed::App> {
    checked_with(app, Mode::Test, false)
}

/// Checks with explicit environment mode and optional `W09` promotion.
pub fn checked_with(app: &App, mode: Mode, deny_missing: bool) -> Option<typed::App> {
    let (typed, errors) = app.check_with(mode, deny_missing);
    for error in &errors {
        if !error.warning || matches!(&*error.code, "W09" | "W10") {
            paint::err(shown(app, error));
        }
    }
    typed
}

/// The app of one file, after what couldn't be read was shown.
pub fn only(file: &String) -> Option<App> {
    let (apps, problems) = load(std::slice::from_ref(file));
    for problem in &problems {
        paint::err(problem);
    }
    apps.into_iter().next().filter(|_| problems.is_empty())
}

fn show_errors(app: &App, errors: &[Error]) {
    for error in errors {
        paint::out(shown(app, error).trim_end());
    }
}

/// How often a test may wait. Its steps only count up to a pause.
const PAUSES: usize = 1_000_000;

/// The time of this computer, for `drip run`.
struct Real;

impl Time for Real {
    fn sleep(&mut self, time: Duration) -> bool {
        std::thread::sleep(time);
        true
    }

    fn now(&self, _: Duration) -> i64 {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        now.map_or(0, |now| now.as_millis() as i64)
    }

    fn made_up(&self, _: Duration) -> Duration {
        Duration::ZERO
    }
}

fn show_bug(app: &App, built: &Built, failure: &Failure) {
    let places: Vec<_> = failure.places.iter().map(|it| (it.func, it.at)).collect();
    paint::put(built.lines(&app.shown()).show(failure.bug, &places));
}

/// `drip bug <file of lines> <report>`: the line of a bug on a phone. In place of the file it can be a release, such as `@-1` or `42.7`.
pub fn bug(file: &str, report: &str) -> bool {
    let is_version = |name: &str| {
        let numbers = name.split_once('.');
        numbers.is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u64>().is_ok())
    };
    let mut path = PathBuf::from(file);
    if !path.exists() && (file.contains('@') || is_version(file)) {
        path = match lines_of(file) {
            Ok(path) => path,
            Err(why) => {
                paint::err(why);
                return false;
            }
        };
    }
    let lines = match std::fs::read(&path) {
        Ok(bytes) => Lines::decode(&bytes),
        Err(error) => {
            eprintln!("{file}: {error}");
            return false;
        }
    };
    let Some(lines) = lines else {
        eprintln!("{file} isn't a file with the lines of a release");
        return false;
    };
    let Some(text) = lines.explain(report) else {
        eprintln!("`{report}` isn't what a phone tells of a bug, such as `Range 12:34 7:5`");
        return false;
    };
    paint::put(text);
    true
}

/// Why a run ended without results and without a bug.
fn why_not(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Needs(effect) => format!("`{effect}` works only on a phone"),
        Outcome::TooLong(Some(by)) => format!(
            "It waited {PAUSES} times during `Clock.move({})` because an `on every` runs on each tick\n  Move the clock before opening the screen with `on every`, use `answer(Clock.now, ..)` for a fixed time, or move over a shorter span",
            duration(*by)
        ),
        Outcome::TooLong(None) => format!("It waited {PAUSES} times and still didn't end"),
        _ => "An `else undo` stopped it, its scope closed, or what a `wait(until: ..)` waits for never came true. Write `event { }` around the call, as for a tap"
            .into(),
    }
}

fn show_at(app: &App, place: Spot, message: &str) {
    let shown = show_place(&app.shown(), place.file, place.span, message);
    paint::out(shown.trim_end());
}

/// Where the app starts: the `fn main()` without inputs of its first file.
pub fn main_of(app: &App, typed: &typed::App) -> Result<Id, String> {
    let main = typed.decls.iter().position(|decl| {
        let plain = |it: &typed::Function| it.inputs.is_empty() && it.generics.is_empty();
        decl.file == 0
            && decl.name == "main"
            && matches!(&decl.kind, DeclKind::Fn(function) if plain(function))
    });
    main.ok_or_else(|| {
        format!(
            "{} has no `fn main()` without inputs, where the app starts\n  Fix: write one that opens the first screen, such as `fn main() {{ open(Home()) }}`",
            app.files[0].path
        )
    })
}

/// The app with its types, and where it starts, as a phone gets it.
pub fn typed_for_phone(app: &App) -> Option<(typed::App, Id)> {
    typed_for_phone_with(app, false)
}

/// The same, optionally promoting `W09` to an error.
pub fn typed_for_phone_with(app: &App, deny_missing: bool) -> Option<(typed::App, Id)> {
    let mut typed = checked_with(app, Mode::Build, deny_missing)?;
    typed.asks_user = match needs::asked(app, &typed) {
        Ok(asked) => asked,
        Err(wrong) => {
            wrong.iter().for_each(paint::err);
            return None;
        }
    };
    match main_of(app, &typed) {
        Ok(main) => Some((typed, main)),
        Err(why) => {
            paint::err(why);
            None
        }
    }
}

/// The module that a phone runs, with [`can`] as `has`. Nothing when something can't run there, which was shown then.
pub fn built_for_phone<'t>(
    app: &App,
    typed: &'t typed::App,
    main: Id,
    has: &'t dyn Fn(Id, usize) -> bool,
    has_asset: &'t dyn Fn(&str) -> bool,
) -> Option<Built<'t>> {
    let built = match build_for_assets(typed, &[main], has, has_asset) {
        Ok(built) => built,
        Err(errors) => {
            show_errors(app, &errors);
            return None;
        }
    };
    let nobody = unanswered(app, typed, &built);
    nobody.iter().for_each(paint::err);
    // What isn't in the module would be missing on the phone, and nobody would hear of it.
    let mut errors = built.left_out();
    for error in built.runs.iter().filter_map(|run| run.func.as_ref().err()) {
        errors.extend(
            error
                .iter()
                .filter(|it| !errors.contains(it))
                .cloned()
                .collect::<Vec<_>>(),
        );
    }
    show_errors(app, &errors);
    (nobody.is_empty() && errors.is_empty()).then_some(built)
}

/// `drip run app.drip`: calls its `main` and prints what that gives.
pub fn run(file: &String) -> bool {
    let Some(app) = &only(file) else {
        return false;
    };
    let Some(typed) = checked(app) else {
        return false;
    };
    let main = match main_of(app, &typed) {
        Ok(main) => main,
        Err(why) => {
            paint::err(why);
            return false;
        }
    };
    let mut built = match build_to_run(&typed, &[main]) {
        Ok(built) => built,
        Err(errors) => {
            show_errors(app, &errors);
            return false;
        }
    };
    if let Err(errors) = &built.runs[0].func {
        show_errors(app, errors);
        return false;
    }
    let start = built.runs[0].start.clone();
    let results = match live::run(
        built.module.clone(),
        &start,
        LIMITS.for_app(built.module.settings),
        &mut Real,
    ) {
        Outcome::Gave(results) => results,
        Outcome::Bug(failure) => {
            show_bug(app, &built, &failure);
            return false;
        }
        other => {
            println!("{}", why_not(&other));
            return false;
        }
    };
    match built.show(main, &results) {
        Ok(value) => {
            // What gives nothing has nothing to print.
            if !results.is_empty() {
                println!("{value}");
            }
            true
        }
        Err(message) => {
            println!("It failed: {message}");
            false
        }
    }
}

/// The tests of the files that were asked for.
pub fn tests_of(app: &App, typed: &typed::App) -> Vec<Id> {
    let is = |&id: &Id| {
        let decl = &typed.decls[id];
        decl.file < app.given && matches!(decl.kind, DeclKind::Test(_))
    };
    (0..typed.decls.len()).filter(is).collect()
}

/// The only test with this name, or with this in it.
fn test_named(app: &App, typed: &typed::App, name: &str) -> Result<Id, String> {
    let all = tests_of(app, typed);
    let named = |&id: &Id| typed.decls[id].name.as_str();
    if let Some(&id) = all.iter().find(|id| named(id) == name) {
        return Ok(id);
    }
    let found: Vec<Id> = all
        .iter()
        .copied()
        .filter(|id| named(id).contains(name))
        .collect();
    let (mut why, some) = match &*found {
        [id] => return Ok(*id),
        [] if all.is_empty() => return Err(format!("{} has no tests", app.files[0].path)),
        [] => (
            format!("No test has \"{name}\" in its name. There are:"),
            &all,
        ),
        _ => (
            format!("More than one test has \"{name}\" in its name:"),
            &found,
        ),
    };
    for id in some {
        why += &format!("\n  {}", named(id));
    }
    Err(why)
}

/// Builds the test with this name, or the start of the app without one, and gives it to `then`.
fn one(
    file: &String,
    test: Option<&String>,
    looked_into: bool,
    then: impl FnOnce(&App, &mut Built, (Id, &str), Want) -> bool,
) -> bool {
    only(file).is_some_and(|app| one_of(&app, test, looked_into, then))
}

/// The same for an app that is read already. With `looked_into`, nothing says how long a private text is.
pub fn one_of(
    app: &App,
    test: Option<&String>,
    looked_into: bool,
    then: impl FnOnce(&App, &mut Built, (Id, &str), Want) -> bool,
) -> bool {
    let Some(mut typed) = (if test.is_some() {
        checked_test(app)
    } else {
        checked(app)
    }) else {
        return false;
    };
    typed.looked_into = looked_into;
    let id = match test {
        Some(name) => test_named(app, &typed, name),
        None => main_of(app, &typed).map_err(|why| why + ". Or add the name of a test"),
    };
    let id = match id {
        Ok(id) => id,
        Err(why) => {
            paint::err(why);
            return false;
        }
    };
    let mut built = match build_to_run(&typed, &[id]) {
        Ok(built) => built,
        Err(errors) => {
            show_errors(app, &errors);
            return false;
        }
    };
    if let Err(errors) = &built.runs[0].func {
        show_errors(app, errors);
        return false;
    }
    let want = if test.is_some() {
        Want::Screen
    } else {
        Want::Start
    };
    then(app, &mut built, (id, &typed.decls[id].name), want)
}

/// `drip show app.drip`: the screen that an app opens, or the one at the end of a test.
pub fn show(file: &String, test: Option<&String>) -> bool {
    one(file, test, true, |app, built, id, want| {
        let (outcome, seen) = run_one(built, 0, want, false);
        let stopped = want == Want::Start && matches!(outcome, Outcome::Stopped);
        let good = stopped || show_wrong(app, built, id, outcome, &seen);
        print!("{}", seen::screen(app, built, &seen));
        let mut cuts = seen::Cuts::default();
        cuts.add(app, built, &seen, "");
        paint::put(cuts.shown());
        good
    })
}

/// How often `drip profile` runs a test in each of its two ways at most, and for how long. The fastest run of each step and of each line
/// says most about the app: in others this computer did something else too.
const TIMES: usize = 10;
const LONG: Duration = Duration::from_secs(1);

/// `drip profile app.drip`: what each step of a test took and what it drew, and what each line took.
pub fn profile(file: &String, test: Option<&String>) -> bool {
    one(file, test, false, |app, built, id, want| {
        // Asking for the time at each instruction makes all else slow, so the steps are measured without it.
        let run = |built: &Built, each| {
            drip_vm::profile::start(each);
            run_one(built, 0, want, true)
        };
        let began = Instant::now();
        let (outcome, seen) = run(built, true);
        let stopped = want == Want::Start && matches!(outcome, Outcome::Stopped);
        if !stopped && !show_wrong(app, built, id, outcome, &seen) {
            return false;
        }
        let mut lines = seen.spent;
        let mut steps = run(built, false).1.costs.unwrap_or_default();
        for _ in 1..TIMES {
            if began.elapsed() > LONG {
                break;
            }
            // A test does the same each time, so these are the same lines and steps.
            for (best, other) in lines.iter_mut().zip(run(built, true).1.spent) {
                best.2 = best.2.min(other.2);
            }
            for (best, other) in steps
                .iter_mut()
                .zip(run(built, false).1.costs.unwrap_or_default())
            {
                if other.time < best.time {
                    *best = other;
                }
            }
        }
        print!("{}", costs::steps(&steps));
        print!("{}", costs::lines(app, built, &lines));
        print!("{}", costs::instructions(built, &lines));
        print!("{}", costs::slow(app, built, &steps, &lines));
        true
    })
}

/// Runs a test, or the start of an app, with a time that is made up.
fn run_one(built: &Built, at: usize, want: Want, costs: bool) -> (Outcome, Seen) {
    let mut seen = Seen {
        want,
        costs: costs.then(Vec::new),
        fits: !costs,
        ..Seen::default()
    };
    let mut time = MadeUp { left: PAUSES };
    let run = &built.runs[at];
    let outcome = live::run_test(
        &built.module,
        &run.earlier,
        &run.start,
        LIMITS.for_app(built.module.settings),
        &mut time,
        &mut seen,
        Eyes::default(),
    );
    (outcome, seen)
}

/// Runs the start of an app or a test for somebody who looks into it.
pub fn run_looked(built: &Built, at: usize, want: Want, eyes: Eyes) -> (Outcome, Seen) {
    let run = &built.runs[at];
    run_looked_part(&built.module, &run.earlier, &run.start, want, eyes)
}

/// Same as [`run_looked`], taking only the `Sync` pieces of a built module.
pub fn run_looked_part(
    module: &drip_code::Checked,
    earlier: &[String],
    start: &str,
    want: Want,
    eyes: Eyes,
) -> (Outcome, Seen) {
    drip_vm::profile::start(false);
    let mut seen = Seen {
        want,
        looks: true,
        costs: Some(vec![]),
        ..Seen::default()
    };
    let outcome = live::run_test(
        module,
        earlier,
        start,
        LIMITS.for_app(module.settings),
        &mut MadeUp { left: PAUSES },
        &mut seen,
        eyes,
    );
    (outcome, seen)
}

/// Says why a test failed, and gives whether it passed.
pub fn show_wrong(
    app: &App,
    built: &mut Built,
    (id, name): (Id, &str),
    outcome: Outcome,
    seen: &Seen,
) -> bool {
    let wrong = match &outcome {
        Outcome::Gave(results) => built.failed(id, results),
        _ => None,
    };
    if wrong.is_none() && matches!(outcome, Outcome::Gave(_)) {
        return true;
    }
    paint::out(format!("failed: {name}"));
    match (outcome, wrong) {
        (_, Some((place, why))) => show_failed(app, built, place, &why, seen),
        (Outcome::Bug(failure), _) => {
            show_bug(app, built, &failure);
            if matches!(failure.bug, Bug::Stop(_)) {
                paint::put(seen::missed(app, built, seen));
            }
        }
        (outcome, _) => println!("{}", why_not(&outcome)),
    }
    paint::put(seen::asked(built, seen));
    false
}

/// `drip test app.drip` or `drip test .`: runs the tests of these files and folders, each one on its own.
/// What isn't a file or folder is a part of the name of a test.
pub fn test(asked: &[String]) -> bool {
    let began = Instant::now();
    let is_path = |it: &&String| {
        let path = Path::new(it);
        it.ends_with(".drip") || path.is_file() || path.is_dir()
    };
    let mut files: Vec<String> = Vec::new();
    let mut had_path = false;
    let mut problems: Vec<String> = Vec::new();
    for it in asked.iter().filter(is_path) {
        had_path = true;
        let path = Path::new(it);
        if path.is_dir() {
            match crate::app::files_in(path) {
                Ok(found) if found.is_empty() => {
                    problems.push(format!("{it}: no `.drip` files found"));
                }
                Ok(found) => {
                    for file in found {
                        if !files.contains(&file) {
                            files.push(file);
                        }
                    }
                }
                Err(problem) => problems.push(problem),
            }
        } else if !files.contains(it) {
            files.push(it.clone());
        }
    }
    let names: Vec<&String> = asked.iter().filter(|it| !is_path(it)).collect();
    if !had_path {
        paint::err(
            "Name the file or folder with the tests too, such as `drip test .` or `drip test main.drip \"a tap\"`",
        );
        return false;
    }
    let (apps, load_problems) = if files.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        load(&files)
    };
    problems.extend(load_problems);
    for problem in &problems {
        paint::err(problem);
    }
    let mut good = problems.is_empty();
    let (mut passed, mut failed, mut not_yet) = (0, 0, 0);
    let mut others: Vec<String> = vec![];
    for app in &apps {
        let Some(typed) = checked_test(app) else {
            good = false;
            continue;
        };
        let mut tests = tests_of(app, &typed);
        if !names.is_empty() {
            let name = |id: &Id| &typed.decls[*id].name;
            others.extend(tests.iter().map(|id| name(id).clone()));
            tests.retain(|id| names.iter().any(|it| name(id).contains(it.as_str())));
        }
        let mut cuts = seen::Cuts::default();
        // Pack multi-file tests into bounded groups so each test doesn't clone one whole-app module,
        // without rebuilding shared code for every single file.
        for group in test_groups(&typed, &tests) {
            let mut built = match build_to_run(&typed, group) {
                Ok(built) => built,
                Err(errors) => {
                    show_errors(app, &errors);
                    good = false;
                    continue;
                }
            };
            for (at, &id) in group.iter().enumerate() {
                let name = &typed.decls[id].name;
                if let Err(errors) = &built.runs[at].func {
                    not_yet += 1;
                    paint::out(format!("can't run yet: {name}"));
                    show_errors(app, errors);
                    continue;
                }
                let (outcome, seen) = run_one(&built, at, Want::Texts, false);
                if show_wrong(app, &mut built, (id, name), outcome, &seen) {
                    passed += 1;
                    paint::out(format!("passed: {name}"));
                    cuts.add(app, &built, &seen, name);
                } else {
                    failed += 1;
                }
            }
        }
        // It's no mistake, because nobody says how small a phone may be.
        paint::put(cuts.shown());
    }
    let all = passed + failed + not_yet;
    if all == 0 && !names.is_empty() {
        if good {
            let names: Vec<String> = names.iter().map(|it| format!("\"{it}\"")).collect();
            let there: String = others.iter().map(|it| format!("\n  {it}")).collect();
            paint::err(format!(
                "No test has {} in its name. There are:{there}",
                names.join(" or ")
            ));
        }
        return false;
    }
    let style = if failed + not_yet > 0 {
        Style::new()
    } else {
        GOOD
    };
    let mut parts = vec![paint(style, format!("{passed} passed"))];
    parts.extend((failed > 0).then(|| paint(BAD, format!("{failed} failed"))));
    parts.extend((not_yet > 0).then(|| paint(WARN, format!("{not_yet} can't run yet"))));
    if good || all > 0 {
        let took = paint::took(began);
        anstream::println!("{}: {}{took}", count(all, "test"), parts.join(", "));
    }
    good && failed + not_yet == 0
}

/// What [`quiet_tests`] found.
pub struct Quiet {
    pub passed: usize,
    /// Each with its file.
    pub failed: Vec<String>,
}

/// Runs all tests of these files and shows nothing. Gives nothing when one of them can't be built.
pub fn quiet_tests(app: &App) -> Option<Quiet> {
    let (typed, _) = app.check_with(Mode::Test, false);
    let typed = typed?;
    let tests = tests_of(app, &typed);
    let (mut passed, mut failed) = (0, vec![]);
    for group in test_groups(&typed, &tests) {
        let mut built = build_to_run(&typed, group).ok()?;
        if built.runs.iter().any(|it| it.func.is_err()) {
            return None;
        }
        for (at, &id) in group.iter().enumerate() {
            let good = match run_one(&built, at, Want::Texts, false).0 {
                Outcome::Gave(results) => built.failed(id, &results).is_none(),
                _ => false,
            };
            if good {
                passed += 1;
            } else {
                let decl = &typed.decls[id];
                failed.push(format!("{} in {}", decl.name, app.files[decl.file].path));
            }
        }
    }
    Some(Quiet { passed, failed })
}

/// Packs consecutive file test slices into small groups (keeping each file's tests together).
pub fn test_groups<'a>(typed: &typed::App, tests: &'a [Id]) -> Vec<&'a [Id]> {
    const MAX_FILES: usize = 8;
    const MAX_TESTS: usize = 16;
    let mut groups = vec![];
    let mut start = 0;
    while start < tests.len() {
        let mut end = start;
        let mut files = 0;
        while end < tests.len() {
            let file = typed.decls[tests[end]].file;
            let mut next = end + 1;
            while next < tests.len() && typed.decls[tests[next]].file == file {
                next += 1;
            }
            if files > 0 && (files >= MAX_FILES || next - start > MAX_TESTS) {
                break;
            }
            end = next;
            files += 1;
        }
        groups.push(&tests[start..end]);
        start = end;
    }
    groups
}

fn show_failed(app: &App, built: &Built, place: Spot, why: &Why, seen: &Seen) {
    let halves = match why {
        Why::Error(message) => {
            return show_at(app, place, &format!("It ended with an error: {message}"));
        }
        Why::Check(halves) => halves,
    };
    for half in halves {
        let was = if half.was { "true" } else { "false" };
        show_at(app, half.place, &format!("This is {was}"));
        if let Looked::Sides(left, right) = &half.looked {
            println!("  Left:  {left}");
            println!("  Right: {right}");
            // Two values that look the same differ only when there is a record in them.
            let place = half.place;
            let code = &app.files[place.file].text[place.span.start..place.span.end];
            if left == right && left.contains('{') && code.contains(" == ") {
                println!(
                    "  These are different records with the same fields. `==` asks if it is the same record"
                );
            }
        }
    }
    paint::put(seen::looked(app, built, seen, halves));
}
