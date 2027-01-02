# Plugins

Drip comes with a set of plugins for common needs (web requests, JSON, tables, background jobs, notifications, links, downloads, sharing, forms, editing, switches, counts, and more). They live in one place in the repository ([`plugins/`](../plugins)) and are built into the `drip` binary so `drip plugin` works completely offline and always matches this `drip`.

## Shipped plugins

| Plugin | Does |
|---|---|
| `ago` | Relative time in words, such as 5 minutes ago |
| `apps` | Open a browser, mail draft, dialer or map |
| `audio` | One player for longer sound that goes on when the app is left |
| `background` | Scheduled and timed jobs that run while the app is closed |
| `battery` | Battery level, charging and power saving |
| `camera` | Live camera preview, QR/barcode scanning, torch and photos |
| `clipboard` | Copy text and paste it on a tap |
| `counts` | Counts phones, starts, bugs, crashes and undone releases |
| `design` | Ready-made pages, sections, rows and Calm theme |
| `downloads` | Background file downloads that survive restarts |
| `edit` | Edit a draft copy of a record and detect clashes |
| `feel` | Touch feedback for a choice, a success or an error |
| `flow` | Limit calls, try them again, and spare a broken server |
| `form` | Generated forms with validation and saved drafts |
| `frames` | Measure frame timings and late frames on the phone |
| `html` | Parse HTML pages, tables and form fields in pure Drip |
| `http` | HTTPS requests, cookies, forms, uploads and redirects |
| `json` | Decode and encode JSON for any Drip type |
| `lines` | Server-sent event streams over HTTPS (uses http_android) |
| `links` | Typed deep links to screens with account scoping |
| `network` | Internet access and whether it may cost money |
| `notices` | Notifications with channels, buttons and lock-screen privacy |
| `os` | Android itself from Drip, as far as the app allows it |
| `outbox` | Reliable calls queued in saved state and sent by a job |
| [`pdf`](pdf.md) | Write multi-page PDF documents from pictures |
| `pick` | Choose photos or a file with the system picker |
| `pictures` | Cached remote images over HTTPS (uses http_android) |
| `place` | Coarse phone location and town name |
| `sensors` | Foreground light, proximity, pressure, motion and step sensors |
| `share` | Share text and files with other apps, and receive what they share |
| `sockets` | Bidirectional text web sockets over TLS (wss://) |
| `sounds` | Short sound cues bundled with the app |
| `switches` | Remote feature switches changed without a release |
| `table` | SQLite tables for large record lists, with test stand-in |
| `unlock` | Ask Android to confirm the screen lock or a biometric |
| `web` | Websites in the app, with their look, scripts, cookies and messages |
| `widgets` | Widgets on the home screen, drawn from ordinary views |

## Commands

```sh
drip plugin                                       # list what Drip ships and what this app has
drip plugin add http                              # copy http, its native parts and what it uses
drip plugin add https://github.com/somebody/charts  # add plugins from another git repository
drip plugin status                                # same, older, changed, both, or unknown
drip plugin sync [name...]                        # preview changes, ask, and update safely
```

- `drip plugin` lists every shipped plugin with a one-line summary and whether this app has it (and its status), followed by any plugins that belong only to this app (including plugins from other repositories, with their address).
- `drip plugin add <name>... [--try]` copies each requested Drip plugin, its native part (`*_android`), stand-ins (`table_pretend`), and transitive dependencies (`http` brings `http_android`, `lines` and `pictures`; `table` brings `table_android`, `table_pretend` and `json`; `outbox` brings `background` and `background_android`). It then prints what else the app needs: `needs` hosts, Android permissions, plugin settings, extra Android setup, and whether a new APK is needed.
- `drip plugin add <address>[#<ref>] [name...] [--try] [--yes]` fetches plugins from another git repository (`https://`, `ssh://`, `git@host:path`, `file://`, or a local folder). Before writing anything, it shows the address, full commit, files, permissions, merged manifest parts, fixed addresses named in `needs`, host effects, Android classes, and whether native code is present, then asks before copying.
- `drip plugin status [name...]` works completely offline. It checks every installed plugin against this `drip` or the hashes recorded in `drip.plugins` and reports `same`, `older`, `changed`, `both`, `gone`, `unknown`, `removed`, `renamed`, or `own`.
- `drip plugin sync [name...] [--try] [--yes]` fetches each recorded repository once on its recorded ref (pinned full commits never move) and previews every change — including any new permissions, addresses, Android classes, or native code — before touching disk. An unreachable repository prints a warning while the remaining plugins still sync. `--try` prints the preview and writes nothing. `--yes` applies clean updates without prompting, but refuses to overwrite any conflict or unknown copy.

## Decisions

| Decision | Reason |
|---|---|
| One canonical directory, [`plugins/`](../plugins), embedded in `drip` at build time | Works offline, matches this `drip`, and removes duplicated sources across `samples/` |
| Samples keep real copies in `samples/*/plugins` with a test checking byte equality | Every sample stays a self-contained app that `drip` runs directly, with no symlinks |
| Reuse `drip.commit` instead of adding a second version file | `drip new` and `older::hint` already pin the Drip commit in `drip.commit`. If `drip.commit` differs from this `drip`, `drip plugin` warns before copying or syncing |
| One committed file, `drip.plugins`, at the app root instead of a header line in each plugin file | See comparison below |
| `drip new` uses the same installer for `json` and `http` | New apps start with `drip.plugins` already in place, and the binary embeds plugins once |
| No automatic line-by-line 3-way merge | Base text isn't stored in `drip.plugins` (only SHA-256 hashes). Asking per conflicting file (`keep mine`, `take theirs`, `diff`, `skip`) is small, transparent, and never produces a broken merge |
| Each file in `plugins/` has one owning plugin (`http_android` belongs to `http`; `lines` and `pictures` depend on `http`) | No file is claimed twice, so `status` and `sync` never double-count or clash on ownership |

### `drip.plugins` vs a header line in each plugin file

| Aspect | `drip.plugins` at app root | Header line inside each plugin file |
|---|---|---|
| Non-Drip files (`.kt`, `.xml`, assets) | One format for all file types | Different comment syntax per file type; impossible for binary files |
| Byte equality with `plugins/` | Copies stay byte-for-byte identical | Copies differ from upstream and `drip fmt` can move comments |
| Added or removed files in a plugin | Whole file list is recorded, so deletions and additions are exact | Cannot tell whether a missing file was deleted by the app or never existed |
| `plugins/*` globs and `app/index.rs` | `plugins/` holds only actual plugins | Extra metadata inside `plugins/` risks breaking scripts that walk `plugins/` |

`drip.plugins` is plain UTF-8 text, sorted and deterministic so git diffs stay clean:

```text
# Written by `drip plugin`. Commit this file with the app.
version 1

plugin http 4aeb90ae...
  http.drip <sha256>
  http_android/http_android.drip <sha256>
  http_android/native/Asks.kt <sha256>

plugin charts 91c2f4a8... https://github.com/somebody/charts#v1
  charts.drip <sha256>
```

## Publishing a plugin

Put the plugin in `plugins/` of a public git repository, using the same layout every Drip app uses:

```text
plugins/charts.drip
plugins/charts_android/...       # optional native Android part
plugins/charts_pretend.drip      # optional test stand-in
```

Folder plugins (`plugins/charts/charts.drip`, with optional `plugins/charts/native/` and `plugins/charts/plugin.drip`) work the same way. If the repository also keeps copies of Drip's own plugins under `plugins/` so tests run directly, `drip plugin add` treats them as dependencies and always takes them from the user's Drip instead of the repository. Users install with `drip plugin add https://github.com/you/charts` (or `#v1` to follow a tag or branch, or a 40-character commit hash to stay pinned).

## Telling app edits from Drip updates

For each file of a tracked plugin we have three hashes: `base` (in `drip.plugins`), `disk` (in `plugins/`), and `drip` (embedded in this `drip`).

| Condition | State | `drip plugin sync` |
|---|---|---|
| `disk == drip` | `same` | Nothing to write (updates `drip.plugins` if base differed or untracked) |
| `disk == base` and `drip != base` | `older` | Takes Drip's version (including added or removed files) |
| `disk != base` and `drip == base` | `changed` | Leaves app's files untouched |
| `disk != base`, `drip != base`, `disk != drip` | `both` | Never overwrites unasked; asks per file: keep mine, take theirs, diff, or skip |

Choosing **keep mine** leaves the app's file on disk and records `drip` as the new base hash, so `status` shows `changed` until a future Drip changes that file again. Choosing **take theirs** replaces the file and records `drip`. In `--yes` or non-interactive mode, any conflict or `unknown` copy aborts the sync before writing so nothing is left mismatched.

## Existing hand-copied plugins

For a plugin in `plugins/` that isn't listed in `drip.plugins`:

1. If its files match this `drip` byte-for-byte, `status` reports `same (not tracked yet)` and `sync` records it without changing any file.
2. Otherwise, if a local Drip git checkout is present (`.drip/.git` in the app, or an enclosing Drip repository), `status` checks its history (covering both `plugins/` and historical `samples/*/plugins/` paths) by git blob hash:
   - An exact match to an older Drip commit proves `older` (and names that commit).
   - If the app's own git history first committed an exact older Drip version and later changed it, `status` proves `changed` or `both` against that commit.
3. If neither matches, `status` says `unknown` honestly — naming the differing files (and noting any uncommitted edits in the app's git) — and never guesses. `sync` treats `unknown` as a conflict and never overwrites it unasked.

## Native changes and safety

- **New APK notice:** whenever `add` or `sync` adds, changes, or removes native files (`*_android/`, `native/`, `plugin.drip`, native manifests, or `.drip` effect/native-view interfaces), the preview says **Needs a new APK** before prompting. When no native plugin file changed, `sync` notes that and points to `drip release --try`, which decides whether phones need a new APK.
- **Name collisions and app folder check:** `add` refuses outside an app folder (no `app.drip`, `main.drip`, `drip.commit`, or `drip.plugins` on the way up; a bare `plugins/` folder alone does not count). It also refuses if any app `.drip` file already uses a module name that the plugin (or its dependencies) would provide, or if an untracked file in `plugins/` already exists with different contents.
- **Deleted, removed, or renamed plugins:** if all files of a tracked plugin were deleted by hand, `status` says `gone`, `add` restores it, and `sync` removes it from `drip.plugins` (unless another installed plugin depends on it, in which case `sync` offers it as a missing dependency). If a plugin in `drip.plugins` was removed from Drip, `status` says `removed` and `sync` leaves its files in place so the app keeps building. If renamed in Drip's table, `status` names the replacement and `sync` does not delete user edits.
- **Links and paths:** symlinks (for `drip.plugins`, `plugins/`, or any file or directory inside a managed plugin) and any path with `..`, an absolute prefix, or resolving outside the app folder are refused before reading or writing.
- **Crash-safe writes and concurrent edits:** all new files and the updated `drip.plugins` are written to a staging directory inside the app folder first, existing files are backed up without moving them away, each file is atomically renamed over its target so every file is always whole (never missing or half-written), deletions follow, and `drip.plugins` is updated last. If a run is killed mid-way, files are whole (old or new) with the old `drip.plugins`, so the next `add` or `sync` finishes it cleanly and removes leftover staging folders from dead runs. If rollback itself fails, the backup folder is kept and its path is printed. Before writing, `add` and `sync` re-check `drip.plugins` and every touched plugin on disk and abort without writing if anything changed while waiting.

## A plugin reading a finished download

A plugin with Kotlin in the same app can read what `downloads` has loaded without reaching into its inner classes. Call `plugin.downloads_android.finishedDownload(context, name)` with the name the script gave the download. It gives a `FinishedDownload` with `name`, `title`, `fileName`, `type`, `size` and `open(): InputStream`, or `null` when there is no such download, it isn't done, or its file is gone, with the same checks as `Files.open`. The stream is read only, and its plugin closes it. A download in the phone's Downloads also gives a read-only stream where Android has one; a plugin never gets a path to write.
