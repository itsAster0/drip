//! Scopes, tasks, versions of the code and undo, by the rules of docs/live.md. The model in `model/Drip/Live.lean` does the
//! same, and `model/compare-live` compares the two.
//!
//! It decides and keeps count. It never looks at a value: the [`Interpreter`] owns them all and runs the instructions, as
//! docs/events.md says. Each call here goes on until every task waits for something.

mod always;
mod looks;
mod notes;
mod room;
mod scopes;
mod shape;
mod sources;
mod store;
#[cfg(test)]
mod tests;
mod told;
mod views;
mod way;
mod words;

use crate::saved::{self, Saved};
pub use drip_code::border::APP;
use drip_code::border::{
    Cell, Code, Engine, Interpreter, Kept, Kind, More, Rest, Row, Start, State, Value,
};
use drip_code::host::Host;
use drip_code::needs::{ANSWER, WORKER, has_block};
use drip_code::pack::Packed;
use drip_code::told as numbers;
use drip_code::views::{Draws, Hears, Held, PLACE, Told, open_in};
use drip_code::{Bug, Checked, Of, Was};
use notes::{Did, Last, Notes};
pub(crate) use room::name_in_list;
pub use room::take_older;
use scopes::{Scope, Scopes, Stage, Stay};
use shape::{Defaults, Shapes};
use sources::Sources;
use std::collections::BTreeSet;
use store::{AllKeeps, By, Keeps, Store};
pub use views::{Fetched, Paper, Scale, Views, Watch, Why, WhyFetched, own_effects};
pub use way::{Step, Way};
pub use words::Word;

/// What the engine tells the app.
pub trait Outside {
    /// Something happened, in order.
    fn say(&mut self, out: Out);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// With results, which can say that it failed.
    Done,
    /// `else undo`: everything since the start of the event went back. In a part, the whole event is undone.
    Undone,
    /// Everything since the last pause goes back. Whoever waits for it has the bug too.
    Bug,
    /// Its scope closed. What it changed elsewhere stays.
    Stopped,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Out {
    Began {
        task: u64,
        version: u64,
    },
    Start {
        call: u64,
        effect: u32,
        inputs: Vec<Value>,
    },
    /// A `worker fn` call, with its inputs packed for another thread.
    Work {
        call: u64,
        effect: u32,
        inputs: Result<Box<Packed>, Bug>,
    },
    /// For an effect that nobody waits for. After a bug in the event it never comes.
    Tell {
        effect: u32,
        inputs: Vec<Value>,
    },
    /// The call isn't needed any more. For an effect with a block that was answered, this closes what it opened. It comes once.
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
    /// `back` without a screen to go back to.
    Leave,
    /// The run that is there already is the answer.
    Joined {
        task: u64,
    },
    /// The scope is closed, the newest version has no such function, or the inputs don't fit.
    Refused,
    /// The first value of a state has a bug. In the app or after a new version, the state is zero. Any other scope didn't open.
    BadFirst,
    /// What the last event changed in a `saved` stays in memory only, until one of these changes again.
    NotSaved(saved::Error),
    /// What the phone kept for the `saved` with this name is of a type that can't become the one it has now. So it got its first value.
    /// The old one stays on the phone until the script sets it.
    NoFit {
        scope: u64,
        state: u32,
    },
    /// What makes the `saved` with this name from the one of another type that the phone kept has a bug. So it got its first value, and
    /// the old one stays as it is. The next start tries it again.
    BadTurn {
        scope: u64,
        state: u32,
    },
    /// `log`. It comes in the middle of a run, so it's there also when that ends as a bug.
    Log {
        text: String,
    },
    /// `span` begins and ends, in the order of the calls. The first value of a state is in no task, which is 0 here. A task that ended
    /// has no span any more, also when nothing else says so.
    SpanBegan {
        task: u64,
        name: String,
    },
    SpanEnded {
        task: u64,
    },
}

/// The effects whose lines go to the outside at once. All others that tell are for the screen.
#[derive(Clone, Copy)]
struct Lines {
    log: u32,
    begins: u32,
    ends: u32,
    /// `always` puts a block there, and the end of its function takes it away.
    always_begins: u32,
    always_ends: u32,
    /// Before a part that shows something private, in an app with a `still`.
    private: u32,
}

impl Lines {
    fn new(vm: &mut impl Interpreter) -> Self {
        Lines {
            log: vm.name("log"),
            begins: vm.name("span.begins"),
            ends: vm.name("span.ends"),
            always_begins: vm.name(always::BEGINS),
            always_ends: vm.name(always::ENDS),
            private: vm.name("draw.private"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Event,
    /// An `on`, which never runs twice at the same time.
    On,
    Source,
    Single,
    /// One of those in a `together`.
    Part,
    /// The block of an `always` whose function didn't come to its end.
    Always,
}

#[derive(Clone, Copy)]
enum Wait {
    /// Can go on.
    Go,
    /// Can go on, with a bug.
    Bug,
    /// Can go on, but only to be undone, because a part was.
    Undone,
    Call(u64),
    /// For the results of that task.
    Run(u64),
    /// Until that task is over. Then it asks for this `single fn` in that scope.
    Turn {
        run: u64,
        scope: u64,
        start: u32,
    },
    /// It's over now.
    Ask {
        scope: u64,
        start: u32,
    },
    /// For all of its parts.
    Parts,
    /// `wait(until: ..)`: until its condition is true. `since` says who waited first, and `seen` how much had changed when it looked last.
    Until {
        since: u64,
        seen: u64,
    },
}

struct Task {
    number: u64,
    version: u64,
    /// The one it began in.
    scope: u64,
    start: u32,
    /// The screen whose button or field began it, for `back`. 0 for any other.
    screen: u64,
    /// The view whose button, field or `on` began it, for `scroll.show`. `u32::MAX` for any other.
    view: u32,
    /// Counts its pauses.
    part: u32,
    job: Job,
    /// It began because of an `after`, so what it changes starts none.
    quiet: bool,
    /// The scope and fetch of the source that it fetches, also as a part. What it sets came from the server, and not from the user.
    fetches: Option<(u64, u32)>,
    wait: Wait,
    notes: Last,
    /// The scopes that its functions are inside of, as of its last pause.
    inside: Vec<u64>,
    /// As in [`Event`].
    until: u64,
    /// For a part: the task that waits for it, then those around that one.
    outers: Vec<u64>,
    /// While it waits for parts: their tasks, and nothing for one that was stopped.
    parts: Vec<Option<u64>>,
    /// Those of them that are done. Their results are still needed.
    done: Vec<u64>,
    /// The steps of its whole event since the last call from outside. A part leaves this to the task that began it all, and all that scripts
    /// set off to [`Live::set_off`].
    used: u64,
    /// As in [`Event`].
    set_off: bool,
    /// It looks at the condition of its `wait(until: ..)` again: since when it waits, and the steps of its event before that.
    looks: Option<(u64, u64)>,
}

impl Task {
    /// The task that began it all. All with the same one are one event.
    fn event(&self) -> u64 {
        *self.outers.last().unwrap_or(&self.number)
    }

    fn is(&self, job: Job, scope: u64, start: u32) -> bool {
        self.job == job && self.scope == scope && self.start == start
    }
}

/// The effect that takes the name of an `exclusive`. The engine answers it itself, at once.
const LOCK: &str = "lock.take";

/// A call that opens something for a block, as in `Camera.open() { camera => .. }`.
struct Open {
    /// Whose block it is. When that task ends, it's closed.
    task: u64,
    call: u64,
    /// The answer came, and it was no failure.
    there: bool,
}

/// An event that waits for an `on`, or work that somebody told.
struct Event {
    scope: u64,
    start: u32,
    inputs: Vec<Value>,
    /// It ends when this scope closes, too. That is the one that told it, for an answer in Drip, which itself is in no scope.
    until: u64,
    /// Nothing from outside began it, but something that a script did.
    set_off: bool,
}

impl Event {
    fn new(scope: u64, start: u32, inputs: Vec<Value>) -> Event {
        Event {
            scope,
            start,
            inputs,
            until: APP,
            set_off: false,
        }
    }

    /// One that a script set off.
    fn set_off(scope: u64, start: u32, inputs: Vec<Value>) -> Event {
        Event {
            set_off: true,
            ..Event::new(scope, start, inputs)
        }
    }
}

struct Version {
    number: u64,
    /// By kind and name
    states: Vec<State>,
    /// By name
    starts: Vec<Start>,
    /// Those with `after`, in the order of the module
    after: Vec<Start>,
    every: Vec<Start>,
    kinds: Vec<Kind>,
    /// Those of which many are open at once
    many: Vec<u32>,
}

impl Version {
    fn new(number: u64, mut code: Code) -> Self {
        let after = code.starts.iter().copied().filter(|s| s.after).collect();
        let every = code.starts.iter().copied().filter(|s| s.every).collect();
        code.states.sort_unstable_by_key(|s| (s.kind, s.name));
        code.starts.sort_unstable_by_key(|s| s.name);
        Version {
            number,
            states: code.states,
            starts: code.starts,
            after,
            every,
            many: (code.kinds.iter().filter(|k| k.many))
                .map(|k| k.kind)
                .collect(),
            kinds: code.kinds,
        }
    }

    fn state(&self, kind: u32, name: u32) -> Option<&State> {
        let at = self
            .states
            .binary_search_by_key(&(kind, name), |s| (s.kind, s.name));
        at.ok().map(|at| &self.states[at])
    }

    fn start(&self, name: u32) -> Option<&Start> {
        let at = self.starts.binary_search_by_key(&name, |s| s.name);
        at.ok().map(|at| &self.starts[at])
    }

    /// The same state, with the same type.
    fn has(&self, state: &State) -> bool {
        self.state(state.kind, state.name)
            .is_some_and(|s| s.first == state.first)
    }

    /// No state has one type here and another there.
    fn fits(&self, new: &Version) -> bool {
        let fits = |old: &State| new.state(old.kind, old.name).is_none() || new.has(old);
        self.states.iter().all(fits)
    }
}

/// What the interpreter may ask while it works.
struct Here<'a> {
    scopes: &'a Scopes,
    notes: &'a mut Notes,
    store: &'a mut Option<Store>,
    views: &'a mut Views,
    /// Nothing for first values and cleanup.
    sources: Option<&'a mut Sources>,
    /// Staged `keep for` values restored into a reopening scope.
    stashed: &'a [(u64, u32, Kept)],
    /// The one that runs. First values and cleanup belong to none, and change nothing.
    task: Option<&'a mut Task>,
    lines: Lines,
    host: &'a mut Host,
    /// Nothing for cleanup, in which nothing of the app runs.
    out: Option<&'a mut dyn Outside>,
}

impl Hears for Here<'_> {
    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
        let Lines {
            log,
            begins,
            ends,
            always_begins,
            always_ends,
            private,
        } = self.lines;
        if effect == always_begins {
            if let Some((numbers::always_begins::RUN, Told::Held(run))) = inputs.next() {
                self.views.always.begins(run);
            }
            return;
        }
        if effect == always_ends {
            return self.views.always.ends();
        }
        if effect == private {
            self.views.shows_private();
            if self.views.is_drawing() && self.views.told.len() < self.views.room {
                self.views.told.add(effect, inputs);
            }
            return;
        }
        if ![log, begins, ends].contains(&effect) {
            if self.views.told.len() < self.views.room {
                self.views.told.add(effect, inputs);
            }
            return;
        }
        let text = match inputs.next() {
            Some((numbers::log::TEXT, Told::Text(text))) => text.to_owned(),
            _ => String::new(),
        };
        let task = self.task.as_ref().map_or(0, |task| task.number);
        if let Some(out) = &mut self.out {
            out.say(if effect == log {
                Out::Log { text }
            } else if effect == begins {
                Out::SpanBegan { task, name: text }
            } else {
                Out::SpanEnded { task }
            });
        }
    }

