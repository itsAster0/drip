# Camera: scanning codes, zoom, photos and video

Live camera preview with code scanning, a ready-made scanning sheet, torch, zoom and exposure control, photo capture, and video recording, for tickets, parcels, payments, device sign-in, receipts, and field reports. It lives in [`plugins/camera`](../plugins/camera), using Android's `camera2` API and a pure-Kotlin code reader with no Google services and no outside runtime library (QR local thresholding and finder search are adapted from ZXing under Apache-2.0; see [`NOTICE`](../plugins/camera/NOTICE)).

An app that does not `use camera` carries no class, permission, provider, or byte of it.

## In Drip

```drip
pub enum Facing { Back, Front }
pub enum Kind { Qr, Ean13, Ean8, UpcA, Code128 }
pub enum State { Starting, Ready, Paused, Denied, Missing, Busy, Disabled, Failed }

/// One read code. Treat `text` as untrusted input from a stranger.
pub type Code {
  kind: Kind
  text: text
}

/// A private copy in the app's cache, with the same shape as `pick.Chosen`.
pub type Photo {
  name: text
  mime: text
  size: int
  image: private Image
}

/// A recorded MP4 in the app's private cache.
pub type Video {
  name: text
  mime: text
  size: int
  file: private Image
}

/// How a video is recorded.
pub type VideoLimits {
  duration: duration = settings.video_duration
  bytes: int = settings.video_bytes
  cache: int = settings.cache
  reserve: int = settings.reserve
}

/// Range of zoom ratios for one lens.
pub type Zoom { min: num  max: num }

/// Range of exposure compensation for one lens, in steps of `step` EV.
pub type Exposure { min: int  max: int  step: num }

/// Words shown by `camera.scan()`, with English defaults so an app in another language can override them.
pub type Words {
  title: text = "Scan code"
  light_on: text = "Light on"
  light_off: text = "Light off"
  cancel: text = "Cancel"
  hint: text = "Point the camera at a code"
  denied: text = "Camera permission is needed"
  missing: text = "No camera on this phone"
  busy: text = "Camera is in use by another app"
  disabled: text = "Camera is turned off in phone settings"
  paused: text = "Camera is paused"
  failed: text = "Camera could not start"
}

pub effect Camera {
  /// Asks for camera permission before showing `camera.preview`. Fails with `.Denied` on refusal.
  allow() -> nil!
  /// Takes a photo using the phone's camera app. Dismissal gives `nil`.
  /// `max_side` (64–16384 px) and `max_size` (4 KB–20 MB) re-encode as JPEG without EXIF/GPS.
  photo(
    facing: Facing = .Back,
    max_side: int = 0,
    max_size: int = 0,
    limits: Limits = Limits { }
  ) -> Photo?!
  /// Whether that lens has a flash unit usable as a torch. Needs no permission.
  has_torch(facing: Facing = .Back) -> bool
  /// Zoom ratio range for that lens. Needs no permission.
  zoom_range(facing: Facing = .Back) -> Zoom
  /// Exposure compensation range for that lens. Needs no permission.
  exposure_range(facing: Facing = .Back) -> Exposure
  /// Asks for microphone permission so video can record sound. Fails with `.Denied` on refusal.
  allow_audio() -> nil!
  on code: Code
  on state: State
}

pub view preview(
  facing: Facing = .Back,
  torch: bool = false,
  zoom: num = 1.0,
  exposure: int = 0,
  paused: bool = false,
  kinds: [Kind] = [.Qr],
  reading: Reading = Reading { },
  recording: bool = false,
  audio: bool = false,
  video_limits: VideoLimits = VideoLimits { },
  on_state: (State) -> nil = no_state,
  on_code: (Code) -> nil = no_code,
  on_video: (Video?) -> nil = no_video
)
```

