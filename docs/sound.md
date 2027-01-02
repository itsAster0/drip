# Sound

Package `sounds` and `audio` independently, only where used. A quiz, checkout
and puzzle game need instant cues. A language course, museum guide and podcast
player need files, web audio, controls, titles and progress. Courses, recorded
talks and audiobooks need speed and continuous play. Apps choose scores, chapters
and order. Recording needs its own microphone grant and lifetime in a later plugin.

## Short cues (built)

`use sounds` gives `Sounds.play("tick")`, a tell like Feel.select(). Test with
`check(calls(Sounds.play) == 1)` and an empty test answer. Use device volume.
Leave out per-cue volume until several kinds of apps need separate mixes.
A single media player would delay taps. Preload with SoundPool, four voices by default (`sounds.voices`),
AudioAttributes.USAGE_ASSISTANCE_SONIFICATION. Drop excess cues. A cue that is
still loading plays within 250 ms of its tap by default (`sounds.late`) or not at all.
Require window focus. Skip silent, vibrate, disabled sound effects and call
modes. Take no audio focus. Stop voices on hiding or headphone removal.

Put files directly in `sounds/`. Use unique names without the extension in scripts.
The build checks literal names and includes them in the [release list](release.md).
Guard an optional cue with `if has sound "tick" { Sounds.play("tick") }`.
The APK stores cues uncompressed for AssetManager.openFd. Use formats Android
can read and SoundPool can play, including Ogg, MP3 and WAV. No downloads.

The build allows up to 12 files, 512 KB each and 3 MB total. Before loading,
Android checks file count (`sounds.files`, 12), encoded sizes (`sounds.each` 512 KB, `sounds.encoded` 3 MB),
duration (`sounds.length`, 3 s), sample rate (`sounds.rate`, 384,000 Hz), channels (`sounds.channels`, 32)
and decoded PCM (under 1 MB per sample to avoid SoundPool truncation, up to 4 MB total via `sounds.decoded`).
All defaults live in `plugins/sounds.drip`, sent once when the app becomes active, and change in `app.drip`:

```
settings sounds { voices: 8  decoded: 8 MB }
```

## One player

```
use audio
needs AudioWeb("talk.example")
Audio.file(chosen.image, title: "Arrival")
AudioWeb.play("/one.ogg", title: "One", by: "Lee")
AudioWeb.append("/two.ogg")
Audio.append(chosen.image)
Audio.pause()
Audio.seek(30s)
Audio.speed(1.5)
Audio.resume()
Audio.stop()
let current = Audio.now()
on Audio.changed { p => elapsed = p.at }
```

What a script can count on:

- `Audio.file` and `AudioWeb.play` end when the first sound plays. A phone call or an app that isn't open gives `.Denied`.
- A new start begins with speed 1. The speed stays for all that were appended.
- Commands fail with a text when nothing plays. `stop` never does.
- `seek` stays between 0 and the end. A web server without ranges refuses it.
- After five minutes paused by default (`audio.paused`) the player lets go of everything and is `.Idle`. The phone counts them while it's awake.
- A file is opened when it's given, so it plays at its turn also when the cache has lost it since.
- A swipe that takes the app away ends what is paused. What plays goes on.
- **When the network goes away**, what is loaded plays on: up to three blocks by default (`audio.ahead`, at `audio.block` = 128 KB each, or 24 seconds of 128 kbit/s). Then it's `.Loading` (after `audio.stall`, 500 ms by default). When the
  network is back within half a minute by default (`audio.patience`), it goes on at the same place by itself. After that it's `.Failed`, with the place in `at`, and the list is
  gone. So a script can start again and `seek` there. While it's paused, `patience` doesn't run.
- One appended from the web is asked for at its turn, so a wrong address shows only then, as `.Failed`.
- In a test, `audio.lasts(1m)` says how long each one is, and `Clock.move` goes on to the next.
- Starts and appends take an optional `artwork: private Image? = nil`. It is decoded with encoded-byte, pixel and side bounds (512 units a side), and put on `MediaMetadata` as `METADATA_KEY_ALBUM_ART`, `METADATA_KEY_ART` and `METADATA_KEY_ART_URI`, and as the notification's large icon. An unreadable or oversized picture is left out without failing playback.
- By default another app's transient ducking focus pauses playback, as a call does. With `duck: true` in `audio.Playback` (or `settings audio { duck: true }`), playback stays on at volume 0.2 while another app's short sound has focus and returns to 1.0 on `AUDIOFOCUS_GAIN`; a call or longer focus loss still pauses.
- With `keep: true` in `audio.Playback` (or `settings audio { keep: true }`), the current local file, title, byline, artwork path and playback settings are saved privately so a headset or Bluetooth `MEDIA_BUTTON` receiver can restore playback after Android ends the process, when the file is still there. Web addresses are never saved, and `stop` or a failed track clears what was saved. The default is off, so nothing is kept unless asked.
- Change the defaults in `plugins/audio.drip` with `settings audio { ... }` in `app.drip`, or override one start with `how: audio.Playback { ... }` and `stream: audio.Stream { ... }`:

```
Audio.file(chosen.image, title: "Arrival", how: audio.Playback { queue: 5, duck: true, keep: true })
AudioWeb.play("/one.ogg", stream: audio.Stream { patience: 1m })
```