    fn tells_plugin(&mut self, effect: u32, scope: u64, inputs: Vec<Value>) {
        // A function outside of any scope tells it for whatever began the task.
        let scope = match &self.task {
            Some(task) if scope == APP => task.scope,
            _ => scope,
        };
        self.views.to_plugins.push((effect, scope, inputs));
    }

    fn differs(&mut self, cell: Cell) {
        self.views.change(cell);
    }

    fn host(&mut self) -> Option<&mut Host> {
        Some(self.host)
    }

    fn held(&self, each: &mut dyn FnMut(Held)) {
        self.views.each_held(each);
    }
}

impl Here<'_> {
    fn note(&mut self, cell: Cell, old: u64, did: Did, more: u64) {
        if let Some(set) = &mut self.views.set {
            set.push(cell);
        }
        if let Some(task) = &mut self.task {
            let new = (self.notes).add(
                &mut task.notes,
                task.number,
                task.part,
                cell,
                old,
                did,
                more,
            );
            if let Some(store) = &mut self.store
                && new
            {
                let by = By {
                    event: task.event(),
                    task: task.number,
                    part: task.part,
                };
                store.touch(cell, task.fetches.is_none().then_some(by));
            }
            if let Some(sources) = &mut self.sources {
                sources.touch(cell, task.fetches);
            }
        }
    }
}

impl Engine for Here<'_> {
    // The interpreter knows what it did, so there is nothing left to ask here. Two numbers fit into registers.
    #[inline(always)]
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>) {
        let (did, more) = notes::parts(more);
        self.note(cell, old, did, more);
    }

    #[inline(always)]
    fn noted(&self, cell: Cell) -> bool {
        match &self.task {
            Some(task) => self
                .notes
                .is_noted(task.notes, task.number, task.part, cell),
            None => true,
        }
    }

    fn current(&self, parent: u64, kind: u32) -> Option<u64> {
        self.scopes.current(parent, kind).map(|s| s.number)
    }

    fn saved(&self, scope: u64, first: u32) -> Option<&Kept> {
        if let Some(kept) = self.store.as_ref().and_then(|s| s.fetched(scope, first)) {
            return Some(kept);
        }
        self.stashed
            .iter()
            .find(|(s, f, _)| (*s, *f) == (scope, first))
            .map(|(_, _, kept)| kept)
    }

    fn rows(&self, each: &mut dyn FnMut(Row)) {
        if let Some(store) = &self.store {
            store.rows(each);
        }
    }

    fn notes(&self, each: &mut dyn FnMut(Cell, u64)) {
        self.notes.each(each);
    }
}

pub struct Live<I> {
    pub settings: drip_code::settings::Settings,
    /// Knows names and values. Running something in it is for `Live` alone.
    pub vm: I,
    /// Scopes, tasks, calls and versions all take their number from here, so none is used twice.
    next: u64,
    /// Newest first, at most two.
    versions: Vec<Version>,
    scopes: Scopes,
    /// Those that wait, in the order in which they began to.
    tasks: Vec<Task>,
    /// In the order in which they were asked for.
    open: Vec<Open>,
    /// The names that an `exclusive` holds, each with its task.
    locks: Vec<(u64, String)>,
    /// Events that wait for an `on` that still runs, oldest first. Starts with `every` begin from here too.
    queue: Vec<Event>,
    /// The steps of all that scripts set off since the last call from outside. They share one count, or a source that asks again when
    /// it has changed would hold up the app for ever.
    set_off: u64,
    /// The scope and name of each start with `after` that has to run.
    after: Vec<(u64, u32)>,
    /// Something changed since `after` was filled.
    changed: bool,
    notes: Notes,
    store: Option<Store>,
    /// What is on the screen.
    pub views: Views,
    sources: Sources,
    lines: Lines,
    /// The clock and the random numbers that a run reads. [`tick`](Self::tick) sets the clock.
    pub host: Host,
    /// Kind and target of the most recent view `on` block run, for slow-run warnings while developing.
    #[cfg(feature = "slow")]
    pub last_on: Option<(&'static str, String)>,
}

/// What happens from outside.
impl<I: Interpreter + Draws> Live<I> {
    /// The app starts. Its first version is 0. Without `saved`, nothing outlives it.
    pub fn new(vm: I, module: Checked, saved: Option<Saved>, out: &mut impl Outside) -> Self {
        Self::with_host(vm, module, saved, Host::default(), out)
    }

