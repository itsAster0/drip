# Workers

A worker runs a pure Drip function on another thread, so heavy parsing or sorting doesn't hold up taps, scrolling or frames.

## Measurements first

Measured on a cloud machine with a 4-core AMD EPYC processor (`cargo run --release -p drip-compiler --example workers_measure`). A mid-range phone is several times slower (about 3 to 5 times), and a frame has 16.7 ms at 60 Hz or 8.3 ms at 120 Hz. Medians of 12 rounds unless noted.

### List work (`trials/speed/list.drip`)

| Operation | 10,000 rows (ms) | 100,000 rows (ms) | On a phone (est.) |
|---|---:|---:|---|
| `total` (`SumF`) | 0.01 | 0.05 | < 0.3 ms |
| `count_open` / `still_open` / `largest` | 0.05–0.07 | 0.50–0.93 | 0.2–4 ms |
| `search` (two text fields) | 0.39 | 3.98 | 1.2–20 ms |
| `by_day` / `by_amount` (`SortL`) | 0.23–0.34 | 3.82–3.95 | 1–20 ms |
| `by_name` (`SortL` on text) | 0.96 | 17.32 | 3–87 ms |
| `by_shop` (map aggregation) | 0.36 | 3.57 | 1–18 ms |

### JSON (`plugins/json.drip`, 8-field `Course`)

| Records | JSON size | `encode` (ms) | `decode` (ms) | On a phone (est.) | Android 128 MB limit |
|---:|---:|---:|---:|---|---|
| 1,000 | 141 kB | 1.15 | 8.00 | 25–40 ms | OK |
| 10,000 | 1.44 MB | 12.46 | 51.90 | 155–260 ms | OK |
| 50,000 (3 rounds) | 7.2 MB | 68.64 | 278.89 | 840–1,400 ms | OK |
| 100,000 | 14.7 MB | — | > 45 s (GC near limit) | — | Exceeded (`split("\"")` makes ~2.4M strings) |

### Does pausing between steps solve it?

Chunked search in `Live<Vm>` with `wait(0ms)` every N rows (median of 5 rounds):

| Rows | Chunk size | Pauses | Total (ms) | Longest chunk (ms) | Interleaved tap (ms) |
|---:|---:|---:|---:|---:|---:|
| 10,000 | none | 0 | 0.36 | 0.36 | — |
| 10,000 | 1,000 | 9 | 0.42 | 0.05 | 0.000 |
| 100,000 | none | 0 | 3.52 | 3.52 | — |
| 100,000 | 1,000 | 99 | 4.16 | 0.06 | 0.000 |
| 100,000 | 5,000 | 19 | 4.19 | 0.23 | 0.001 |

Pausing works well for a plain `for` loop that searches a list. It does **not** solve the real blockers:

1. **`json.decode` and other pure-Drip parsers** (`plugins/json.drip`, `plugins/html.drip`): decoding 10,000 records blocks the engine thread for 52 ms on the server (~160–260 ms on a phone), and 50,000 records for 279 ms (~1 s on a phone). `json.decode` is generated pure Drip and begins with `from.split("\"")`; making it pause would force every caller to pause and move hundreds of thousands of strings out of the arena on each pause.
2. **Atomic VM instructions**: `SortL` on 100,000 texts blocks for 17.3 ms on the server (~52–87 ms on a phone) in a single instruction and cannot yield. Rewriting sort as a chunked Drip loop gives up `SortL`'s 8–20x speedup.
3. **Mutable records across pauses**: a `for` loop that yields with `wait(0ms)` lets other events mutate records mid-pass. A worker works on an isolated copy.

### Copy cost across the worker border

Time spent on the engine thread to copy values out (`Ask`) and back in (`answer`):

| Workload | Copy out (ms) | Copy in (ms) | Engine thread total (ms) | vs running on engine thread |
|---|---:|---:|---:|---|
| 10,000 `Expense` -> `[int]` | 1.37 | 0.22 | 1.59 | Slower than `search` (0.39) and `by_name` (0.96) |
| 10,000 `Expense` -> `[Expense]` | 1.37 | 2.31 | 3.68 | Slower than `by_name` (0.96) |
| 100,000 `Expense` -> `[int]` | 8.47 | 1.33 | 9.80 | Faster than `by_name` (17.32), still heavy |
| 100,000 `Expense` -> `[Expense]` | 8.47 | 23.49 | 31.96 | Slower than `by_name` (17.32) |
| 1.44 MB JSON `text` -> 10,000 `Course` | 0.06 | 4.77 | **4.83** | **11x less blocking** than `decode` (51.90) |
| 141 kB JSON `text` -> 1,000 `Course` | 0.01 | 0.38 | **0.39** | **20x less blocking** than `decode` (8.00) |

