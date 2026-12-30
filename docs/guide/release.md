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

`drip release app.drip AndroidManifest.xml --try` says all that a real release says, and `--diff` (with `--full` for line-by-line hunks) compares sources, size, features, saved values, plugin defaults, and changed `env` names (never values) against the previous release. Both need no key and write nothing (`--diff` also needs no server):

- which saved names are gone, and what people would lose,
- how long a `was` has to stay: as long as phones may still run a release that used the old name,
- which phones get the release over the air, and which need a new app from the store. Engine-only updates go over the air unless the app uses a new engine feature; guard optional ones with `if has canvas { chart() } else { summary() }`. A plugin call still fits if all new trailing inputs keep their plain defaults. Use `if has Http.get` for a fallback when sending a query.

Without `--try` it shows the plan, asks before signing and writing (`--yes` skips the question), and signs the release with the key that `drip keys app.drip` makes once. With `--inside`, it also puts the newest release for the current native build into `release/app`, so a fresh APK starts on it without a new store build.

When a release was a mistake, `drip rollback app.drip AndroidManifest.xml` sends the code of the one before it again, or `--to-app` brings each phone back to the release inside its own APK without downloading any module. Both first say what that does to saved values.

Both take `--send`, which brings the release to your own server. `drip sync` gets those of others, and `drip channel` says who gets what. `drip guide channels` lets people try new versions. With `use counts` and a plan such as `--new --share "10, 100 after 1d"`, `drip channel app.drip main --stop-bad on` stops a release by itself when too many of its starts end with a bug or a crash.

## Updates in the app

The phone looks for updates by itself, and the next start of the app shows a new one. An app that wants more draws it itself:

```
state updating = false

view Update() {
  match Updates.state {
    .Loading(done) => progress(done, "Downloading an update")
    .Ready(.Important, note) => card {
      text(if note != "" { note } else { "An update is ready" })
      button("Restart to update") {
        updating = true // the app shows a loading screen while this is true
        Updates.restart()
        updating = false // only when nothing was started
      }
    }
    _ => { }
  }
}
```

- `drip release .. --weight important --note "Fixes sign-in" --note-in hi ".."` says how much a release matters: `usual`, `important` or `urgent`. A phone that skips releases gets the highest weight of them and the newest note, which has at most 300 letters.
- **No weight starts an update by itself.** The app asks, the user taps, or the next start brings it.
- `Updates.restart()` keeps what is `saved`, and `state` begins anew. The last picture stays until the new version has its first.
- `Updates.check()` looks now, and gives `.Nothing`, `.Ready(weight, note)` or `.Failed(why)`. The server is asked at most once a minute, also in a loop.
- `Updates.setup(UpdateSetup { every: 10m, on_leave: true })` in `main` looks more often, and starts a ready update when the user comes back to the app. A form that was half full is empty then, so leave `on_leave` out of an app with long ones. The phone goes on looking whatever the script does.
- `Updates.ready()` holds back "this new release works" (and what it saves) after the first screen until startup finishes, up to `ready_wait` in `UpdateSetup` (15s by default, 1s to 30s). A script bug while waiting fails the update at once; leaving cleanly or timing out without a bug lets it pass so offline starts and short visits keep what was saved. Apps that don't call `Updates.ready()` pay nothing.
- In a test there is no update: `answer(Updates.check, .Failed(.Offline))` and `happen(Updates.changed, .Ready(.Urgent, "Fixes sign-in"))` make one. `Updates.restart()` never goes on there, as on a phone. `answer(Updates.restart, nil)` lets it.
