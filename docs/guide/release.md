# Releases, and what people have saved

A new release finds what an older one saved, by the name of each `saved`. So a name or a type can't just change.

| What changes | What to do |
|---|---|
| A new `saved`, or a first value | Nothing |
| A field with a default comes, or a field goes | Nothing |
| Its place, such as `in: .cache` | Nothing |
| You rename it, its file or its scope | Say the old name with `was` |
| Its type, in any other way | Give the new value a new name, and start it with the old one |
| It goes, and people may lose it | Write its name into the file `release/gone` |

```
enum View { Week, Day }

saved compact = false was small_rows
saved weekly = false
saved view = if weekly { View.Week } else { View.Day }

test "people keep what they chose" {
  earlier {
    older("small_rows", true)
    weekly = true
  }
  check(compact && view == View.Week)
}
```

- `was small_rows` takes the value along, and the old line goes at once. For a name from another file it's `was settings.small_rows`. A `saved source`
  and a `scope` can have one too. After two new names, the last one comes first: `was b, a`.
- A `saved` that starts with an old one takes its value on the first start. The old line stays for now.
- In a test, `earlier { }` is an earlier start of the app, and `older` says in it what an older release saved under a name that is gone.

## Trying it

`drip release app.drip AndroidManifest.xml --try` says all that a real release says. It needs no key and writes nothing:

- which saved names are gone, and what people would lose,
- for how long a `was`, or an old line that another value starts with, has to stay: as long as people may have the release that still used the old name,
- which phones get the release over the air, and which need a new app from the store.

Without `--try` it signs the release with the key that `drip keys app.drip` makes once.
