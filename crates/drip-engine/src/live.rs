//! Scopes, tasks, versions of the code and undo, by the rules of docs/live.md. The model in `model/Drip/Live.lean` does the
//! same, and `model/compare-live` compares the two.
//!
//! It decides and keeps count. It never looks at a value: that is a slot, and what it points to belongs to [`Outside`],
//! which also runs the instructions, holds the state, and talks to the phone. Each call here goes on until every task
//! waits for something.

mod notes;

use notes::{Last, Notes};

/// The scope of the whole app. It never closes.
pub const APP: u64 = 1;

/// A place that `else undo` and bugs can take back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cell {
    State {
        scope: u64,
        name: u32,
    },
    /// Each field of each record type has a column of its own.
    Field {
        column: u32,
        row: u32,
    },
}

/// Names are numbers that stay the same in each version. A source is fetched by the function with its name.
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub states: Vec<State>,
    pub funcs: Vec<Func>,
}

/// One `state` or `source` in a kind of scope.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct State {
    pub kind: u32,
    pub name: u32,
    /// Equal for equal types, also those of other versions.
    pub shape: u64,
}

/// A function that can be a task.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Func {
    pub name: u32,
    /// The shape of its input. Several inputs count as one.
    pub input: u64,
}

impl Code {
    fn sorted(mut self) -> Self {
        self.states.sort_unstable();
        self.funcs.sort_unstable();
        self
    }

    fn state(&self, kind: u32, name: u32) -> Option<State> {
        let at = self
            .states
            .binary_search_by_key(&(kind, name), |s| (s.kind, s.name));
        at.ok().map(|at| self.states[at])
    }

    fn func(&self, name: u32) -> Option<Func> {
        let at = self.funcs.binary_search_by_key(&name, |f| f.name);
        at.ok().map(|at| self.funcs[at])
    }

    /// No state has one type here and another there.
    fn fits(&self, new: &Code) -> bool {
        self.states.iter().all(|old| {
            new.state(old.kind, old.name)
                .is_none_or(|new| new.shape == old.shape)
        })
    }
}

