# Better updates over the air

A plan for eight improvements to [releases over the air](release.md) and [the release server](server.md), checked against today's code, followed by
four shorter sketches (`C`, `A`, `B`, `D`), the build order, what is decided, and what the owner has to decide.

- [x] Sign up to 4,096 bytes of developer JSON in version 8 of the list. A refresh can replace it without changing the code.

## Rules for all of it

- **No crates from outside** in `drip-engine`, `drip-android`, `drip-release`, `drip-server` or `drip` without the owner's yes. `./check` enforces
  this for every crate except `drip`.
- **The engine stays small.** No signing key ever touches a server. Nothing in update requests lets a phone be recognised or tracked.
- **No new syntax in the language.** Where a choice could use new syntax, the plan takes a file or a built-in effect.
- **Nothing has shipped, so old wire and disk forms are replaced cleanly** across `drip-code`, `drip-engine`, `drip-release`, `drip-server`, `drip`
  and Android in the same commit, with no legacy decoders kept.
- **The proof in `model/` and the bytecode check stay true.** Every item below states whether it touches `model/` or `drip-code`.
- **Security invariant.** Neither an old signed list, a revert list for another release, a list of another app or channel, nor a patch may ever move
  a phone to code its signer did not intend for that phone.

---

## 1. Crashes told apart, and a rollback after the first 10 seconds

**For somebody who makes an app.** A user who force-closes or swipes away an update before its first paint no longer wastes the two-try budget and
throws away a good release. A release that crashes five times in a row after 10 seconds or in the background rolls back automatically and reports the
crashes to `counts`, so `--stop-bad` sees them. An app can call `Updates.ready()` to hold back "this release works" until initial setup finishes, up
to a hard time limit.

### What is there today

- `crates/drip-engine/src/release/store.rs:16-18`: `TRIES = 2` (before `shown`), `BAD_STARTS = 3` (before `went_well`).
- `crates/drip-engine/src/release/store.rs:179-205, 233-268`: `pick()` and `pick_new()` increment `state.tries` before running a new release and
  append `1` byte to `<name>.starts` for a good release. `went_well()` (`store.rs:345`) deletes `<name>.starts` and stops tracking crashes.
- `crates/drip-android/src/updates.rs:17, 218-291`: `WELL = 10s`. `Running::works()` calls `went_well()` at 10 s; `engine.rs:414` calls it on
  `News::Background`; `engine.rs:451, 498` call `ended()` on clean exit after `Step::Nothing`. Crashes after 10 s or in the background are ignored.
- `android/engine/Engine.kt:163-199, 460-464, 546-573`: in-process engine failures catch `Throwable` in `Engine.run` without killing the OS process,
  so `getHistoricalProcessExitReasons()` has no record for them.
- `plugins/counts_android/native/CountsCore.kt:839-856`: `exitKind(context, pid)` **already** uses `getHistoricalProcessExitReasons(packageName, pid,
  1)` on API 30+ to classify `REASON_CRASH`, `REASON_CRASH_NATIVE` and `REASON_ANR` as `CRASH` and all others as `CUT`.
- `plugins/counts_android/native/CountsCore.kt:341-356`: `finalizeCurrentLocked()` deletes `open` at `onWell` (10 s or background), so late and
  background crashes never reach `counts` or `--stop-bad` (`crates/drip-server/src/guard.rs:83-94`).
- `crates/drip-server/src/counts.rs:90-104`: `Totals::valid()` requires `bad <= starts`, so a late crash reported in a later batch after `starts` was
  flushed cannot send `starts = 0, bad = 1` without a wire update.

### Exact bytes, fields and commands

- **New file `releases/run`** (atomic rename, unsynced on normal start, synced on `Trying` start, `went_well`, fatal error, or after a crash changes `state`; added to `needed` in `store.rs` `remove_litter()`):
  - `DRUN` (4 bytes), `version: u8 = 1`, `pid: u32` (little-endian), `started_at: u64` (little-endian milliseconds since Unix epoch, to ignore
    reused PIDs), `release_name: [u8; 32]` (SHA-256 of running list), `phase: u8` (`0 = Trying`, `1 = Early`, `2 = Settled`), `engine_fatal: u8`
    (`0` or `1`), `clean_end: u8` (`0` or `1`). Total: 52 bytes.
- **Updated `releases/state`** (`crates/drip-engine/src/release/state.rs`, replaces `DRST` v1 with v2):
  - Add `unconfirmed: u8` (total starts of `tried` without reaching `shown`, safety cap `MAX_UNCONFIRMED = 8` even on known `Clean` exits),
    `early_crashes: u8` (consecutive crashes/unknown exits of `good` before `Settled`, limit `BAD_STARTS = 3`, removing `<name>.starts`), and
    `late_crashes: u8` (consecutive real crashes of `good` after `Settled`, limit `LATE_CRASHES = 5`).
- **JNI start input** (`crates/drip-android/src/lib.rs`, `android/engine/Updates.kt`, `android/engine/Newer.kt`):
  - Pass 13 bytes (`pid: u32`, `started_at: u64`, `last_exit: u8`: `0 = Unknown`, `1 = Clean`, `2 = Crash` for `REASON_CRASH`,
    `REASON_CRASH_NATIVE`, `REASON_ANR`, `REASON_INITIALIZATION_FAILURE`) from Kotlin to `Releases::start_with_info` by reading `old_pid` (5..9)
    and `old_started_at` (9..17) of `releases/run` before Rust locks it and querying `ActivityManager.getHistoricalProcessExitReasons(packageName,
    oldPid, 1)` on API 30+ (through `From30` in `android/engine/Newer.kt`). An exit record only counts when `info.pid == oldPid` and
    `info.timestamp >= oldStartedAt`; otherwise it is `Unknown`.
- **Engine fatal hook**: when `engine::run` returns `Err` (`crates/drip-android/src/engine.rs`) or closes with `Step::Nothing`,
  `Running::failed()` sets `engine_fatal = 1` in `releases/run` (synced) before returning to `Engine.kt`. On clean shutdown, `Running::ended()`
  sets `clean_end = 1` so same-process restarts never count as failures on any Android version.
- **Optional `Updates.ready()`** (in `crates/drip-compiler/src/language.drip`, no new syntax):
  - Add `ready()` (tell) to `pub effect Updates` and `ready_wait: duration = 15s` (clamped to `1s..=30s`) to `settings updates`.
  - `App::new` detects `Updates.ready` in `module.effects`. If absent, `shown()` fires on first painted frame (`News::Drawn`), unchanged. If
    present, `Running` stays in `Step::DrawnWait` (`saved.hold()` active) until `Updates.ready()` arrives or `ready_wait` elapses.
  - On `ready_wait` expiry, going to the background, or ending the engine cleanly with no bug and no crash while in `Step::DrawnWait`, promote
    to `Step::Good` and flush `saved` so offline starts and short visits don't lose user work; if any script bug happened while waiting, fail the
    try at once and trigger `goesBack`.
- **Late crashes in `counts`**:
  - `CountsCore` writes a 1-line `alive` file (`pid|started_at|app|build|release|channel|day`) when `finalizeCurrentLocked(crashed = false)` deletes
    `open`. On next start, if `alive` has `pid != myPid` and `exitKind(old.pid, old.startedAt) == CRASH` (checking `timestamp >= startedAt`), or on
    in-process `onFailed` after `onWell`, increment a new `late_crashes` counter (`late_crashes <n>` line in `drip counts 1`, parsed in
    `crates/drip-server/src/counts.rs`, persisted by replacing `DC2` with `DC3` in `counts/disk.rs`, and folded into `bad` in `Report::starts` at
    `counts/report.rs` so `Guard::is_bad` sees it while keeping `bad <= starts` valid for early starts).
  - Keeping `alive` inside `CountsCore` avoids adding any new JNI or `AppObserver` (`android/plugin/App.kt`) traffic.

### Order of checks on the phone, and power loss

1. Kotlin reads `old_pid` and `old_started_at` from `releases/run` (if present and 52 bytes) and resolves `last_exit` via
   `getHistoricalProcessExitReasons` on API 30+ when `old_pid != current_pid`, requiring `info.timestamp >= old_started_at`.
2. `Releases::start_with_info` locks the releases folder, reads `state` and `run`.
3. If `run` exists and matches `state.tried` (`phase == Trying`):
   - Only a known clean exit (`!engine_fatal && (clean_end || last_exit == Clean)`) refunds `state.tries` (`saturating_sub(1)`); `state.unconfirmed`
     still counts (fail at `>= 8`).
   - Both `Crash` (or `engine_fatal == 1`) and `Unknown` (on any Android version, since exit records can arrive late or clocks can move back) keep
     `state.tries` (fail at `>= 2`).
4. If `run` exists and matches `state.good`:
   - If `phase == Trying` or `Early`: a known clean exit resets `state.early_crashes = 0`; any crash or `Unknown` (on any Android version)
     increments `state.early_crashes` (fail at `>= 3`). If `phase == Trying`, also sync the folder before allowing `saved` writes.
   - If `phase == Settled`: if `engine_fatal == 1` or `last_exit == Crash`, increment `state.late_crashes` (fail `good` at `>= 5`); if known clean
     (`!engine_fatal && (clean_end || last_exit == Clean)`), reset `state.late_crashes = 0`; if `Unknown`, leave `state.late_crashes` unchanged.
5. `pick()` selects the release, writes `state` (synced on transition) and writes fresh `run` (`pid`, `started_at`, `release_name`, `phase`, `0`,
   `0`). For `pick_new()`, `run` is written before `state` so one `sync_folder()` makes both durable. After a crash changes `state`, the new `run`
   (or removal of `run` for `start_unseen` / `inside`) is synced so power loss cannot double-count a crash; when `save()` fails on `start_unseen`,
   `run` stays on disk so the crash is not lost.
6. At `shown()` (and `Updates.ready()` if used): `state.shown()` promotes `tried`, resets `tries`, `unconfirmed`, `early_crashes` and
   `late_crashes` to 0, syncs `state`, and sets `run.phase = 1`.
7. At `went_well()` (10 s or background): resets `early_crashes = 0` if nonzero, writes and syncs `run.phase = 2` (does **not** delete `run`).
8. **Power loss:**
   - Before step 5 `state` sync: previous `state` holds; next boot re-evaluates `run` idempotently.
   - During `run` write: `.new` + rename leaves old `run`, new `run`, or an unreadable file (ignored). In `Trying` and `Early`, missing/unknown
     `run` still counts toward the tight limits (`TRIES = 2`, `BAD_STARTS = 3`), never weakening rollback.
   - After step 7 (battery dies while app runs): `getHistoricalProcessExitReasons` on Android 11+ reports no crash (`Unknown`), so a dead battery
     neither increments `late_crashes` nor resets a real crash streak.

### Who could attack, and which check stops it

- **Broken or malicious signed release trying to dodge rollback by calling `Process.killProcess` / `System.exit(0)` before first screen:**
  `MAX_UNCONFIRMED = 8` caps unconfirmed tries even when Android reports `REASON_EXIT_SELF` or `Clean`, so no release can trap the user in a boot
  loop.
- **Script trying to hang `Updates.ready()` forever to keep `saved.hold()` active or block updates:** hard ceiling `ready_wait` clamped to `30s` in
  native Rust (`updates.rs`), never trust script duration; a script bug before `ready()` fails the try immediately.
- **Attacker sending forged `late_crashes` to `POST /<app>/counts`:** bounded by the same 50-per-id-per-day cap (`counts.rs`), 5-phone minimum
  (`guard.rs`), and `--stop-bad` only pausing `.next` (see item 3 for auto-revert risk).

