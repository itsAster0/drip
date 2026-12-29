# What changed in the language

For an app written before the rebuild (`rebuild.md`, step 3). `drip fix` changes what says so. For the rest, `drip check` says
what to write.

## Faults that nobody saw

**The clock and chance don't pause.** Before, everything else could run between the two reads of `total` here, and what it wrote
was lost.

```
total = total + Clock.now().raw   // before: may lose a write
total = total + Clock.now().raw   // now: one step, nothing comes in between
```

So they also work where a pause isn't allowed, such as in the first value of a `state`. While drawing they are still a mistake, because the
screen wouldn't know when to draw again. A plain `worker fn` still gets such a value as an input.

**A colour of the theme can be made lighter, and can't be taken apart.** `Color` is what a look takes, and its opacity can always change. Red,
green and blue are only known for an `Rgb`, which is what `rgb(..)`, `rgba(..)` and `#3355FF` make. An `Rgb` fits wherever a `Color` does,
also in a list, a map or a `T?`.

```
look soft { fill: with_alpha(.accent, 0.2) }   // before: a wrong colour. Now: the accent, at 20 %
let mixed = blend(.accent, #FFFFFF, 0.5)       // before: a wrong colour. Now: a mistake, `blend` needs an `Rgb`
```

**A look that a part ignores gets a warning.**

```
text("Hi", .chip)   // `corners` does nothing for a `text`. Put it into a `row` that has this look
```

**`body` alone draws nothing.** An input that is a `view` is drawn where it's called.

```
view Card(body: view) { column { body } }     // before: an empty card. Now: a mistake
view Card(body: view) { column { body() } }
```

## Limits that needed a workaround

**Functions that change something can be kept.** A function that gives nothing, `() -> nil`, may do what an event may: change state, pause, tell a
plugin. It can be in a record, a list or a `state`, and be an input of any function. Whoever calls it needs a place where that is allowed. One that
gives a value, `(int) -> text`, only works something out, as before.

```
type Choice { name: text, run: () -> nil }
let choices = [Choice { name: "Remove", run: () => { items.clear() } }]   // before: a mistake
```

**`key(..) { }` begins anew.** When the value changes, the states of the views inside begin anew, and the old ones leave.

```
key(user.id) { Profile(user) }   // before: `Profile` kept the states of the last user
```

**`else` with a value, for what can fail.** For a `T?` it stays `??`.

```
let page = Http.get(url) else nil     // a `Page?`
let count = read(words) else 0        // an `int`
```

**Lists and maps can hold a `T?`.** What gives `nil` for "not there" gives `nil` for an element that is `nil` as well.

```
let marks: [int?] = [80, nil, 92]
```

**`fixed` writes a number the same way everywhere**, for a file, an address or a `worker fn`. `show` stays the one for people, in the way of their
phone.

```
(3.14159).fixed(2)   // "3.14"
```

## Words

**One word for each thing.** `across` and `down` are the two directions, `x` and `y` are numbers along them, `start`, `end`, `top` and `bottom` are
sides. `drip fix` changes these.

| Before | Now |
|---|---|
| `Way.Sideways`, `Way.Upright` | `Way.Across`, `Way.Down` |
| `look { move: 5 }` | `look { move_x: 5 }` |
| `look { move_down: 5 }` | `look { move_y: 5 }` |

**`drag.x` and `drag.y` always say how far the part is from its own place.** A drag that goes across has a `y` of 0. A new `.Both` follows the finger
in both directions. Which place it rests at is said with the place, not with its number in the list, as `on drag.end` always did.

```
let drag = drag(.Upright, rest: [0, 72], at: 1)     // before
let drag = drag(.Down, rest: [0, 72], place: 72)    // now
```

**A line in a list that begins with a case is the next one.** Before, it was read as part of the line above.

```
[
  .Monday
  .Tuesday
]
```

**An input can't have a name that the language needs**, such as `in`. Before, it could be written and never read.

## What stays

- `state` inside an `if`: make a view of that branch, or put it into a view inside `key(..) { }`. A state that comes and goes with a branch would lose
  its value where nobody expects it.
- `T!` doesn't become a `T?` by itself. `else nil` says it, so that a lost mistake can be seen in the code.
