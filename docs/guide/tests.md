# Tests

`drip test stops.drip` runs the tests of a file. A test that uses a source or a screen can't run yet, and says so.

```
use http
needs Http("bus.example.com")

type Stop { key id: text, name: text }

source stops: [Stop] = fetch_stops() fresh for 6h

fn fetch_stops() -> [Stop]! {
  let page = Http.get("/stops") else fail
  return [Stop { id: "a", name: page.body }]
}

screen Stops() {
  if let err = stops.error { text(err.message) }
  list(stops.value) { stop => text(stop.name) }
}

test "an answer is shown" {
  answer(fetch_stops, [Stop { id: "a", name: "Harbour" }])
  open(Stops())
  check(shows("Harbour"))
}

test "a failure is shown" {
  answer(Http.get, fail("No signal"))
  open(Stops())
  check(shows("No signal"))
}

test "old stops are fetched again" {
  answer(fetch_stops, [])
  open(Stops())
  Clock.move(7h)
  check(calls(fetch_stops) == 2)
}
```

| Call | What it does |
|---|---|
| `check(a == b)` | Fails the test when it's false |
| `answer(f, value)` | What `f` gives back in this test. For effects, and for any function that may pause |
| `answer(f, fail("why"))` | Makes it fail |
| `answer(f, value, after: 2s)` | Answers later. Calls that wait already keep the answer they had |
| `event { like(card) }` | Runs the block as a tap does, as an event of its own. Gives `true` when it came to its end |
| `open(Stops())` | Opens a screen |
| `shows("text")` | Whether the screen shows it |
| `calls(f)` | How often `f` was called, also when an `else undo` took everything else back |
| `Clock.move(7h)` | Moves the time on, and runs all that is due until then |

- An effect without an answer fails the test. Nothing reaches the network.
- Time and random numbers are effects too, so a test always gives the same result. `wait(1h)` and `Clock.move(1h)` take none.
- An answered effect pauses, as in the app. Other events and the parts of a `together` run meanwhile.
- `else undo` ends the whole event. Without `event { }` that is the test. So test it like this:

```
state likes = 0

fn like() {
  likes += 1
  Http.post("/like") else undo
}

test "without network a like goes back" {
  answer(Http.post, fail("No signal"), after: 1s)
  check(!event { like() })
  check(likes == 1)
  Clock.move(1s)
  check(likes == 0)
}
```

- `event { }` gives `false` when the block still waits, when `else undo` ended it, or when its scope closed. The test then goes on. An
  error inside is handled inside, as in a tap. A bug inside fails the test.
- Two events at once: start both, each with its own `after:`, and move the clock. Answers come in the order of their times, and at the
  same time in the order of the calls.
- `on every` and `on change` of the app run in tests too.
- Test plain functions directly. Keep the working out in a `fn`, and the screen needs few tests.
- A test can end with an error, so `let a = f() else fail` works in it.
- `Account.open("a")` opens a scope. Its functions are then called as `account.page(path)`.
- A test's name has no values in it.
