//! `drip run` and `drip test`: builds an app and runs it on this computer.

use crate::app::{App, load};
use crate::count;
use crate::live::{self, MadeUp, Outcome, Time};
use crate::native::{can, unanswered};
use crate::seen;
use drip_code::Bug;
use drip_compiler::typed::{self, DeclKind, Id};
use drip_compiler::{Built, Error, Lines, Looked, Spot, Why, build_for, build_to_run, show_place};
use drip_engine::window::Seen;
use drip_vm::{Failure, Limits};
use std::path::Path;
use std::time::{Duration, SystemTime};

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
    let (typed, errors) = app.check();
    for error in errors.iter().filter(|error| !error.warning) {
        eprintln!("{}", error.show_in(&app.shown_for(error)));
    }
    typed
}

fn show_errors(app: &App, errors: &[Error]) {
    let shown = app.shown();
    for error in errors {
        println!("{}", error.show_in(&shown).trim_end());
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
    print!("{}", built.lines(&app.shown()).show(failure.bug, &places));
}

/// `drip bug <file of lines> <report>`: the line of a bug on a phone.
pub fn bug(file: &str, report: &str) -> bool {
    let lines = match std::fs::read(file) {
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
    print!("{text}");
    true
}

/// Why a run ended without results and without a bug.
fn why_not(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Needs(effect) => format!("`{effect}` works only on a phone"),
        Outcome::TooLong => format!("It waited {PAUSES} times and still didn't end"),
        _ => "An `else undo` stopped it, or its scope closed. Write `event { }` around the call, as for a tap"
            .into(),
    }
}

fn show_at(app: &App, place: Spot, message: &str) {
    let shown = show_place(&app.shown(), place.file, place.span, message);
    println!("{}", shown.trim_end());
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

/// `drip build app.drip out/app`: the module that a phone runs, for trying the app. Next to it is a file for `drip bug`, which stays on
/// this computer because the sources are in it.
pub fn build(file: &String, to: &str) -> bool {
    let (apps, problems) = load(&[file]);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let Some(app) = apps.first().filter(|_| problems.is_empty()) else {
        return false;
    };
    let Some(typed) = checked(app) else {
        return false;
    };
    let main = match main_of(app, &typed) {
        Ok(main) => main,
        Err(why) => {
            eprintln!("{why}");
            return false;
        }
    };
    let has = |of, part| can(&typed, of, part);
    let built = match build_for(&typed, &[main], &has) {
        Ok(built) => built,
        Err(errors) => {
            show_errors(app, &errors);
            return false;
        }
    };
    let nobody = unanswered(app, &typed, &built);
    nobody.iter().for_each(|it| eprintln!("{it}"));
    let mut good = nobody.is_empty();
    for run in &built.runs {
        if let Err(errors) = &run.func {
            show_errors(app, errors);
            good = false;
        }
    }
    if !good {
        return false;
    }
    let module = drip_code::encode(&built.module);
    let lines = built.lines(&app.shown()).encode();
    let to = Path::new(to);
    let folder = to.parent().unwrap_or(Path::new(""));
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(to, &module))
        .and_then(|()| std::fs::write(to.with_added_extension("lines"), lines));
    match &written {
        Ok(()) => println!("{}: {}", to.display(), count(module.len(), "byte")),
        Err(error) => eprintln!("{}: {error}", to.display()),
    }
    written.is_ok()
}

/// `drip run app.drip`: calls its `main` and prints what that gives.
pub fn run(file: &String) -> bool {
    let (apps, problems) = load(&[file]);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let Some(app) = apps.first().filter(|_| problems.is_empty()) else {
        return false;
    };
    let Some(typed) = checked(app) else {
        return false;
    };
    let main = match main_of(app, &typed) {
        Ok(main) => main,
        Err(why) => {
            eprintln!("{why}");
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
    let results = match live::run(built.module.clone(), &start, LIMITS, &mut Real) {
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

/// `drip test app.drip`: runs the tests of these files, each one on its own.
pub fn test(files: &[&String]) -> bool {
    let (apps, problems) = load(files);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let mut good = problems.is_empty();
    let (mut passed, mut failed, mut not_yet) = (0, 0, 0);
    for app in &apps {
        let Some(typed) = checked(app) else {
            good = false;
            continue;
        };
        let tests: Vec<Id> = (0..typed.decls.len())
            .filter(|&id| {
                let decl = &typed.decls[id];
                decl.file < app.given && matches!(decl.kind, DeclKind::Test(_))
            })
            .collect();
        let mut built = match build_to_run(&typed, &tests) {
            Ok(built) => built,
            Err(errors) => {
                show_errors(app, &errors);
                good = false;
                continue;
            }
        };
        for (at, id) in tests.into_iter().enumerate() {
            let name = &typed.decls[id].name;
            if let Err(errors) = &built.runs[at].func {
                not_yet += 1;
                println!("can't run yet: {name}");
                show_errors(app, errors);
                continue;
            }
            let mut time = MadeUp { left: PAUSES };
            let start = &built.runs[at].start;
            let mut seen = Seen::default();
            let earlier = &built.runs[at].earlier;
            let module = &built.module;
            let outcome = live::run_test(module, earlier, start, LIMITS, &mut time, &mut seen);
            let wrong = match &outcome {
                Outcome::Gave(results) => built.failed(id, results),
                _ => None,
            };
            if wrong.is_none() && matches!(outcome, Outcome::Gave(_)) {
                passed += 1;
                println!("passed: {name}");
                continue;
            }
            failed += 1;
            println!("failed: {name}");
            match (outcome, wrong) {
                (_, Some((place, why))) => show_failed(app, &built, place, &why, &seen),
                (Outcome::Bug(failure), _) => {
                    show_bug(app, &built, &failure);
                    if matches!(failure.bug, Bug::Stop(_)) {
                        print!("{}", seen::missed(app, &built, &seen));
                    }
                }
                (outcome, _) => println!("{}", why_not(&outcome)),
            }
        }
    }
    let mut parts = vec![format!("{passed} passed")];
    parts.extend((failed > 0).then(|| format!("{failed} failed")));
    parts.extend((not_yet > 0).then(|| format!("{not_yet} can't run yet")));
    let all = passed + failed + not_yet;
    if good || all > 0 {
        println!("{}: {}", count(all, "test"), parts.join(", "));
    }
    good && failed + not_yet == 0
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
    print!("{}", seen::looked(app, built, seen, halves));
}
