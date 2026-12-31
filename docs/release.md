# Releases over the air

How an update gets from the developer's computer to the phone. The phone's side is in
[release.rs](../crates/drip-engine/src/release.rs), the computer's in [drip-release](../crates/drip-release/src/lib.rs). What
may go which way is in [design.md](design.md#updates).

A release is a list, its signature, and module files. A file's name is the SHA-256 of what it holds, so two releases share
the files that are equal. An app build carries a list of the same form. There, features and permissions say everything that the
build can do, and the rest describes the release inside the app.

## The list

Numbers are little-endian. A list is its length as `u32`, then its items. A text is its length as one byte, 1 to 255, then
UTF-8 without control characters. Types, features (first by kind), saved values, addresses and permissions are in the order of
their names' bytes, and none comes twice. So each list has only one way to be written.

| Part | Bytes |
|---|---|
| Start | `DREL`, then 8 as `u32`. All readers refuse earlier versions |
| App | Its id as a text |
| Number | `u64`, goes up with each release |
| Made for | The short name of the builds that this is for, as a text |
| Date | When it was made, in seconds since 1970, as `u64` |
| First key | How often it was replaced (its turn) as `u32`, then the length of the public key as one byte, and the key |
| Types | A list: name, then `0` for a handle, `1` and a type for a `new` type, `2` and a list of fields (name, type, `1` when it has a default), or `3` and a list of cases (name, list of types) |
| Features | A list: kind (module format 0, effect 1, part 2, event 3, effect that is only told 4, bundled file 5, [something that the engine does](shapes.md) 6), name, a list of inputs (name, type), and the type of the result |
| Saved values | A list: name, type |
| Gone | A list of names of saved values that may leave the phone. One that is among those above too is a name from before |
| Web addresses | A list of texts from `a-z 0-9 . - : *` |
| Permissions | A list of texts |
| Files | A list: 32 bytes of SHA-256, size as `u32` |
| Weights | The number of the newest release up to this one that is `Important` or `Urgent`, and of the newest that is `Urgent`, each as `u64`, or 0. The second is never higher than the first |
| Data | Length in bytes as `u16`, then UTF-8. Zero means absent |
| Back to app | One byte: `0` for downloaded files, `1` to run the module inside the app (`files` and `gone` must both be empty) |
| Air assets | A list: path as a text (`pictures/...`), 32 bytes of SHA-256, size as `u32`, width as `u32`, height as `u32`, sorted by path |
| Way back | Two `u64`: the release that this list takes back, and the one whose code runs then, or 0 for the one inside the app. Both are 0 in every other list. See [below](#a-way-back-that-is-signed-in-advance) |
| Preview | A list with the name of the preview that this belongs to, or with nothing. Only a phone that joined that preview takes it |
| Put back | A list: the name of a saved value, and the first and the last release that saved it wrongly, each as `u64`. The name has to be among the saved values, and the releases older than this one. A way back has none. See [below](#putting-back-what-a-bad-release-saved) |

A type is one byte: `nil` 0, `int` 1, `num` 2, `bool` 3, `text` 4, `duration` 5, `time` 6, `date` 7. With types after it:
`[T]` 8, `T?` 9, `private T` 10, `[K: V]` 11, `T!E` 12, a function 13 with a list of inputs and a result. And 14 with a name from
the types.

What is sent is the signature's length as `u32`, the signature (ECDSA with P-256 and SHA-256, as DER), and the list.

| Most | |
|---|---|
| The list, its signature | 256 KB, 72 bytes |
| Files, one file, all files | 1,000, 4 MB, 16 MB |
| Air assets, one picture, all pictures | 64, 4 MB, 32 MB (`16 MB` default), 16,384 px per side, 16,000,000 pixels |
| Types inside each other | 16 |
| Release data | 4,096 bytes |

**An app reads the lists of every later Drip.** A new part goes to the end, and an app that doesn't know it leaves it out. What can't
be left out is a kind of feature or a type that the app doesn't know, or a higher version. Then the app says that it needs the one from the
store. For example, a release that ships over-the-air pictures requires the engine feature `air_assets`, so a phone without it waits for the
store unless it already has the picture bundled in its APK. `drip release` sends no such list, because it knows what each build can do. The version only goes up when older apps mustn't
follow a list any more. The short name of a build only covers its types, features and permissions, so a new part changes no short name.

## On the phone

1. **Offer.** The signature is checked before anything in the list is read. Refused: a key that doesn't count, another app,
   another build, a number that is too old, a release that was undone before, something this build can't do, a new permission,
   a saved type that doesn't fit. The same number again is fine: after an update from the store, it's the same release made
   for the new build.
2. **Files.** The app downloads what is missing. Each file is hashed, written as `.new`, synced and renamed. A download that was cut
   off goes on where it was, unless `state` changed in between.
3. **Finish.** The list is written, then `state`. **The rename of `state` is the one step that counts.**
4. **The next start** notes in `state` that the release was started, syncs that, and only then runs it. Without that note,
   the last good one runs.
5. **The first screen is there.** Now the release is good. The good one before it stays, and files that neither of them needs
   are removed.
6. **If that didn't happen**, the next start tries it once more, and nothing else before that. After two such starts the
   release has failed: the last good one runs, or the one inside the app, and the failed one isn't taken again. It's known by
   what it ran, even if a new signature, date or release number comes along. See [refreshing](#refreshing-a-release).

Every start checks the signature and every file again. A release with a damaged file isn't run, and can be downloaded again.
A new app build wins when its own release has the same number or a higher one, or when it can't do what the other one needs.
A release that came before the new build may go on there, although it was made for the old one: it was checked when it came,
and what is inside the app is older.

`state` is `DRST`, the version as `u32` (4), the first key as in the list, the lowest number that is still taken and the date of
the newest list, both `u64`, and four one-byte counts: failed tries of the started release, total unconfirmed starts of it (capped
at 8 even on clean kills), consecutive early crashes of the good release (limit 3), and consecutive late crashes after settling
(limit 5). Then four times (good, the good one before, started, ready for the next start) a yes or no as one byte, a number, the
SHA-256 of the list and the SHA-256 of what runs. Then how many releases failed as one byte, those in the same form without the yes or no, and
after them those that their developer [took back](#a-way-back-that-is-signed-in-advance), at most 64 of each. Last comes the SHA-256 of all this.

Beside `state`, a 52-byte file `run` records the running release: `DRUN`, version `2`, `pid: u32`, `started_at: u64` (milliseconds
since 1970, to ignore reused PIDs), the 32-byte SHA-256 of what runs, `phase` (`0` trying, `1` early, `2` settled), `engine_fatal` and
`clean_end`. On Android 11 and newer, Kotlin reads the previous `pid` and `started_at` from `run` before Rust locks the folder and
asks `ActivityManager.getHistoricalProcessExitReasons` for that process; a record only counts when its timestamp is not before
`started_at`. Only a known clean exit refunds a try or resets early crashes. Unknown exits still count in `Trying` (limit 2) and
`Early` (limit 3) on every Android version, and leave `late_crashes` unchanged in `Settled`.

### What the start of the engine calls

[updates.rs](../crates/drip-android/src/updates.rs) in the Android library does this. An app gives [`Updates`](../android/engine/Updates.kt) to
`Engine.start`, and has nothing else to do.

| Call | When | What it does |
|---|---|---|
| `Releases::start` | Each start of an engine, once the one before has closed its files | Picks what runs. When `is_new()`, call `saved.hold()` |
| `shown` | The user has seen the first screen | The release is good. When that went well, call `saved.let_go()`. After an error, call `shown` again, a second later |
| `gone` | After `shown` went well | What `Live::remove_gone` takes: see [What is gone leaves the phone](#what-is-gone-leaves-the-phone) |
| `went_well` | The app has run for ten seconds, or goes to the background, or its user leaves it | This start is no crash. An app is in the background before the user closes it, except with a forced stop |

Decided here:

| Decision | Reason |
|---|---|
| The first screen counts when it was **drawn**, not when the engine has given it to the renderer | A screen that ends the app in Android's own views would be good by then, and what it saved would be on the disk |
| An empty screen doesn't count | One that fills later counts from then on, also when another task had a bug. When `main` is over and it or the view had a bug, it would stay empty, so the release has failed at once |
| When a new release fails before its first screen, the app starts again **by itself** ([`Engine.goesBack`](../android/engine/Engine.kt)) | The engine knows for sure that it failed. The user doesn't have to see a page about it and press "Try again" twice. It ends after two tries |
| One that was good and fails gets the page | It may be only one bug, and starting again by itself might never end |
| An app that closes itself before it has shown anything didn't end well | For the user that is the same as a crash |
| Every start of an engine counts, also a second one in the same process | Android keeps the process for days. So an update doesn't wait for that, only until the app is closed and opened |
| When Android makes the activity anew, that is no start | The engine goes on, and so does its release |
| The files are in `noBackupFilesDir` | A backup may come to a phone with another app build |
| The list in the app has to name the module in the app, or that module doesn't run | Someone put the wrong files together. That shows at the first try. While a downloaded release runs, nobody looks, because it would [cost time](updates.md#b-a-start-that-hardly-grows-with-the-app) at each start |
| When the disk can't be read, the release inside the app runs and the app is told | The app works, although it's older |
| When another process still has the folder after two seconds, the engine doesn't start, and the page with a button to try again comes | Older code must not read what a newer release saved. A process that was killed gives its folders back within milliseconds |

`Engine.release` says what runs, for [the line of a bug](#the-line-of-a-bug). The releases outlive the engine, so an app whose engine has failed can
still get the repair.

### A job without a screen

[An engine without a screen](native.md#an-engine-without-a-screen) begins with `Releases::start_unseen`:

- **It runs the last good release, and never tries a new one.** Only a first screen that the user has seen makes a release good, and a job has none.
  The new one waits until the user opens the app.
- **Its start isn't counted**, however it ends. A phone ends jobs as it likes, and three of those must not undo a release that works. The other
  way round, a job that works says nothing about a screen that crashes. When the user leaves during a job, the start has ended well.
- **When the user opens the app meanwhile**, `Releases::opens` counts from there on, and the ten seconds begin.
- So a release whose jobs all crash stays. The app itself works, its bugs go to [`Bugs`](native.md#the-log-and-bugs), and the repair comes the usual way.

### A release that crashes later

Each start of a good release writes `run` in the `Early` phase (unsynced, so a normal start doesn't wait for the disk), and
`went_well` moves `run` to `Settled` (synced). **Three consecutive early crashes or unknown exits** undo the release, and
**five consecutive real crashes after settling** (a fatal engine error, or on Android 11+ a crash/ANR/init-failure exit record
matching the `pid` and start time) undo it too. Any known clean exit resets the streak, while a dead battery (`Unknown` after
settling) neither increments nor resets it. Then the good one before it runs, or the one inside the app.

**What the older release finds then.** The bad one was good for a while, so it has saved values, and they stay as they are.
Because of the [rules for saved types](spec.md#when-an-update-changes-them), the older release can read all of them, with one
exception: a record from which the newer one dropped a field that has no default. The rule for a value that doesn't fit:

- It counts as never saved, so the script starts with the first value it names. Nothing crashes.
- Its bytes stay on the disk until the script sets that value. A repaired release still finds them.
- Every other value is read as usual. Putting an old copy of the files back would lose what the user did since.

The files keep every key that a release here can still read. The engine compares a value with its type: see
[what a `saved` looks like](saved.md#what-a-saved-looks-like).

### What is gone leaves the phone

A saved value that is gone from the source would stay on the phone for ever. So each list has the names from `release/gone` that some
older release had and that aren't in the source any more. `Releases::gone` gives those that **no other release on this phone still
has**: not the good one before, not the one inside the app, and not one that waits for the next start. Before the first screen of a new
release it gives none.

A name that a [`was`](saved.md#a-new-name) has is among them by itself, without a line in `release/gone`. It's in the list as a saved value too, with
the type that this release reads it with: the one that it has now, or [the one after the `:`](saved.md#a-new-type). So another release with the same `was` keeps it as well, and types are compared as
always. The engine removes such a value only when it's there under its new name, so an account that hasn't been opened since keeps its own.

The app hands them to `Live::remove_gone` after the first screen, and `Live::clean` removes them in small steps. When one has to
stay, the next start asks again.

| Decision | Reason |
|---|---|
| Only what the developer wrote into `release/gone` | A `saved` that a release doesn't use can still be in the source, behind a `has` or for the next release. The phone can't tell that from one that is gone |
| A value that the release inside the app has stays until the store brings a new app | After three crashes, or with a damaged file, that release runs again |
| An answer that can be fetched again has no line, and leaves when the phone [needs the space](saved.md#limits) | Its name is in no list. Nobody uses it any more, so it's among the first to go |

### The two keys

An app knows two public keys. The first one signs every release. The second one does one thing: it signs a list that names a
new first key. The rule on the phone:

- **Signed with the first key:** the list has to name the key that counts on this phone.
- **Signed with the second key:** the turn in the list has to be higher than the one on this phone.

Once such a release is whole on the phone, one write of `state` puts the new key in, and forgets everything about older
releases: the good ones, the failed ones, the date and the numbers. So a thief who used up the numbers with the first key stops
nothing, and neither does what their release says about saved values. This one is compared with what is inside the app instead.
If it fails, the release inside the app runs, because the older ones could be the thief's. The new key stays.

A new app build has its first key and the turn in its own list. It wins when its turn is higher than the phone's.

**Time.** Checking 50 files with 1 MB together took 4.1 to 4.7 ms at each start, and nearly all of that is SHA-256. This was a
cloud machine with an AMD EPYC processor, without the phone's check of the signature and without the byte for each start. No
phone was measured. Since then the library takes [the processor's own instructions](../crates/drip-android/src/sha.rs) for it, which
are six times as fast.

### The download

[`Download`](../crates/drip-engine/src/release/download.rs) says which bytes it wants, and the app's native code asks the server for
them. A script can only [ask for more looks](#updates-from-a-script), so a broken one can't stop its own repair. The server is a folder of files:

| File | Holds |
|---|---|
| `<short name of the build>/<turn of the first key>.list` | The newest release for such phones, signed |
| `files/<SHA-256>` | A module, or an over-the-air picture (plain, never `.gz`) |
| `files/<SHA-256>.gz` | A module packed once with `gzip`, when smaller |
| `patches/<from>/<to>` and `.gz` | How to make one module from another, by their SHA-256 names |

1. The list comes first, and is checked as a whole. A release that this build can't run costs nothing more.
2. For a missing module the phone first tries one packed patch from the module it runs, including the one in the app.
   A partial file goes straight to the rest of that file. Pictures and a list going back to the app use no patches.
3. If anything goes wrong with a patch, the whole file follows in the same look. What comes is added to `<SHA-256>.part`. A phone that stops in the middle asks for the
   rest the next time, with `Range`. A server that sends the whole file again is fine too.
4. A whole file counts only when its hash is right. Otherwise all of it is thrown away. Pieces aren't synced, because the hash also
   finds what a loss of power did to them.

A patch has no signature. The download thread reads less than the signed module size both on the wire and after
unpacking. It checks the base hash and every range it copies. Only the exact size and SHA-256 from the signed list
can pass. The result takes the same `.new`, sync and rename as any whole module, and the engine checks the instructions
as usual when it starts. Losing power loses at most the work in memory. The base stays as it was.

The turn is in the name, so that a plain server still has the release with a new key for phones that don't know it yet.

[Server.kt](../android/engine/Server.kt) asks for the bytes. An app gives the address of the folder, and nothing more: `Updates(context, "https://..")`. For
[a server with channels](server.md) it names one too: `Updates(context, "https://..", channel = "main")`.

| Decision | Reason |
|---|---|
| With a channel, [WebSocket notifications](server.md#live-checks) also trigger a look after drawing and when the published revision changes | Updates and notices can arrive while the app is open |
| For timed checks it looks **at the start, each time the user comes back, and while the app stays open**, but not within 30 minutes of the last look that went through | A repair arrives soon, and a user who changes between two apps doesn't ask each time. A look costs one small file |
| **After a crash, the next start looks at once.** The time of the last look is only on the disk while the app is in the background | That is when a repair is needed most |
| An engine that can't go on makes it look at once too | The user sees a page with "Try again", and that can already be the repaired release |
| After a look that didn't go through, a minute passes before the next one | Being offline costs nothing, and a server that is broken gets some rest |
| The first look waits for the first screen, for up to 3 seconds. Not after a crash | What the app itself fetches first comes first |
| Only 200, 206 and 304 (when `If-None-Match` was sent for `.list`) are good. 404 for the list means that there is nothing new, and for a file it's an error | A list that names a file which isn't there was copied to the server too early. An unsolicited 304 counts as a failed request |
| A `.list` may carry an `ETag`, kept only when it equals the SHA-256 or MD5 of its bytes, after the signature verified and the release is already running or ready. `.next` and switches are always fetched whole | An unchanged `.list` returns `304 Not Modified` with zero bytes and skips the signature check. Accepting only a hash of signed `.list` bytes keeps an `ETag` from ever becoming a tracking cookie |
| Another address in an answer is never followed | The network of a hotel answers like that, and the app should only ask the server that it was built for |
| A whole file under `files/` asks for `files/<SHA-256>.gz` first and falls back to plain `files/<SHA-256>` once on 403/404 or bad bytes, unpacking up to its signed size. Lists, and the rest of a file that broke off, always come plain | Static buckets and plain servers serve packed modules (~3× smaller) without running `drip-server`. What is on the disk is plain, so the rest is asked for by its place there, and the SHA-256 of the plain bytes decides |
| It stops at `most` bytes, and 15 seconds without a byte end it | A bad server can't fill the phone, or keep a look open for ever by saying nothing |
| Only `https`, except on the phone itself, for tests | The signature protects the release. This keeps others from seeing which app a phone has and which release it gets |
| The server hears `drip` as the name of the client | Android's own name for it has the phone's model in it |

[tools/android-update](../tools/android-update) does all this on the emulator, with a folder on the computer as the server: an update that the next start shows, a
phone that stops in the middle of a file, a release that undoes itself, and one that crashes three times.

A server that sends a byte every 14 seconds keeps a look open for long. It holds up nothing but that look. The app needs the permission INTERNET for all
this, and `drip release` warns when it's missing.

## `drip release`

`drip release app.drip AndroidManifest.xml` decides, says why, asks before signing and writing (`--yes` skips the question), and writes files. Nothing is uploaded, except with `--send` to [a server of your own](server.md). `drip keys app.drip` makes the
keys before the first time. The manifest is the finished one, which the build of the app leaves as a text after merging all libraries.

**With `--try` it says the same, needs no key and writes nothing.** So whoever changes a `saved` can see what people would lose, also without
the right to release. It's a flag and not a part of `drip check`, because only the whole decision, with the manifest and all builds in use, says what a
release says, and `check` runs after every edit and stays quick.

**With `--diff` it compares the planned release against what phones already run**, showing source file line counts (`--diff --full` prints unified line diffs), module size delta, added or removed features, hosts, permissions, saved values, gone names, plugin defaults, weight, data, and changed environment names (never their values). Used alone it needs no signing key and no server and writes nothing; paired with `--send` or `--yes` it prints the diff before asking.

| In the folder `release` | |
|---|---|
| `server/` | What belongs on the web server. Copy `files` first, so that no list names a file that isn't there. Copy `patches` too for smaller downloads. The modules of older app builds are here too, for [going back](#going-back) |
| `app/` | What goes into the app for the store: `release.list`, `files`, `second.der` and `version` |
| `settings` | The address of [the server](server.md#settings), if there is one. You write it |
| `builds/` | Each app build in use: what it can do (`<n>.list`), the SHA-256 of its native halves (`<n>.native`), and any newer release numbers placed into it with `--inside` (`<n>.inside`, one per line, sorted). Take a build out when nobody uses it any more |
| `air_assets` | Optional list of `pictures/...` paths (and an optional `limit 16 MB` line) that ship over the air on demand instead of inside the APK |
| `gone` | The names of saved values that may be lost, one in a line. You write it, and it stays. The phones [remove them](#what-is-gone-leaves-the-phone) |
| `sent/` | The list of every release. Never remove one, because phones can still hold what it saved. Its version and [what it went back to](#going-back), in `9.about`. And which line each instruction comes from, with the sources, so it never goes to the server |

`settings`, `builds`, `gone` and `sent` belong in git. Decided here:

- **The version is `42.3`:** the newest app build, and how many releases came after it. Nobody writes it down, so nobody forgets it. A
  build for the store gets the next first number, also when it's never published or older builds were taken out of `release/builds` (the highest build number ever given is read from `release/builds` and `release/sent/*.about`).
- **The engine counts as changed** when the source that `drip` was built from did. A native half does when a file in its folder `native`
  did, or its `min`.
- **What a script uses is read from the finished module**, not from the source. So a branch that `has` takes out leaves no trace: no
  feature, permission or address.
- **Without `else`, everything stops** and the message names the build and the line. [`--partial`](#a-part-for-older-builds) goes on. An `on Push.opened` for an effect that a build lacks
  is left out in silence, because it can never happen there, and nobody could write `has` around it.
- **An app starts at its `fn main()`**, which opens the first screen.
- **What the engine itself does is in the lists too**, such as `every` and each part with its inputs. So a build with an older engine never
  gets [a screen that it can't draw](shapes.md).
- **An effect has no version number.** What it looks like is compared, as for [`has`](design.md#when-a-plugin-adds-native-code).
- When a build has an effect but not a permission that it needs by now, the build gets no release, and the message says so.

### A part for older builds

One change repairs `list.drip` and adds a scanner to `scan.drip`. An older build has no scanner, so it can't run the new app. With `drip release .. --partial` it gets
the new `list.drip`, together with `scan.drip` as it was in the release that it runs now. The new app for the store gets everything, in the same release:

```
Over the air to build 1: 1 file, 2,104 bytes, with these files as they were in release 8
  scan.drip: `Camera.scan` isn't in build 1 of the app (scan.drip:4:10)
The store needs build 2:
  the native half of camera is new
The tests with the files for build 1: 41 passed, 0 failed
  not tried, because it needs the new files: scan_test.drip
```

- **Files go back until everything fits.** First those with something that the build lacks. The mix is then checked and made like any other app, and what doesn't fit any
  more goes back too: a new file that needs a newer one, or a changed file that an older one uses. A new file is left out when those that use it go back.
- **Only whole files**, and they come from `release/sent/<n>-<builds>.lines`. Without that file there is no mix.
- **When nothing new is left, the build waits for the store.** Without `--partial`, a missing effect stops the release for everybody.
- **The tests of the app run on the mix**, because nobody has run it before. With `--yes`, one that fails stops the release. A file with tests that needs the new files isn't tried,
  and `drip release` says so.
- **It proves less than it sounds.** Names, types and saved values fit. That old and new code mean the same thing by a number, only a test can say. `if has` in the source stays the better
  way, because everybody sees it there.
- **A name that a `was` replaces** has moved only with the first release in which no build saves just the old one. `drip release` counts that.
- The phone and the server see an ordinary release with one list. A preview has no `--partial`, because its testers can install the new app.

### Fonts, pictures and icons

Bundled files in `fonts/*.ttf`, `pictures/*` and `icons/*.png` live inside the APK's `assets/` folder. Two ways were compared:

| Way | Gains | Costs |
|---|---|---|
| **Carry them over the air** in the release | Adding a font, picture or icon needs no store build | Breaks the rule that over-the-air updates carry only small bytecode modules (27–124 kB) and so need no Wi-Fi-only switch; slows every cold start because `Releases::start` hashes every release file; adds asset-path mapping in `List` and Android's `Texts.kt`/`ImagePart.kt`; keeps old media in `release/server/files` for rollback; dynamic names still cannot tell which files to ship |
| **Keep them in the APK** and list them as features (`Kind::Asset`) | Over-the-air updates stay tiny and cold starts stay fast; uses the check of a build that is there, `short_name`, phone-side `lacks` and `has`; no runtime asset loader changes | Adding, removing or replacing a bundled file needs a store build (media that changes often already comes over HTTP via plugins) |

**Choice: keep them in the APK and put each bundled file in the build's list.**

- Each build's list names every `fonts/*.ttf`, `pictures/*` and `icons/*.png` present in the app folder, and `builds/<n>.native` keeps their combined SHA-256 so replacing a file's bytes triggers a store build too.
- A font family that Android provides itself (`Sans`, `Serif`, `Monospace`, `sans-serif`, `serif`, `monospace`, `cursive`, `casual`, or `""`) needs no file in `fonts/`.
- A name written in the source (`font("Inter", 16)`, `picture("logo.png")`, `icon("bell")`) that an older build lacks keeps that build on the store (`Only with an app from the store`), naming the file and line. To reach that build over the air too, guard it with `if has font("Inter") { .. } else { .. }` (or `has picture("..")`, `has icon("..")`).
- A name that is worked out while the app runs (such as `icon(name)`) gives a warning with its file and line, because `drip release` cannot tell which builds have it.
- `drip check` reports an error when a named font, picture or icon is missing from the app's folder (outside `test` blocks), and `drip release` refuses to build when the current app folder lacks it.

**Large pictures over the air (`release/air_assets`).** Fonts, icons, sounds and pictures needed on an offline first start always stay in the APK. Large pictures drawn by `image` on a screen can opt into `release/air_assets` (up to 64 files, 4 MB each, 32 MB total, `limit 16 MB` by default) so changing them needs no store build:

- **List and layout:** `air_assets` stays separate from `files` in the signed list, carrying each picture's SHA-256, byte size, width and height. The layout reserves that width and height before the file arrives so screens do not jump. Cold start (`Releases::start`) never opens or hashes `air_assets`.
- **Where they work:** Only `image` on a screen (including inline inside `paragraph`) fetches from `air_assets`. Plugins, `still` and `widget` read only local or APK files; `drip check` and `drip release` refuse handing an `air_assets` path to them whenever they can see it.
- **Older builds:** A build without the engine feature `air_assets` that still carries that path as a bundled `Kind::Asset` keeps using its APK copy and still gets over-the-air updates. A build that lacks both waits for a store release unless the script guards it with `if has picture("..")`.
- **Fetching and verification:** A visible screen asks for a missing picture at once. Only after `shown()`, missing pictures of the running release are prefetched one by one, only on unmetered networks (`NET_CAPABILITY_NOT_METERED`, never before a waiting module download, and never two at a time). Requests reuse `Server.kt` (HTTPS only, no redirects, `User-Agent: drip`, plain bytes with no `.gz`, capped at signed size, `Range` resume via `.part`). A missing file (404/403) is asked at most once per process until the network comes back. SHA-256 is verified on arrival and once per process before the first decode on the exact bytes handed to the image decoder; pictures over 16,384 px per side or 16,000,000 pixels are refused.
- **Storage and rollback:** Cached under `noBackupFilesDir/air_assets/<sha256>` (strictly 64 lowercase hex digits, synced via `.new` and atomic rename). A full disk leaves the picture blank while the rest of the app runs. After `shown()`, files not needed by `inside`, `good`, `before`, `tried` or `next` are removed. A `--to-app` rollback list carries the `air_assets` of the inside release(s) while keeping `files` and `gone` empty, and stops before signing if two inside releases under one build group have different pictures at the same path. The APK's own `release/app/release.list` may also carry `air_assets`; on a first start without a network those pictures stay blank.

**Web addresses.** A file's `needs Http("a.com")` is in the module, next to each call. [`needs::allow`](../crates/drip-code/src/needs.rs)
has to come before a plugin hears of a call. It takes only `https://`, and refuses what libraries read in different ways, such as
`https://a.com@b.com`. `/marks` belongs to the only host of the file, and is refused when there are several, so that a form never goes to
the wrong one. A plugin that follows a redirect has to ask `allow` again.

### Whether the list of an app build is true

A phone believes the list inside its app. If that promises too much, a release comes that asks for something nobody there can do. So the last step of
the build is `drip built app.drip AndroidManifest.xml <each libdrip.so> <each classes.dex> [assets folder or app.apk]`. It stops unless all of this is true:

- `release/app` belongs to the newest build in `release/builds`, and its files are whole.
- The manifest has the same app id and the same permissions as the list. A permission that a library adds later is found here.
- **The finished files were built from the native code that the list describes.** `drip native` makes a name out of each native half, the engine, and
  every feature and type that the scripts can ask them for. The name goes into `Plugins.kt` and into the library, and `drip built` looks for it in the bytes.
- Every plugin of the build runs on the [target](spec.md#targets) of each `libdrip.so`, which its folder says, such as `arm64-v8a`.
- When the build has files in `fonts/`, `pictures/` or `icons/`, the finished assets folder or `.apk` contains those exact files (and for a folder, their exact bytes).

| Decision | Reason |
|---|---|
| It looks into the finished files | A folder with an old `libdrip.so` in it is the likely mistake, and only the file itself shows it |
| The library isn't built when its engine is another one than `drip` knows | `drip` notes in `release/builds` which engine it was built from |
| The engine doesn't start when Kotlin and the library have different names | That finds two halves which don't belong together at the first try, also without `drip built` |
| `release/builds` isn't written by the build | It says what `drip release` decided. A build that wrote it could make any mistake true |

It can't see Kotlin of the engine that was compiled earlier and put beside a new `Plugins.kt`. A build that compiles both together, as
[tools/apk](../tools/apk) does, can't make that mistake.

## On the computer

- **Builds with the same features, types and permissions get one release.** What a feature looks like counts, never a version.
- A build that can't run its release gets none, and the message says what is missing. The others still get theirs.
- The store is needed for changes to permissions, native code and plugin features. One exception is a [plugin call with new trailing defaults](shapes.md). When the script fits the old signature, the old native half stays on the phone. This also defers any repairs bundled with that extension. Ship repairs separately when phones need them right away. A change to the engine alone needs the store only for features the script uses.
- Saved types are compared with every build and every release ever sent. A wrong change stops everything. Making a value `private`, or
  not any more, is no change of its type.
- **A value that needs another type gets a new name**, and [a function makes it from the old one](saved.md#a-new-type). The type of the old name is
  compared like any other, so a release in which the function would get something else than what phones have doesn't pass. The names of the
  app's types don't count there, only what is in them. The message for a wrong change shows the line to write.
- **A saved name that is gone stops everything too**, because the phone finds a value only by its name, file and scopes:

```text
saved `app.weekly` is gone, so people lose what they have in it. In release 1 it was `[app.Id]`
  `app.per_week` is new and has the same type. If it is the old one, write `was weekly` at the end of its line
  Fix: write it again. Or if all of it may go, add this line to `release/gone`: app.weekly
```

  - A `saved source` counts too when no fetch gives one of its fields, such as `pinned`: what the app set there can't be fetched. One in
    which every field is fetched can go or change. One with inputs has them in its name: `app.marks in app.marks(int)`.
  - When the last such field goes, or a fetch gives it from now on, that needs no word. It's the same as a field that goes from any `saved`,
    and whoever writes it changes just that field. To lose it because another field changed is what nobody would notice.
  - [Another place](saved.md#where-a-value-is-kept), such as `saved(in: .cache)`, is no new name, so it needs nothing.
  - A `saved` that is still in the source, but isn't used by this release or this build, isn't gone.
  - One in a scope has the scopes and the types of their keys in its name: `app.pins in app.Account(text)`. So moving it to another
    scope, or giving that another key, counts as well.
  - The line is in a file and not in the source, because the source has no place left for something that is gone. It needs no new
    word in the language either.
  - **A new name** is `saved per_week = false was weekly`, and [the value goes along](saved.md#a-new-name). The `was` can go once nobody has an older
    release any more, and each release that passes says which one that is. When it goes too early, the message says since which release the value has its new name, and after that `release/gone`
    takes the old one. It finds this in the modules in `release/server` and `release/app`. Without them it says only that the value is gone. It's the
    same for an old line that another value starts with.
  - A phone can have missed a name: `was b, a`. In the wrong order it doesn't pass, because a phone with both would take the older value.
- New web addresses go over the air, and the message always names them.
### Signing keys

`drip keys app.drip` makes two P-256 keys. It asks twice for each new passphrase (at least twelve characters).
OpenSSL passes each new key straight through a pipe to `pkcs8` with AES-256-CBC. The folder has mode 0700 and the keys 0600.
OpenSSL 3 makes each guess slow with 600,000 rounds. The `openssl` of macOS only knows 2,048, so a longer one is worth it there. A key from either opens on both.
Only `--no-passphrase` makes plain keys. A build script without a terminal needs it for the throwaway keys of a trial app, or `drip keys` stops. Keep `.keys/second.pem` offline in two safe places. Keep both passphrases safe too.

- Existing plain keys keep working. `drip keys app.drip --protect` protects each private key here, or changes its passphrase.
  It checks the public half, signs and verifies a test, syncs the new file, replaces the old one and syncs the folder.
  If interrupted, use the old or new passphrase for each key. Older backups stay as they were.
- The two public halves, `.keys/release.der` and `.keys/second.der`, stay for builds. Keep `.keys` out of git.
  To sign locally, Drip asks once per key on the terminal, with echo off. The passphrase goes to OpenSSL through a pipe.
- To replace a lost first key, move `release.pem` away, run `drip keys app.drip` and give the second key once after the
  manifest on `drip release`. The next turn of the first key then goes to phones under the old turn. Keep that list available.
- To sign elsewhere, keep the public halves here and use `--sign-cmd 'my-signer'` or `DRIP_SIGN_CMD`. For a new first key,
  use `--sign-second-cmd` or `DRIP_SIGN_SECOND_CMD` for the second. A flag wins over the environment, then comes the local file.
  A project setting cannot name a command.
- Drip runs the command with `/bin/sh -c`. Standard input holds the exact bytes to sign. `DRIP_SIGN_KIND` says `list`, `slip` or
  `permission`, `DRIP_SIGN_APP` the app id, `DRIP_SIGN_KEY` first or second and `DRIP_SIGN_SHA256` the digest in lowercase hex.
  Sign the bytes with SHA-256, or sign the digest without hashing it again. Write only the P-256 DER signature (1 to 72 bytes)
  to standard output. Drip verifies each signature against the expected public key before using it.

## Refreshing a release

`drip release app.drip AndroidManifest.xml --refresh` gives each active build group's latest regular list the next number
and today's date. It reads the original files and pictures by hash, even if the sources no longer compile. It keeps the data,
weights, `to_app` and every other field. Use `--try` to look first and `--send` for a [server](server.md#sending-a-release).
`--data new.json` replaces the data. Phones running this code take only the list, without a ready event or restart. The next start sees the new data. A preview never counts. A refresh of a rollback still names the original code
in `refresh of <number>`, so `@` gives the newest number and `@-1` the previous distinct release.

A phone checks the ordinary signed list first. It recognises what runs by the app, build group, key, ordered modules,
web addresses, saved names and their types (including the types they use), gone names, pictures and whether it runs the app's
own module. For `to_app` it includes that module's hash. Capabilities can differ between an APK and its list. Data, weight,
date and number change nothing about what runs.

- A failed release stays refused, even after another release works or a rollback brings the failed code back.
  A change to hosts, saved values or pictures can repair it and gets a new try. A rollback to other working code is an ordinary update.
- A phone already running it downloads only the signed list. No restart, new trial, ready message or change of `Updates.state`.
  It syncs the list and its name before replacing `state`, keeping the fallback, trial and crash counts. The name in `run` still
  matches on either side of that write. The current start keeps its number for bugs and counts. The next start uses the new one.
- A phone that missed it takes the release as usual.

## Going back

`drip rollback app.drip AndroidManifest.xml` makes a new release with the code of an older one. It has a new number, because a phone never takes an older one, so nothing
is different on the phone. It says what will happen, asks, and then signs and writes as `drip release` does. `--yes` doesn't ask, `--try` writes nothing.

| Name | Release |
|---|---|
| `@` | The newest |
| `@-1`, `@-2` | The good one before it, and the one before that. Without `--to` it's `@-1` |
| `42.7` | The one with this version |
| `beta@`, `beta@-1` | The same in [a channel](server.md#channels-shares-and-stopping) of the server |

**One that was undone doesn't count, and one that went back counts as the release whose code it has.** After 5, 6, 7, 8 and 9, which went back to 7, `@` is 9 and
`@-1` is 6. `drip bug @-1 "Range 3:7"` takes the same names. `release/sent/9.about` says `back to 7`, so everybody with the repository has the same `@-1`.

```text
$ drip rollback app.drip AndroidManifest.xml
Release 3, version 1.2, brings back release 1, version 1.0, of 2026-12-25 17:37 UTC
Now it's release 2, version 1.1, of 2026-12-25 17:37 UTC: Plans
Files that are as they were then: app.drip
Over the air to build 1: 1 file, 13156 bytes
What people have saved:
  `app.me` begins with its first value where release 2 saved it, because that is without `Profile.name`. What is there stays on the phone until the app sets `app.me`, and is lost then
  `app.plan` came with release 2. It stays on the phone, and a later release finds it
The files of the app stay as they are here, so repair them before the next `drip release`
Go back? Type `yes`:
```

**What people have saved** is compared with every release since the older one, because a phone can hold what any of them saved:

| Since then | The old code | Said |
|---|---|---|
| A value is new | Doesn't know it. It stays, and is never among [what is gone](#what-is-gone-leaves-the-phone) | Yes |
| It got a new name with `was` | Finds what was there before that, or nothing | Yes |
| It could go, by `release/gone` | Finds it, or nothing where a phone has removed it | Yes |
| A field without a default is gone | Begins with the first value. What is there stays until the app sets it | Yes |
| A field is new | Reads the rest. The new field is lost once the app changes the value | Yes |
| It became private | Reads it, and doesn't seal what it writes | Yes |
| It has another type | Can't read it | It stops. `drip release` never sends such a change |

| Decision | Reason |
|---|---|
| A value that the phone would refuse isn't in the new list | A phone takes no release with a saved type that doesn't fit what it runs. It would keep the broken release, and nobody would hear of it. The code itself still finds the value and leaves alone what it can't read |
| The scripts aren't read | They are often in the middle of the repair, and a mistake there mustn't keep anybody from going back |
| The old modules are sent, from `server` or else `app`, once their SHA-256 is right | Another compiler makes other bytes, which nobody has tried |
| Each build goes back to what it had when that release was the newest | A build that couldn't run it had an older one. A build that came later gets what was made for others, when it can run that |
| A build that can't run the old code keeps what it has, and the message says why | It's the only thing that surely runs there |
| It goes back however old the release is | Only the developer knows which one was good |

After it, the next `drip release` sends the files as they are then. The values that the newer release saved are there again, but what people changed meanwhile under an
old name isn't in the new one: see [a new name](saved.md#a-new-name).

### Putting back what a bad release saved

Release 9 had a bug and wrote wrong prices into `cart`. Going back brings the old code, but not the old `cart`. So write a line into the file `release/restore`:

```text
app.cart 9
app.pins in app.Account(text) 9-10
```

The next `drip release` or `drip rollback` has it in its list. Phones that had release 9 get the `cart` that they had before it. Everything else that people did since stays,
and a phone that never had release 9 changes nothing. `9-10` is for two bad releases in a row. The names are those that `drip release` uses, also for `release/gone`.

```text
Phones that had release 9 get `app.cart` back as it was before. What people changed in it since then is lost
```

- The line can stay. A phone that skips release 10 gets it with 11, and it happens only once.
- The phone [keeps what its last 3 releases changed first](saved.md#what-a-release-changed-first). When that isn't there any more, `cart` stays as it is.
- Only plain `saved` values. The answers of a `saved source` can be fetched again.
- A line about a release that isn't there yet, or a name that no release saved, stops it.
- A value that needed another type meanwhile is read as after any update, because it's from the older release.
- When the app can repair the value in its script, that is better, because it keeps what people did.

| Decision | Reason |
|---|---|
| A phone never does it by itself, also not after a crash | Only a person knows whether what was saved is wrong. What people did since would be lost without anybody having said so |
| Only by name | All of it would take away what people did in the rest of the app |
| The last bad release is in the line too | Without it, a phone that began with release 12 would lose what release 12 saved |
| A file, as `release/gone` is | No new syntax, and everybody with the repository has it |
| Not in a way back or a preview | A way back is signed before anybody knows what is wrong, and a preview is only for some |

### Going back to the release inside the app (`--to-app`)

`drip rollback app.drip AndroidManifest.xml --to-app` makes a signed list (`to_app = 1`, under 1 KB, no files and no `gone`) for each active build group that isn't already running its own inside code. It checks saved values against every release since each inside release of that build (including any recorded in `release/builds/<n>.inside` by `drip release --inside`) with the same rules as `drip rollback`, lists each target release when a build group has more than one, and writes `back to app` in `release/sent/<n>.about` and the slip (undoing earlier entries in history so `@` is the rollback release). It stops before signing if any saved value became unreadable, or if the release being left is itself an inside release of that build (such as one put there with `--inside`), because going back to the app wouldn't take it away from those phones; use `drip rollback` without `--to-app` instead.

On the phone:
- The list has the next higher number (`last + 1`), downloads zero files, and runs the already-verified module inside the APK under `running.number = list.number`. So `state.least`, `is_newer`, bug names, counts and the dashboard all track it as release `N`, older bad releases cannot come back, and later releases move forward from `N`.
- A newer store build wins or loses by the same rules as for any other release: its inside release wins when `inside.number >= list.number` or when it lacks a feature or permission, and loses while `inside.number < list.number` and compatible.
- **Crashes:** the same startup rules apply (`TRIES = 2`, clean-kill cap `8`, `BAD_STARTS = 3`, `LATE_CRASHES = 5`). If the code inside the app crashes under a `to_app` list, that release is marked `failed` and the phone falls back to `before` (even when `before` was the release being rolled back, because that code may still start while the older app code fails on newer saved state). If `before` also hits its crash limit, it is marked `failed` too and the phone falls back to the app directly (`None`). Because both releases are in `failed` and `state.least` stays at the higher number, the phone never goes back and forth between them.

### A way back that is signed in advance

With each release for a [server](server.md#taking-a-release-back), `drip release --send`, `--refresh --send` and `drip preview` also sign the way back from it: one more
list for each group of builds, under 1 KB. The server keeps it, and can use it later without a key. It says "whoever has release 9 runs the code of release 8", and can
do nothing else. `release/sent/9-<short name>.back` has it on the computer.

| It leads | When |
|---|---|
| To the good release before, for these builds | In all other cases. Never to one that was taken back or undone |
| To the release inside the app | When no other release came before, or with `--revert-to-app` |
| Nowhere | With `--no-revert`, and when `drip rollback` would refuse it, such as when the old code can't read what the new one saves. Then the release goes out all the same, and `drip release` says why a server can't take it back |

**On the phone:**

- It has the number of the release that it takes back, so it can't be newer than anything. A phone takes it only when that release runs there, waits for the next start,
  or was just tried. All others leave it out and read `.list`.
- Only the first key can sign it. The app, the builds, the key and the saved values are checked as for any release.
- The old files are mostly still there, and then nothing but the list is downloaded.
- The next start runs the old code. The phone calls itself by the release whose code it is, so bugs and counts belong to that one.
- **The release that was taken back never runs there again**, also when its code comes under another number. It's in `state`, apart from those that failed.
- When the old code fails, the phone goes on to the one before that or the one inside the app, and not to the one that was taken back.

| Decision | Reason |
|---|---|
| It's made when the release is made | That is the only moment at which the key is there anyway |
| It has the number of the bad release, and not the next one | The next number belongs to the repair. So a server can't use it to keep a phone from the repair |
| It leads to what was newest when it was signed | It can't know what comes later. When the release that it leads to was taken back since, in this channel or another, the server doesn't use it |
| A preview has one too, with the name of the preview in it | [After it ends](server.md#previews-that-end-by-themselves) phones go back by themselves. A server can give neither the preview nor its way back to other phones |
| A folder without a server gets none | Nobody is there to use it. `drip rollback` does the same with a key |

### Two developers

Two people could both make release 9, and phones would keep the first that they see. So before `drip release` and `drip rollback` choose a number, they ask git for the
upstream branch and compare `release/sent`. When a release there is missing here, or is another one with the same number, they stop and say so. **Commit and push `release` after each one.**

- It's `git fetch` and nothing else: no file, branch or setting changes. Only what git remembers of the server does, as `origin/main`.
- Without git, an upstream branch or an answer within 20 seconds, one line says that nobody looked, and it goes on. A repair can't wait for that.
- Two who do it in the same minute aren't stopped. [The server](server.md#sending-a-release) does that: with `--send` the second one hears whose release it is, and `drip sync` gets it.
- When a server is set, it's asked too, also without `--send`.

## The line of a bug

A module has no lines, so the app never loads them. The developer keeps them in a file for each module: which place in the source
each instruction comes from, the names of functions, and the sources as they were at that release. `Built::lines` makes it.

A phone tells of a bug with a short text: what it is, and the number of the function and instruction, first where it was and then
of up to 31 callers. `drip bug` shows the same as `drip run` would:

```text
$ drip bug release/sent/3-1f0c.lines "Range 3:7 0:2"
stops.drip:12:9: There is no item at this place of a list
  12 |   let a = stops[at]
     |           ^^^^^^^^^
  in `nearest`
  called at stops.drip:4 in `main`
```

- **No value is in the text**, so nothing private can leave the phone this way. That also means that a bug has to be repeated to see why.
- **The file never goes to the server or into the app**, because the sources are in it.
- The numbers fit only their own module. So `drip release` writes one file for each list in `sent`, with the same name and `.lines` at the
  end, and the phone tells the number and the short name of its release too.
- The interpreter keeps the last 32 bugs until the app takes them (`Vm::failures`), so that one event with several tells all.

## Who can do what

| Attacker with | Can | Can't |
|---|---|---|
| The network | Stop updates, which shows in the age of the newest list. Without HTTPS also see which release a phone gets | Change a byte, bring back an older release |
| The server | The same, for as long as they like. **Take a phone from its release to the code before it**, when [that way back](#a-way-back-that-is-signed-in-advance) was signed, and so keep that release from it for good | Make a release, give a build one made for another, or bring back older code in any other way |
| The first key | Run any script with the permissions the app has, read what it saves, and **send it to any address**, until a release signed with the second key arrives. Give a list a date far ahead, so that nobody sees that updates have stopped | Add a permission or native code. Name another first key, or keep one away that the second key signed, without also stopping the network. Leave the interpreter, as long as the check of the instructions has no hole |
| The second key | The same, and **lock the owner out** with a first key of their own and the highest turn. Only an app from the store with another second key and the same highest turn helps then | Add a permission or native code |
| The files of the app on the phone | Remove releases, and bring back an older one by removing `state` | Run a script that wasn't signed |

## Where the design has a hole

- **On Android 8 to 10, a good release can still be thrown away** when two starts are force-closed before its first screen or
  three within ten seconds, because those Android versions have no exit reasons. On Android 11 and newer, known clean kills do not
  waste tries (up to a safety cap of 8 unconfirmed starts), though an exit record that arrives late or after a clock jump still
  counts conservatively as `Unknown`.
- **On Android 8 to 10, native crashes after ten seconds are not seen** unless the engine catches them itself (`engine_fatal`). On
  Android 11 and newer, five consecutive real crashes after settling roll back automatically.
- **What a crashing release saved stays** until somebody [names it in `release/restore`](#putting-back-what-a-bad-release-saved), also when it's wrong. And a release that fails can lead back to the one inside
  the app, which can be much older than the saved values: with a new key, after damage, or when both good ones crash.
- **What the user does before the first screen of a new release is lost** if the app ends there.
- **A first screen with nothing but an empty box in it counts as good.** Only one without any part doesn't.
- **The computer has to keep the list of every release ever made.** A saved name that was dropped and comes back with another
  type meets the old value. The phone can't find this, because it only knows the release that runs.
- **The age doesn't say why.** It looks the same when nobody made a release for a while. Use `--refresh` now and then to tell the two apart.
- **Until the second key is used, a stolen first key does harm**, and nobody notices the theft by itself. A thief who also
  has the server, or the network of a phone, can keep the new key away for as long as that lasts.
- **The app has to look for updates in native code.** If a script did it, the thief's release would just not look.
- **After going back, a value that isn't in the list has less protection.** Say a new release takes `me` along to another name, `me` goes from the phone, and that
  release crashes three times. Then the one that went back runs again and finds no `me`. A release that never went back keeps it for this.
- A damaged `state` forgets the new first key, which releases failed and which numbers are too old. The phone then takes
  the old first key again, until the release with the new one comes once more.

### Channels and shares

With a channel, `https://..` is the address of [the server](server.md), and the lists are in `<app id>/<channel>/` there. The phone first posts to `<app id>/look` over HTTPS. Only loopback tests can use HTTP. It sends the short build name, key turn, build channel, running and ready numbers (zero for bundled or absent), any pick and the app's private text. The phone adds no local rule facts.

The phone sends `seen` only when its local rule facts still match those used to check the last answer. A language change makes the phone ask for the lists again. A live preview is allowed by its link. An expired preview is refused. A failed look leaves the preview in place.

The answer names a channel, optionally lists choices, and carries the signed lists and shares for that channel and `main`. An ordinary refusal clears the pick and uses the default. An unknown pick leaves the choice, private data and known channels alone and takes repairs from `main`. On other errors except no connection the phone requests the lists of `main` directly. A 404 or 405 means a plain folder and uses the regular paths for the build channel and pick. File requests never contain the private text.

Beside `<turn>.list` there can be `<turn>.next`:

| Part | Bytes |
|---|---|
| Share | One byte, 0 to 100 |
| Rule length | `u16` little-endian, 0 to 1,024 (`0` means all phones) |
| Rule | UTF-8 text in canonical form, such as `android 12.., language en hi, maker acme` |
| Signed list | The length of the signature as `u32`, the signature, and the list, as in `.list` |

1. The phone asks for `.next`. If its header and rule parse, this phone fits the rule, the signature and list pass all checks, and it's in the share, this is the list of the channel. If not, or when there is none, `.list` is.
2. The chosen channel comes first, then `main` (the build channel for a plain folder).
3. **The newest of all lists that it may take counts.** From there on it's a release as any other, with every check.

**Whether it fits a rule and is in a share, the phone decides itself.** No fact about the phone is ever sent. A phone that downloads a module file which only a ruled release (such as `language hi`) gives out still shows by asking for that file that it fits the rule; the rule is still the better way, because the server learns nothing from phones that don't fit and the phone names nothing. For the share, it makes a random number once, for its first look, and keeps it next to the releases. The first 8 bytes of SHA-256 of that number and
the number of the release, divided by 100, leave a rest from 0 to 99. When the share is higher, the phone is in. So who is in at 10 is in at 50, another release goes to
other phones, and 10 of 100 are in within what chance allows.

**Facts the phone knows locally:**

| Word | On Android | How it matches |
|---|---|---|
| `android` | Leading major number of `Build.VERSION.RELEASE`, or fallback from `Build.VERSION.SDK_INT` on previews (`26..27`→8, `28`→9, `29`→10, `30`→11, `31..32`→12, `n`→`n - 20`) | Exact integer or inclusive range (`12..`, `..13`, `12..14`) |
| `language` | The app's active language from `Languages` (kept across restarts), or else the app's picked locale or `Locale.getDefault()` | Case-insensitive tag or prefix before `-` (`en` fits `en` and `en-US`; `pt-br` fits `pt-BR`) |
| `cpu` | The architecture `libdrip.so` was compiled for (`arm64`, `arm32`, `x86`) | Exact match |
| `maker` | `Build.MANUFACTURER`, trimmed | Case-insensitive exact match |
| `model` | `Build.MODEL`, trimmed | Case-insensitive exact match |

All clauses in a rule must fit; several values after one word mean one of them. **A word that a phone doesn't know means "not me"**, and a value it doesn't recognize for a known word doesn't match either. **Whatever is wrong with `.next`** (share above 100, rule longer than 1,024 bytes, bad UTF-8 or syntax, bad signature, wrong app or build), `.list` counts.

| Decision | Reason |
|---|---|
| The random number and all phone facts stay on the phone and are never sent, shown or backed up | Drip adds no identifier. The app's private text may identify a user. The server still sees only `drip` as the client name (though downloading a file that only a ruled release uses still shows the phone fit that rule) |
| `.next` carries the rule as canonical UTF-8 text after a `u16` length | Small (2 extra bytes with no rule, ~20–60 bytes with one), and a new fact needs no new format: older phones parse unknown words as "not me" |
| Rule matching runs before signature verification on `.next` | A phone excluded by a rule skips an ECDSA check; because the parser sees untrusted bytes from anybody, it never panics, bounds time and memory by the 1,024-byte limit, and is tested with random and cut bytes. Whatever it can't read means `.list`, and every check after it (signature, SHA-256, build, saved types) stays unchanged |
| `android` reads the major version from `Build.VERSION.RELEASE` with an `SDK_INT` fallback | Developers think in Android 12, not API 31/32, and future releases still parse without updating the app |
| `cpu` comes from the running library's target architecture (`cfg!(target_arch)`) | An arm64 phone running an arm32 APK runs the arm32 library, so `cpu arm32` hits the exact binary that needs a fix |
| `language` uses the app's own language and remembers it across restarts | Works when the user picked an in-app language, and still works if a broken release crashes before `Phone.language` runs; switching language waits for the next look instead of hammering the server |
| A phone that can't write `.chance` skips `.next`, even for a rule at 100% | If `noBackupFilesDir` can't be written for `.chance`, it can't store downloaded release files either, so skipping `.next` avoids a wasted request |
| **Whatever is wrong with a `.next`, `.list` counts.** Any error of the server counts as "there is none" too | Nobody signs a share or a rule, so a wrong one must not keep a phone from what all get |
| "Only with Wi-Fi" is left out | Over-the-air updates ship only bytecode modules, not native libraries or media. Measured across all eight apps in `samples/*`, a whole release module is 27 to 124 kB (timer 27 kB, trial 31 kB, habits 45 kB, phone 57 kB, expenses 61 kB, news 61 kB, shop 65 kB, weather 124 kB) — smaller than one photo |
| One shared table of cases tests both the server and the phone | Guarantees that parsing, ranges, quotes, language prefixes, invalid syntax and unknown words mean the exact same thing on both sides |
| **A phone that joined `beta` also takes what `main` has**, when that is newer | A script can't lock a phone into a channel, also not one that is gone. And when a developer forgets `beta`, its users still get every repair |
| Native code keeps the channel, in a file of its own | It's there before any script runs, and when none can |
| What a new release joins is only kept once it proves itself | As all that it saves. A release that undoes itself leaves no channel behind |
| For one minute, repeating the last join with the same pick and data reuses its answer. One that failed is asked again. After ten join questions in a rolling minute, another question gives `.Failed`, even after a script restart. A folder gets at most one extra check per minute after channel changes | A look already includes the signed lists. A folder needs separate requests |
| Leaving a channel keeps downloaded releases. One that is ready still starts | A phone never takes an older release, so it has something of `beta` until `main` has passed it, with or without the one that waits |
| A release that a phone has taken stays there when the server stops it | [Going back](#going-back) is the way to repair those |
| `Updates.join` takes regular channel names and `preview/<slug>`, and nothing else with `/`; an app build's own channel may never be a preview | Previews are temporary and must always have a regular `own` channel beside them |
| With a folder, `410 Gone` on a joined preview's `.list` clears that pick | `404` also means there is nothing for this build yet, and `410` on `own` or a non-preview joined channel changes nothing. A static bucket cannot answer `410`, so phones there keep asking (one small question per look, and `own` is still asked). After leaving, the phone keeps the preview's higher number until its own channel has a newer release |

**What it costs.** An app without channels sends no look. With channels, one POST gets the lists.
With a plain folder, the phone follows a 404 or 405 with up to four GETs, one for each possible list.

[tools/android-channels](../tools/android-channels) does all this on the emulator with `drip-server` on the same computer: a share of nobody, the last one without this phone and the
first one with it, a rule that fits and one that doesn't, a plan, a stop, going back, a channel that isn't there, joining and leaving one, and the server away.

## Updates from a script

Native code finds, checks, tries and undoes every update. A script can look sooner, hear how far it is, and start the ready one. [The guide](guide/release.md)
says how, and [language.drip](../crates/drip-compiler/src/language.drip) has the words. Decided by the owner on 25 December 2026: **the app draws all of it**, and
**no weight starts an update by itself**.

### Weight and release data

`drip release app.drip AndroidManifest.xml --weight urgent --data release.json` signs both.
Use a UTF-8 file with any JSON value, or give an object directly with `--data '{"new":"Fixes sign-in"}'`.
The limit is 4,096 bytes after removing whitespace between tokens. Only the release command checks JSON.
Readers check the size and UTF-8. Handle a decoding error in the app.

- **A phone that skips releases takes the highest weight of those.** For that a list has two numbers: the newest release up to it that is `Important` or `Urgent`, and
  the newest that is `Urgent`. A phone compares them with the release that it runs. That is 16 bytes, however many releases there were.
- It counts too when the skipped one didn't work on this phone, because the phone still doesn't have what was urgent.
- `.Ready(weight, data)` has only the newest data. `Updates.now.data` gives the running release's data offline too.
  Both give `""` when absent. A new release starts without data unless supplied. A way back uses the target's data.
- One field fits both app values and messages in any languages. The app chooses the names and how to display them.
  Everyone gets the same data and anyone can read it. Keep secrets out. Changing it takes a signed release, so it isn't a live switch.

### What a script can do

`Updates.join("beta")` keeps any private text. `Updates.join(data: key)` keeps the pick. Give both to replace both, or `nil` alone to forget both. Only `.Joined(channel, channels)` saves a change. A refusal returns `.Refused(channels)`, a failed request `.Failed(why)`. The phone keeps the whole choice together in one private file outside backups, after the release proves itself.


| Call | Does |
|---|---|
| `Updates.check()` | Looks now, or waits for the look that runs, and gives what came of it |
| `Updates.restart()` | Starts the ready release. It goes on only when nothing was started |
| `settings updates { .. }` in `app.drip` | Looks earlier or more often, may start a ready release when the user comes back, and sets `ready_wait` |
| `Updates.ready()` | Tells the engine that a new release finished its startup work and is ready to stay |
| `Updates.now`, `Updates.join(..)` | The running number, release data, [channel](#channels-and-shares) and choices. A join asks the server before changing them |
| `Updates.state`, `on Updates.changed` | How far it is. An app that doesn't use them doesn't have them |

| Decision | Reason |
|---|---|
| `settings updates` takes `after` from 0 to 3 s, `every` from 1 to 30 minutes, and `ready_wait` from 1 to 30 s, once for each start. Any other time becomes the nearest of these | A release that is broken or stolen can't keep its own repair away or hold back `saved` for ever |
| An app that doesn't use `Updates.ready()` promotes on the first painted screen as before; one that uses it holds `saved` until `Updates.ready()` or `ready_wait` (15 s by default) | Apps with async startup can delay "this release works" without slowing apps that don't need it. If `ready_wait` runs out, or the app goes to the background or ends cleanly without a script bug while waiting, the release passes and writes `saved` so short visits don't lose work; any script bug while waiting fails the try at once |
| A look of native code never waits because a script has just looked | The same |
| **The server hears a script at most once a minute.** Until then `check` gives what came of the last look. That also counts after a start anew | A loop in a script would ask all the time |
| After `.Offline` it's five seconds | Nobody was asked, and the user may have a connection by now |
| `Updates.state` is `.Failed` only after a `check` | Nobody can do anything about a look that nobody asked for. The developer hears of it |
| `check` says `.Ready` when one waits, also when this look failed | That one is on the phone, so the button works without a connection |
| A release that was undone here is `.Nothing` | For the user the app is the newest one that works. The developer hears why |
| `.Loading` comes for each whole percent, and not for each piece | A page is drawn at most 101 times for it |

### Starting it now

`Updates.restart()` and a return with `on_leave` end the engine as when the user closes the app, and the next one picks the release as at any other start. So the
[trial](#on-the-phone) is the same: what it saves is held back until its first screen, and it's undone after two tries.

| Decision | Reason |
|---|---|
| **`restart` goes on when nothing was started** | An app with a loading screen could otherwise stay on it for ever |
| It starts nothing when something can't be saved, as on a full phone | What the user just wrote would be gone |
| What comes to the engine while it ends is still done | The same |
| While the release that runs is on trial itself, `restart` waits until its first screen was seen | Until then what it saved isn't on the disk |
| It goes on when the screen that asked is closed, and a second tap changes nothing | A loading screen often takes the place of the one with the button |
| In a job without a screen it starts nothing | A new release is never tried without a user. Android would also wake the app for the same job again and again |
| **`on_leave` starts it when the user comes back**, not when they leave | A first screen that nobody sees counts as a try that didn't work |
| Not while a call waits, such as `Permission.open_settings()` | The user comes back with an answer that the app waits for. The next return starts it |
| A job that runs is cut off, and Android asks for it again | The user would look at a picture that doesn't move, for up to nine minutes |

**The last picture stays** until the new release has drawn its first. The engine can't do that alone, because it's a view in the activity: see `Phone.restart`
in [Engine.kt](../android/engine/Engine.kt) and what [DemoActivity](../android/demo/DemoActivity.kt) does there. An activity without it just closes, and the next start
shows the update.

A [recording](replay.md) ends at `restart`, because the next release begins its own.

### What it costs

Measured on 25 December 2026 with the release build on the emulator, 40 cold starts of each in a random order. All had a look that was due, and the server
had no update. The time runs from the window's event until the first screen is there:

| | Median | 90% under |
|---|---|---|
| Before, an app without a word about updates | 549 ms | 753 ms |
| Now, the same app | 573 ms | 723 ms |
| Now, with a bar, `check` and `restart` | 549 ms | 684 ms |
| The same with `after: 0ms` | 538 ms | 778 ms |

- **No difference shows, but the emulator is noisy.** From start to start the time changes by more than 100 ms. So this only rules out a difference of about
  90 ms and more, not a small one. A phone has to show that.
- What is new on the engine's thread at the start took 0.04 ms in the middle, and 9 of 10 times less than 0.13 ms.
- **`after: 0ms` stays**, because nobody can feel what was measured. It isn't the default: then the look always ended before the first screen, so on a slow
  phone it would compete with what the app itself fetches.

## Still open

- Checking the instructions on the phone. The engine does that when it loads a module. The computer does it before it signs.
