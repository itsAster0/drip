//! Leaves out what is known already: a sum of two numbers in the source, a test with a known answer, a field of a record that was just
//! made, and what nobody reads.
//!
//! A bug is a part of what a program does. So a step that can be one stays, unless its numbers show that it isn't.

use super::*;
use crate::improve::{Improvement, is_on};
use drip_code::Op;

/// How often one function is looked through. Almost all are done after two or three.
const ROUNDS: usize = 32;

pub fn simplify(func: &mut Func, texts: &mut Texts) {
    // Only made again after something that lets a block go elsewhere.
    let mut flow = Flow::new(func);
    for _ in 0..ROUNDS {
        let mut again = false;
        if is_on(Improvement::Fold) {
            let (any, moved) = fold(func, &flow, texts);
            again |= any;
            if moved {
                flow = Flow::new(func);
            }
        }
        again |= super::twice::twice(func, &flow);
        if is_on(Improvement::Branch) {
            for part in [shorten, join, super::known::known] {
                if part(func, &flow) {
                    again = true;
                    flow = Flow::new(func);
                }
            }
        }
        again |= drop_params(func, &flow);
        again |= drop_unread(func, &flow);
        if !again {
            break;
        }
    }
}

/// Works out what can be worked out now. Says whether there was something, and whether a block goes elsewhere now.
fn fold(func: &mut Func, flow: &Flow, texts: &mut Texts) -> (bool, bool) {
    let mut same = Same::new(func);
    let apart = apart(func, flow);
    let (mut any, mut moved) = (false, false);
    for &block in &flow.order {
        for at in 0..func.blocks[block.at()].steps.len() {
            let id = func.blocks[block.at()].steps[at];
            let list = func.steps[id.at()].from;
            func.rename_list(list, &mut same);
            let Some(out) = func.steps[id.at()].out() else {
                continue;
            };
            if let Some(v) = known(func, texts, &apart, id, out) {
                same.set(out, v);
                any = true;
            }
        }
        let mut end = func.blocks[block.at()].end;
        end.reads().for_each(|v| *v = same.find(*v));
        if is_on(Improvement::Branch)
            && let Some(new) = known_end(func, flow, block, end)
        {
            end = new;
            (any, moved) = (true, true);
        }
        func.blocks[block.at()].end = end;
    }
    func.rename(&mut same);
    (any, moved)
}

/// The records that are made here and only looked into. So nobody else can change one.
fn apart(func: &Func, flow: &Flow) -> Vec<bool> {
    let mut apart = vec![true; func.values.len()];
    for &block in &flow.order {
        func.each_read(block, |v| {
            if !matches!(func.def(v), Def::Step(_)) {
                apart[v.at()] = false;
            }
        });
        let mut end = func.blocks[block.at()].end;
        end.reads().for_each(|v| apart[v.at()] = false);
        if let End::Give(all) = end {
            func.list(all).iter().for_each(|v| apart[v.at()] = false);
        }
        for (edge, _) in end.edges() {
            func.with(edge).iter().for_each(|v| apart[v.at()] = false);
        }
        for &step in &func.blocks[block.at()].steps {
            if !matches!(func.steps[step.at()].what, What::Get(_)) {
                func.from(step).iter().for_each(|v| apart[v.at()] = false);
            }
        }
    }
    apart
}

