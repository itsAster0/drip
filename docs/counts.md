# Counting starts, bugs and phones

The plugin `counts` counts phones, starts, starts that end with a bug or a crash, which bugs hit them, and undone releases. **An app without `use counts` sends nothing and has no byte, class or permission of it.** Designs Part A (phone), Part B (server) and Part C (auto-stop).

## On the phone (Part A)

```
use counts

fn main() {
  Counts.setup(counts.Setup { phones: .Month, ask: false }) // optional; these are the defaults
  open(Home())
}
```

| Call | Does |
|---|---|
| `Counts.setup(counts.Setup { phones:, ask: })` | Sets phone id mode (`.Off`, `.Month`, `.Always`) and whether to wait for `allow(true)` |
| `Counts.allow(yes: bool)` | Persists user consent. `false` stops recording, deletes the id and clears queued counts |
| `Counts.allowed() -> bool` | Whether sending is allowed (`true` when `ask` is `false` unless turned off; `false` until `allow(true)` when `ask` is `true`) |
| `CountsServer.to(url: text)` | Optional host-checked effect (`pub effect CountsServer(host: text)`) to send to another `https://` server than the release server; checked against `needs CountsServer("..")` by the build and engine |

A `test answer Counts` and `test answer CountsServer` in `counts.drip` answer these in headless `drip test` with no phone and no network.

**Public plugin interface.** `counts` uses no private door. Three general hooks are added to `drip.plugin` and `plugin.drip` for every plugin:

