//! Puts in only the shapes that a `saved` of the module needs.

use crate::ir::FuncId;
use crate::lower::shapes::{Shapes, defaults, inside};
use drip_code::{ScopeState, Shape, Was};

/// `func` gives the number of a function in the module.
pub fn used(
    shapes: &Shapes,
    states: &mut [ScopeState],
    was: &mut [Was],
    func: impl Fn(FuncId) -> u32,
) -> Vec<Shape> {
    let older = was.iter().filter_map(|was| was.turn).map(|it| it.shape);
    let roots = states.iter().filter_map(|state| state.saved).chain(older);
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
