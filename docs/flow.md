# Fewer calls, and calls once more

The plugin `flow` limits how many calls go out at once, tries one again, and leaves a broken server alone for a while. It's written in Drip, so
an update can change it, and an app has only the functions that it calls.

```
use http
use flow
needs Http("bus.example.com")

fn load(path: text) -> text! {
  let page = flow.limited("shop", 3) { Http.get(path) } else fail
  return page.body
}
fn load_well(path: text) -> text! {
  flow.retry(3) { flow.pause_after("shop", 5) { load(path) } }
}
```

| | What it does |
|---|---|
| `flow.limited(name, lanes) { }` | At most so many at once with this name. The others wait, and the one that waits longest goes first. With 1 it's a lock |
| `flow.retry(times) { }` | Does it up to so many times. It waits 1 second after the first failure, then 2, 4 and so on, and never more than a minute |
| `flow.pause_after(name, failures, time: 30s) { }` | After so many failures in a row, it fails at once with `.Offline` until the time is over. Then one call finds out whether it works again |

- **Limit the request, not the page.** A page that waits for a login while it holds a place can keep the login from getting one.
- **Don't ask for a name inside of the same name.** With 1 place it waits for itself, for ever.
- **`retry` only for what may be done twice**, such as reading. For an order, see [arrive.md](arrive.md).
- `retry` gives up at once after `.Denied` and `.Full`, because waiting doesn't change them.
- `pause_after` counts no `.Offline`, `.Denied` or `.Full`. None of them says that the server is broken.
- One login for all pages needs none of this. A `single fn` is [shared by all who call it](spec.md#one-run-at-a-time).

## Decisions

| Question | Decision | Why |
|---|---|---|
| A `queue` in the language, `at most 3` on a function, or a setting of `http`? | None of them | Each does one thing. With [`always`](spec.md#always) and [`wait(until:)`](spec.md#waiting-for-something) it takes a few lines of Drip, and the next idea needs no new language |
| Does `single fn` let calls with other inputs run at the same time? | No | "Never twice at once" is a promise that sign-in and sending rely on. One run for each input, joined by all who ask, is a `source` with inputs: `marks(term).get()` |
| Does what the user waits for go first? | Not in the first version | A function doesn't know who waits. Taken up when a real app shows that it's needed |
| Where is the count of a name? | In a record of its own, changed with `+=` and `-=` | `else undo` takes back exactly what its own event added. An entry of a map is set as a whole, so the count would be wrong after that |
| Where are the failures counted? | In a `single fn` | It's an event of its own. So `else undo` after a failure doesn't forget that there was one |
| Do several apps or phones wait different times, so that not all come back at once? | No, `retry` always waits the same | A test and a replay stay simple. A server with that problem needs a limit of its own anyway |
| One plugin, or one for each? | One | They are used together, and what isn't called isn't in the app |
