//! `drip run` and `drip test`: builds an app and runs it on this computer.

use crate::app::{App, load};
use crate::count;
use drip_code::Bug;
use drip_compiler::typed::{self, DeclKind, Id};
use drip_compiler::{Built, Error, Line, Spot, Why, build, place, show_place};
use drip_vm::{Failure, Limits, Vm};

/// Enough for a test that works hard for about a second. A script that never ends stops here.
const LIMITS: Limits = Limits {
    steps: 200_000_000,
    depth: 10_000,
    copies: 200_000_000,
    bytes: 1 << 28,
    event: 1 << 20,
};

/// The app with its types, after its mistakes were shown when it has any.
fn checked(app: &App) -> Option<typed::App> {
    let checked = drip_compiler::check(&app.sources());
    let shown = app.shown();
    for error in checked.errors.iter().filter(|error| !error.warning) {
        eprintln!("{}", error.show_in(&shown));
    }
    checked.app
}

fn show_errors(app: &App, errors: &[Error]) {
    let shown = app.shown();
    for error in errors {
        println!("{}", error.show_in(&shown).trim_end());
    }
}

/// Runs a function, and gives its results as the interpreter writes them.
fn call(built: &Built, func: usize) -> Result<Vec<String>, Failure> {
    let mut vm = Vm::new(built.module.clone(), LIMITS);
    let values = vm.run(func, &[])?;
    let types = &built.module.funcs[func].results;
    let both = values.iter().zip(types);
    Ok(both.map(|(&value, &ty)| vm.show(value, ty)).collect())
}

/// How many callers of a bug are shown.
const CALLERS: usize = 8;

/// What went wrong, with its line and those of the callers.
fn show_bug(app: &App, built: &Built, typed: &typed::App, failure: &Failure) {
    let why = match failure.bug {
        Bug::Overflow => "A whole number got too large",
        Bug::DivZero => "Something was divided by zero",
        Bug::Range => "There is no item at this place of a list",
        Bug::NoRecord => "A record that isn't there was changed",
        Bug::Time => "It ran for too long",
        Bug::Memory => "It used too much memory",
        Bug::Depth => "Too many functions called each other",
        Bug::Stop(number) => built.stop(number).unwrap_or("The compiler lost its way"),
    };
    let lines = built.lines(failure.places.iter().map(|it| (it.func, it.at)));
    let Some(first) = lines.first() else {
        return println!("{why}");
    };
    show_at(app, first.place, why);
    let name = |line: &Line| &typed.decls[line.decl].name;
    println!("  in `{}`", name(first));
    let shown = app.shown();
    for line in lines.iter().skip(1).take(CALLERS) {
        let (file, text) = shown[line.place.file];
        let (row, _) = place(text, line.place.span.start);
        println!("  called at {file}:{row} in `{}`", name(line));
    }
    if lines.len() > CALLERS + 1 {
        println!("  ..");
    }
}

fn show_at(app: &App, place: Spot, message: &str) {
    let shown = show_place(&app.shown(), place.file, place.span, message);
    println!("{}", shown.trim_end());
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
    let main = typed.decls.iter().position(|decl| {
        let plain = |it: &typed::Function| it.inputs.is_empty() && it.generics.is_empty();
        decl.file == 0
            && decl.name == "main"
            && matches!(&decl.kind, DeclKind::Fn(function) if plain(function))
    });
    let Some(main) = main else {
        eprintln!("{file} has no `fn main()` without inputs, which is what `drip run` calls");
        return false;
    };
    let mut built = match build(&typed, &[main]) {
        Ok(built) => built,
        Err(errors) => {
            show_errors(app, &errors);
            return false;
        }
    };
    let func = match &built.runs[0].func {
        Ok(func) => *func,
        Err(errors) => {
            show_errors(app, errors);
            return false;
        }
    };
    match call(&built, func).map(|results| built.show(main, &results)) {
        Ok(Ok(value)) => {
            // What gives nothing has nothing to print.
            if !built.module.funcs[func].results.is_empty() {
                println!("{value}");
            }
            true
        }
        Ok(Err(message)) => {
            println!("It failed: {message}");
            false
        }
        Err(failure) => {
            show_bug(app, &built, &typed, &failure);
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
        let mut built = match build(&typed, &tests) {
            Ok(built) => built,
            Err(errors) => {
                show_errors(app, &errors);
                good = false;
                continue;
            }
        };
        for (at, id) in tests.into_iter().enumerate() {
            let name = &typed.decls[id].name;
            let func = match &built.runs[at].func {
                Ok(func) => *func,
                Err(errors) => {
                    not_yet += 1;
                    println!("can't run yet: {name}");
                    show_errors(app, errors);
                    continue;
                }
            };
            let result = call(&built, func).map(|results| built.failed(id, &results));
            if let Ok(None) = result {
                passed += 1;
                println!("passed: {name}");
                continue;
            }
            failed += 1;
            println!("failed: {name}");
            match result {
                Ok(Some((place, why))) => show_failed(app, place, &why),
                Ok(None) => {}
                Err(failure) => show_bug(app, &built, &typed, &failure),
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

fn show_failed(app: &App, place: Spot, why: &Why) {
    match why {
        Why::False => show_at(app, place, "This is false"),
        Why::Error(message) => show_at(app, place, &format!("It ended with an error: {message}")),
        Why::Sides(left, right) => {
            show_at(app, place, "This is false");
            println!("  Left:  {left}");
            println!("  Right: {right}");
        }
    }
}
