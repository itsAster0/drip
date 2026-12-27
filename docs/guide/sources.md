# Sources

A `source` is state that is fetched, kept and fetched again when it gets old. Use one for all data that comes from outside.

```
use bus

saved source stops: [bus.Stop] = bus.fetch_stops() fresh for 6h keep for 7d
source seats(id: bus.StopId): int = bus.fetch_seats(id) fresh for 10s

fn book(id: bus.StopId) -> nil! {
  bus.book(id) else fail
  seats(id).expire() // it has changed on the server
}

screen Stops() {
  page(stops, empty: "No stops yet") { all =>
    list(all) { stop => text(stop.name) }
  }
}

screen Seats(id: bus.StopId) {
  if seats(id).loading { text("Loading") }
  if let err = seats(id).error { text(err.message) }
  if let free = seats(id).value { text("{free} seats") }
}
```

| Part | Meaning |
|---|---|
| `.value` | The last good answer. At first an empty list or map, and `nil` for any other type |
| `.loading` `.error` | A fetch is running. Why the last one failed, or `nil` |
| `.updated` `.is_old` | When the last good answer came, or `nil`. Past its `fresh for` |
| `.refresh()` | Fetch now, or join the fetch that is running |
| `.expire()` | Count it as old from now on, so it's fetched when a screen shows it. After a failure it still waits |
| `.get()` | For code without a screen: the value if it's fresh, or else a new one. Gives a `T!` |

- The right side gives a `T!`. It runs when a screen first shows the source, and cancels when none does.
- A failure keeps the old value, so an error and a value can both be there.
- Each set of inputs has its own value, age and error. `let s = seats(id)` binds one to a local name.
- **`fresh for 6h`:** when older, it's fetched again while the old value stays shown. Without it, once per start.
- **`keep for 7d`:** when older, it isn't shown and is removed. Without it, it stays until space is needed.
- **After a failure** it retries while shown: after 1 to 2s, then twice as long, up to 5m. Reconnecting, re-showing or `.refresh()` ends the wait. `.expire()` doesn't, so "Try again" is a `.refresh()`.
- **What it fetches with may change state:** `fn fetch_stops() -> [Stop]! { tries += 1  return load() }`.
- **Fetched only after a tap?** Show a view that reads it, or call the function directly. `.get()` reuses a fresh answer.

## Merging

When the type has a `key`, a new answer merges in place so rows keep their state; duplicate keys fail, and omitted fields with defaults stay app-owned. Live updates come through `connected`: `drip guide connections`.

## Hearing of changes

```
use alerts

on stops.changed { changes =>
  for change in changes {
    match change {
      .Added(stop) => { alerts.show("New stop: {stop.name}") }
      _ => { }
    }
  }
}
```

Runs when a new answer differs from the last (not the first). In a scope it hears outer sources while open; name inputs with `on seats(1).changed { }`.

## Keeping answers offline

By default a `saved source` lives in `.cache`, which Android clears when short of space. Use `.device` for answers that must stay offline (out of backups, never cleared by the phone):
```
saved(in: .device) source passes: [Pass] = fetch_passes() fresh for 12h
scope Rider(key id: text) {
  saved source in .device
  saved(in: .cache) source alerts: [text] = fetch_alerts(id) fresh for 5m
}
```
Put `saved source in .device` in `app.drip` for the whole app. Nearest wins (source, scope, `app.drip`, `.cache`), plain `saved` values stay in backups, and changing places in an update loses nothing.
