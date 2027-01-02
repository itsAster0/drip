//! `always { }` and `wait(until: ..)`, by the rules of docs/live.md.
//!
//! A function that comes to its end runs its own blocks, last one first, and tells that each is over. So here are only the blocks of
//! functions that still run. When their task ends in any other way, the engine runs them.

use super::{APP, End, Here, Job, Live, Out, Outside, Rest, Task, Wait};
use crate::live::Interpreter;
use drip_code::views::{Draws, Held};

/// An `always` begins, with its block.
pub(super) const BEGINS: &str = "always.begins";
/// The function came to its end, and runs the block itself now.
pub(super) const ENDS: &str = "always.ends";
/// Waits until something changed. It says whether the condition was looked at for the first time.
pub(super) const UNTIL: &str = "wait.until";
/// The start that runs a block.
const RUN: &str = "call () -> nil";

/// The block of a function that hasn't ended.
struct Block {
    task: u64,
    run: Held,
}

/// The same after its task ended, with what is needed of that.
struct Left {
    run: Held,
    version: u64,
    scope: u64,
    screen: u64,
    view: u32,
    until: u64,
    outers: Vec<u64>,
    quiet: bool,
}

#[derive(Default)]
pub(super) struct Blocks {
    /// In the order in which they began.
    all: Vec<Block>,
    /// What the running task told since its last pause: how many of its blocks are over, and then those that began and aren't.
    over: usize,
    new: Vec<Held>,
    /// Those that have to run now, in this order.
    left: Vec<Left>,
}

impl Blocks {
    pub(super) fn begins(&mut self, run: Held) {
        self.new.push(run);
    }

    pub(super) fn ends(&mut self) {
        // One that began since the last pause leaves no trace.
        if self.new.pop().is_none() {
            self.over += 1;
        }
    }

    /// As for all that was told: after a bug, a block that ended is there again, because what it did was taken back.
    pub(super) fn forget_told(&mut self) {
        self.over = 0;
        self.new.clear();
    }

    /// The running task pauses or ends, so what it told counts.
    pub(super) fn counts(&mut self, task: u64) {
        for _ in 0..std::mem::take(&mut self.over) {
            self.take_last(|it| it == task);
        }
        let new = self.new.drain(..).map(|run| Block { task, run });
        self.all.extend(new);
    }

    fn take_last(&mut self, is: impl Fn(u64) -> bool) -> Option<Held> {
        let at = self.all.iter().rposition(|it| is(it.task))?;
        Some(self.all.remove(at).run)
    }

    pub(super) fn has_left(&self) -> bool {
        !self.left.is_empty()
    }

