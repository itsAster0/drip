# Using the clipboard, network, battery, sound, other apps and files

See [drip guide camera](camera.md) for the live camera preview, QR/barcode scanning, torch and taking photos.

## Copying text and opening other apps

Read only on a tap. Android 12 and later can tell the user. On Android 13 and later the phone shows “Copied” and hides a secret preview.
```
use apps
use clipboard

screen Code() {
  state note = ""
  button("Copy") {
    let tell = Clipboard.copy("123", secret: true) else { return }
    if tell { note = "Copied" }
  }
  button("Paste") {
    let words = Clipboard.read() else { return }
    note = words ?? ""
  }
  button("Map") { Apps.map("City Hall") else { return } }
  text(note)
}
```

`Apps.browser("https://in.example")`, `Apps.mail("hi@in.example", "Hello", "Meet me")` and `Apps.dial("5550100")` also leave the next step to the user.

## Network and battery

```
use battery
use network

screen Status() {
  if network.offline() { text("No connection") }
  if battery.now().saving { text("Saving power") }
}
```

`network.now().metered` warns of possible cost. Even online, try the request and handle `.Offline` without asking first.

## Choosing a photo

```
use pick

screen Album() {
  state preview: private Image? = nil
  button("Choose") {
    let choice = Pick.photo() else err { return }
    if let photo = choice { preview = photo.image }
  }
  if let photo = preview { image(photo, about: "Chosen photo") }
}
```

Closing the picker gives `nil` for one photo or `Pick.file(["application/pdf"])`, and an empty list for `Pick.photos(4)`.
Each choice has a name, MIME type (`mime`), size and a `private Image`. See [phone.md](../phone.md) and `drip guide uploads`.

## Longer sound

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

With `needs AudioWeb("talk.example")`, `AudioWeb.play("/one.ogg", title: "One")` and `AudioWeb.append("/two.ogg")` do the same for the web. It loads
while it plays, and waits up to half a minute for a network that went away.

It goes on when the user leaves the app, with buttons in a notification and on the lock screen. `Audio.append` adds what comes next.
Also `resume`, `seek(30s)`, `speed(1.5)`, `stop` and `Audio.now()`, which says where it is after coming back. Another app's sound, a call or
headphones that come out pause it. In a test, `audio.lasts(1m)` and `Clock.move(1m)` go to the next one. See [sound.md](../sound.md#one-player).

## Sensors

```
use sensors

screen Level() {
  state roll = 0.0
  on Sensors.tilt { t => roll = t.roll }
  text("Roll {roll}")
}
```

Check hardware with `Sensors.has(.Tilt)`. Also `light`, `near`, `pressure`, `shaken`, `heading`, `steps`, `Sensors.allow_steps()` and `Sensors.total_steps()`. See [sensors.md](../sensors.md).
