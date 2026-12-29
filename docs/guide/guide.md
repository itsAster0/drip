# Drip on one page

`drip new my-app` makes an app that runs, with a test, plugins and what Android needs. This page describes version 1 of the language. `drip help` lists all commands, and `drip help test` one of them. `drip run` calls `main`, `drip test` runs tests, `drip sim` searches for bad timing, `drip show stops.drip` shows the screen, `drip profile` measures steps, `drip look` inspects network, screens and themes, `drip settings` lists limits, `drip env` lists build names and origins, and `drip build` makes what a phone runs. `drip check`, `explain`, `fix`, `at` and `docs` check and describe code (`--json` for tools).

## What people get wrong

1. **A copied list holds the same records.** After `var draft = items`, `draft.push(x)` leaves `items` alone, but `draft[0].name = "New"` renames that record in both. To change one only in the copy, put a changed copy of the record there: `if i < draft.len { draft[i] = Item { ..draft[i], name: "New" } }`.
2. **An error keeps its kind with `fail(err)`.** `fail(err.message)` makes a plain text of it, and the caller can no longer tell `.Offline` from `.Denied`. `fail(err, "Couldn't load the stops")` keeps the kind and changes the words.
3. **Drawing can't wait and can't change state.** That goes for the body of a `screen` or `view` and all that it calls. Fetched data comes from a `source`. All else that waits, also a fetch that only a tap needs, belongs in an event, such as a button's block.
4. **There is no `async` or `await`.** `let page = Http.get(url) else fail` waits by itself. Other events run meanwhile, so read state again after it.
5. **There are no exceptions.** A `T!` has to be handled with `else` where it is called. A `T?` has to be looked into.
6. **Only the file that declares a type can set its fields.** Others read them and call that file's `pub fn`.
7. `if` needs a `bool`: write `if items.len > 0`. A value that can be missing needs `if let`.
8. `/` always gives a `num`. Whole numbers use `div(a, b)`. `+` doesn't join text, `"{a}{b}"` does.
9. A record is made with braces, `Item { id: 1 }`. Views and functions take round brackets. There is no `;`, `null`, `a ? b : c`, `++`, `class` or single quotes. Put operators at line ends, not starts.

## A whole screen

```
use http
needs Http("bus.example.com")

type Stop { key id: text, name: text, minutes: int, starred: bool = false }

saved source stops: [Stop] = fetch_stops() fresh for 5m
saved only_starred = false

fn fetch_stops() -> [Stop]! {
  let page = Http.get("/stops") else fail
  return [Stop { id: "a", name: page.body, minutes: 4 }] // a real one reads more out of the page
}

fn shown(all: [Stop], starred: bool) -> [Stop] {
  if starred { all.filter(s => s.starred) } else { all }
}

fn star(stop: Stop) {
  stop.starred = !stop.starred
  Http.post("/star", form: ["id": stop.id]) else undo
}

view StopRow(stop: Stop) {
  state open = false

  card {
    tap { open = !open }
    row(justify: .between) {
      text(stop.name, .title)
      text("{stop.minutes} min", if stop.minutes < 3 { .soon } else { .calm })
    }
    if open {
      button(if stop.starred { "Remove star" } else { "Star" }) { star(stop) }
    }
  }
}

screen Stops() {
  column(pad: .medium, gap: .small, height: .fill) {
    button(if only_starred { "Show all" } else { "Only starred" }) { only_starred = !only_starred }
    if let err = stops.error { text(err.message) }
    list(shown(stops.value, only_starred)) { stop => StopRow(stop) }
    button("Refresh") { stops.refresh() }
  }
}

theme Base {
  colors { card: #FFFFFF  ink: #16181D  soon: #C0322B }
  space { small: 8  medium: 12 }
  fonts { title: font("Sans", 20, bold: true) }
}

look card { fill: .card  pad: .medium  gap: .small  corners: 12 }
look text.title { font: .title }
look text.soon { ink: .soon }
look text.calm { ink: .ink }

test "only starred stops are left" {
  let a = Stop { id: "a", name: "Station", minutes: 2, starred: true }
  check(shown([a, Stop { id: "b", name: "Harbour", minutes: 9 }], true) == [a])
}

test "a failed fetch says so" {
  answer(fetch_stops, fail("No signal"))
  open(Stops())
  check(shows("No signal"))
}
```

## Writing it

- Each file is a module with a unique name. Put `stops.drip` in `bus/` under `main.drip`'s folder. From anywhere in the app, `use stops` gives `stops.star(s)`. Moving the file keeps its saved values. Everything is private without `pub`. No circles.
- `lower_case` for values and functions, `Capital` for types, views, screens and effects. `//` is a comment, `///` describes what is below.
- A line goes on after an operator, a comma or an open bracket, and when the next one starts with a dot or `else`.
- `let` can't be set again, but the fields of a record in it can. `var` can be set again and is only for functions. A `let` at the top of a file is worked out once, and a bug in it is a mistake of the build.
- Types are written on records, inputs, results and values that start empty: `var found: [Stop] = []`. The rest is worked out.

