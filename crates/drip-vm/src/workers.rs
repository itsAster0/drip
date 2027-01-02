//! Runs each call of a `worker fn` on another thread, in an interpreter of its own. What goes there and comes back is a [`Packed`]
//! block (numbers by column in one block, texts in a second), so no thread ever sees a record of another one. docs/workers.md has the reasons.
#![forbid(unsafe_code)]

use crate::{Failure, Limits, Vm};
use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, More, Rest, Row};
use drip_code::needs::{WORKER, WORKER_GAVE};
use drip_code::pack::Packed;
use drip_code::told::{log, span_begins};
use drip_code::views::{Hears, Told};

use drip_code::{Bug, Checked};
use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// So many lines of `log` and `span` of one call are kept.
const MOST_LINES: usize = 1_000;

/// An interpreter that holds so much more than a new one is made anew for the next call. Cleaning it up would take longer.
const SPARE: usize = 1 << 20;

/// Counts what all workers hold, with the copies that wait to go in or out.
#[derive(Debug)]
pub struct Shared {
    limit: usize,
    held: AtomicUsize,
}

// Only the number counts, and no other memory depends on it, so `Relaxed` is enough.
impl Shared {
    pub fn new(limit: usize) -> Arc<Self> {
        let held = AtomicUsize::new(0);
        Arc::new(Self { limit, held })
    }

    pub fn held(&self) -> usize {
        self.held.load(Ordering::Relaxed)
    }

    pub(crate) fn left(&self) -> usize {
        self.limit.saturating_sub(self.held())
    }

    pub(crate) fn is_over(&self) -> bool {
        self.held() > self.limit
    }

    /// Whoever adds has looked at `left` before. Two threads that do so at once may go over the limit by one block. The next cleanup of
    /// either sees that.
    pub(crate) fn add(&self, bytes: usize) {
        self.held.fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn give(&self, bytes: usize) {
        self.held.fetch_sub(bytes, Ordering::Relaxed);
    }
}

/// Room for a copy that waits. It's given back when this goes.
#[derive(Debug)]
struct Room(Arc<Shared>, usize);

impl Room {
    fn new(shared: &Arc<Shared>, bytes: usize) -> Result<Self, Bug> {
        let more = |held: usize| held.checked_add(bytes).filter(|&all| all <= shared.limit);
        let taken = (shared.held).try_update(Ordering::Relaxed, Ordering::Relaxed, more);
        taken.map_err(|_| Bug::Memory)?;
        Ok(Self(shared.clone(), bytes))
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.0.give(self.1);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// For each call. `bytes` is for all workers together, with the copies that wait.
    pub limits: Limits,
    pub threads: usize,
    /// So many calls wait for a thread. One more is a bug.
    pub waiting: usize,
    /// So many steps are done between two looks whether anybody still waits.
    pub piece: u64,
    /// A thread without work ends after this.
    pub idle: Duration,
    /// Each thread does this first.
    pub begins: fn(),
}

impl Config {
    pub fn for_app(limits: Limits, settings: drip_code::settings::Settings) -> Self {
        let mut config = Self::new(limits.for_app(settings));
        config.limits.bytes = settings.pool as usize;
        config.waiting = settings.waiting as usize;
        if settings.workers != 0 {
            config.threads = settings.workers as usize;
        }
        config
    }