    /// The same with a clock and random numbers, which the first values of its states can read already.
    pub fn with_host(
        mut vm: I,
        module: Checked,
        saved: Option<Saved>,
        host: Host,
        out: &mut impl Outside,
    ) -> Self {
        let settings = module.settings;
        let mut saved = saved;
        if let Some(store) = &mut saved
            && settings != Default::default()
        {
            store.configure(settings);
        }
        let shapes = Shapes::new(&module);
        let keeps = all_keeps(&module);
        let code = vm.load(0, module);
        let mut live = Live {
            settings,
            // After the load, so the names of a module have the same numbers as without these.
            lines: Lines::new(&mut vm),
            views: Views::new(&mut vm),
            vm,
            next: APP + 1,
            versions: Vec::new(),
            scopes: Scopes::new(),
            tasks: Vec::new(),
            open: Vec::new(),
            locks: Vec::new(),
            queue: Vec::new(),
            set_off: 0,
            after: Vec::new(),
            changed: false,
            notes: Notes::new(),
            store: saved.map(Store::new),
            sources: Sources::new(),
            host,
            #[cfg(feature = "slow")]
            last_on: None,
        };
        live.learn(0, &code, &keeps, shapes);
        live.sources.learn(&code);
        live.versions.push(Version::new(0, code));
        if !live.open_states(out, APP, 0, 0, 0) {
            out.say(Out::BadFirst);
        }
        live.repeat(APP, 0);
        live.settle(out);
        live
    }

    /// Something happened in this scope, such as a tap.
    pub fn event(&mut self, out: &mut impl Outside, scope: u64, start: u32, inputs: Vec<Value>) {
        self.start(out, Job::Event, false, Event::new(scope, start, inputs));
        self.settle(out);
    }

    /// Something happened that an `on` handles. If that one still runs, this waits.
    pub fn on(&mut self, out: &mut impl Outside, scope: u64, start: u32, inputs: Vec<Value>) {
        self.queue.push(Event::new(scope, start, inputs));
        self.settle(out);
    }

    /// Whether an `on` with this start still runs, or something waits for its turn there.
    pub fn is_on(&self, scope: u64, start: u32) -> bool {
        let runs = self.tasks.iter().any(|t| t.is(Job::On, scope, start));
        runs || (self.queue.iter()).any(|it| (it.scope, it.start) == (scope, start))
    }

    /// Ends an event that waits, as when its screen closes. What it changed before stays.
    pub fn stop_event(&mut self, out: &mut impl Outside, task: u64) {
        self.stop(out, |_, t| t.event() == task);
        self.settle(out);
    }

    fn waits_for(&self, call: u64) -> Option<usize> {
        let waits = |t: &Task| matches!(t.wait, Wait::Call(n) if n == call);
        self.tasks.iter().position(waits)
    }

    /// The task that waits for this call, and its version.
    pub fn asker(&self, call: u64) -> Option<(u64, u64)> {
        let task = &self.tasks[self.waits_for(call)?];
        Some((task.number, task.version))
    }

    /// What was asked for had a bug, so it's a bug of the event that waits for it.
    pub fn failed(&mut self, out: &mut impl Outside, call: u64) {
        let Some(at) = self.waits_for(call) else {
            out.say(Out::Dropped { call });
            return;
        };
        let task = self.tasks.remove(at);
        self.end(out, task, End::Bug);
        self.settle(out);
    }

    /// The results of an effect, from the phone or a plugin.
    pub fn answer(&mut self, out: &mut impl Outside, call: u64, mut results: Vec<Value>) {
        let Some(at) = self.waits_for(call) else {
            out.say(Out::Dropped { call });
            return;
        };
        let task = self.tasks.remove(at);
        if let Some(at) = self.open.iter().position(|it| it.call == call) {
            if matches!(results.first(), Some(Value::Bool(true))) {
                self.open.remove(at);
            } else {
                self.open[at].there = true;
            }
            // The script names it by the number of its call, and so does the plugin.
            results.push(Value::Int(call as i64));
        }
        if self.vm.answer(task.number, results) {
            self.go(out, task);
        } else {
            self.end(out, task, End::Bug);
        }
        self.settle(out);
    }

    /// The packed results of a `worker fn` call.
    pub fn answer_packed(&mut self, out: &mut impl Outside, call: u64, results: Packed) {
        let Some(at) = self.waits_for(call) else {
            out.say(Out::Dropped { call });
            return;
        };
        let task = self.tasks.remove(at);
        if self.vm.answer_packed(task.number, results) {
            self.go(out, task);
        } else {
            self.end(out, task, End::Bug);
        }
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
        if !self.scopes.is_open(parent) {
            out.say(Out::Refused);
            return None;
        }
        let (number, new) = match self.find(parent, kind, key) {
            Some(number) => (number, false),
            None => (self.add_scope(out, parent, kind, key)?, true),
        };
        if shown {
            self.scopes.keep(number, Stay::Shown);
        } else if new {
            self.scopes.keep(number, Stay::Left(number));
        }
        Some(number)
    }

    /// Closes the places for inputs that no screen shows and no task needs, apart from the `kept` that were left last.
    pub fn forget(&mut self, out: &mut impl Outside, kept: usize) {
        self.close_idle(out, kept, false);
        self.settle(out);
    }

    /// Under pressure, release only decoded answers with a saved copy, and drop in-memory closed-scope caches.
    pub fn release_idle(&mut self, out: &mut impl Outside) -> bool {
        let dropped = self.sources.clear_stashed();
        if !self.close_idle(out, 0, true) {
            return dropped;
        }
        self.settle(out);
        true
    }

    fn close_idle(&mut self, out: &mut impl Outside, kept: usize, pressure: bool) -> bool {
        let mut idle = Vec::new();
        for (at, s) in self.scopes.0.iter().enumerate() {
            if let (Stage::Open, Stay::Left(since)) = (s.stage, s.stay)
                && !self.tasks.iter().any(|t| self.sees(t, s.number))
                && !self.is_by_hand(s.number, s.kind)
                && (!pressure || self.recoverable(s.number, s.kind))
            {
                idle.push((since, at));
            }
        }
        if idle.len() > kept {
            let held = self.held_by_views();
            idle.retain(|&(_, at)| held.binary_search(&self.scopes.0[at].number).is_err());
        }
        idle.sort_unstable();
        idle.truncate(idle.len().saturating_sub(kept));
        if pressure {
            idle.truncate(4);
        }
        for &(_, at) in &idle {
            self.scopes.0[at].stage = Stage::Closing;
        }
        if let Some(first) = idle.iter().map(|&(_, at)| at).min() {
            self.close_marked(out, first, false);
        }
        !idle.is_empty()
    }

    /// The scopes for what is `saved` in the views that are there, by number.
    fn held_by_views(&self) -> Vec<u64> {
        let mut held = Vec::new();
        for version in &self.versions {
            let is_place = |it: &&State| self.vm.text(it.name).ends_with(PLACE);
            for state in version.states.iter().filter(is_place) {
                let of = self.scopes.0.iter().filter(|it| it.kind == state.kind);
                for scope in of.filter(|it| matches!(it.stage, Stage::Open | Stage::Left)) {
                    let values = self.vm.state_values(scope.number, state.first);
                    held.extend(values.into_iter().flatten().filter_map(|it| match it {
                        Value::Scope(number) => Some(number),
                        _ => None,
                    }));
                }
            }
        }
        held.sort_unstable();
        held
    }

    /// A source is shown, or `refresh()`. One with inputs finds them in the key of its scope.
    pub fn refresh(&mut self, out: &mut impl Outside, scope: u64, source: u32) {
        let mut tasks = self.tasks.iter();
        if let Some(t) = tasks.find(|t| t.is(Job::Source, scope, source)) {
            if t.version == self.versions[0].number {
                out.say(Out::Joined { task: t.number });
                return;
            }
            self.stop(out, |_, t| t.is(Job::Source, scope, source));
            self.end_stopped(out);
        }
        let event = Event::new(scope, source, Vec::new());
        self.start(out, Job::Source, false, event);
        self.settle(out);
    }

