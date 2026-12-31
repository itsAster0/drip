# Letting people try new versions

An app whose [server](../server.md#channels-shares-and-stopping) has channels can offer one, such as `beta`:

```
state channel = "main"

screen NewVersions() {
  column(pad: 16, gap: 12) {
    toggle(channel == "beta", "Try new versions") { on =>
      match Updates.join(if on { "beta" } else { nil }) {
        .Joined(name, _) => { channel = name }
        _ => toast("Could not change channel")
      }
    }
    text("They come earlier, and more can go wrong.")
    text("If you stop, you keep the one that you have until everybody gets a newer one.")
  }
}

fn main() {
  channel = Updates.now.channel
  open(NewVersions())
}

test "a tap joins, and another one leaves" {
  main()
  press("Try new versions")
  check(channel == "beta")
  press("Try new versions")
  check(channel == "main")
}
```

- `Updates.join("beta")` also gets the releases of `beta` from now on, and looks for one at once. `Updates.join(nil)` goes back to the channel that the app was built for.
- `Updates.now.channel` gives the current channel. `Updates.now.channels` lists the choices the server returned.
- **A phone never goes back to an older release.** Who leaves keeps what they have until the app's own channel has something newer, so say that. Who stays in it gets what the own channel has too, when that is newer.
- A test can set `Updates.now = RunningRelease { channel: "beta" }` and use `answer(Updates.join, .Refused(["main"]))`.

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
