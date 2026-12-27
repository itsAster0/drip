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

- The right side gives a `T!`. It runs when a screen first shows the source. When no open screen shows it any more, its fetch
  is cancelled.
- A failure keeps the old value, so an error and a value can both be there.
- Each set of inputs has its own value, age and error. `let s = seats(id)` binds one to a local name in a function or view.
- **`fresh for 6h`:** when older, it's fetched again by itself and the old value stays on the screen meanwhile. Without it, once
  each time the app opens.
- **`keep for 7d`:** when older, it isn't shown and is removed. Without it, it stays until the phone needs the space.
- **After a failure** it tries again by itself while a screen shows it: after 2 seconds, then after twice as long each time, up to
  5 minutes. The network coming back, showing it again or `.refresh()` ends the wait. `.expire()` doesn't, so "Try again" is a `.refresh()`.
- **What it fetches with may change state,** as an event may: `fn fetch_stops() -> [Stop]! { tries += 1  return load() }`.
- **Fetched only after a tap?** If it's shown, let the tap open a view or screen that reads the source. If only the event needs it, call the
  function there: `let free = bus.fetch_seats(id) else { return }`. `.get()` is for when a source may have a fresh one already.

## Merging

When the type has a `key`, a new answer is merged. A record with the same key stays the same record and gets the new fields, so
its row keeps its state. Records that are gone leave the list. The same key twice in one answer is an error. A field that the
answer leaves out keeps its value, so a field with a default can belong to the app alone.

What a server sends by itself comes through `connected`: `drip guide connections`.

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

It runs when a new answer differs from the last. The first answer isn't a change.

In a scope, it hears of a source around it for as long as that scope is open. For a source with inputs, name them: `on seats(1).changed { }` hears of these only.
