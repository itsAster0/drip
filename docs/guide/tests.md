# Tests

`drip test stops.drip` runs the tests of a file, `drip test .` runs the tests of every file in an app (including folders), `drip test stops.drip failure` only those with that word in their name, and `drip sim stops.drip` runs them in many other orders (`drip guide sim`). Keep the working out in a `fn` and test that directly. Then the screen needs few tests. `drip show stops.drip "a failure"` shows the screen at the end of that test as text: each part with its line, place, size and state. Without a test it's what `main` opens, with no answers. `drip profile` takes the same words and says what each step and line took, and why a view was drawn. `drip look network stops.drip "a failure"` lists what was asked for, by which line and with which answer, `drip look screen` says why a part can't be seen, and `drip look theme` who says what a colour is. `drip check --ui stops.drip` draws each screen that the tests open on other phones, with large letters, in the dark and in each language, and names what is cut, pale, too small to tap or without a name.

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

test "an answer is shown, and fetched again when it's old" {
  answer(fetch_stops, [Stop { id: "a", name: "Harbour" }])
  open(Stops())
  check(shows("Harbour"))
  Clock.move(7h)
  check(calls(fetch_stops) == 2)
}

test "a failure keeps its kind" {
  answer(Http.get, fail(.Offline))
  fetch_stops() else err {
    check(err == .Offline)
    return
  }
  check(false) // it went well, and shouldn't have
}
```

| Call | What it does |
|---|---|
| `check(a == b)` | Fails the test when it's false. A private check like `check(code.codes().count(n => n == 45) == 1)` hides both values |
| `answer(f, value)` | What `f` gives back in this test. Only in the `test` itself, not in a function it calls. For effects, and for any function that may pause. With `fail("why")` it fails. A function with the same inputs works it out each time. For effects, `answer(Http.get, url => page(url))` keeps the names in order and leaves off trailing inputs with defaults. `answer(Confirm, true)` does the same for a screen in an `ask`, which doesn't open then |
| `answer(f, value, after: 2s)` | Answers later. Calls that wait already keep the answer they had |
| `event { like(card) }` | Runs the block as a tap does, as an event of its own. Gives `true` when it came to its end |
| `happen(Push.opened, note)` | What a plugin sends: each `on Push.opened` runs, and the test waits for that. `happen(Lens.closed)` when nothing comes with it |
| `open(Stops())` | Opens a screen, 400 units wide. `resize(600)` makes the window `wide` |
| `press("Add")` | Taps what shows this exact text, also a `toggle` by its label. It skips text where it or a part around it has zero opacity at that moment. `says(.None)` still allows a tap. Of several, the first from the top. `press("Pin", by: "Harbour")` takes the closest to another exact text: the one that shares the smallest part of the screen with it, and then the nearest. `press_long("Blue")` is a long press, for a `hold`, and `press_back()` the phone's back, for an `on back` |
| `write("Ada", by: "Your name")` | Types into the field that shows this exact text (such as its hint) or is closest to it, and gives it the focus. Without `by`, into the first one |
| `shows("text")` | Whether the screen shows it, also as a part of a longer text or in a toast. `visible("text")` checks that it isn't scrolled out of sight |
| `calls(f)` | How often `f` was called, also when an `else undo` took everything else back |
| `earlier { add("Milk") }` | An earlier start of the app. Then it closed, and the test begins with what is saved. Comes first in a test |
| `Clock.move(7h)` | Moves the time on, and runs all that is due until then, also an `on every` and a `job` of the app. A test stops after a million waits. For a long jump, move the clock before opening a screen with `on every` |

- A test ends at its first false `check`. The message shows both sides, which half of an `&&` was false, and the texts on the screen with their lines. Then come the last 12 effects that were asked for: when, with what, when each was answered, and why an answer was dropped or used too late.
- An effect without an answer fails the test, unless its plugin brings a stand-in (`drip guide extend`). So after `Jobs.plan(Remind.name, at: time)`, `Clock.move(1h)` runs the job. An answered one pauses, as in the app, and others run meanwhile. `Clock.now()` and random numbers never pause. The clock starts at 0 and a random number needs an answer, so a test always gives the same result. `wait(1h)` and `Clock.move(1h)` take none.
- `else undo` ends the whole event. Without `event { }` that is the test:

```
state likes = 0

fn like() {
  likes += 1
  Http.post("/like") else undo
}

test "without network a like goes back" {
  answer(Http.post, fail("No signal"), after: 1s)
  event { like() }
  check(likes == 1)
  Clock.move(1s)
  check(likes == 0)
}
```

- `event { }` gives `false` when the block still waits, or when `else undo` or a closed scope ended it. A bug inside fails the test.
- Answers come in the order of their times, and at the same time in the order of the calls. So two events at once can be tested.
- A test's name has no values in it. A test can end with an error, so `let a = f() else fail` works in it, but not inside `event { }` or `earlier { }`. `Account.open("a")` opens a scope. Its functions are then called as `account.page(path)`.
- Each test begins with nothing saved. What it saves then stays, also when it opens another screen. `drip guide release` shows how one begins with what an older release saved.