/// A value that is the same as what this step makes.
fn known(func: &mut Func, texts: &mut Texts, apart: &[bool], step: S, out: V) -> Option<V> {
    let ty = func.ty(out);
    let from = func.from(step);
    let (a, b) = (from.first().copied()?, from.get(1).copied());
    let what = func.steps[step.at()].what;
    if let What::Get(at) = what {
        let made = func.made(a)?;
        let apart = made.what == What::New && apart[a.at()];
        return apart.then(|| func.list(made.from)[usize::from(at)]);
    }
    let What::Do(op) = what else {
        return None;
    };
    let (x, y) = (func.as_const(a), b.and_then(|b| func.as_const(b)));
    let num = |of: f64| Some(Const::Num(of.to_bits()));
    let of = match (op, x, y) {
        (Op::Not, Some(Const::Bool(x)), _) => Some(Const::Bool(!x)),
        (Op::Not, ..) => {
            let made = func.made(a)?;
            return (made.what == What::Do(Op::Not)).then(|| func.list(made.from)[0]);
        }
        (Op::AddI, Some(Const::Int(x)), Some(Const::Int(y))) => x.checked_add(y).map(Const::Int),
        (Op::SubI, Some(Const::Int(x)), Some(Const::Int(y))) => x.checked_sub(y).map(Const::Int),
        (Op::MulI, Some(Const::Int(x)), Some(Const::Int(y))) => x.checked_mul(y).map(Const::Int),
        (Op::AddI | Op::SubI, _, Some(Const::Int(0))) | (Op::MulI, _, Some(Const::Int(1))) => {
            return Some(a);
        }
        (Op::AddI, Some(Const::Int(0)), _) | (Op::MulI, Some(Const::Int(1)), _) => return b,
        (Op::EqI, Some(x), Some(y)) => Some(Const::Bool(x == y)),
        (Op::EqI, ..) if Some(a) == b => Some(Const::Bool(true)),
        (Op::LtI, Some(Const::Int(x)), Some(Const::Int(y))) => Some(Const::Bool(x < y)),
        (Op::LeI, Some(Const::Int(x)), Some(Const::Int(y))) => Some(Const::Bool(x <= y)),
        (Op::ToNum, Some(Const::Int(x)), _) => num(x as f64),
        (_, Some(Const::Num(x)), Some(Const::Num(y))) => {
            let (x, y) = (f64::from_bits(x), f64::from_bits(y));
            match op {
                Op::AddN => num(x + y),
                Op::SubN => num(x - y),
                Op::MulN => num(x * y),
                Op::DivN => num(x / y),
                Op::EqN => Some(Const::Bool(x == y)),
                Op::LtN => Some(Const::Bool(x < y)),
                Op::LeN => Some(Const::Bool(x <= y)),
                _ => None,
            }
        }
        (Op::EqT, Some(Const::Text(x)), Some(Const::Text(y))) => Some(Const::Bool(x == y)),
        (Op::Join, Some(Const::Text(x)), Some(Const::Text(y))) => {
            let both = [texts.get(x), texts.get(y)].concat();
            Some(Const::Text(texts.add(&both)))
        }
        (Op::Join, Some(Const::Text(x)), _) if texts.get(x).is_empty() => return b,
        (Op::Join, _, Some(Const::Text(y))) if texts.get(y).is_empty() => return Some(a),
        (Op::LenL | Op::LenM, Some(Const::Zero), _) => Some(Const::Int(0)),
        _ => None,
    };
    Some(func.constant(ty, of?))
}

/// Where a block goes for sure, or the same end in a shorter way.
fn known_end(func: &mut Func, flow: &Flow, block: B, end: End) -> Option<End> {
    match end {
        End::If { yes, no, .. } if yes.to == no.to && func.with(yes) == func.with(no) => {
            Some(End::Jump(yes))
        }
        End::If { test, yes, no } => {
            if let Some(Const::Bool(is)) = func.as_const(test) {
                return Some(End::Jump(if is { yes } else { no }));
            }
            if let Some(made) = func.made(test)
                && made.what == What::Do(Op::Not)
            {
                return Some(End::If {
                    test: func.list(made.from)[0],
                    yes: no,
                    no: yes,
                });
            }
            let is = asked(func, flow, block, test)?;
            Some(End::Jump(if is { yes } else { no }))
        }
        End::Nil { of, there, missing } => {
            if func.as_const(of) == Some(Const::Zero) {
                return Some(End::Jump(missing));
            }
            let made = func.made(of)?;
            if made.what != What::Do(Op::Some) {
                return None;
            }
            let mut with = vec![func.list(made.from)[0]];
            with.extend(func.with(there));
            Some(End::Jump(Edge {
                to: there.to,
                with: func.add_list(&with),
            }))
        }
        End::Find { of, missing, .. } if func.as_const(of) == Some(Const::Zero) => {
            Some(End::Jump(missing))
        }
        End::Each { of, done, .. } if func.as_const(of) == Some(Const::Zero) => {
            Some(End::Jump(done))
        }
        _ => None,
    }
}

/// What a test gave that a block before this one asked too, when there is only one way from there to here.
fn asked(func: &Func, flow: &Flow, block: B, test: V) -> Option<bool> {
    let mut now = block;
    for _ in 0..8 {
        let before = flow.only_before(now)?;
        if let End::If {
            test: other,
            yes,
            no,
        } = func.blocks[before.at()].end
            && other == test
            && yes.to != no.to
        {
            return Some(yes.to == now);
        }
        now = before;
    }
    None
}