- **Live picture as a view:** `camera.preview(facing:, torch:, zoom:, exposure:, paused:, kinds:, reading:, recording:, audio:, video_limits:, on_code:, on_state:, on_video:)` is a native view (`phone("CameraPreview", ...)`) that fills the box or `stack` the app puts it in. The app owns its size, rounded corners (`corners: 16, clip: true`), finder frame, hints, and buttons in plain Drip.
- **Zoom and exposure:** `zoom` is a ratio from `1.0` to `Camera.zoom_range(facing).max` and `exposure` is an integer count of steps within `Camera.exposure_range(facing)`. Out-of-range, NaN, and infinite values are clamped safely. The preview applies them to the repeating request without reopening the phone. On Android 11+ it uses `CONTROL_ZOOM_RATIO` / `CONTROL_ZOOM_RATIO_RANGE` when available; on Android 8–10 (or when a lens lacks that key) it falls back to a centered `SCALER_CROP_REGION` on `SENSOR_INFO_ACTIVE_ARRAY_SIZE`. Exposure sets `CONTROL_AE_EXPOSURE_COMPENSATION`.
- **Video recording:** set `recording: true` on `camera.preview` to start an MP4 (`H.264`, 30 fps, capped at the preview size) and `recording: false` to stop. Each finished clip arrives in `on_video` as a `Video?` (`name`, `mime`, `size`, and a `private Image file` in the private cache under `cacheDir/camera-video/`, uploadable/shared like a photo; `nil` if recording could not be saved). Recording stops by itself at `video_limits.duration` / `video_limits.bytes` (defaults `camera.video_duration` 60 s and `camera.video_bytes` 100 MB), and the callback receives that clip too. `audio: true` records sound only if `RECORD_AUDIO` is granted; call `Camera.allow_audio()` first so Drip asks for it (it fails with `.Denied` on a no), otherwise an audio request finishes with `nil`. An app that calls `Camera.allow_audio()` declares `<uses-permission android:name="android.permission.RECORD_AUDIO" />` in its manifest, as `drip release` checks. Pausing, leaving the app, changing facing, or closing/removing the preview cancels an active recording, releases `MediaRecorder`, and deletes the partial temp file. The preview switches to a `TEMPLATE_RECORD` session with the `MediaRecorder` surface and restores preview decoding after the clip finishes.
- **Settings and per-call overrides:** limits and timings are declared in `plugins/camera/camera.drip` (`pub settings`). Change them app-wide in `app.drip`, or override one preview with `reading: camera.Reading { ... }`, one recording with `video_limits: camera.VideoLimits { ... }`, or one photo with `limits: camera.Limits { ... }`:

```drip
// in app.drip
settings camera { cooldown: 5s  retries: 5 }
```

- **Ready-made call on top:** `camera.scan(kinds: [.Qr], words: camera.Words { }) -> Code?!` is written in Drip on top of `Camera.allow()`, `Camera.has_torch()`, `camera.preview`, and `ask(...)`. It opens a simple scanning screen with localizable labels (`camera.Words`), guards against a second code arriving before the screen closes, returns the first matching `Code`, gives `nil` when dismissed, and fails with `.Denied` if permission is refused. Apps that only want one code call `camera.scan()`; apps that want a custom layout embed `camera.preview`.
- **Duplicate suppression:** up to 32 recently seen `(kind, text)` codes by default (`camera.remember`) are remembered with their last-seen monotonic timestamp, so alternating codes in view (`A`, `B`, `A`, `B`) stay suppressed until each has been out of sight for **2 seconds** by default (`camera.cooldown`), or until the preview pauses/resumes or `facing`/`kinds` changes. A newly seen code is delivered immediately.
- **Untrusted text:** a QR or barcode can contain any bytes or URL from a stranger (`javascript:`, phishing domains, huge or malformed paths, local intents). The plugin only decodes text; the app must check scheme, host, length, and format before opening a link or acting on it.
- **The torch:** `torch: true` on `camera.preview` turns the flash on for that lens while the preview is active. `Camera.has_torch(facing)` checks `FLASH_INFO_AVAILABLE` without asking for `CAMERA` permission so a screen can hide the light button when none exists. `Camera.zoom_range(facing)` and `Camera.exposure_range(facing)` likewise need no permission so sliders stay inside what the lens supports.

## Taking a photo: system camera app vs our own view

| Option | Permission | Image quality & UX | Complexity & failure modes |
|---|---|---|---|
| **(a) Phone's camera app (`ACTION_IMAGE_CAPTURE` + private `ContentProvider`)** | Needs `CAMERA` whenever `CAMERA` is declared in the app's manifest (Android throws `SecurityException` otherwise) | Vendor HDR, night mode, autofocus, flash, zoom, and familiar retake/accept UI — much better for receipts and dim outdoor shots | Small (~80 lines) single-file provider over `cacheDir/camera/pending/`, no external library; relies on a camera app being installed |
| **(b) Our own `camera2` still-capture view with a shutter button** | Always needs `CAMERA` | Basic `TEMPLATE_STILL_CAPTURE` JPEG without vendor HDR, night mode, or zoom UI | Larger state machine (AF/AE precapture convergence, flash sequencing, JPEG orientation, custom shutter and review screen) |

