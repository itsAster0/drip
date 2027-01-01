# Counting starts, bugs and phones

The plugin `counts` counts phones, starts, starts that end with a bug or a crash, which bugs hit them, and undone releases. **An app without `use counts` sends nothing and has no byte, class or permission of it.** The phone and server work together, and the server can [stop a bad release by itself](#stopping-by-itself-part-c).

## On the phone (Part A)

```
use counts
settings counts { phones: .Month  ask: false }

fn main() {
  open(Home())
}
```

| Call | Does |
|---|---|
| `settings counts` | Sets phone id mode (`.Off`, `.Month`, `.Always`), whether to wait for `allow(true)`, and send timing (`interval`, `retry`, `backoff`, `timeout`) |
| `Counts.allow(yes: bool)` | Persists user consent. `false` stops recording, deletes the id and clears queued counts |
| `Counts.allowed() -> bool` | Whether sending is allowed (`true` when `ask` is `false` unless turned off; `false` until `allow(true)` when `ask` is `true`) |
| `Counts.set_id(id: text?)` | Uses an id of the app's own of 1 to 64 characters without control characters instead of the phone's random one; `nil` goes back to the random one. Waits for `allow`, and `allow(false)` deletes it |
| `CountsServer.to(url: text)` | Optional host-checked effect (`pub effect CountsServer(host: text)`) to send to another `https://` server than the release server; checked against `needs CountsServer("..")` by the build and engine |

A `test answer Counts` and `test answer CountsServer` in `counts.drip` answer these in headless `drip test` with no phone and no network.

**Public plugin interface.** `counts` uses no private door. Three general hooks are added to `drip.plugin` and `plugin.drip` for every plugin:

1. `AppInfo` on `App`: read-only `id`, `release`, `build`, `channel`, `server`, `undone` (failed release numbers sent by Rust with the release) and `hasScreen`.
2. `App.observe(AppObserver)`: `onStart`, `onShown`, `onWell`, `onBug`, `onFailed` (stable R8-safe kind only, no message) `onMemory` (highest band, warning and lowering) and `onSync`. All callbacks run off the engine and main threads on a serial background worker (`onSync` runs on `Server.kt`'s thread after an update look), guarded against exceptions, allocating nothing when unused.
3. `early: true` in `plugin.drip`: instantiates the plugin in `Plugins.begins()`, before `main`, as `Bugs` and `Log` do.

A [refresh](release.md#refreshing-a-release) keeps the release number this start began with, including its bugs and crashes.
The next start uses the refreshed number. A phone that was behind reports the new number when it starts that release.

**Starts, bugs, crashes and `cut`.** Only starts with a screen count (headless jobs do not, until opened). `onStart` writes an `open` marker (`pid`, `started_at`, `build`, `release`, `channel`, `day`, `had_bug`) in `noBackupFilesDir/counts/open` on a background thread. Each start is finalized once: at `onWell` (10 s, background, normal exit or restart), at `onFailed`, or on the next start if an old `open` remained. At `onWell`, `CountsCore` replaces `open` with a one-line `alive` marker (`pid|started_at|app|build|release|channel|day`); if the process later crashes (`onFailed` after `onWell`, or on Android 11+ / API 30+ `ActivityManager.getHistoricalProcessExitReasons` matching `pid` with a timestamp not before `started_at` and reason `CRASH`, `CRASH_NATIVE`, `ANR` or `INITIALIZATION_FAILURE`), the phone records `late_crashes` without touching `starts` or `bad`. Three early outcomes stay separate: **script bugs** (`bug_starts`, in `bad`), **real crashes** (`crashes`, in `bad`), and **`cut`** (ended early for another or unknown reason: user swipe, low memory, battery, or any leftover `open` on Android 8–10 / API 26–29 where exit reasons do not exist). **`cut` is reported and shown, never in `bad`.** So `bad <= starts` always holds, even when a late crash arrives in a later batch. Before `allow(true)` (when `ask` is `true`) and after `allow(false)`, nothing is recorded, no id is made and nothing is sent; on a first install before the module supplies its settings, the first start stays in memory only so an `ask: true` app never records or sends even if `main` crashes.

## Every byte that leaves the phone, and when

An update request for `patches/<from>/<to>.gz` reveals both module hashes, which can single out someone in a small group or preview even without a phone id. The server neither logs nor counts these requests, but a proxy or bucket may log them.

One plain-text `POST <server>/ext/counts/<app>` per `(build, release, channel, day)` bucket. Headers: `Content-Type: text/plain; charset=utf-8`,
`Content-Length`, and `User-Agent: drip` (never Android's default, which holds the phone model). HTTPS only (except `http://127.0.0.1` in tests),
no redirects, 10 s connect and read timeouts by default (`counts.timeout`), at most 4 KB per message.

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
mem_warn 1
mem_lower 2
mem_peak 32 3
mem_peak 64 1
bug 1 Range 3:7 0:2
undone 8
```

| Line | Meaning and bounds |
|---|---|
| `msg` | 16 random hex chars per frozen batch, for retry deduplication (not a phone id) |
| `app`, `build`, `release`, `channel` | App id, 16-hex build short name (omitted if none), release number (`0` without updates), active channel (omitted if none) |
| `day` | UTC `YYYY-MM-DD` when the counts were collected |
| `id`, `id_source` | 32 hex chars (128 bits) and `keystore` or `random`; with `Counts.set_id` the app's text and `own`. **Both omitted when `phones` is `.Off`** |
| `starts`, `bad`, `bug_starts`, `crashes`, `late_crashes`, `cut` | Non-negative counts since last send (`bug_starts <= bad`, `crashes <= bad`, `bad <= starts`, `starts + late_crashes <= 50`; `late_crashes` and `cut` are omitted when 0; `cut` is never in `bad`) |
| `bug <count> <place>` | Up to 16 lines; `<place>` matches `[A-Za-z][A-Za-z0-9]*( [0-9]+:[0-9]+){0,32}`, max 256 bytes, readable by `drip bug` |
| `undone <number>` | Up to 16 lines; release numbers tried and undone on this phone since last sent |
| `mem_warn`, `mem_over`, `mem_lower`, `mem_peak <band> <n>` | Optional (omitted when zero): starts with a warning, a hard failure (place on the Memory bug line) or a lowered cap (`<= starts`), peak band (`32`, `64`, `96`, `128`, `more` MB) |

**Never sent:** any script or `private` value, memory contents, error or log message, IP or email address, name, phone model or OS version with the id,
`ANDROID_ID`, IMEI, or any advertising id.

**When it sends:** once every 24 h by default (`counts.interval`) with unsent data, or sooner after a bad start (bug, crash or undone release, at least 1 m after the last attempt by default via `counts.retry`). **Never at start or before the first screen** for a working app. With `Updates`, sends in `onSync` right after the update look (reusing radio wake and keep-alive TLS); without `Updates`, on a background thread after `onShown` / `onWell`. **Failure before first screen:** after rollback, the older release reports `undone <n>`; if nothing to go back to (`onFailed`), `Server.failed()` triggers `onSync` (or a background send runs once the failure page is up, respecting `counts.retry` and consent). Offline batches stay in `noBackupFilesDir/counts/queue` (<= 16 KB, oldest dropped) with backoff from `counts.retry` (1 m) to `counts.backoff` (1 h) by default; **HTTP 400, 413 and 422 drop the rejected batch** so later batches are not blocked, while **401, 403, 404, 429, 5xx and network errors keep it** for retry. Never blocks startup or decides if a release is good.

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
- **An id of the app's own:** `Counts.set_id(id: text?)` sends 1 to 64 characters without control characters instead of the phone's id, with `id_source own`. `nil` goes back to the random one. It waits for `allow` like everything else, `allow(false)` deletes it, it's in no backup, log or trace, and is never mixed with the random one. The id isn't proven: anybody can send one. It's for showing, never for access. A developer who uses it has to ask people first where the law says so.

## On the server (Part B)

`POST /ext/counts/<app>` needs no login. The server checks the cached release log, including every undone number.
Release 0 means a known app without updates. A different server learns of a release on its next look.
A day more than seven days behind or one ahead becomes today in UTC. Repeating one of the last 65,536
message numbers for this app on this server does nothing. The ring is shared across apps.
A batch over 50 starts or 16 bug occurrences gets HTTP 400 so the phone can drop it and move on.
With `id_source own` the server counts the message as a phone and a bad phone like the other ids, under
the source `own`, and the id itself is written nowhere. If the server was built with
`counts_with(|message| ..)` beside plain `counts`, it hands each counted message with an id of its own to
that function after the answer: the app, id, release, channel, day and numbers. The function can neither
hold up nor break the taking; a bounded queue holds messages for it, and a full queue still counts them
and logs one line. Without that function the totals and phone counts remain, as with other ids.

Per day, release, build and channel it adds the counters, id sources and five peak bands.
An undo counts against the release that failed. It keeps up to 64 bug places per group, dropping the
least frequent into a separate total. A place dropped and seen again can be undercounted.
`cut` never counts as a crash. A hard memory failure stops an event. The app can carry on.

For each day and release, up to 256 different 64-bit hashes of ids stay in sorted order, and the same again for phones that had a bad start.
Someone with a phone id and the files can check membership in a small set. An id of the app's own is
hashed the same way, so somebody with the files and a guessed id can also check whether it is in a small set.
Larger sets use HyperLogLog with 4,096 one-byte registers (typical error 1.6%). The server joins sets across
releases and days to count each id once per day and calendar month. Partial months cover only retained days.
No ids means no phone estimate. The server keeps no message or IP address. A proxy or host may log addresses.

Every five minutes and on a clean server stop each writer creates a new
`counts/<app>/<day>/part-<node>-<seq>`. A retry uses the same name. Once an hour, the server
joins parts into an immutable `snap-<k>` with a sorted list of every folded part name. Only one
writer can create that generation. Parts and old snapshots go after publication. Readers take
the highest generation and unlisted parts, listing again if a file disappears. Each file has a checksum.
The server removes days outside `counts_days` (90 by default). A kill can lose the last five
minutes, longer during a store outage. A retry on another machine or after a restart can count twice.

`drip counts app.drip` uses a login for `GET /ext/counts/<app>` and prints the report in the words above; `--json` prints the part's JSON as it is. A server without the counts part says that it takes no counts. The same report at
`/dashboard/<app>/counts` needs a browser login. It includes unsaved counts from this server,
reporting phone counts and last-day shares for each release, and a 14-day breakdown of reporting
phones by release (a phone that updates during a day counts in both releases for that day).
Files never change, so up to 16 MB of joined days stay in memory and the next look fetches only what is new.
A day with a damaged file is left out, and the report names it. Other days and apps go on.
To bound the size of bug lists, only the newest 1,024 release rows fit. Day and month totals include all releases.
The warning compares consecutive reported releases with at least 200 starts each and at least five
affected starts now. A rise above three pooled standard errors in the rate of memory warnings, hard
failures, bad starts or crashes gets a warning. This filters small samples. It cannot establish cause,
and a warning changes no release.

## Stopping by itself (Part C)

The server can stop a release on its way when too many of its starts are bad. [The release server](server.md#stopping-a-bad-release-by-itself) has the
rule and how to turn it on. It's off at first. It counts `bad` starts, `late_crashes` and undone releases, never `cut` or memory.

A phone that [went back](server.md#taking-a-release-back) counts for the release whose code it runs, not for the one that was taken back. That isn't an undone release either, because nothing failed on the phone.

## False messages

An app holds no secret, so any stranger can send forged `POST /ext/counts/<app>` messages.

| A stranger can | A stranger cannot | Mitigations |
|---|---|---|
| Inflate starts, users, bugs or crashes on the charts | Ship, alter or roll back code (releases are signed) | Known apps/releases only; 4 KB cap; bounded per-id table (last 100,000 app, day and id combinations, 50 starts and 16 bugs each) |
| Stop a release on its way with forged ids, where somebody turned that on | Stop a release that all phones get, or hide the stop | Whoever sees it in the log lets the release go on, and then it isn't stopped again |
| Have a good release taken back for good, where somebody turned on `--revert-bad` as well | Choose the code that runs then | It's off at first, and `drip` warns when it's turned on. Make the release again with a small change |
| Fill the 64-bug list if sent before real bugs | Exhaust disk/memory, inject HTML/shell, or read data | Fixed 4 KB HLL, retention limit, strict bug regex, top-64 eviction, login required to read |

There is room for 1,024 active groups per server, 256 groups and 256 undone releases per app
and day, and 8,192 folded parts per snapshot. When the live table fills, new groups get HTTP 429.
If servers together go over the daily cap, only the first groups merged fit. A flood can crowd out real reports.
Cycling ids can evict old limits. With `phones: .Off` nobody knows how many phones had trouble, so a single one that starts the app again and again can stop a release.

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
| Stopping by itself only ends what is on its way. Taking back is another switch, `--revert-bad` | Forged messages cost no more than a pause that a person sees and ends, unless somebody wants more |
| The ids of phones with a bad start are kept as those of all phones are | One phone that can't start the app says so again and again, and must not stop a release |

## Measurements

On an eight-core Linux sandbox, 100,000 loopback HTTP posts from different invented phones took
100.00 s at 1,000/s. Median round trip was 178 µs, p95 381 µs and p99 826 µs. The test process
(client and server together, release build) used 25.84 CPU seconds. Resident memory rose from
5,440 to 13,028 KiB. No TLS or remote storage was involved. The sketch gave 100, 1,010, 102,029
and 995,123 for 100, 1,000, 100,000 and 1,000,000 ids (0%, +1%, +2.03%, −0.49%).

With 100,000 phones every day, one release, build, channel and writer, one healthy start per phone
and no bugs, 90 days made 25,920 five-minute parts (111,741,120 bytes). Hourly compaction left
90 snapshots totaling 1,128,564 bytes in the folder store. That schedule takes 88,380 object
operations plus hourly scans. Bucket versions and backups cost extra. Reproduce on Linux with
`cargo test --release -p drip-server --lib measure_counts -- --ignored --nocapture`.


The same release demo on an idle Android 14 x86_64 emulator, speed-compiled. Each of 30 rounds force-stopped
and opened all five packages in this order. Times are medians in ms with the middle half in parentheses.
Wall time runs from the window event until the first screen reaches the main thread (`Bench`). Process CPU is
user plus system time in `/proc/<pid>/stat` at that log line, in 10 ms ticks. Sizes are bytes.

| Source and plugins | First screen | Process CPU | libdrip.so | classes.dex | APK |
|---|---:|---:|---:|---:|---:|
| Before counts, `650caadb` | 516.7 (445.4–581.0) | 215 (180–247.5) | 2,232,216 | 230,508 | 2,372,381 |
| `1732296b`, neither | 504.2 (375.5–697.8) | 240 (202.5–265) | 2,232,952 | 230,764 | 2,372,381 |
| Same, counts | 571.7 (423.3–638.7) | 215 (192.5–290) | 2,232,952 | 261,912 | 2,405,149 |
| `85c5d41e`, neither | 513.0 (355.3–582.2) | 255 (192.5–280) | 2,237,184 | 230,808 | 2,376,477 |
| Same, 128 switches | 504.2 (397.9–617.0) | 215 (182.5–250) | 2,237,184 | 245,332 | 2,392,861 |

Counts used `.Month` with `ask: false`. The switches demo read all 128 boolean defaults before opening its screen.
Neither had an update server. The ranges overlap too much to claim a speed difference or prove a zero time cost.
An unused plugin adds no plugin classes or requests. Shared release support still costs space without either plugin.
Between the two builds with neither, the library grew 4,232 bytes and DEX grew 44. Selecting switches added
14,524 DEX bytes and 16,384 APK bytes, with no further library growth.

In a separate optimized headless run, reading a default integer through a getter took 28.05 ns, plain state
8.51 ns and the constant loop 0.69 ns per iteration (medians of 33 runs of 200,000 iterations, with other build work).
For the earlier Android Keystore measurement (`.Month`, background thread), cold key generation and HMAC took
14 ms (13–19 ms, n=5) and warm HMAC took 1.63 ms (0.78–2.72 ms, n=25).
