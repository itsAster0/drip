# Types

```
type StopId = new text

type Stop {
  key id: StopId
  name: text
  minutes: int = 0
  note: text? = nil
}

enum Load {
  Waiting
  Done(stops: [Stop])
  Failed(why: text)
}

fn renamed(stop: Stop, name: text) -> Stop { Stop { ..stop, name } }
```

- `StopId("a")` makes one and `id.raw` gives the text back. A `StopId` and a `text` can't stand in for each other.
- `key` names the field that tells records apart. There is one at most and it can't change. `stops.find(id)` looks it up. `first_name: text as "firstName"` has the second name in JSON, and so has a case: `AtRisk as "at_risk"`.
- Fields with a default can be left out. `Stop { id, name }` is short for `Stop { id: id, name: name }`, also after `..stop`. On lines of their own, fields need no commas. `let { id, name } = stop` takes them out again.
- In a `match`, `.Failed("")` fits only this value. `if let .Failed(why) = load { }` asks for one case. A branch that gives a value is one expression, or leaves with `return` or `fail`.
- There is no `any`. Lists and maps can hold a `T?`, as in `[int?]`. A `T??` is just a `T?`. When something can be missing in two ways, two `else` in a row are often enough: one for `stops.find(id)`, one for its `note`. When others have to tell the two apart, make an `enum`.

## Records are shared, lists are values

```
fn rename_in_copy(stops: [Stop], i: int) -> [Stop] {
  var copy = stops
  copy.push(Stop { id: StopId("new"), name: "New" }) // only in `copy`
  let stop = copy.get(i) else { return copy }        // it may be too short
  copy[i] = Stop { ..stop, name: "Other" }           // only in `copy`
  return copy
}
```

- A record can be in several places, and changing it in one changes it in all. **A copied list holds the same records.** `==` on records asks if they are the same record. Everything else compares by value, lists in order. `value type Point { x: num, y: num }` is for what has no life of its own, such as a place or a price. `==` compares what is inside, and nobody can set a field: write `Point { ..p, x: 1 }`. Its fields hold only values, so no record of a `type` and no function. It has no `key`, and can't be the key of a map.
- Only the file that declares a type can set its fields. Only a `var`, a state or a record's field can change. An input can't.
- `rule back > leave, "Come back after you leave"` among the fields is looked at whenever a record is made, so that gives a `T!`: `let trip = Trip { leave, back } else fail`. Its fields can't be set later: write `let other = Trip { ..trip, back } else fail`. Only in a `let` of a file it needs no `else`, because the build looks at it.

## Numbers and text

- `int` has 64 bits. Too large, or `div` by zero, is a bug. `1.0 / 0` is infinity. `/` gives a `num`, `div(a, b)` an `int`, rounded down: `div(-7, 2)` is `-4`. Rounded up it's `ceil(a / b)`. `%` takes the sign of the right side.
- Built in: `min` `max` `abs` `round` `floor` `ceil` `div` `sin` `cos` `ln` and `n.is_whole`. `"12.5".num()` and `"12".int()` can fail, as for what people type.
- `tr("{n} stops", one: "One stop")` is a text in the user's language, and has to stand right there. `drip texts app.drip hi` writes `texts/hi.txt`.
- For people write `n.show()`, `share.show(.Percent)`, `day.show()` or `t.show()`, as in `1,234`, `76%`, `24 Dec 2026` and `18:45`. A plain `"{n}"` is for servers, and `price.fixed(2)` for a server or a file that wants two places: `3.50` on every phone.
- `\{` writes a brace, `\"` a quote, `\n` a new line and `\u{915}` a character by its number. `text.len` counts Unicode characters, so some emoji count as more than one. Text has `has`, `find`, `starts`, `ends`, `split`, `slice`, `replace`, `repeat`, `pad`, `lower`, `upper`, `trim` and `codes` (`lower`/`upper` cover Latin with accents, Greek and Cyrillic; `"a-b".replace("-", "+")`, `"ab".repeat(3)`, `"7".pad(2, "0")` or `end: true`), and `character(97)` is `"a"`.
- `name.slice(0, min(8, name.len))` takes up to eight characters. Asking for more than the text has is a bug.
## Lists and maps

`push` `insert` `remove` `clear` `len` `get` `find` `has` `count` `sum` `min` `max` `sort` `filter` `map` `slice` `join` `reverse`

- `get` `find` `min` `max` give a `T?`, `count` an `int`, `sum` a number, `has` a `bool`. `sort` `filter` `map` `slice` `reverse` give a new list.
- `xs[3]` is a bug when it isn't there, `xs.get(3)` gives a `T?`. `m["a"]` always gives a `V?`. In a `[text: int?]` that is `nil` for a `nil` too, and `m.has("a")` says if the key is there. `sort` puts `nil` first.
- A map keeps its order. Its keys are `int`, `text`, an `enum` without values, or a `new` type of these.

## Time

- `Clock.now()` gives the current `time` without a pause, so `state began = Clock.now()` works too. `Clock.zone()` gives the phone's `Zone`. `time - time` gives a `duration`, and `d / 1ms` (or `/ 1s`, `/ 1m`) a `num`. With a zone: `t.date(in: zone)` gives the `date` and `t.time_of_day(in: zone)` the `duration` since midnight. `"2026-12-24".date()` and `"2026-12-24T18:45:00Z".time()` can fail, and `"{t}"` writes them like that. From a number it's `Clock.epoch() + n * 1ms`, or `* 1s`.
- For a timetable, `day.plus(days: 1)` is tomorrow and `day.plus(days: -1)` is yesterday. `day.days_until(exam)` counts calendar days and goes negative after the exam. A clock change can make a day shorter than `1d` (24 hours).
- `day.weekday() == .Monday` checks the day. `day.weekday().show()` writes its name, `show(.Short)` the short name, and `Language.first_weekday()` tells you which day starts the week on this phone.

## For any type

```
type Page<T> { items: [T], next: text? }

fn unique<T: Equal>(xs: [T]) -> [T] {
  var seen: [T] = []
  for x in xs {
    if !seen.has(x) { seen.push(x) }
  }
  return seen
}
```

A `T` can be kept, passed on and given back. Calls don't write `<T>`: give the type on `let`, as in `let stops: [Stop] = json.decode(body) else fail`. For more, ask for `Equal` (`==`), `Order` (`<` and `sort`), `Key` or `Save`. Types have these by themselves, and there are no others.
