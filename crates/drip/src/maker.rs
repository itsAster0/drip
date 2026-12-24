//! Runs a function that writes the body of another one, while an app is checked.

use super::live::{self, MadeUp, Outcome};
use drip_code::border::Value;
use drip_compiler::{Built, Stopped};
use drip_vm::Limits;

/// Enough for a type with thousands of fields. One that never ends stops after about a tenth of a second.
const LIMITS: Limits = Limits {
    steps: 20_000_000,
    depth: 10_000,
    copies: 20_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// It has nothing but its inputs: an effect isn't answered, and there is no time to wait.
pub fn run(built: &Built, start: &str) -> Result<String, Stopped> {
    let mut time = MadeUp { left: 1 };
    let stopped = |why: String| Err(Stopped { why, place: None });
    match live::run(built.module.clone(), start, LIMITS, &mut time) {
        Outcome::Gave(values) => match values.as_slice() {
            [Value::Text(text)] => Ok(text.clone()),
            _ => stopped("It gave no text".into()),
        },
        Outcome::Bug(failure) => {
            let places: Vec<_> = failure.places.iter().map(|it| (it.func, it.at)).collect();
            // Without its files only the reason is left.
            let why = built.lines(&[]).show(failure.bug, &places);
            Err(Stopped {
                why: why.lines().next().unwrap_or_default().into(),
                place: places.first().and_then(|&(func, at)| built.place(func, at)),
            })
        }
        Outcome::Needs(effect) => stopped(format!("`{effect}` doesn't work in the build")),
        Outcome::Stopped | Outcome::TooLong => stopped("It didn't come to its end".into()),
    }
}