    /// What an app has whose own limits these are.
    pub fn new(limits: Limits) -> Self {
        let cores = thread::available_parallelism().map_or(1, usize::from);
        Self {
            limits: Limits {
                bytes: limits.bytes.min(64 << 20),
                ..limits
            },
            // One is for the app itself.
            threads: (cores - 1).clamp(1, 4),
            waiting: 64,
            // About 5 ms on a computer.
            piece: 2_000_000,
            idle: Duration::from_secs(30),
            begins: || (),
        }
    }
}

pub struct Call {
    pub call: u64,
    /// The version of the task that asks, and its module.
    pub version: u64,
    pub module: Arc<Checked>,
    /// The start that has the name of the effect.
    pub start: String,
    pub inputs: Result<Box<Packed>, Bug>,
    /// Optional per-call limits overriding the pool defaults for this call.
    pub limits: Option<Limits>,
}

/// Why [`Workers::try_start`] refused a call before it could be queued.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartError {
    /// The waiting queue is full.
    QueueFull,
    /// The inputs exceed the per-call or shared pool memory limit.
    Memory,
    /// No worker thread could be spawned and none are running.
    NoThread,
    /// Packing the inputs failed with another bug.
    Bug(Bug),
}

pub enum Line {
    Log(String),
    /// A `span` and its time.
    Took(String, Duration),
}

pub struct Done {
    pub call: u64,
    /// Its places are those in the worker. There are none when it never ran.
    pub result: Result<Box<Packed>, Failure>,
    pub lines: Vec<Line>,
    /// How many more lines there were.
    pub left_out: usize,
    /// For the result, until the app has it.
    _room: Option<Room>,
    _logs: Option<Room>,
}

impl Done {
    fn new(call: u64, result: Result<Box<Packed>, Failure>) -> Self {
        Self {
            call,
            result,
            lines: Vec::new(),
            left_out: 0,
            _room: None,
            _logs: None,
        }
    }

    /// One that a replay doesn't run.
    pub fn failed(call: u64, failure: Failure) -> Self {
        Self::new(call, Err(failure))
    }

    /// For tests: a done result carrying a packed block without pool accounting.
    #[doc(hidden)]
    pub fn from_packed(call: u64, packed: Packed) -> Self {
        Self::new(call, Ok(Box::new(packed)))
    }
}

/// Hears of each call that is over, on the thread that did it.
pub type Sink = Arc<dyn Fn(Done) + Send + Sync>;

/// A copy of the module for the workers, or nothing when it has none. So an app without them pays nothing.
pub fn module(of: &Checked) -> Option<Arc<Checked>> {
    let mut starts = of.starts.iter();
    let any = starts.any(|it| it.name.starts_with(WORKER));
    any.then(|| Arc::new(of.clone()))
}

/// The threads. The first one starts with the first call.
pub struct Workers(Arc<Inner>);

struct Inner {
    config: Config,
    sink: Sink,
    shared: Arc<Shared>,
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    queue: VecDeque<(Call, Room)>,
    /// The calls that run and that somebody still waits for.
    running: Vec<u64>,
    threads: usize,
    /// How many of them wait for work.
    idle: usize,
    closed: bool,
}

impl Workers {
    pub fn new(config: Config, sink: Sink) -> Self {
        Self(Arc::new(Inner {
            config,
            sink,
            shared: Shared::new(config.limits.bytes),
            state: Mutex::default(),
            wake: Condvar::new(),
        }))
    }

    pub fn threads(&self) -> usize {
        self.0.lock().threads
    }

    /// What all of them hold.
    pub fn held(&self) -> usize {
        self.0.shared.held()
    }

    /// The sink always hears of it later, also when there is no room for it, unless it's cancelled. So what comes back is always an event of
    /// its own.
    pub fn start(&self, call: Call) {
        let number = call.call;
        if let Err(err) = self.try_start(call) {
            let bug = match err {
                StartError::QueueFull => Bug::Time,
                StartError::Memory | StartError::NoThread => Bug::Memory,
                StartError::Bug(bug) => bug,
            };
            (self.0.sink)(Done::failed(number, without_place(bug)));
        }
    }

