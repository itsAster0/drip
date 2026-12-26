# Counting phones, starts, bugs and crashes

The plugin `counts` counts active phones, starts, bugs, crashes and undone releases, and sends them to your release server. An app without `use counts` has no byte, class or permission of it.

```
use counts

state allowed = false

screen Privacy() {
  column(pad: 16, gap: 12) {
    toggle(allowed, "Send counts") { on =>
      Counts.allow(on)
      allowed = Counts.allowed()
    }
    text("Counts starts, bugs and crashes. No names or values are sent.")
  }
}

fn main() {
  Counts.setup(counts.Setup { phones: .Month, ask: true })
  allowed = Counts.allowed()
  open(Privacy())
}

test "turning counts on and off" {
  main()
  check(!allowed)
  press("Send counts")
  check(allowed)
  press("Send counts")
  check(!allowed)
}
```

- `Counts.setup(counts.Setup { phones: .Month, ask: false })` is optional; those are the defaults.
- `phones` picks the phone id: `.Off` sends no id, `.Month` makes a new id each UTC month from the Android Keystore, and `.Always` keeps one id until uninstall or clear data.
- By default (`phones` is `.Month` and `ask` is `false`), the app sends a monthly id without asking first. In countries where you must ask first, set `ask` to `true` or `phones` to `.Off` — you decide what your app needs.
- When `ask` is `true`, nothing is recorded, no id is made and nothing leaves the phone until `Counts.allow(true)`.
- `Counts.allow(false)` stops recording, deletes the id and Keystore key, and clears queued counts.
- To send to another server than your release server, declare `needs CountsServer("counts.example")` and call `CountsServer.to("https://counts.example")`.
- Each message is plain text with starts, bad starts, bug starts, real crashes, early `cut` exits, bug places for `drip bug`, undone release numbers, and the optional id. No script value, `private` value, error text or hardware id is ever sent.
- In `drip test`, nothing is sent and `Counts.allowed()` follows `setup` and `allow`.
- See [counts-privacy.md](../counts-privacy.md) for privacy page texts and Play Data Safety answers (a help, not legal advice), and [counts.md](../counts.md) for the exact wire format.