**Choice: (a), with `CAMERA` listed for `Camera.photo` in `plugin.drip`.** Most apps taking photos of receipts or broken street lamps want the phone's own camera quality and retake UI, not a bare capture screen. Because the `camera` plugin already declares `CAMERA` in the manifest for scanning, Android requires runtime `CAMERA` permission before launching `ACTION_IMAGE_CAPTURE`; listing `Camera.photo` under `CAMERA` in `plugin.drip` ensures Drip asks automatically (including any app `Reason` screen) instead of crashing with `SecurityException`.

`Camera.photo(facing:, max_side:, max_size:, limits:)` returns `Photo?!` in the exact same shape as `Pick.photo()` (`name`, `mime`, `size`, `image: private Image`), stored in a bounded private cache (`cacheDir/camera/`, by default 20 MB per photo via `camera.bytes`, 200 MB total via `camera.cache`, 2 MB free reserve via `camera.reserve`, and 3 parallel writes via `camera.parallel`, all overridable per call with `camera.Limits`, oldest evicted first, unreadable files rejected via `BitmapFactory` bounds check), so a photo cannot be logged and showing and uploading work identically. When `max_side` (64–16,384 px) or `max_size` (4 KB–20 MB) is set, `drip.plugin.Photos.shrink` re-encodes as JPEG with EXIF orientation baked in and all EXIF/GPS metadata stripped. Dismissal returns `nil`.

## Code reader: Kotlin vs Rust

The reader is pure Kotlin in `plugins/camera/native/` with no outside runtime dependency: QR codes (ISO/IEC 18004 versions 1–40, EC levels L/M/Q/H, Numeric, Alphanumeric, Byte as UTF-8 with ISO-8859-1 fallback, Kanji, and standard Java ECIs) and 1D barcodes (EAN-13, EAN-8, UPC-A, Code 128). The 8×8 local adaptive threshold and finder-pattern search in `QrReader.kt` are adapted from ZXing (`HybridBinarizer`, `FinderPatternFinder`, Apache-2.0; see [`NOTICE`](../plugins/camera/NOTICE) and [`LICENSE-APACHE-2.0`](../plugins/camera/LICENSE-APACHE-2.0)).

| Choice | Engine / JNI border | APK cost (with `use camera`) | Cost without `use camera` | Frame handoff |
|---|---|---|---|---|
| **Kotlin in `plugins/camera/native/`** | Zero engine or JNI changes (`libdrip.so` keeps its 9 exports) | +85,404 B R8 DEX, +65,536 B signed `phone.apk` (`arm64-v8a`), 0 B `libdrip.so` | 0 bytes | Reads `ImageReader` Y-plane `ByteBuffer` directly into a 3-buffer pool |
| **Rust in `plugins/camera/native/lib.rs`** | Needs a new raw-byte JNI hook (Drip has no `bytes` type; `Value::List` would box 300k ints/frame) | Native code duplicated per ABI (`arm64-v8a`, `x86_64`, `armeabi-v7a`) | 0 bytes (if guarded) | Extra JNI crossing per frame |