Workers pay off when the input or output is compact relative to the compute (decoding JSON/HTML, filtering or summarising parsed payloads, scoring, diffing). They do **not** pay off for copying 10,000 records just to do a 0.4 ms filter.

### Startup time and memory per worker

The interpreter's heap uses `Rc`, so nothing of it can cross threads. Each worker owns its own `Vm` with its own copy of the module's code and texts. Measured in clean processes (32 VMs each):

| App | Encoded | Funcs / ins | Texts | `clone + Vm::new` | `thread + clone + Vm::new` | RSS / worker (idle) | RSS / worker (after 1 run) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Small (121 lines) | 23.6 kB | 76 / 1,965 | 26 (290 B) | 0.067 ms | 0.196 ms | 221 kB | 226 kB |
| Large (9,077 lines) | 331 kB | 893 / 27,707 | 250 (12 kB) | 0.651 ms | 1.159 ms | 1.14 MB | 1.28 MB |

### Verdict

**Worth building**, with a small, lazy pool:
- **0 workers at startup** so apps without workers pay nothing in time or memory.
- **At most 4 worker threads**, created on demand, so memory stays bounded (~5 MB idle on a large app).
- **Keep warm workers for 30 s, then drop them** so bursts reuse the 1.2 ms startup while idle memory (including the retained 1 MB event arena) is reclaimed.

## Design

### Language

```
worker fn parse_courses(raw: text) -> [Course]! {
  return json.decode(raw)
}

fn load() -> [Course]! {
  let page = Http.get("/courses") else fail
  return parse_courses(page.body)
}
```

- `worker` is a contextual word only before `fn` (like `single` and `word`), so `let worker = 1` stays valid. `pub worker fn` exports it.
- A `worker fn` has no state of its own and can't be `in Scope`, `single`, or `word`.
- **Inside its body:** pure Drip only. It may read top-level `let` constants and call pure functions (including `made by` functions such as `json.decode`), and may call `log` / `span`. It cannot pause, read or change `state`/`saved`/`source`, or call effects.
- **At the call site:** calling a `worker fn` **may pause** (like an effect). So it cannot be called while drawing, in a file `let`, in a `rule`, in a first value, or in `fresh for`; the W01 old-value-after-pause warning applies; `together(...)` runs several worker calls in parallel; and `timeout(5s) { .. }` cancels one that takes too long.
- **Copyable types only:** every input and the result (including the ok value and error enum of a `T!`) must pass the `Save` copyability check. Functions, views, looks, scopes, and handles are refused at build time. Generic `<T>` inputs require `Save`.
- **Private values:** `private` is preserved on both inputs and results by the type checker. Inside the worker body a private input cannot be logged or returned as plain text; outside, the result stays private; and in `Replay`, the lowered effect carries the ` ~` privacy marks so recorded worker answers hide private slots.
- **Records are copied as values:** two references to the same record in one call become separate copies in the worker, and a cyclic structure deeper than `Value::DEEPEST` (100) is `Bug::Depth` on the way in or out.

### Lowering (module format 8 unchanged)

No new instructions, no change to the module format (stays 8), no change to `drip-vm`, `model/`, or Kotlin messages:

1. The body lowers as an ordinary pure `Func`.
2. A wrapper `Start` named `worker:<path>(<types>)` (no spaces) takes the same inputs, calls the body, and executes `Ask` on effect `worker.gave` with the results.
3. Each call site lowers to `Ask` on effect `worker:<path>(<types>)` (with ` ~` privacy marks appended after a space when any result slot is private).
4. `own_effects()` includes `"worker"`, and `Built::asks()` maps any `worker:...` effect to `"worker"` (skipping `"worker.gave"`). So an app build without worker support refuses releases that use a `worker fn`, while apps without workers add nothing to their build list or module.

### Runtime

`Workers` lives in `crates/drip-android/src/workers.rs` (shared by `drip-android` and `crates/drip` for `drip test` and `drip run`):

