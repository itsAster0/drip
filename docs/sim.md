# Search for bad timing, `drip sim`

`drip sim app.drip` starts from the tests of an app (they know the answers of its effects) and runs the app many times in other orders to find timing, order and restart bugs. It runs only on the computer: a phone gets no byte of it.

```
drip sim app.drip [test] [--seed <n>] [--runs <n>] [--time <dur>] [--replay <dir>] [--json]
```

```
fault always: "sent at most once" (once.drip:91) in test "sends outing", seed 17760436175304414712 (and 1 other way)
  1. open screen
  2. tap "Send" (once.drip:86) -> asks Http.post (once.drip:24)
  3. Http.post #1 ran, then failed with .Failed (answer lost) (once.drip:24)
  4. tap "Send" (once.drip:86) -> asks Http.post (once.drip:24)
  5. Http.post #2 answers (once.drip:24)
  once.drip:91:3: This is false
    91 |   check(calls(Http.post) <= 1)
       |   ^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  Left:  2
  Right: 1
  Replay: drip replay /tmp/drip-sim-17760436175304414712-1.txt once.drip

200 runs of 1 test (seed 1, 198 finished, 143 late, 89 failed, 16 lost, 143 taps, 48 backs, 55 away, 45 kills, 55 clock, 48 phone): 1 fault
```

Ends with 0 when no faults are found and every `always` block ran, and 1 otherwise. If `--time` ends the search early, runs go run-by-run across tests and the last line says `stopped by time after 143 of 200 runs of 4 tests (at least 35 per test)`.

## What may go wrong

Every perturbation can happen on a real Android phone. A finding that can't happen on a phone is worse than none, so each has a guardrail.

| Name | What it does | Why it happens on a phone | Guardrail |
|---|---|---|---|
| `slow` | Holds an in-flight effect answer for a simulated delay (50ms–30s) | Slow networks, servers or disk work | Only effects that pause; `Clock.now` and `Random` never do. A random number without an `answer` comes from the seed of the run |
| `order` | Delivers a later in-flight effect answer before an earlier one | Parallel requests and jobs finish in any order | Only among concurrently open calls; cancelled calls are dropped |
| `fail` | Fails a `T!` or `T!E` call **before** the test's `answer` runs (any allowed error), or **after** it ran with its result dropped (`.TimedOut` / `.Failed`, where the call may have had an effect) | Lost signal, denial, full disk, 5xx, or a reply lost after the server took the write | Only error cases declared by the effect's error type or plugin `Sim` rule |
| `tap` | Taps a visible enabled control again mid-request, or taps another | Impatient users tap twice or switch tabs mid-load | Never taps disabled, hidden, off-screen or covered parts; respects `exclusive` |
| `back` | Sends system Back while a screen or `above` overlay is open | Android Back button or edge swipe works anytime | Leaving the root screen (`Leave`) is never a fault |
| `away` | Sends `Background`, optional `Online` or `Renderer`, then `Active` | App switch, lock screen, reconnect, Activity recreate | Follows Android lifecycle order (`window` after `Renderer`) |
| `kill` | Drops the VM at a pause or between events and restarts `main` from `saved` | OS kills apps in background; power loss; Android clears `cacheDir` | Follows [saved.md](saved.md): whole-event writes synced on `Background` and every 1s (`SYNC_AFTER`); a kill may drop unsynced tail events or `.cache`, never half an event |
| `clock` | Jumps wall `Clock.now` forward (up to days) or back (up to 1h) | Sleep, time zone, DST or NTP adjustment | Monotonic timer only moves forward |
| `phone` | Changes dark mode, font scale, narrow/wide size, RTL or language | User toggles settings or rotates mid-run | Only valid sizes and languages declared by the app |

Perturbed runs start from each test's `earlier` state, `answer` handlers and recorded steps. A test's own `check` or missing `press` target is skipped during perturbed runs (those assert the happy path, not invariants); an unperturbed baseline run still checks them.

## Built-in faults (without a word from the app)

| Kind | Fault | Silent about (to keep false alarms at 0) |
|---|---|---|
| `bug` | A VM bug (`Range`, `Overflow`, `DivZero`, `Time`, `Memory`, `Stack`, `Stop`) in app code | A test's own `press`/`write` missing target or an unanswered effect |
| `hang` | A task waits with no open effect or timer that can ever wake it, or the test waits in a `wait(until: ..)` that nothing can make true any more, a blank screen has nothing under way, or one event hits the pause limit (`PAUSES`) without settling | Open `connected` sources, repeating `on every` and `job` timers; `Updates.restart` is answered as `no_restart` |
| `loop` | The same source or effect call **with the same inputs** asks >= 6 times in a row with no user action, app timer (`every`/`wait`/`job`) or language backoff retry between asks | Many rows with different inputs (`source(id)`), `every 1s`, normal `fresh for` refetches after a `clock` jump and backoff retries |
| `saved` | After `kill`, opening `saved` fails or emits `NoFit`, `BadTurn`, `BadFirst` or `NotSaved` | `.cache` cleared between starts |
| `stuck` | A screen goes blank (not via root `back`), or an `above` overlay stays open after really trying `back` and every tappable control on it from that state | Root screens without controls (such as a clock or board) and pushed screens (`go`), since Android system Back returns from them |

