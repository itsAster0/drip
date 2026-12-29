# Android plugin robustness

Audit of the ten Kotlin plugins against Android behaviour changes (API 26–36) and bugs fixed in comparable open-source Android libraries. Each row is verified against our code.

## 1. downloads

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| Resume appends mismatched or truncated `206` range when `load.size` is unknown or `Content-Range` end is short | [background_downloader](https://github.com/781flyingdutchman/background_downloader/blob/main/CHANGELOG.md) | Yes (`downloads_android/native/Run.kt:197-202`) — `goesOn` ignores the range end and does not adopt the total length from `Content-Range` | Validate `start == from`, `end >= start`, `end + 1 == total` when total is known, and persist `size = total` before receiving |
| Leaked `HttpURLConnection` when `take()` or `connect()` throws | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`downloads_android/native/Run.kt:109-158`) — `asks.disconnect()` is skipped on error paths | Disconnect `asks` in a `finally` block on every non-redirect exit |
| `stop()` does not wake a retry `Thread.sleep`, stalling cancellation and job handover up to `limits.retry` | [background_downloader](https://github.com/781flyingdutchman/background_downloader/blob/main/CHANGELOG.md) | Yes (`downloads_android/native/Run.kt:38-41,69`) — `Thread.sleep(load.limits.retry)` ignores `stopped` | Wait on a condition/latch signaled by `stop()` |
| MediaStore `delete`/`query` throws `SecurityException` or `NullPointerException` when a public file was deleted externally or `public == null` | [Android 10 scoped storage](https://developer.android.com/about/versions/10/privacy/changes) | Yes (`downloads_android/native/Places.kt:85,99`) — unguarded `resolver.delete` and `Uri.parse(load.public)` | Guard `load.public == null` and wrap MediaStore `delete`/`query` in `runCatching` |
| API 26–28 public `finish()` leaks placeholder file if `renameTo` fails; `space()` ignores external app volume | [Android 10 scoped storage](https://developer.android.com/about/versions/10/privacy/changes) | Yes (`downloads_android/native/Places.kt:62,76-78`) | Delete created placeholder on rename failure; query `base(load.to)` usable space for `App`/`Private` |
| `Loads.read()` crashes on one corrupt entry; `plan()` calls `allPendingJobs` unguarded | [WorkManager b/149092520](https://issuetracker.google.com/issues/149092520) | Yes (`downloads_android/native/Loads.kt:190,210-241`) | Parse each saved entry in `runCatching`; guard `allPendingJobs` against binder failures |
| `LoadsService` crashes or loops `jobFinished(true)` if `news.show`/`news.done` throws; `Cancel` receiver skips `pending.finish()` on write error | [Android 14 UIDT jobs](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`downloads_android/native/LoadsService.kt:38-44,94-103`) | Guard notification calls in `runCatching`; call `pending.finish()` in `finally` |
| `FilesAnswer` leaks a `ScheduledExecutorService` per engine and calls disk/IPC `isGone` on main thread in `open()` | [Android StrictMode](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`downloads_android/native/FilesAnswer.kt:48,64-73`) | Move `loads.find`/`isGone` to `call.work`, launch activity on `call.main`, catch `SecurityException`, and shut down polling when `listening` stops |
| Progress notification integer overflow / out-of-range when `loaded > size` | [flutter_downloader](https://github.com/fluttercommunity/flutter_downloader/blob/master/CHANGELOG.md) | Yes (`downloads_android/native/News.kt:27`) | Clamp progress cleanly without `Long` overflow |
| User-initiated job permission / `POST_NOTIFICATIONS` / `IS_PENDING` / cross-host secret stripping | [Android 14](https://developer.android.com/about/versions/14/behavior-changes-14) | No (`AndroidManifest.xml`, `Places.kt:39`, `Run.kt:153`) — already handled | Keep as is |

## 2. audio

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `registerReceiver` for `ACTION_AUDIO_BECOMING_NOISY` without `RECEIVER_NOT_EXPORTED` on Android 14+ | [Android 14 runtime receivers](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`audio_android/native/Player.kt:381`) | Pass `Context.RECEIVER_NOT_EXPORTED` on API 33+ and guard `unregisterReceiver` in `runCatching` |
| `MediaPlayer` throws `IllegalStateException` on `currentPosition`, `duration`, `pause`, `start`, `seekTo` after mediaserver error | [just_audio](https://github.com/ryanheise/just_audio/blob/minor/just_audio/CHANGELOG.md) | Yes (`audio_android/native/Player.kt:101,129,155,245,281`) | Guard `MediaPlayer` calls against `IllegalStateException` and transition cleanly to `broken` |
| `startForeground` throws `SecurityException` or `ForegroundServiceStartNotAllowedException`; `news.notify` throws `RuntimeException` | [audio_service](https://github.com/ryanheise/audio_service/blob/minor/audio_service/CHANGELOG.md), [Android 14](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`audio_android/native/AudioService.kt:98-107`) — only `IllegalStateException` caught, `news.notify` unguarded | Catch `SecurityException` alongside `IllegalStateException` on `startForeground`; guard `news.notify` and `awake.release` |
| Non-seekable stream still advertises `ACTION_SEEK_TO` in `PlaybackState` | [Media3](https://developer.android.com/jetpack/androidx/releases/media3) | Yes (`audio_android/native/AudioService.kt:116`) | Include `ACTION_SEEK_TO` only when `item.source.jumps` |
| `WebSource` leaks non-range `flow` stream when `load()` exits or reaches EOF; reports `answered(false)` on timeout after `close()` | [just_audio](https://github.com/ryanheise/just_audio/blob/minor/just_audio/CHANGELOG.md) | Yes (`audio_android/native/WebSource.kt:129-158,204`) | Close `flow` in `finally` and on EOF; skip `answered(false)` when `closed` |
| Background auto-resume after transient focus loss triggers `ForegroundServiceStartNotAllowedException` | [audio_service](https://github.com/ryanheise/audio_service/blob/minor/audio_service/CHANGELOG.md) | No (`audio_android/native/Player.kt:372`) — pauses and waits for user | Keep as is |
| Bluetooth / headset buttons routed through `MediaSession` | [Media3](https://developer.android.com/jetpack/androidx/releases/media3) | No (`audio_android/native/AudioService.kt:40-53`) — `MediaSession` active with transport actions | Keep as is |

## 3. background

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `BroadcastReceiver` (`Moments`) runs disk I/O and IPC synchronously on main thread | [WorkManager](https://developer.android.com/jetpack/androidx/releases/work) | Yes (`background_android/native/JobsService.kt:48-50`) | Use `goAsync()` and run `Plans.of(context).look()` on the background executor with `pending?.finish()` in `finally` |
| `setExactAndAllowWhileIdle` throws `SecurityException` on TOCTOU revoke / OEM mismatch, aborting inexact fallback | [Android 14 exact alarms](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`background_android/native/Plans.kt:105-106`) | Catch `SecurityException` and fall back to `setAndAllowWhileIdle` |
| `AtomicFile` write skips `failWrite(out)` on `IOException` | [WorkManager](https://developer.android.com/jetpack/androidx/releases/work) | Yes (`background_android/native/Plans.kt:184-187`) | Call `file.failWrite(out)` on write error |
| `Plans.read()` crashes on one corrupt entry; `JobScheduler.schedule`/`getPendingJob` unguarded (100/150-job limit, `DeadSystemException`) | [WorkManager b/149092520](https://issuetracker.google.com/issues/149092520) | Yes (`background_android/native/Plans.kt:88,144,155,167-174`) | Parse each entry in `runCatching`; wrap `JobScheduler` calls and expedited fallback in `runCatching` |
| `UsageStatsManager` null on Android Go / managed profiles | [Android 12](https://developer.android.com/about/versions/12/behavior-changes-12) | Yes (`background_android/native/Plans.kt:114`) | Guard nullable `getSystemService(UsageStatsManager::class.java)` |
| `JobsService.onStopJob` leaves empty entry in `waiting`, and calls `Plans.of(this)` on main thread | [flutter_workmanager](https://github.com/fluttercommunity/flutter_workmanager/blob/main/workmanager_android/CHANGELOG.md) | Yes (`background_android/native/JobsService.kt:29-37`) | Clean up `waiting` on synchronous failure; avoid main-thread disk read when `Plans` is already loaded or check safely |
| `open_exact_settings()` crashes with `ActivityNotFoundException` on devices rejecting `package:` URI | [Android 12 exact alarms](https://developer.android.com/about/versions/12/behavior-changes-12) | Yes (`background_android/native/JobsAnswer.kt:33-38`) | Fall back to `Intent(ACTION_REQUEST_SCHEDULE_EXACT_ALARM)` without data URI and guard in `runCatching` |
| Reboot, app update, clock and timezone changes wipe alarms | [Android 14](https://developer.android.com/about/versions/14/behavior-changes-14) | No (`background_android/native/AndroidManifest.xml:9-16`) — all five broadcasts registered | Keep as is |

## 4. notices

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `JobParameters.dequeueWork()` / `completeWork()` throws `SecurityException` on Android 8–9 / stop race; null `intent.data` crashes receiver | [Android b/63622293](https://issuetracker.google.com/issues/63622293) | Yes (`notices_android/native/PressService.kt:23,46-52`) | Guard `dequeueWork`, `completeWork`, `jobs.enqueue`, and check `pathSegments.size >= 2` |
| Notification button job uses `setOverrideDeadline(0)` which can be deferred in Doze on Android 12+ | [Android 12 expedited jobs](https://developer.android.com/about/versions/12/behavior-changes-12) | Yes (`notices_android/native/PressService.kt:25`) | Try `setExpedited(true)` on API 31+ with fallback to `setOverrideDeadline(0)` |
| `News.keep()` skips `AtomicFile.failWrite(out)` on `IOException`; `News` init unguarded per entry | [flutter_local_notifications](https://github.com/MaikuB/flutter_local_notifications/blob/master/flutter_local_notifications/CHANGELOG.md) | Yes (`notices_android/native/News.kt:15,25-27`) | Call `failWrite(out)` on error; guard JSON entry loop |
| Lock-screen `publicVersion` without explicit `VISIBILITY_PRIVATE` can leak `secret` if channel defaults to public | [Notifee](https://notifee.app/react-native/docs/android/behaviour) | Yes (`notices_android/native/NoticesAnswer.kt:75-77`) | Set `Notification.VISIBILITY_PRIVATE` alongside `setPublicVersion` |
| `NotificationChannelGroup.isBlocked` (API 28+) ignored; `manager.notify`/`activeNotifications` unguarded against `SecurityException`/`DeadSystemException`; `take()` does IPC on engine thread | [Android 13 notifications](https://developer.android.com/about/versions/13/behavior-changes-13) | Yes (`notices_android/native/NoticesAnswer.kt:36,41,48,52`) | Check channel group `isBlocked` on API 28+, map `SecurityException` to `Error.Denied`, guard binder calls, move `take()` off engine thread |
| Empty implicit `Intent()` fallback in `opens()`; zero-size bitmap in `ownIcon()` | [Android 14 PendingIntent](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`notices_android/native/NoticesAnswer.kt:92,106`) | Omit content intent if launch intent is null; coerce icon size to `>= 1` |
| Missing `FLAG_IMMUTABLE` on `PendingIntent` (API 31+) | [Android 12](https://developer.android.com/about/versions/12/behavior-changes-12) | No (`notices_android/native/NoticesAnswer.kt:93,98`) — already uses `FLAG_IMMUTABLE` | Keep as is |

## 5. camera

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `CameraFiles.openFile` truncates on `"rw"`, wiping photos when a camera app reopens `"rw"` to write EXIF | [image_picker](https://github.com/flutter/packages/blob/main/packages/image_picker/image_picker_android/CHANGELOG.md) | Yes (`camera/native/CameraFiles.kt:94`) — `"rw"` includes `MODE_TRUNCATE` | Do not include `MODE_TRUNCATE` for `"rw"` (keep it for `"w"`, `"wt"`, `"rwt"`) |
| `PhotoShelf.commit()` fails permanently with `Error.Full` when OS cache cleaner already deleted an old file | [image_picker](https://github.com/flutter/packages/blob/main/packages/image_picker/image_picker_android/CHANGELOG.md) | Yes (`camera/native/CameraFiles.kt:61`) — `if (!old.delete())` fails when `!old.exists()` | Check `if (old.exists() && !old.delete())` |
| `CameraPreview` does not override `PhoneView.gone()`, risking leaked camera/hooks if removed without detach | [camera_android_camerax](https://github.com/flutter/packages/blob/main/packages/camera/camera_android_camerax/CHANGELOG.md) | Yes (`camera/native/CameraPreview.kt:125`) | Override `gone()` to cancel retries, unregister hooks, stop camera and worker |
| Failed `createCaptureSession`, `onConfigureFailed`, or `startRepeating` leaves `CameraDevice`, `Surface`, and `ImageReader` open | [react-native-vision-camera](https://github.com/mrousavy/react-native-vision-camera/blob/main/CHANGELOG.md) | Yes (`camera/native/CameraPreview.kt:700-718,766-768`) | Close camera resources on configure/repeating failure before reporting `State.Failed` |
| `updateTorchLocked` runs `startRepeating` Camera2 IPC while holding `stateLock` | [mobile_scanner](https://github.com/juliansteenbakker/mobile_scanner/blob/master/CHANGELOG.md) | Yes (`camera/native/CameraPreview.kt:814-817`) | Release `stateLock` before calling `startRepeating` |
| HEIC/HEIF photo saved with `.jpg` extension when unresized | [camera_android_camerax](https://github.com/flutter/packages/blob/main/packages/camera/camera_android_camerax/CHANGELOG.md) | Yes (`camera/native/CameraAnswer.kt:133-137`) | Map `image/heic` and `image/heif` extensions |
| `ImageReader` buffer exhaustion (`maxImages`) | [CameraX](https://developer.android.com/jetpack/androidx/releases/camera) | No (`camera/native/CameraPreview.kt:870-927`) — `acquireLatestImage` closed in `finally` | Keep as is |

## 6. widgets

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| Scene alarms are lost after device reboot or app update | [home_widget](https://github.com/ABausG/home_widget/blob/main/CHANGELOG.md), [Android 14](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`widgets_android/native/AndroidManifest.xml:9-15`) — `Turns` lacks `BOOT_COMPLETED` and `MY_PACKAGE_REPLACED` | Add `RECEIVE_BOOT_COMPLETED` and both actions to `Turns` |
| `AlarmManager.setExact()` throws `SecurityException` on TOCTOU permission revoke | [Android 14 exact alarms](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`widgets_android/native/Shelf.kt:252`) | Catch `SecurityException` and fall back to `setWindow` |
| `Shelf.put()` skips `AtomicFile.failWrite(out)` on `IOException` and leaks temp PNGs | [Glance](https://developer.android.com/jetpack/androidx/releases/glance) | Yes (`widgets_android/native/Shelf.kt:107-125`) | Call `failWrite(out)` and delete newly created PNGs on error |
| `Shelf.forgets()` does not cancel the scene alarm when the last widget is removed | [home_widget](https://github.com/ABausG/home_widget/blob/main/CHANGELOG.md) | Yes (`widgets_android/native/Shelf.kt:148-152`) | Call `waits()` after removing widget files |
| `PressService` `dequeueWork()`/`completeWork()` `SecurityException`, null `intent.data`, and non-expedited Doze delay | [Android b/63622293](https://issuetracker.google.com/issues/63622293) | Yes (`widgets_android/native/Widget.kt:99,121-128`) | Guard `dequeueWork`, `completeWork`, `enqueue`, check `pathSegments.size >= 2`, try `setExpedited(true)` on API 31+ |
| `kept()` crashes on corrupt JSON; `views()` downscales only 2×; `DrawService` leaks `busy = true` on error; `jobs.schedule` unguarded | [Glance](https://developer.android.com/jetpack/androidx/releases/glance) | Yes (`widgets_android/native/Shelf.kt:129-143,181,275`, `Widget.kt:65-80`) | Guard `kept()` in `runCatching`, compute power-of-2 `inSampleSize`, reset `busy` in `try/finally`, guard `jobs.schedule`, check `box()` mark split and non-implicit `opens()` |

## 7. http

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `connect()` `SocketTimeoutException` reported as `Error.Offline` instead of `Error.TimedOut` | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`http_android/native/Asks.kt:135-142`, `LinesAnswer.kt:67-71`) — caught as `IOException` | Catch `SocketTimeoutException` before `IOException` and report `Error.TimedOut` (keeping `serverAnswered(false)`) |
| `onCancel` calls `connection.disconnect()` on engine thread; `LinesAnswer.open` calls `URL(url).openConnection()` on engine thread | [Android StrictMode](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`http_android/native/Asks.kt:103-106`, `LinesAnswer.kt:25-31`) | Move `openConnection()` into `call.work` and run `disconnect()` off the engine thread |
| `LinesAnswer` leaks map entry in `all` when `open` fails; `Messages.add` appends after `end()` wakes `wait()` | [OkHttp SSE](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`http_android/native/LinesAnswer.kt:27,41,131`) | Remove `call.number` in `finally` when not opened (or on error); return early if `over != null` after `wait()` |
| `HttpAnswer` parses `charset=` case-sensitively, breaking `CHARSET=ISO-8859-1` | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`http_android/native/HttpAnswer.kt:190`) | Match `charset=` case-insensitively |
| `PicturesAnswer` crashes if OS deletes `old` before `sameBytes()` or fails `renameTo` on same-ms concurrent fetch of same URL; `ENOSPC` reported as connection drop | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`http_android/native/PicturesAnswer.kt:49,52,56`, `Asks.kt:83`) | Guard `sameBytes` and `old.isFile`, use unique sequence suffix for temp target name, map `ENOSPC` to `Error.Full` |
| `LinesAnswer` `Content-Type` prefix match accepts `text/event-stream-other` | [WHATWG SSE](https://html.spec.whatwg.org/multipage/server-sent-events.html) | Yes (`http_android/native/LinesAnswer.kt:77`) | Compare media type before `;` case-insensitively |
| `HttpURLConnection` transparent GZIP bomb or cross-host cookie/header leak | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | No (`http_android/native/Asks.kt:238-252`, `Cookies.kt`) — bounded `copyBody` and same-server redirect check | Keep as is |

## 8. sockets

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `SNIHostName(target.host)` throws uncaught `IllegalArgumentException` on trailing dot or bad DNS labels | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`sockets_android/native/SocketsAnswer.kt:129,375`) | Reject empty/trailing-dot/invalid DNS labels in `parseWssUrl` and guard `SNIHostName` |
| Pings keep queuing into `controlOut` unbounded while reading is paused for backpressure | [OkHttp WebSocket](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`sockets_android/native/SocketsAnswer.kt:780-783`) | Skip sending new pings while paused or if a ping is already queued |
| `cancel()` before `Selector.open()` still runs blocking DNS lookup | [OkHttp](https://square.github.io/okhttp/changelogs/changelog/) | Yes (`sockets_android/native/SocketsAnswer.kt:355-360`) | Check `cancelled` right after `selectorRef = selector` and before `addresses()`/`connectTcp()` |
| `addresses()` does not catch `SecurityException` (missing/revoked network permission) | [Android 14](https://developer.android.com/about/versions/14/behavior-changes-14) | Yes (`sockets_android/native/SocketsAnswer.kt:457-462`) | Catch `SecurityException` and throw `Broken(Error.Denied)` |
| `FrameDecoder` rejects oversized frames, masked server frames, invalid UTF-8 and bad close codes | [RFC 6455](https://datatracker.ietf.org/doc/html/rfc6455) | No (`sockets_android/native/Frames.kt`) — already strict and fuzzed | Keep as is |

## 9. pick

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `Os.poll()` throws `ErrnoException(EINTR)` when interrupted by a signal, failing valid file reads | [Android Bionic / Linux poll](https://developer.android.com/reference/android/system/Os#poll(android.system.StructPollfd[],%20int)) | Yes (`pick_android/native/Copy.kt:142`) | Loop on `ErrnoException` with `errno == OsConstants.EINTR`, map other `ErrnoException` to `IOException` |
| `ACTION_PICK_IMAGES` has no handler on Android Go / stripped ROMs (API 33+) | [image_picker](https://github.com/flutter/packages/blob/main/packages/image_picker/image_picker_android/CHANGELOG.md) | Yes (`pick_android/native/PickAnswer.kt:46-50`) | Check `resolveActivity(packageManager) != null` and fall back to `ACTION_OPEN_DOCUMENT` |
| Third-party `DocumentsProvider` returns `null` or `; charset=...` from `getType()`, or throws on `DISPLAY_NAME` query | [file_picker](https://github.com/miguelpruivo/flutter_file_picker/blob/master/CHANGELOG.md) | Yes (`pick_android/native/Copy.kt:116-127`) | Strip `; params` from MIME type; catch provider query exceptions (except cancellation) and fall back to display name / extension when `getType()` is absent |
| Empty `ClipData` alongside non-null `data.data` rejected as `"Choose at most N"` | [image_picker](https://github.com/flutter/packages/blob/main/packages/image_picker/image_picker_android/CHANGELOG.md) | Yes (`pick_android/native/PickAnswer.kt:77-80`) | Use `clip` only when `clip.itemCount > 0` |
| Cache eviction `deleteRecursively` when OS cleared `cacheDir` | [file_picker](https://github.com/miguelpruivo/flutter_file_picker/blob/master/CHANGELOG.md) | No (`pick_android/native/Copy.kt:48-55`) — `deleteRecursively()` returns `true` if gone; add `kept.isNotEmpty()` guard | Guard loop with `kept.isNotEmpty()` |

## 10. place

| Known problem | Reference | In ours? | Plan |
|---|---|---|---|
| `call.onCancel` never registered; cancelling `Location.here()` leaks active `LocationListener` and battery until `wait` expires | [geolocator](https://github.com/Baseflow/flutter-geolocator/blob/main/geolocator_android/CHANGELOG.md) | Yes (`place_android/native/LocationAnswer.kt:24-60`) | Register `call.onCancel` to cancel the pending fix and `CancellationSignal` immediately |
| `Geocoder.getFromLocation()` deprecated on API 33+, blocks without timeout, and runs even after cancel | [Android 13 Geocoder](https://developer.android.com/about/versions/13/behavior-changes-13), [geolocator](https://github.com/Baseflow/flutter-geolocator/blob/main/geolocator_android/CHANGELOG.md) | Yes (`place_android/native/LocationAnswer.kt:63-69`) | Use async `GeocodeListener` on API 33+ bounded by remaining `wait` (and cancellation); skip geocoding if cancelled |
| Emulators / devices without GMS have no enabled `NETWORK_PROVIDER` and fail or miss cached `PASSIVE_PROVIDER` / `GPS_PROVIDER` fixes | [geolocator](https://github.com/Baseflow/flutter-geolocator/blob/main/geolocator_android/CHANGELOG.md), [Android 12 location](https://developer.android.com/about/versions/12/behavior-changes-12) | Yes (`place_android/native/LocationAnswer.kt:27,54`) | Check `isProviderEnabled` safely, include `PASSIVE_PROVIDER` for cached fix, allow `GPS_PROVIDER` fallback when available (catching per-provider `SecurityException`), and use `getCurrentLocation` on API 30+ |
| Negative or zero `elapsedRealtimeNanos` treated as fresh (`age < old`) | [geolocator](https://github.com/Baseflow/flutter-geolocator/blob/main/geolocator_android/CHANGELOG.md) | Yes (`place_android/native/LocationAnswer.kt:31-32`) | Require `elapsedRealtimeNanos > 0` and `age in 0 until old` |

## Deferred to later

Items from this audit that need a new feature, API change, or owner decision are noted in [later.md](later.md).