/// Lets nothing go to a block that only goes on, and puts blocks together that always follow each other.
fn shorten(func: &mut Func, flow: &Flow) -> bool {
    // Whether the values that a block takes are read anywhere else.
    let mut own = vec![true; func.blocks.len()];
    for &block in &flow.order {
        func.each_read(block, |v| {
            if let Def::Param(of) = func.def(v)
                && of != block
            {
                own[of.at()] = false;
            }
        });
    }
    let mut any = false;
    // Only goes on, without steps, and isn't the start of a loop. Then whoever goes there can do the same.
    let passes: Vec<bool> = (0..func.blocks.len() as u32)
        .map(|at| {
            let block = &func.blocks[at as usize];
            let ends = matches!(block.end, End::Jump(_) | End::If { .. });
            let ok = block.steps.is_empty() && ends && own[at as usize];
            ok && flow.is_reached(B(at)) && at > 0 && !flow.is_again(B(at))
        })
        .collect();
    for &block in &flow.order {
        for place in 0..2 {
            // One that goes on to another such one is done in the next round.
            let end = func.blocks[block.at()].end;
            let Some((edge, given)) = end.edges().nth(place) else {
                continue;
            };
            if given > 0 || !passes[edge.to.at()] || edge.to == block {
                continue;
            }
            let params = func.blocks[edge.to.at()].params.clone();
            let with = func.with(edge).to_vec();
            let put = |v: V| {
                params
                    .iter()
                    .position(|&it| it == v)
                    .map_or(v, |at| with[at])
            };
            let next = func.blocks[edge.to.at()].end;
            let where_from = func.blocks[edge.to.at()].place;
            let go = |func: &mut Func, to: Edge| {
                let with: Vec<V> = func.with(to).iter().map(|&v| put(v)).collect();
                Edge {
                    to: to.to,
                    with: func.add_list(&with),
                }
            };
            match (end, next) {
                (End::Jump(_), End::Jump(to)) => {
                    func.blocks[block.at()].end = End::Jump(go(func, to));
                }
                (End::Jump(_), End::If { test, yes, no }) => {
                    let (yes, no) = (go(func, yes), go(func, no));
                    let test = put(test);
                    let block = &mut func.blocks[block.at()];
                    (block.end, block.place) = (End::If { test, yes, no }, where_from);
                }
                // With values, there would have to be a block in between again. And only a jump of its own goes back to the start of a loop.
                (_, End::Jump(to))
                    if to.with.len() == 0 && flow.place[to.to.at()] > flow.place[edge.to.at()] =>
                {
                    let mut end = end;
                    if let Some(edge) = end.edges_mut().nth(place) {
                        *edge = to;
                    }
                    func.blocks[block.at()].end = end;
                }
                (End::If { .. }, End::If { test, yes, no })
                    if let Some(Const::Bool(is)) = func.as_const(put(test)) =>
                {
                    let to = go(func, if is { yes } else { no });
                    let mut end = end;
                    if let Some(edge) = end.edges_mut().nth(place) {
                        *edge = to;
                    }
                    func.blocks[block.at()].end = end;
                }
                _ => continue,
            }
            any = true;
        }
    }
    any
}

/// Puts a block at the end of the only one that goes there.
fn join(func: &mut Func, flow: &Flow) -> bool {
    let mut same = Same::new(func);
    let mut any = false;
    let mut gone = vec![false; func.blocks.len()];
    for &first in &flow.order {
        if gone[first.at()] {
            continue;
        }
        while let End::Jump(edge) = func.blocks[first.at()].end
            && flow.only_before(edge.to).is_some()
            && edge.to != first
        {
            let with = func.with(edge).to_vec();
            let next = &mut func.blocks[edge.to.at()];
            let params = std::mem::take(&mut next.params);
            let steps = std::mem::take(&mut next.steps);
            let (end, place) = (std::mem::replace(&mut next.end, GONE), next.place);
            for (param, v) in params.into_iter().zip(with) {
                same.set(param, v);
            }
            gone[edge.to.at()] = true;
            let block = &mut func.blocks[first.at()];
            block.steps.extend(steps);
            (block.end, block.place) = (end, place);
            any = true;
        }
    }
    if any {
        func.rename(&mut same);
    }
    any
}

