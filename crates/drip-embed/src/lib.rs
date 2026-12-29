//! Calls pure exported Drip functions from Rust with per-call limits, thread safety and hot reload.
#![forbid(unsafe_code)]

mod convert;
mod error;
mod value;

pub use error::{CallError, DripError, LoadError};
pub use value::{Value, format_date, format_time};

use drip_code::needs::WORKER_GAVE;
use drip_code::{Bug, Checked, Op};
use drip_vm::workers::{Call, Config, Done, Line, StartError, Workers};
use drip_vm::{Failure, Limits};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, mpsc};
use std::time::Duration;

/// Limits enforced on a single call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallLimits {
    /// Maximum VM steps (loops, calls, bulk string/list operations).
    pub steps: u64,
    /// Maximum heap and packed border bytes for this call.
    pub memory: usize,
    /// Maximum call stack depth.
    pub depth: u32,
    /// Maximum copy-on-write and border copies.
    pub copies: u64,
}

impl Default for CallLimits {
    fn default() -> Self {
        Self {
            steps: 10_000_000,
            memory: 16 << 20,
            depth: 1_000,
            copies: 10_000_000,
        }
    }
}

/// Configuration for a [`Runtime`] worker pool.
#[derive(Clone, Debug)]
pub struct PoolConfig {
    /// Number of worker threads (minimum 1). Defaults to available CPU parallelism.
    pub threads: usize,
    /// Maximum queued calls before new callers receive [`CallError::Busy`].
    pub waiting: usize,
    /// Total memory budget shared across all worker threads and queued copies, in bytes.
    pub memory: usize,
    /// Default per-call limits used by [`Runtime::call`].
    pub default_limits: CallLimits,
    /// Steps executed per slice before checking cancellation.
    pub piece: u64,
    /// How long an idle worker thread stays alive.
    pub idle: Duration,
}

impl Default for PoolConfig {
    fn default() -> Self {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            threads,
            waiting: 64,
            memory: 64 << 20,
            default_limits: CallLimits::default(),
            piece: 2_000_000,
            idle: Duration::from_secs(30),
        }
    }
}

/// Signature of one exported Drip function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionInfo<'a> {
    pub name: &'a str,
    pub inputs: Vec<(&'a str, String)>,
    pub result: Option<String>,
    pub error: Option<String>,
}

/// A `log` or `span` entry emitted during a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogLine {
    Log(String),
    Span { name: String, elapsed: Duration },
}

/// Result of [`Runtime::call_with_logs`].
#[derive(Clone, Debug)]
pub struct Output {
    pub value: Value,
    pub logs: Vec<LogLine>,
    pub dropped_logs: usize,
}

/// A decoded, verified, pure Drip module ready to load into a [`Runtime`].
#[derive(Clone, Debug)]
pub struct Module(Arc<Checked>);

impl Module {
    /// Decodes, checks and validates a compiled module from bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LoadError> {
        let raw = drip_code::decode(bytes)?;
        let checked = drip_code::check(raw)?;
        Self::from_checked(checked)
    }

    /// Validates that an already-checked module is pure and embeddable.
    pub fn from_checked(checked: Checked) -> Result<Self, LoadError> {
        verify_pure(&checked)?;
        Ok(Self(Arc::new(checked)))
    }

    /// Lists all exported functions in sorted path order.
    pub fn functions(&self) -> Vec<FunctionInfo<'_>> {
        self.0.exports.iter().map(|exp| self.info(exp)).collect()
    }

    /// Looks up one exported function by path.
    pub fn function(&self, name: &str) -> Option<FunctionInfo<'_>> {
        lookup(&self.0, name).map(|exp| self.info(exp))
    }

    fn info<'a>(&'a self, exp: &'a drip_code::Exported) -> FunctionInfo<'a> {
        FunctionInfo {
            name: &exp.name,
            inputs: exp
                .inputs
                .iter()
                .map(|(n, shape)| (n.as_str(), convert::describe_shape(&self.0, *shape)))
                .collect(),
            result: exp.result.map(|s| convert::describe_shape(&self.0, s)),
            error: exp.error.map(|s| convert::describe_shape(&self.0, s)),
        }
    }
}

fn lookup<'a>(module: &'a Checked, name: &str) -> Option<&'a drip_code::Exported> {
    let index = module
        .exports
        .binary_search_by(|exp| exp.name.as_str().cmp(name))
        .ok()?;
    Some(&module.exports[index])
}

