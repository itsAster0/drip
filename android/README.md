# The Android renderer

Draws the bytes of [screen.md](../docs/screen.md) with plain Android views. It uses nothing but the Android SDK and Kotlin's
own library, and needs Android 8 (API 26) or newer.

| Folder | Holds |
|---|---|
| `renderer` | The renderer. [Renderer.kt](renderer/Renderer.kt) is its whole border: `present`, `measure` and a callback for `deliver` |
| `demo` | An app with fixed code in place of the engine, and the writer that the tests use too |
| `test` | Tests for the emulator, with Android's own `Instrumentation` |

- **On the engine's thread:** `Tree` reads a block, checks all of it and lays out the texts. So a mistake is found with its
  place, and what reaches the views can't fail.
- **On the main thread:** `Screen` shows the changes. Views get their places directly, and Android lays out nothing.

| Command | Does |
|---|---|
| `tools/apk`, `tools/apk release` | Builds the demo and the tests, or the small demo. Needs `kotlinc`, a JDK and the Android SDK in `ANDROID_HOME` |
| `tools/emulator` | Starts the emulator on a cloud machine |
| `tools/android-test`, `tools/android-test scroll` | Runs the tests, or those with that in their name |
| `tools/android-bench` | Sizes and times. They compare versions, and don't say how fast a phone is |

What older versions of Android leave out: the blur behind a box before Android 12, and shadows before Android 9.