    /// No screen shows the source any more. What it holds stays. For one with inputs that's until [`forget`](Self::forget).
    pub fn leave(&mut self, out: &mut impl Outside, scope: u64, source: u32) {
        self.stop(out, |live, t| {
            t.is(Job::Source, scope, source) && !live.is_waited_for(t.number)
        });
        if (self.scopes.get(scope)).is_some_and(|s| s.stay == Stay::Shown) {
            let since = self.number();
            self.scopes.keep(scope, Stay::Left(since));
        }
        self.settle(out);
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// A new version. `now` is for developing: it stops the tasks that are in the way. Without it, such a version waits
    /// for the next start.
    pub fn load(&mut self, out: &mut impl Outside, module: Checked, now: bool) {
        // A screen that nobody has drawn yet can be all that needs the older version. In the background nobody draws, so it's found now.
        let oldest = self.versions[self.versions.len() - 1].number;
        if self.versions.len() == 2 && self.views.waits_for(oldest) {
            self.find_screens(out);
        }
        // The number is only taken when the version stays.
        let number = self.next;
        let shapes = Shapes::new(&module);
        let keeps = all_keeps(&module);
        let code = self.vm.load(number, module);
        let new = Version::new(number, code.clone());
        let fits = self.versions.iter().all(|v| v.fits(&new));
        // One that waits for its next turn starts again in the new version, maybe with another time.
        let needs = |v: &Version| {
            let mut tasks = self.tasks.iter().filter(|t| t.version == v.number);
            tasks.any(|t| !self.is_idle(t))
        };
        let full = self.versions.len() == 2 && self.versions.iter().all(needs);
        if !(now || fits && !full) {
            self.vm.unload(number);
            out.say(Out::Later);
            return;
        }
        self.next += 1;
        self.stop(out, |live, t| {
            !fits || full && t.version == oldest || live.is_idle(t)
        });
        // They still need the version that they are from.
        self.end_stopped(out);
        // They run in the new code. If the type of their input changed, they are dropped.
        let old = &self.versions[0];
        let same = |start: u32| new.start(start).is_some() && new.start(start) == old.start(start);
        self.queue.retain(|event| same(event.start));
        self.after.retain(|&(_, start)| same(start));
        self.versions.insert(0, new);
        out.say(Out::Loaded { version: number });
        self.tidy(out);
        self.learn(number, &code, &keeps, shapes);
        self.sources.learn(&code);
        let scopes: Vec<u64> = self.scopes.0.iter().map(|s| s.number).collect();
        for &scope in &scopes {
            self.fetch(out, scope);
        }
        let engine = &mut here(
            &self.scopes,
            &mut self.notes,
            &mut self.store,
            &mut self.views,
            self.lines,
            &mut self.host,
            Some(out),
        );
        if self.vm.fill(engine) > 0 {
            out.say(Out::BadFirst);
        }
        let open: Vec<(u64, u32)> = self.scopes().collect();
        for &(scope, kind) in &open {
            self.sync_mirrors(scope, kind);
        }
        for (scope, kind) in open {
            self.repeat(scope, kind);
        }
        if let Some(store) = &mut self.store {
            for scope in scopes {
                store.opened(scope, &self.vm);
            }
        }
        self.fetch_again(out);
        self.tell_wide(out);
        self.tell_edges(out);
        self.settle(out);
    }
}

impl<I: Interpreter + Draws> Live<I> {
    /// Tells an app that asks for `App.wide`.
    fn tell_wide(&mut self, out: &mut impl Outside) {
        let start = self.vm.name("Window.wide");
        if self.versions[0].start(start).is_some() {
            let wide = vec![Value::Bool(self.views.is_wide())];
            self.start(out, Job::Event, false, Event::new(APP, start, wide));
        }
    }

    /// The same in the middle of a task, so it waits for its turn. Its steps count together with all else that a change sets off.
    fn queue_wide(&mut self) {
        let start = self.vm.name("Window.wide");
        if self.versions[0].start(start).is_some() {
            let wide = vec![Value::Bool(self.views.is_wide())];
            self.queue.push(Event::set_off(APP, start, wide));
        }
    }

    fn edges_value(&self) -> Value {
        Value::Record(self.views.edges_units.into_iter().map(Value::Num).collect())
    }

    /// Tells an app that reads `edges()`.
    fn tell_edges(&mut self, out: &mut impl Outside) {
        let start = self.vm.name("Window.edges");
        if self.versions[0].start(start).is_some() {
            let edges = vec![self.edges_value()];
            self.start(out, Job::Event, false, Event::new(APP, start, edges));
        }
    }

    /// The same in the middle of a task, so it waits for its turn.
    fn queue_edges(&mut self) {
        let start = self.vm.name("Window.edges");
        if self.versions[0].start(start).is_some() {
            let edges = vec![self.edges_value()];
            self.queue.push(Event::set_off(APP, start, edges));
        }
    }

    /// A screen or view appears. It's a scope too, but several of a kind can be there.
    pub fn show(&mut self, out: &mut impl Outside, parent: u64, kind: u32) -> Option<u64> {
        if !self.scopes.is_open(parent) {
            return None;
        }
        self.add_scope(out, parent, kind, 0)
    }

    /// A screen or view is gone. Its `on`s and sources stop. Other events there go on, and its state stays until the last
    /// one that sees it ends.
    pub fn hide(&mut self, out: &mut impl Outside, scope: u64) {
        self.leave_scope(out, scope);
        self.settle(out);
    }

    fn leave_scope(&mut self, out: &mut impl Outside, scope: u64) {
        for at in 0..self.scopes.0.len() {
            let Scope { number, stage, .. } = self.scopes.0[at];
            if stage == Stage::Open && self.scopes.is_in(number, scope) {
                self.scopes.0[at].stage = Stage::Left;
                out.say(Out::Closed { scope: number });
            }
        }
        self.stop(out, |live, t| {
            matches!(t.job, Job::On | Job::Source) && live.scopes.is_in(t.scope, scope)
        });
        self.drop_queued();
    }

    /// Does some cleanup, and says whether there is more to do. Call it when nothing else is. It also makes room for `saved` values, so
    /// that no event has to do that.
    pub fn clean(&mut self, work: usize) -> bool {
        self.sources.prune_stashed(self.sources.now);
        let engine = &here(
            &self.scopes,
            &mut self.notes,
            &mut self.store,
            &mut self.views,
            self.lines,
            &mut self.host,
            None,
        );
        let more = self.vm.clean(work, engine);
        let Some(store) = &mut self.store else {
            return more;
        };
        more || store.seal_all()
            || store.drop_gone()
            || store.move_closed()
            || store.drop_orphan_device()
            || store.make_room(&self.sources)
    }

    /// What `Releases::gone` gives leaves the phone, bit by bit in [`clean`](Self::clean).
    pub fn remove_gone(&mut self, names: BTreeSet<String>) {
        if let Some(store) = &mut self.store {
            store.remove_gone(names);
        }
    }

    /// The phone is short of space, so everything in the cache goes. The app still has what it uses now.
    pub fn clear_cache(&mut self) {
        self.sources.clear_stashed();
        if let Some(store) = &mut self.store {
            store.clear_cache();
        }
    }

    /// For `hold`, `let_go`, `flush` and the like.
    pub fn saved(&mut self) -> Option<&mut Saved> {
        self.store.as_mut().map(|store| &mut store.saved)
    }

    fn learn(&mut self, version: u64, code: &Code, saved: &AllKeeps, shapes: Shapes) {
        if let Some(store) = &mut self.store {
            store.learn(version, code, saved, shapes, &self.vm);
        }
    }

    /// Reads what the phone kept for the states that this scope gets next.
    fn fetch(&mut self, out: &mut impl Outside, scope: u64) {
        let states = self.store.as_ref().map(|store| store.wanted(scope));
        for first in states.unwrap_or_default() {
            let store = self.store.as_mut().expect("it wants something");
            if store.give(scope, first, &self.vm) {
                continue;
            }
            self.fetch_state(out, scope, first);
            let store = self.store.as_mut().expect("it's still there");
            if store.saved.reads.is_some() {
                let kept = store.fetched(scope, first).cloned();
                let reads = store.saved.reads.iter_mut();
                reads.for_each(|it| it.read.push((first, kept.clone())));
            }
        }
    }

