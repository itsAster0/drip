# Plugins and the phone

The language itself brings only `App`, `Clock`, `Random`, `Permission`, `Reason`, `Log`, `Bugs`, `Replay` and `Updates`. `Http`, `Camera` and the rest are effects from plugins.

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
  if has Camera.scan {
    button("Scan a code") { go(Scanner()) }
  } else {
    text("This phone can't scan")
  }
}
```

- An app's plugins live in `plugins/` at the top of the app, such as `plugins/http.drip` or `plugins/json.drip`. `use json` gives `json.decode` and `json.encode` (`let items: [Item] = json.decode(body) else fail`).
- `drip plugin` lists the plugins shipped with Drip and what this app has. `drip plugin add http` copies a plugin, its native part and what it uses, and says which hosts, permissions and APK rebuild the app needs.
- `drip plugin status` shows whether each plugin matches this Drip, is older, or was changed by the app, using `drip.plugins` at the app root. `drip plugin sync` previews updates (`--try` only previews, `--yes` applies clean updates) and never overwrites app edits unasked. See [plugins.md](../plugins.md).
- With the sample `html` plugin, use `page.rows("#marks")` for a selector or `page.rows_of(table)` for a part from `page.all("table")`.
  `page.fields("id")` lists values in order, including empty ones, skipping disabled inputs, unchecked boxes and radios, buttons and files. `page.field("id")` gives the first nonempty value, `""` if all are empty, or `nil` if none qualify.
- `needs Http("bus.example.com")` says what the file may use. Anything else is refused. It takes only the host, also as `"*.example.com"`.
  `Http.get("/stops")` goes to the only one, and with several each call has the whole address, with `https://`.
- A feature that an engine may lack needs `needs` on its screen or `if has`. Without one, the build fails. `if has maps.map` asks for a native view.
- The first use asks the user for permission, and a no is the error `.Denied`. A plugin with `answer Reason` can show [a screen before that](../design.md#asking-the-user), and `Permission.ask(Camera.scan)` asks early.
- An effect starts with a capital, because it may pause: use it in events, never while drawing.
- The plugin that does the work of an effect says `answer Http`, and comes with `use http`. A plugin in `plugins/` that nothing uses isn't in the app. When there are two, `app.drip` picks one: `answer Http with http_android`.
- `drip release app.drip AndroidManifest.xml` makes an update, or says why the store is needed. A native half in `plugins/camera/native`
  says what it needs in `plugins/camera/plugin.drip`. The block `android` there has a line for each permission, such as
  `permission: "android.permission.CAMERA" for Camera.scan`.
- `targets android-arm64, android-x86` in `app.drip` lists what the app is built for, and `drip build app.drip out/app --target android-x86` builds for one. Without them it's for both. `android-arm32` is for old phones.

- Work without a screen is a `job` of the plugin `background`: `job Sync(every: 6h, network: true) { }`, `job Digest(at: 8h) { }`, or `Jobs.plan(Remind.name, at: time)` for once. Times are approximate except with `Jobs.plan_exactly`.
- What has to reach the server, also after days without a signal, waits in a `saved` of the plugin `outbox`: `notes.add(value, SendNotes.name) else undo`, and in that job `notes.send { it => put(it) else fail } else fail`. See [arrive.md](../arrive.md).
- A notification is `Notices.show(news)` with a `Notice` of the plugin `notices`, and one at a moment is a job that shows it. [phone.md](../phone.md) has both.
- `use links.to(Course) as course_link` writes and reads links to a screen: `course_link.write(id)`, and `course_link.read(link)` in `on Links.opened`.
- `Downloads.start("/notes.pdf", id, "Notes")` of the plugin `downloads` goes on while the app is closed. Any view can show `downloads.progress()` and `downloads.get(id)`.
- `network.now().metered` warns of possible cost. Even online, try the request and handle `.Offline` without asking first.
- Read the clipboard only on a tap. Android 12 and later can tell the user. On Android 13 and later the phone shows “Copied” and hides a secret preview.
```
use apps
use clipboard
use battery
use network

screen Code() {
  state note = ""
  if network.offline() { text("No connection") }
  if battery.now().saving { text("Saving power") }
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

`drip guide extend` says what a plugin can add, and how to write one.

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