| Type | Notes |
|---|---|
| `int` `num` `bool` `text` | An `int` becomes a `num` by itself. Back with `round`, `floor` or `ceil` |
| `[T]` `[K: V]` | List and map. Empty: `[]` and `[:]`. `xs[9]` that isn't there is a bug, `xs.get(9)` gives a `T?`, and so does `m["a"]` |
| `T?` | A `T` or `nil` |
| `T!` | A `T` or an error, only as a result. `T!LoginError` names the kinds. `nil!` gives nothing back |
| `duration` `time` `date` | `300ms` `5s` `2m` `1h` `1d`. A bare number is never a `duration` |
| `private T` | Stays out of logs and traces |

## Functions, choices and loops

```
enum Load { Waiting, Done(count: int), Failed(why: text) }

fn area(w: num, h: num = 1.0) -> num { w * h }

fn tell(load: Load) -> text {
  match load {
    .Done(count) if count > 99 => "Many stops"
    .Done(count) => "{count} stops"
    .Failed(why) => why
    .Waiting => "Loading"
  }
}
```

- A body of one expression gives its value. A longer one uses `return`. `if` and `match` give values too.
- Inputs can be named: `area(2, h: 3)`, and `area(w:, h: 3)` is short for `area(w: w, h: 3)`. An input can't be changed, so a function that changes a list gives the new one back.
- `stop.label()` is the same as `label(stop)`, for a function of this file or a `pub fn` of the file where the type is written.
- A small function is `s => s.minutes < 3`. `stops.sum(.minutes)` is short for `stops.sum(s => s.minutes)`.
- Loops: `for item in items { }`, `for item, i in items { }`, `for i in 0..3 { }` for 0, 1 and 2, and `while waiting { }`.
- `match` covers every case, and one with an `if` doesn't count. An `enum` from the engine or a plugin, such as `Error`, also needs `_`.

## Nothing and errors

```
fn first_name(stops: [Stop]) -> text! {
  let stop = stops.get(0) else { fail("There are no stops") } // a `T?`
  return stop.name
}

state message = ""

fn show_first(stops: [Stop]) {
  let name = first_name(stops) else err { // a `T!`
    message = err.message
    return
  }
  message = "First: {name}"
}
```

- The block after `else` has to leave: `return`, `break`, `continue` or `fail`. `else fail` alone hands the error on as it is.
- Other ways into a `T?`: `item.note ?? "None"`, `if let note = item.note { text(note) }` and `item.note?.len ?? 0`. After `?.` everything is left out when it isn't there.
- A plain `T!` has the kinds `.Offline` `.TimedOut` `.Denied` `.Full` and `.Failed(message)`, which `fail("why")` makes. After `.Offline`, `.Denied` and `.Full` the call surely had no effect. After the others it may have had one.
- `Http.post(url) else undo` reverses this event's state changes on failure and ends it. A bug such as `xs[99]` undoes changes since the last pause; `log("text")` stays. `always { sending -= 1 }` right in a function runs when that ends, also after a bug, `else undo`, a `timeout` or a closed screen (`drip guide errors`).

## What may pause where
A call pauses when it waits for something outside, such as `Http.get(url)`, `wait(1s)` or `ask(PickDay(today))`. The build follows this through every call. `wait(until: sending < 3)` waits until a state makes it true. `Clock.now()`, `Random.int(1, 7)` and `Random.num()` don't pause: they work in any event and in the first value of a `state`, but not while drawing.

| Where | May pause | May change state |
|---|---|---|
| The block of a `button`, `tap`, `input` or `on`, and a kept function that gives nothing (so calling one counts as both) | Yes | Yes |
| `on change(x) { }` | Yes | No. It only brings something outside in step |
| What a `source` fetches with, a `job`, a `test` | Yes | Yes |
| Drawing: a `screen` or `view`, and what it calls | No | No |
| `fresh for` and `keep for`, a `let` at the top of a file, inside a `worker fn`, a kept function that gives a value | No | No |

## Where a value lives
| Write | It lives |
|---|---|
| `state open = false` | In a view: while it's shown. In a file: until the app closes |
| `saved dark = false` | On the phone. Setting it saves it. There is nothing to load |
| `source stops: [Stop] = fetch_stops()` | As `state`, and is fetched when a screen shows it. `saved source` keeps the answer |
| `scope Account(key id: text) { }` | Holds the state, saved values and sources of one account |

A source has `.value`, `.loading`, `.error` and `.refresh()`. `page(stops) { all => list(all) { s => StopRow(s) } }` draws loading, empty, offline and error by itself. `go(Detail(stop))` opens a screen and `back()` closes it.