    pub(super) fn each_held(&self, each: &mut dyn FnMut(Held)) {
        let all = self.all.iter().map(|it| it.run);
        let left = self.left.iter().map(|it| it.run);
        (all.chain(left).chain(self.new.iter().copied())).for_each(each);
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// The task is over. The blocks that its functions didn't come to run next, unless the event was taken back: then they did already.
    pub(super) fn keep_always(&mut self, task: &Task, end: End) {
        let blocks = &mut self.views.always;
        while let Some(run) = blocks.take_last(|it| it == task.number) {
            if matches!(end, End::Bug | End::Stopped) {
                blocks.left.push(Left {
                    run,
                    version: task.version,
                    scope: task.scope,
                    screen: task.screen,
                    view: task.view,
                    until: task.until,
                    outers: task.outers.clone(),
                    quiet: task.quiet,
                });
            }
        }
    }

    /// Runs the blocks of tasks that had a bug or were stopped, each like an event of its own. What one of a part changes belongs to the
    /// task around it, as all else that the part did.
    pub(super) fn end_stopped(&mut self, out: &mut impl Outside) {
        while !self.views.always.left.is_empty() {
            let it = self.views.always.left.remove(0);
            let start = self.vm.name(RUN);
            let mut task = self.task(Job::Always, it.version, it.scope, start);
            let number = task.number;
            if !(self.vm).begin_held(number, it.version, start, APP, &[it.run], vec![]) {
                out.say(Out::Refused);
                continue;
            }
            task.screen = it.screen;
            task.view = it.view;
            task.until = it.until;
            task.outers = it.outers;
            out.say(Out::Began {
                task: number,
                version: it.version,
            });
            let end = match self.run(out, &mut task).0 {
                Rest::Done => End::Done,
                Rest::Bug => End::Bug,
                // The build lets no block wait.
                _ => End::Stopped,
            };
            if end == End::Bug {
                self.views.forget_told();
                self.back(&mut task, 0);
            } else if self.notes.has(task.notes, task.part) && !it.quiet {
                self.changed = true;
            }
            self.pass_on(out, &task);
            let place = |&outer: &u64| self.tasks.iter().position(|t| t.number == outer);
            match task.outers.iter().find_map(place) {
                Some(at) => {
                    let to = &mut self.tasks[at];
                    (self.notes).give(task.notes, &mut to.notes, to.number, to.part - 1);
                }
                None => self.notes.settle(task.notes),
            }
            out.say(Out::Ended { task: number, end });
            self.vm.free(number);
        }
    }

    /// The event of the running task is about to be taken back. Its blocks run before that, as a part of this task. So they see what their
    /// functions left, and what they change is taken back too. What they tell stays.
    pub(super) fn end_undone(&mut self, out: &mut impl Outside, task: &mut Task) {
        let event = task.event();
        let mut of = vec![task.number];
        of.extend((self.tasks.iter().filter(|t| t.event() == event)).map(|t| t.number));
        while let Some(run) = self.views.always.take_last(|it| of.contains(&it)) {
            let (number, start) = (self.number(), self.vm.name(RUN));
            if !(self.vm).begin_held(number, task.version, start, APP, &[run], vec![]) {
                out.say(Out::Refused);
                continue;
            }
            out.say(Out::Began {
                task: number,
                version: task.version,
            });
            let told = (self.views.told.len(), self.views.to_plugins.len());
            let mut used = 0;
            let mut here = Here {
                scopes: &self.scopes,
                notes: &mut self.notes,
                store: &mut self.store,
                views: &mut self.views,
                sources: Some(&mut self.sources),
                stashed: &[],
                task: Some(task),
                lines: self.lines,
                host: &mut self.host,
                out: Some(out),
            };
            let end = match self.vm.run(number, &mut used, &mut here) {
                Rest::Done => End::Done,
                Rest::Bug => End::Bug,
                _ => End::Stopped,
            };
            self.views.always.forget_told();
            if end != End::Done {
                self.views.told.cut(told.0);
                self.views.to_plugins.truncate(told.1);
            }
            out.say(Out::Ended { task: number, end });
            self.vm.free(number);
        }
    }

    /// The condition of a `wait(until: ..)` isn't true. `seen` is how much had changed when it was looked at.
    pub(super) fn wait_until(&mut self, out: &mut impl Outside, mut task: Task, seen: u64) {
        let first = matches!(
            self.vm.asked(task.number).first(),
            Some(drip_code::border::Value::Bool(true))
        );
        let since = match task.looks.take() {
            // Only looking costs its event nothing, or many that wait for the same would use up each other's steps.
            Some((since, used)) if !first => {
                *self.used(&mut task) = used;
                since
            }
            _ => self.number(),
        };
        self.pause(out, task, Wait::Until { since, seen });
    }

    /// Priority for waking a task at `wait(until: ..)`:
    /// `0` = non-source tasks, actively viewed sources, or fetches waited on by `get()`,
    /// `1` = covered-screen source fetches,
    /// `2` = background / unshown source fetches.
    fn until_priority(&self, task: &Task) -> u8 {
        match task.fetches {
            None => 0,
            Some((scope, fetch)) => self.fetch_priority(scope, fetch),
        }
    }

    /// The highest-priority task (breaking ties by longest wait) among those that have something new to look at.
    pub(super) fn next_until(&self) -> Option<usize> {
        let changes = self.views.changes;
        let new = self
            .tasks
            .iter()
            .enumerate()
            .filter_map(|(at, t)| match t.wait {
                Wait::Until { since, seen } if seen < changes => {
                    Some((self.until_priority(t), since, at))
                }
                _ => None,
            });
        new.min().map(|it| it.2)
    }

    pub(super) fn look_again(&mut self, out: &mut impl Outside, at: usize) {
        let mut task = self.tasks.remove(at);
        let Wait::Until { since, .. } = task.wait else {
            unreachable!("it waits for a change");
        };
        let used = *self.used(&mut task);
        task.looks = Some((since, used));
        self.vm.answer(task.number, vec![]);
        self.go(out, task);
    }

    /// The tasks that wait for a condition, those that wait longest first. Only a change can wake them.
    pub fn untils(&self) -> Vec<u64> {
        let mut all: Vec<_> = (self.tasks.iter())
            .filter_map(|t| match t.wait {
                Wait::Until { since, .. } => Some((since, t.number)),
                _ => None,
            })
            .collect();
        all.sort_unstable();
        all.into_iter().map(|it| it.1).collect()
    }
}