    fn fetch_state(&mut self, out: &mut impl Outside, scope: u64, first: u32) {
        let store = self.store.as_mut().expect("it wants something");
        let mut defaults = Defaults::new();
        if let Some((version, funcs)) = store.missing(scope, first) {
            for func in funcs {
                let engine = &mut here(
                    &self.scopes,
                    &mut self.notes,
                    &mut self.store,
                    &mut self.views,
                    self.lines,
                    &mut self.host,
                    Some(out),
                );
                defaults.insert(func, self.vm.default_value(version, func, engine));
            }
        }
        let store = self.store.as_mut().expect("it's still there");
        let said = match store.fetch(scope, first, &defaults) {
            Ok(None) => return,
            Ok(Some((version, func))) => {
                let old = store.fetched(scope, first).expect("it was read").clone();
                let engine = &mut here(
                    &self.scopes,
                    &mut self.notes,
                    &mut self.store,
                    &mut self.views,
                    self.lines,
                    &mut self.host,
                    Some(out),
                );
                let new = self.vm.turn(version, func, &old, engine);
                let store = self.store.as_mut().expect("it's still there");
                let Err(state) = store.turned(scope, first, new) else {
                    return;
                };
                Out::BadTurn { scope, state }
            }
            Err(state) => Out::NoFit { scope, state },
        };
        self.sources.does_not_fit(scope, first);
        out.say(said);
    }
}

/// What the module says of all that is saved.
fn all_keeps(module: &Checked) -> AllKeeps {
    let states = module.states.iter().enumerate().map(|(at, state)| {
        Some(Keeps {
            shape: state.saved?,
            private: state.private,
            place: state.place,
            from: module.starts_with(at).into_iter().collect(),
            was: was(module, Of::State(at as u32))
                .map(|it| (it.name.clone(), it.turn))
                .collect(),
        })
    });
    let kinds = (1..).take(module.scopes.len());
    AllKeeps {
        states: states.collect(),
        scopes: kinds
            .map(|kind| was(module, Of::Scope(kind)))
            .map(|all| all.map(|it| it.name.clone()).collect())
            .collect(),
    }
}

fn was(module: &Checked, of: Of) -> impl Iterator<Item = &Was> {
    module.was.iter().filter(move |it| it.of == of)
}

/// For what runs in no task.
fn here<'a>(
    scopes: &'a Scopes,
    notes: &'a mut Notes,
    store: &'a mut Option<Store>,
    views: &'a mut Views,
    lines: Lines,
    host: &'a mut Host,
    out: Option<&'a mut dyn Outside>,
) -> Here<'a> {
    Here {
        scopes,
        notes,
        store,
        views,
        sources: None,
        stashed: &[],
        task: None,
        lines,
        host,
        out,
    }
}

/// What is there.
impl<I: Interpreter + Draws> Live<I> {
    /// Newest first.
    pub fn versions(&self) -> impl Iterator<Item = u64> {
        self.versions.iter().map(|v| v.number)
    }

    /// How many old values it keeps, which something can still go back to.
    pub fn notes_held(&self) -> usize {
        self.notes.held()
    }

    /// The tasks that wait and the version of each, in the order in which they began to wait.
    pub fn tasks(&self) -> impl Iterator<Item = (u64, u64)> {
        self.tasks.iter().map(|t| (t.number, t.version))
    }

    /// The number and kind of each open scope, in the order in which they opened.
    pub fn scopes(&self) -> impl Iterator<Item = (u64, u32)> {
        self.scopes.open().map(|s| (s.number, s.kind))
    }

    /// Kind and key of a scope and of those around it, for the names of `saved` values. So the same semester in two
    /// accounts has values of its own in each.
    pub fn path(&self, scope: u64) -> impl Iterator<Item = (u32, u64)> {
        self.scopes.around(scope).map(|s| (s.kind, s.key))
    }

    /// The place for these inputs of a source, if it's kept.
    pub fn find(&self, parent: u64, kind: u32, key: u64) -> Option<u64> {
        let fits = |s: &&Scope| (s.parent, s.kind, s.key) == (parent, kind, key);
        self.scopes.open().find(fits).map(|s| s.number)
    }

    fn can_wait(&self, task: &Task) -> bool {
        let there = |&outer: &u64| self.tasks.iter().any(|t| t.number == outer);
        let mut scopes = task.inside.iter().chain([&task.until]);
        scopes.all(|&s| self.scopes.is_live(s)) && task.outers.iter().all(there)
    }

    /// The task is in this scope, or in one inside it.
    fn sees(&self, t: &Task, scope: u64) -> bool {
        t.inside.iter().any(|&s| self.scopes.is_in(s, scope))
    }

    /// It waits for its next turn.
    fn is_idle(&self, t: &Task) -> bool {
        t.job == Job::On && t.part == 1 && matches!(t.wait, Wait::Call(_)) && self.repeats(t)
    }

    /// The task is one that starts again when it's over.
    fn repeats(&self, t: &Task) -> bool {
        let mut versions = self.versions.iter();
        let version = versions.find(|v| v.number == t.version);
        version.is_some_and(|v| v.every.iter().any(|s| s.name == t.start))
    }

    /// Some task of this version waits.
    fn needs(&self, version: u64) -> bool {
        self.views.waits_for(version) || self.tasks.iter().any(|t| t.version == version)
    }
}

/// Tasks.
impl<I: Interpreter + Draws> Live<I> {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// A new task in the newest version.
    fn start(&mut self, out: &mut impl Outside, job: Job, quiet: bool, event: Event) {
        let Event {
            scope,
            start,
            inputs,
            until,
            set_off,
        } = event;
        let (task, version) = (self.next, self.versions[0].number);
        if !self.scopes.is_open(scope)
            || self.versions[0].start(start).is_none()
            || !self.vm.begin(task, version, start, scope, inputs)
        {
            out.say(Out::Refused);
            return;
        }
        let mut task = self.task(job, version, scope, start);
        task.quiet = quiet;
        task.until = until;
        task.set_off = set_off;
        out.say(Out::Began {
            task: task.number,
            version,
        });
        self.go(out, task);
    }

    fn task(&mut self, job: Job, version: u64, scope: u64, start: u32) -> Task {
        Task {
            number: self.number(),
            version,
            scope,
            start,
            screen: 0,
            view: u32::MAX,
            part: 0,
            job,
            quiet: false,
            fetches: (job == Job::Source).then_some((scope, start)),
            wait: Wait::Go,
            notes: Last::NONE,
            inside: Vec::new(),
            until: APP,
            outers: Vec::new(),
            parts: Vec::new(),
            done: Vec::new(),
            used: 0,
            set_off: false,
            looks: None,
        }
    }

    /// Runs a task until it waits or ends.
    fn go(&mut self, out: &mut impl Outside, mut task: Task) {
        let quiet = task.quiet;
        let (mut rest, undone) = self.run(out, &mut task);
        let seen = self.views.changes;
        // Before anything counts that it told.
        if let Rest::Single { start, scope } = rest
            && self.cannot_run(&task, scope, start)
        {
            rest = Rest::Bug;
        }
        // After a bug it never happened. After an `Undo` only what each `always` told is there.
        if rest == Rest::Bug {
            self.views.forget_told();
        }
        self.pass_on(out, &task);
        // A bug takes back what this run changed.
        if rest != Rest::Bug && self.notes.has(task.notes, task.part) {
            self.changed = true;
        }
        match rest {
            Rest::Ask { effect } => {
                let (number, call) = (task.number, self.number());
                if let Some(screen) = self.views.asked.take() {
                    self.pause(out, task, Wait::Call(call));
                    self.wait_for_screen(screen, call);
                } else if self.views.has_new_still() {
                    let waits = self.pause(out, task, Wait::Call(call));
                    self.views.still_waits(waits.then_some(call));
                } else if self.views.has_new_capture() {
                    let waits = self.pause(out, task, Wait::Call(call));
                    self.views.capture_waits(waits.then_some(call));
                } else if self.views.has_new_measure() {
                    let waits = self.pause(out, task, Wait::Call(call));
                    self.views.measure_waits(waits.then_some(call));
                } else if self.vm.text(effect) == LOCK {
                    self.lock(out, task);
                } else if self.vm.text(effect) == always::UNTIL {
                    self.wait_until(out, task, seen);
                } else if self.pause(out, task, Wait::Call(call)) {
                    if self.vm.text(effect).starts_with(WORKER) {
                        let limit = self.settings.pool as usize;
                        let inputs = self.vm.asked_packed(number, limit).map(Box::new);
                        out.say(Out::Work {
                            call,
                            effect,
                            inputs,
                        });
                    } else {
                        let inputs = self.vm.asked(number);
                        if has_block(self.vm.text(effect)) {
                            self.open.push(Open {
                                task: number,
                                call,
                                there: false,
                            });
                        }
                        out.say(Out::Start {
                            call,
                            effect,
                            inputs,
                        });
                    }
                }
            }
            Rest::Single { start, scope } => self.single(out, task, scope, start),
            Rest::Together { parts } => self.together(out, task, parts),
            Rest::Done => self.end(out, task, End::Done),
            Rest::Bug => self.end(out, task, End::Bug),
            _ if undone => self.end(out, task, End::Undone),
            _ => self.end_event(out, task),
        }
        if quiet {
            self.changed = false;
        }
    }

