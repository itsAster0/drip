//! `drip run` and `drip test`: builds an app and runs it on this computer.

use crate::app::{App, load};
use crate::count;
use drip_code::Bug;
use drip_compiler::typed::{self, DeclKind, Id};
use drip_compiler::{Built, Error, Spot, Why, build, show_place};
use drip_vm::{Limits, Vm};

/// Enough for a test that works hard for about a second. A script that never ends stops here.
const LIMITS: Limits = Limits {
    steps: 200_000_000,
    depth: 10_000,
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

/// Runs a function, and gives its value as the interpreter writes it.
fn call(built: &Built, func: usize) -> Result<String, Bug> {
    let mut vm = Vm::new(built.module.clone(), LIMITS);
    let value = vm.run(func, &[])?;
    let ty = built.module.funcs[func].result;
    Ok(value
        .zip(ty)
        .map_or(String::new(), |(value, ty)| vm.show(value, ty)))
}

/// What went wrong, with the line when the interpreter knows it.
fn show_bug(app: &App, built: &Built, bug: Bug) {
    let why = match bug {
        Bug::Overflow => "A whole number got too large",
        Bug::DivZero => "Something was divided by zero",
        Bug::Range => "There is no item at this place of a list",
        Bug::NoRecord => "A record that isn't there was changed",
        Bug::Time => "It ran for too long",
        Bug::Memory => "It used too much memory",
        Bug::Depth => "Too many functions called each other",
        Bug::Stop(number) => match built.stop(number) {
            Some((place, why)) => return show_at(app, place, why),
            None => "The compiler lost its way",
        },
    };
    println!("{why}");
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
    match call(&built, func).map(|text| built.show(main, &text)) {
        Ok(Ok(value)) => {
            // What gives nothing has nothing to print.
            if built.module.funcs[func].result.is_some() {
                println!("{value}");
            }
            true
        }
        Ok(Err(message)) => {
            println!("It failed: {message}");
            false
        }
        Err(bug) => {
            show_bug(app, &built, bug);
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
            let result = call(&built, func).map(|text| built.failed(id, &text));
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
                Err(bug) => show_bug(app, &built, bug),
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