### What is replaced, and `model/` impact

- Replaces `DRST` v1 with `DRST` v2 (`unconfirmed`, `early_crashes`, `late_crashes`; no v1 decoder kept) and folds `<name>.starts` completely into
  `state.early_crashes`.
- Replaces `DC1`/`DC2` count files with `DC3` carrying `late_crashes` (no older decoder kept).
- `model/` and `drip-code` bytecode verifier: **untouched**. `Updates.ready` is a standard built-in effect in `language.drip`, automatically gated by
  `Kind::Tell` / `lacks()` for older app builds (`if has Updates.ready { Updates.ready() }`).

### Tests

- `crates/drip-engine/src/release/tests.rs`:
  - `clean_exit_before_first_screen_does_not_fail_release`
  - `repeated_unconfirmed_clean_exits_hit_safety_cap` (hostile)
  - `crash_after_ten_seconds_rolls_back_after_five_in_a_row`
  - `clean_exit_resets_late_crash_streak`
  - `unknown_exit_counts_as_failure_in_trying_and_early`
  - `unseen_job_between_crashes_counts_once_and_keeps_crash_when_save_fails`
  - `in_process_clean_restart_never_counts_as_failure`
  - `power_loss_around_run_marker_never_loops`
- `crates/drip-android/src/updates.rs`:
  - `updates_ready_holds_saved_until_called`
  - `updates_ready_background_saves_and_promotes`
  - `updates_ready_clean_restart_saves_and_promotes`
  - `updates_ready_timeout_promotes_without_bug_and_fails_with_bug` (hostile)
- `crates/drip-server/src/tests/counts.rs`:
  - `late_crashes_trip_stop_bad_and_respect_per_id_limit` (hostile)
- `android/test/UpdateTests.kt`:
  - `updates: clean kill before paint keeps release, native crash rolls back`
  - `updates: five late crashes roll back and tell counts`

### Cost and dependencies

- **Cost:** ~1.5 KB DEX (`Engine.kt`, `Updates.kt`, `CountsCore.kt`), ~2 KB `libdrip.so`; cold start adds ~0.3–1 ms on API 30+ (one IPC to
  `ActivityManager.getHistoricalProcessExitReasons` only when `releases/run` has a different PID, 0 ms on warm in-process starts); ~320 lines Rust,
  ~140 lines Kotlin.
- **Depends on:** nothing. Touches `drip-engine/src/release/{state,store}.rs`, `drip-android/src/{updates,engine,app,lib}.rs`,
  `android/engine/{Updates,Engine}.kt`, `plugins/counts_android/native/CountsCore.kt`, `crates/drip-server/src/counts*`.

### Doubts

- **Timeout behavior of `Updates.ready()`:** Fail-open (promote after `ready_wait` if no bug) protects offline users from rolling back a healthy app,
  but lets a release deadlocked on a spinner pass as good. Fail-closed (rollback on timeout) catches deadlocked spinners, but rolls back healthy
  updates whenever a user opens the app offline if the developer tied `Updates.ready()` to a network call. Because a deadlocked spinner is less
  common than opening an app offline, fail-open + immediate fail on any script bug is safer.
- **`REASON_ANR` false positives:** Low-end phones can ANR once under heavy background load. Five consecutive crashes (not five total) avoids false
  rollbacks, and resetting the streak on any clean exit keeps it strict.

---

## 2. Files that are packed already, and `ETag` / `If-None-Match` (304)

**For somebody who makes an app.** Static buckets and CDNs without `drip-server` in front serve gzipped modules (~3× smaller) while keeping range
resume working on cut downloads. An unchanged `.list` is answered with `304 Not Modified`: no bytes, nothing to read, and no signature to check.

### What is there today

- `crates/drip-server/src/pack.rs:1-75`: `drip-server` gzips `files/<sha256>` on the fly via `gzip -9 -c` with an 8-item RAM LRU.
- `crates/drip-server/src/bucket.rs:95-103`: `Bucket::once` writes `files/*` plain with `Cache-Control: public, max-age=31536000, immutable`, no
  `.gz` sidecar (`docs/server.md:123`).
- `crates/drip/src/release.rs:1522-1546`: `serve()` writes only plain `release/server/files/<sha256>`.
- `android/engine/Server.kt:364-419`: sends `Accept-Encoding: gzip` on `files/` when `from == 0`, sends no `If-None-Match`, and throws
  `IOException("the server said 304")` on HTTP 304 (`Server.kt:389`).
- `crates/drip-server/src/http.rs:64-145, 268-302, 355-374`: `Head` has no `if_none_match`; `Answer` has no `etag`; `reason()` lacks `304`.
- `crates/drip-server/src/lib.rs:365-374, 497-505`: `/<app>/switches` and `.list`/`.next` return no `ETag` and never return `304`.
- `plugins/switches_android/native/SwitchesAnswer.kt:69-115`: sends no `If-None-Match` and ignores everything except `200`.

### Exact bytes, fields and commands

- **Pre-packed files `files/<sha256>.gz`:**
  - `drip release` (`crates/drip/src/release.rs:1522`) and `drip-server` (`keeper.rs:433` `put`) compress each module once with `gzip -9 -n -c` (`-n`
    drops filename and mtime for reproducible bytes) and write `files/<sha256>.gz` whenever `gz.len() < plain.len()`.
  - `Bucket::once` (`bucket.rs:95`) sets `Cache-Control: public, max-age=31536000, immutable` and `Content-Type: application/octet-stream` (never
    `Content-Encoding: gzip` on `.gz`, so S3/CDNs do not double-encode or strip it). Plain `files/<sha256>` stays unchanged for `Range` resume.
  - `drip-server` (`lib.rs:467` `file()`) serves `files/<sha256>.gz` straight from the store (retiring the 8-entry RAM cache in `pack.rs`) and still
    answers `GET files/<sha256>` with `Accept-Encoding: gzip` by serving the stored `.gz` with `Content-Encoding: gzip`.
  - On the phone (`crates/drip-engine/src/release/download.rs:273` `next_file`, `Server.kt:364`): when `from == 0`, `Download` asks for
    `files/<sha256>.gz` first and falls back to `files/<sha256>` on `missing()` (403/404), keeping the state machine testable in Rust. On
    `from > 0` (resumed download), it asks only for plain `files/<sha256>` with `Range: bytes=<from>-`.
  - Unpacking `.gz` streams through `GZIPInputStream` capped strictly at `want.most` (`file.size`) bytes, then verified by SHA-256 of the plain bytes.
- **`ETag` and `If-None-Match` (304):**
  - Server (`http.rs`, `lib.rs`): on `200` for `.list`, emit `ETag: "<sha256-of-body>"` (quoted 64-hex). Parse
    `If-None-Match` in `http.rs::parse` (max 256 bytes, reject duplicate header or control chars). Compare after stripping optional `W/` prefix; if
    equal, reply `HTTP/1.1 304 Not Modified\r\nETag: "..."\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n` with empty body.
  - Phone cache file `releases/etags` (beside `state`, added to `needed` in `store.rs:597` `remove_litter()`):
    - Magic `DETG` (4 B), `version: u8 = 1`, `context_hash: [u8; 32]` (SHA-256 of `(running_id, ready_id, key.turn)`), `count: u8`
      (<= 8), entries: `path_len: u16`, `path`, `etag_len: u8` (1..=128), `etag` (32 or 64 hex letters), trailing `sha256` (32 B).
    - **Rule:** store an `ETag` for a `.list` **only** when its signature is right and the answer was `Here`: the phone runs this release, or has it
      ready for the next start. That is the usual case. Not after `Older`, because a server could give each phone another old release to know it by.
      Never for a release whose download broke off.
    - Whenever `context_hash` changes (new release installed/ready/failed, new APK, new key turn), drop stale entries automatically.
  - `Want` (`download.rs:51`) gains `etag: Option<String>`. `Server.kt` sends `If-None-Match: <etag>` when present, captures response `ETag` on `200`,
    and reports `unchanged` on `304` (`Updates.came(place, look, status: Int, etag: ByteBuffer)` where `status` is `0 = Missing`, `1 = Body`,
    `2 = Unchanged`). On `Unchanged`, `Download::unchanged()` pops that `Place` without parsing or calling `verify`.

### Order of checks on the phone, and power loss

1. `Download::new` loads `releases/etags`; if `context_hash` mismatches or file is corrupt, treats it as empty.
2. For each `.list`, attaches cached `etag` (if any) to `Want`.
3. `Server.kt` sends `GET` with `If-None-Match`.
   - `304`: calls `Download::unchanged()` -> pops `Place`, zero list parse, zero ECDSA verify, moves to next `Place`.
   - `200`: streams bytes (capped at `most`), passes response `ETag` to `Download::ended()`, which verifies ECDSA + checks list, and only records
     `ETag` if settled with no missing files.
   - `404`/`403` (spare): deletes any cached `ETag` for that path and pops `Place`.
4. For missing files at `from == 0`: fetches `files/<sha256>.gz`, streams gunzip capped at `file.size`, verifies `sha256(plain) == file.name`. On
   404/403 or corrupt gzip stream, falls back to plain `files/<sha256>`.
5. **Power loss:** `releases/etags` is a pure cache written atomically via `write_whole` (no `sync_folder` needed). If lost or corrupt, the next
   look simply fetches `200` once and repopulates it.

### Security and `model/` impact

- **Zip bomb / double-gzip on `.gz`:** `Server.kt` caps unpacked reads at `want.most` (`file.size` from the signed `List`) and refuses
  `Content-Encoding: gzip` on a `.gz` URL. Plain bytes must match the signed SHA-256.
- **An `ETag` must not become a cookie.** A server could give each phone something of its own and know the phone again by what it sends back.
  Two rules stop that. A test for each sends such an answer and looks that nothing of it goes out again (hostile).
  - The phone keeps an `ETag` only when it is the SHA-256 or the MD5 of the bytes that came with it. `drip-server` sends the first, S3 and R2 send
    the second for a file that was put there in one piece. `Server.kt` works both out with `MessageDigest`. Any other is dropped.
  - Only for `.list`, and only after its signature was checked. All of its bytes are signed, so a server can't make one for a single phone (a second
    valid signature can be made from the first one, which tells two groups apart and no more). What
    stands before the list in `.next` isn't signed, and neither are the switches: a server could change a word there for each phone, and the hash
    would give it away. So those two are always fetched whole. Both are small, and `.next` is only there while a release goes out in steps.
- **What is replaced:** `crates/drip-server/src/pack.rs` RAM cache is replaced by pre-packed `.gz` in the store; `Updates.came(.., there: Boolean)`
  is replaced by `came(.., status: Int, etag: ByteBuffer)`.
- **`model/` and `drip-code`:** untouched.

### Tests

- `crates/drip-engine/src/release/download.rs`:
  - `unchanged_304_skips_parse_and_verify`
  - `an_etag_that_is_no_hash_of_the_list_is_never_sent_back` (hostile)
  - `next_never_keeps_an_etag` (hostile)
  - `another_release_or_key_drops_the_etag`
  - `interrupted_file_download_does_not_cache_list_etag`
  - `gz_file_falls_back_to_plain_on_404_and_resumes_plain`
  - `gzip_bomb_stops_at_signed_file_size` (hostile)
- `crates/drip-server/src/tests.rs`:
  - `etag_and_if_none_match_return_304_for_a_list_only`
  - `malformed_or_duplicate_if_none_match_is_refused` (hostile)
  - `put_writes_prepacked_gz_with_immutable_cache_in_bucket`
