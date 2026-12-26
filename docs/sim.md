# Search for bad timing, `drip sim`

`drip sim app.drip` starts from the tests of an app (they know the answers of its effects) and runs the app many times in other orders to find timing, order and restart bugs. It runs only on the computer: a phone gets no byte of it.

```
drip sim app.drip [test] [--seed <n>] [--runs <n>] [--time <dur>] [--replay <dir>] [--json]
```

```
fault always: "likes match" (main.drip:82) in test "likes a post", seed 14
  1. open Feed (main.drip:54)
  2. tap "Like" (main.drip:61) -> asks Http.post (main.drip:28)
  3. tap "Like" again (main.drip:61) before Http.post at main.drip:28 answers -> asks Http.post #2
  4. Http.post #1 (main.drip:28) fails with .Offline
  main.drip:83:3: This is false
    Left:  2
    Right: 1
  Replay: drip replay /tmp/drip-sim-14-1.txt main.drip

200 runs of 3 tests (seed 1): 1 fault
```

Ends with 0 when no faults are found, and 1 when any are.

## What may go wrong

Every perturbation can happen on a real Android phone. A finding that can't happen on a phone is worse than none, so each has a guardrail.

| Name | What it does | Why it happens on a phone | Guardrail |
|---|---|---|---|
| `slow` | Holds an in-flight effect answer for a simulated delay (50ms–30s) | Slow networks, servers or disk work | Only effects that pause; `Clock.now` and `Random` stay instant |
| `order` | Delivers a later in-flight effect answer before an earlier one | Parallel requests and jobs finish in any order | Only among concurrently open calls; cancelled calls are dropped |
| `fail` | Fails a `T!` or `T!E` call instead of returning the test's answer | Lost signal, timeout, denial, full disk, 5xx | Only error cases declared by the effect's error type or plugin `Sim` rule |
| `tap` | Taps a visible enabled control again mid-request, or taps another | Impatient users tap twice or switch tabs mid-load | Never taps disabled, hidden, off-screen or covered parts; respects `exclusive` |
| `back` | Sends system Back while a screen or `above` overlay is open | Android Back button or edge swipe works anytime | Leaving the root screen (`Leave`) is never a fault |
| `away` | Sends `Background`, optional `Online` or `Renderer`, then `Active` | App switch, lock screen, reconnect, Activity recreate | Follows Android lifecycle order (`window` after `Renderer`) |
| `kill` | Drops the VM at a pause or between events, restarts `main` from `saved` | OS kills apps in background; may clear `.cache` | Keeps committed `.files`/`.device` intact; re-registers test `answer`s |
| `clock` | Jumps wall `Clock.now` forward (up to days) or back (up to 1h) | Sleep, time zone, DST or NTP adjustment | Monotonic timer only moves forward |
| `phone` | Changes dark mode, font scale, narrow/wide size, RTL or language | User toggles settings or rotates mid-run | Only valid sizes and languages declared by the app |

Perturbed runs start from each test's `earlier` state, `answer` handlers and recorded steps. A test's own `check` or missing `press` target is skipped during perturbed runs (those assert the happy path, not invariants); an unperturbed baseline run still checks them.

## Built-in faults (without a word from the app)

| Kind | Fault | Silent about (to keep false alarms at 0) |
|---|---|---|
| `bug` | A VM bug (`Range`, `Overflow`, `DivZero`, `Time`, `Memory`, `Stack`, `Stop`) in app code | A test's own `press`/`write` missing target or an unanswered effect |
| `hang` | A task waits with no open effect or timer to wake it, hits the pause limit, or a screen stays blank/loading with nothing in flight | Open `connected` sources, repeating `on every` and `job` timers; `Updates.restart` is answered as `no_restart` |
| `loop` | The same source or call site fetches >= 6 times in one turn or >= 12 times in 10s with no user step | Normal `fresh for` refetches after a `clock` jump and exponential backoff retries |
| `saved` | After `kill`, opening `saved` fails or emits `NoFit`, `BadTurn`, `BadFirst` or `NotSaved` | Intentional `.cache` clearing |
| `stuck` | A screen goes blank (not via root `back`), an `above` overlay ignores `back` and has no close tap, or a settled root screen (not static at start) has no interactive controls | Read-only pushed screens (`go`), since Android system Back returns from them |

