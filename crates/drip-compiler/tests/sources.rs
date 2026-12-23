//! Sources: what they do in a test without a screen, and how they get old while one shows them.

use drip_compiler::typed::DeclKind;
use drip_compiler::{Source, Why, build_to_run, check};
use drip_vm::Limits;
use live::Outcome;

#[path = "../../drip/src/live.rs"]
mod live;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[test]
fn everything_passes() {
    let text = include_str!("sources.drip");
    let sources = [Source {
        name: "main",
        text,
        plugin: false,
    }];
    let checked = check(&sources);
    let files = [("main", text)];
    let own = |it: &&drip_compiler::Error| it.file < files.len();
    assert!(
        checked.errors.iter().all(|it| own(&it)),
        "{:?}",
        checked.errors
    );
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
    let tests: Vec<usize> = (0..app.decls.len())
        .filter(|&id| matches!(app.decls[id].kind, DeclKind::Test(_)))
        .collect();
    assert!(tests.len() > 15);
    let mut built = build_to_run(&app, &tests).unwrap_or_else(|errors| panic!("{errors:?}"));
    let mut wrong = vec![];
    for (at, id) in tests.into_iter().enumerate() {
        let name = &app.decls[id].name;
        if let Err(errors) = &built.runs[at].func {
            wrong.push(format!("{name}: {errors:?}"));
            continue;
        }
        let start = built.runs[at].start.clone();
        match live::run(
            built.module.clone(),
            &start,
            LIMITS,
            &mut live::MadeUp { left: 100_000 },
        ) {
            Outcome::Gave(results) => {
                if let Some((place, why)) = built.failed(id, &results) {
                    let line = text[..place.span.start].lines().count();
                    let why = match why {
                        Why::False => "false".into(),
                        Why::Error(error) => error,
                        Why::Sides(left, right) => format!("{left}, not {right}"),
                    };
                    wrong.push(format!("{name}: line {line}: {why}"));
                }
            }
            Outcome::Bug(failure) => wrong.push(format!("{name}: {:?}", failure.bug)),
            Outcome::Needs(effect) => wrong.push(format!("{name}: needs {effect}")),
            _ => wrong.push(format!("{name}: stopped")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