    /// Queues a call or returns immediately why it could not be queued.
    pub fn try_start(&self, call: Call) -> Result<(), StartError> {
        let inner = &self.0;
        let bytes = call
            .inputs
            .as_ref()
            .map_err(|&bug| StartError::Bug(bug))?
            .bytes();
        if call.limits.is_some_and(|lim| bytes > lim.bytes) {
            return Err(StartError::Memory);
        }
        let room = Room::new(&inner.shared, bytes).map_err(|_| StartError::Memory)?;
        let mut state = inner.lock();
        // With no waiting slots, only admit calls that can go straight to a thread.
        let waiting = if inner.config.waiting == 0 {
            inner.config.threads.saturating_sub(state.running.len())
        } else {
            inner.config.waiting
        };
        if state.queue.len() >= waiting || inner.config.threads == 0 {
            return Err(StartError::QueueFull);
        }
        state.queue.push_back((call, room));
        if state.queue.len() > state.idle && state.threads < inner.config.threads {
            match begin(inner.clone()) {
                Ok(()) => state.threads += 1,
                // The phone gives no thread, and no other one will do it.
                Err(_) if state.threads == 0 => {
                    state.queue.pop_back();
                    return Err(StartError::NoThread);
                }
                Err(_) => {}
            }
        }
        inner.wake.notify_one();
        Ok(())
    }

    /// Nobody waits for this call any more. It ends after the piece that runs, and nobody hears of it.
    pub fn cancel(&self, call: u64) {
        let mut state = self.0.lock();
        state.running.retain(|&it| it != call);
        let at = state.queue.iter().position(|it| it.0.call == call);
        let gone = at.and_then(|at| state.queue.remove(at));
        drop(state);
        // It may be large, so it goes without the lock.
        drop(gone);
    }
}

impl Drop for Workers {
    /// It doesn't wait for the threads: they have nothing of the app, and end after the piece that runs.
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.closed = true;
        state.queue.clear();
        state.running.clear();
        self.0.wake.notify_all();
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next call, or nothing when the thread has to end. One that counts as gone holds no memory any more.
    fn next(&self, ready: &mut Option<Ready>) -> Option<(Call, Room)> {
        let mut state = self.lock();
        let mut late = false;
        loop {
            if let Some(next) = state.queue.pop_front() {
                state.running.push(next.0.call);
                return Some(next);
            }
            if state.closed || late {
                if ready.is_some() {
                    // That takes a while, so without the lock. A call may come meanwhile.
                    drop(state);
                    *ready = None;
                    state = self.lock();
                    continue;
                }
                state.threads -= 1;
                return None;
            }
            state.idle += 1;
            let woken = self.wake.wait_timeout(state, self.config.idle);
            let (guard, wait) = woken.unwrap_or_else(PoisonError::into_inner);
            (state, late) = (guard, wait.timed_out());
            state.idle -= 1;
        }
    }

