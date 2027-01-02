# Later

Everything that isn't built yet lives in one list here, in the order we'd take it up. Design notes and earlier measurements sit below the line for reference.

## The list

### A. Current wave and shipping

- [ ] `slip(..)` staying where the finger leaves it (`stay: true`)
- [ ] Deploy the fresh `drip-server` for VIT-AP Mate on Railway and re-send its local releases
- [ ] Open the new dashboard in a real browser, and test `webhook`, `logins_at` and `looks_at` against a real Convex deployment
- [ ] Build the new VIT-AP Mate APK
- [ ] Clean up finished worktrees and idle build machines

### B. New items from VIT-AP Mate

- [ ] `http` and `json`: add `Http.post_json`, and let `json` accept whole-number floats such as `1.0` for `int` fields
- [ ] `http`: support a `private` response body so OAuth replies, Gmail messages and one-time keys stay out of `Replay`
- [ ] Language: allow `private` offsets when slicing `private text`
- [ ] Tooling: catch Kotlin binding override mismatches (such as `call` → `call_`) during `drip check`
- [ ] Views: let sideways `scroll` keep overhanging badges unclipped on the cross axis, and keep `scroll.show` clear of floating headers
- [ ] Unconfirmed Mate bugs (waiting for a small repro): high-row `list` jumping when redrawn during upward scroll; `Clock.now()` staying on the old time after a manual phone clock change

### C. Android compatibility and toolchain

