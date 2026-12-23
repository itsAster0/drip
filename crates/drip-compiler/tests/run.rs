//! Programs and what they give: from source to a module, through its check, and through the interpreter.

use drip_compiler::{Source, build, check, typed::DeclKind};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 10_000,
    bytes: 1 << 26,
};

/// What `main` gives, as it is written in Drip. An error starts with `error`, a bug with `bug`, and mistakes with their code.
fn run(text: &str) -> String {
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let files = [("main", text)];
    let checked = check(&sources);
    let Some(app) = checked.app else {
        let errors: Vec<String> = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        return errors.join("\n");
    };
    let main = app
        .decls
        .iter()
        .position(|decl| decl.name == "main" && matches!(decl.kind, DeclKind::Fn(_)))
        .expect("the program has a `main`");
    let shown = |errors: &[drip_compiler::Error]| {
        let errors: Vec<String> = errors.iter().map(|it| it.show_in(&files)).collect();
        errors.join("\n")
    };
    let mut built = match build(&app, &[main]) {
        Ok(built) => built,
        Err(errors) => return shown(&errors),
    };
    let func = match &built.runs[0].func {
        Ok(func) => *func,
        Err(errors) => return shown(errors),
    };
    let mut vm = Vm::new(built.module.clone(), LIMITS);
    match vm.run(func, &[]) {
        Err(bug) => format!("bug {bug:?}"),
        Ok(value) => {
            let text = match (value, built.module.funcs[func].result) {
                (Some(value), Some(ty)) => vm.show(value, ty),
                _ => String::new(),
            };
            match built.show(main, &text) {
                Ok(text) => text,
                Err(message) => format!("error {message}"),
            }
        }
    }
}

/// Programs, each after a line `// = ` with what it gives.
#[test]
fn programs() {
    let mut wrong = String::new();
    for program in include_str!("programs.drip").split("\n// = ").skip(1) {
        let (want, text) = program.split_once('\n').unwrap();
        let got = run(text);
        if got != want {
            wrong += &format!("{text}\ngave {got}\nnot  {want}\n\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
