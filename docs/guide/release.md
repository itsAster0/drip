# Releases, and what people have saved

A new release finds what an older one saved, by the name of each `saved`. So a name or a type can't just change.

| What changes | What to do |
|---|---|
| A new `saved`, or a first value | Nothing |
| A field with a default comes, or a field goes | Nothing |
| Its place, such as `in: .cache` | Nothing |
| You rename it, its file or its scope | Say the old name with `was` |
| Its type, in any other way | Give the new value a new name, and say the old one with `was`, its type and what makes the new value from it |
| It goes, and people may lose it | Write its name into the file `release/gone` |

```
enum View { Week, Day }

saved compact = false was small_rows
saved view: View = .Day was weekly: bool => if weekly { .Week } else { .Day }

test "people keep what they chose" {
  earlier {
    older("small_rows", true)
    older("weekly", true)
  }
  check(compact && view == View.Week)
}
```

- `was small_rows` takes the value along, and the old line goes at once. For a name from another file it's `was settings.small_rows`. A `saved source`
  and a `scope` can have one too. After two new names, the last one comes first: `was b, a`.
- With a type and `=>` after the old name, the new value is made from the old one, on the first start. It can use only that value, constants and
  functions that work something out. When that has a bug, nothing is lost: the new one has its first value, and the next start tries again.
- For a record, write the old type next to the new one under another name, such as `OldProfile`. Only its fields have to be as they were.
- The same name can't get another type, because an older release that comes back looks for its own value there.
- In a test, `earlier { }` is an earlier start of the app, and `older` says in it what an older release saved under a name that is gone.

## Trying it

`drip release app.drip AndroidManifest.xml --try` says all that a real release says. It needs no key and writes nothing:

- which saved names are gone, and what people would lose,
- for how long a `was`, or an old line that another value starts with, has to stay: as long as people may have the release that still used the old name,
- which phones get the release over the air, and which need a new app from the store.

Without `--try` it signs the release with the key that `drip keys app.drip` makes once.

## Weight, notes and updates from code

Pass `--weight important` or `--weight urgent` (default `usual`), `--note "Fixes sign-in"` for the main language, and `--note-in hi "..."` for other languages of the app (at most 300 characters each). A phone that skips releases takes the highest weight among them and shows only the newest note.

Native code always looks for updates by itself; a script cannot stop or delay it, and no weight restarts the app by itself. The app draws all update UI itself from `Updates.state`:

```
view UpdateBanner() {
  match Updates.state {
    .Loading(done) => progress(done, "Downloading update")
    .Ready(.Important, note) => card {
      text(if note != "" { note } else { "An update is ready" })
      button("Restart to update") { Updates.restart() }
    }
    _ => { }
  }
}
```

- `Updates.check() -> Update` looks now (or joins a look already running, rate-limited to once a minute).
- `Updates.restart()` starts the ready release now (`saved` stays, `state` begins anew). Does nothing when none is ready.
- `Updates.setup(UpdateSetup { after: 1s, every: 10m, on_leave: true })` tunes native looks once per start: `after` (0 to 3s), `every` (1m to 30m), and `on_leave` (start a ready release the next time the user leaves and returns idle).
- `on Updates.changed { state => }` runs as the state changes. In tests, use `answer(Updates.check, ...)`, `happen(Updates.changed, ...)`, and `calls(Updates.restart)`.
