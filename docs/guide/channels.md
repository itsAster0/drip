# Letting people try new versions

An app whose [server](../server.md#channels-shares-and-stopping) has channels can offer one, such as `beta`:

```
state channel: text? = nil

screen NewVersions() {
  column(pad: 16, gap: 12) {
    toggle(channel == "beta", "Try new versions") { on =>
      Updates.join(if on { "beta" } else { nil })
      channel = Updates.channel()
    }
    text("They come earlier, and more can go wrong.")
    text("If you stop, you keep the one that you have until everybody gets a newer one.")
  }
}

fn main() {
  channel = Updates.channel()
  open(NewVersions())
}

test "a tap joins, and another one leaves" {
  main()
  press("Try new versions")
  check(channel == "beta")
  press("Try new versions")
  check(channel == nil)
}
```

- `Updates.join("beta")` also gets the releases of `beta` from now on, and looks for one at once. `Updates.join(nil)` goes back to the channel that the app was built for.
- `Updates.channel()` is what the user joined, or `nil`. The phone keeps it, so the app needs no `saved` for it.
- **A phone never goes back to an older release.** Who leaves keeps what they have until the app's own channel has something newer, so say that. Who stays in it gets what the own channel has too, when that is newer.
- In a test nothing is asked, and `Updates.channel()` gives what was joined, also after `earlier { }`.

## Previews that end by themselves

`drip preview app.drip AndroidManifest.xml login-fix --ttl 7d` sends a build to `preview/login-fix` and prints its page address and QR code. A preview cannot change `saved` values without `--allow-saved`. When it ends, `drip-server` answers `410 Gone` and phones go back on their next look to what they had before. One that looks more than 7 days later keeps the preview until its own channel has a higher number.

The page button opens `<application id>://preview/<slug>` (when the id has no `_`). With `use links`, add `<data android:scheme="in.example" android:host="preview" />` to `plugin.links_android.WebLinks` in `AndroidManifest.xml`, ask the person first, and then call `Updates.join("preview/..")`:

```
use links

state asked_preview: text? = nil

on Links.opened { link =>
  let prefix = "in.example://preview/"
  if link.find(prefix) == 0 {
    let slug = link.slice(prefix.len, link.len)
    asked_preview = "preview/{slug}"
  }
}

view PreviewPrompt() {
  let target = asked_preview else { return }
  card {
    text("Join preview {target}?")
    row(gap: 12) {
      button("Join") {
        Updates.join(target)
        asked_preview = nil
      }
      button("Cancel") { asked_preview = nil }
    }
  }
}
```

## Local groups

- `Updates.set_group("qa")` sets a local group on the phone, `Updates.group()` reads it, and `Updates.set_group(nil)` clears it.
- Use `--for "group qa"` on any channel or switch. Names are 1 to 30 of `a-z`, `0-9` and `-` (lowercase; invalid names change nothing).
- **The group never leaves the phone** (no header, address, count, crash report or `drip bug` text). A change from an unshown release is kept only after its first screen.