/// What the engine can't do itself.
pub trait Outside {
    /// Runs a task until it waits or ends. The first time it gets [`With::Start`], and later what it waited for. While a
    /// task waits, its registers stay here, under its number, until [`Out::Ended`].
    fn run(&mut self, task: &mut Running, with: With) -> Rest;
    /// A part of this task is over, and this is its answer. The task doesn't go on yet, so the value has to outlive the part:
    /// put it where the task will look for the answer with this place. The first part has place 0.
    fn part(&mut self, task: u64, place: u32, value: u64);
    /// Puts an old value back, or the answer of a source into its state.
    fn set(&mut self, cell: Cell, value: u64);
    /// Whether two inputs of this function are equal.
    fn same(&self, func: u32, a: u64, b: u64) -> bool;
    /// This state is gone. If it's there again later, it starts from nothing.
    fn forget(&mut self, scope: u64, name: u32);
    /// No task needs this version any more.
    fn unload(&mut self, version: u64);
    /// Something happened, in order. A call has to start before this returns, or its input has to be copied.
    fn say(&mut self, out: Out);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum With {
    Start(u64),
    Answer(u64),
    /// All parts are over, and [`Outside::part`] got their answers.
    Parts,
    /// What it waited for has failed. If that was a part, the others are gone.
    Failed,
}

/// Why [`Outside::run`] came back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rest {
    /// Asks the phone or a plugin.
    Call {
        effect: u32,
        input: u64,
    },
    /// Calls this `single fn`, which belongs to that scope.
    Single {
        scope: u64,
        func: u32,
        input: u64,
    },
    /// Waits for the parts that it named with [`Running::part`].
    Together,
    End(End),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// Whoever waits for this task gets the value after the task is gone, so it has to outlive it.
    Done(u64),
    Failed,
    /// `else undo`: everything since the start goes back, and it counts as a failure. In a part, the whole event is undone.
    Undone,
    /// Everything since the last pause goes back. Whoever waits for it has the bug too.
    Bug,
    /// Its scope closed. What it changed elsewhere stays.
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out {
    Began {
        task: u64,
        version: u64,
    },
    Start {
        call: u64,
        effect: u32,
        input: u64,
    },
    Cancel {
        call: u64,
    },
    /// An answer that nobody waits for.
    Dropped {
        call: u64,
    },
    Ended {
        task: u64,
        end: End,
    },
    Opened {
        scope: u64,
    },
    Closed {
        scope: u64,
    },
    Loaded {
        version: u64,
    },
    /// The new version has to wait for the next start of the app.
    Later,
    /// The run that is there already is the answer.
    Joined {
        task: u64,
    },
    /// The scope is closed, or the newest version has no such function.
    Refused,
}

/// What cleanup has to keep. It may put other rows into them.
pub enum Root<'a> {
    Input {
        version: u64,
        func: u32,
        value: &'a mut u64,
    },
    /// What this task will go on with.
    Answer { task: u64, value: &'a mut u64 },
    /// The row in `cell` counts as well.
    Old {
        cell: &'a mut Cell,
        value: &'a mut u64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Event,
    /// An `on`, which never runs twice at the same time.
    On,
    Source,
    Single {
        input: u64,
    },
    /// One of those in a `together`.
    Part {
        place: u32,
    },
}

/// A call of a `single fn`.
#[derive(Clone, Copy)]
struct Ask {
    scope: u64,
    func: u32,
    input: u64,
}

#[derive(Clone, Copy)]
enum Wait {
    /// Can go on.
    Go(With),
    /// Can go on, with a bug.
    Bug,
    /// Can go on, but only to be undone, because a part was.
    Undone,
    Call(u64),
    /// For the answer of that task.
    Run(u64),
    /// Until that task is over. Then it asks.
    Turn(u64, Ask),
    /// It's over now.
    Ask(Ask),
    /// For all of its parts.
    Parts,
}

struct Task {
    number: u64,
    version: u64,
    /// The one it began in.
    scope: u64,
    func: u32,
    /// Counts its pauses.
    part: u32,
    job: Job,
    wait: Wait,
    notes: Last,
    /// Scopes whose functions it's in right now, called from outside of them. The last one is the innermost.
    inside: Vec<u64>,
    /// For a part: the task that waits for it, then those around that one.
    outers: Vec<u64>,
}

impl Task {
    /// The task that began it all. All with the same one are one event.
    fn event(&self) -> u64 {
        *self.outers.last().unwrap_or(&self.number)
    }

    fn is_run(&self, scope: u64, func: u32) -> bool {
        matches!(self.job, Job::Single { .. }) && self.scope == scope && self.func == func
    }

    fn fetches(&self, scope: u64, source: u32) -> bool {
        self.job == Job::Source && self.scope == scope && self.func == source
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Open,
    /// A view that isn't shown any more. Nothing new begins there, but what waits goes on.
    Left,
    /// Closed, and `Out::Closed` comes next.
    Closing,
    /// Goes when the running task waits or ends.
    Closed,
}

/// Who keeps a scope.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stay {
    /// It's open until somebody closes it.
    Always,
    /// It holds a source for one set of inputs, and a screen shows it.
    Shown,
    /// No screen shows it. The number grows with time.
    Left(u64),
}

#[derive(Clone, Copy)]
struct Scope {
    number: u64,
    /// 0 for the app.
    parent: u64,
    kind: u32,
    key: u64,
    stage: Stage,
    stay: Stay,
}

struct Version {
    number: u64,
    code: Code,
}

pub struct Live {
    /// Scopes, tasks, calls and versions all take their number from here, so none is used twice.
    next: u64,
    /// Newest first, at most two.
    versions: Vec<Version>,
    /// By number, so what is inside a scope comes after it.
    scopes: Vec<Scope>,
    /// Those that wait, in the order in which they began to.
    tasks: Vec<Task>,
    /// Events that wait for an `on` that still runs, oldest first.
    queue: Vec<Ask>,
    notes: Notes,
}

/// What happens from outside. None of these can be called while a task runs.
impl Live {
    pub fn new(code: Code) -> Self {
        Live {
            next: APP + 1,
            versions: vec![Version {
                number: 0,
                code: code.sorted(),
            }],
            scopes: vec![Scope {
                number: APP,
                parent: 0,
                kind: 0,
                key: 0,
                stage: Stage::Open,
                stay: Stay::Always,
            }],
            tasks: Vec::new(),
            queue: Vec::new(),
            notes: Notes::new(),
        }
    }

    /// Something happened in this scope, such as a tap.
    pub fn event(&mut self, out: &mut impl Outside, scope: u64, func: u32, input: u64) {
        self.start(out, Job::Event, Ask { scope, func, input });
        self.settle(out);
    }

    /// Something happened that an `on` handles. If that one still runs, this waits.
    pub fn on(&mut self, out: &mut impl Outside, scope: u64, func: u32, input: u64) {
        self.queue.push(Ask { scope, func, input });
        self.settle(out);
    }

    /// From the phone or a plugin. `None` is a failure.
    pub fn answer(&mut self, out: &mut impl Outside, call: u64, answer: Option<u64>) {
        let waits = |t: &Task| matches!(t.wait, Wait::Call(n) if n == call);
        let Some(at) = self.tasks.iter().position(waits) else {
            out.say(Out::Dropped { call });
            return;
        };
        let task = self.tasks.remove(at);
        self.go(out, task, answer.map_or(With::Failed, With::Answer));
        self.settle(out);
    }

    /// Finds the place for one set of inputs of a source such as `seats(bus)`, or makes it. It's a scope of its own, for
    /// [`refresh`](Self::refresh) and [`leave`](Self::leave). Many of a kind can be open, and closing `parent` closes them. `key` is
    /// the inputs as one number, as for other scopes. `shown` says that a screen shows it now. Without it, an event only asks.
    pub fn source(
        &mut self,
        out: &mut impl Outside,
        parent: u64,
        kind: u32,
        key: u64,
        shown: bool,
    ) -> Option<u64> {
        if !self.is_open(parent) {
            out.say(Out::Refused);
            return None;
        }
        let (number, new) = match self.find(parent, kind, key) {
            Some(number) => (number, false),
            None => (self.add_scope(out, parent, kind, key), true),
        };
        if shown {
            self.keep(number, Stay::Shown);
        } else if new {
            self.keep(number, Stay::Left(number));
        }
        Some(number)
    }

    /// Closes the places for inputs that no screen shows and no task needs, apart from the `kept` that were left last.
    pub fn forget(&mut self, out: &mut impl Outside, kept: usize) {
        let mut idle = Vec::new();
        for (at, s) in self.scopes.iter().enumerate() {
            if let (Stage::Open, Stay::Left(since)) = (s.stage, s.stay)
                && !self.tasks.iter().any(|t| self.sees(t, s.number))
            {
                idle.push((since, at));
            }
        }
        idle.sort_unstable();
        idle.truncate(idle.len().saturating_sub(kept));
        for &(_, at) in &idle {
            self.scopes[at].stage = Stage::Closing;
        }
        if let Some(first) = idle.iter().map(|&(_, at)| at).min() {
            self.close_marked(out, first);
        }
        self.settle(out);
    }

    /// A source is shown, or `refresh()`. One with inputs starts with the key of its scope, any other with 0.
    pub fn refresh(&mut self, out: &mut impl Outside, scope: u64, source: u32) {
        if let Some(t) = self.tasks.iter().find(|t| t.fetches(scope, source)) {
            if t.version == self.versions[0].number {
                out.say(Out::Joined { task: t.number });
                return;
            }
            self.stop(out, |_, t| t.fetches(scope, source));
        }
        let inputs = self.scope(scope).filter(|s| s.stay != Stay::Always);
        let ask = Ask {
            scope,
            func: source,
            input: inputs.map_or(0, |s| s.key),
        };
        self.start(out, Job::Source, ask);
        self.settle(out);
    }

    /// No screen shows the source any more. What it holds stays. For one with inputs that's until [`forget`](Self::forget).
    pub fn leave(&mut self, out: &mut impl Outside, scope: u64, source: u32) {
        self.stop(out, |_, t| t.fetches(scope, source));
        if self.scope(scope).is_some_and(|s| s.stay == Stay::Shown) {
            let since = self.number();
            self.keep(scope, Stay::Left(since));
        }
        self.settle(out);
    }

    /// A new version. `now` is for developing: it stops the tasks that are in the way. Without it, such a version waits
    /// for the next start.
    pub fn load(&mut self, out: &mut impl Outside, code: Code, now: bool) {
        let code = code.sorted();
        let fits = self.versions.iter().all(|v| v.code.fits(&code));
        let full = self.versions.len() == 2 && self.versions.iter().all(|v| self.needs(v.number));
        if !(now || fits && !full) {
            out.say(Out::Later);
            return;
        }
        let oldest = self.versions[self.versions.len() - 1].number;
        self.stop(out, |_, t| !fits || full && t.version == oldest);
        // They run in the new code. If the type of their input changed, they are dropped.
        let old = &self.versions[0].code;
        self.queue.retain(|ask| {
            code.func(ask.func).is_some() && code.func(ask.func) == old.func(ask.func)
        });
        let number = self.number();
        self.versions.insert(0, Version { number, code });
        out.say(Out::Loaded { version: number });
        self.settle(out);
    }

    /// A screen or view appears. It's a scope too, but several of a kind can be there.
    pub fn show(&mut self, out: &mut impl Outside, parent: u64, kind: u32) -> Option<u64> {
        self.is_open(parent)
            .then(|| self.add_scope(out, parent, kind, 0))
    }

    /// A screen or view is gone. Its `on`s and sources stop. Other events there go on, and its state stays until the last
    /// one that sees it ends.
    pub fn hide(&mut self, out: &mut impl Outside, scope: u64) {
        for at in 0..self.scopes.len() {
            let Scope { number, stage, .. } = self.scopes[at];
            if stage == Stage::Open && self.is_in(number, scope) {
                self.scopes[at].stage = Stage::Left;
                out.say(Out::Closed { scope: number });
            }
        }
        self.stop(out, |live, t| {
            matches!(t.job, Job::On | Job::Source) && live.is_in(t.scope, scope)
        });
        self.drop_queued();
        self.settle(out);
    }

    /// Everything here that points to memory. The state and the registers of tasks are outside. While a task runs, use
    /// [`Running::roots`].
    pub fn roots(&mut self, mut each: impl FnMut(Root)) {
        for t in &mut self.tasks {
            t.roots(&mut each);
        }
        let version = self.versions[0].number;
        for Ask { func, input, .. } in &mut self.queue {
            each(Root::Input {
                version,
                func: *func,
                value: input,
            });
        }
        self.notes
            .each(|cell, value| each(Root::Old { cell, value }));
    }
}

/// What is there.
impl Live {
    /// Newest first.
    pub fn versions(&self) -> impl Iterator<Item = u64> {
        self.versions.iter().map(|v| v.number)
    }

    /// The tasks that wait and the version of each, in the order in which they began to wait.
    pub fn tasks(&self) -> impl Iterator<Item = (u64, u64)> {
        self.tasks.iter().map(|t| (t.number, t.version))
    }

    /// The number and kind of each open scope, in the order in which they opened.
    pub fn scopes(&self) -> impl Iterator<Item = (u64, u32)> {
        let open = self.scopes.iter().filter(|s| s.stage == Stage::Open);
        open.map(|s| (s.number, s.kind))
    }

    /// Kind and key of a scope and of those around it, for the names of `saved` values. So the same semester in two
    /// accounts has values of its own in each.
    pub fn path(&self, scope: u64) -> impl Iterator<Item = (u32, u64)> {
        self.around(scope).map(|s| (s.kind, s.key))
    }

    /// The place for these inputs of a source, if it's kept. An event that reads `seats(bus).value` looks here, and finds the empty
    /// value when there is none.
    pub fn find(&self, parent: u64, kind: u32, key: u64) -> Option<u64> {
        let fits =
            |s: &&Scope| s.stage == Stage::Open && (s.parent, s.kind, s.key) == (parent, kind, key);
        self.scopes.iter().find(fits).map(|s| s.number)
    }

    fn scope(&self, number: u64) -> Option<&Scope> {
        let at = self.scopes.binary_search_by_key(&number, |s| s.number);
        at.ok().map(|at| &self.scopes[at])
    }

    /// A scope and those around it.
    fn around(&self, scope: u64) -> impl Iterator<Item = &Scope> {
        std::iter::successors(self.scope(scope), |s| self.scope(s.parent))
    }

    fn is_in(&self, scope: u64, outer: u64) -> bool {
        self.around(scope).any(|s| s.number == outer)
    }

    fn is_open(&self, scope: u64) -> bool {
        self.scope(scope).is_some_and(|s| s.stage == Stage::Open)
    }

    /// Tasks can still wait there.
    fn is_live(&self, scope: u64) -> bool {
        self.scope(scope)
            .is_some_and(|s| matches!(s.stage, Stage::Open | Stage::Left))
    }

    fn can_wait(&self, task: &Task) -> bool {
        let there = |&outer: &u64| self.tasks.iter().any(|t| t.number == outer);
        self.is_live(task.scope)
            && task.inside.iter().all(|&s| self.is_live(s))
            && task.outers.iter().all(there)
    }

    /// The task is in this scope, or in one inside it.
    fn sees(&self, t: &Task, scope: u64) -> bool {
        self.is_in(t.scope, scope) || t.inside.iter().any(|&s| self.is_in(s, scope))
    }

    /// Some task of this version waits.
    fn needs(&self, version: u64) -> bool {
        self.tasks.iter().any(|t| t.version == version)
    }
}

/// Tasks.
impl Live {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// A new task in the newest version.
    fn start(&mut self, out: &mut impl Outside, job: Job, ask: Ask) {
        let Version { number, code } = &self.versions[0];
        let version = *number;
        if !self.is_open(ask.scope) || code.func(ask.func).is_none() {
            out.say(Out::Refused);
            return;
        }
        let task = self.task(job, version, ask);
        out.say(Out::Began {
            task: task.number,
            version,
        });
        self.go(out, task, With::Start(ask.input));
    }

    fn task(&mut self, job: Job, version: u64, ask: Ask) -> Task {
        Task {
            number: self.number(),
            version,
            scope: ask.scope,
            func: ask.func,
            part: 0,
            job,
            wait: Wait::Go(With::Start(ask.input)),
            notes: Last::NONE,
            inside: Vec::new(),
            outers: Vec::new(),
        }
    }

    /// Runs a task until it waits or ends.
    fn go(&mut self, out: &mut impl Outside, task: Task, with: With) {
        let mut running = Running {
            live: self,
            task,
            parts: Vec::new(),
        };
        let rest = out.run(&mut running, with);
        let Running { task, parts, .. } = running;
        match rest {
            Rest::Call { effect, input } => {
                let call = self.number();
                if self.pause(out, task, Wait::Call(call)) {
                    out.say(Out::Start {
                        call,
                        effect,
                        input,
                    });
                }
            }
            Rest::Single { scope, func, input } => self.ask(out, task, Ask { scope, func, input }),
            Rest::Together => self.together(out, task, &parts),
            Rest::End(End::Stopped) => self.end_event(out, task),
            Rest::End(end) => self.end(out, task, end),
        }
    }

    /// Starts all parts of a task, which waits for them.
    fn together(&mut self, out: &mut impl Outside, task: Task, parts: &[(u32, u64)]) {
        if parts.is_empty() {
            return self.end(out, task, End::Bug);
        }
        if !self.can_wait(&task) {
            return self.end_event(out, task);
        }
        let first = self.next;
        let version = task.version;
        for (place, &(func, input)) in (0..).zip(parts) {
            let ask = Ask {
                scope: task.scope,
                func,
                input,
            };
            let mut part = self.task(Job::Part { place }, version, ask);
            part.inside.clone_from(&task.inside);
            part.outers.push(task.number);
            part.outers.extend(&task.outers);
            self.tasks.push(part);
        }
        self.pause(out, task, Wait::Parts);
        for task in first..self.next {
            out.say(Out::Began { task, version });
        }
    }

    /// All tasks that can go on do, the one that waits longest first. Then come events that waited for an `on`.
    fn settle(&mut self, out: &mut impl Outside) {
        loop {
            self.tidy(out);
            let ready = |t: &Task| {
                matches!(
                    t.wait,
                    Wait::Go(_) | Wait::Bug | Wait::Undone | Wait::Ask(_)
                )
            };
            let busy = |ask: &Ask| {
                let same =
                    |t: &Task| t.job == Job::On && t.scope == ask.scope && t.func == ask.func;
                self.tasks.iter().any(same)
            };
            if let Some(at) = self.tasks.iter().position(ready) {
                let task = self.tasks.remove(at);
                match task.wait {
                    Wait::Go(with) => self.go(out, task, with),
                    Wait::Ask(ask) => self.ask(out, task, ask),
                    Wait::Undone => self.end(out, task, End::Undone),
                    _ => self.end(out, task, End::Bug),
                }
            } else if let Some(at) = self.queue.iter().position(|ask| !busy(ask)) {
                let ask = self.queue.remove(at);
                self.start(out, Job::On, ask);
            } else {
                return;
            }
        }
    }

    /// Calls a `single fn`. Only a run of the same version with the same input can be joined.
    fn ask(&mut self, out: &mut impl Outside, task: Task, ask: Ask) {
        let mut tasks = std::iter::once(&task).chain(&self.tasks);
        let run = tasks.find(|t| t.is_run(ask.scope, ask.func)).map(|t| {
            let joins = t.version == task.version
                && matches!(t.job, Job::Single { input } if out.same(ask.func, input, ask.input));
            (t.number, joins)
        });
        match run {
            Some((run, true)) => {
                if self.pause(out, task, Wait::Run(run)) {
                    out.say(Out::Joined { task: run });
                }
            }
            Some((run, false)) => {
                self.pause(out, task, Wait::Turn(run, ask));
            }
            None if !self.is_live(ask.scope) => self.end(out, task, End::Bug),
            None => {
                let version = task.version;
                let run = self.task(Job::Single { input: ask.input }, version, ask);
                let number = run.number;
                self.tasks.push(run);
                // As in the model, the run also begins when its caller can't wait for it, and then nobody hears of it.
                if self.pause(out, task, Wait::Run(number)) {
                    out.say(Out::Began {
                        task: number,
                        version,
                    });
                }
            }
        }
    }

    /// The running task waits. In a scope that is closed, it's stopped instead.
    fn pause(&mut self, out: &mut impl Outside, mut task: Task, wait: Wait) -> bool {
        if !self.can_wait(&task) {
            self.end_event(out, task);
            return false;
        }
        task.part += 1;
        task.wait = wait;
        self.tasks.push(task);
        true
    }

    /// The task is in no list any more.
    fn end(&mut self, out: &mut impl Outside, mut task: Task, end: End) {
        let from = match end {
            End::Undone => 0,
            End::Bug => task.part,
            _ => u32::MAX,
        };
        self.notes
            .back(&mut task.notes, from, |cell, old| out.set(cell, old));
        // The nearest one that is still there. When a part is cancelled, its own parts may go after it.
        let place = |&outer: &u64| self.tasks.iter().position(|t| t.number == outer);
        let outer = task.outers.iter().find_map(place);
        match outer {
            // Its changes belong to the task around it from now on, to the time before that one goes on.
            Some(at) => {
                let to = &mut self.tasks[at];
                (self.notes).give(task.notes, &mut to.notes, to.number, to.part - 1);
            }
            None => self.notes.settle(task.notes),
        }
        if let (Job::Source, End::Done(value)) = (task.job, end) {
            let cell = Cell::State {
                scope: task.scope,
                name: task.func,
            };
            self.notes.forget(cell);
            out.set(cell, value);
        }
        for t in &mut self.tasks {
            match t.wait {
                Wait::Run(run) if run == task.number => {
                    t.wait = match end {
                        End::Done(value) => Wait::Go(With::Answer(value)),
                        End::Failed | End::Undone => Wait::Go(With::Failed),
                        End::Bug | End::Stopped => Wait::Bug,
                    }
                }
                Wait::Turn(run, ask) if run == task.number => t.wait = Wait::Ask(ask),
                _ => {}
            }
        }
        if let (Some(at), Job::Part { place }, End::Done(value)) = (outer, task.job, end) {
            out.part(self.tasks[at].number, place, value);
        }
        out.say(Out::Ended {
            task: task.number,
            end,
        });
        if let Some(at) = outer {
            self.tell(out, self.tasks[at].number, end);
        }
    }

    /// A part of this task is over. When it failed, the others are cancelled before the task hears of it.
    fn tell(&mut self, out: &mut impl Outside, outer: u64, end: End) {
        let wait = match end {
            // Whoever stopped it takes care of the others.
            End::Stopped => return,
            End::Done(_) => {
                if self.tasks.iter().any(|t| t.outers.contains(&outer)) {
                    return;
                }
                Wait::Go(With::Parts)
            }
            End::Failed => Wait::Go(With::Failed),
            End::Undone => Wait::Undone,
            End::Bug => Wait::Bug,
        };
        self.remove(out, |t| t.outers.contains(&outer));
        let task = self.tasks.iter_mut().find(|t| t.number == outer);
        task.expect("it waits for its parts").wait = wait;
    }

    /// The running task is stopped, and the rest of its event with it.
    fn end_event(&mut self, out: &mut impl Outside, task: Task) {
        let event = task.event();
        self.end(out, task, End::Stopped);
        self.remove(out, |t| t.event() == event);
    }

    /// Stops tasks that wait, always all of an event. What they changed stays.
    fn stop(&mut self, out: &mut impl Outside, which: impl Fn(&Live, &Task) -> bool) {
        let picked = self.tasks.iter().filter(|t| which(self, t));
        let events: Vec<u64> = picked.map(Task::event).collect();
        self.remove(out, |t| events.contains(&t.event()));
    }

    fn remove(&mut self, out: &mut impl Outside, which: impl Fn(&Task) -> bool) {
        let mut at = 0;
        while at < self.tasks.len() {
            if which(&self.tasks[at]) {
                let task = self.tasks.remove(at);
                if let Wait::Call(call) = task.wait {
                    out.say(Out::Cancel { call });
                }
                self.end(out, task, End::Stopped);
            } else {
                at += 1;
            }
        }
    }
}

/// Scopes and versions.
impl Live {
    fn keep(&mut self, scope: u64, stay: Stay) {
        if let Ok(at) = self.scopes.binary_search_by_key(&scope, |s| s.number) {
            self.scopes[at].stay = stay;
        }
    }

    fn add_scope(&mut self, out: &mut impl Outside, parent: u64, kind: u32, key: u64) -> u64 {
        let number = self.number();
        self.scopes.push(Scope {
            number,
            parent,
            kind,
            key,
            stage: Stage::Open,
            stay: Stay::Always,
        });
        out.say(Out::Opened { scope: number });
        number
    }

    /// The open scope of this kind right inside `parent`.
    fn open_in(&self, parent: u64, kind: u32) -> Option<usize> {
        let fits = |s: &Scope| s.stage == Stage::Open && s.parent == parent && s.kind == kind;
        self.scopes.iter().position(fits)
    }

    /// Closes a scope with everything inside it, and stops what waits there. Its state stays for the running task.
    fn close(&mut self, out: &mut impl Outside, at: usize) {
        self.scopes[at].stage = Stage::Closing;
        self.close_marked(out, at);
    }

    /// Closes what is `Closing`, of which this is the first.
    fn close_marked(&mut self, out: &mut impl Outside, at: usize) {
        for at in at + 1..self.scopes.len() {
            let Scope { parent, stage, .. } = self.scopes[at];
            if !self.is_live(parent) {
                self.scopes[at].stage = match stage {
                    Stage::Open | Stage::Closing => Stage::Closing,
                    _ => Stage::Closed,
                };
            }
        }
        self.stop(out, |live, t| !live.can_wait(t));
        self.drop_queued();
        for s in &mut self.scopes[at..] {
            if s.stage == Stage::Closing {
                s.stage = Stage::Closed;
                out.say(Out::Closed { scope: s.number });
            }
        }
    }

    /// Events that wait for an `on` go with its scope.
    fn drop_queued(&mut self) {
        let mut queue = std::mem::take(&mut self.queue);
        queue.retain(|ask| self.is_open(ask.scope));
        self.queue = queue;
    }

    /// Between events, scopes and versions go that nothing needs any more, and their state with them.
    fn tidy(&mut self, out: &mut impl Outside) {
        let mut at = 0;
        while at < self.scopes.len() {
            let Scope {
                number,
                kind,
                stage,
                ..
            } = self.scopes[at];
            let stays = match stage {
                Stage::Open => true,
                Stage::Left => self.tasks.iter().any(|t| self.sees(t, number)),
                Stage::Closing | Stage::Closed => false,
            };
            if stays {
                at += 1;
                continue;
            }
            for (v, version) in self.versions.iter().enumerate() {
                for state in version.code.states.iter().filter(|s| s.kind == kind) {
                    let mut newer = self.versions[..v].iter();
                    if !newer.any(|v| v.code.state(kind, state.name).is_some()) {
                        forget(&mut self.notes, out, number, state.name);
                    }
                }
            }
            self.scopes.remove(at);
        }
        for at in (1..self.versions.len()).rev() {
            if self.needs(self.versions[at].number) {
                continue;
            }
            let old = self.versions.remove(at);
            // Also state whose type changed: it starts again.
            for state in &old.code.states {
                let kept = |v: &Version| v.code.state(state.kind, state.name) == Some(*state);
                if !self.versions.iter().any(kept) {
                    for s in self.scopes.iter().filter(|s| s.kind == state.kind) {
                        forget(&mut self.notes, out, s.number, state.name);
                    }
                }
            }
            out.unload(old.number);
        }
    }
}

fn forget(notes: &mut Notes, out: &mut impl Outside, scope: u64, name: u32) {
    notes.forget(Cell::State { scope, name });
    out.forget(scope, name);
}

impl Task {
    fn roots(&mut self, each: &mut impl FnMut(Root)) {
        let (task, version, func) = (self.number, self.version, self.func);
        if let Job::Single { input: value } = &mut self.job {
            each(Root::Input {
                version,
                func,
                value,
            });
        }
        match &mut self.wait {
            Wait::Go(With::Start(value)) => each(Root::Input {
                version,
                func,
                value,
            }),
            Wait::Go(With::Answer(value)) => each(Root::Answer { task, value }),
            Wait::Turn(_, ask) | Wait::Ask(ask) => each(Root::Input {
                version,
                func: ask.func,
                value: &mut ask.input,
            }),
            Wait::Go(With::Failed | With::Parts)
            | Wait::Bug
            | Wait::Undone
            | Wait::Call(_)
            | Wait::Run(_)
            | Wait::Parts => {}
        }
    }
}

/// The scope of a value is closed, so the task has to end with [`End::Stopped`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Closed;

/// The task that runs, and what it can do meanwhile.
pub struct Running<'a> {
    live: &'a mut Live,
    task: Task,
    /// Function and input
    parts: Vec<(u32, u64)>,
}

impl Running<'_> {
    pub fn live(&self) -> &Live {
        self.live
    }

