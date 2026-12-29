# State, saved values and events

| Word | Lives | Who can change it |
|---|---|---|
| `state` in a file | Until the app closes | That file. With `pub`, others can read it |
| `state` in a view | While the view is shown. In a `list` it follows its item, and stays when that is out of sight | That view |
| `saved` | On the phone | The file, scope or view that has it |
| `source` | See `drip guide sources` | The fetch, and that file |

`state count = 50 for query` starts again at 50 when `query` changes. `key(user.id) { Profile(user) }` does so for all that is inside: its states and each `on open` begin anew.

## Saved values

```
enum Order { Name, Time }

saved dark = false
saved order = Order.Name
saved(in: .cache) searches: [text] = []
saved(in: .device) last_sync: time? = nil

view Settings() {
  button(if dark { "Light" } else { "Dark" }) { dark = !dark }
}
```

- Setting it saves it. It has its value before the first screen is drawn, so there is nothing to load.
- What an event changes is saved together, or not at all: at its end, and before that at each pause. So what is set before `Http.post(url)` stays, also when the app closes before the answer.
- A record that is in two `saved` values comes back as two records. Keep it in one, and only its id in the other.
- **The name is the key**, with the file, the scope's key and a screen's inputs. Under another name it's another value.
- In a view, it goes by the records among its inputs that have a `key`: `view Row(stop: Stop) { saved open = false }` keeps one for each stop. Any other input counts with `key` in front: `view Section(key title: text, body: view) { body() }`. A view in a `list` needs one of the two. Without a key, there is one value for all.
- The phone may clear what is `in: .cache`, and then it has its first value again. `in: .device` stays out of backups and survives "Clear cache" (for `saved source` too, or `saved source in .device` in a scope or `app.drip`). A later release can change this.
- To rename one without losing what people chose, say the old name: `saved compact = false was small_rows`.
- A new field with a default is fine, and so is a field that is gone. For any other change of a saved type see `drip guide release`.
- Functions, handles and an `Image` can't be saved. What is `private` can, and the phone's secure store seals it.

## Scopes

```
use bus

scope Account(key id: text) {
  saved pinned: [text] = []
  saved source trips: [bus.Trip] = bus.fetch_trips(id)
}

fn pin(stop: text) in Account { pinned.push(stop) }

screen Trips() in Account {
  list(trips.value) { trip => text(trip.name) }
}
```

- A scope holds what belongs to one account, one document or the like. `Account.open("a")` opens one and closes the one before.
- Closing it stops its fetches and events. An answer that comes later is dropped. Nothing has to compare ids.
- Only code marked `in Account` can use its names. Elsewhere `Account.current` gives an `Account?`.
- `Account.forget("a")` removes everything saved for it.

## Events

```
use push

state seconds = 0
saved visits = 0

on every(1s) { seconds += 1 }
on App.active { visits += 1 }
on Push.opened { note => go(push.page_of(note)) }
```

- At the top of a file, `on` works as long as the app runs. In a screen or view, while that is shown.
- `on open` runs once, when the view first shows. A tap runs to its end, also when its screen has closed.
- `every(1s)` waits first. It never runs twice at once, and turns that were missed come once.
- `on change(x, after: 300ms) { }` runs once `x` changed and then stayed the same for that long. It can't change state, only bring something outside in step.
- An event may pause. Other events run meanwhile, so read state again afterwards. The build warns when an old value is written
  back. `balance -= 100` reads and writes at once.
- `single fn` never runs twice at once. A second call with the same inputs gets the answer of the first.
- `let a, b = together(f(), g()) else fail` starts both at once. Each has to give a `T!`.
