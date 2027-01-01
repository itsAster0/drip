# Counting phones, starts, bugs and crashes

The plugin `counts` counts active phones, starts, bugs, crashes and undone releases, and sends them to your release server. An app without `use counts` has no byte, class or permission of it.

```
use counts
settings counts { phones: .Month  ask: true }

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

- Put the settings in `app.drip`. Omit the block for the defaults. Timing defaults (24 h `counts.interval`, 1 m `counts.retry`, 1 h `counts.backoff`, 10 s `counts.timeout`) also change there, as in `settings counts { interval: 12h  timeout: 20s }`.
- `phones` picks the phone id: `.Off` sends no id, `.Month` makes a new id each UTC month from the Android Keystore, and `.Always` keeps one id until uninstall or clear data.
- By default (`phones` is `.Month` and `ask` is `false`), the app sends a monthly id without asking first. In countries where you must ask first, set `ask` to `true` or `phones` to `.Off` — you decide what your app needs.
- When `ask` is `true`, nothing is recorded, no id is made and nothing leaves the phone until `Counts.allow(true)`.
- `Counts.allow(false)` stops recording, deletes the id and Keystore key, and clears queued counts.
- `Counts.set_id("shop-42")` sends an id of your app's own (1 to 64 characters without control characters) instead of the phone's random one; `nil` goes back to the random one. It waits for `allow`, `allow(false)` deletes it, and it's never put in a backup, log or trace. The id isn't proven — anybody can send one — so use it for showing, never for access. If you use it, ask people first where the law says so.
- To send to another server than your release server, declare `needs CountsServer("counts.example")` and call `CountsServer.to("https://counts.example")`.
- Each message is plain text with starts, bad starts, bug starts, real crashes, late crashes, early `cut` exits, bug places for `drip bug`, undone release numbers, memory warnings, stops and peak bands, and the optional id. No script value, `private` value, error text or hardware id is ever sent.
- In `drip test`, nothing is sent and `Counts.allowed()` follows the settings and `allow`.
- See [counts-privacy.md](../counts-privacy.md) for privacy page texts and Play Data Safety answers (a help, not legal advice), and [counts.md](../counts.md) for the exact wire format.

## Reading the report

Run `drip counts app.drip` with the release key or login, or open **Counts and memory** on the dashboard.
Compare reporting phones, starts, bugs and crashes across releases, and check the 14-day per-release phone breakdown to follow a rollout. Copy a `drip bug` command to find the line.
An early exit marked `cut` has an unknown cause. A memory stop ends an event. It need not close the app.
The peak is the highest sampled VM heap band during startup. A lowered cap means the phone chose less memory.
A warning at the top means a rate rose well beyond ordinary sampling noise. It never stops a release.

Each id counts once per UTC day and month. People can use several phones. Larger totals are estimates,
some phones send no id, and messages can be late, lost, repeated or forged. The server keeps 90 days by default.
