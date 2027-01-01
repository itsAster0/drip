# Using the clipboard, network, battery, other apps and files

See [drip guide camera](camera.md) for the live camera preview, QR/barcode scanning, torch and taking photos.

## Copying text and opening other apps

Read only on a tap. Android 12 and later can tell the user. On Android 13 and later the phone shows “Copied” and hides a secret preview.
```
use apps
use clipboard
use share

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

`Apps.browser("https://in.example")`, `Apps.mail("hi@in.example", "Hello", "Meet me")` and `Apps.dial("5550100")` also leave the next step to the user. `Share.send_file("report.txt", "text/plain", text)` shares a text as a file, and `Share.send_image(name, type, file)` shares a file a plugin made; set `settings share { bytes: 50 MB }` to change the file limit. With `settings share { types: "text/plain, image/*" }` in `app.drip`, `on Share.received { it => }` hears what another app shares; `it.files` items have the same shape as `pick.Chosen`. Received files stay in this run's cache, oldest leaving first, so upload or show one before the app ends.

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
Each choice has a name, MIME type (`mime`), size and a `private Image`. Change limits in `app.drip` (`settings pick { bytes: 50 MB  photos: 20 }`) or per call with `Pick.file(["application/pdf"], limits: pick.Limits { timeout: 1m })`. See [phone.md](../phone.md) and `drip guide uploads`.

## Sensors

```
use sensors

screen Level() {
  state roll = 0.0
  on Sensors.roll { r => roll = r }
  text("Roll {roll}")
}
```

To move something with the phone, let it follow the number, without a script: `box(move_x: Sensors.roll.follow([-20: -12, 20: 12])) { text("Card") }`.

Check hardware with `Sensors.has(.Tilt)`. How far its top is up is `pitch`. Also `light`, `near`, `pressure`, `shaken`, `heading`, `steps`, `Sensors.allow_steps()` and `Sensors.total_steps()`. Change gaps and thresholds in `app.drip` (`settings sensors { strength: 15  heading_gap: 100ms }`). See [sensors.md](../sensors.md).

## Notices

`Notices.show(notice)` shows a notice, and a job does it at a moment. Loudness is `.Quiet`, `.Silent`, `.Normal` or `.Urgent`. See [phone.md](../phone.md#notifications).
