# Handoff, 28 December 2026

This branch, `audio-and-gestures`, has two finished pieces of work that aren't in `main` yet. `main` is `3bec4e19`, and it's what the release server runs.
Work stopped here on purpose. Delete this file before the branch goes into `main`.

## What is in it

| Commits | What apps get | Where to read |
|---|---|---|
| `feat(audio)`, `docs(sound)`, `docs(guide)` (4) | Plugin `audio`: sound from files and the web that goes on when the app is left, with buttons in the notification and on the lock screen | [sound.md](sound.md#one-player), `drip guide sound` |
| `add hold` | `hold { .. }` beside `tap { .. }` for a long press | [views.md](views.md#a-long-press) |
| `add on back` | `on back { .. }` takes the phone's back while it's there | [views.md](views.md#the-phones-back) |
| `turns the other way` | `on where.turned { up => .. }`, once for each turn of a scroll | [views.md](views.md#which-way-a-scroll-goes) |
| `build the toast anew` | A theme can replace `toast_shown` | [views.md](views.md) |
| `add slip` | `let away = slip(74)`: a bar that goes away and comes back with the finger | [views.md](views.md#a-bar-that-goes-along) |

An app needs a new APK when it uses any of them. `if has hold`, `has on.back`, `has scroll.turned` and `has slip` ask whether a build can do it.

## What was tested

The two pieces were built and tested apart, each on top of `3bec4e19`. **The branch with both together hasn't been built or tested.**

| | Audio (`881977ca`) | The other five |
|---|---|---|
| Rust tests | 1634 passed, 0 failed | 1652 passed, 0 failed |
| Format and lint | Clean | Clean |
| Emulator, Android 14 | 338 of 339. The other, "a pager settling inside a list", ran out of time on a busy machine and passed 5 of 5 alone | 342 of 343. The other was an outdated check, corrected since. The run on the last commit was stopped halfway |
| Emulator again, for the push | Second half 169 of 169. First half stopped before its end | Not begun |
| `tools/android-update` | Good | Not run |
| `tools/android-channels` | Not run properly: a test run that hung used the same app at that time | Not run |
| Code read a second time | All of it | Most of it. Left: the test files, and the end of `live/views/tree.rs` |

Putting them together only had conflicts in two lists of test apps, in `android/test/Runner.kt` and `tools/apk`. Both sides were kept.

## What to do next

1. Run everything on this branch: format, lint and all Rust tests, all emulator tests in halves (`-e part 1/2` and `2/2`), `tools/android-update` and `tools/android-channels`.
   There should be 357 emulator tests.
2. If all of it is good, delete this file, move `main` and `next` to the branch and push.
3. Put the new version on the release server, and build the `drip` program anew.
4. Tell the app that asked for the bar. It can take out what it did by hand:
   - Its bar gets `slip(..)` in the view around the pages and the bar, `move_down: away.y`, and `away.show()` in the event that changes the tab.
   - Its tab editor gets `hold`, and going back to the first tab gets `on back`.

**When an emulator run hangs:** a new emulator can be out of memory for a moment. Android then doesn't start the app, and `am instrument` waits forever without a word.
Look for `Failed to fork child process` in `logcat`. End the waiting command on the phone too (`adb shell pkill -f commands.am.Am`), or it wakes up with the next start of the app.

## Only a real phone can tell

- Audio during calls, over Bluetooth, and what it takes from the battery. The tests play only WAV, and no MP3, AAC or Ogg.
- How the bar feels under a finger: its spring at the end, and the 24 units until a turn counts.
- The back gesture out of the app on Android 13 and later.

## Not started

In the agreed order: things on the screen that move as the phone tilts, `always` with `wait(until:)` and a `flow` plugin, widgets (they need a design first).
Stopping a bad release by itself is only a proposal. See [later.md](later.md).
