# The Android renderer and library

Draws the bytes of [screen.md](../docs/screen.md) with plain Android views. It uses nothing but the Android SDK and Kotlin's
own library, and needs Android 8 (API 26) or newer.

| Folder | Holds |
|---|---|
| `renderer` | The renderer. [Renderer.kt](renderer/Renderer.kt) is its whole border: `present`, `measure` and a callback for `deliver` |
| `engine` | [Engine.kt](engine/Engine.kt), the Kotlin side of the library in Rust, [Updates.kt](engine/Updates.kt) for [releases](../docs/release.md), [Vault.kt](engine/Vault.kt) for [saved values](../docs/saved.md), and [Languages.kt](engine/Languages.kt) for [the phone's language and time zone](../docs/screen.md#the-phones-language) |
| `plugin` | What a plugin in Kotlin is called through, as [native.md](../docs/native.md) says. Every plugin has this and nothing more |
| `demo` | An Android app that runs what `drip build` made. [demo.drip](demo/demo.drip) has a field and 10,000 rows, [kit.drip](demo/kit.drip) has every part once, [moves.drip](demo/moves.drip) has what moves by itself or with a finger, [map.drip](demo/map.drip) can be zoomed, [days.drip](demo/days.drip) has headers that stay and can be pulled, [phrases.drip](demo/phrases.drip) has links in a text and another way than a swipe, [spoken.drip](demo/spoken/spoken.drip) has three languages, [updates](demo/updates) has five releases of one app, and two more are the [examples](../docs/examples) |
| `test` | Tests for the emulator, with Android's own `Instrumentation`. A name that begins with an app, such as `signin: ..`, runs that app. With `, dark`, `, large` or `, mirrored` after it, the app has those settings. The others write blocks by hand or look at the library |

- **On the engine's thread:** `Tree` reads a block, checks all of it and lays out the texts. So a mistake is found with its
  place, and what reaches the views can't fail.
- **On the main thread:** `Screen` shows the changes. Views get their places directly, and Android lays out nothing.

## The library

[drip-android](../crates/drip-android/src/lib.rs) is `libdrip.so`. Its border has `open`, `run`, `send`, `tell`
and `close` for the engine, and `look`, `piece` and `came` for [updates](../docs/release.md#the-download). It calls `present`, `measure`, `said`, `seal`,
`unseal` and `still` of `Engine.kt`, and `lookParts`, `wants` and `verify` of `Updates.kt`.

- **An app with updates** gives `Updates(context, "https://..")` to `Engine.start`: what `drip release` left in `release/app` is in the folder `release` of
  its assets, and what is in `release/server` is at that address.
  In `Phone.failed`, ask `engine.goesBack` first. When it's true, a new release has failed before anyone saw it, and another engine begins at once.
  In `Phone.restart`, an update starts now: close the renderer, begin with the engine of `AppEngine.restart`, and keep the view of the old renderer on top
  until the first `present`. An activity without it closes, and the next start shows the update.
- **`run` takes a module and three folders.** `drip build app.drip out/app` makes the module, and next to it `out/app.lines`, which shows the line
  of a bug with `drip bug`. That file has the sources in it, so it stays off the phone. The folders hold what is [`saved`](../docs/saved.md#where-a-value-is-kept). `Engine(context)` picks those of Android.
- The library reads the clock itself, and sleeps until a [`wait`, an `every` or the end of a motion](../docs/events.md) needs it.
- **Effects go to the plugins.** `drip native app.drip out/native` writes the class `drip.app.Plugins`, and `Engine(context, plugins)` takes it. Those in
  Rust are built into the library with `DRIP_PLUGINS`, and are asked first. An effect that the app may not use is refused before
  any plugin hears of it, and told as `trouble`. `Renderer(activity, plugins.phones())` shows their native views.
- **`Phone` is what an app fills in:** the two of the renderer, what the developer has to know, and the end. An app in several languages
  also gives `mirrored` on to `Renderer.mirrored`, and sets it from `Engine.mirrored` when it makes a renderer.
- The demo has the plugin [stand_in](demo/plugins/stand_in) in place of the web. It answers `Http` in Kotlin and `Captcha` in Rust, so the
  tests use both ways.
- **An app keeps one [`AppEngine`](engine/AppEngine.kt).** `open` gives an activity its engine, `leave` takes it back when the user is gone, and `job` runs a job [without a screen](../docs/native.md#an-engine-without-a-screen)
  or next to it. An app with a plugin that wakes it keeps that in its `Application`, which is then a [`Home`](../docs/native.md#a-plugin-that-wakes-the-app), as [DemoApp](demo/DemoApp.kt) is.
- `active`, `background` and `online` tell what the phone does. At `background`, all that is `saved` is written, because Android may end
  the app without a word.
- A bug of a script stops only its task. `trouble` tells it as `bug Range 1:2 ..`, and names no value of the user.
  Each different one goes to the [answer of `Bugs`](../docs/native.md#the-log-and-bugs) once. `log` and `span` go to Android's log with the tag `drip`, or to the
  answer of `Log`.

- The engine has a thread of its own, which Kotlin starts. `run` stays there until the engine ends.
- An event goes into a queue. The engine takes all that wait and answers with one block, so it catches up when it's behind.
- Kotlin holds a number and no address, so one of a closed engine does nothing.
- JNI is written by hand, in [one file](../crates/drip-android/src/jni.rs). The build compares it with the NDK's `jni.h`, and
  the tests run with Android's own check of JNI.

The tests also give 1,500 screens, about half of them with damage, to the renderer in Kotlin and to
[the one for tests in Rust](../crates/drip-engine/src/layout/screen.rs). Both have to refuse the same ones.

### When the engine can't go on

A panic, damaged bytes, an exception in `Phone`, a module that is refused and `saved` values of a newer version end the engine. So does a bug that
leaves the app without a screen and without anything that runs. `Phone.failed` hears why, and the app stays open.

- **The user sees [FailedPage](renderer/FailedPage.kt)**: what happened in one line, that nothing saved is lost, and "Try again", which starts a new
  engine and a new renderer. It is made of Android's own parts, so it doesn't need what has failed. An app gives its own words.
- **Why it doesn't delete anything:** a button that removes what was saved would be pressed by people who only want to go on. Android's settings
  can do it.
- The reason goes to the app, for its log. The page shows it only in an app that can be debugged, because it says nothing to a user.
- A bug in a view still only [leaves its place empty](../docs/views.md), and one in a task ends only that. An exception on the main thread, in the views
  themselves, still closes the app.

### When Android makes the activity again

`Renderer.close`, then `onRetainNonConfigurationInstance` gives the engine to the next activity, which calls `Engine.attach` and `Renderer.open`.
[DemoActivity](demo/DemoActivity.kt) does that. The script notices nothing: calls that wait for an answer get it, and neither `App.background` nor
`App.active` runs. [What the new renderer gets](../docs/screen.md#a-renderer-that-starts-anew).

## Commands

| Command | Does |
|---|---|
| `tools/android-newer out/debug-dex/classes*.dex` | Finds classes that call what only newer Androids have, outside of [Newer.kt](renderer/Newer.kt). Older phones would check these again at every start. `tools/apk` runs it |
| `tools/android-library`, `tools/android-library android-x86` | Builds the library for ARM phones and for the emulator, or only for this [target](../docs/spec.md#targets), such as `android-arm32`. Needs Rust with the targets, and the NDK |
| `tools/apk`, `tools/apk release` | Builds the library, the demo and the tests, or the small demo. `--target android-x86` at the end builds the library only for that, and `--target all` also for old phones with 32 bits. Needs `kotlinc`, a JDK and the Android SDK in `ANDROID_HOME` |
| `tools/emulator` | Starts the emulator on a cloud machine |
| `kotlinc android/engine/Watch.kt android/jvm/WatchTest.kt -include-runtime -d out/watch.jar && java -jar out/watch.jar` | Tests the WebSocket client on the JVM, including reconnects and duplicate messages |
| `tools/android-test`, `tools/android-test scroll` | Runs the tests, or those with that in their name. With `PART=1/3` before it, the first of three parts, for three machines. It first takes back that the demo may use the camera |
| `tools/android-update` | Updates the demo from a folder on this machine, stops it in the middle, and sends it two bad releases. Run `tools/apk` before |
| `tools/android-wakes` | Jobs over a restart of the phone, an update of the app, another clock and another time zone. Run `tools/apk` before |
| `tools/android-edit app.drip` | Shows an app on the emulator, and [each edit of it](../docs/live.md#an-edit-on-the-phone) while it runs. Run `tools/apk` before |
| `tools/android-bench` | Sizes and times. They compare versions, and don't say how fast a phone is |

`am instrument -w -e part 1/2 drip.test/.Runner` runs one half of the tests, so two emulators can share the work.

The tests of the kit leave pictures and a list of what a screen reader stops at. `tools/android-test` copies both to `out/shots`.

What older versions of Android leave out: the blur behind a box before Android 12, and shadows before Android 9.