- **Lazy:** `App` creates no worker pool until a `worker:` effect is called.
- **Pool:** up to 4 threads (at most `available_parallelism - 1`, clamped to `1..=4`), spawned only when all current threads are busy and a job is queued. Idle threads exit after 30 s, dropping their `Vm` and arena.
- **Queue limit:** at most 64 waiting calls. A call beyond that fails immediately so a loop cannot exhaust memory with queued copies.
- **Per-call limits:** `steps: 100_000_000`, `depth: 1_000`, `copies: 100_000_000`, `bytes: 64 << 20` (64 MB), `event: 1 << 20` (1 MB).
- **Normal event back:** when a worker finishes, it sends `News::Answer { call, results }` through `Inbox`. So `Live`, `compare-live`, and `Replay` treat it like any other effect answer.
- **Worker bug stops the caller:** if a worker hits a `Bug` (`Range`, `Time`, `Memory`, `Depth`, `Overflow`, `DivZero`, `Stop`), it sends an internal `WorkerBug { call, failure }` event to `Inbox`. If `call` is still waiting, `App` reports the bug (`Trouble`, `Bugs`, `Replay`) and calls `Live::fail_call(out, call)` to end the waiting event with `End::Bug` (propagating to `together` and `single fn` callers). No values are in `Failure`, so nothing private leaks.
- **Cancellation:** on `Out::Cancel { call }` (scope closed, `together` cancelled, `timeout`, or version swap), a queued job is removed immediately and never runs; a running job is marked cancelled and its result or bug is dropped when it finishes. Because `steps` bounds every call, a cancelled worker always ends on its own without modifying `drip-vm`.
- **New version / live edit:** `App` tracks `Arc<Checked>` for each loaded version (at most 2, matching `Live`). Each job carries the `(version, Arc<Checked>)` of the task that started it. Each pooled worker keeps `(version, Vm)` and swaps its `Vm` lazily if a job has a different version. So a worker already running on version 0 finishes cleanly on version 0 while new calls run on version 1.
- **Replay:** `drip replay` runs `App` with no worker pool (`workers: None`) and feeds recorded `answer worker:...` lines deterministically without threads. A worker bug is recorded as `fail worker:... <nth>` so replay reproduces it too.
- **Tests:** `drip test` runs real `worker fn` calls through the same `Workers` pool (waiting for in-flight workers before advancing simulated `Clock`), while still allowing `answer(my_worker, ..)` overrides when a test wants to stub or delay one.

## Decisions

| Question | Decision | Reason |
|---|---|---|
| Syntax | `worker fn` (not `worker Name { fn .. }`) | Workers hold no state; matches `single fn` and `word fn`; no new block kind |
| Module format | Keep format 8 (effect + start + `worker.gave`) | Zero changes to `drip-vm`, `drip-code` format, `model/`, or Kotlin wire |
| Pool size & lifetime | Lazy, max 4 threads, 30 s idle timeout | 0 cost when unused; ~5 MB worst-case idle memory on a 10k-line app; avoids 1.2 ms startup on bursts |
| Cancellation while running | Drop queued immediately; drop result/bug when running call finishes | Avoids touching `drip-vm` while `steps` already bounds every run |
| Copyability | Reuse `Save` rules | Same types that can leave memory (`saved`); refuses functions, views, scopes, handles |
| Replay | Record as normal `Ask` / `answer` (and `fail` on bug) | Deterministic replay with zero threads and automatic ` ~` privacy redaction |

## What can go wrong and how it is tested

| Risk | Test |
|---|---|
| Two threads share a record | Mutate input record on caller after calling worker, and mutate inside worker: neither sees the other's change |
| Uncopyable type accepted | Compiler refuses function, view, scope, handle, and unbounded `<T>` as input or result of `worker fn` |
| Private value leaks | `private text` in/out stays private in worker body, caller, replay file (`hidden`), and bug text |
| Worker has a bug (`xs[99]`) | Stops calling event (`End::Bug`), reports failure, undoes/cancels `together` siblings; other events go on |
| Worker never ends (`while true {}`) | Hits `Bug::Time`, stops caller event, worker thread remains reusable for next call |
| Worker exceeds memory limit | Hits `Bug::Memory` under a small limit, stops caller event, main app heap unaffected |
| Scope closes while worker runs | Call is cancelled (`Out::Cancel`); late result or bug is dropped and never mutates new account |
| Many worker calls at once | 20 concurrent calls all complete across the capped pool of 4; exceeding queue cap (64) fails cleanly |
| New release / edit while worker runs | Version 0 worker finishes or is cancelled cleanly while version 1 calls run new code |
| Replay | Record an app with a worker call (normal + private + bug) and replay deterministically without threads |
| App without workers | Zero worker threads spawned, no `"worker"` feature required in release list |
