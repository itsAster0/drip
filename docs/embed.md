# Calling Drip from Rust

A server written in Rust can run the same pure Drip functions that an app runs—such as parsers,
validators or calculators—by shipping `drip-embed` (which wraps `drip-vm`) and a compiled module.

## Building an exported module

Pass `--export` to `drip build` with one or more `pub fn` names. No `fn main()` or screen is needed:

```sh
drip build marks.drip out/marks --export read_marks
drip build main.drip out/parsers --export marks.read_marks --export marks.summary
```

- A bare name (`read_marks`) looks in the first file; a dotted path (`marks.read_marks`) looks in any
  loaded file. Inside the module, every export is stored under its full path (`marks.read_marks`).
- Only non-generic `pub fn` and `pub worker fn` declarations outside of scopes can be exported.
- The build refuses any exported function (or anything it calls) that uses effects, screens, views,
  `state`, `saved`, `source`, scopes, `single`, `together`, `else undo`, or another `worker fn`.
  File-level `let` values, `log`, `span`, and mutating a function's own local records are allowed,
  matching [workers](workers.md).
- Inputs and results may use `int`, `num`, `bool`, `text`, `date`, `time`, `duration`, `new` types,
  lists, maps, records, enums, `T?`, and (for the result) `nil` or `T!` / `T!MyError`. Functions,
  views, scopes and native handles are refused.
- `--export` cannot be combined with `--target`: a pure module is target-independent.
- Normal app modules without exports carry no extra bytes and no extra checks.

## Rust interface (`drip-embed`)

`drip-embed` has no dependencies outside `drip-code` and `drip-vm`, and forbids `unsafe`.

```rust
use drip_embed::{CallLimits, Module, PoolConfig, Runtime, Value};

let bytes = std::fs::read("out/marks")?;
let runtime = Runtime::from_bytes(&bytes)?;

let value = runtime.call("marks.read_marks", &[Value::from("Ada,95\nBen,82")])?;
println!("{}", value.to_json());
```

### Loading and inspecting a module

- `Module::from_bytes(bytes: &[u8]) -> Result<Module, LoadError>` decodes, verifies bytecode, and
  confirms the module is pure.
- `Module::from_checked(checked: Checked) -> Result<Module, LoadError>` validates an already-checked
  module.
- `Module::functions(&self) -> Vec<FunctionInfo<'_>>` and `Module::function(&self, name: &str)`
  list exported paths and their input, result, and error shapes.

### Running calls safely

- `Runtime::new(module)` / `Runtime::with_config(module, PoolConfig)` / `Runtime::from_bytes(bytes)`
  owns a bounded worker pool (`drip_vm::workers::Workers`). `Runtime` is `Send + Sync` and can be
  shared across threads or web handlers inside an `Arc<Runtime>`.
- `Runtime::call(&self, name: &str, args: &[Value]) -> Result<Value, CallError>` runs with the
  pool's default `CallLimits`.
- `Runtime::call_with(&self, name: &str, args: &[Value], limits: CallLimits) -> Result<Value, CallError>`
  enforces per-call limits:
  - `steps`: maximum VM steps (loops, calls, bulk string/list operations).
  - `memory`: maximum heap and packed border bytes for this call.
  - `depth`: maximum call stack depth.
  - `copies`: maximum copy-on-write and border copies.
- `Runtime::call_with_logs(&self, name: &str, args: &[Value], limits: CallLimits) -> Result<Output, CallError>`
  also returns any `log` and `span` output from the call.
- `PoolConfig` bounds server-wide resources:
  - `threads`: worker threads (each keeps its own isolated `Vm`; nothing is shared across threads).
  - `waiting`: maximum queued calls; additional callers receive `CallError::Busy` immediately.
  - `memory`: shared byte ceiling across all worker heaps and queued copies.
  - `piece`: steps per slice before checking cancellation.
  - `idle`: how long an idle worker thread stays alive.
- A Drip bug, infinite loop, or memory overrun fails only that call and leaves the pool healthy for
  subsequent requests. If a call mutates a record held by a file-level `let`, that worker's VM is
  rebuilt before its next call so `let` values stay clean.

### Replacing the module without a restart

- `Runtime::replace(&self, module: Module) -> u64` and `Runtime::replace_bytes(&self, bytes: &[u8]) -> Result<u64, LoadError>`
  swap the active module atomically and return the new version number.
- `replace_bytes` decodes and validates the new bytes before swapping; an invalid module returns
  `Err(LoadError)` and leaves the running module untouched.
- Calls already in flight keep their `Arc<Checked>` and version number and finish cleanly on the
  version they started with. New calls run on the new version, and each worker drops its old VM
  before running its next call on the new version.

## Values and JSON

`Value` is a plain Rust tree with no `serde` dependency:

