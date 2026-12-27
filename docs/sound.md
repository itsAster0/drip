# Sound (proposal)

Package `sounds` and `audio` separately, only where used. A quiz, checkout and puzzle game need a quick cue.
A language course, museum guide and podcast player all need file and web playback,
transport controls and progress. Leave scoring, checkout rules and episode queues to apps.
Recording needs a microphone grant and its own lifetime. Give it a later plugin.

## First release

A single player would delay taps. A scoped player like [sockets](sockets.md) would
stop a lesson on leaving its page. Use a pool for cues and one app player for media.

```
use sounds
Sounds.play("tick")                    // play(name: text), like Feel.select()
check(calls(Sounds.play) == 1)         // test answer Sounds does nothing

use audio
needs AudioWeb("talk.example")
Audio.file(chosen.image)              // file(source: private Image) -> nil!
AudioWeb.play("/intro.mp3")           // play(url: text) -> nil!
Audio.pause()
Audio.seek(30s)                        // seek(at: duration)
Audio.resume()
Audio.stop()                          // all four return nil!
let current = Audio.now()             // -> Position
on Audio.changed { p => elapsed = p.at }
```

`audio.Position { at: duration, length: duration?, state: State }` has states
`.Idle`, `.Playing`, `.Paused`, `.Ended` and `.Failed`. Send each transition and
the newest position once a second while playing and watched. Read now on return.
Tests use a fake player and Clock, or `answer(Audio.file, fail(.Denied))`
and `happen(Audio.changed, audio.Position { at: 3s, length: 1m, state: .Paused })`.

## Android 8–16

- Preload up to 12 named PCM WAVs (≤250 ms each, mono 44.1 kHz, 16 bits)
  with SoundPool and AudioAttributes.USAGE_ASSISTANCE_SONIFICATION. Four voices.
  Drop cold, unknown or excess cues. Never queue one or take audio focus.
  Like [feel](guide/extend.md), require a focused window. Skip silent, vibrate,
  disabled sound effects and call modes. Stop voices on hiding or route loss.
- Media follows media volume even in silent mode. Use MediaPlayer.prepareAsync
  and USAGE_MEDIA. Use setWakeMode with WAKE_LOCK while playing. Request AudioFocusRequest gain before play, pause even for
  ducking, on a call interrupting focus or ACTION_AUDIO_BECOMING_NOISY.
  Abandon focus on pause or stop. Require explicit resume. No phone permission.
  Android 12+ can also fade or mute playback [on interruptions](https://developer.android.com/media/optimize/audio-focus).
- Start a non-exported Service from a visible user action. Call startForeground
  within five seconds with a NotificationChannel, Notification.MediaStyle and
  MediaSession token. Show the app name only. Publish PlaybackState with position, speed and actions.
  Notification and lock screen use the same callbacks as Drip. On 13+ the
  [system picks buttons from state](https://developer.android.com/media/implement/surfaces/mobile). Media session notifications are exempt from POST_NOTIFICATIONS.
- Declare FOREGROUND_SERVICE from 9, mediaPlayback type from 10 and
  [FOREGROUND_SERVICE_MEDIA_PLAYBACK](https://developer.android.com/develop/background-work/services/fgs/service-types) from 14. Respect 12+ background start limits.
  On 15–16 focus needs the top app or foreground service. Never start at boot.
- The service owns playback across page exit, screen off and script updates.
  Detach old events, reattach via now, never replay a start. Cancel pending
  preparation on call cancellation. Serialize commands, reject a second start
  with `.Full` until stop. Release on stop, end, failure or five minutes paused.
  Keep final status in memory. No process restart or history.

## Inputs and cost

[Native](native.md) already has tells, Tries, events, manifests and Pick.file's
private Image. Add plugin asset declarations for everyone, checked by the build
and [release list](release.md). Store WAVs uncompressed for AssetManager.openFd.
Use a read-only descriptor for picked files (256 MB max). Accept standalone MP3
only. `AudioWeb(host: text)` alone needs INTERNET. Check HTTPS against call.hosts
again, reject redirects, credentials and playlists. Fetch via HttpsURLConnection
without cookies or cache into bounded RAM (16 MB or remaining budget, whichever
is less, 60 s deadline). Feed MediaDataSource, never a URL, to the decoder.
No uploads, logs or saved copies. Full download delays start but saves radio
wakeups during play. Defer adaptive HLS/DASH and retries (Media3 might add
300–800 kB compressed). No new library. Report focus or host refusal as `.Denied`,
preflight offline as `.Offline`, deadline as `.TimedOut`, bad input or playback
start as `.Failed(message)`. A later decoder fault sends the failed state.

## Commits in order

1. Asset declarations and cues. Test missing assets, silent mode and call counts.
2. File player and service. Test seek, focus loss, lock controls and script swap.
3. Web input. Test redirects, huge and stalled replies with fakes and cancellation.
4. Compare release APKs with each plugin absent and present. Expect zero absent,
   3–6 kB for cues plus WAVs and 18–35 kB for audio against [camera's 64 KiB](camera.md).
   Emulate lifecycle and failed decodes. Only phones settle latency, route changes,
   call behaviour and screen-off battery drain from sustained decoding.
