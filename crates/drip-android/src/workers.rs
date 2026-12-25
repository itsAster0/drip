//! Lazy background thread pool for `worker fn` calls.
//!
//! Each worker owns its own `Vm` (because `drip-vm`'s heap uses `Rc`), shares one atomic memory budget
//! with all other workers and queued copies, runs at background priority (`nice 10`) in 2M-step slices
//! so cancellation takes effect quickly without changing any `unsafe` VM code, and exits after 30 s idle.

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, Rest, Row, Value};
use drip_code::needs::WORKER_GAVE;
use drip_code::views::{Hears, Told};
use drip_code::{Bug, Checked};
use drip_engine::timers::Spans;
use drip_vm::{Failure, Limits, SharedBudget, Slice, Vm};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Shared memory limit across all running workers and queued copies together (64 MB).
pub const SHARED_BUDGET: usize = 64 << 20;
/// Maximum number of concurrent worker threads.
pub const MAX_THREADS: usize = 4;
/// Maximum number of calls waiting in the queue before new ones fail with `Bug::Time`.
pub const MAX_QUEUE: usize = 64;
/// Steps per slice before re-checking the cancel flag (~5 ms on server, ~20–25 ms on a phone).
pub const SLICE_STEPS: u64 = 2_000_000;
/// Idle time after which a worker thread exits and drops its `Vm` and arena.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum log/span lines collected from one worker call.
const MOST_LINES: usize = 1_000;

/// Settings for a worker pool (tests can override limits and timeouts).
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub shared_budget: usize,
    pub max_threads: usize,
    pub max_queue: usize,
    pub slice_steps: u64,
    pub idle_timeout: Duration,
    pub limits: Limits,
}

impl Default for Config {
    fn default() -> Self {
        let cores = thread::available_parallelism()
            .map(|n| n.get().saturating_sub(1))
            .unwrap_or(1)
            .clamp(1, MAX_THREADS);
        Self {
            shared_budget: SHARED_BUDGET,
            max_threads: cores,
            max_queue: MAX_QUEUE,
            slice_steps: SLICE_STEPS,
            idle_timeout: IDLE_TIMEOUT,
            limits: Limits {
                steps: 100_000_000,
                depth: 1_000,
                copies: 100_000_000,
                bytes: SHARED_BUDGET,
                event: 1 << 20,
            },
        }
    }
}

/// A `log` or `span` collected while a worker ran, delivered once when the call completes.
#[derive(Debug)]
pub enum WorkerLine {
    Log(String),
    Took(String, Duration),
}

/// Keeps bytes reserved in `SharedBudget` until the value is handed to `Vm` or dropped.
#[derive(Debug)]
pub struct Reservation {
    budget: Arc<SharedBudget>,
    bytes: usize,
}

