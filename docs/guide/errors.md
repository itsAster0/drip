# Nothing, errors and bugs

| What | Type | What to do |
|---|---|---|
| It may not be there | `T?` | `else`, `??`, `?.` or `if let` |
| It may go wrong, such as no network | `T!` | `else`, always |
| A mistake in the code, such as `xs[99]` | | Repair the code. It stops the event and undoes its changes since the last pause |

## Handing an error on

```
use http
needs Http("bus.example.com")

fn load(path: text) -> text! {
  let page = Http.get(path) else fail // as it is
  return page.body
}

state offline = false

fn load_stops() -> text! {
  let body = load("/stops") else err {
    if err == .Offline { offline = true }
    fail(err) // still `.Offline`
  }
  return body
}
```

- `fail(if empty { "No stops" } else { reason() })` chooses a message. Each branch of `if` or `match` can give a text or a case such as `.Offline`. **Keep the kind:** `else fail`, `fail(err)` and `fail(err, "why")` all do. The last one changes the message. `fail(err.message)` and `fail("why")` make a `.Failed`, and after `else err` the check warns about it.
- `else` with a value goes on with that: `load(path) else ""` is a `text`, and `load(path) else nil` a `text?`. For a `T?` it's `??`. `else` goes after the value of a `let` or an `=`, or after a call on its own line. Its block leaves with `return`, `break`, `continue` or `fail`. The value can be a field too: `let grade = found.grade else { return }`.

## Did the call do anything?

| Kind | When | Its effect |
|---|---|---|
| `.Offline` | No connection could be made, so nothing was sent | Surely none |
| `.Denied` | The phone or the user said no before it began | Surely none |
| `.Full` | The phone has no space, and nothing of it was kept | Surely none |
| `.TimedOut` | No answer came in time. `timeout(5s) { load("/stops") } else err { }` gives it too, and cancels what it waits for | Maybe |
| `.Failed(message)` | All else: the connection broke off, the answer can't be read, `fail("why")` | Maybe |

After a maybe, don't just send an order again. Ask the server first, or send a number of your own with it that the server knows again. A kind that comes later, the `_` of a `match`, is a maybe too. This is about the call that failed, not about those before it in the same function.

## Kinds of your own

```
enum BuyError {
  SoldOut "There are no tickets left"
  Other(Error)
}

fn buy(stop: text) -> text!BuyError {
  let page = Http.post("/buy", form: ["stop": stop]) else fail // becomes `Other`
  if page.body == "sold out" { fail(.SoldOut) }
  return page.body
}

view Buy(stop: text) {
  state sold_out = false
  state problem = ""

  button("Buy") {
    buy(stop) else err {
      if err == .SoldOut { sold_out = true }
      problem = err.message
      return
    }
  }
  if sold_out { text("Sold out") } else { text(problem) }
}
```

- `err.message` always works. A case without a text uses the message of the error inside it. A `match` on an `enum` from the engine or a plugin needs a `_`.
- `else fail` works when the kinds are the same, when the function gives a plain `T!`, or when its `enum` has a case that holds an `Error`. Otherwise it doesn't build.

## Taking a change back
- `Http.post(url) else undo` reverses what this event changed in state since it started, and ends the event. What other events changed stays: when one of two quick likes fails, the other one still counts, because `+=` and `-=` only take back their own part. A value that something else has set with `=` since stays as it is. What was sent to the phone or the network can't be taken back.
- `sending += 1` and then `always { sending -= 1 }` right in a function tidies up **however it ends**: with a value, a failure or a bug, by `else undo`, or because a `timeout` or a closed screen stopped it. Otherwise a stopped call would leave `sending` too high for ever. It can't stand in an `if` or a loop, and its block can't wait. Count with `+=` and `-=`, so what others did meanwhile stays. With the plugin `flow`, `flow.limited("shop", 3) { Http.get(url) }` lets three calls out at once, `flow.retry(3) { Http.get(url) }` tries again, and `flow.pause_after("shop", 5) { Http.get(url) }` leaves a broken server alone for a while: [flow.md](../flow.md).