- `android/test/UpdateTests.kt`:
  - `updates: 304 skips the signature check`
  - `updates: static bucket serves prepacked gz and resumes plain`

### Cost and dependencies

- **Cost:** ~1 KB DEX (`Server.kt`, `Updates.kt`), ~2 KB `libdrip.so`; 0 ms added at cold start (saves ~1–3 ms ECDSA + radio
  bytes on every unchanged poll); ~220 lines Rust, ~90 lines Kotlin; store grows by ~30% for `.gz` sidecars.
- **Depends on:** nothing. Touches `drip-engine/src/release/download.rs`,
  `drip-server/src/{http,pack,bucket,lib}.rs`, `drip/src/release.rs`, `android/engine/{Server,Updates}.kt`.

### Doubts

- **Extra 404 on old servers for `.gz`:** If a phone asks `files/<sha>.gz` first against a plain folder that wasn't packed, it pays one 404 before
  falling back to `files/<sha>`. Since nothing has shipped and both `drip release` and `drip-server` write `.gz`, every real deployment has `.gz`.

---

## 3. Back to the version in the app, and a pre-signed revert list

**For somebody who makes an app.** `drip rollback app.drip AndroidManifest.xml --to-app --send` sends a signed list under 1 KB that brings phones
straight back to the release inside their APK with no module download, while still checking saved values. At `drip release --send`, you can pre-sign
a single-purpose revert list (from N back to N-1 or to the app) so the dashboard and `--stop-bad` can pull back phones already on N without ever
giving a key to the server.

### What is there today

- `crates/drip-engine/src/release/list.rs:41-70`: `List` has no `to_app` or `way_back` fields; `files` always lists module files.
- `crates/drip-engine/src/release.rs:170-210`: `accept()` checks `key`, `can_run`, `made_for`, `saved_changes`. `can_run()` rejects
  `release.number <= inside.number`.
- `crates/drip-engine/src/release/store.rs:276-284, 405-470`: `load()` always reads `list.files` from disk; `is_newer()` rejects `id.number < has`.
- `crates/drip-android/src/updates.rs:157-159`: requires `modules.len() == 1`.
- `crates/drip-release/src/back.rs:164-275`: `back()` always requires an older sent release and its module files on disk.
- `crates/drip-release/src/slip.rs:22-35, 285-430`: `Slip` has `air`, `inside`, `past`, `build`, no pre-signed revert papers.
- `crates/drip-server/src/guard.rs:83-150`, `crates/drip-server/src/state.rs:835-940`: `--stop-bad` and `--stop` only clear `.next`; phones already on
  release N keep N (`docs/server.md:367`).

### Exact bytes, fields and commands

- **`List` additions** (`crates/drip-engine/src/release/list.rs`), in two steps:
  - `to_app: u8` (`DREL` v4): `0` = module files, `1` = run the module inside the APK. `List::decode` enforces that `files` and `gone` are empty then.
  - `way_back {from: u64, to: u64}` and `preview` (`DREL` v6), at the end. `from` is the release that is taken back and equals `number`. `to` is the
    release whose code runs then, or 0 for the app's own, and only then `to_app` is set. Weights are empty. Data comes from the target.
  - Size of such a list: header + app + key + `saved` types (~250–700 bytes, under 1 KB).
