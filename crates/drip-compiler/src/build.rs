//! From an app without mistakes to a module that the interpreter runs.

use crate::emit;
use crate::error::Error;
use crate::inline::inline;
use crate::ir::{Func, FuncId, Place};
use crate::lower::{Made, OWN_MISTAKE, TOO_LARGE, apply, lower};
use crate::typed::{App, Id};
use drip_code::Checked;
use std::collections::{BTreeSet, HashMap, HashSet};

pub struct Built<'t> {
    pub module: Checked,
    /// One for each declaration that was asked for.
    pub runs: Vec<Run>,
    /// How many calls are gone, because the function was built into its caller.
    pub built_in: usize,
    /// Where each instruction of each function comes from.
    places: Vec<Vec<Place>>,
    pub(crate) made: Made<'t>,
    pub(crate) app: &'t App,
}

pub struct Run {
    pub decl: Id,
    /// Its number in the module, or why it can't run.
    pub func: Result<usize, Vec<Error>>,
}

/// Makes a module from these tests and functions, and from all that they use. One that can't run yet is left out of it. A function
/// for any type can't be asked for, because nothing says which type.
///
/// Gives errors only when there is no module at all.
pub fn build<'t>(app: &'t App, wanted: &[Id]) -> Result<Built<'t>, Vec<Error>> {
    let (mut made, ids) = lower(app, wanted);
    let all = made.reached(&good(&made, &ids));
    let mut funcs: HashMap<FuncId, Func> = HashMap::new();
    for &id in &all {
        let func = match made.applies.get(&id) {
            Some(&at) => {
                let cases = &made.types.functions[at].cases;
                let there: Vec<usize> = (0..cases.len())
                    .filter(|&case| all.contains(&cases[case].0))
                    .collect();
                apply(&mut made.types, at, &there)
            }
            None => made.funcs[id].take().expect("each function is made once"),
        };
        funcs.insert(id, func);
    }
    let mut inlined = inline(&mut funcs, &all, &made.types);

    let mut consts = emit::Consts::default();
    let mut codes: HashMap<FuncId, emit::Code> = HashMap::new();
    let mut left = good(&made, &ids);
    while let Some(id) = left.pop() {
        let Some(func) = funcs.remove(&id) else {
            continue;
        };
        let place = func.place;
        let code = emit::function(func, &made.types, &mut consts).or_else(|| {
            // It may have too many values at once only because of what was built in.
            let before = inlined.before.remove(&id)?;
            emit::function(before, &made.types, &mut consts)
        });
        match code {
            Some(code) => {
                left.extend(code.calls());
                codes.insert(id, code);
            }
            None => made.errors.entry(id).or_default().push(Error {
                code: TOO_LARGE,
                file: place.file,
                span: place.span,
                message: "This has more values at once than a function can hold".into(),
                fix: Some("split it into smaller functions".into()),
                ..Error::default()
            }),
        }
    }

    // A function that is built in everywhere isn't called any more.
    let mut called: BTreeSet<FuncId> = BTreeSet::new();
    let mut left = good(&made, &ids);
    while let Some(id) = left.pop() {
        if called.insert(id) {
            left.extend(codes[&id].calls());
        }
    }
    let mut numbers = HashMap::new();
    let (mut funcs, mut places) = (vec![], vec![]);
    for id in called {
        let code = codes.remove(&id).expect("only a good function is reached");
        numbers.insert(id, funcs.len());
        funcs.push(code.func);
        places.push(code.places);
    }
    let module = emit::module(funcs, &numbers, &made.types, consts);
    let module = drip_code::check(module).map_err(|refused| {
        let place = places
            .get(refused.func)
            .and_then(|places| places.get(refused.at))
            .copied()
            .unwrap_or_default();
        let large = refused.why == "a record has more than 256 fields";
        vec![Error {
            code: if large { TOO_LARGE } else { OWN_MISTAKE },
            file: place.file,
            span: place.span,
            message: if large {
                "A record or an `enum` here has more than 256 values".into()
            } else {
                format!(
                    "The compiler made a module that is refused: {}",
                    refused.why
                )
            },
            ..Error::default()
        }]
    })?;
    let runs = wanted
        .iter()
        .zip(&ids)
        .map(|(&decl, id)| Run {
            decl,
            func: numbers.get(id).copied().ok_or_else(|| made.why_not(*id)),
        })
        .collect();
    Ok(Built {
        module,
        runs,
        built_in: inlined.calls,
        places,
        made,
        app,
    })
}

/// The ones that use nothing with an error.
fn good(made: &Made, ids: &[FuncId]) -> Vec<FuncId> {
    ids.iter()
        .copied()
        .filter(|&id| made.why_not(id).is_empty())
        .collect()
}

impl Built<'_> {
    /// Where an instruction of the module comes from.
    pub fn place(&self, func: usize, at: usize) -> Option<Place> {
        self.places.get(func)?.get(at).copied()
    }

    /// Where the code ended with [`drip_code::Bug::Stop`], and why.
    pub fn stop(&self, number: i32) -> Option<(Place, &'static str)> {
        let stop = self.made.stops.get(usize::try_from(number).ok()?)?;
        Some((stop.place, stop.why))
    }
}

impl Made<'_> {
    /// These functions and all that they use, in the order in which they were asked for.
    fn reached(&self, from: &[FuncId]) -> Vec<FuncId> {
        let mut seen: HashSet<FuncId> = from.iter().copied().collect();
        let mut left = from.to_vec();
        while let Some(id) = left.pop() {
            left.extend(self.uses[id].iter().filter(|&&used| seen.insert(used)));
        }
        let mut all: Vec<FuncId> = seen.into_iter().collect();
        all.sort_unstable();
        all
    }

    fn why_not(&self, id: FuncId) -> Vec<Error> {
        let mut all: Vec<Error> = vec![];
        for id in self.reached(&[id]) {
            for error in self.errors.get(&id).into_iter().flatten() {
                if !all.contains(error) {
                    all.push(error.clone());
                }
            }
        }
        all.sort_by_key(|error| (error.file, error.span.start));
        all
    }
}
