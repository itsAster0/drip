# Sound that goes on without the app

For a short cue, such as a tick, see [drip guide extend](extend.md).

```
use audio
use pick

screen Lesson() {
  state elapsed = 0s
  on Audio.changed { it => elapsed = it.at }
  text("{floor(elapsed / 1s)} s")
  button("Choose") {
    let chosen = Pick.file(["audio/*"]) else { return }
    if let it = chosen { Audio.file(it.image, title: it.name) else { return } }
  }
  button("Pause") { Audio.pause() else { return } }
}
```

With `needs AudioWeb("talk.example")`, `AudioWeb.play("/one.ogg", title: "One")` and `AudioWeb.append("/two.ogg")` do the same for the web. It loads while
it plays, and waits up to half a minute by default (`audio.patience`) for a network that went away.

It goes on when the user leaves the app, with buttons in a notification and on the lock screen. `Audio.append` adds what comes next.
Also `resume`, `seek(30s)`, `speed(1.5)`, `stop` and `Audio.now()`, which says where it is after coming back. Another app's sound, a call or
headphones that come out pause it, unless `audio.Playback { duck: true }` lowers the sound for another app's short sound instead. Change defaults in `app.drip` (`settings audio { queue: 20  paused: 10m }`), or per start with `Audio.file(it.image, how: audio.Playback { queue: 5 })` and `AudioWeb.play("/one.ogg", stream: audio.Stream { patience: 1m })`. In a test, `audio.lasts(1m)` and `Clock.move(1m)` go to the next one. See [sound.md](../sound.md#one-player).