1. `AppInfo` on `App`: read-only `id`, `release`, `build`, `channel`, `server`, `undone` (failed release numbers sent by Rust with the release) and `hasScreen`.
2. `App.observe(AppObserver)`: `onStart`, `onShown`, `onWell`, `onBug`, `onFailed` (stable R8-safe kind only, no message) and `onSync`. All callbacks run off the engine and main threads on a serial background worker (`onSync` runs on `Server.kt`'s thread after an update look), guarded against exceptions, allocating nothing when unused.
3. `early: true` in `plugin.drip`: instantiates the plugin in `Plugins.begins()`, before `main`, as `Bugs` and `Log` do.

**Starts, bugs, crashes and `cut`.** Only starts with a screen count (headless jobs do not, until opened). `onStart` writes an `open` marker (`pid`, `build`, `release`, `channel`, `day`, `had_bug`) in `noBackupFilesDir/counts/open` on a background thread. Each start is finalized once: at `onWell` (10 s, background, normal exit or restart), at `onFailed`, or on the next start if an old `open` remained. Three outcomes stay separate: **script bugs** (`bug_starts`, in `bad`), **real crashes** (`crashes`, in `bad`: `onFailed`, or on Android 11+ / API 30+ `ActivityManager.getHistoricalProcessExitReasons` matching `pid` with `CRASH`, `CRASH_NATIVE` or `ANR`), and **`cut`** (ended early for another or unknown reason: user swipe, low memory, battery, or any leftover `open` on Android 8–10 / API 26–29 where exit reasons do not exist). **`cut` is reported and shown, never in `bad`.** So `bad <= starts` always holds. Before `allow(true)` (when `ask` is `true`) and after `allow(false)`, nothing is recorded, no id is made and nothing is sent; on a first install before `setup` or `onShown`, the first start stays in memory only so an `ask: true` app never records or sends even if `main` crashes.

## Every byte that leaves the phone, and when

One plain-text `POST <server>/<app>/counts` per `(build, release, channel, day)` bucket. Headers: `Content-Type: text/plain; charset=utf-8`,
`Content-Length`, and `User-Agent: drip` (never Android's default, which holds the phone model). HTTPS only (except `http://127.0.0.1` in tests),
no redirects, 10 s connect and read timeouts, at most 4 KB per message.

```text
drip counts 1
msg 9c4e1a2b3d5f7081
app in.example
build 1f0c2a9b4e8d7c6a
release 9
channel main
day 2026-12-26
id 8f3a1c09e4b27d65a1c3e5f7092b4d68
id_source keystore
starts 4
bad 1
bug_starts 1
crashes 0
cut 1
bug 1 Range 3:7 0:2
undone 8
```

| Line | Meaning and bounds |
|---|---|
| `msg` | 16 random hex chars per frozen batch, for retry deduplication (not a phone id) |
| `app`, `build`, `release`, `channel` | App id, 16-hex build short name (omitted if none), release number (`0` without updates), active channel (omitted if none) |
| `day` | UTC `YYYY-MM-DD` when the counts were collected |
| `id`, `id_source` | 32 hex chars (128 bits) and `keystore` or `random`; **both omitted when `phones` is `.Off`** |
| `starts`, `bad`, `bug_starts`, `crashes`, `cut` | Non-negative counts since last send (`bug_starts <= bad`, `crashes <= bad`, `bad <= starts`; `cut` is separate from `bad`, omitted when 0) |
| `bug <count> <place>` | Up to 16 lines; `<place>` matches `[A-Za-z][A-Za-z0-9]*( [0-9]+:[0-9]+){0,32}`, max 256 bytes, readable by `drip bug` |
| `undone <number>` | Up to 16 lines; release numbers tried and undone on this phone since last sent |
| `mem_warn`, `mem_over`, `mem_peak <band> <n>` | Optional (omitted when 0; reserved for soft/hard memory limits): starts over soft/hard limit (`<= starts`), peak band (`32`, `64`, `96`, `128`, `more` MB) |

**Never sent:** any script or `private` value, memory contents, error or log message, IP or email address, name, phone model or OS version with the id,
`ANDROID_ID`, IMEI, or any advertising id.

**When it sends:** once every 24 h with unsent data, or sooner after a bad start (bug, crash or undone release, >= 60 s after last attempt). **Never at start or before the first screen** for a working app. With `Updates`, sends in `onSync` right after the update look (reusing radio wake and keep-alive TLS); without `Updates`, on a background thread after `onShown` / `onWell`. **Failure before first screen:** after rollback, the older release reports `undone <n>`; if nothing to go back to (`onFailed`), `Server.failed()` triggers `onSync` (or a background send runs once the failure page is up, respecting the 60 s backoff and consent). Offline batches stay in `noBackupFilesDir/counts/queue` (<= 16 KB, oldest dropped) with 60 s–1 h backoff; **HTTP 400, 413 and 422 drop the rejected batch** so later batches are not blocked, while **401, 403, 404, 429, 5xx and network errors keep it** for retry. Never blocks startup or decides if a release is good.

## The phone id

- **Settings:** `phones` is `.Off` (no id), `.Month` (**default**, rotates every UTC `YYYY-MM`), or `.Always` (until uninstall or clear data).
  **Note:** the default (`Month`, `ask: false`) sends a monthly id without asking first; in countries where consent is required first, set
  `ask: true` (or `phones: .Off`) — the developer decides.
- **How it is made:** lazily on a background thread only when allowed and due. A 32-byte random device-bound salt lives in
  `noBackupFilesDir/counts/salt`, and an export-blocked `HmacSHA256` key (`drip-counts-id`) in `AndroidKeyStore`.
  `id = HMAC(keystore_key, salt + "\n" + app + "\n" + period)[0..16]` (`id_source keystore`), where `period` is **the `YYYY-MM` of that
  bucket's `day`** (not the send date) or `always`.
- **Fallback:** the phone remembers its id source beside `salt`. If Keystore fails on a phone that never had a Keystore key, `id = HMAC(salt, app + "\n" + period)[0..16]` (`id_source random`). If Keystore fails later on a `keystore` phone, that batch is sent without an id (never switched to `random`). The server keeps only the counts of each source.
- **Deletion:** `Counts.allow(false)` writes an empty `denied` marker before clearing files (so opt-out survives even a full disk), and both `allow(false)` and `phones: .Off` delete the Keystore key, `id_source` and `salt` immediately. Neither is ever backed up.

## On the server (Part B, design only)

- **Ingest (`POST /<app>/counts`):** checks `<= 4 KB`, known app and release, valid `bug` syntax and deduplicates `msg` in a 65,536-entry
  in-memory ring (~1 MB). A phone `day` > 1 day ahead or > 7 days behind is stamped with the server's UTC day. **`drip-server` keeps and logs no
  IP address**, but a proxy, CDN or host in front of it sees IPs and may log them unless turned off.
- **Aggregation (no single message is kept):** per `(app, day, release, build, channel)` counters (`starts`, `bad`, `bug_starts`, `crashes`, `cut`,
  `undone` on the undone release, `id_keystore`, `id_random`, plus additive memory counters `mem_warn`, `mem_over` and 5 peak bands), top 64 `bug`
  places (plus `other_bugs`), and a user sketch per `(app, day, release)` and `(app, month)`.
- **User sketch (own code, no crate):** sorted set of up to 256 64-bit hashes of `id` (exact for small apps; note that anyone with both server
  files and a phone's `id` could test membership in a small set), upgrading to HyperLogLog (`p = 12`, 4,096 1-byte registers = 4 KB, SE ~1.6%).
- **Lock-free store and compaction:** each server flushes in-memory deltas every 5 minutes (and on clean shutdown) via `create_new` ("only if
  none") to `counts/<app>/<day>/part-<node>-<seq>`. Compaction writes immutable `snap-<k>` (carrying the merged totals and the sorted list of
  folded `part-*` names) via `create_new`; only the winner deletes folded parts and `snap-<k-1>`. Readers load the highest `snap-<k>` and add only
  unlisted `part-*` files (retrying once on `NotFound`), so concurrent compactors never double-count or break readers. Days older than
  `counts_days` (default 90) are removed. **Accepted approximations:** a retry after a server restart or to another server can double-count once,
  and an abrupt kill loses up to 5 minutes of unflushed counts.
- **Pages and CLI:** `/dashboard/<app>/counts` and `drip counts app.drip` (login/key required) show daily/monthly phones, starts, each release
  beside the prior one (bad, crashes, `cut`, memory warnings/stops/bands with a top warning when higher than before), and bugs with copyable
  `drip bug` commands. Plain HTML and inline SVG with a table, zero JavaScript.

## Stopping by itself (Part C, design only)

- **Off by default.** Set per channel: `drip channel app.drip main --stop-at "2% twice from 200"` (or `3x`, `off`). Memory warnings never stop a
  release unless explicitly configured.
- **Rule:** stops only a release in `.next` (whether share < 100, a running plan, or a `--for` rule at 100%), never one in `.list` (all phones),
  and **never rolls back** (that needs a signing key). Fires when `starts >= from`, `bad / starts >= rate`, `bad / starts >= prev_rate * mult`,
  and >= `max(20, from / 10)` distinct bad ids reported (when ids exist). Writes `"stopped by itself: 31 of 412 starts, before 3 of 5,000"` to the
  app log; a person can resume with one click. Plan steps may also wait for starts (`--share "10, 100 after 6h and 200 starts"`).

## False messages

An app holds no secret, so any stranger can send forged `POST /<app>/counts` messages.

| A stranger can | A stranger cannot | Mitigations |
|---|---|---|
| Inflate starts, users, bugs or crashes on the charts | Ship, alter or roll back code (releases are signed) | Known apps/releases only; 4 KB cap; bounded per-id table (100k entries, ~3.2 MB max, 50 starts & 16 bugs/day) |
| Trigger auto-stop on a `.next` rollout by forging >= 20 ids | Stop a `.list` release, or hide the stop from a human | Require >= `max(20, from / 10)` distinct bad ids; human sees log and resumes in one click |
| Fill the 64-bug list if sent before real bugs | Exhaust disk/memory, inject HTML/shell, or read data | Fixed 4 KB HLL, 90-day cap, strict bug regex, top-64 eviction, login required to read |

With `phones: .Off`, a stranger needs no distinct ids to spoof bad starts, so auto-stop is weaker and easier to trip.

## Decisions

| Decision | Reason |
|---|---|
| `use counts` + `answer Counts`; separate `CountsServer(host: text)` | Keeps zero bytes when unused, lets apps keep `answer Bugs`, and enforces `needs` on custom servers |
| Public `AppInfo`, `AppObserver` (off engine thread) and `early: true` | General hooks for every plugin with no private door and zero risk of slowing frames |
| Separate `bug_starts`, real `crashes` (API 30+ exit reasons) and `cut` | User swipes and low-memory kills must not look like crashes or trip auto-stop |
| Period from bucket `day`, not send date | Dec 31 counts sent on Jan 1 stay in December's unique-phone count |
| Ride in `onSync`; also send on `onFailed` when nothing to go back to | Reuses update wake/TLS, zero startup cost, and still reports broken releases with no screen |
| Keystore HMAC-SHA256 + device-bound salt, monthly default | Non-exportable, no hardware/ad ids, deleted on opt-out, accurate DAU/MAU without long-term tracking |
| Immutable `snap-<k>` compaction via `create_new` | Lock-free on S3 and multi-server with zero double-counting or reader races |
| Auto-stop only pauses `.next` and never rolls back | Limits forged-message damage to a visible pause that a human clears in one click |

## Measurements

Release build of `demo` (`a30f6524` before, now without `use counts`, now with `use counts`) on an idle Android 14 emulator:

- **Size:** without `use counts`, zero `counts` traces: `classes.dex` 228,924 → 229,176 B (+252 B), `arm64 libdrip.so` 1,938,104 → 1,938,680 B (+576 B), `phone.apk` 2,077,472 → 2,077,472 B (0 B). With `use counts`: `classes.dex` 260,756 B (+31,580 B), `phone.apk` 2,110,240 B (+32,768 B).
- **Cold start (30 interleaved starts each, `-m speed`):** `am start -W` median (middle half): before 1162.0 ms (1003–1336), without 1182.5 ms (1010–1368, +20.5 ms), with 1259.5 ms (1102–1366, +97.5 ms). `Bench` first screen: before 555.6 ms (446.5–654.7), without 606.7 ms (489.2–723.1, +51.1 ms), with 634.2 ms (474.1–711.1, +78.5 ms); `events+layout`: 98.8 / 101.3 (+2.4) / 99.3 (+0.5) ms. **With a 208–358 ms middle half, this emulator cannot tell 30 ms apart.**
- **Android Keystore HMAC-SHA256 (`Phones.Month`, background thread):** cold keygen + HMAC median 14 ms (13–19 ms, n=5); warm median 1.63 ms (0.78–2.72 ms, n=25).