impl Reservation {
    fn try_new(budget: &Arc<SharedBudget>, bytes: usize) -> Option<Self> {
        budget.try_take(bytes).then(|| Self {
            budget: budget.clone(),
            bytes,
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.budget.give(self.bytes);
    }
}

/// Outcome of one worker call.
#[derive(Debug)]
pub enum WorkerOutcome {
    Ok {
        results: Vec<Value>,
        _reservation: Option<Reservation>,
    },
    Bug(Failure),
}

/// Sent back to the engine thread as a normal event.
#[derive(Debug)]
pub struct WorkerDone {
    pub call: u64,
    pub outcome: WorkerOutcome,
    pub lines: Vec<WorkerLine>,
    pub left_out: usize,
}

/// Callback invoked from a worker thread when a call finishes.
pub type Sink = Arc<dyn Fn(WorkerDone) + Send + Sync>;

/// Estimates the heap bytes of a slice of `Value`s for shared budget accounting.
pub fn value_bytes(values: &[Value]) -> usize {
    fn one(value: &Value) -> usize {
        let own = size_of::<Value>();
        match value {
            Value::Text(s) => own + s.capacity(),
            Value::List(items) => {
                own + items.capacity() * own + items.iter().map(one).sum::<usize>()
            }
            Value::Map(entries) => {
                own + entries.capacity() * size_of::<(Value, Value)>()
                    + entries.iter().map(|(k, v)| one(k) + one(v)).sum::<usize>()
            }
            Value::Record(fields) => {
                own + fields.capacity() * own + fields.iter().map(one).sum::<usize>()
            }
            _ => own,
        }
    }
    values.iter().map(one).sum()
}

struct Job {
    call: u64,
    version: u64,
    module: Arc<Checked>,
    start: String,
    inputs: Vec<Value>,
    reservation: Reservation,
    cancelled: Arc<AtomicBool>,
}

struct State {
    queue: VecDeque<Job>,
    running: HashMap<u64, Arc<AtomicBool>>,
    /// Worker threads currently waiting for a job.
    idle: usize,
    /// Total live worker threads (busy + idle).
    threads: usize,
    closed: bool,
    /// Handles of spawned threads, joined on drop so no thread outlives the pool.
    handles: Vec<JoinHandle<()>>,
}

struct Inner {
    config: Config,
    budget: Arc<SharedBudget>,
    sink: Sink,
    spawned: AtomicUsize,
    state: Mutex<State>,
    wake: Condvar,
}

/// Lazy pool of background worker threads. Spawns nothing until `submit` is called.
pub struct Workers {
    inner: Arc<Inner>,
}

impl Workers {
    pub fn new(config: Config, sink: Sink) -> Self {
        let budget = SharedBudget::new(config.shared_budget);
        Self {
            inner: Arc::new(Inner {
                config,
                budget,
                sink,
                spawned: AtomicUsize::new(0),
                state: Mutex::new(State {
                    queue: VecDeque::new(),
                    running: HashMap::new(),
                    idle: 0,
                    threads: 0,
                    closed: false,
                    handles: Vec::new(),
                }),
                wake: Condvar::new(),
            }),
        }
    }

    /// How many worker threads have been spawned over this pool's lifetime (0 if never used).
    pub fn spawned(&self) -> usize {
        self.inner.spawned.load(Ordering::Relaxed)
    }

    /// Bytes currently held across all worker VMs and queued/in-flight copies.
    pub fn budget_used(&self) -> usize {
        self.inner.budget.used()
    }

    /// Submits a worker call. Returns `Err(Bug::Time)` if the queue is full or `Err(Bug::Memory)` if the shared budget
    /// cannot fit the queued input copies.
    pub fn submit(
        &self,
        call: u64,
        version: u64,
        module: Arc<Checked>,
        start: String,
        inputs: Vec<Value>,
    ) -> Result<(), Bug> {
        let bytes = value_bytes(&inputs);
        let mut state = self.inner.lock();
        if state.closed {
            return Err(Bug::Time);
        }
        if state.queue.len() >= self.inner.config.max_queue {
            return Err(Bug::Time);
        }
        let Some(reservation) = Reservation::try_new(&self.inner.budget, bytes) else {
            return Err(Bug::Memory);
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        state.queue.push_back(Job {
            call,
            version,
            module,
            start,
            inputs,
            reservation,
            cancelled,
        });
        // Prune any threads that exited after an idle timeout.
        let mut i = 0;
        while i < state.handles.len() {
            if state.handles[i].is_finished() {
                let handle = state.handles.swap_remove(i);
                let _ = handle.join();
            } else {
                i += 1;
            }
        }
        if state.idle == 0 && state.threads < self.inner.config.max_threads {
            state.threads += 1;
            self.inner.spawned.fetch_add(1, Ordering::Relaxed);
            let inner = self.inner.clone();
            let handle = thread::Builder::new()
                .name("drip-worker".into())
                .spawn(move || worker_loop(inner))
                .expect("worker thread");
            state.handles.push(handle);
        }
        self.inner.wake.notify_one();
        Ok(())
    }

    /// Cancels a queued or running call, returning whether this pool owned it.
    pub fn cancel(&self, call: u64) -> bool {
        let mut state = self.inner.lock();
        if let Some(at) = state.queue.iter().position(|job| job.call == call) {
            state.queue.remove(at);
            return true;
        }
        if let Some(flag) = state.running.get(&call) {
            flag.store(true, Ordering::Relaxed);
            return true;
        }
        false
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        let handles = {
            let mut state = self.inner.lock();
            state.closed = true;
            state.queue.clear();
            for flag in state.running.values() {
                flag.store(true, Ordering::Relaxed);
            }
            self.inner.wake.notify_all();
            std::mem::take(&mut state.handles)
        };
        for handle in handles {
            let _ = handle.join();
        }
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn worker_loop(inner: Arc<Inner>) {
    crate::background_priority();
    let mut cached: Option<(u64, Vm)> = None;
    let mut next_task: u64 = 1;

    loop {
        let job = {
            let mut state = inner.lock();
            state.idle += 1;
            let mut timed_out = false;
            while state.queue.is_empty() && !state.closed {
                let (guard, wait) = inner
                    .wake
                    .wait_timeout(state, inner.config.idle_timeout)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state = guard;
                if wait.timed_out() && state.queue.is_empty() {
                    timed_out = true;
                    break;
                }
            }
            state.idle -= 1;
            if state.closed || timed_out {
                state.threads -= 1;
                break;
            }
            let job = state.queue.pop_front().expect("queue is non-empty");
            state.running.insert(job.call, job.cancelled.clone());
            job
        };

        // Ensure our cached Vm matches the job's module version.
        if cached.as_ref().is_some_and(|(v, _)| *v != job.version) {
            cached = None;
        }
        let (_, vm) = cached.get_or_insert_with(|| {
            let mut limits = inner.config.limits;
            limits.bytes = limits.bytes.min(inner.config.shared_budget);
            make_vm(
                job.version,
                (*job.module).clone(),
                limits,
                Some(inner.budget.clone()),
            )
        });

        let call = job.call;
        let task_id = next_task;
        next_task += 1;
        let done = run_job(
            vm,
            task_id,
            job,
            inner.config.slice_steps,
            Some(&inner.budget),
        );

        let still_open = {
            let mut state = inner.lock();
            state.running.remove(&call);
            !state.closed
        };
        if still_open && let Some(done) = done {
            (inner.sink)(done);
        }
    }
    // Drop `cached` explicitly so its Vm returns its shared-budget bytes before thread exit.
    drop(cached);
}

/// Runs one worker call synchronously on the current thread (used by `drip replay` so replay spawns no threads).
pub fn run_worker_sync(
    call: u64,
    version: u64,
    module: &Checked,
    start: &str,
    inputs: Vec<Value>,
    limits: Limits,
) -> WorkerDone {
    let (_, mut vm) = make_vm(version, module.clone(), limits, None);
    let mut log = WorkerLog::new(&mut vm);
    let start_id = vm.name(start);
    let mut used = 0u64;
    let outcome = if !vm.begin(1, version, start_id, APP, inputs) {
        WorkerOutcome::Bug(Failure {
            bug: Bug::Stop(0),
            places: Vec::new(),
        })
    } else {
        match Interpreter::run(&mut vm, 1, &mut used, &mut log) {
            Rest::Ask { effect } if vm.text(effect) == WORKER_GAVE => {
                let results = vm.asked(1);
                vm.free(1);
                WorkerOutcome::Ok {
                    results,
                    _reservation: None,
                }
            }
            _ => {
                let failure = vm.failures().pop().map(|it| it.1).unwrap_or(Failure {
                    bug: Bug::Stop(0),
                    places: Vec::new(),
                });
                vm.free(1);
                WorkerOutcome::Bug(failure)
            }
        }
    };
    WorkerDone {
        call,
        outcome,
        lines: log.lines,
        left_out: log.left_out,
    }
}

fn make_vm(
    version: u64,
    module: Checked,
    limits: Limits,
    budget: Option<Arc<SharedBudget>>,
) -> (u64, Vm) {
    let mut vm = Vm::with_budget(limits, budget);
    vm.load(version, module);
    let mut quiet = QuietEngine;
    if !vm.open(APP, 0, 0, 0, &mut quiet) {
        // An unrelated APP state may have a buggy first value; `fill` initializes remaining file-level `let`s.
        let _ = vm.fill(&mut quiet);
    }
    // Discard any failures from initializing unrelated APP states.
    let _ = vm.failures();
    (version, vm)
}

fn run_job(
    vm: &mut Vm,
    task_id: u64,
    job: Job,
    slice_steps: u64,
    budget: Option<&Arc<SharedBudget>>,
) -> Option<WorkerDone> {
    let Job {
        call,
        version,
        start,
        inputs,
        reservation,
        cancelled,
        ..
    } = job;
    if cancelled.load(Ordering::Relaxed) {
        drop(inputs);
        drop(reservation);
        return None;
    }
    let start_id = vm.name(&start);
    let began = vm.begin(task_id, version, start_id, APP, inputs);
    // Input ownership is now inside the VM's heap (counted by `SharedBudget`), so drop the queue reservation.
    drop(reservation);
    if !began {
        let bug = if budget.is_some_and(|b| b.is_over()) {
            Bug::Memory
        } else {
            Bug::Stop(0)
        };
        return (!cancelled.load(Ordering::Relaxed)).then(|| WorkerDone {
            call,
            outcome: WorkerOutcome::Bug(Failure {
                bug,
                places: Vec::new(),
            }),
            lines: Vec::new(),
            left_out: 0,
        });
    }
    if budget.is_some_and(|b| b.is_over()) {
        while vm.clean(usize::MAX) {}
        if budget.is_some_and(|b| b.is_over()) {
            vm.free(task_id);
            while vm.clean(usize::MAX) {}
            return (!cancelled.load(Ordering::Relaxed)).then(|| WorkerDone {
                call,
                outcome: WorkerOutcome::Bug(Failure {
                    bug: Bug::Memory,
                    places: Vec::new(),
                }),
                lines: Vec::new(),
                left_out: 0,
            });
        }
    }
    let mut log = WorkerLog::new(vm);
    let mut used = 0u64;
    let rest = loop {
        if cancelled.load(Ordering::Relaxed) {
            vm.cancel_slice(task_id);
            let _ = vm.clean(usize::MAX);
            return None;
        }
        match vm.run_slice(task_id, slice_steps, &mut used, &mut log) {
            Slice::More => continue,
            Slice::Rest(rest) => break rest,
        }
    };
    if cancelled.load(Ordering::Relaxed) {
        vm.free(task_id);
        let _ = vm.clean(usize::MAX);
        return None;
    }
    let outcome = match rest {
        Rest::Ask { effect } if vm.text(effect) == WORKER_GAVE => {
            let results = vm.asked(task_id);
            vm.free(task_id);
            // Reclaim worker heap garbage immediately before reserving output bytes.
            while vm.clean(usize::MAX) {}
            if let Some(budget) = budget {
                let out_bytes = value_bytes(&results);
                match Reservation::try_new(budget, out_bytes) {
                    Some(res) => WorkerOutcome::Ok {
                        results,
                        _reservation: Some(res),
                    },
                    None => WorkerOutcome::Bug(Failure {
                        bug: Bug::Memory,
                        places: Vec::new(),
                    }),
                }
            } else {
                WorkerOutcome::Ok {
                    results,
                    _reservation: None,
                }
            }
        }
        _ => {
            let failure = vm.failures().pop().map(|it| it.1).unwrap_or(Failure {
                bug: Bug::Stop(0),
                places: Vec::new(),
            });
            vm.free(task_id);
            while vm.clean(usize::MAX) {}
            WorkerOutcome::Bug(failure)
        }
    };
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    Some(WorkerDone {
        call,
        outcome,
        lines: log.lines,
        left_out: log.left_out,
    })
}

/// Minimal `Engine` for initializing `APP` and cleaning up a worker VM.
struct QuietEngine;

impl Hears for QuietEngine {}

impl Engine for QuietEngine {
    fn changes(&mut self, _: Cell, _: u64) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

/// Collects `log` and `span` calls inside a worker body (capped at `MOST_LINES`).
struct WorkerLog {
    log: u32,
    begins: u32,
    ends: u32,
    lines: Vec<WorkerLine>,
    spans: Spans<Instant>,
    left_out: usize,
}

impl WorkerLog {
    fn new(vm: &mut Vm) -> Self {
        Self {
            log: vm.name("log"),
            begins: vm.name("span.begins"),
            ends: vm.name("span.ends"),
            lines: Vec::new(),
            spans: Spans::default(),
            left_out: 0,
        }
    }

    fn push(&mut self, line: WorkerLine) {
        if self.lines.len() < MOST_LINES {
            self.lines.push(line);
        } else {
            self.left_out += 1;
        }
    }
}

impl Hears for WorkerLog {
    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = Told<'_>>) {
        let text = match inputs.next() {
            Some(Told::Text(text)) => text.to_owned(),
            _ => String::new(),
        };
        if effect == self.log {
            self.push(WorkerLine::Log(text));
        } else if effect == self.begins {
            self.spans.began(1, text, Instant::now());
        } else if effect == self.ends
            && let Some((name, began)) = self.spans.ended(1)
        {
            self.push(WorkerLine::Took(name, began.elapsed()));
        }
    }
}

impl Engine for WorkerLog {
    fn changes(&mut self, _: Cell, _: u64) {}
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
mod tests {
    use super::*;
    use drip_code::{Effect, Func, Ins, Module, Op, Start, Type};
    use std::sync::mpsc;

    fn tiny_worker_module() -> Arc<Checked> {
        // worker:main.inc(int) -> returns x + 1 via `worker.gave`
        let module = drip_code::check(Module {
            types: vec![Type::Int],
            records: vec![],
            scopes: vec![],
            states: vec![],
            shapes: vec![],
            effects: vec![Effect {
                name: WORKER_GAVE.into(),
                tells: false,
                inputs: vec![0],
                results: vec![],
            }],
            starts: vec![Start {
                name: "worker:main.inc(int)".into(),
                func: 0,
                after: false,
                every: false,
            }],
            sources: vec![],
            groups: vec![],
            was: vec![],
            ints: vec![],
            nums: vec![],
            texts: vec![],
            funcs: vec![Func {
                inputs: 1,
                lent: vec![false],
                results: vec![],
                inside: false,
                pauses: true,
                sets: false,
                regs: vec![0, 0],
                code: vec![
                    Ins {
                        op: Op::AddIK,
                        a: 1,
                        b: 0,
                        c: 0,
                        k: 1,
                    }, // r1 = r0 + 1
                    Ins {
                        op: Op::Ask,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 0,
                    }, // ask worker.gave(r1)
                    Ins {
                        op: Op::Ret,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 0,
                    },
                ],
            }],
        })
        .unwrap();
        Arc::new(module)
    }

    /// Exercises the full cross-thread hand-over (Mutex, Condvar, Arc<Checked>, SharedBudget,
    /// Reservation, AtomicBool cancel, and Vm execution across threads). Fast enough to run under Miri.
    #[test]
    fn miri_worker_thread_handover_and_shared_budget() {
        let module = tiny_worker_module();
        let (tx, rx) = mpsc::channel();
        let config = Config {
            shared_budget: 2 << 20,
            max_threads: 2,
            max_queue: 4,
            slice_steps: 100,
            idle_timeout: Duration::from_secs(5),
            limits: Limits {
                steps: 10_000,
                depth: 64,
                copies: 10_000,
                bytes: 2 << 20,
                event: 64 << 10,
            },
        };
        let pool = Workers::new(
            config,
            Arc::new(move |done| {
                let _ = tx.send(done);
            }),
        );
        assert_eq!(pool.spawned(), 0);
        assert_eq!(pool.budget_used(), 0);

        for call in 1..=3u64 {
            pool.submit(
                call,
                0,
                module.clone(),
                "worker:main.inc(int)".into(),
                vec![Value::Int((call * 10) as i64)],
            )
            .unwrap();
        }
        assert!(pool.spawned() >= 1 && pool.spawned() <= 2);

        let mut got: Vec<(u64, i64)> = Vec::new();
        for _ in 0..3 {
            let done = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            match done.outcome {
                WorkerOutcome::Ok {
                    results,
                    _reservation,
                } => {
                    assert_eq!(results.len(), 1);
                    let Value::Int(v) = results[0] else {
                        panic!("expected int");
                    };
                    got.push((done.call, v));
                    drop(_reservation);
                }
                WorkerOutcome::Bug(f) => panic!("unexpected bug: {f}"),
            }
        }
        got.sort_unstable();
        assert_eq!(got, vec![(1, 11), (2, 21), (3, 31)]);

        // Oversized input copy is refused by the shared budget before entering the queue.
        let huge = Value::Text("x".repeat(3 << 20));
        assert_eq!(
            pool.submit(
                99,
                0,
                module.clone(),
                "worker:main.inc(int)".into(),
                vec![huge],
            ),
            Err(Bug::Memory)
        );

        let budget = pool.inner.budget.clone();
        drop(pool);
        assert_eq!(budget.used(), 0);
    }
}
