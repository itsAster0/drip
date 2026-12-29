//! Puts in only the shapes that a `saved` or exported function of the module needs.

use crate::ir::FuncId;
use crate::lower::shapes::{Shapes, defaults, inside};
use drip_code::{Exported, ScopeState, Shape, Was};

/// `func` gives the number of a function in the module.
pub fn used(
    shapes: &Shapes,
    states: &mut [ScopeState],
    was: &mut [Was],
    exports: &mut [Exported],
    func: impl Fn(FuncId) -> u32,
) -> Vec<Shape> {
    let older = was.iter().filter_map(|was| was.turn).map(|it| it.shape);
    let exported = exports.iter().flat_map(|exp| {
        exp.inputs
            .iter()
            .map(|(_, s)| *s)
            .chain(exp.result)
            .chain(exp.error)
    });
    let roots = states
        .iter()
        .filter_map(|state| state.saved)
        .chain(older)
        .chain(exported);
    let mut used: Vec<u16> = roots.flat_map(|root| shapes.reached(root)).collect();
    used.sort_unstable();
    used.dedup();
    let new = |old: u16| {
        used.binary_search(&old)
            .expect("each that is used is there") as u16
    };
    for state in states {
        state.saved = state.saved.map(new);
    }
    for turn in was.iter_mut().filter_map(|was| was.turn.as_mut()) {
        turn.shape = new(turn.shape);
    }
    for exp in exports {
        for (_, shape) in &mut exp.inputs {
            *shape = new(*shape);
        }
        exp.result = exp.result.map(new);
        exp.error = exp.error.map(new);
    }
    let all = used.iter().map(|&old| {
        let mut shape = shapes.all[usize::from(old)].clone();
        for of in inside(&mut shape.is) {
            *of = new(*of);
        }
        for default in defaults(&mut shape.is) {
            *default = func(*default as FuncId);
        }
        shape
    });
    all.collect()
}