    pub fn number(&self) -> u64 {
        self.task.number
    }

    /// The code to run. It stays the same until the task ends.
    pub fn version(&self) -> u64 {
        self.task.version
    }

    pub fn func(&self) -> u32 {
        self.task.func
    }

    /// The scope whose code runs, or the one that many steps around it.
    ///
    /// # Panics
    /// When there aren't so many around it.
    pub fn scope(&self, up: usize) -> u64 {
        let own = self.task.inside.last().unwrap_or(&self.task.scope);
        let scope = self.live.around(*own).nth(up);
        scope.expect("no scope that far out").number
    }

    /// Call this before each change, with what the cell holds.
    pub fn changes(&mut self, cell: Cell, old: u64) {
        let Task {
            number,
            part,
            notes,
            ..
        } = &mut self.task;
        self.live.notes.add(notes, *number, *part, cell, old);
    }

    /// Names one part of a `together`. After all of them, come back with [`Rest::Together`]. They run in the scope of this task, and
    /// may use the scopes that it's in now.
    pub fn part(&mut self, func: u32, input: u64) {
        self.parts.push((func, input));
    }

    /// Opens a scope and closes the one of its kind that was open there. If that one has the same key, nothing changes.
    /// `None` when `parent` is closed.
    pub fn open(
        &mut self,
        out: &mut impl Outside,
        parent: u64,
        kind: u32,
        key: u64,
    ) -> Option<u64> {
        if !self.live.is_open(parent) {
            return None;
        }
        if let Some(at) = self.live.open_in(parent, kind) {
            let old = self.live.scopes[at];
            if old.key == key {
                return Some(old.number);
            }
            self.live.close(out, at);
        }
        Some(self.live.add_scope(out, parent, kind, key))
    }

    /// Closes the scope of this kind, if one is open there.
    pub fn close(&mut self, out: &mut impl Outside, parent: u64, kind: u32) {
        if let Some(at) = self.live.open_in(parent, kind) {
            self.live.close(out, at);
        }
    }

    /// Calls a function of that scope from outside of it, such as `account.page()`. Until [`leave`](Self::leave), the task
    /// belongs to that scope as well, and is stopped with it.
    pub fn enter(&mut self, scope: u64) -> Result<(), Closed> {
        if !self.live.is_live(scope) {
            return Err(Closed);
        }
        self.task.inside.push(scope);
        Ok(())
    }

    pub fn leave(&mut self) {
        self.task.inside.pop();
    }

    /// As [`Live::roots`], with those of this task.
    pub fn roots(&mut self, mut each: impl FnMut(Root)) {
        self.task.roots(&mut each);
        self.live.roots(each);
    }
}