    /// What the running task told goes on its way.
    fn pass_on(&mut self, out: &mut impl Outside, task: &Task) {
        self.views.always.counts(task.number);
        if self.views.has_told() {
            for (effect, scope, inputs) in std::mem::take(&mut self.views.to_plugins) {
                self.tell_plugin(out, effect, scope, inputs);
            }
            self.heard(out, task);
        }
    }

    /// An answer in Drip gets one after the other, as an `on` does. It ends with the `scope` that told it. A screen, or the place of a
    /// source, isn't one: a tap goes on when its screen closes, and so does what it told.
    fn tell_plugin(&mut self, out: &mut impl Outside, effect: u32, scope: u64, inputs: Vec<Value>) {
        if !self.vm.text(effect).starts_with(ANSWER) {
            out.say(Out::Tell { effect, inputs });
            return;
        }
        // Only those have a key.
        let is_written =
            |s: &&Scope| s.key != 0 && !self.versions.iter().any(|v| v.many.contains(&s.kind));
        let until = self.scopes.around(scope).find(is_written);
        let until = until.map_or(APP, |s| s.number);
        // The event may have closed it since.
        if self.scopes.is_open(until) {
            self.queue.push(Event {
                until,
                ..Event::set_off(APP, effect, inputs)
            });
        }
    }

    /// Goes on through all that is no pause. Also says whether it ended right after an `Undo`.
    fn run(&mut self, out: &mut impl Outside, task: &mut Task) -> (Rest, bool) {
        let number = task.number;
        let mut undo = false;
        let mut told = 0;
        loop {
            let mut used = *self.used(task);
            used = used.saturating_add(self.tasks.len() as u64 * WAITING);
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
            let rest = self.vm.run(number, &mut used, &mut here);
            *self.used(task) = used;
            // What it changed or told after its `Undo` counts.
            let nothing = task.notes.is_none() && self.views.told_so_far() == told;
            let undone = undo && rest == Rest::Stopped && nothing;
            undo = rest == Rest::Undo;
            match rest {
                Rest::Open { parent, kind, key } => {
                    if let Err(end) = self.open(out, number, parent, kind, key) {
                        return (end, false);
                    }
                }
                Rest::Close { scope } => self.close(out, scope),
                Rest::Forget { parent, kind, key } => {
                    if !self.scopes.is_open(parent) {
                        return (Rest::Stopped, false);
                    }
                    self.forget_saved(out, parent, kind, key);
                }
                Rest::Undo => {
                    self.views.forget_told();
                    self.end_undone(out, task);
                    told = self.views.told_so_far();
                    self.undo(task);
                }
                rest => return (rest, undone),
            }
        }
    }

    /// The steps that count for this running task. For a part, the first task of its event is another one, which waits. Closing a scope can
    /// stop that.
    fn used<'a>(&'a mut self, task: &'a mut Task) -> &'a mut u64 {
        if task.set_off {
            return &mut self.set_off;
        }
        let event = task.event();
        match self.tasks.iter_mut().find(|t| t.number == event) {
            // The event may have used up all of its own.
            Some(first) if task.job != Job::Always => &mut first.used,
            _ => &mut task.used,
        }
    }

    /// Takes back all that the event of the running task changed.
    fn undo(&mut self, task: &mut Task) {
        self.back(task, 0);
        let event = task.event();
        // Also what its parts did that are over.
        if let Some(store) = &mut self.store {
            store.take_back(|by| by.event == event);
        }
        if task.outers.is_empty() {
            return;
        }
        let mut tasks = std::mem::take(&mut self.tasks);
        for t in tasks.iter_mut().filter(|t| t.event() == event) {
            self.back(t, 0);
        }
        self.tasks = tasks;
    }

    fn back(&mut self, task: &mut Task, from: u32) {
        let (vm, changed, store) = (&mut self.vm, &mut self.changed, &mut self.store);
        let views = &mut self.views;
        let sources = &mut self.sources;
        // Others may have seen what it changed before its last pause.
        let took = |part| *changed |= part < task.part && !task.quiet;
        self.notes.back(&mut task.notes, from, took, |cell, old| {
            vm.set(cell, old);
            views.change(cell);
            if let Some(store) = store {
                store.touch(cell, None);
            }
            sources.touch(cell, None);
        });
        if let Some(store) = store {
            let number = task.number;
            store.take_back(|by| by.task == number && by.part >= from);
        }
    }

    /// Starts all parts of a task, which waits for them.
    fn together(&mut self, out: &mut impl Outside, mut task: Task, parts: u32) {
        task.inside = self.vm.inside(task.number);
        if !self.can_wait(&task) {
            return self.end_event(out, task);
        }
        let first = self.next;
        let version = task.version;
        for place in 0..parts {
            // A part has no name, because nobody else can start it.
            let mut part = self.task(Job::Part, version, task.scope, 0);
            self.vm.begin_part(part.number, task.number, place);
            part.quiet = task.quiet;
            part.fetches = task.fetches;
            part.set_off = task.set_off;
            part.screen = task.screen;
            part.inside = self.vm.inside(part.number);
            part.outers.push(task.number);
            part.outers.extend(&task.outers);
            task.parts.push(Some(part.number));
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
            // Before anything else sees what their functions left behind, and while a scope that closed still has its state.
            self.end_stopped(out);
            self.tidy(out);
            if std::mem::take(&mut self.changed) {
                self.plan_after();
            }
            let busy =
                |scope: u64, start: u32| self.tasks.iter().any(|t| t.is(Job::On, scope, start));
            let ready = |t: &Task| {
                matches!(
                    t.wait,
                    Wait::Go | Wait::Bug | Wait::Undone | Wait::Ask { .. }
                )
            };
            if let Some(at) = self.after.iter().position(|a| !busy(a.0, a.1)) {
                let (scope, start) = self.after.remove(at);
                let event = Event::set_off(scope, start, Vec::new());
                self.start(out, Job::On, true, event);
            } else if let Some(at) = self.tasks.iter().position(ready) {
                let task = self.tasks.remove(at);
                match task.wait {
                    Wait::Go => self.go(out, task),
                    Wait::Ask { scope, start } => self.single(out, task, scope, start),
                    Wait::Undone => self.end(out, task, End::Undone),
                    _ => self.end(out, task, End::Bug),
                }
            } else if let Some(at) = self.next_until() {
                self.look_again(out, at);
            } else if let Some(at) = self.queue.iter().position(|e| !busy(e.scope, e.start)) {
                let event = self.queue.remove(at);
                self.start(out, Job::On, false, event);
            } else if !self.look_after(out) {
                break;
            }
        }
        // All that are left wait for something from outside.
        for task in &mut self.tasks {
            task.used = 0;
        }
        self.set_off = 0;
        let (sources, tasks) = (&self.sources, &self.tasks);
        let waits = |event| tasks.iter().any(|t| t.event() == event);
        let now = sources.now;
        if let Some(store) = &mut self.store
            && let Err(error) = store.write(&self.vm, |store| sources.shown(store), waits, now)
        {
            out.say(Out::NotSaved(error));
        }
    }

    /// All starts with `after` have to run, in each open scope of their kind. One that waits for its turn runs once.
    fn plan_after(&mut self) {
        for scope in self.scopes.open() {
            for start in &self.versions[0].after {
                let one = (scope.number, start.name);
                if start.kind == scope.kind && !self.after.contains(&one) {
                    self.after.push(one);
                }
            }
        }
    }

    /// Begins all starts with `every` in this scope, but those that are there already.
    fn repeat(&mut self, scope: u64, kind: u32) {
        for start in self.versions[0].every.iter().filter(|s| s.kind == kind) {
            let queued = |e: &Event| e.scope == scope && e.start == start.name;
            if !self.tasks.iter().any(|t| t.is(Job::On, scope, start.name))
                && !self.queue.iter().any(queued)
            {
                (self.queue).push(Event::new(scope, start.name, Vec::new()));
            }
        }
    }