| Drip type | Rust `Value` | JSON (`Value::to_json`) |
|---|---|---|
| `nil` / `T?` missing | `Value::Nil` | `null` |
| `bool` | `Value::Bool(bool)` | `true` / `false` |
| `int` | `Value::Int(i64)` | `42` |
| `num` | `Value::Num(f64)` | `1.5` (`null` for `NaN`/`inf`) |
| `text` | `Value::Text(String)` | `"..."` |
| `date` | `Value::Date(i64)` (days since `1970-01-01`) | `"2026-12-24"` |
| `time` | `Value::Time(i64)` (ms since Unix epoch) | `"2026-12-24T18:45:00Z"` |
| `duration` | `Value::Duration(i64)` (signed ms) | `5000` |
| `[T]` | `Value::List(Vec<Value>)` | `[...]` |
| `[K: V]` | `Value::Map(Vec<(Value, Value)>)` (keeps order) | `{"k":v}` |
| `type` / `value type` | `Value::Record(BTreeMap<String, Value>)` (by field name) | `{"field":v}` |
| `enum` | `Value::Enum { case: String, values: Vec<Value> }` | `"Case"` or `{"Case":[...]}` |

`new` types (such as `type CourseId = new text`) use their underlying primitive `Value`.

### Wrong shapes and errors

A mismatched value never panics; it returns a typed `CallError`:

- `CallError::NotFound(name)` — no exported function with that path.
- `CallError::WrongArity { function, expected, got }` — wrong argument count.
- `CallError::Shape { path, expected, got }` — wrong type, missing or unknown record field, unknown
  enum case, wrong enum payload count, duplicate map key, or nesting deeper than `100`.
- `CallError::Failed(DripError)` — the Drip function returned an explicit `fail(...)` (`T!` or
  `T!MyError`), carrying `kind`, `case`, `values`, and optional `message`.
- `CallError::StepLimit(Failure)` — step or copy limit reached (including endless loops).
- `CallError::MemoryLimit(Failure)` — per-call or shared pool memory limit reached.
- `CallError::DepthLimit(Failure)` — call stack or value nesting depth reached.
- `CallError::Bug(Failure)` — another runtime bug (index out of range, division by zero, overflow).
- `CallError::Busy` — worker queue is full (`PoolConfig::waiting`).
- `CallError::Cancelled` — call was cancelled or runtime dropped before completion.

## What works and what doesn't

Works:
- Pure Drip code, standard library helpers (`text`, `list`, `map`, `date`, `time`, `duration`),
  `made by` plugins that compile to pure code (such as `plugins/json.drip`), file-level `let`s,
  local mutable records, `log` and `span`.
- Returning `T!` and custom error enums `T!MyError` as typed `CallError::Failed(DripError)`.
- Sharing one `Arc<Runtime>` across concurrent request handlers and hot-swapping modules.

Doesn't work (refused at build or load time):
- Effects (HTTP, storage, clock, random, language/locale, native plugins), screens, views, `state`,
  `saved`, `source`, scopes, `single fn`, `together`, `else undo`, and nested `worker fn` calls.
- Passing or returning functions, views, scopes, or native handles.
- Record `rule` checks are not re-run when Rust constructs a `Value::Record` directly; validate in
  Drip when taking untrusted structured input.
- Every field of a `Value::Record` passed from Rust must be provided explicitly by name; Drip field
  defaults are not evaluated at the host border.

## Axum example

[`samples/server_axum`](../samples/server_axum) is a standalone Cargo crate (outside the workspace
dependencies) that loads a compiled Drip parser module into `Arc<Runtime>` and serves a `POST /parse`
route over HTTP.

```sh
# Build the Drip module from samples/server_axum/parsers/ledger.drip
drip build samples/server_axum/parsers/ledger.drip samples/server_axum/out/ledger --export parse_csv

# Run the HTTP integration test
cargo test --manifest-path samples/server_axum/Cargo.toml

# Run the server on 127.0.0.1:3000
cargo run --manifest-path samples/server_axum/Cargo.toml -- samples/server_axum/out/ledger
```

## Measurements

Parsing a 20-row CSV payload (`account, amount, YYYY-MM-DD` into 20 `Row` records, 4,776-byte
compiled module) on an 8-core cloud machine with `cargo run --release -p drip-embed --example bench`:

| Workers | Concurrent callers | Total calls | Throughput | Average time per call |
|---:|---:|---:|---:|---:|
| 1 | 1 | 5,000 | 13,557 calls/s | 73.8 µs |
| 4 | 4 | 20,000 | 42,600 calls/s | 23.5 µs |
| 8 | 8 | 40,000 | 60,706 calls/s | 16.5 µs |
| 8 | 16 | 40,000 | 89,280 calls/s | 11.2 µs |

Each worker thread reuses its loaded `Vm` between calls, so there is no per-call module load or
startup cost. Under concurrent callers:

- At most `PoolConfig::threads` VMs run at once, so CPU and heap stay bounded regardless of request
  fan-in.
- At most `PoolConfig::waiting` calls queue for a worker; further callers get `CallError::Busy`
  immediately rather than piling up unbounded memory.
- Every call is bounded by its own `CallLimits` (`steps`, `memory`, `depth`, `copies`) plus the
  pool-wide `PoolConfig::memory` ceiling.
- Calling `Runtime::replace` / `Runtime::replace_bytes` while requests are in flight lets active
  calls finish on their starting version while new requests run on the new version.