- **Commands:**
  - `drip rollback app.drip AndroidManifest.xml --to-app [--send] [--yes] [--try] [--data release.json]`:
    - Builds one `to_app = true, number = last + 1` list per active build group using that build's `inside` list.
    - Runs `unread()` (`back.rs:337`) and `told()` (`back.rs:358`) comparing `inside` against every release since `inside.number`, prints all
      saved-value warnings, stops if any saved value became unreadable, and strips only fields-dropped-without-default names from `list.saved` (exact
      same rule as `back.rs:258`).
    - Records `back to app` in both `sent/<n>.about` and `Slip` (via `BackTo::App`, never using `0`).
  - `drip release app.drip AndroidManifest.xml --send [--revert-to-app | --no-revert]`:
    - For each `Way::Air` group at release `N` it signs a second list `R_N` by default ([decided](#for-the-owner)). `drip-release/src/way_back.rs`
      makes it as `drip rollback` would right after `N`, so it has the same rules for saved values. It leads to the good release before `N` for these
      builds that wasn't taken back, or else to the app.
    - `Slip` has a line `way_back <list-sha> <signed-sha>` for each. `drip_release::take()` checks the key (`Signer::First`), the release, the app, the
      builds, the preview, the files (only what older releases have), the saved values, and that it leads to a release which wasn't taken back.
  - When the code to go back to can't read what `N` saves, no `R_N` is signed. The release goes out all the same, and `drip release` says that a
    server can't take this one back, and why.
- **Server activation (`drip-server`):**
  - `Landed` stores `ways_back`: the signed papers and where each leads, never a key.
  - `Change::Revert { channel, release }` comes from the dashboard's button "Bring back phones on release N" or `drip channel <ch> --revert`.
    `Change::Bad` does the same when `--revert-bad` is on.
  - After it, `.list` leaves `N` out, and `.next` serves `R_N` with a share of 100 and no rule, for each build and key by itself: where a newer
    release is on its way, that one has the place, and where `.list` has a newer one, `R_N` isn't needed.
  - No channel can give `N` to more phones, and no way back that leads to `N` is used.
  - A phone that couldn't write `.chance` still asks for `.next` when it has any release, because `R_N` isn't about chance.
  - A preview that ended serves its `R_N` for 7 days. `.list` answers `410` at once. The phone takes `R_N` first and leaves the preview after that.

### Order of checks on the phone, and power loss

1. `open()` verifies ECDSA signature before reading any list bytes.
2. `list.preview` has to be the preview whose channel gave it. Otherwise `Error::OtherPreview`.
3. **For a way back:**
   - Must be `Signer::First` (never `Signer::Second`).
   - One of `state.good`, `state.tried` and `state.next` must have the number `from`, other code than `R_N` and than the app's own, and be no way
     back itself. Otherwise `Error::NotFrom`, and the phone goes on to `.list`.
4. `accept()` verifies `list.key == state.key`, `list.app == inside.app`, `list.made_for == inside.short_name()`, `lacks(inside, list)` empty, and
   `saved_changes(running, list)` empty (runs for BOTH `--to-app` and `R_N`!).
5. If `list.to_app`: `Download` downloads 0 files -> `Releases::finish()`. If `R_N` points to `N-1`'s module, `Releases::take` checks disk first
   (often `before` already holds `N-1`'s module -> 0 bytes downloaded!).
6. At `Releases::finish()` for `R_N`: writes the list, sets `state.next`, and puts the `Id` of `N` into `state.taken_back` (`DRST` v4), apart from
   `failed`, because nothing went wrong with it on this phone. `state` is synced.
7. The next `Releases::start` runs the older code. The phone calls itself by the number of the release whose code it is (`Releases::called`), so bugs and
   counts belong to that one.
8. **Power loss:**
   - Before the `state` sync in `finish()`: the phone still runs `N`, and the next look fetches `R_N` again.
   - After it, before `shown()`: `R_N` is tried up to 2 times like any release. `saved.hold()` stays active until `shown()`. If `R_N` itself fails, the
     phone goes on to what came before `N`, or to the app's own code, and never to `N`.

### Who could attack, and which check stops it

- **Compromised server replays `R_10` against a phone on release 11 (or 50) to downgrade it:** the phone has no release 10 to go
  back from (`Error::NotFrom`).
- **Compromised server serves `R_10` to a phone on release 9:** the same check. The phone uses `.list`.
- **Compromised server serves `R_10` of another app or another build `short_name`:** stopped by `app`, `made_for` and `key` checks in `accept()`.
- **Compromised server tampers with `to_app` or `way_back` bits or swaps `R_10` with an older release 2:** stopped by ECDSA signature over the
  entire `DREL` bytes.
- **Compromised server activates `R_10` while release 10 is actually healthy:** a server holding `R_10` *can* move phones on 10 back to 9 (that is the
  delegated capability). It cannot inject code, cannot go further back than 9 (or `inside`), and cannot stop release 11 once shipped.
- **Stranger sends forged `POST /<app>/counts` to trigger `--stop-bad` + auto-revert:** if `--stop-bad` activates `R_10` automatically, an
  unauthenticated flood of 5 fake phone IDs forces phones on 10 back to 9 for good. So `--revert-bad` is a switch of its own, off at first, and
  the usual way is a person with a login.

### What is replaced, and `model/` impact

- `DREL` v4 adds `to_app` at the end. Large pictures (item 8) made it v5, and the way back with the name of a preview v6. Each time an app that doesn't know it says clearly that it needs a newer one.
- `model/` and `drip-code`: **untouched** (the inside module was already checked and is unchanged).

### Tests

- `crates/drip-engine/src/release/{tests,way_back_tests}.rs`: the phone takes a way back only from its release and only once, power loss at every step, the
  second key, other builds, other previews, and what runs when the old code fails.
- `crates/drip-release/src/way_back_tests.rs`: where each way leads, when there is none and why, and that a phone would take it.
- `crates/drip-server/src/tests/way_back.rs`: a release on its way, paused and for all, other channels, `--revert-bad`, previews, `prune`, hostile slips, and a stop of
  the program at every step.
- `crates/drip/tests/server.rs`: `drip release --send` and `drip channel --revert` from end to end.
- `android/test/UpdateTests.kt`: `updates: a release is taken back by the server without a key`, `updates: a way back to the app needs no module` and
  `updates: a preview that ended brings its phones back`.

### Cost and dependencies

- **Cost:** ~0.5 KB DEX, ~3 KB `libdrip.so`; 0 ms added at cold start; ~380 lines Rust, ~20 lines Kotlin.
- **Depends on:** none (item 1 improves the crash signal feeding `--stop-bad`, and item 6 can reuse `R_N` when a preview TTL expires, but both build
  independently). Touches `drip-engine/src/release/{list,store,download}.rs`, `drip-engine/src/release.rs`, `drip-release/src/{back,slip,lib}.rs`,
  `drip/src/{rollback,release,send}.rs`, `drip-server/src/{state,keeper,dashboard,guard}.rs`.

### Doubts

- **Taking back on unauthenticated `counts`:** a few hundred forged requests could make release 10 fail for good on every phone that has it. So `--stop-bad` only
  pauses, `--revert-bad` is off by default, and the button needs a login and a yes.
- **Touches of a key on a stick (item 4):** one more signature for each build at every release. `--no-revert` leaves it out.

---

## 4. Signing outside, encrypted keys by default, and `drip release --refresh`

**For somebody who makes an app.** Keys no longer sit unencrypted on disk: `drip keys` encrypts `.keys/release.pem` and `.keys/second.pem` with a
passphrase by default, and writes `.keys/release.der` so `--try` and `drip built` need no passphrase. Teams can sign with KMS, a YubiKey/PKCS#11
token or any wrapper via `DRIP_SIGN_CMD` / `--sign-cmd` with no new crates. `drip release --refresh` re-signs the current module hashes with a fresh
date so phones can tell "quiet month" from "blocked network".

### What is there today

- `crates/drip-release/src/sign.rs:47-69, 131-142`: `Keys::make()` calls `openssl ecparam -name prime256v1 -genkey -noout -out` — plain unencrypted
  PEM on disk (`docs/release.md:457`).
- `crates/drip-release/src/sign.rs:102-115`: `Keys::build_public()` already reads `.keys/release.der` when no private key is present.
- `crates/drip-release/src/sign.rs:157-161`: `sign()` invokes `openssl dgst -sha256 -sign <private>` directly; no external signer hook exists.
- `crates/drip/src/server.rs:124-150`: `as_developer()` signs `drip permission 1` with `Keys::signed()`.
- `crates/drip-release/src/lib.rs:558-566`: `same_content()` returns `Way::Nothing` when code and saved values didn't change, so nothing can re-sign
  the same hashes with a new `made_at` (`docs/release.md:452`).

### Exact bytes, fields and commands

- **Encrypted keys by default (`drip keys`):**
  - Replace `generate()` (`sign.rs:131`) with `openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:prime256v1 -aes-256-cbc -out <path>`
    (file created with mode `0600` before invoking `openssl`).
  - Always write `.keys/release.der` beside `.keys/release.pem` (and `.keys/second.der` beside `.keys/second.pem`).
  - `Keys::first_public()` reads `.keys/release.der` first (falls back to `openssl ec -pubout` only if `.der` is absent), so `--try`, `drip built`,
    and `drip sync` never prompt for a passphrase.
  - Passphrase entry for local encrypted PEM: `drip` prompts once on `/dev/tty` (echo off via `stty -echo` + restore guard) per command invocation
    and feeds the passphrase to `openssl dgst -sha256 -sign <pem> -pass stdin <temp-payload-file>` (payload written in a `0700` temp folder, deleted
    immediately, zero secrets in argv or env, zero `unsafe`). Only an explicit `drip keys --no-passphrase` creates an unencrypted key (for tests).
- **External signer (`--sign-cmd <cmd>` / `DRIP_SIGN_CMD`, and `--sign-second-cmd` / `DRIP_SIGN_SECOND_CMD`):**
  - Replaces `.keys/release.pem` when set; `.keys/release.der` is still required on disk as the pinned public key.
  - Precedence: `--sign-cmd` flag overrides `DRIP_SIGN_CMD` env var, which overrides local `.keys/release.pem`.
  - Invocation: `/bin/sh -c <cmd>` with:
    - `stdin`: exact raw bytes to sign (the `DREL` list, `drip slip 1` text, or `drip permission 1` text).
    - Environment variables:
      - `DRIP_SIGN_KIND`: `list` | `revert` | `slip` | `permission`
      - `DRIP_SIGN_APP`: app id
      - `DRIP_SIGN_KEY`: `first` | `second`
      - `DRIP_SIGN_SHA256`: 64-hex lowercase SHA-256 of `stdin` (so AWS/GCP KMS or PKCS#11 wrappers can sign the 32-byte digest directly, bypassing
        KMS's 4096-byte raw-message cap while `DREL` lists can be up to 256 KB).
    - `stdout`: raw ASN.1 DER ECDSA-P256-SHA256 signature (`1..=72` bytes).
    - Non-zero exit or bad length -> hard error with trimmed `stderr`.
  - **Mandatory post-sign verification:** `drip-release` immediately runs `sign::verify(&pinned_public_der, payload, &sig)` (`sign.rs:164`). Wrong
    key, raw 64-byte `(r||s)` instead of DER, or corrupted bytes stop the release before anything is written or uploaded.
  - **Batching note:** `Server::as_developer()` caches the 4-minute `Drip-Key` permission (`crates/drip/src/server.rs:134`), so a single-build
    `drip release --send` makes 3 signer calls (`permission`, `list`, `slip`) — or 2 if `.keys/login` handles reads/uploads and `--sign-cmd` signs
    only `list` and `slip`.
- **`drip release --refresh`:**
  - `drip release app.drip AndroidManifest.xml --refresh [--send] [--yes] [--try] [--sign-cmd ..]`
  - Reads the latest sent list per active build group from `release/sent` (does **not** recompile scripts, just like `drip rollback`), keeps the exact
    same `files`, `features`, `saved`, `gone`, `hosts`, `exports`, `important_at`, `urgent_at`, and `data` unless replaced, sets `number = last + 1` and
    `made_at = now()`, signs, and writes/sends.
  - A phone that runs the same files, saved values, hosts and exports only takes the new date and number. It asks for no restart and shows nothing.
  - Records `refresh of <base_code_number>` in `sent/<n>.about` and `Slip` (`refresh of <n>`), so `History::code_of()` (`back.rs:45`) maps it to
    `<base>` and `@-1` skips refreshes just like rollbacks.
  - Refused while a release is on its way, waits or is paused, and for previews.

### Order of checks on the phone, and power loss

- The signature and the list are checked as for any release. `Id` has a third part, `code`: the SHA-256 of what runs, without number, date, data,
  weight and capabilities. `failed` and `run` go by it. So code that failed on a phone stays refused under any number, also after a rollback.
- **A phone that runs this code already** writes the new list, syncs its name and replaces `state` once. The tries, the crash counts and the release
  before stay as they are, also in the middle of a try. Nothing else is downloaded, and nothing is ready for the next start.
- **A phone that is behind** takes it as any release. Power loss is the same as for any release (`docs/release.md`).

### Who could attack, and which check stops it

- **Attacker with read access to developer disk, backup or dotfile sync:** previously stole unencrypted `.keys/release.pem` and could sign arbitrary
  apps; now stopped by PKCS#8 AES-256-CBC passphrase (or no private key on disk at all with KMS/YubiKey via `DRIP_SIGN_CMD`).
- **Misconfigured or hijacked `DRIP_SIGN_CMD` returning another key's signature:** stopped before writing/sending by immediate `sign::verify` against
  pinned `.keys/release.der` (and `kept.last_key()` in `release/sent`).
- **Malicious server holding back `--refresh` (freeze attack):** cannot forge a newer `made_at` without the key; phones expose the stale
  `Releases::age()` so the app or monitoring detects the freeze.
- **Malicious server replaying an old `--refresh`:** stopped by `state.least` (`id.number < has` rejected).

### What is replaced, and `model/` impact

- **Keys that exist stay as they are and go on working.** `drip keys --protect` puts a passphrase on them: it writes the new file beside the old one,
  signs and checks something with it, and only then replaces it. The key itself doesn't change, so no phone notices.
- Replaces unencrypted `Keys::make()` default in `crates/drip-release/src/sign.rs`. Old `Keys::signed` takes a `Signer` config (external command or
  local PEM + passphrase provider).
- `model/` and `drip-code`: **untouched**.

### Tests

- `crates/drip-release/src/tests.rs`:
  - `external_sign_cmd_signs_list_and_passes_env_and_sha256`
  - `external_sign_cmd_wrong_key_or_raw_rs_is_refused` (hostile)
  - `external_sign_cmd_nonzero_exit_writes_nothing` (hostile)
  - `keys_make_encrypts_pem_and_writes_release_der`
  - `refresh_reuses_exact_hashes_updates_date_and_skips_in_history`
- `crates/drip/tests/release.rs`:
  - `release_try_and_built_work_with_only_release_der`
  - `release_refresh_needs_no_script_compile_and_zero_phone_file_downloads`

### Cost and dependencies

- **Cost:** 0 bytes in APK; 0 ms at phone cold start; ~280 lines Rust in `drip-release` and `drip`, 0 lines Kotlin, 0 new crates.
- **Depends on:** nothing. Touches `crates/drip-release/src/{sign,slip,back,lib}.rs`, `crates/drip/src/{cli,release,rollback,server,send}.rs`,
  `crates/drip-server/src/state.rs` (for `refresh of` in `Slip`).

### Doubts

- **The `openssl` of macOS (LibreSSL 3.3) is weaker:** it has no `-v2prf` and no `-iter`, so it protects a key with 2,048 rounds instead of 600,000.
  A passphrase needs 12 characters for this reason. Keys from either open and sign on both: tried by hand with LibreSSL 3.3.6 and OpenSSL 3.0.13.
- **Passphrase prompting without a crate:** Reading a passphrase once via `stty -echo` on `/dev/tty` works on Unix/macOS, not Windows (Drip targets
  macOS/Linux today). Passing `-pass stdin` requires writing the public payload (list/slip, not secret) to a `0700` temp file; that's safe because
  the payload isn't secret and `verify()` already does this (`sign.rs:164`).

---

## 5. Small patches (`patches/<from-sha256>/<to-sha256>`)

After a small edit the phone can get a few kilobytes instead of the whole module.
The signed list alone decides what counts. Patches are outside the list and slip.

### Exact bytes, fields and commands

- **Patch format (`crates/drip-engine/src/release/patch.rs`, `#![forbid(unsafe_code)]`, ~150 lines total for make + apply):**
  - Header (73 bytes):
    - `DPAT` (4 B)
    - `version: u8 = 1` (1 B)
    - `from: [u8; 32]` (SHA-256 of base file)
    - `to: [u8; 32]` (SHA-256 of expected output file)
    - `to_size: u32` little-endian (`<= MAX_FILE`, must equal `file.size` from the signed `List`)
  - Body: sequence of commands until EOF:
    - `0x00` `off: u32` `len: u32` — **Copy** `base[off..off + len]` (`len > 0`, `off.checked_add(len) <= base.len()`,
      `out.len().checked_add(len) <= to_size`).
    - `0x01` `len: u32` `[u8; len]` — **Insert** `len` literal bytes (`len > 0`, `pos.checked_add(len) <= patch.len()`,
      `out.len().checked_add(len) <= to_size`).
  - Trailer check: at EOF, `out.len() == to_size` and `sha256(&out) == to`. Any violation returns `Err`.
- **Generator (`patch::make(base: &[u8], target: &[u8]) -> Vec<u8>`):**
  - Fixed-window (16-byte) hash index over `base` (single-slot table of 65,536 `u32` offsets -> 256 KB, O(n) time), greedy forward match extension
    emitting `Copy` (for matches >= 16 bytes) and `Insert` (merging consecutive literals).
  - Keep both forms only if each is shorter than the plain target and the packed patch is at most 70% of the packed target.
- **Where they are made**
  - `drip release` and `drip sync` make `release/server/patches/<from>/<to>` and `.gz` for a static folder.
  - `drip-server` uses the same generator when a release lands. It uses the last five different modules of the group
    on the channel, plus store builds. A preview can come from `main`, and a phone can go back with a later release.
    The original build modules are already on the server. Extra `--inside` choices are only recorded locally.
  - The store syncs a separate file before linking it into place, or creates a whole object in a bucket. It publishes
    the packed copy last. Errors leave out patches. No request makes one.
  - `GET` and `HEAD` check both names and serve immutable bytes as for modules. `prune` counts both forms
    and removes them when either module goes.

### Order of checks on the phone, and power loss

1. Verify the signed list. Pictures and `to_app` use no patches. A partly downloaded file resumes as usual.
2. For a different module, try just `patches/<running>/<target>.gz`, including when the running module came from
   the APK. Read less than the signed size before and after unpacking. Keep the patch in memory on the download thread.
3. Check the header against the request and signed size, hash the base before copying and check each range.
   The base, patch and result each fit in `MAX_FILE`.
4. Require the signed length and SHA-256. Use the same `Releases::file` as a whole download, then the same
   `finish` and instruction check at startup. The result goes through `.new`, sync and rename. The base never changes.
5. On any error up to and including writing the module, ask at once for the whole module in this look, packed first.
   A failed patch costs no failed update. Power loss needs no patch cleanup.

### Who could attack, and which check stops it

- **Network or compromised server alters unsigned patch bytes to inject code:** stopped by `sha256(&out) == file.name` against the ECDSA-signed
  `List`.
- **Hostile patch tries OOM / decompression bomb (`to_size = 4 GB` or repeated `Copy` of 4 MB):** stopped because download is capped at `file.size`,
  `to_size` must equal `file.size <= MAX_FILE`, and every `Copy`/`Insert` checks `out.len().checked_add(len) <= to_size`.
- **Hostile patch uses integer overflow (`off = u32::MAX, len = 10`):** stopped by `checked_add` and safe slice bounds (`#![forbid(unsafe_code)]`).
- **Hostile server serves corrupt patches to block updates:** stopped because a single failed patch falls straight back to `files/<to>` within the
  same look.

### What is replaced, and `model/` impact

- Nothing is replaced; patches are a strictly additive transport optimization under `files/`.
- `model/` and `drip-code`: **untouched** (reconstructed module bytes are byte-for-byte identical to the signed module, then checked by
  `drip_code::check` as always).

### Tests

- `drip-engine` checks hostile commands, every cut, a wrong base, random changes, long repeats, fallback,
  a full disk, resuming and power loss at each write.
- `drip-server` checks the five bases and store build, immutable responses, a bucket, concurrent releases,
  power loss and pruning. `drip` checks sync, previews and a round trip on compiled weather modules.
- `updates: a patch updates in fewer bytes and a damaged one brings the whole module` checks both trips on Android.

### Doubts

- **Real savings on Drip bytecode: measured, so it gets built.** Twelve edits of `samples/weather` (124,769 B, packed 34,071 B), each compiled
  and compared with the module before, by the format above, then gzip:

  | Edit | Packed patch | Of the packed file |
  |---|---|---|
  | one word, one colour, one longer text | 116–135 B | under 1% |
  | a new helper, a new field in a type | 333–584 B | 1–2% |
  | a new state, a removed branch, one more text, one number | 1.5–2.7 kB | 4–8% |
  | a new branch with a text | 4.7 kB | 14% |
  | two new views | 3.8 kB | 11% |
  | all edits of `main.drip` at once | 7.6 kB | 22% |

  The median is about 5%, and the limit was 60%. bsdiff gives a median of 1%, which is 1–6 kB less for each update. That isn't worth its bzip2
  and its longer code on the phone.

---

## 6. Channels for a preview, `drip preview` with link and QR, and local `group`

**For somebody who makes an app.** `drip preview app.drip AndroidManifest.xml login-fix --ttl 14d` pushes a build to a self-expiring channel
`preview/login-fix` and prints a link and a terminal QR code for testers; after 14 days the server ends the channel and phones return to `main`.
An app can tag a phone locally with `Updates.set_group("qa")` so `--for "group qa"` targets testers without sending any tag to the server.

### What is there today

- `crates/drip-server/src/state.rs:209-212`, `android/engine/Channels.kt:87-88`: `is_channel()` allows only `[a-z0-9][a-z0-9-]{0,29}` — **no `/`**!
- `crates/drip-server/src/lib.rs:375`, `crates/drip-server/src/keeper.rs:391`: routes expect 4 segments (`/[app]/[channel]/[short]/[list]`) and
  `list_deep(app, 2)`.
- `crates/drip-server/src/counts.rs:197`, `counts/disk.rs:109`: `counts` validates `channel` with `is_channel()` and max length `30`.
- `docs/server.md:284`: ordinary channels can never be removed.
- `crates/drip-engine/src/release/rule.rs:17-60`: `Facts` has 5 fields (`android`, `language`, `cpu`, `maker`, `model`); `parse_wire()`
  (`rule.rs:280`) already treats unknown rule words as `Clause::Unknown` ("not me").
- `android/engine/Channels.kt:56-65`, `crates/drip-android/src/updates.rs:330`: passes 8 newline-separated lines from Kotlin to Rust.
- `crates/drip/Cargo.toml:33`: `qrcode` is a `[dev-dependency]` only (for testing the camera scanner), not a normal dependency.

### Exact bytes, fields and commands

- **Preview channel names, isolation & TTL:**
  - `is_channel(name)` allows either a regular name `[a-z0-9][a-z0-9-]{0,29}` OR `preview/<slug>` where `<slug>` matches `[a-z0-9][a-z0-9-]{0,29}`
    (max 38 bytes; bump `counts/disk.rs:109` channel cap from `30` to `40`). No other `/` is allowed; `preview` itself is reserved.
  - `Updates(...)` constructor (`android/engine/Updates.kt`, `Channels.kt`) **refuses** `preview/` as the build's `own` channel — previews can
    only be joined.
  - **Signed preview isolation:** a release made by `drip preview` carries `preview <slug>` in its signed slip and in `release/sent/<n>.about`
    (mutually exclusive with `back to`). From this follows:
    - The server accepts such a slip only into `preview/<slug>` (never any other channel, share, schedule or dashboard choice), and a slip without
      `preview <slug>` never lands in a preview channel.
    - `History::good`, `runs()`, `plan()`, `back()`, `back_to_app()`, `latest_for_inside()`, `--diff` and env comparison leave previews out, so
      `@`, `@-1`, `drip rollback`, `drip rollback --to-app` and `drip release --inside` never pick a preview, and `--to` with a preview version is
      refused with a clear sentence.
    - A rollback is never put into preview channels (a phone in a preview always polls its own channel too).
    - Release numbers still count up over all releases including previews, because a phone never takes a lower number.
  - `Channel` (`crates/drip-server/src/state.rs`) gains `expires_at: Option<u64>`, and `State` keeps `expired_previews: BTreeSet<String>`.
  - A server refuses more than 50 active previews per app at a time with a clear sentence. Ended preview files may be pruned like any other
    unreferenced files (and previews don't consume the `--keep N` rollback window).
  - New `Change` variants in `crates/drip-server/src/state.rs`:
    - `Change::Preview { channel: String, ttl: u64 }` (TTL from `1h` to `90d`, default `14d`; creates or extends `preview/<slug>`).
    - `Change::Expire(String)` (written by `Keeper::tick()` as `PLAN = "the plan"` once `now >= expires_at`, or early by a login from CLI or
      dashboard; removes the channel from `state.channels` and adds it to `expired_previews`, so `Keeper::show()` deletes `<app>/preview/<slug>/*`).
  - HTTP routing (`crates/drip-server/src/lib.rs`): 5-segment match `([app, "preview", slug, short_name, list], _)` and landing page
    `([app, "preview", slug], _)`; `Keeper::show()` cleans both regular channels and `<app>/preview/<slug>/<short>/*`.
  - Expired preview response: `drip-server` returns `410 Gone` for `/<app>/preview/<slug>/<short>/<turn>.list` (even with `If-None-Match`) when
    `preview/<slug>` was expired in the log.
  - **Phone return to `main`:** ONLY `410 Gone` on a joined preview channel's `.list` ends that preview on the phone: `Server.kt` clears `joined`
    to `null` and deletes `releases.channel`. A `404` does **not** end it (because `404` also means there is nothing for this build yet). Static
    buckets cannot return `410`, so phones there keep asking (one small request per look, while their own channel is still asked too). A `410` on
    the phone's own channel or on a non-preview joined channel changes nothing. After a preview ends, a phone keeps the preview's code until its own
    channel has a higher release number.
- **`drip preview`, landing page, dashboard and QR code:**
  - `drip preview app.drip AndroidManifest.xml <slug> [--ttl 14d] [--allow-saved] [--yes] [--try] [--data release.json]`:
    - Stops when a saved value or a type in one is new or different from non-preview releases, or when anything is `gone`, unless `--allow-saved`
      is given (which warns what stays on testers' phones and that later releases are checked against it).
    - Creates/renews `preview/<slug>` with `--ttl` (requires login), compiles and signs the release with `preview <slug>`, sends it to
      `preview/<slug>` (never `main`), states that phones keep the preview's number after expiry until their own channel passes it, and prints:
      - Join URL: `https://<server>/<app>/preview/<slug>` (plain HTML landing page on `drip-server`: no scripts, strict CSP,
        `Cache-Control: no-store`, shows only app id, slug and end time; identical 404 for never-existed and expired slugs; button opens
        `<app-id>://preview/<slug>` when the id is a valid URI scheme, or shows only the channel name to type when `_` or another non-scheme
        character is present).
      - Terminal QR code holding the `https` landing page address, rendered with Unicode half-blocks (`▀`, `▄`, `█`, ` `) via a plain-Rust Version
        1–6 Byte-mode EC-L encoder in `crates/drip/src/qr.rs` (up to 134 bytes, 0 new crates, verified for every length 1..=134 against the
        `[dev-dependencies]` `qrcode` crate; addresses above 134 bytes print a clear sentence and only the address).
  - `drip channel app.drip preview/<slug> --ttl 14d` extends an active preview, `--end` ends it early, and the dashboard shows previews apart from
    channels with their end time, plus buttons to end early or extend (login, confirm, log).
- **Local `group` (`Updates.set_group` + `--for "group ..."`):**
  - `language.drip:1680-1697` (`effect Updates`, no new syntax):
    - `group() -> text?` — returns current local group (`nil` if none).
    - `set_group(name: text?) -> nil` (Drip has no arity overloading, so `group` + `set_group` mirrors `channel` + `join`).
  - Name rule: `[a-z0-9][a-z0-9-]{0,29}`, case-insensitive normalized to lowercase; invalid name is ignored and logged to `told`.
  - Storage: `noBackupFilesDir/releases.group` (`AtomicFile` in `Channels.kt`, persisted only at `settles()` after `shown()`, just like
    `releases.channel`!).
  - Wire to Rust: `Channels.lines()` grows from 8 lines to **9 lines** (9th line is `group`); `updates::channels()` reads 9 lines; `Facts` gains
    `group: String`; `Fact::ALL` adds `Fact::Group` (`"group"`), matching exact lowercase string (supports multiple values: `group qa staff`).
  - Changing group triggers a rate-limited look (sharing `last.changed` 1-minute cooldown with `join`).

### Order of checks on the phone, and power loss

1. Script calls `Updates.set_group("qa")` (or `Updates.join("preview/login-fix")` from a preview link handler).
2. In memory `Channels` updates `group` / `joined`; if `!isNew`, writes `releases.group` / `releases.channel` atomically via `AtomicFile`. If
   `isNew`, holds in memory until `Releases::shown()` -> `Server.settles()`.
3. Next look passes the 9-line `Facts` to Rust. `Download` checks `preview/<slug>` (`.next`, `.list`) and then `own` (`main`'s `.next`, `.list`).
4. For any `.next`, `Rule::parse_wire` evaluates `group` locally before ECDSA verify. `group` never leaves the phone in any header or URL.
5. **Power loss:** `AtomicFile` guarantees old or new `releases.group` / `releases.channel`; if a new release crashes before `shown()`, neither file
   was written, so the phone reverts cleanly.

### Who could attack, and which check stops it

- **Broken or malicious script looping `Updates.set_group` / `Updates.join`:** rate-limited to 1 look per minute (`Server.kt:251`); `own` (`main`)
  is always polled too so no script can strand a phone on a dead preview channel; unshown releases never persist channel or group.
- **Someone scanning or guessing a preview QR/URL:** `preview/<slug>` is public like `beta`, holds no secrets, and expires automatically at `--ttl`.
  Signed with the app key, so nobody can upload to a preview channel without the signing key and a server login.
- **Hostile server dropping `--for "group qa"` from `.next`:** `.next` is unsigned (same as today), so the server can widen a signed release to
  other phones on that channel, never forge code or downgrade. Note: fetching a module file unique to `group qa` still reveals to the server that
  the phone matched `group qa` (same privacy limit documented in `docs/release.md:478`).

### What is replaced, and `model/` impact

- Replaces the 8-line `Channels.lines` contract with 9 lines across `Channels.kt` and `updates.rs:330` (both compiled together, no legacy 8-line
  branch kept).
- `model/` and `drip-code`: **untouched**. `Updates.set_group` / `Updates.group` are built-in effects, checked by `lacks()` for older builds.

### Tests

- `crates/drip-engine/src/release/rule_cases.txt` & `crates/drip-server/src/tests.rs`:
  - `shared_table_of_rules_on_server_and_phone` (extended with `group qa`, `group qa staff`, invalid group names)
- `crates/drip-server/src/tests.rs`:
  - `preview_channel_expires_at_ttl_and_returns_410`
  - `preview_channel_refuses_path_traversal_and_nested_slashes` (hostile)
- `crates/drip/src/qr.rs`:
  - `qr_encoder_matches_dev_qrcode_crate_for_preview_urls`
- `crates/drip-android/src/updates.rs`:
  - `channels_come_as_nine_lines_with_local_group`
- `android/test/UpdateTests.kt`:
  - `updates: expired preview channel returns phone to main`
  - `updates: local group matches rule without leaving phone and rolls back if unshown` (hostile)

### Cost and dependencies

- **Cost:** ~1.5 KB DEX (`Channels.kt`, `Server.kt`, `Engine.kt`), ~1 KB `libdrip.so`; 0 ms at cold start; ~420 lines Rust (including ~160 lines QR
  encoder in `drip`), ~80 lines Kotlin, 0 new crates.
- **Depends on:** item 3 (optional: attaching a pre-signed revert `R_N` lets expired
  previews pull testers back to `main` immediately). Touches `drip-engine/src/release/rule*`, `drip-android/src/updates.rs`, `android/engine/`,
  `drip-server/src/{state,keeper,lib,counts,dashboard,words}.rs`, `drip/src/{cli,channel,qr}.rs`.

### Doubts

- **Global release numbers and `saved` pollution from abandoned previews (largest design snag here!):** Today, release numbers are global per app and
  `drip release` checks `saved` types against every release in `release/sent` (`drip-release/src/lib.rs:160`). If a developer runs `drip preview` for
  an experimental PR (release 11) and later abandons that PR:
  1. Testers who installed preview 11 have `state.least = 11` and stay on preview 11 even after `preview/<slug>` expires, until `main` ships release
     12 (unless item 3's pre-signed revert `R_11` is served during a grace window before channel deletion!).
  2. Any new `saved` value added in preview 11 enters `release/sent` and would trigger "saved `foo` is gone" errors on `main`!
  - **Fix:** `drip preview` refuses any `saved` schema additions/changes or `gone` names unless `--allow-saved` is passed. After a preview ends,
    phones leave the preview channel on `410 Gone` and keep its code until their own channel has a higher release number. Pre-signed revert (`R_N`,
    7-day grace window) comes with the second half of item 3.

---

## 7. `drip-server prune`, `drip release --diff`, and per-release phone counts

**For somebody who makes an app.** `drip-server prune --keep N --older-than D` reclaims old module and patch storage safely across all apps while
never touching logs, papers or anything reachable by channels, `.next`, builds or rollback windows. `drip release --diff` shows source, size,
capability and saved-value changes before signing. `/dashboard/<app>/counts` (and `drip counts`) shows how many phones are on each release in plain
server-rendered HTML.

### What is there today

- `crates/drip-server/src/main.rs:8-13`: only `new`, `login`, `logout`, `check`, `run` — no `prune`.
- `crates/drip-server/src/store.rs:14-44`: `Store` has `read`, `create`, `replace`, `remove`, `list`, `list_deep`, no file age/mtime helper.
- `crates/drip/src/sync.rs:127-200`: `modules()` downloads every module of every release in `release/sent`, and `give_back()` re-uploads every
  module missing from the server — pruning without updating `sync` would break `drip sync`!
- `crates/drip/src/release.rs:307-332`: `drip release --try` prints counts only, no diff. `crates/drip/src/rollback.rs:194-212` already decodes
  embedded sources from `sent/<n>-<short>.lines`.
- `crates/drip-server/src/counts.rs:128-135` & `counts/disk.rs:41-55`: **`Day.people: BTreeMap<u64, Sketch>` is already collected and persisted per
  release!**
- `crates/drip-server/src/counts/report.rs:73-112`: `Report::add()` currently folds `day.people.values()` into daily/monthly totals and drops the
  per-release `Sketch`, so `dashboard/counts.rs:25-41` shows starts/bugs/memory per release but no phone count per release!

### Exact bytes, fields and commands

- **`drip-server prune <folder> --keep N --older-than D [--try] [--yes]`:**
  - Defaults: `--keep 10` (must be `>= 1`), `--older-than 30d` (must be `>= 1d`, parsed by `state::span()`).
  - Add `Store::modified(&self, path: &str) -> io::Result<Option<u64>>` (filesystem mtime in `Folder`, `<LastModified>` in `Bucket::names()`).
  - **Pin set (computed across ALL apps in `apps/` before deleting anything, because `files/` and `patches/` are shared!):**
    1. Every module hash referenced by any list in `state.shown()` (all channels' `.list` and `.next`, including active reverts).
    2. Every module hash referenced by any `channel.waiting` (`--at`) release.
    3. Every module hash referenced by every `slip.build` (all app builds recorded in `slips`, matching `release/builds`!).
    4. Every module hash referenced by the newest `N` distinct code releases of each app (`--keep N`, counting rollback windows) OR any release with
       `slip.at >= now - D`.
    5. Every `air_assets` hash (item 8) referenced by any pinned release above.
  - **What may be deleted:**
    - `files/<sha256>` and `files/<sha256>.gz` NOT in the pin set AND whose `modified` age is `>= max(D, 1h)` (the 1-hour floor guarantees an
      in-flight `drip release --send` uploading parts before its slip lands is never deleted!).
    - A release that needs a file which is already there gives it a new date (a folder sets the time, a bucket gets it again). Otherwise `prune` could
      delete an old file between the look for it and the slip. Hostile test: `prune_spares_an_old_file_that_a_release_needs_again`.
    - `patches/<from>/<to>` (and `.gz`) where `<to>` is not among the newest `N` releases or either `<from>`/`<to>` is unpinned, and age `>= 1h`.
  - **Never deleted:** `apps/<id>/log/*`, `apps/<id>/state`, `apps/<id>/papers/*`, `sessions/*`, `counts/*`, `damaged/*`.
  - **Coordination with `drip sync` (`crates/drip/src/sync.rs:127-200`):**
    - Handle HTTP 404 in `sync::modules()` for releases older than `keep`: print `"Skipped X pruned old modules"` instead of failing `drip sync`, and
      in `give_back()` only re-upload modules for releases reachable by channels or the newest `keep` (or when `--restore` is passed).
  - `--try` lists exact counts and total bytes that would be freed and changes nothing.
- **`drip release app.drip AndroidManifest.xml --diff [--full]`:**
  - Read-only (no key, no server needed; works standalone like `--try` or alongside normal `drip release` before the confirmation prompt).
  - For each `Way::Air` group, compares the planned `Release` against `prev = runs(build, &kept.sent)`:
    - Source files added / removed / changed with `+added -removed` line counts (from `sent/<prev>-<short>.lines` via `Lines::decode`; `--diff --full`
      prints a compact unified diff using a ~60-line LCS/Myers diff in plain Rust, no new crate).
    - Module size delta: plain bytes, `.gz` bytes (item 2), and patch bytes from `prev` (item 5).
    - Added/removed `features`, `hosts`, `permissions`, `saved`, `gone`, `exports` (switches defaults), and `air_assets` (item 8).
    - Changed env fingerprints (`check_env_changes`, `release.rs:1729`), weight and data.
- **Per-release phone counts on `/dashboard/<app>/counts` (and `drip counts`):**
  - In `crates/drip-server/src/counts/report.rs`:
    - Add `release_people: BTreeMap<u64, Sketch>` (joined across all retained days for each release) and `recent_people: BTreeMap<u64, Sketch>`
      (last reported UTC day, plus `day_releases: BTreeMap<String, BTreeMap<u64, u64>>` for the last 14 UTC days).
    - Expose `phones` (last day and total) and `%` share of last-day reporting phones per release in `Report::rows()` and `Report::text()`.
  - In `crates/drip-server/src/dashboard/counts.rs`:
    - Add a **Phones** column to the **Releases** table showing `"about 1,240 phones on the last day (62%, 1,890 in all)"` with an
      accessible server-rendered
      inline `<svg class="bar">` (same CSP-safe pattern as `dashboard.rs:787`, zero JS).
    - Add a **Releases by day (last 14 days)** section with a server-rendered stacked `<svg>` chart and HTML table beneath it, noting plainly that a
      phone which updates during a day counts in both releases for that day.

### Order of checks on the phone, and power loss

- None of item 7 runs on the phone (`0` phone changes).
- On the server, `drip-server prune` is crash-safe: it computes the complete pin set across all apps first, checks `modified` age before each
  `store.remove()`, and never touches `log/` or `papers/`. If killed midway, re-running `prune` finishes removing remaining unpinned files; if an
  error occurs reading any app's book or papers, `prune` aborts **before** deleting any file!

### Security and `model/` impact

- **Partial app failure during `prune`:** if any app in `apps/` is damaged or unreadable, `prune` MUST abort without deleting anything so shared
  `files/<sha256>` belonging to that app are never lost.
- **HTML escaping on `/dashboard/<app>/counts`:** all values go through `Page::text` / `put!()` (`dashboard.rs:48-84`) under existing strict CSP
  (`default-src 'none'; style-src 'self'`, `dashboard.rs:37`).
- **What is replaced:** `Report::add()` keeps `release_people` instead of discarding per-release `day.people` keys.
- **`model/` and `drip-code`:** untouched.

### Tests

- `crates/drip-server/src/tests.rs`:
  - `prune_keeps_channels_next_waiting_builds_and_window_and_never_touches_log_or_papers`
  - `prune_respects_shared_files_across_two_apps_and_aborts_on_damaged_app` (hostile)
  - `prune_spares_recent_unreferenced_uploads_inside_grace_window` (hostile)
- `crates/drip-server/src/tests/dashboard.rs`:
  - `counts_page_shows_per_release_phones_share_and_14_day_table`
- `crates/drip/tests/release.rs`:
  - `release_diff_shows_sources_sizes_features_and_saved_changes`
  - `sync_handles_pruned_old_modules_without_failing`

### Cost and dependencies

- **Cost:** 0 bytes in APK; 0 ms at phone cold start; ~480 lines Rust (`prune` ~200, `--diff` ~180, counts report/HTML ~100), 0 lines Kotlin, 0 new
  crates.
- **Depends on:** nothing (if items 2, 3, 5, 8 land later, each adds 5–10 lines to `prune`'s pin set and `--diff`'s size line). Touches
  `drip-server/src/{main,store,bucket,counts/report,dashboard/counts}.rs`, `drip/src/{cli,release,sync}.rs`.

### Doubts

- **Knowing which builds are still in `release/builds`:** The server sees every build ever shipped in `slips`, not when a developer deletes build 1
  from `release/builds` in git. Pinning every `slip.build` forever is safe (each build's inside module is ~50–120 KB), and an optional
  `--drop-builds-older-than` can wait until a real server has hundreds of store builds.
- **Multi-day phone counts per release:** Summing a release's `Sketch` across 90 days counts every phone that *ever* ran release 8 in the last 90
  days, which makes old releases look bigger than they are *today*. Showing **last reported UTC day** prominently beside **all retained days**
  prevents misreading old releases as still active.

---

## 8. Large files on demand (`air_assets`)

**For somebody who makes an app.** Large pictures opted into `air_assets` ship over the air without a store build and without slowing down updates
or cold starts: they download only when a screen needs them, are checked by SHA-256 on arrival and again before first decode in each process, and
never get hashed at startup. App fonts, UI icons and sounds always stay inside the APK.

### What is there today

- `docs/release.md:254-272`, `crates/drip/src/assets.rs:10-25`: all `fonts/*.ttf`, `pictures/*`, `icons/*.png` and `sounds/*` live in the APK's
  `assets/` folder and are recorded as `Kind::Asset` features (`drip-engine/src/release/list.rs:105`) and hashed into `builds/<n>.native` (`assets`).
- `android/renderer/ImagePart.kt:207-212`: `Pictures.load()` reads from `File(source)` if `source` starts with `/`, else `context.assets.open`.
- `android/renderer/Texts.kt:272-286`: `Texts.face()` reads `fonts/<name>.ttf` from `context.assets`.
- `crates/drip/src/built.rs:124-160`: checks that APK assets match `Kind::Asset` features.

### Exact bytes, fields and commands

- **Opt-in without new language syntax:**
  - New file `release/air_assets` (beside `release/gone` and `release/settings`, tracked in git):
    ```text
    limit 16 MB
    pictures/hero.webp
    pictures/onboarding/step1.webp
    ```
  - Rules enforced by `drip check` / `drip release`:
    - Only paths under `pictures/` are allowed (`fonts/`, `icons/` and `sounds/` are **refused** with a clear error: they stay in the APK).
    - Only `image` on a screen loads them; handing an `air_assets` picture to plugins/effects, `still`, or `widget` is **refused** with file and line
      when statically visible.
    - No `..`, no leading `/`, no hidden segments, no duplicates.
    - Hard ceilings: at most `64` entries, `4 MB` per file, `32 MB` total (`limit` defaults to `16 MB`, max `32 MB`), `16,384` px per side,
      `16,000,000` pixels per picture.
    - Files listed in `release/air_assets` are **excluded** from `Kind::Asset` and from `builds/<n>.native` `"assets"` hash (and from `drip built`'s
      APK asset check!), and instead require engine capability `Kind::Engine("air_assets")`. Older builds lacking `air_assets` that still have that
      path in their APK (`Kind::Asset`) keep using their APK copy and still get over-the-air updates; older builds lacking both wait for a store
      build unless guarded with `if has picture("..")`.
- **`List` additions** (`crates/drip-engine/src/release/list.rs`, `DREL` v5):
  - Add `air_assets: BTreeMap<String, AirAsset>` (sorted by path: `path: text`, `sha256: [u8; 32]`, `size: u32`, `width: u32`, `height: u32`) right
    after `to_app` (before `exports`), so `Views` reserves `[width, height]` before the file arrives and screens never jump.
  - Kept strictly **separate** from `list.files` so `Releases::start` never hashes them and `Download` never fetches them eagerly.
  - Both the APK's own `release/app/release.list` and `--to-app` rollback lists may carry `air_assets` (`files` and `gone` stay empty in `to_app`;
    multiple inside releases merge `air_assets` and stop before signing on conflicting pictures at the same path).
  - `List::short_name()` does NOT include `air_assets` (only `Kind::Engine("air_assets")` in `features` affects `short_name`).
- **Server storage:**
  - Stored plain (never `.gz`) in the existing content-addressed `files/<sha256>` store (uploaded in `drip release --send` as `Part::File`, copied
    to `release/server/files/<sha256>` for static hosts). No new server route needed; `drip-server prune` pins `list.air_assets`, `drip-server check`
    verifies them, and `drip sync` fetches and restores them.
- **Phone storage & runtime (`android/engine/AirAssets.kt` + `Server.kt` + `ImagePart.kt`):**
  - Cache folder: `noBackupFilesDir/air_assets/<sha256>` (filenames strictly 64 lowercase hex digits, separate from `releases/`).
  - At `Engine` start (`Say::AirAssets` sent once when `air_assets` is non-empty): Rust sends the verified `path -> (sha256, size, width, height)`
    table of the running release to Kotlin (0 bytes sent for apps with no `air_assets`).
  - In `Pictures.get(source, size, done)` (`android/renderer/ImagePart.kt`):
    - If `source` is in the running release's `air_assets` map -> delegate to `AirAssets.load` on its single serial worker thread, verifying SHA-256
      on the exact `ByteArray` in memory handed to `Pictures.decode` (never hashing and reopening the file), and call `done(decoded)` on the main
      thread.
    - If `source` is NOT in `air_assets` -> existing `context.assets` / `/` path unchanged. `Stills.kt` calls `Pictures.load` directly (APK-only).
  - Prefetch and eviction (`Say::KeepAirAssets` after `Releases::shown()`): deletes files in `noBackupFilesDir/air_assets/` not needed by `inside`,
    `good`, `before`, `tried` or `next`, then prefetches remaining running pictures one by one, only on `NET_CAPABILITY_NOT_METERED`, never two at a
    time, and never before a waiting module download. Requests reuse `Server.kt` (`fetch(..., plain = true)`), and 404/403 responses are remembered
    per file per process until `online()`. Full disk leaves the picture empty without crashing.

### Order of checks on the phone, and power loss

1. **Cold start (`Releases::start`):** verifies `List` signature and hashes ONLY `list.files` (bytecode modules). **`air_assets` are never opened or
   hashed at cold start.**
2. **First decode of `source` in a process (`AirAssets.fetch`):**
   - Look up `(sha256, size)` from the running release's signed `List`.
   - If `sha256` is already in this process's `verified: ConcurrentHashMap<String, Boolean>` set and the file exists -> decode directly.
   - Else if `air_assets/<sha256>` exists on disk -> stream and check `length == size && sha256(bytes) == sha256` **before decoding**. If valid,
     insert into `verified` and decode. If corrupted/truncated, delete file and fall through to step 3.
3. **Download on miss (coalesced per `sha256`):**
   - `GET <server>/files/<sha256>` (HTTPS only, `User-Agent: drip`, no redirects, 15 s timeout, cap at `size` bytes, `Range` resume via `.part` if
     interrupted).
   - Write to `<sha256>.new`, verify `length == size && sha256(bytes) == sha256` **on arrival**, `fsync`, rename to `<sha256>`, mark `verified`,
     decode, and draw.
   - On network error or hash mismatch: delete `.new`, return `null` to `ImagePart` (shows empty/fallback without crashing; retries on
     `News::Online` or next screen visit).
4. **Power loss:**
   - During download: `.part` or `.new` left behind; final `<sha256>` never exists until full hash check + `fsync` + rename.
   - After rename: next cold start skips hashing; first decode in the new process re-verifies SHA-256 before passing bytes to Android's image decoder.

### Security and `model/` impact

- **Tampered network or disk image targeting Android's `BitmapFactory`/`ImageDecoder` (native C++ decoders):** stopped by mandatory SHA-256 check on
  arrival AND again before first decode in each process against the ECDSA-signed `List`.
- **Oversized asset filling disk or RAM:** bounded by signed `size <= 4 MB`, `32 MB` total cap in `List::decode`, and `ImagePart`'s existing
  subsampling (`sample()` at `ImagePart.kt:229`).
- **Path traversal (`pictures/../../secret`):** rejected by `assets::is_valid_name` in `List::decode` and by addressing disk files strictly by 64-hex
  `<sha256>`.
- **What is replaced:** `DREL` `List` gains `air_assets`; no older format kept.
- **`model/` and `drip-code`:** **untouched** (only adds one `Can` capability `"air_assets"` for `Kind::Engine`).

### Tests

- `crates/drip-engine/src/release/list.rs`:
  - `air_assets_roundtrip_and_refuses_fonts_icons_sounds_and_traversal` (hostile)
  - `air_assets_enforces_count_file_and_total_size_caps` (hostile)
- `crates/drip-engine/src/release/tests.rs`:
  - `cold_start_never_reads_or_hashes_air_assets`
- `crates/drip/tests/release.rs`:
  - `air_assets_ship_over_the_air_without_store_build_and_old_apk_waits`
- `android/test/UpdateTests.kt`:
  - `updates: air asset downloads on demand, verifies on first decode, and redownloads if damaged on disk` (hostile)

### Cost and dependencies

- **Cost:** ~3 KB DEX (`AirAssets.kt`, `ImagePart.kt`, `Engine.kt`), ~1.5 KB `libdrip.so`; **0 ms at cold start** (1–4 ms SHA-256 once per image on
  first decode); ~220 lines Rust, ~210 lines Kotlin, 0 new crates.
- **Depends on:** item 3 (shares the `DREL` v4 update so `List` changes once) and item 7 (`prune` pins `air_assets`). Touches
  `drip-engine/src/release/list.rs`, `drip/src/{assets,release,built}.rs`, `drip-android/src/{updates,values}.rs`,
  `android/engine/{Engine,AirAssets}.kt`, `android/renderer/ImagePart.kt`.

### Doubts

- **Blank pictures without a network.** So after `shown()` the phone fetches those that are missing, one after another, while the network costs
  nothing.
  A screen that needs one earlier still asks for it at once. What must always be there stays in the APK.
- **Overlap with `plugins/pictures.drip`:** Apps can already fetch large media over HTTP with the `pictures` plugin. `air_assets` is only worth the
  engine surface if apps actually want release-pinned, signed, rollback-safe large illustrations rather than normal CDN URLs.

---

## Shorter sketches for later (C, A, B, D)

### C. Put back what a bad release saved

**For somebody who makes an app.** Release 9 had a bug and wrote wrong prices into `cart`. You write `app.cart 9` into the file `release/restore` and send release 10.
Phones that had release 9 get the `cart` back that they had before it. Everything else that people did since stays. Phones that never had release 9 change nothing.

**What is there today.** Until the first screen of a new release `Saved::hold` keeps changes in memory. After that they are on the disk for good, and going back
or a way back leaves them there.

**How it works.**

- **A log of old values.** The first time that a release changes a saved value, the writer's thread first puts the value from before into a file `before`, with the
  number of the release. Only the first change of each entry costs that. The file is synced before the change is written, as `device-3` is, so the old value is
  never missing. It lies in the folder of `.device`, so it's in no backup, and what is private stays sealed in it.
- **It keeps the last 3 releases, and at most 4 MB** (an eighth of `saved`). The oldest goes first. When one release alone needs more, the whole log goes and the
  next release begins a new one, because half of it would put back a mix.
- **Only plain `saved` values.** The cache and the answers of a `saved source` aren't in it: they can be fetched again.
- **The list says what to put back** (`DREL` v7): `restore`, a list of name, first bad release and last bad release. `drip release` and `drip rollback` take it from
  `release/restore`, one line for each, such as `app.cart 9` or `app.cart 9-10`.
- **The phone does it when it opens the files for a release with such a line**, before the first screen. For each value with this name that has an entry of a release from the first to
  the last bad one, every entry gets the oldest value from the first bad one on. What came new since is removed. All of it is held until the first screen, so a release that is undone
  has changed nothing. After it's written, those entries leave the log. When the app ends in between, the next start does it again.
- `forget` and `release/gone` remove the old values from the log too.

| Decision | Reason |
|---|---|
| A phone never does it by itself, also not after a crash | Only a person knows whether what was saved is wrong. What people did since would be lost without anybody having said so |
| Only by name | The whole old state would take away what people did in the rest of the app |
| The edits to this one value since then are lost, and `drip release` says so before it asks | They were made on top of the wrong value. An app that can repair the value in its script should do that instead |
| The last bad release has to be there | Otherwise a phone that began with release 12 would lose what release 12 saved |
| `release/restore` is a file, as `release/gone` is | No new syntax. The line stays there, so a phone that skips release 10 still gets it with 11 |
| A way back that a server uses puts nothing back | It's signed before anybody knows what is wrong |

**Who could attack.** The list is signed, so a server can't ask for it. A name that isn't in `saved` of the list, or a range that isn't older than the release, is refused.

**Tests.** `promises.rs` stops the store at every step, takes the power away and damages every byte, with the log too. The rest: a skipped release, two bad releases in a row,
a record that came new, a private value, `forget`, the limit, a release that is undone, and one test on the emulator. **Measure** the first change of a value and the start before and after.

**Done when** the emulator shows a bad release, its repair with the old value back, and another value that kept what the user did.

### A. Send only the safe part of a change

**For somebody who makes an app.** One change repairs a mistake in `list.drip` and adds a scanner in `scan.drip`. The app that people have can't scan, so today it gets nothing until they
install a new one from the store: `drip release` stops, or says that this build needs the store. With `drip release .. --partial` that build gets the new `list.drip`, together with `scan.drip`
as it was in the release that it runs now. The new app for the store gets all of it, in the same release.

**How it works.** All of it is on the computer. The phone and the server get an ordinary release.

- **The sources of every release are kept already**, in `release/sent/<n>-<builds>.lines`. For each build that can't run the new sources, Drip begins with those and looks where something doesn't fit:
  a call that the build doesn't have, an instruction, a view, a font. Such a file goes back to how it was in the release that this build runs.
- **Then it checks the mixed app like any other**, and what no longer fits goes back too: a file with an error, and when that one is old already, the changed files that it uses. When a file is new, the files that use
  it go back. That goes on until everything fits, or until nothing new is left. Then the build waits for the store, as without `--partial`.
- **Whole files only.** A file that is half old is code that nobody wrote.
- **It says which files are old, and why**, before it asks.
- **It runs the app's tests on the mixed app.** A test that fails is named. With `--yes` it stops there, because nobody is there who could look at it. A file with tests that can't be built with the old files is counted as not tried.
- Everything that `drip release` checks counts for it: the rules for saved values, addresses, permissions, the way back.

| Decision | Reason |
|---|---|
| Only with `--partial` | Nobody has run this mix. Without it, the message says that it's there |
| Files, and not declarations | Small enough: Drip apps have a file for each screen. A diff by declaration would mix two versions of one thought |
| The old file comes from what this build runs, not from the last release | Another build may have got something else, also by an earlier `--partial` |
| A name that a `was` replaces counts as moved only in a release where every build has the new name | Otherwise the `was` could go while phones with the mix still have the old name |
| `if has` stays the better way | It's in the source and is tested there. `--partial` is for a change that is made already |
| Not for a preview | Its testers can install the app |
| One module, as always | Several of them [aren't worth it](#b-a-start-that-hardly-grows-with-the-app) |

**Tests.** A change in two files of which one fits; a chain of three; a new file, one that went and one that got another function; a plugin whose call got another input; a second partial release on top of the first;
a value with a new name; tests that pass, fail and can't be built; and a phone that takes the mix.

**Done when** a phone with the old app gets the repair, and the new app gets everything, from one `drip release`.

### B. A start that hardly grows with the app

**For somebody who makes an app.** A large app opens faster, and there is nothing to do for it.

**The first idea was another one:** screens that are used rarely would be modules of their own, and come when somebody opens them. Then a real app was measured, with 75,563 lines, 8,897 functions
and a module of 3,594 kB, which is 976 kB packed. The samples have 27 to 125 kB.

- **The download isn't what it costs.** The module comes inside the app, and an update of it is [a patch](#5-small-patches-patchesfrom-sha256to-sha256) of some kB.
- **Each start is.** Before the first screen, a phone goes through the whole module several times. That took about 31 ms on a fast cloud machine, and more than half of it was SHA-256.

So these passes got faster, for the whole app and not only for some screens. Medians in ms, on the same machine:

| Each start, for the large app | Before | Now | What was done |
|---|---|---|---|
| SHA-256 | 17.5 | 1.4 | The processor's own instructions, where it has them. And the module inside the app is only looked at when it's the one that runs |
| Read the module | 2.7 | 1.9 | `opt-level = 3` for `drip-code` |
| Check each function | 4.8 to 7.4 | 3.6 to 4.5 | The same |
| What does it need, and does this app have it? | 1.9 | 0.8 | Each name is looked up once, and not at every call |
| Get ready to run | 1.8 to 3.9 | 2.3 to 2.9 | Nothing. The code of a function is made when it runs for the first time, as before |
| **All of it** | **about 31** | **about 11** | |

When the module inside the app runs, SHA-256 took 8.8 ms before, so all of it goes from about 22 to about 11. The largest sample needs less than 1 ms. **No phone was measured.** A phone is slower, and so what it saves is more.

| Decision | Reason |
|---|---|
| No modules for single screens | They could take away a part of the 11 ms that are left. For that a tap could fail without a network, and the instructions, the interpreter and its proof would have to know screens that aren't there yet |
| `opt-level = 3` only for `drip-code` and `drip-vm` | It adds 11 kB to the download of the library. All of the library with `2` would add 197 kB |
| The plain SHA-256 stays | For processors without the instructions. A test compares the two |
| The module inside the app isn't looked at while a downloaded one runs | Android has checked the app's signature, and the list is still checked. When that module has to run, it's looked at first |

**Done when** a test shows that both kinds of SHA-256 say the same, on ARM and on x86, and the emulator's tests of updates pass.

### D. The last minutes before a bug, with the user's yes

**For somebody who makes an app.** A user finds a mistake that nobody expected. The app asks "May we send what happened?", and with a yes the developer goes through it with `drip replay`, up to the bug.
Until now that needed `Replay.record(true)` before the app started, so nearly nobody had it on.

**How it works.** One new call, [`Replay.lately()`](replay.md#a-bug-that-nobody-expected). An app that has it anywhere writes down each start in memory, with the code that `record` has.

| Decision | Reason |
|---|---|
| From the start on, and not only the last minutes | Ten minutes of use are 46 kB, so nearly every start fits whole. And only what begins with the start can be replayed, without copies of the state |
| 1 MB, and then the newest 64 kB for reading | An app with large pages gets there. The last steps before the bug are still there |
| Only in memory | Nothing is written down that nobody agreed to |
| What somebody types, drops or draws is hidden, also when it isn't `private` | They typed it before anybody asked them |
| Nothing leaves by itself | The app gets a text. It asks, shows it and sends it, as with [`Bugs`](native.md#the-log-and-bugs) |
| No switch | Calling it is the switch |

**Done when** a recording from memory brings back a bug in `drip replay`, a test shows that nothing typed is in it, and the emulator has it without a file.

---

## The order to build in

Structured in four phases so at most **two people** work in parallel without touching the same files.

- **Phase 1 (disjoint tracks):**
  - *Track A — Item 1 (crash reasons, late rollback, `Updates.ready()`):* `drip-engine/release/{state,store}.rs`, `drip-android/src/`,
    `android/engine/{Engine,Updates}.kt`, `plugins/counts_android/`, `drip-server/src/counts*`.
  - *Track B — Item 7 (`drip-server prune`, `drip release --diff`, per-release counts):*
    `drip-server/{main,store,bucket,counts/report,dashboard/counts}.rs`, `drip/src/{release,sync}.rs`. The page with counts
    comes last, on top of what item 1 changes in `counts`.
- **Phase 2 (`DREL` v4 lands once, then server/transport in parallel):**
  - *Track A — Item 3 (`--to-app` and pre-signed revert):* `drip-engine/release/{list,store}.rs`, `drip-release/{back,slip}.rs`, `drip/rollback.rs`,
    `drip-server/{state,guard,dashboard}.rs`.
  - *Track B — Item 2 (pre-packed `.gz` and `ETag`/`304`):* `drip-server/{http,pack,bucket,lib}.rs`, `android/engine/Server.kt`.
    (Coordinate the small `download.rs` + `Updates.kt` handoff once Track A finishes `DREL` v4.)
- **Phase 3 (disjoint tracks):**
  - *Track A — Item 6 (`preview/<name> --ttl`, `drip preview` + QR, local `group`):* `rule.rs`, `Channels.kt`,
    `drip-server/{state,keeper,words}.rs`, `drip/src/{cli,channel,qr}.rs`.
  - *Track B — Item 4 (`DRIP_SIGN_CMD`, encrypted PEM default, `--refresh`):* `drip-release/src/{sign,slip,back,lib}.rs`,
    `drip/src/{cli,release,rollback,server,send}.rs`.
- **Phase 4 (disjoint tracks):**
  - *Track A — Item 8 (`air_assets` on demand):* reuses `DREL` v4 and `prune`'s pin set; `ImagePart.kt`, `AirAssets.kt`,
    `drip/src/{assets,built}.rs`.
  - *Track B — Item 5 (`patches/<from>/<to>`):* measure compression first on `samples/*`; `patch.rs`, `download.rs`, `drip-server/keeper.rs`.

After phase 4 come `C`, `A`, `B` and `D`, in that order.

- [x] 1. Crashes told apart, and a rollback after the first 10 seconds
- [x] 2. Packed files that lie ready, and an answer that nothing changed
- [x] 3. Back to the version in the app, and a way back signed in advance
- [x] 4. Signing outside, a passphrase on keys, and `--refresh`
- [x] 5. Small module patches
- [x] 6. Previews that end, and groups
- [x] 7. `prune`, `--diff`, and phones for each release
- [x] 8. Pictures that come when they are needed
- [x] C. Put back what a bad release saved
- [x] A. Send only the safe part of a change
- [x] B. A start that hardly grows with the app
- [x] D. The last minutes before a bug, with the user's yes

---

## A server that developers can extend

- [x] 1. [The core without HTTP](server-core.md), with its own store, seven operations and events
- [ ] 2. Serve phones and expose the operations over HTTP
- [ ] 3. Build the existing server as a sample on the public interface
- [ ] 4. Move the command and its tests to the sample and remove the old server

## Decided while planning

- **`Updates.ready()` that never comes** lets the release pass after `ready_wait`, unless a script failed. Otherwise a phone without a network would
  throw
  away a good release.
- **`Updates.set_group(..)` and `Updates.group()`**, as `join` and `channel`.
- **`release/air_assets`** is a file, as `release/gone` is. No new syntax.
- **A preview can't change saved values** unless `--allow-saved` says so. After a preview ends, phones go back with
  the way back that was signed with it, for 7 days. Later ones leave it on `410 Gone` and keep its code until their own channel has a higher number.
- **Patches passed the 60% median test** on real changes of `samples/weather`. Keep each packed patch up to 70% of its packed target.

## For the owner

Each new step in how keys are handled needs a yes before it's built, and so does what a server may do by itself. The owner said yes to these four
on 2026-12-31:

1. **A passphrase on new signing keys**, with `--no-passphrase` for whoever doesn't want one. Keys that exist go on working, and `drip keys --protect`
   adds one.
2. **Signing by a command of your own** (`DRIP_SIGN_CMD`, and `DRIP_SIGN_SECOND_CMD` for the second key), for a cloud service or a key on a stick.
   `drip` checks every signature before it goes anywhere.
3. **A way back that is signed in advance** with every `drip release --send`. `--no-revert` leaves it out, for example for a key that wants a touch
   each time. Whoever controls the server can then bring phones from this release back to the one before, and nothing else.
4. **Who may use it:** a button on the dashboard. `--stop-bad` goes on only pausing, and `--revert-bad` has to be turned on, because anybody can send
   false counts, and a phone never takes a release again that was taken back.
