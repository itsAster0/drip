# Connections

For what a server sends by itself, with `lines` (or `sockets` for both ways: `drip guide sockets`). The block connects, asks for everything, and gives the source its new value whenever something changed:

```
use bus
use lines
needs Lines("bus.example.com")

saved source stops: [bus.Stop] = connected { to => follow(to) }

fn follow(to: Connected<[bus.Stop]>) -> nil! {
  return Lines.open("/changes") { line =>
    let all = bus.fetch_stops() else fail
    to.give(all)
    while true {
      Lines.next(line) else fail // something has changed
      let new = bus.fetch_stops() else fail
      to.give(new)
    }
  }
}
```

- All screens share one connection. It ends with the last one and when the app goes to the back, and then begins anew. So connect first, then ask for everything.
- While it's connected, `loading` and `is_old` are false. When it's gone, the value stays, `is_old` is true, `error` says why, and it tries again like any source, after 2 seconds at first.
- `Lines.next` gives all that came since the last time. So count or keep each one there, and `give` once.
- No `fresh for` and no `.get()`. `.refresh()` connects again. `to` can't leave the block. Change limits with `settings lines { quiet: 2m  connect: 20s }` or on `Lines.open`.

| The server sends | What the loop gives |
|---|---|
| Its whole state each time, and only the last one counts | `to.give(all)` with the last one |
| What has changed | `to.give(changed(stops.value, message))`, so that other records stay the same ones |
| Only that something has changed | Asks for everything again, as above |
| Events that each count | Keeps each of them in a `state` or a `saved`, and gives what the screen shows |

## In a test, a function plays the server

```
use bus
use lines
needs Lines("bus.example.com")

source stops: [bus.Stop] = connected { to => follow(to) }

fn follow(to: Connected<[bus.Stop]>) -> nil! {
  return Lines.open("/changes") { line =>
    while true {
      let all = bus.fetch_stops() else fail
      to.give(all)
      Lines.next(line) else fail
    }
  }
}

screen Stops() {
  text(if stops.is_old { "Not connected" } else { "{stops.value.len} stops" })
}

state asked = 0

fn server(line: lines.Line) -> [text]! {
  asked += 1
  if asked == 2 { fail(.TimedOut) }
  return ["changed"]
}

test "it says when it isn't connected" {
  answer(bus.fetch_stops, [])
  answer(Lines.open, nil)
  answer(Lines.next, server, after: 10s)
  open(Stops())
  Clock.move(10s)
  check(shows("0 stops") && calls(bus.fetch_stops) == 2)
  Clock.move(10s)
  check(shows("Not connected"))
  Clock.move(2s)
  check(shows("0 stops") && calls(Lines.open) == 2)
}
```
