//! What is for any type can need itself with another one, such as `[T]`. When the types only get larger, that never ends. A large app can use
//! one function with thousands of types, so their number alone says nothing.

use crate::made::shown;
use crate::typed::{App, Id, Type};

/// A chain in which the types got larger this often never ends.
const MOST: usize = 8;
/// Types with more parts count as equally large. A chain that gets there in a few steps doesn't end either.
const LARGE: usize = 1000;
/// When each type asks for several larger ones, there are this many before a chain is that long. Then a shorter one is enough.
pub const MANY: usize = 5000;

/// `chain` has the types of one declaration that asked for each other, the newest first. Gives the three smallest of a chain that never
/// ends, the smallest first. `many` says that there are a lot of them already.
pub fn endless<'a>(chain: impl Iterator<Item = &'a [Type]>, many: bool) -> Option<Vec<&'a [Type]>> {
    let mut grown: Vec<&[Type]> = vec![];
    let (mut least, mut largest) = (usize::MAX, 0);
    for types in chain {
        let parts = parts(types);
        largest = largest.max(parts);
        if parts < least {
            least = parts;
            grown.push(types);
        }
    }
    let enough = if many || largest > LARGE { 3 } else { MOST };
    (grown.len() >= enough).then(|| grown.into_iter().rev().take(3).collect())
}

fn parts(types: &[Type]) -> usize {
    let mut parts = 0;
    types.iter().any(|ty| {
        ty.any(&mut |_| {
            parts += 1;
            parts > LARGE
        })
    });
    parts
}

/// Says how the types of `id` grow.
pub fn told(app: &App, id: Id, grown: &[&[Type]]) -> String {
    let decl = &app.decls[id];
    let all = grown.iter().map(|types| {
        let types: Vec<String> = types.iter().map(|ty| shown(app, ty, decl.file)).collect();
        format!("`{}`", types.join(", "))
    });
    let all: Vec<String> = all.collect();
    format!(
        "`{}` needs itself for larger and larger types: for {}",
        decl.name,
        all.join(", then ")
    )
}
