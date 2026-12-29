//! The answers that views keep, such as a list that they filtered. The script has each answer in states of the view and looks whether
//! what it came from is still the same. Here is what it read, and when one of those cells changes, the answer goes: the state that says
//! that it's good is set back, and the one that holds it is emptied. That doesn't ask whether the last drawing came to that place: an
//! `if` can have gone the other way, or a bug came before it.
//!
//! A view tells `kept.begin` before it works out an answer and `kept.end` after it, or `kept.used` when it had one.

use super::super::Live;
use super::*;
use drip_code::told::{kept_begin, kept_used};
use drip_code::views::{Draws, Told};

pub(super) const EFFECTS: [&str; 3] = ["kept.begin", "kept.end", "kept.used"];

pub(super) struct Kept {
    /// Its place in the view.
    number: i64,
    /// It comes from an input of the view that the script can't compare.
    pub inputs: bool,
    scope: u64,
    /// The first value of the state that says whether it's good, and what that says.
    says: u32,
    pub good: bool,
    /// The first value of the state that holds it.
    holds: u32,
    pub reads: Vec<Cell>,
}

/// The answers that a run works out.
pub(super) struct Works {
    /// The numbers of [`EFFECTS`].
    effects: [u32; 3],
    /// Those that aren't there yet, one inside the other: their places and whether they come from an input.
    open: Vec<(i64, bool)>,
    done: Vec<(i64, bool, Vec<Cell>)>,
}

impl Works {
    pub fn new(vm: &mut impl Interpreter) -> Works {
        Works {
            effects: EFFECTS.map(|name| vm.name(name)),
            open: Vec::new(),
            done: Vec::new(),
        }
    }

    pub fn begin(&mut self) {
        self.open.clear();
        self.done.clear();
    }

    pub fn are_open(&self) -> bool {
        !self.open.is_empty()
    }
}

impl Views {
    /// Whether the view that draws told something about an answer.
    pub(super) fn told_kept(
        &mut self,
        effect: u32,
        inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>,
    ) -> bool {
        let [begin, end, used] = self.works.effects;
        if ![begin, end, used].contains(&effect) {
            return false;
        }
        const _: () = assert!(kept_begin::NUMBER == kept_used::NUMBER);
        let (mut number, mut from_inputs) = (0, false);
        for input in inputs {
            match input {
                (kept_begin::NUMBER, Told::Int(value)) => number = value,
                (kept_begin::INPUTS, Told::Bool(value)) => from_inputs = value,
                _ => {}
            }
        }
        if effect == begin {
            self.works.open.push((number, from_inputs));
            self.reads.begin_part();
        } else if effect == end {
            if let Some((number, inputs)) = self.works.open.pop() {
                let reads = self.reads.end_part();
                self.works.done.push((number, inputs, reads));
            }
        } else {
            // It counts as if the view had read all that again.
            let done = self.works.done.iter().rfind(|it| it.0 == number);
            let view = self.all.get(self.drawing as usize).and_then(Option::as_ref);
            let kept = view.and_then(|view| view.kept.iter().find(|it| it.number == number));
            let reads = done.map(|it| &it.2).or(kept.map(|it| &it.reads));
            self.reads.again(reads.map_or(&[], |it| it));
        }
        true
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Marks the views that read something that changed, and lets go of the answers that did.
    pub(super) fn mark(&mut self, tree: &mut Tree) {
        let mut lost = Vec::new();
        self.views.mark(&mut lost, tree);
        for (v, at) in lost {
            self.let_go(v, at);
        }
    }

    /// The view has to work it out again. Until then nothing of it stays in memory.
    fn let_go(&mut self, v: u32, at: usize) {
        let kept = &mut self.views.view_mut(v).kept[at];
        kept.good = false;
        let (scope, says, holds) = (kept.scope, kept.says, kept.holds);
        // The interpreter only knows a state while a version has it.
        let is_there = |first| {
            let mut states = self.versions.iter().flat_map(|it| &it.states);
            states.any(|state| state.first == first)
        };
        let (says_there, holds_there) = (is_there(says), is_there(holds));
        if says_there {
            self.vm.set(Cell::State { scope, value: says }, 0);
        }
        if holds_there {
            self.vm.forget(scope, holds);
        }
    }

    /// Those that come from an input that is another one now.
    pub(super) fn let_go_of_inputs(&mut self, v: u32) {
        for at in 0..self.views.view(v).kept.len() {
            let kept = &self.views.view(v).kept[at];
            if kept.inputs && kept.good {
                self.let_go(v, at);
            }
        }
    }

    /// The run came to its end, so its answers are there.
    pub(super) fn keep_answers(&mut self, v: u32) {
        for (number, inputs, reads) in std::mem::take(&mut self.views.works.done) {
            let view = self.views.view_mut(v);
            if let Some(kept) = view.kept.iter_mut().find(|it| it.number == number) {
                (kept.inputs, kept.good, kept.reads) = (inputs, true, reads);
                continue;
            }
            let (start, scope) = (view.start, view.scope);
            let name = self.vm.text(start).trim_start_matches("view ");
            let name = format!("{name} kept {number}");
            // Its type is a part of the name of the other one.
            let holds = format!("{name} answer ");
            let says = self.vm.name(&name);
            let version = &self.versions[0];
            let kind = version.start(start).map_or(0, |it| it.kind);
            let mut states = version.states.iter().filter(|it| it.kind == kind);
            let holds = states.find(|it| self.vm.text(it.name).starts_with(&holds));
            if let (Some(scope), Some(says), Some(holds)) =
                (scope, version.state(kind, says), holds)
            {
                let (says, holds) = (says.first, holds.first);
                self.views.view_mut(v).kept.push(Kept {
                    number,
                    inputs,
                    scope,
                    says,
                    good: true,
                    holds,
                    reads,
                });
            }
        }
    }

    /// In another version the same place can be another answer, or be worked out in another way.
    pub(super) fn lose_kept(&mut self, v: u32) {
        for at in 0..self.views.view(v).kept.len() {
            self.let_go(v, at);
        }
        self.views.view_mut(v).kept.clear();
    }
}