    fn is_wanted(&self, call: u64) -> bool {
        self.lock().running.contains(&call)
    }
}

fn begin(own: Arc<Inner>) -> io::Result<()> {
    #[cfg(test)]
    if own.config.threads == tests::NO_THREAD {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    let thread = thread::Builder::new().name("drip-worker".into());
    thread.spawn(move || work(&own)).map(drop)
}

/// What a thread does.
fn work(inner: &Inner) {
    (inner.config.begins)();
    let mut ready: Option<Ready> = None;
    while let Some((call, room)) = inner.next(&mut ready) {
        let number = call.call;
        // The old one goes before the new one comes.
        let size = |lim: Limits| (lim.bytes, lim.event, lim.depth);
        ready = ready.filter(|it| {
            it.version == call.version && it.limits.map(size) == call.limits.map(size)
        });
        // A mistake in the interpreter ends only this call too.
        let done = catch_unwind(AssertUnwindSafe(|| {
            #[cfg(test)]
            assert!(!call.start.ends_with(tests::PANICS), "as a test wants it");
            let shared = &inner.shared;
            let mut own = match ready.take() {
                Some(mut own) => {
                    if let Some(limits) = call.limits {
                        own.vm.limits.steps = limits.steps;
                        own.vm.limits.copies = limits.copies;
                    }
                    own
                }
                None => match Ready::new(&call, inner.config, shared.clone()) {
                    Ok(own) => own,
                    Err(failure) => return Some(Done::failed(number, failure)),
                },
            };
            let done = own.run(call, room, &mut || inner.is_wanted(number));
            let held = own.vm.heap.held();
            ready = (!own.changed && held <= own.fresh + SPARE).then_some(own);
            done
        }));
        let done = match done {
            Ok(done) => done,
            Err(_) => Some(Done::failed(number, without_place(Bug::Stop(0)))),
        };
        let mut state = inner.lock();
        let at = state.running.iter().position(|&it| it == number);
        at.map(|at| state.running.swap_remove(at));
        drop(state);
        if let (Some(_), Some(mut done)) = (at, done) {
            if let Ok(results) = &done.result {
                match Room::new(&inner.shared, results.bytes()) {
                    Ok(room) => done._room = Some(room),
                    Err(bug) => done.result = Err(without_place(bug)),
                }
            }
            (inner.sink)(done);
        }
    }
}

/// Does a call here and now, for a replay.
pub fn run(call: Call, config: Config) -> Done {
    let mut ready = match Ready::new(&call, config, Shared::new(config.limits.bytes)) {
        Ok(ready) => ready,
        Err(failure) => return Done::failed(call.call, failure),
    };
    let room = Room(ready.shared.clone(), 0);
    let done = ready.run(call, room, &mut || true);
    done.expect("nobody cancels it")
}

/// An interpreter with a version of the app.
struct Ready {
    limits: Option<Limits>,
    _arena: Option<Room>,
    version: u64,
    vm: Vm,
    shared: Arc<Shared>,
    /// What it held at first.
    fresh: usize,
    /// A call changed a record that it hasn't made, such as one of a `let`. The next call has to find that as it was at first.
    changed: bool,
    piece: u64,
}

impl Ready {
    fn new(call: &Call, config: Config, shared: Arc<Shared>) -> Result<Self, Failure> {
        // The stack is sized at load time. Reuse it only with the same limits.
        let mut limits = config.limits;
        let mut arena = None;
        if let Some(request) = call.limits {
            let bytes = request.bytes.min(limits.bytes);
            let event = request.event.min(limits.event).min(bytes / 8);
            arena = Some(Room::new(&shared, event).map_err(without_place)?);
            limits = Limits {
                depth: request.depth.min(limits.depth),
                event,
                bytes: bytes - event,
                ..request
            };
        }
        let mut vm = Vm::sharing(limits, Some(shared.clone()));
        vm.load(call.version, (*call.module).clone());
        vm.heap.bounded = call.limits.is_some();
        // A phone has already reported a bad initial value. An embedded initializer
        // runs below, while its input block counts against the same budget.
        let initialize = vm.heap.bounded && !call.module.states.is_empty();
        if !initialize && !vm.open(APP, 0, 0, 0, &mut Log::default()) {
            vm.fill(&mut Log::default());
            vm.failures();
        }
        let fresh = vm.heap.held();
        Ok(Self {
            version: call.version,
            limits: call.limits,
            _arena: arena,
            vm,
            shared,
            fresh,
            // Evaluate file-level values under each caller's limits, even after a successful call.
            changed: initialize,
            piece: config.piece.max(1),
        })
    }

    /// Nothing when nobody waits for it any more.
    fn run(&mut self, call: Call, room: Room, is_wanted: &mut dyn FnMut() -> bool) -> Option<Done> {
        const TASK: u64 = 1;
        let vm = &mut self.vm;
        let inputs = match call.inputs {
            Ok(inputs) => inputs,
            Err(bug) => return Some(Done::failed(call.call, without_place(bug))),
        };
        let (start, gave) = (vm.name(&call.start), vm.name(WORKER_GAVE));
        let mut log = Log {
            names: ["log", "span.begins", "span.ends"].map(|name| vm.name(name)),
            left: (vm.limits.bytes / 8).min(1 << 20),
            ..Log::default()
        };
        let mut logs = None;
        let input_room = vm.heap.bounded.then_some(room);
        if vm.heap.bounded {
            // Count both representations while the inputs are unpacked.
            let Some(left) = vm.limits.bytes.checked_sub(inputs.bytes()) else {
                return Some(Done::failed(call.call, without_place(Bug::Memory)));
            };
            vm.heap.set_limit(left);
            if !call.module.states.is_empty() && !vm.open(APP, 0, 0, 0, &mut Log::default()) {
                return Some(Done::failed(call.call, last_failure(vm)));
            }
            if vm.heap.is_over() {
                self.changed = true;
                return Some(Done::failed(call.call, without_place(Bug::Memory)));
            }
        }
        if let Err(bug) = vm.begin_packed(TASK, call.version, start, &inputs) {
            // An allocation failure may have interrupted a table before every column was filled.
            self.changed = true;
            return Some(Done::failed(call.call, without_place(bug)));
        }
        drop(inputs);
        drop(input_room);
        if vm.heap.bounded {
            if call.module.effects.iter().any(|e| e.tells) {
                log.left = log
                    .left
                    .min(self.shared.left())
                    .min(vm.limits.bytes.saturating_sub(vm.used()));
                logs = Room::new(&self.shared, log.left).ok();
            }
            vm.heap
                .set_limit(vm.limits.bytes - logs.as_ref().map_or(0, |room| room.1));
            if logs.is_none() {
                log.left = 0;
            }
        }
        let mut used = 0;
        let result = loop {
            if !is_wanted() {
                break None;
            }
            let Some(rest) = vm.run_some(TASK, self.piece, &mut used, &mut log) else {
                continue;
            };
            if !matches!(rest, Rest::Ask { effect } if effect == gave) {
                break Some(Err(last_failure(vm)));
            }
            let out_limit = if vm.heap.bounded {
                vm.limits
                    .bytes
                    .saturating_sub(vm.used())
                    .saturating_sub(logs.as_ref().map_or(0, |room| room.1))
                    .min(self.shared.left())
            } else {
                self.shared.limit
            };
            break Some(
                vm.asked_packed(TASK, out_limit)
                    .map(Box::new)
                    .map_err(without_place),
            );
        };
        vm.free(TASK);
        if vm.heap.bounded {
            vm.heap.set_limit(vm.limits.bytes);
            vm.start_clean();
        }
        vm.clean(usize::MAX);
        self.changed |= log.changed;
        Some(Done {
            lines: log.lines,
            left_out: log.left_out,
            _logs: logs,
            ..Done::new(call.call, result?)
        })
    }
}

fn last_failure(vm: &mut Vm) -> Failure {
    vm.failures()
        .pop()
        .map_or_else(|| without_place(Bug::Stop(0)), |(_, failure)| failure)
}

fn without_place(bug: Bug) -> Failure {
    let places = Vec::new();
    Failure { bug, places }
}

const _: () = assert!(log::TEXT == span_begins::TEXT);

/// The engine of a worker: it has no state, and only `log` and `span` get out.
#[derive(Default)]
struct Log {
    /// `log`, and the begin and the end of a `span`.
    names: [u32; 3],
    lines: Vec<Line>,
    left_out: usize,
    spans: Vec<(String, Instant)>,
    skipped: usize,
    left: usize,
    changed: bool,
}

impl Hears for Log {
    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
        let [log, begins, ends] = self.names;
        if effect == ends {
            if self.skipped > 0 {
                self.skipped -= 1;
                self.left_out += 1;
            } else if let Some((name, began)) = self.spans.pop() {
                self.lines.push(Line::Took(name, began.elapsed()));
            }
            return;
        }
        if effect != log && effect != begins {
            return;
        }
        let text = match inputs.next() {
            Some((log::TEXT, Told::Text(text))) => text,
            _ => "",
        };
        let cost = size_of::<Line>() + text.len();
        if cost > self.left
            || self.lines.len() + self.spans.len() >= MOST_LINES
            || (effect == begins && self.skipped != 0)
        {
            self.skipped += usize::from(effect == begins);
            self.left_out += usize::from(effect == log);
            return;
        }
        self.left -= cost;
        if effect == begins {
            self.spans.push((text.to_owned(), Instant::now()));
        } else {
            self.lines.push(Line::Log(text.to_owned()));
        }
    }
}

impl Engine for Log {
    fn noted(&self, _: Cell) -> bool {
        true
    }
    fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {
        self.changed = true;
    }
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

#[cfg(test)]
mod tests;