Like Http(host: text) and Sockets(wss: text), AudioWeb(host: text) requires
url: text first on every ordinary call, so file and controls need a second effect.
File inputs take private Image from Pick.file. Starts and appends take optional
title and by (text, empty by default, up to 128 characters each by default via `audio.letters`). Commands return nil!
and now returns `Position { at: duration, length: duration?, speed: num, index: int, state: State }`.
Send .Idle, .Loading, .Playing, .Paused, .Ended or .Failed on change and one
position per second by default (`audio.tick`) while playing and watched. Test answers use a fake clock
and queue. Try `answer(Audio.file, fail(.Denied))` or
`happen(Audio.changed, audio.Position { at: 3s, length: nil, speed: 1.5, index: 0, state: .Paused })`.

Leaving can end Engine without a job (AppEngine.leave). Playback cannot rely on a script to handle .Ended.
Keep one ordered list in the service. Append up to 100 successors by default (`audio.queue`) individually so each URL passes needs. Reject overflow
with .Full. Advance natively and emit .Ended only at the end. Start always
replaces playback and clears the list after validation, even when full. Ignore
old callbacks. Stop clears all. Page exit, screen off and script updates leave
playback alone. Cancel pending preparation if the initiating call is cancelled.
 Detach old listeners and read now on return. Never replay a start.

## Android 8–16
- Start a non-exported Service from visible UI. Within five seconds call
  startForeground with NotificationChannel, Notification.MediaStyle and MediaSession.
  Publish title and by or the app name via MediaMetadata on notification and lock
  screen. Bounded artwork goes into METADATA_KEY_ALBUM_ART, METADATA_KEY_ART and
  METADATA_KEY_ART_URI, and the notification's large icon. Share callbacks with Drip.
  Publish PlaybackState with position and actual rate (zero paused). On 13+
  [state drives buttons](https://developer.android.com/media/implement/surfaces/mobile).
  Media session notifications are exempt from POST_NOTIFICATIONS.
- Declare FOREGROUND_SERVICE from 9, mediaPlayback type from 10 and
  [FOREGROUND_SERVICE_MEDIA_PLAYBACK](https://developer.android.com/develop/background-work/services/fgs/service-types) from 14. Respect 12+ background start limits.
  On 15–16 focus needs the top app or foreground service. Never start at boot.
- Use MediaPlayer.prepareAsync, PlaybackParams (0.5–2× by default via `audio.slowest` and `audio.fastest` in percent, defer while paused)
  and one wake lock while it plays or loads, because setWakeMode lets go between two files. USAGE_MEDIA follows media volume
  even in silent mode. Request AudioFocusRequest gain before playing. Pause on
  [focus loss](https://developer.android.com/media/optimize/audio-focus) by default, or
  lower the volume to 0.2 for transient ducking when `duck: true`, and on calls
  and ACTION_AUDIO_BECOMING_NOISY. Abandon focus on pause or stop. Explicit resume
  only. Release on stop, end, failure or after `audio.paused` (five minutes by
  default). With `keep: true`, save only a local file, its public metadata and
  playback settings, cleared by stop or failure, for a MEDIA_BUTTON receiver to
  restore after process death when the file is there; never save web addresses,
  cookies or logs.
- Give the decoder a picked file descriptor or MediaDataSource. Allow [platform formats](https://developer.android.com/media/platform/supported-formats)
  including MP3, AAC, Ogg Vorbis/Opus, FLAC and PCM WAV across 8–16. xHE-AAC
  starts at 9. Other codecs and seek accuracy vary. Defer adaptive HLS/DASH
  (Media3 might add 300–800 kB compressed). No new library.

## Web input

Only AudioWeb needs INTERNET. Recheck HTTPS with call.hosts. No redirects,
credentials, cookies, uploads, cache or playlists. Keep only the checked URL
in memory (4 KiB max). Never hand it to MediaPlayer. Block readAt off the UI
thread using HttpsURLConnection with identity encoding and 128 KB byte ranges by default (`audio.block`).
Verify 206 Content-Range, length and any strong ETag (If-Range). Reuse connections.
Fail on changed content or a 200 after a 206. Start decoding with the first block.
Keep up to `audio.ahead` blocks ahead (three by default, plus the current block). Seek cancels stale reads. On initial 200
stream sequentially through about four blocks, one of them behind, report unknown size,
reject seeks and fail if the decoder requires random access.
No total size limit. Disconnect on cancellation. A stream without ranges stays connected while paused, because
it can't be asked for again, and ends after `audio.paused` (five minutes by default). At 32 kbit/s a block lasts 32 s, so 30 s idle would cut it off. Denial gives
.Denied, offline before sending .Offline, timeout .TimedOut, bad input .Failed(message).
Later faults stop the list and publish .Failed. No answer, a broken connection, 408, 429 and 5xx are tried again (`audio.connect` 15 s, `audio.wait` 30 s, `audio.later` 10 s, `audio.retry` 500 ms up to `audio.max_retry` 4 s, `audio.idle_retry` 10 s while buffered) until the decoder has waited `audio.patience` (30 s by default). [Native](native.md) already has
Tries, events, services and files. Use [listener counts](sensors.md) for progress.

## Commits and checks
1. Assets and cues. Test missing names, release checks, limits and silent mode.
2. [Sensors and listener counts](sensors.md). Test shared listeners and cleanup.
3. File playback. Emulate focus, speed, seek, replacement, lock controls, queue advance and script swap.
4. Web playback. Fake ranges, no ranges, redirects, stalls and cancellation.
5. Renderer tilt last. Compare release APKs at each step. Expect zero absent,
   3–6 kB plus clips and 18–35 kB for audio against [camera's 64 KiB](camera.md).
   Measured: audio adds 19 kB to the release of the demo (37 kB of classes before
   compression), the same with and without AudioWeb, and nothing to the engine's library.
   Only phones settle latency, calls, routing and radio and decoder drain.
