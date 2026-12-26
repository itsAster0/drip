# Settings

Design for `app.drip`. Omit a setting for its default. The same file counts when the entry is `main.drip`.

```
memory 256 MB
memory warn at 75%
memory lower false
saved 64 MB
saved each 2 MB
saved warn at 56 MB
workers 2
workers memory 64 MiB
workers waiting 64
script steps 100000000
source kept 32

settings http { connect: 15s  wait: 30s  answer: 8 MB }
settings pictures { each: 20 MB  room: 64 MB }
settings lines { quiet: 60s  event: 1 MB }
settings counts { phones: .Month  ask: false }
settings switches { every: 6h }

env API_URL: text
env MAPS_ID: text?
env PAGE_SIZE: int = 20
```

`drip settings app.drip` lists each setting by owner, its value, range, help and file and line or “default”.
It shows the requested limits. `drip look` also shows what the phone chose. See `drip env` for names without values.

## Limits

| Setting | Default | Allowed, inclusive |
|---|---|---|
| `memory` for lasting VM values | 128 MiB | 32–512 MiB |
| `memory warn at` | 75% | 1–99% of the current limit |
| `memory lower` on small phones | true | true or false |
| `saved` including keys | 32 MiB | 1–256 MiB, at most memory |
| `saved each` including the key | 1 MiB | 1 KiB–16 MiB, at most saved |
| `saved warn at` | 7/8 of saved (28 MiB) | 1 KiB to one byte below saved |
| `workers` at once | cores minus one, within 1–4 | 1–4 |
| `workers memory` including waiting copies | 64 MiB or memory if smaller | 1–256 MiB, at most memory |
| `workers waiting` | 64 | 1–1024 |
| `script steps` per event and per worker call | 100 million | 1–500 million |
| `source kept` idle sets of inputs across the app | 32 | 0–1024 |

Measure these proposed memory bounds and phone caps on small and large emulators before fixing them.
Compare taps, sorting, scrolling, startup and library size before and after on the same machine.
Sizes take whole units. `B` is one byte, `MB` a million, `KiB` 1024 and `MiB` 1048576. Check products before conversion.
The parser reads a size or percent only where a setting expects it, including a call. In code these become
`int` bytes or percentage points. A computed input uses those units. Durations already have a type.

## Plugins

In `plugins/http.drip`, beside the effect, the author writes the public settings once.

```
pub settings {
  /// How long to open a connection.
  connect: duration = 15s from 1ms to 2m
  /// How long to wait for more data.
  wait: duration = 30s from 1ms to 5m
  /// How many times to follow a new address.
  redirects: int = 5 from 0 to 10
  /// Largest answer before decoding.
  answer: size = 8 MB from 1 B to 128 MB at most app.memory
}
```

Each line needs help and a default. Numbers, sizes and durations need both bounds. A bool or plain enum
gets its choices from the type. A text declares length bounds. A server address must also pass `needs` for its effect.
`at most` is a rule written in Drip. It names an earlier setting of the same kind or an app limit. For example,
pictures declares `room` first, then `each: size = 20 MB from 1 B to 128 MB at most room`. Reject ranges that can become empty even at the smallest phone cap.
This gives the nearest valid value even for a computed input. Ordinary `checked by` warnings stay optional.

The plugin reads `settings.wait`. An effect input `wait: duration = settings.wait` also lets one call choose
`Http.get(url, wait: 5s)` within the declared range. A default like 30s sets no ceiling. Only inputs declared
this way vary per call. HTTP exposes all four, pictures only `each`, and lines both `quiet` and `event`.
The generated Kotlin and Rust interfaces take the checked inputs. Native plugins also get typed app settings
before their first callback. Changes to native input types go through the usual release check.
`counts` and `switches` inherit `server` from `release/settings` unless set. Consent still changes with `Counts.allow`.

## Who checks

| `drip check`, build and editor | Only while running |
|---|---|
| Unknown name (suggest the closest), duplicate, wrong unit or type, setting outside `app.drip`, plugin outside the used files | Android's memory and core count |
| Bounds and rules after defaults, including saved vs memory, each vs total, warning below hard, answer vs memory | Reapply dependent ceilings after lowering. Keep existing saved data |
| Any provably bad call, including `wait: 0s` or `Memory.limit(300 MB)` with the example above | Clamp computed inputs to the nearest allowed value. Report once per setting and call site per start |
| Missing or ill-typed environment names, host changes at release | No environment lookup on the phone |