fn verify_pure(module: &Checked) -> Result<(), LoadError> {
    if module.exports.is_empty() {
        return Err(LoadError::NotPure("module has no exports".into()));
    }
    if !module.scopes.is_empty() {
        return Err(LoadError::NotPure("module defines scopes".into()));
    }
    if !module.sources.is_empty() {
        return Err(LoadError::NotPure("module defines sources".into()));
    }
    for state in &module.states {
        if state.scope != 0 || state.saved.is_some() {
            return Err(LoadError::NotPure(format!(
                "module has non-constant state `{}`",
                state.name
            )));
        }
    }
    for effect in &module.effects {
        let name = effect.name.as_str();
        if !matches!(
            (name, effect.tells),
            (WORKER_GAVE, false) | ("log" | "span.begins" | "span.ends", true)
        ) {
            return Err(LoadError::NotPure(format!("module uses effect `{name}`")));
        }
    }
    // Only a wrapper's own worker.gave was checked against its export. A callee must
    // never be able to supply a different result with the same number of slots.
    let wrappers: HashSet<_> = module
        .exports
        .iter()
        .map(|e| module.starts[e.start as usize].func as usize)
        .collect();
    if module
        .values
        .iter()
        .flat_map(|v| &v.cases)
        .any(|c| wrappers.contains(&(c.func as usize)))
    {
        return Err(LoadError::NotPure(
            "an export start is a function value".into(),
        ));
    }
    for (at, func) in module.funcs.iter().enumerate() {
        for ins in &func.code {
            match ins.op {
                Op::Call if wrappers.contains(&(ins.k as usize)) => {
                    return Err(LoadError::NotPure("a call enters an export start".into()));
                }
                Op::Ask
                    if module.effects[ins.k as usize].name == WORKER_GAVE
                        && !wrappers.contains(&at) =>
                {
                    return Err(LoadError::NotPure(
                        "a callee returns through worker.gave".into(),
                    ));
                }
                Op::SetS | Op::AddS => {
                    return Err(LoadError::NotPure("module writes to state".into()));
                }
                Op::Open
                | Op::Close
                | Op::Forget
                | Op::Current
                | Op::Outer
                | Op::KeyS
                | Op::Single
                | Op::Together
                | Op::Undo
                | Op::Quit
                | Op::Now => {
                    return Err(LoadError::NotPure(format!(
                        "module uses impure instruction `{:?}`",
                        ins.op
                    )));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

struct Active {
    version: u64,
    module: Arc<Checked>,
}

type Waiters = Arc<Mutex<HashMap<u64, mpsc::Sender<Done>>>>;

/// Thread-safe worker pool that runs exported Drip functions and supports hot module replacement.
pub struct Runtime {
    active: RwLock<Active>,
    workers: Workers,
    waiters: Waiters,
    next_call: AtomicU64,
    default_limits: CallLimits,
    pool_memory: usize,
}

impl Runtime {
    /// Starts a runtime with default [`PoolConfig`] for `module`.
    pub fn new(module: Module) -> Self {
        Self::with_config(module, PoolConfig::default())
    }

    /// Starts a runtime with custom [`PoolConfig`].
    pub fn with_config(module: Module, config: PoolConfig) -> Self {
        let pool_memory = config.memory;
        let pool_limits = Limits {
            steps: config.default_limits.steps.max(1),
            depth: 10_000,
            copies: config.default_limits.copies.max(1),
            bytes: pool_memory,
            event: 1 << 20,
        };
        let worker_cfg = Config {
            limits: pool_limits,
            threads: config.threads.max(1),
            waiting: config.waiting,
            piece: config.piece.max(1),
            idle: config.idle,
            begins: || (),
        };
        let waiters: Waiters = Arc::new(Mutex::new(HashMap::new()));
        let sink_waiters = waiters.clone();
        let sink = Arc::new(move |done: Done| {
            let waiter = sink_waiters
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&done.call);
            if let Some(waiter) = waiter {
                let _ = waiter.send(done);
            }
        });
        Self {
            active: RwLock::new(Active {
                version: 1,
                module: module.0,
            }),
            workers: Workers::new(worker_cfg, sink),
            waiters,
            next_call: AtomicU64::new(1),
            default_limits: config.default_limits,
            pool_memory,
        }
    }

    /// Decodes, validates and starts a runtime with default [`PoolConfig`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LoadError> {
        Ok(Self::new(Module::from_bytes(bytes)?))
    }

    /// Lists exported function paths of the currently active module.
    pub fn functions(&self) -> Vec<String> {
        let guard = self.active.read().unwrap_or_else(PoisonError::into_inner);
        guard
            .module
            .exports
            .iter()
            .map(|e| e.name.clone())
            .collect()
    }

    /// Returns whether the currently active module exports `name`.
    pub fn has(&self, name: &str) -> bool {
        let guard = self.active.read().unwrap_or_else(PoisonError::into_inner);
        lookup(&guard.module, name).is_some()
    }

    /// Current module version (starts at 1, increments on each replacement).
    pub fn version(&self) -> u64 {
        self.active
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .version
    }

    /// Calls an exported function by path using the pool's default [`CallLimits`].
    pub fn call(&self, name: &str, args: &[Value]) -> Result<Value, CallError> {
        self.call_with(name, args, self.default_limits)
    }

    /// Calls an exported function by path with explicit per-call [`CallLimits`].
    pub fn call_with(
        &self,
        name: &str,
        args: &[Value],
        limits: CallLimits,
    ) -> Result<Value, CallError> {
        Ok(self.call_with_logs(name, args, limits)?.value)
    }

    /// Calls an exported function by path with explicit per-call [`CallLimits`], also returning
    /// any `log` and `span` lines produced.
    pub fn call_with_logs(
        &self,
        name: &str,
        args: &[Value],
        limits: CallLimits,
    ) -> Result<Output, CallError> {
        // Snapshot the active module version so replacement cannot affect this in-flight call.
        let (version, module) = {
            let guard = self.active.read().unwrap_or_else(PoisonError::into_inner);
            (guard.version, guard.module.clone())
        };
        let export = lookup(&module, name).ok_or_else(|| CallError::NotFound(name.to_owned()))?;
        let start_name = module.starts[export.start as usize].name.clone();
        let memory = limits.memory.min(self.pool_memory);
        let packed_in = convert::pack_args(&module, export, args, memory)?;
        // The VM counts copies made by the script and its result. Charge the input here,
        // including list items, map entries, row fields and eight-byte units of text.
        let copied = packed_in.words.len() - packed_in.roots.len() + packed_in.texts.len() / 8;
        let copies = limits.copies.checked_sub(copied as u64).ok_or_else(|| {
            CallError::StepLimit(Failure {
                bug: Bug::Copies,
                places: Vec::new(),
            })
        })?;
        let call_id = self.next_call.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        self.waiters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(call_id, sender);

        let vm_limits = Limits {
            steps: limits.steps,
            depth: limits.depth,
            copies,
            bytes: memory,
            event: 1 << 20,
        };
        let call = Call {
            call: call_id,
            version,
            module: module.clone(),
            start: start_name,
            inputs: Ok(Box::new(packed_in)),
            limits: Some(vm_limits),
        };

        if let Err(err) = self.workers.try_start(call) {
            self.waiters
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&call_id);
            return Err(match err {
                StartError::QueueFull => CallError::Busy,
                StartError::Memory | StartError::NoThread => CallError::MemoryLimit(Failure {
                    bug: Bug::Memory,
                    places: Vec::new(),
                }),
                StartError::Bug(bug) => map_failure(Failure {
                    bug,
                    places: Vec::new(),
                }),
            });
        }

        let done = receiver.recv().map_err(|_| CallError::Cancelled)?;
        let packed_out = done.result.map_err(map_failure)?;
        let value = convert::unpack_result(&module, export, &packed_out, memory)?;
        let logs = done
            .lines
            .into_iter()
            .map(|line| match line {
                Line::Log(text) => LogLine::Log(text),
                Line::Took(name, elapsed) => LogLine::Span { name, elapsed },
            })
            .collect();
        Ok(Output {
            value,
            logs,
            dropped_logs: done.left_out,
        })
    }

    /// Atomically replaces the active module without restarting the pool.
    ///
    /// Calls already in flight finish on the version they started with. Subsequent calls run on the
    /// new module, and worker threads drop their old VM before running on the new version.
    /// Returns the new version number.
    pub fn replace(&self, module: Module) -> u64 {
        let mut guard = self.active.write().unwrap_or_else(PoisonError::into_inner);
        let next = guard.version + 1;
        *guard = Active {
            version: next,
            module: module.0,
        };
        next
    }

    /// Decodes, validates and replaces the active module from bytes.
    /// If validation fails, the running module is left unchanged.
    pub fn replace_bytes(&self, bytes: &[u8]) -> Result<u64, LoadError> {
        let module = Module::from_bytes(bytes)?;
        Ok(self.replace(module))
    }

    /// Number of currently live worker threads.
    pub fn threads(&self) -> usize {
        self.workers.threads()
    }

    /// Bytes currently held across all worker threads and queued copies.
    pub fn held_bytes(&self) -> usize {
        self.workers.held()
    }
}

fn map_failure(failure: Failure) -> CallError {
    match failure.bug {
        Bug::Time | Bug::Copies => CallError::StepLimit(failure),
        Bug::Memory => CallError::MemoryLimit(failure),
        Bug::Depth => CallError::DepthLimit(failure),
        _ => CallError::Bug(failure),
    }
}
