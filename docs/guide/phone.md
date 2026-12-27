# Using the camera, clipboard, network, other apps and files

## Scanning a code

```
use camera
use http
needs Http("bus.example.com")

screen Scanner() needs Camera.scan {
  state found = ""

  button("Scan") {
    let code = Camera.scan() else err {
      found = err.message
      return
    }
    found = code
  }
  text(found)
}

view ScanButton() {
  if has Camera.scan { button("Scan a code") { go(Scanner()) } }
}
```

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
  state preview: Image? = nil
  button("Choose") {
    let choice = Pick.photo() else err { return }
    if let photo = choice { preview = photo.image }
  }
  if let photo = preview { image(photo, about: "Chosen photo") }
}
```

Closing the picker gives `nil` for one photo or `Pick.file(["application/pdf"])`, and an empty list for `Pick.photos(4)`.
Each choice has a name, MIME type (`mime`), size in bytes and a temporary `Image`. See [phone.md](../phone.md).