Mark the offending line, show the other line for a conflict and suggest a fix. A phone adjustment never ends an event.
Use one reserved, uncalled effect entry for nondefault limits and native settings. Check its version, shape, uniqueness,
bounds and relations again before loading. Defaults need no entry. No new instruction. Apply limits before opening state.
The bundled module sets the memory ceiling for a downloaded release. A higher request needs a store build.
A new engine reads its release’s settings. A live edit that changes them restarts the engine.

## Memory, in order

1. At start take the smaller of the request and the store cap. With lowering on, also cap it at 1/16 of
   `ActivityManager` total RAM and at 64 MiB on `isLowRamDevice`, with a floor of 32 MiB. With lowering off,
   Android may close the app. Recompute the warning from the resulting limit.
2. `Memory.limit(96 MiB)` and `Memory.warn_at(50%)` take effect after a successful event. A script may raise
   the limit again up to the start cap. Never lower below current use. Recheck after cleanup and tell the developer
   if clamped. `Memory.used()` gives lasting heap bytes excluding module text, the event arena, workers and native code.
3. At event and cleanup ends read the existing heap count. On reaching the warning, schedule one full cleanup
   in pieces between events. Keep just one pass pending. If now below the warning, stop until the next crossing.
4. Still high, release idle fetched answers oldest first in small batches, then collect again in pieces.
   Stop once use falls below the warning. Otherwise continue until no eligible answer remains.
   Recheck each before release. Keep anything shown even under another screen, needed by a task or view, edited,
   given by hand or with data a fetch cannot restore. Drop only the live copy. Leave saved files alone.
5. Still high, warn once and queue a separate event, `on Memory.high { m => ... }`, with `m.used` and `m.limit`
   in bytes (limit is hard). Skip steps 3–5 until below four fifths of the warning (60% of hard by default).
   The handler can free a list or close a scope. Emit nothing for unused handlers or queries.
6. A single event can hit hard first. Finish cleanup and retry the instruction as today. If it still cannot fit,
   `Bug::Memory` names the line. Undo that event since its last pause and continue. Never wait for a warning handler.

Saved space follows the same warning and rearm rule with `on Saved.high`. First trim the [cache](saved.md#limits)
in idle pieces. Keep the temporary eighth for removable cache only. At hard, try to make room before refusing
the whole write. Smaller limits on update never erase user values or prevent migration, deletion or shrinking.
Worker overflow keeps [its own errors](workers.md#limits). A script out of steps ends with `Time`.

`drip run`, `drip look` and `drip profile` always report warnings and hard failures. Only an opted-in plugin
like `counts` gets per-start flags for warning, hard failure and lowering, the hard line and the highest sampled
band (below 32, 64, 96, 128 MiB or higher). No contents. Settings send nothing.

## Environment at build time

Read the process first, then plain `NAME=value` lines in an ignored `.env` beside `app.drip`. Never run or expand them.
Empty means missing. Accept text, int, finite num, bool and plain enums. Bind immutable names and remove dead bool branches.
Report all missing names with lines together. A default is silent, `?` gives nil and warning `W09` (promotable to error), otherwise stop.
Reject wrong types and `private env`. Warn on SECRET, TOKEN, PASSWORD or PRIVATE in names. Anyone can read the APK.
Keep secrets on a server. Never print values in diagnostics, logs, JSON or crash reports.
`drip env` shows names, types, origins and missing names. `--example` writes names to `.env.example`.
Tests read only `test env API_URL = "in.example"` and declared defaults. Name any missing test input.
`needs Http(API_URL)` checks the built host exactly like a literal. A release cannot add a host.
Release asks on optional omissions, stops on a newly missing name and lists changed names using the previous
release's salt to compare hashes. Keep fresh salt and hashes outside the reproducible build. Teach the editor and formatter.

## Decisions

| Choice | Why |
|---|---|
| `settings http` replaces the proposed `use http { ... }`. Keep ordinary `use http` in files that need it | A stale setting must never bring in code or permissions |
| `false` and `.Month` replace `no` and `month`. The block replaces `Counts.setup` | Drip already has these literals and the plugin needs the consent policy at startup |
| Spell out binary defaults in MiB | Keeps both the VM's 128 × 1048576 and HTTP's 8000000 byte boundary exact |
| One record in `on Memory.high` instead of two parameters | Matches existing events and names both byte counts |
| Steps, one heap and no new count per value | Steps repeat across phones. Per-scope accounting [slowed taps](later.md#a-memory-limit-for-each-scope) |
| Keep signatures, HTTPS, privacy, saved types, rollback, call depth, module checks and tap warnings fixed | A setting must never change what code means or remove a safeguard |