## What always has to be true

An app states invariants in any `.drip` file with `always`, in the same words as `test`:

```
always "basket count fits" {
  check(basket_count() >= 0)
  check(!shows("NaN"))
}
```

- `always` is contextual at top level before a quote, so `always` stays free as a name everywhere else.
- Its body may read states, saved values, sources, `shows` and `calls`, and call pure functions. It cannot pause and cannot change state (enforced by `drip check`), so checking it never alters timing.
- `drip sim` runs every `always` block after each settled step and after every restart. `drip build` and `drip release` drop them completely.

## Making a failure small and repeatable

- **Determinism:** one SplitMix64 stream per `(seed, test, run)` gives the same runs on every computer and CPU count. Runs execute in parallel across cores with `std::thread::scope`, and findings are sorted deterministically.
- **Shrinking:** each run records a concrete choice trace (actions, per-call delays and injected errors). On failure, `drip sim` minimizes while preserving the same fault kind and line: (1) binary-chunk and single-step removal of injected actions, (2) replacing `fail` with `answer`, zeroing delays that don't affect order, dropping cache clear and shrinking clock jumps. Capped at 200 replays per unique fault.
- **Deduplication:** grouped by `(kind, line)` (or invariant name + failing `check` line); only the smallest trace is shown.
- **Replay file:** written in `drip replay 1` format (starting from the post-restart `saved` state if a `kill` preceded the fault) into `--replay <dir>` or the temp folder when the test runs `main`'s screen with real effects. Tests that answer internal Drip functions or call helpers without a screen still reproduce via `--seed`.
- **Nothing `private`:** built with `looked_into = true` (`VEIL` + replay `Kinds`), so private values and their lengths never appear in steps, `check` sides, `--json` or replay files.

## Settings, plugins and accepting a finding

`sim.txt` beside the app (all lines optional; CLI flags override):

```
runs 200
time 10s
steps 40
faults slow, order, fail, tap, back, away, kill, clock, phone
checks bug, hang, loop, saved, stuck, always
tests "basket", "checkout"
seed 1
```

- **Plugins:** a `pub fn` taking the built-in `Sim` handle (like `[ScreenPart] -> [ScreenWarning]` in `checks.md`, excluded from phone builds) narrows errors or adds typed events:
  `pub fn sim_http(s: Sim) { s.errors(Http.get, [.Offline, .TimedOut, .Denied, .Failed("503")]) }`
  `pub fn sim_links(s: Sim) { s.event(Links.opened, "/broken") }`
  Without one, `drip sim` uses all cases of the effect's declared error type and any `happen` events in the app's tests.
- **Accepting a finding:** `// sim: <kind> ok, <reason>` on the line or directly above it (as in `checks.md`); without a reason it is ignored.

## Decisions

| Decision | Reason |
|---|---|
| Start from the app's tests, not a separate sim harness | Tests already provide realistic `answer` handlers and flows; a second harness would rot |
| Ignore test `check`s during perturbed runs; use `always` for invariants | Test `check`s assert the happy path and would cause false alarms on `.Offline` or `back` |
| `always "name" { .. }` as a pure, non-pausing top-level item | Reads like `test`, needs no new reserved keyword, is checked by `drip check` and costs 0 bytes on a phone |
| `pub fn ...(s: Sim)` for plugin errors and events | Type-checks custom error enums and typed events without `any` or new syntax; 0 bytes on a phone |
| Record concrete choice traces and shrink them instead of RNG bytes | Shrinking choices stays valid when earlier steps are deleted and yields minimal English steps |
| Fixed default `seed 1` with 200 runs | Deterministic in CI on every machine; `--seed <n>` explores more schedules and reproduces any fault |
| No changes to `drip-vm`, `drip-engine/src/live` or the module format | Guarantees the phone library and app modules stay byte-for-byte identical |
