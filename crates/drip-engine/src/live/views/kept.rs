//! The answers that views keep, such as a list that they filtered. The script has each answer in states of the view and looks whether
//! what it came from is still the same. Here is what it read, and when one of those cells changes, the state that says that the
//! answer is good is set back.
//!
//! A view tells `kept.begin` before it works out an answer and `kept.end` after it, or `kept.used` when it had one.

use super::super::Live;
use super::*;
use drip_code::views::{Draws, Told};

pub(super) const EFFECTS: [&str; 3] = ["kept.begin", "kept.end", "kept.used"];

pub(super) struct Kept {
    /// Its place in the view.
    number: i64,
    /// It comes from an input of the view that the script can't compare.
    pub inputs: bool,
    /// The state that says whether it's good, and what that says.
    pub cell: Cell,
    pub good: bool,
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
        inputs: &mut dyn Iterator<Item = Told<'_>>,
    ) -> bool {
        let [begin, end, used] = self.works.effects;
        let mut number = || match inputs.next() {
            Some(Told::Int(number)) => number,
            _ => 0,
        };
        if effect == begin {
            let number = number();
            let from_inputs = inputs.next() == Some(Told::Bool(true));
            self.works.open.push((number, from_inputs));
            self.reads.begin_part();
        } else if effect == end {
            if let Some((number, inputs)) = self.works.open.pop() {
                let reads = self.reads.end_part();
                self.works.done.push((number, inputs, reads));
            }
        } else if effect == used {
            let number = number();
            // It counts as if the view had read all that again.
            let done = self.works.done.iter().rfind(|it| it.0 == number);
            let view = self.all.get(self.drawing as usize).and_then(Option::as_ref);
            let kept = view.and_then(|view| view.kept.iter().find(|it| it.number == number));
            let reads = done.map(|it| &it.2).or(kept.map(|it| &it.reads));
            self.reads.again(reads.map_or(&[], |it| it));
        } else {
            return false;
        }
        true
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Marks the views that read something that changed, and lets go of the answers that did.
    pub(super) fn mark(&mut self) {
        let mut lost = Vec::new();
        self.views.mark(&mut lost);
        for cell in lost {
            self.set_back(cell);
        }
    }

    pub(super) fn set_back(&mut self, good: Cell) {
        let Cell::State { value, .. } = good else {
            return;
        };
        // The interpreter only knows it while a version has it.
        let mut states = self.versions.iter().flat_map(|it| &it.states);
        if states.any(|state| state.first == value) {
            self.vm.set(good, 0);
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
            let name = self.vm.name(&name);
            let kind = self.versions[0].start(start).map_or(0, |it| it.kind);
            let state = self.versions[0].state(kind, name);
            if let (Some(scope), Some(state)) = (scope, state) {
                let value = state.first;
                self.views.view_mut(v).kept.push(Kept {
                    number,
                    inputs,
                    cell: Cell::State { scope, value },
                    good: true,
                    reads,
                });
            }
        }
    }

    /// In another version the same place can be another answer, or be worked out in another way.
    pub(super) fn lose_kept(&mut self, v: u32) {
        for kept in std::mem::take(&mut self.views.view_mut(v).kept) {
            self.set_back(kept.cell);
        }
    }
}