    fn job_of(&self, start: u32) -> Job {
        if self.sources.has(start) {
            Job::Source
        } else {
            Job::Single
        }
    }

    /// The `single fn` is in a scope that is closed, and doesn't run any more. Only `task` itself can still be that run.
    fn cannot_run(&self, task: &Task, scope: u64, start: u32) -> bool {
        !self.scopes.is_live(scope) && !task.is(self.job_of(start), scope, start)
    }

    /// Calls a `single fn`. Only a run of the same version with the same inputs can be joined.
    fn single(&mut self, out: &mut impl Outside, task: Task, scope: u64, start: u32) {
        // `get()` of a source is a fetch like any other.
        let job = self.job_of(start);
        let fetches = job == Job::Source;
        let mut tasks = std::iter::once(&task).chain(&self.tasks);
        let run = tasks.find(|t| t.is(job, scope, start)).map(|t| {
            let same = t.version == task.version && self.vm.same(t.number, task.number);
            (t.number, same)
        });
        match run {
            Some((run, true)) => {
                if self.pause(out, task, Wait::Run(run)) {
                    out.say(Out::Joined { task: run });
                }
            }
            Some((run, false)) => {
                self.pause(out, task, Wait::Turn { run, scope, start });
            }
            // It asked before, and waited for its turn.
            None if !self.scopes.is_live(scope) => self.end(out, task, End::Bug),
            None => {
                let version = task.version;
                let mut run = self.task(job, version, scope, start);
                let number = run.number;
                self.vm.begin_single(number, task.number);
                run.quiet = task.quiet && !fetches;
                run.set_off = task.set_off;
                run.screen = task.screen;
                run.inside = self.vm.inside(number);
                self.tasks.push(run);
                if fetches {
                    self.touch_fetch(scope, start);
                }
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
        task.inside = self.vm.inside(task.number);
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
        self.keep_always(&task, end);
        // The last one was opened inside of the others.
        while let Some(at) = self.open.iter().rposition(|it| it.task == task.number) {
            let Open { call, there, .. } = self.open.remove(at);
            if there {
                out.say(Out::Cancel { call });
            }
        }
        self.unlock(task.number, None);
        let from = match end {
            End::Undone => 0,
            End::Bug => task.part,
            _ => u32::MAX,
        };
        // One that never waited would go on for ever at once.
        if task.job == Job::On
            && task.part > 0
            && self.scopes.is_open(task.scope)
            && self.repeats(&task)
        {
            (self.queue).push(Event::new(task.scope, task.start, Vec::new()));
        }
        self.back(&mut task, from);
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
        if task.job == Job::Source {
            self.fetched(&task, end);
        }
        let mut callers = Vec::new();
        for t in &mut self.tasks {
            match t.wait {
                Wait::Run(run) if run == task.number => {
                    callers.push(t.event());
                    t.wait = if end == End::Done {
                        self.vm.pass(task.number, t.number);
                        Wait::Go
                    } else {
                        Wait::Bug
                    }
                }
                Wait::Turn { run, scope, start } if run == task.number => {
                    t.wait = Wait::Ask { scope, start };
                }
                _ => {}
            }
        }
        for t in &mut self.tasks {
            let calls = callers.iter().filter(|&&event| event == t.number);
            t.used = t
                .used
                .saturating_add(task.used.saturating_mul(calls.count() as u64));
        }
        if end == End::Bug {
            self.views.bug_in(task.number);
        }
        out.say(Out::Ended {
            task: task.number,
            end,
        });
        for part in task.done {
            self.vm.free(part);
        }
        // The results of a part stay until the task around it takes them.
        match outer.map(|at| &mut self.tasks[at]) {
            Some(outer) if end == End::Done => outer.done.push(task.number),
            outer => {
                let slots = outer.into_iter().flat_map(|t| &mut t.parts);
                for slot in slots.filter(|p| **p == Some(task.number)) {
                    *slot = None;
                }
                self.vm.free(task.number);
            }
        }
        if let Some(at) = outer {
            self.tell(out, self.tasks[at].number, task.number, end);
        }
    }

    /// An `exclusive` begins, unless another one has its name.
    fn lock(&mut self, out: &mut impl Outside, task: Task) {
        let number = task.number;
        if !self.pause(out, task, Wait::Go) {
            return;
        }
        let name = match self.vm.asked(number).pop() {
            Some(Value::Text(name)) => name,
            _ => String::new(),
        };
        let free = !self.locks.iter().any(|it| it.1 == name);
        if free {
            self.locks.push((number, name));
            self.tell_locks();
        }
        let good = self.vm.answer(number, vec![Value::Bool(free)]);
        let task = self.tasks.iter_mut().find(|it| it.number == number);
        if let (false, Some(task)) = (good, task) {
            task.wait = Wait::Bug;
        }
    }

    /// The block of an `exclusive` is over, or with no name the whole task.
    fn unlock(&mut self, task: u64, name: Option<&str>) {
        let had = self.locks.len();
        self.locks
            .retain(|it| it.0 != task || name.is_some_and(|name| it.1 != name));
        if self.locks.len() < had {
            self.tell_locks();
        }
    }

    /// What reads `busy` is drawn again.
    fn tell_locks(&mut self) {
        let start = self.vm.name("Lock.held");
        if self.versions[0].start(start).is_some() {
            let names = self.locks.iter().map(|it| Value::Text(it.1.clone()));
            let names = Value::List(names.collect());
            self.queue.push(Event::set_off(APP, start, vec![names]));
        }
    }

    /// The block for this one is over.
    fn close_open(&mut self, out: &mut impl Outside, call: u64) {
        if let Some(at) = self.open.iter().position(|it| it.call == call) {
            self.open.remove(at);
            out.say(Out::Cancel { call });
        }
    }

    /// A part of this task is over. When it failed, the others are cancelled before the task hears of it.
    fn tell(&mut self, out: &mut impl Outside, outer: u64, part: u64, end: End) {
        let wait = match end {
            // Whoever stopped it takes care of the others.
            End::Stopped => return,
            End::Done => {
                let left = self.tasks.iter().any(|t| t.outers.contains(&outer));
                if left && !self.vm.failed(part) {
                    return;
                }
                Wait::Go
            }
            End::Undone => Wait::Undone,
            End::Bug => Wait::Bug,
        };
        self.remove(out, |t| t.outers.contains(&outer));
        let mut tasks = self.tasks.iter_mut();
        let task = tasks.find(|t| t.number == outer);
        let task = task.expect("it waits for its parts");
        task.wait = wait;
        if end == End::Done {
            self.vm.join(&std::mem::take(&mut task.parts), outer);
            for part in std::mem::take(&mut task.done) {
                self.vm.free(part);
            }
        }
    }

    /// The running task is stopped, and the rest of its event with it.
    fn end_event(&mut self, out: &mut impl Outside, task: Task) {
        let event = task.event();
        self.end(out, task, End::Stopped);
        self.remove(out, |t| t.event() == event);
    }

    /// Stops tasks that wait, always all of an event. What they changed stays.
    fn stop(&mut self, out: &mut impl Outside, which: impl Fn(&Self, &Task) -> bool) {
        let picked = self.tasks.iter().filter(|t| which(self, t));
        let events: Vec<u64> = picked.map(Task::event).collect();
        self.remove(out, |t| events.contains(&t.event()));
    }

    fn remove(&mut self, out: &mut impl Outside, which: impl Fn(&Task) -> bool) {
        let mut at = 0;
        while at < self.tasks.len() {
            if which(&self.tasks[at]) {
                let task = self.tasks.remove(at);
                if let Wait::Call(call) = task.wait
                    && !self.views.answers(call)
                {
                    out.say(Out::Cancel { call });
                }
                self.end(out, task, End::Stopped);
            } else {
                at += 1;
            }
        }
    }
}

/// What each task that waits adds to the steps of a run, because this looks through all of them. Without it, a part that starts two
/// of itself would take minutes to end.
const WAITING: u64 = 100;

/// Scopes and versions.
impl<I: Interpreter + Draws> Live<I> {
    /// Gives all states of a new scope their first values.
    fn open_states(
        &mut self,
        out: &mut impl Outside,
        scope: u64,
        parent: u64,
        kind: u32,
        key: u64,
    ) -> bool {
        if let Some(store) = &mut self.store {
            // One with the same key may have closed just now.
            store.collect(&self.vm);
            // The app has no key, and a view neither.
            let key = if key == 0 {
                Vec::new()
            } else {
                self.vm.key_values(key)
            };
            store.open(scope, parent, kind, &key);
        }
        self.fetch(out, scope);
        self.stage_stashed(scope, parent, kind, key);
        let engine = &mut Here {
            scopes: &self.scopes,
            notes: &mut self.notes,
            store: &mut self.store,
            views: &mut self.views,
            sources: None,
            stashed: &self.sources.pending,
            task: None,
            lines: self.lines,
            host: &mut self.host,
            out: Some(out),
        };
        let good = self.vm.open(scope, parent, kind, key, engine);
        self.finish_staged(scope, good);
        if good {
            self.sync_mirrors(scope, kind);
        }
        if let Some(store) = &mut self.store {
            if good || scope == APP {
                store.opened(scope, &self.vm);
            } else {
                store.close(scope);
            }
        }
        if good && let Some(store) = &self.store {
            for start in &self.versions[0].after {
                if start.kind == kind
                    && let Some(base) = self.vm.text(start.name).strip_suffix(" for")
                    && store.has_saved(scope, &format!("{base} last"))
                    && !self.after.contains(&(scope, start.name))
                {
                    self.after.push((scope, start.name));
                }
            }
        }
        good
    }

    fn add_scope(
        &mut self,
        out: &mut impl Outside,
        parent: u64,
        kind: u32,
        key: u64,
    ) -> Option<u64> {
        let number = self.number();
        if !self.open_states(out, number, parent, kind, key) {
            self.vm.close(number);
            out.say(Out::BadFirst);
            return None;
        }
        self.scopes.add(number, parent, kind, key);
        self.views.change(open_in(parent, kind));
        out.say(Out::Opened { scope: number });
        self.age_all(number, kind);
        self.repeat(number, kind);
        Some(number)
    }

    /// Opens a scope for the running task, and closes the one of its kind that was open there. If that one has the same key,
    /// nothing changes. An error is how the task ends.
    fn open(
        &mut self,
        out: &mut impl Outside,
        task: u64,
        parent: u64,
        kind: u32,
        key: u64,
    ) -> Result<(), Rest> {
        if !self.scopes.is_open(parent) {
            return Err(Rest::Stopped);
        }
        if self.versions.iter().any(|v| v.many.contains(&kind)) {
            let number = self.open_many(out, parent, kind, key).ok_or(Rest::Bug)?;
            self.vm.opened(task, number);
            return Ok(());
        }
        let old = self.scopes.current(parent, kind).copied();
        if let Some(old) = old.filter(|old| old.key == key) {
            self.vm.opened(task, old.number);
            return Ok(());
        }
        let number = self.number();
        if !self.open_states(out, number, parent, kind, key) {
            self.vm.close(number);
            return Err(Rest::Bug);
        }
        if let Some(old) = old {
            self.close(out, old.number);
        }
        self.scopes.add(number, parent, kind, key);
        self.views.change(open_in(parent, kind));
        out.say(Out::Opened { scope: number });
        self.repeat(number, kind);
        self.changed = true;
        self.age_all(number, kind);
        self.vm.opened(task, number);
        Ok(())
    }

    /// Closes an open scope with everything inside it, and stops what waits there. Its state stays for the running task.
    fn close(&mut self, out: &mut impl Outside, scope: u64) {
        self.close_with_stash(out, scope, true);
    }

    fn close_with_stash(&mut self, out: &mut impl Outside, scope: u64, stash: bool) {
        let open = |s: &Scope| s.number == scope && s.stage == Stage::Open;
        if let Some(at) = self.scopes.0.iter().position(open) {
            self.scopes.0[at].stage = Stage::Closing;
            self.close_marked(out, at, stash);
            self.changed = true;
        }
    }

    /// Removes all that is saved for this key, also inside other scopes there. The scope closes first when it's open.
    fn forget_saved(&mut self, out: &mut impl Outside, parent: u64, kind: u32, key: u64) {
        self.forget_stashed(parent, kind, key);
        if let Some(store) = &mut self.store {
            store.forget(parent, kind, &self.vm.key_values(key));
        }
        if let Some(scope) = self.find(parent, kind, key) {
            self.close_with_stash(out, scope, false);
        }
    }

    /// Closes what is `Closing`, of which this is the first.
    fn close_marked(&mut self, out: &mut impl Outside, at: usize, stash: bool) {
        self.scopes.mark(at);
        self.stop(out, |live, t| !live.can_wait(t));
        self.drop_queued();
        if stash {
            let closing: Vec<(u64, u32)> = self.scopes.0[at..]
                .iter()
                .filter(|s| s.stage == Stage::Closing)
                .map(|s| (s.number, s.kind))
                .collect();
            for (number, kind) in closing {
                self.stash_scope(number, kind);
            }
        }
        for s in &mut self.scopes.0[at..] {
            if s.stage == Stage::Closing {
                s.stage = Stage::Closed;
                self.views.change(open_in(s.parent, s.kind));
                out.say(Out::Closed { scope: s.number });
            }
        }
    }

    /// What waits for an `on` goes with its scope.
    fn drop_queued(&mut self) {
        let scopes = &self.scopes;
        (self.queue).retain(|event| scopes.is_open(event.scope) && scopes.is_open(event.until));
        self.after.retain(|&(scope, _)| scopes.is_open(scope));
    }

    /// Between runs, versions and scopes go that nothing needs any more, and their state with them.
    fn tidy(&mut self, out: &mut impl Outside) {
        let all_stays =
            self.versions.len() == 1 && self.scopes.0.iter().all(|s| s.stage == Stage::Open);
        if all_stays {
            return;
        }
        if let Some(store) = &mut self.store {
            store.collect(&self.vm);
        }
        let mut old = Vec::new();
        for at in (1..self.versions.len()).rev() {
            if !self.needs(self.versions[at].number) {
                old.push(self.versions.remove(at));
            }
        }
        for version in &old {
            self.vm.unload(version.number);
            if let Some(store) = &mut self.store {
                store.unload(version.number);
            }
            for at in 0..self.scopes.0.len() {
                let Scope { kind, stage, .. } = self.scopes.0[at];
                let known = kind == 0
                    || self
                        .versions
                        .iter()
                        .any(|v| v.kinds.iter().any(|k| k.kind == kind));
                if stage == Stage::Open && !known {
                    self.scopes.0[at].stage = Stage::Closing;
                    self.close_marked(out, at, false);
                }
            }
        }
        let mut at = 0;
        while at < self.scopes.0.len() {
            let Scope {
                number,
                kind,
                stage,
                ..
            } = self.scopes.0[at];
            let stays = match stage {
                Stage::Open => true,
                Stage::Left => self.tasks.iter().any(|t| self.sees(t, number)),
                Stage::Closing | Stage::Closed => false,
            };
            if stays {
                at += 1;
                continue;
            }
            for version in self.versions.iter().chain(&old) {
                for state in version.states.iter().filter(|s| s.kind == kind) {
                    forget(&mut self.notes, number, state);
                }
            }
            self.vm.close(number);
            if let Some(store) = &mut self.store {
                store.close(number);
            }
            self.scopes.0.remove(at);
        }
        // Also state whose type changed: it starts again.
        for state in old.iter().flat_map(|v| &v.states) {
            if !self.versions.iter().any(|v| v.has(state)) {
                for scope in self.scopes.0.iter().filter(|s| s.kind == state.kind) {
                    forget(&mut self.notes, scope.number, state);
                    self.vm.forget(scope.number, state.first);
                    if let Some(store) = &mut self.store {
                        store.leave(scope.number, state.first);
                    }
                }
            }
        }
    }
}

/// Nothing goes back to what this state held.
fn forget(notes: &mut Notes, scope: u64, state: &State) {
    for value in state.first..state.first + state.count {
        notes.forget(Cell::State { scope, value });
    }
}

// At the end, so that the lines before it keep their numbers, which are in the library of a phone.
#[cfg(feature = "look")]
pub use looks::{Found, Looks, Placed};
#[cfg(feature = "look")]
pub use views::Laid;