**Choice: pure Kotlin in `plugins/camera/native/`.** It needs no engine change, keeps `libdrip.so` untouched, avoids duplicating decoder code across ABIs, and runs primitive array loops on a dedicated thread compiled by ART (and covered by `drip native`'s `HSPLplugin/**` baseline profile).

### Decoder guarantees

- **Zero wrong texts:**
  - QR format and version info are BCH-checked, and every Reed-Solomon block enforces ISO/IEC 18004 Table 9's exact error-correction capacity — including the smaller-version detection reserves (`1-L`: 2 errors, `1-M`: 4, `1-Q`: 6, `1-H`: 8, `2-L`: 4, `3-L`: 7) — plus a full post-correction syndrome re-check.
  - Empty strings, `Structured Append` fragments (mode 3), unknown ECI assignments, invalid byte sequences under an explicit ECI, and Code 128 `FNC2`/`FNC3`/`FNC4` symbols return nothing rather than partial or corrupted text. Supported ECIs cover ISO-8859-1..16, Windows-1250..1252 and 1256, Shift_JIS, UTF-16BE, UTF-8, US-ASCII, Big5, GB18030, and EUC-KR.
  - 1D barcodes enforce quiet zones, guard bars, exact parity/encoding patterns, check digits, two-scanline agreement within a frame, and **two separate frames agreeing within 1 second** by default (`camera.confirm`) before delivery so a single blurred frame cannot misread.
- **Hardness:** adaptive local thresholding (8×8 blocks smoothed over 5×5, adapted from ZXing `HybridBinarizer`) handles uneven lighting and shadows; normal and inverted (white-on-black) passes; finder matching (adapted from ZXing `FinderPatternFinder`) with 1:1:3:1:1 horizontal/vertical/diagonal checks, alignment refinement, and 4-point projective homography handles rotation, tilt, distance, mild blur, and center logos covered by EC.
- **Safety:** arbitrary or random byte arrays never throw, never allocate proportional to untrusted fields, and stay bounded in time via candidate and work caps.

## Android 8–16 (`camera2`)

- **Preview surface:** `TextureView` inside `CameraPreview`. Unlike `SurfaceView`, `TextureView` draws inside the View `Canvas`, so Drip's `BoxPart` `clipPath` rounded corners, `stack` overlays, and screen transitions work cleanly on Android 8–16.
- **Orientation and aspect ratio:** combines `CameraCharacteristics.SENSOR_ORIENTATION`, display rotation (`Display.rotation` / API 30+ `context.display`), and `LENS_FACING` into a center-crop `Matrix` on the `TextureView` so the picture is upright in every rotation and never stretched in any view size.
- **Focus, exposure, zoom and torch:** `CONTROL_MODE_AUTO`, `CONTROL_AF_MODE_CONTINUOUS_PICTURE` (when supported), `CONTROL_AE_MODE_ON`, `CONTROL_AE_EXPOSURE_COMPENSATION` clamped to `CONTROL_AE_COMPENSATION_RANGE`, and `FLASH_MODE_TORCH` / `FLASH_MODE_OFF` when `torch` toggles. Zoom uses `CONTROL_ZOOM_RATIO` on API 30+ when the lens reports `CONTROL_ZOOM_RATIO_RANGE` (clamped by `SCALER_AVAILABLE_MAX_DIGITAL_ZOOM`), otherwise a centered `SCALER_CROP_REGION` on `SENSOR_INFO_ACTIVE_ARRAY_SIZE`. Changing any of them rebuilds the repeating request on the camera handler without reopening the device.
- **Video recording (`MediaRecorder` + `CameraCaptureSession`):** starting recording prepares `MediaRecorder` (`SURFACE` source, `MPEG_4`, `H.264`, optional `AAC` audio) into a temp file in `cacheDir/camera-video/pending/`, then creates a `TEMPLATE_RECORD` session with the preview plus recorder surfaces and starts repeating capture. Stopping closes the recording session, commits the MP4 to `cacheDir/camera-video/videos/` through the same bounded oldest-first cache as photos, and reopens the preview session; failed or too-short recordings delete the temp file. Duration and byte limits use both `MediaRecorder.setMaxDuration`/`setMaxFileSize` with `OnInfo` and a handler timeout as a backstop. Pause, background, facing changes, `gone()`, detach, and device failure cancel active recording, release the recorder and surface, delete the temp file, and reset state. Audio is requested only when `audio: true` and `RECORD_AUDIO` is granted (`Camera.allow_audio()` asks for it through `plugin.drip`).
- **Single-frame worker:** `ImageReader` (`YUV_420_888`, `maxImages = 2`) throttles analysis to **at most ~15 pictures per second** (67 ms minimum interval by default, `camera.interval`) to save battery, copies only the Y (luminance) plane into a **3-buffer newest-frame pool** (never overwriting the buffer held by the worker or queued as latest), and closes the `Image` immediately. One dedicated daemon thread decodes the latest frame and blocks without a timeout when paused or closed (0 wakeups while idle).
- **Lifecycle and preemption:** every `camera2` callback checks its opening generation; stale devices are closed without altering newer state, a second `openCamera` is never started while an opening is in flight, and the `camera-control` handler thread stays alive until any in-flight opening finishes so a rapid attach/detach can never leak a device. Camera closes on `onDetachedFromWindow`, `paused: true`, app background (`ActivityLifecycleCallbacks` / `App.whileVisible`), engine end, or `onDisconnected`, and reopens on foreground, resume, or `onCameraAvailable`. When `.Busy` occurs, automatic recovery is capped at **at most 3 attempts** by default (`camera.retries`, shared between `onCameraAvailable` and fallback backoff starting at 1 s by default, `camera.retry`, doubled after each try), so a phone where `onCameraAvailable` never fires — or fires repeatedly while still busy — never enters a retry loop.
- **States and Android 12+ camera toggle:** missing `CAMERA` permission -> `.Denied`; no matching lens -> `.Missing`; `ERROR_CAMERA_IN_USE` / `ERROR_MAX_CAMERAS_IN_USE` -> `.Busy`; `ERROR_CAMERA_DISABLED` / `CameraAccessException.CAMERA_DISABLED` (device policy) -> `.Disabled`; `ERROR_CAMERA_DEVICE` / `ERROR_CAMERA_SERVICE` -> `.Failed`. No hidden API or reflection is used. On Android 12+, when the user turns off system camera access (`cmd sensor_privacy enable 0 camera`), Android still opens `camera2` with all-black frames and shows its own `"Unblock device camera?"` prompt (`SensorUseStartedActivity`); if the user taps Unblock (or turns camera access back on later), the picture resumes automatically, while tapping Cancel returns black frames with no public API to distinguish it from a covered lens.

## Testing (`drip test` and `drip sim`)

- `test answer Camera` succeeds `allow()` and `allow_audio()`, returns `nil` for `photo()`, `true` for `has_torch()`, and neutral zoom/exposure ranges. Tests can override any of them with `answer(...)`.
- `camera.preview` listens to `on Camera.code` and `on Camera.state` in addition to the native view callbacks (on Android, `CameraPreview` calls its view callbacks directly and never emits `Camera.code` / `Camera.state`, so there is no double delivery). In `drip test`, `happen(Camera.code, camera.Code { kind: .Qr, text: "..." })` and `happen(Camera.state, .Denied)` drive both `camera.preview` and `camera.scan()`.
- `pub fn sim_camera(s: Sim)` narrows `Camera.allow` / `Camera.photo` / `Camera.allow_audio` errors and feeds `Camera.code` / `Camera.state` events during `drip sim`, where `phone("CameraPreview", ...)` renders as a headless stand-in part and never stalls or crashes.
- Android emulator tests cover zoom/exposure clamping, centered crop fallback, live clamping on the virtual camera, `Camera.zoom_range`/`exposure_range`, `allow_audio()` with and without `RECORD_AUDIO`, manual start/stop video (checking the MP4 header and private cache path), automatic stop at the duration limit, cleanup on pause and `gone()`, and an audio request without permission returning `nil`.

## Measurements

- **Size (`tools/apk release`, `arm64-v8a`):** without `use camera`, `libdrip.so` (`2,164,728` B `arm64-v8a`, `2,473,792` B `x86_64`), `classes.dex` (`285,788` B), and `phone.apk` (`2,339,616` B) have zero camera classes, permissions, or providers (`+0 B`). With `use camera` (preview, `scan()`, `photo(max_side:)`, torch, all 5 code kinds), `libdrip.so` grows `+0 B`, R8 `classes.dex` grows `+85,404 B` (to `371,192` B), and signed `phone.apk` grows `+65,536 B` (to `2,405,152` B, including module and baseline profile).
- **Reader accuracy & speed (compared against `qrcode` crate in tests):**
  - Versions 1–40 × EC levels L/M/Q/H: `160/160` read, `0` wrong.
  - Encoding modes (Numeric, Alphanumeric, Byte UTF-8 & Latin-1, Kanji): `5/5` read.
  - Single-condition stress (rotations 37°/145°/270°, perspective tilt, far 2.2 px/module, bad light + shadow gradient, white-on-black inverted, 2-pass blur, 20% center logo): `9/9` read (`1.18–3.99 ms` on JVM).
  - Seeded multi-distortion corpus (`seed=0x5EED_CAFE_1234`, rotation + perspective + lighting + blur + noise + logo): `175/200` (`87.5%`) read on JVM (`3.67 ms/frame` avg, `0` wrong); `94/100` (`94%`) on emulator (`0` wrong). Unread cases are extreme perspective/rotation crops clipped at the 480×480 edge; none returned a wrong text.
  - **640×480 vs 1280×720 on Android 14 (API 34) emulator:**
    - `640×480`: smallest v3 QR read = `6.0%` of frame height (`29 px`) sharp / `18.0%` (`86 px`) with 1-pass blur; `0.69 ms/frame` (QR) / `1.33 ms/frame` (empty).
    - `1280×720` (matching the 16:9 preview, chosen because it stays well under 15 ms): smallest v3 QR read = `4.0%` of frame height (`29 px`) sharp / `11.0%` (`79 px`) with 1-pass blur (~1.5× farther away); `1.62 ms/frame` (QR) / `3.23 ms/frame` (empty).
  - Random-byte 640×480 fuzz: `0` crashes, `0` false reads (`46.0 ms` avg / `89 ms` max across 60 frames on emulator; `27.27 ms` avg / `51.08 ms` max across 100 frames on JVM).
- **Android 14 (API 34) emulator live `camera2` (`1280×720`, capped <= ~15 fps):** `4.66 ms/frame` avg at `13 fps` live analysis rate.
- **Late UI frames diagnostic (live vs paused camera on the same `cam` page, `debug.checkjni=1`):** live camera = `37/42` late UI frames (`16.84 ms` median); paused camera (camera closed, worker asleep with 0 wakeups) = `19/20` late UI frames (`16.82 ms` median). The `0.02 ms` difference shows the ~16.8 ms frame time (> 16.67 ms 60 Hz budget) comes from the emulator's software GPU and `checkjni`, not the camera texture or code reader.
- **What only a real phone can show:** lens autofocus hunting and macro distance limits, rolling-shutter motion blur during hand movement, real sensor low-light noise and glare on glossy labels or screens, sustained heat/thermal throttling and battery draw over minutes of scanning, and OEM `camera2` HAL quirks (such as missing `onCameraAvailable` callbacks or torch behavior).

## Decisions

| Decision | Reason |
|---|---|
| Folder plugin `plugins/camera/` with `phone("CameraPreview", ...)` | `if has camera.preview` requires `phone(...)` directly in `camera.drip`; keeps view, effects, and native code in one place |
| `camera.preview` as an embeddable view + `camera.scan(words:)` in Drip on top | Apps that need custom framing/overlays embed the view; simple apps get a localizable one-line scanner that updates over the air |
| `TextureView` instead of `SurfaceView` | Obeys Drip's `clipPath` rounded corners, overlays, and transitions across Android 8–16 without surface-punching glitches |
| `ACTION_IMAGE_CAPTURE` + tiny private `ContentProvider` for `Camera.photo()` | Gives users vendor HDR, night mode, autofocus, and retake UI in ~80 lines; returns `Photo` matching `Pick.photo`'s `Chosen` |
| `CAMERA` permission listed for `Camera.photo` too | Android throws `SecurityException` on `ACTION_IMAGE_CAPTURE` if `CAMERA` is in the manifest and not granted |
| Pure Kotlin QR + 1D reader (thresholding & finder search adapted from ZXing, Apache-2.0) | Zero engine/JNI changes, 0 bytes in apps without `use camera`, single DEX instead of per-ABI `.so` copies, direct `ByteBuffer` access |
| `1280×720` analysis matching 16:9 preview, capped at <= ~15 fps by default (`camera.frame_width`, `camera.frame_height`, `camera.max_width`, `camera.max_height`, `camera.interval`) | Reads smaller/farther codes (~1.5× vs `640×480`), matches what the user sees, stays well under 15 ms on emulator, and saves battery |
| Multi-code 2-second out-of-sight cooldown + 2-frame 1D consensus within 1 s by default (`camera.cooldown`, `camera.confirm`, `camera.remember`) | Stops alternating codes (`A, B, A, B`) from re-firing and prevents single blurred 1D scanlines from misreading |
| No hidden API reflection for Android 12+ sensor privacy | Keeps apps store-safe; Android shows its own `"Unblock device camera?"` prompt and resumes cleanly once unblocked |
| `Camera.code` / `Camera.state` wired in `preview` for tests & `drip sim` | Lets `drip test` (`happen`) and `drip sim` drive scanner screens with no compiler or engine changes |
