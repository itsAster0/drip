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
- **A phone never goes back to an older release.** Who leaves `beta` keeps what they have until the app's own channel has something newer, so say that. Who stays in it
  gets what the own channel has too, when that is newer.
- In a test nothing is asked, and `Updates.channel()` gives what was joined, also after `earlier { }`.