- [ ] Fix pre-existing Android 8 (API 26) emulator failures: `site:` (×3), `loads:` (×2), `nets:` (×3), `browse:` (×2) ([table](#older-androids))
- [ ] Fix pre-existing Android 11 (API 30) emulator failures: `display_size`, `audio` notification, `place_android`, and the 6 full-run flakes ([table](#older-androids))
- [ ] Fix shared Android 8/11 failures: `fills:` and `slips: the end of a page` ([table](#older-androids))
- [ ] Fix the 86 unused-result warnings in `tools/apk` under Kotlin 2.5 (`-Werror`; last clean on Kotlin 2.2)
- [ ] Verify `android-arm32` on a real 32-bit ARM phone before relying on it

### D. Language, engine and runtime

- [ ] `else nil`: turn `T!` into `T?` at one call (`let day = input.date() else nil`)
- [ ] `Binding<T>` and `bind:` shorthand (`input(bind: name)`, `toggle(bind: ..)`)
- [ ] `bytes` type (immutable byte buffer, plus zero-copy worker transfer once built) ([notes](#bytes))
- [ ] Named `place` storage buckets with own folders/caps (`Saved.size`/`Saved.clear`) and plugin `Store`s ([design](#named-places-and-custom-stores))
- [ ] In-place list and map mutation in state/records, with Lean proof in `Share.lean` ([design](#changing-a-list-in-place))
- [ ] Sources and scopes: passing/storing `Source<T>` as a value, sources inside views, `on x.changed` outside scope, `answer(source, val)` for all inputs, priority fetching (`flow`/sources), `keep for` in closed scopes, and two scopes of the same kind open at once
- [ ] Warning when a kept function created in a view is stored in file `state` and outlives its view
- [ ] UI and rendering: optional visible scroll bars, double-tap event, PDF view export, renderer-driven plugin tracks (`pub track roll`), multi-window and foldable fold rect, `hovered` and keyboard shortcuts, native view scroll/clip rules, and remaining non-shader kernels
- [ ] Languages and i18n: multi-number and gender forms, short day names, date spans, `ago()` plugin, `with Language("hi")` in tests, and translator export/import tool
- [ ] Chunked worker unpacking between frames (only if real phones miss frames on large worker replies)
- [ ] Calling a function by its number (measure first)

### E. Plugins and Android bridge

- [ ] Bridge: generate typings for `.jar`/`.aar` libraries (`drip android`), and inspect live bridged objects by class and owner
- [ ] `web`: optional `X-Requested-With` suppression via an `androidx.webkit` plugin
- [ ] `downloads`: `If-Range` + `Last-Modified`, `Retry-After` delays, and a foreground-service fallback for aggressive OEM battery killers
- [ ] `audio`: restarting playback from a media-button receiver after process death, artwork in `MediaMetadata`, and an optional ducking mode
- [ ] `background` and `notices`: Direct Boot (`LOCKED_BOOT_COMPLETED`) support and an OEM battery-exemption settings helper
- [ ] `camera`: zoom, exposure and video recording
- [ ] `http` and `sockets`: dedicated HTTP/2 transport plugin, WebSocket `permessage-deflate` and binary frames

### F. Platforms, editors and tooling

*On hold until asked.*

- [ ] iOS renderer (UIKit)
- [ ] Web renderer (JavaScript) and Desktop (Web in a window) ([notes](#the-web))
- [ ] Live testing of VS Code, Zed and GitHub (Tampermonkey, PRs, gists) extensions, plus inline "may pause" editor hints
- [ ] `drip check --ui` visual diff ("what moved since the last time")
- [ ] `private(for: Plugin)` destination-scoped privacy
- [ ] Offline sync / CRDT plugin on top of `saved`, `Table` and `derive`
- [ ] `drip graph`: reachability and screen/scope/source map
- [ ] Codegen: `made by` from OpenAPI/GraphQL/SQL and `derive Fake`
- [ ] Automatic release stopping and `--revert-bad`

### G. Formal proofs

*On hold until asked. Random tests of each property come before the proof.*

- [ ] `private` non-interference: private values change nothing in logs, replays, plain files or cache keys
- [ ] Release rollback safety: after any order of offers, starts and crashes, a phone runs a working release or the built-in one, never a reverted release
- [ ] Concurrent server log appends lose nothing on compare-and-set buckets
- [ ] View memoization determinism (including `-0.0`)
- [ ] `saved` round-trip and crash atomicity
- [ ] `arrive` at-most-once delivery
- [ ] Remaining model gaps in [model/README.md](../model/README.md#not-proved) (termination, byte-format conformance, GC/memory limits, `Tell` depth/copy limits)

---

## Rules for new work

- **A plugin when it can be one.** What it lacks goes into the public interface for every plugin. An app without the plugin ships none of its code.
- **Defaults over mandatory settings.** What a line of code means is never a setting: the same code does the same in every app.
- **Saved values survive updates:** the old value stays until the new release has started cleanly.

---

## Design notes

### Older Androids

Found on 30 December 2026 on Android 8 and 11 emulators (pre-existing on `d9c1a333`). Six more tests on Android 11 (five sound, one updates) fail only in a full run and pass alone.

| What | Android | Test |
|---|---|---|
| A page of a site: cross-site form, 404, whole screen | 8 | `site:` (3 tests) |
| Downloads through a redirect or ending at sign-in | 8 | `loads:` (2 tests) |
| Network change to mobile data; `unlock` gets no answer | 8 | `nets:` (3 tests) |
| Display size not followed while open | 11 | `display_size, narrow, large` |
| Sound notification not marked foreground in time | 11 | `audio has buttons in a notification` |
| App-filled classes never answer | 8, 11 | `fills:` |
| Location listener leak / permission | 8, 11 | `place_android respects permission` |
| `os` speed (26–34 ms for 50 settings) and missing API 26 method | 8 | `browse:` (2 tests) |
| End of a page shifts by 16 px in ~half of runs | 8, 11 | `slips: the end of a page` |
| Likely test-only / emulator flakes | 8, 11 | `pick_android previews`, `small: clipboard`, `sounds plays a loaded cue`, `leans: parts glide`, `sensors_android reads`, `broken:` |

### Changing a list in place

A list or map in a state or record is copied on each change (`var` is not). Measured via `drip profile` on a cloud machine:

| Operation | Script (ms) | Memory |
|---|---:|---:|
| 1 push into a list of 10,000 | 0.002 | 240 kB |
| 1,000 pushes into a list in state | 0.4 | 12 MB |
| 4,000 pushes | 2.1 | 192 MB |
| 10,000 pushes | 10.6 | 1.2 GB |
| 4,000 new keys in a map | 9.7 | 714 MB |
| 4,000 pushes into a `var`, then assign once | 0.01 | 64 kB |

Today `drip check` warns (`W08`) and suggests a `var`. When built: mutate in place only when a single state/field owns the list and no undo/other task observes it, backed by a Lean proof in [model/Drip/Share.lean](../model/Drip/Share.lean).

### Bytes

Immutable byte sequence (like `text`): slicing, bit operations, hex and base64. Crypto and compression stay in native plugins, never in Drip. Changes the language, engine and model together, so build alone. Once built, `bytes` can cross worker threads without copying.

### Named places and custom stores

Step 1 (`saved(in: .device) source`, `saved source in .device` in scopes and `app.drip`) is built. Step 2 adds declared `place` buckets in `app.drip`:

```
place offline { in: .device  folder: "offline"  limit: 20 MB }
place synced with cloud_store(..)
```

- Built-ins (`.device`, `.cache`, default) are predefined places; `ScopeState.place` (`0..2`) extends cleanly to indices `3..` via a `places` table without changing keys.
- `Saved.size(p)` and `Saved.clear(p)` take only a declared `place` (checked at build time).
- Plugin `Store`s keep the same [promises](saved.md#another-store). Moving a value between places needs no `was`.

### The web

- Engine and renderer run on the page's main thread so `measure` answers synchronously and no cross-origin isolation headers are needed.
- JavaScript renderer consumes the same [screen.md](screen.md) bytes (`div`, `span`, `img`, `canvas`, `input`).
- First prototype check: verify whether `canvas` text measurement breaks lines identically to `span`.
- Cross-origin sites (such as VTOP) still require a proxy server; plugins without a web half report `has` as false.

### A memory limit for each scope

*Decided: not planned.* Scope-close incremental cleanup is built (peak memory over 20 account switches dropped from 30.5 MB to 3.1 MB; longest cleanup slice 0.8 ms at 100,000 records). Per-scope accounting was built and rejected because it slowed taps by 9%, sorting by 10% and cross-scope calls by 53% (+1,500 lines). Drip keeps one shared 128 MB heap limit.

### Next

*Historical log:* items 1–28 from December 2026 are all built except `bytes` (item 14, in section D above) and compiled modules (dropped — the interpreter is fast enough).

### Motion

*Built* in [views.md](views.md#motion) and [screen.md](screen.md#what-moves-without-the-engine). Rules kept for future motion work: no script runs per frame, interruptions continue from live bounds and velocity, and `less_motion` / "remove animations" always apply.

#### One track for layers 2, 3, 4 and 6

A track is a list of points (`steps`, `follow`, `over` sampled at 64 points at build time) evaluated directly by the renderer at vsync without running script code.

### Shaders and parts

#### Shaders

*Built* in [views.md](views.md#shaders): pure Drip functions compiled to AGSL on the developer's machine with required `else:` fallback for Android < 13, symbolic theme colours, and zero cost for apps without shaders. Canvas text/image shapes remain intentionally excluded (use real parts over `canvas` for accessibility).

### One feature, many backends

*Built.* `log`/`span`/`Bugs` pluggable via `answer`, `Language.fill` for over-the-air text overrides, jobs, links, pictures, tracking effects, and policy functions (`retry`/`timeout`).

### Plugins after the language

*Built* (sources with inputs, background jobs, downloads, connected sources, `form`, `arrive`, `widgets`, `still`, `links`, `pager`, `together`, `design`). Remaining pieces (`Binding<T>` and PDF export) are in section D above.
