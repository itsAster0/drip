# The Android renderer and library

Draws the bytes of [screen.md](../docs/screen.md) with plain Android views. It uses nothing but the Android SDK and Kotlin's
own library, and needs Android 8 (API 26) or newer.

| Folder | Holds |
|---|---|
| `renderer` | The renderer. [Renderer.kt](renderer/Renderer.kt) is its whole border: `present`, `measure` and a callback for `deliver` |
| `engine` | [Engine.kt](engine/Engine.kt), the Kotlin side of the library in Rust |
| `demo` | An app that joins the two. Its screen, a field and 10,000 rows, is [in Rust](../crates/drip-android/src/demo.rs) |
| `test` | Tests for the emulator, with Android's own `Instrumentation`. Those with "library" in their name use the demo as it is, the others write blocks by hand |

- **On the engine's thread:** `Tree` reads a block, checks all of it and lays out the texts. So a mistake is found with its
  place, and what reaches the views can't fail.
- **On the main thread:** `Screen` shows the changes. Views get their places directly, and Android lays out nothing.

## The library

[drip-android](../crates/drip-android/src/lib.rs) is `libdrip.so`. Its border has four functions, `open`, `run`, `send` and
`close`, and calls two of `Engine.kt`: `present` and `measure`.

- The engine has a thread of its own, which Kotlin starts. `run` stays there until the engine ends.
- An event goes into a queue. The engine takes all that wait and answers with one block, so it catches up when it's behind.
- Kotlin holds a number and no address, so one of a closed engine does nothing.
- A panic, damaged bytes and an exception in the renderer all end the thread with an exception that says why. **That still
  closes the app.** What the user sees then comes with the first real screen.
- JNI is written by hand, in [one file](../crates/drip-android/src/jni.rs). The build compares it with the NDK's `jni.h`, and
  a build for testing runs with Android's own check of JNI.

The tests also give 1,500 screens, about half of them with damage, to the renderer in Kotlin and to
[the one for tests in Rust](../crates/drip-engine/src/layout/screen.rs). Both have to refuse the same ones.

## Commands

| Command | Does |
|---|---|
| `tools/android-library` | Builds the library for ARM phones and for the emulator. Needs Rust with both targets, and the NDK |
| `tools/apk`, `tools/apk release` | Builds the library, the demo and the tests, or the small demo. Needs `kotlinc`, a JDK and the Android SDK in `ANDROID_HOME` |
| `tools/emulator` | Starts the emulator on a cloud machine |
| `tools/android-test`, `tools/android-test scroll` | Runs the tests, or those with that in their name |
| `tools/android-bench` | Sizes and times. They compare versions, and don't say how fast a phone is |

What older versions of Android leave out: the blur behind a box before Android 12, and shadows before Android 9.
