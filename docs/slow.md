# When a script holds up the screen

While an app is developed, Drip warns when one run of the engine's thread holds up the screen for too long, naming the event, how long it took, the line that took most of the time, and a way out:

```text
the tap on "Load" held up the screen for 42 ms, at main.drip:12: use a worker fn
```

A release for a store has none of this code, no lines file, and no new effect.

## What is measured

Each run of the engine's thread is measured from its start to its next pause or its end, including view drawing, layout and text measurement (`present`). That covers startup (`main` and the first screen), taps, typing, `on change`, timers, plugin answers and worker answers.

- **Limit: 16 ms.** A 60 Hz phone has 16.7 ms for an entire frame, including Android's main-thread drawing after the engine finishes. Once the engine's thread alone uses 16 ms, the frame is late on 60 Hz and misses two on 120 Hz. Normal taps on the 10,000-row demo take 0.6 ms median (1.2 ms at 90%).
- **Busy phone excluded.** On Android and Linux, timing reads `CLOCK_THREAD_CPUTIME_ID`. It counts only CPU time spent on the engine's thread, so OS preemption by other apps, background workers or a busy emulator never blames the script.
- **Garbage collection excluded.** Heap cleanup (`clean`, `make_room`, `empty_arena`) runs in cold functions in `drip-vm`. In dev builds it times itself with the same thread CPU clock and is subtracted from the run. Between-event cleanup (`app.clean`) already runs outside event runs.
- **Once per place.** Warnings are kept by source place (and event kind when layout has no script line), so tapping the same slow button ten times warns once. An edit (`tools/android-edit`) clears the set.
- **Never pauses by itself.** A long loop is never yielded or split automatically; another event could see half-done state. The 100,000,000-step limit (`Bug::Time`) works unchanged.

## Finding the event and the line

- **Event names.** Before an event runs, the engine notes what triggered it: `the tap on "<label>"` (or `this tap`), `on change of "<hint>"`, `on change of <expr>`, `on <source>.changed`, `a timer`, `opening <Screen>`, `starting the app`, `the answer from worker <name>`, `the answer to <Effect>`, `on <Event>`, `going back`, `dragging` or `scrolling`. Any `private` text is never read into a label. When a tap opens a new screen and drawing takes most of the time, the event is named `opening <Screen>`.
- **Cheap sampling.** In dev builds (`drip-vm/slow`), the interpreter refills its step register `left` in chunks of 16,384 steps instead of `MOST_STEPS`, keeping the countdown across `go()` calls within one run so many short view calls are caught too. Short runs (< 16,384 steps) take zero samples. Single instructions that consume many steps (`SortL`, `SplitT`, `FindT` and the rest of `with_steps!` when `>= 256` steps) sample around the work. Each sample records `(version, Place)` and its thread CPU share minus GC, capturing up to 8 caller frames the first time a place is seen. Worker VMs keep sampling off.
- **File and line.** `drip build` already writes `<module>.lines` (`DRIPLINE\x02`) next to `<module>`. Dev builds pass those bytes into the engine (as an optional 6th part on start and via `News::Lines` before `News::Edit`). A small reader in `drip-android` (compiled only under `edits`) walks inlined `sites` and then `callers`, returning the first place in app, library or plugin code and stepping out of `language.drip` internals to the caller's line.

## Dev only

Development and release builds are separated at compile time by the existing `edits` feature on `drip-android` (`EDITS=1` in `tools/android-library`, enabled by `tools/apk` debug builds and `tools/android-edit`, off for `tools/apk release` and store builds).

- `drip-android/edits` enables `drip-vm/slow` and `drip-engine/slow`.
- Release builds compile none of the sampling, line-decoding, or warning code. `./check` verifies `drip-android` without `edits` never pulls in `feature "slow"`.
- `drip-code::Module`, the nine JNI exports, and a release's effect list do not change. `tools/apk release` copies no `.lines` files into assets.

## Where the developer sees it

| Place | Shown | Why |
|---|---|---|
| Phone log (`adb logcat -s drip`) | Yes, via `Say::Trouble` -> `Log.w("drip", ...)` | Same channel as other Drip messages; does not start with `bug `, so `Bugs` and `AppObserver.onBug` ignore it |
| `tools/android-edit` terminal | Yes, sent back over the existing dev socket | Printed where the developer already watches live edits |
| `drip profile` | Yes, when a step's fastest run is `>= 16 ms` | `drip profile` already measures time using the fastest of repeated runs; `>= 16 ms` on a computer is sure to miss a frame on a slower phone |
| `drip test` | No | A computer is several times faster than a phone (so silence would mislead), and tests run heavy setup and limit checks on purpose |
| `drip sim` | No | Runs many threads at once with simulated clocks to find order bugs; wall/CPU time there reflects thread contention, not a phone frame |

## Choosing the way out

| Situation | Suggestion |
|---|---|
| Drawing/layout dominates and a `column` or `scroll` (not a `list`) holds `>= 50` children | `use list in place of a loop in a column` |
| Worker answer unpacking, heavy drawing without a large `column`, or > 4 MB lasting memory added in one run | `load less at once` |
| Hot loop in an event writes state (`SetS` or `AddS`) | `add wait(1ms) now and then` |
| Compute loop, JSON decoding, sorting or searching in an event | `use a worker fn` |

`drip guide slow` explains each way out with examples.

## Choices not taken

| Idea | Why not |
|---|---|
| Put file and line numbers in `drip-code::Module` | Bloats every release module and changes the checked module contract |
| Measure every instruction (like `drip profile`) on the phone | Slows down every run by multiples and turns normal taps into false warnings |
| Measure with wall-clock `Instant` only | A busy phone or background task would blame an innocent script |
| Warn on a step count in `drip test` | Different instructions cost very different times (`SortL`, layout, text shaping vs integer adds), and tests run stress loops on purpose |
| Send warnings through a new `Effect` or `Bugs` | Would add an effect to release lists and pollute crash reports |
| Pause a long loop automatically | Lets another event observe half-finished state changes |

## Measurements

Measured on `cafe50cd` (baseline) and after this change (release build, x86_64 emulator on 8-core cloud machine; `out/release.apk` has zero `.lines` files and `0 effects, 0 native views`):

| Metric | Baseline (release) | After (release) |
|---|---:|---:|
| `out/lib/arm64-v8a/libdrip.so` | 1,973,216 bytes | 1,973,392 bytes (+176 B) |
| `out/lib/x86_64/libdrip.so` | 2,247,888 bytes | 2,248,128 bytes (+240 B) |
| `out/release-dex/classes.dex` | 241,544 bytes | 242,716 bytes (+1,172 B) |
| `out/release.apk` / `out/phone.apk` | 4,391,779 / 2,130,720 B | 4,391,779 / 2,130,720 B (0 B) |
| `out/modules/demo` | 16,111 bytes | 16,111 bytes (0 B) |
| First screen (`events, layout and the texts`) | 169.84 ms | 58.50 ms |
| 200 taps median / 90% under (10,000 rows) | 0.59 ms / 1.24 ms | 0.52 ms / 0.67 ms |
| Flings main thread median / 90% under | 0.3 ms / 0.6 ms | 0.3 ms / 0.8 ms |

The small `.so` delta (+176 B arm64, +240 B x86_64) is only the `News::Lines` enum arm in the shared message reader; none of the sampling, line-decoding or warning code is compiled into a release library (`cargo tree -p drip-android -e normal,features` has no `slow`).
