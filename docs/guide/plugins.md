# Plugins and the phone

The language itself brings only `App`, `Clock`, `Random`, `Permission`, `Reason`, `Log`, `Bugs`, `Replay` and `Updates`. `Http`, `Camera` and the rest are effects from plugins.

- An app's plugins live in `plugins/` at the top of the app, such as `plugins/http.drip` or `plugins/json.drip`. `use json` gives `json.decode` and `json.encode` (`let items: [Item] = json.decode(body) else fail`).
- `drip plugin` lists the plugins shipped with Drip and what this app has. `drip plugin add http` copies a plugin, its native part and what it uses, and says which hosts, permissions and APK rebuild the app needs.
- `drip plugin status` shows whether each plugin matches this Drip, is older, or was changed by the app, using `drip.plugins` at the app root. `drip plugin sync` previews updates (`--try` only previews, `--yes` applies clean updates) and never overwrites app edits unasked. See [plugins.md](../plugins.md).
- With the sample `html` plugin, use `page.rows("#marks")` for a selector or `page.rows_of(table)` for a part from `page.all("table")`.
  `page.fields("id")` lists values in order, including empty ones, skipping disabled inputs, unchecked boxes and radios, buttons and files. `page.field("id")` gives the first nonempty value, `""` if all are empty, or `nil` if none qualify.
- `needs Http("bus.example.com")` says what the file may use. Anything else is refused. It takes only the host, also as `"*.example.com"`.
  `Http.get("/stops")` goes to the only one, and with several each call has the whole address, with `https://`.
- A feature that an engine may lack needs `needs` on its screen or `if has`. Without one, the build fails. `if has maps.map` asks for a native view.
- The first use asks the user for permission, and a no is the error `.Denied`. A plugin with `answer Reason` can show [a screen before that](../design.md#asking-the-user), and `Permission.ask(Camera.allow)` asks early.
- A plugin can add optional inputs at the end of a call. Their defaults must do what the old plugin did. Use a literal, `nil`, an empty list or map, a case without values or a setting that gives one of these. For a change of meaning, use a new name. For example, `Http.get("/stops", query: [:])` still works on a build from before `query`.
- An effect starts with a capital, because it may pause: use it in events, never while drawing.
- The plugin that does the work of an effect says `answer Http`, and comes with `use http`. A plugin in `plugins/` that nothing uses isn't in the app. When there are two, `app.drip` picks one: `answer Http with http_android`.
- `drip release app.drip AndroidManifest.xml` makes an update, or says why the store is needed. A native half in `plugins/camera/native`
  says what it needs in `plugins/camera/plugin.drip`. The block `android` there has a line for each permission, such as
  `permission: "android.permission.CAMERA" for Camera.allow, Camera.photo, CameraPreview`.
- `targets android-arm64, android-x86` in `app.drip` lists what the app is built for, and `drip build app.drip out/app --target android-x86` builds for one. Without them it's for both. `android-arm32` is for old phones.

- Work without a screen is a `job` of the plugin `background`: `job Sync(every: 6h, network: true) { }`, `job Digest(at: 8h) { }`, or `Jobs.plan(Remind.name, at: time)` for once. Times are approximate except with `Jobs.plan_exactly`.
- What has to reach the server, also after days without a signal, waits in a `saved` of the plugin `outbox`: `notes.add(value, SendNotes.name) else undo`, and in that job `notes.send { it => put(it) else fail } else fail`. See [arrive.md](../arrive.md).
- A notification is `Notices.show(news)` with a `Notice` of the plugin `notices`, and one at a moment is a job that shows it. [phone.md](../phone.md) has both.
- `use links.to(Course) as course_link` writes and reads links to a screen: `course_link.write(id)`, and `course_link.read(link)` in `on Links.opened`.
- `Downloads.start("/notes.pdf", id, "Notes")` of the plugin `downloads` goes on while the app is closed. Any view can show `downloads.progress()` and `downloads.get(id)`.

See [drip guide camera](camera.md) for the camera and code scanning, [drip guide web](web.md) for websites in the app, [drip guide sound](sound.md) for longer sound, and [drip guide phone](phone.md) for clipboard, network, battery, other apps and files.
`drip guide extend` says what a plugin can add, and how to write one.

## Locking a screen

Check `Unlock.ready()` before offering a lock switch. Only `true` from `Unlock.ask` opens the screen.
This example hides the notes on leaving. After five minutes away it asks again on return.

```
use unlock

screen Notes() {
  state visible = false
  state left: time? = nil

  on App.background {
    if visible { left = Clock.now() }
    visible = false
  }
  on App.active {
    if let then = left {
      left = nil
      let away = Clock.now() - then
      if away >= 0s && away < 5m {
        visible = true
      } else {
        let ok = Unlock.ask("Read notes") else { return }
        visible = ok == true
      }
    }
  }
  if visible {
    text("My notes")
  } else {
    button("Unlock") {
      let ok = Unlock.ask("Read notes") else { return }
      visible = ok == true
    }
  }
}
```

The grace period uses the phone's clock. Omit it for sensitive screens. See [what the check protects](../phone.md#screen-lock).
