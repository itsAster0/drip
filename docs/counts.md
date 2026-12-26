# Counting starts, bugs and phones

The plugin `counts` counts how many phones and starts an app has, how many starts end with a bug or a crash, which bugs hit them, and which
releases were undone. **An app without `use counts` sends nothing and has no byte, class or permission of it.**

This page designs all three parts: the phone (Part A), the server (Part B) and stopping a rollout by itself (Part C).

## On the phone (Part A)

```
use counts

fn main() {
  Counts.setup(CountsSetup { phones: .Month, ask: false }) // optional; these are the defaults
  open(Home())
}
```

| Call | Does |
|---|---|
| `Counts.setup(CountsSetup { phones:, ask:, server: })` | Sets phone id mode (`.Off`, `.Month`, `.Always`), whether to wait for `allow(true)`, and an optional `https://` server (empty uses the app's release server) |
| `Counts.allow(yes: bool)` | Persists user consent. `false` stops recording, deletes the id and clears queued counts |
| `Counts.allowed() -> bool` | Whether sending is allowed (`true` when `ask` is `false` unless turned off; `false` until `allow(true)` when `ask` is `true`) |

A `test answer Counts` in `counts.drip` answers these in headless `drip test` with no phone and no network.

**Public plugin interface.** `counts` uses no private door. Three general hooks are added to `drip.plugin` and `plugin.drip` for every plugin:

1. `AppInfo` on `App`: read-only `id`, `release`, `build`, `channel`, `server`, `undone` (failed release numbers from `releases/state`) and `hasScreen`.
2. `App.observe(AppObserver)`: callbacks `onStart`, `onShown`, `onWell`, `onBug`, `onFailed` (kind only, no message) and `onSync` (runs on the background thread right after an update look). Every callback is guarded so a plugin cannot slow or crash the app.
3. `early: true` in `plugin.drip`: instantiates the plugin in `Plugins.begins()`, before `main`, just as `Bugs` and `Log` already do.

**Counting starts and crashes.** Only starts with a screen count (headless jobs do not, until a user opens the app). `onStart` writes a small
`open` marker in `noBackupFilesDir/counts/open` on a background thread; each start is finalized into the queue once — at `onWell` (10 s,
background, normal exit or restart), at `onFailed`, or on the next start if an old `open` marker was left behind by a crash. So a start is
never split across two messages and `bad <= starts` always holds, even if one start hits both a bug and a crash.
Before `allow(true)` (when `ask` is `true`) and after `allow(false)`, nothing is recorded, no id is made and nothing is sent. On a first install
before `setup` or `onShown`, the first start stays only in memory so an `ask: true` app never records or sends even if `main` crashes.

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
bug 1 Range 3:7 0:2
undone 8
```

| Line | Meaning and bounds |
|---|---|
| `msg` | 16 random hex chars per frozen batch, for retry deduplication (not a phone id) |
| `app`, `build`, `release`, `channel` | App id, 16-hex build short name (omitted if none), release number (`0` without updates), active channel (omitted if none) |
| `day` | UTC `YYYY-MM-DD` when the counts were collected |
| `id`, `id_source` | 32 hex chars (128 bits) and `keystore` or `random`; **both omitted when `phones` is `.Off`** |
| `starts`, `bad`, `bug_starts`, `crashes` | Non-negative counts since the last sent batch (`bug_starts <= bad`, `crashes <= bad`, `bad <= starts`) |
| `bug <count> <place>` | Up to 16 lines per message; `<place>` matches `[A-Za-z][A-Za-z0-9]*( [0-9]+:[0-9]+){0,32}`, max 256 bytes, readable by `drip bug` |
| `undone <number>` | Up to 16 lines; release numbers tried and undone on this phone since last sent |
| `mem_warn`, `mem_over`, `mem_peak <band> <n>` | Optional (omitted when 0; reserved for soft/hard memory limits): starts over soft/hard limit (`<= starts`), peak band (`32`, `64`, `96`, `128`, `more` MB) |

**Never sent:** any script or `private` value, memory contents, error or log message, IP or email address, name, phone model or OS version with the id,
`ANDROID_ID`, IMEI, or any advertising id.

**When it sends:** once every 24 hours when there is unsent data, or sooner after a bad start (bug, crash or undone release, at least 60 s after
the last attempt). **Never at app start or before the first screen.** With `Updates`, sending runs in `onSync` right after the update look on
its background thread, reusing the radio wake and keep-alive connection. Without `Updates`, it runs on a low-priority background thread after
`onShown` / `onWell`. When offline or on error, batches stay in `noBackupFilesDir/counts/queue` (capped at 16 KB, oldest dropped first) with
backoff from 60 s up to 1 h. It never blocks startup and never decides whether a release is good.

## The phone id

- **Settings:** `phones` is `.Off` (no id), `.Month` (**default**, rotates every UTC `YYYY-MM` so daily and monthly user counts work without
  long-term tracking), or `.Always` (one id until uninstall or clear data).
- **How it is made:** lazily on a background thread only when sending is allowed and due. A 32-byte random device-bound salt is kept in
  `noBackupFilesDir/counts/salt`, and an export-blocked `HmacSHA256` key (`drip-counts-id`) is generated in `AndroidKeyStore`.
  `id = HMAC(keystore_key, salt + "\n" + app + "\n" + period)[0..16]` (`id_source keystore`), where `period` is `YYYY-MM` or `always`.
- **Fallback:** if Keystore fails, `id = HMAC(salt, app + "\n" + period)[0..16]` (`id_source random`). The server keeps only the counts of each source.
- **Deletion:** `Counts.allow(false)` or `phones: .Off` deletes the Keystore key and salt file immediately. Neither is ever backed up.

## On the server (Part B, design only)

- **Ingest (`POST /<app>/counts`):** checks `<= 4 KB`, known app and release, valid `bug` syntax and deduplicates `msg` in a 65,536-entry ring.
  A phone `day` more than 1 day ahead or 7 days behind is stamped with the server's UTC day. **No phone IP is stored or logged.**
- **Aggregation (no single message is kept):** per `(app, day, release, build, channel)` counters (`starts`, `bad`, `bug_starts`, `crashes`,
  `undone` attributed to the undone release, `id_keystore`, `id_random`, plus additive memory counters `mem_warn`, `mem_over` and 5 peak bands),
  top 64 `bug` places (plus `other_bugs`), and a user sketch per `(app, day, release)` and `(app, month)`.
- **User sketch (own code, no crate):** sorted set of up to 256 64-bit hashes of `id` (exact for small apps), upgrading to HyperLogLog (`p = 12`,
  4,096 1-byte registers = 4 KB, standard error `1.04 / sqrt(4096) ≈ 1.6%`, merged by byte-wise `max`). Can report "about 1,240" but never who.
- **Store (folder or S3 bucket, multi-server safe):** each server flushes in-memory deltas every 5 minutes (and on shutdown) to its own immutable
  file `counts/<app>/<YYYY-MM-DD>/<node>-<seq>` (zero locks, 1 PUT per active app per 5 min). Background ticks compact parts into `merged` and
  drop days older than `counts_days` (default 90).
- **Pages and CLI:** `/dashboard/<app>/counts` (and `GET /api/<app>/counts` for `drip counts app.drip`, login/key required) show daily and monthly
  phones, starts, each release beside the one before it (including memory warnings, stops and peak bands, with a top warning when clearly higher
  than before), and bugs by starts hit with a copyable `drip bug` command. Plain HTML and inline SVG with a data table, zero JavaScript.

## Stopping by itself (Part C, design only)

- **Off by default.** Set per channel: `drip channel app.drip main --stop-at "2% twice from 200"` (or `3x`, `off`). Memory warnings never stop a
  release by themselves unless explicitly configured.
- **Rule:** stops only a release still rolling out (`.next` with share < 100 or active plan), never one at 100%, and **never rolls back** (that
  needs a signing key). Fires when `starts >= from`, `bad / starts >= rate`, `bad / starts >= prev_rate * mult` (against the previous good release),
  and at least `max(20, from / 10)` distinct bad ids reported (when ids exist).
- **Log and plans:** writes `"stopped by itself: 31 of 412 starts, before 3 of 5,000"` to the app log; a person can resume with one click. A plan
  step may also wait for starts (`--share "10, 100 after 6h and 200 starts"`).

## False messages

An app holds no secret, so any stranger can send `POST /<app>/counts` with forged fields.

| A stranger can | A stranger cannot | Mitigations |
|---|---|---|
| Inflate starts, users, bugs or crashes on the charts | Ship, alter or roll back code (releases are signed) | Known apps/releases only; 4 KB body cap; per-id cap (50 starts, 16 bugs/day) |
| Trigger auto-stop to hold up a partial rollout by forging >= 20 ids | Stop a release at 100%, or hide the stop from a human | Require >= `max(20, from / 10)` distinct bad ids; human sees log and resumes in one click |
| Fill the 64-bug list if sent before real bugs | Exhaust server disk/memory, inject HTML/shell, or read data | Fixed 4 KB HLL, 90-day retention, strict bug regex, top-64 eviction, login required to read |

With `phones: .Off`, a stranger needs no distinct ids to spoof bad starts, so auto-stop is weaker and easier to trip.

## Decisions

| Decision | Reason |
|---|---|
| Opt-in via `use counts` and `answer Counts` (not `answer Bugs`) | `Bugs` is auto-included in every app; separating `Counts` guarantees zero bytes when unused and lets apps keep their own `answer Bugs` |
| Public `AppInfo`, `AppObserver` and `early: true` in `plugin.drip` | Every plugin (analytics, switches, crash tools) gets lifecycle and sync hooks with no private door |
| Plain line text over `POST /<app>/counts` | Matches `drip slip 1` and `drip-server`'s HTTP parser; tiny, auditable, no JSON parser needed |
| Ride along in `onSync` after the update look | Avoids extra radio wakes, reuses keep-alive TLS, and guarantees zero startup cost |
| Keystore HMAC-SHA256 + device-bound salt, monthly default | Non-exportable, no hardware/ad ids, deleted on opt-out, accurate DAU/MAU without cross-month tracking |
| `bad` deduplicates bug + crash in one start | Keeps `bad <= starts` so percentages and auto-stop thresholds are always truthful |
| Exact set up to 256, then 4 KB HyperLogLog (`p = 12`) | Exact for small apps, ~1.6% error and constant 4 KB for 100k+ phones, trivial merge across servers |
| Per-node delta files flushed every 5 minutes | Works on S3 buckets and multiple servers with no locks and very few bucket calls |
| Stamp wildly skewed phone clocks with server UTC day | Broken phone clocks still report bugs without polluting old/future day files |
| Auto-stop only pauses `.next` and never rolls back | Limits forged-message damage to a visible pause that a human clears in one click |