## What always has to be true

An app states invariants in any `.drip` file with `always`, in the same words as `test`:

```
always "sent at most once" {
  check(calls(Http.post) <= 1)
  check(!shows("NaN"))
}
```

- `always` is contextual at top level before a quote, so `always` stays free as a name everywhere else.
- Its body may read top-level `state`, `saved`, `source`, `shows` and `calls` (or the test's fake server state), and call pure functions. It cannot see a screen or view's local `state` (`shows` checks UI), cannot pause and cannot change state (enforced by `drip check`).
- `drip sim` runs every `always` block after each event or step once the script has paused (or finished) and the screen is drawn — every moment a user could see, including while effects are in flight, and after every restart. Never mid-event or mid-`together`. `drip build` and `drip release` drop them completely.

## Making a failure small and repeatable

- **Determinism:** one SplitMix64 stream per `(seed, test, run)` gives the same run N on every computer. Runs execute run-by-run across tests in parallel (`std::thread::scope`) so a `--time` cap searches tests evenly, and findings sort by `(test, run)`. For CI, pass `--runs N` (or `--time 0`).
- **Shrinking & dedup:** minimizes each unique `(kind, line)` concrete choice trace (chunk/single action removal, dropping errors/delays/cache clear/unsynced loss, up to 200 replays) and shows `(and N other ways)`.
- **Replay & privacy:** exports `drip replay 1` files (from post-restart `saved` after `kill`) when the test runs `main` with real effects; built with `looked_into = true` so `private` values never appear in steps, check sides, `--json` or replay files.
- **Unrunnable items:** any test, `always` block or `Sim` hook that cannot lower is named on stderr and in `--json`; a skipped `always` exits 1.

## Settings, plugins and accepting a finding

`sim.txt` beside the app (all lines optional; CLI flags override):

```
runs 200                      // runs per test
time 10s                      // wall-clock cap (0 = no cap, run all for CI)
steps 40
faults slow, order, fail, tap, back, away, kill, clock, phone
checks bug, hang, loop, saved, stuck, always
tests "basket", "checkout"
seed 1
```

- **Plugins:** a `pub fn` taking `Sim` (excluded from phone builds) narrows errors or adds typed events (`s.errors(Http.get, [.Offline, .TimedOut])`, `s.event(Links.opened, "/broken")`). Without one, all declared error cases and test `happen` events are used.
- **Accepting a finding:** `// sim: <kind> ok, <reason>` on or directly above the line; ignored without a reason.

## What it doesn't find

- **Duplicates across a `kill` restart:** after `kill`, the restarted app runs in a fresh VM, so `calls(..)` and any non-`saved` fake server state in the test reset to their initial values. An `always` checking `calls(Http.post) <= 1` will not catch a second send after a restart.
- **Platform and runtime limits outside the engine:** iPhone, real OS threads and native plugin bugs, real network stacks, and phone memory pressure.
- **Uncovered flows:** it starts from the app's tests and their `answer` handlers, so screens or branches no test reaches are not explored.

## Measured on samples

- **False alarms:** 0 across 8,800 runs (200 runs × 44 tests) of all 9 sample entry points (`expenses`, `habits`, `news`, `phone/main`, `phone/notes`, `phone/once`, `shop`, `timer`, `weather`; 0.1–1.7s each, ~28s for `weather`, where ~90% of CPU is `Live::present` running `Weather`'s `on every(16ms)` animation ~100–160 times per run).
- **Seeded faults on sample copies** (5/5 seeds found each): lost-reply double-send in `once.drip` (median 14 runs, range 1–87), stale search answer in `news` (median 1, 1–2), crash on fail in `news` (median 3, 1–6), retry loop in `news` (median 11, 6–21), trapped dialog in `shop` (median 1, 1–1).
- **Phone build:** `drip-vm`, `drip-engine`, `drip-android` and `drip-code` are untouched; compiled app modules are byte-for-byte identical.

## Decisions

| Decision | Reason |
|---|---|
| Start from the app's tests, not a separate sim harness | Tests already provide realistic `answer` handlers and flows; a second harness would rot |
| Ignore test `check`s during perturbed runs; use `always` for invariants | Test `check`s assert the happy path and would cause false alarms on `.Offline` or `back` |
| Fail both before and after the test's `answer` | Lost replies after a server write (`.TimedOut`/`.Failed`) are how double-send bugs happen |
| Check `always` at every drawn pause/end, never mid-event | Catches wrong optimistic UI while calls are in flight without seeing torn mid-event state |
| `always "name" { .. }` as a pure, non-pausing top-level item | Reads like `test`, needs no reserved keyword, checked by `drip check`, 0 bytes on a phone |
| `pub fn ...(s: Sim)` for plugin errors and events | Type-checks custom error enums and typed events without `any` or new syntax; 0 bytes on a phone |
| Record concrete choice traces and shrink them instead of RNG bytes | Shrinking choices stays valid when earlier steps are deleted and yields minimal English steps |
| Fixed default `seed 1`, `runs` per test, `--time 0` for CI | Same run N on every computer; explicit cutoff notice and disturbance counts keep output honest |
| No changes to `drip-vm`, `drip-engine/src/live` or the module format | Guarantees the phone library and app modules stay byte-for-byte identical |