/// Takes away what blocks take, where that is the same value on every way, or where nobody reads it.
pub(super) fn drop_params(func: &mut Func, flow: &Flow) -> bool {
    let mut same = Same::new(func);
    let read = read(func, flow);
    // By the block and the place among its values.
    let mut gone: Vec<Vec<bool>> = func
        .blocks
        .iter()
        .map(|block| vec![false; block.params.len()])
        .collect();
    // How many of its values come from the end of the block before, on some way.
    let mut given = vec![0; func.blocks.len()];
    for &block in &flow.order {
        for (edge, own) in func.blocks[block.at()].end.edges() {
            given[edge.to.at()] = own.max(given[edge.to.at()]);
        }
    }
    let mut any = false;
    let mut again = true;
    while again {
        again = false;
        for &block in &flow.order {
            for at in given[block.at()]..func.blocks[block.at()].params.len() {
                if gone[block.at()][at] {
                    continue;
                }
                let param = func.blocks[block.at()].params[at];
                let mut one = None;
                let mut before = flow.before[block.at()].clone();
                before.dedup();
                let differ = before.iter().any(|before| {
                    let edges = func.blocks[before.at()].end.edges();
                    let mut edges = edges.filter(|(edge, _)| edge.to == block);
                    edges.any(|(edge, own)| {
                        let v = same.find(func.with(edge)[at - own]);
                        v != param && one.replace(v).is_some_and(|other| other != v)
                    })
                });
                if let (false, Some(v)) = (differ, one) {
                    same.set(param, v);
                } else if read[param.at()] {
                    continue;
                }
                gone[block.at()][at] = true;
                again = true;
            }
        }
        any |= again;
    }
    if !any {
        return false;
    }
    for &block in &flow.order {
        let mut end = func.blocks[block.at()].end;
        let owns: Vec<usize> = end.edges().map(|(_, own)| own).collect();
        for (edge, own) in end.edges_mut().zip(owns) {
            let gone = &gone[edge.to.at()][own..];
            if gone.contains(&true) {
                let with = func.with(*edge).iter().zip(gone);
                let with: Vec<V> = with.filter(|(_, gone)| !**gone).map(|(v, _)| *v).collect();
                edge.with = func.add_list(&with);
            }
        }
        func.blocks[block.at()].end = end;
    }
    for (block, gone) in func.blocks.iter_mut().zip(gone) {
        let mut gone = gone.into_iter();
        block.params.retain(|_| gone.next() == Some(false));
    }
    func.rename(&mut same);
    true
}

/// The values that something needs which can be noticed. A value that only goes around in a loop isn't one.
fn read(func: &Func, flow: &Flow) -> Vec<bool> {
    let mut read = vec![false; func.values.len()];
    let mut left = vec![];
    for &block in &flow.order {
        for &step in &func.blocks[block.at()].steps {
            if !func.steps[step.at()].what.is_pure() {
                left.extend(func.from(step));
            }
        }
        let mut end = func.blocks[block.at()].end;
        left.extend(end.reads().map(|v| *v));
        if let End::Give(all) = end {
            left.extend(func.list(all));
        }
    }
    while let Some(v) = left.pop() {
        if std::mem::replace(&mut read[v.at()], true) {
            continue;
        }
        match func.def(v) {
            Def::Step(step) => left.extend(func.from(step)),
            Def::Param(block) => {
                let params = &func.blocks[block.at()].params;
                let at = params.iter().position(|&it| it == v);
                let at = at.expect("a block has what it takes");
                for before in &flow.before[block.at()] {
                    for (edge, own) in func.blocks[before.at()].end.edges() {
                        if edge.to == block && at >= own {
                            left.push(func.with(edge)[at - own]);
                        }
                    }
                }
            }
            Def::Input | Def::Const(_) => {}
        }
    }
    read
}

/// Takes out the steps whose value nobody needs.
fn drop_unread(func: &mut Func, flow: &Flow) -> bool {
    let read = read(func, flow);
    let mut any = false;
    for at in 0..func.blocks.len() {
        if !flow.is_reached(B(at as u32)) {
            // Nothing in it counts any more.
            let block = &mut func.blocks[at];
            (block.params, block.steps, block.end) = (vec![], vec![], GONE);
            continue;
        }
        let steps = &func.steps;
        func.blocks[at].steps.retain(|step| {
            let step = &steps[step.at()];
            let stays = !step.what.is_pure() || step.outs().any(|v| read[v.at()]);
            any |= !stays;
            stays
        });
    }
    any
}
