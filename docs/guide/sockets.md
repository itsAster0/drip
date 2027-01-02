# Web sockets

With `use sockets`, a `connected` source speaks both ways over `wss://` and brings a stand-in for tests:

```
use json
use sockets
needs Sockets("chat.example.com")

type Message {
  key id: text
  body: text
}

saved source chat: [Message] = connected { to => follow_chat(to) }

fn follow_chat(to: Connected<[Message]>) -> nil! {
  return Sockets.open("/room") { socket =>
    let last = chat.value.get(chat.value.len - 1)?.id ?? ""
    Sockets.send(socket, "\{\"after\":\"{last}\"}") else fail
    to.give(chat.value)
    while true {
      let news = Sockets.next(socket) else fail
      var all = chat.value
      for one in news {
        let message: Message = json.decode(one) else fail
        all = put_message(all, message)
      }
      to.give(all)
    }
  }
}

fn put_message(all: [Message], message: Message) -> [Message] {
  if all.find(message.id) != nil { return all.map(it => if it.id == message.id { message } else { it }) }
  var next = all
  next.push(message)
  return next
}

screen Room() {
  if chat.is_old { text("Offline") }
  for it in chat.value { text(it.body) }
}

test "chat receives messages and resumes after a drop" {
  open(Room())
  check(sockets.sent() == ["\{\"after\":\"\"}"])
  sockets.receive("\{\"id\":\"1\",\"body\":\"Hello\"}")
  check(shows("Hello"))
  sockets.drop()
  check(shows("Offline") && shows("Hello"))
  Clock.move(2s)
  check(sockets.sent() == ["\{\"after\":\"\"}", "\{\"after\":\"1\"}"])
  sockets.receive("\{\"id\":\"2\",\"body\":\"Back\"}")
  check(shows("Back") && !shows("Offline"))
}
```

## Choosing `http`, `lines` or `sockets`

| Use | When | Examples |
|---|---|---|
| `http` | One request, one reply, or writes that must survive offline with `outbox` | Loading a menu, placing an order, posting a form |
| `lines` | Only the server pushes updates over plain HTTPS (`text/event-stream`) | Live match scores, a delivery pin on a map, build logs |
| `sockets` | Both sides speak on one `wss://` connection: subscribe, resume, exchange frames | Chat rooms, live editing together, turn-based games |

- Both `lines` and `sockets` run inside `connected`, close in the background, and reconnect with random backoff (1–2s up to 2.5–5m).
- Change timeouts, compression (`deflate: true` by default) and header or message limits in `app.drip` (`settings sockets { quiet: 2m  grace: 5s  deflate: false }`) or per call on `Sockets.open`.
- For binary protocols, use `Sockets.send_binary(socket, base64)` and `Sockets.next_event(socket)` (returning `sockets.Event.Message` and `sockets.Event.Binary`).
- User taps cannot hold a `Socket`; for writes from a button that must survive offline, use `Http.post` or `outbox` and stream updates back over the socket.
