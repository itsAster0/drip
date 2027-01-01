# The language, version 1 draft

23 December 2026. What is built so far is in the plan. How it works inside is in [design.md](design.md), the order of work
in [plan.md](plan.md), and what waits for a second version in [later.md](later.md).

Three rules decide the rest:

1. **One way to do each thing.**
2. **If it can go wrong, you see it in the code.**
3. **The build finds the mistake, not the user.**

## A whole screen

```
use http
needs Http("vtop.vitap.ac.in")

type Course { key id: text, name: text, attended: int, total: int, pinned: bool = false }

saved source courses: [Course] = fetch_courses()

fn fetch_courses() -> [Course]! {
  let page = Http.get("/attendance") else fail
  return [Course { id: "a", name: page.body, attended: 9, total: 12 }] // a real one reads more out of the page
}

fn percent(c: Course) -> int {
  if c.total == 0 { 0 } else { div(c.attended * 100, c.total) }
}

fn pin(course: Course) {
  course.pinned = !course.pinned
  Http.post("/pin", form: ["id": course.id, "pinned": "{course.pinned}"]) else undo
}

view CourseRow(course: Course) {
  state open = false

  column(pad: 12, gap: 4) {
    tap { open = !open }
    row(justify: .between) {
      text(course.name, bold: course.pinned)
      text("{percent(course)}%")
    }
    if open {
      text("{course.attended} of {course.total} classes")
      button(if course.pinned { "Unpin" } else { "Pin" }) { pin(course) }
    }
  }
}

screen Attendance() {
  column(gap: 12, height: .fill) {
    if courses.loading { text("Loading") }
    if let err = courses.error { text(err.message) }
    list(courses.value) { course => CourseRow(course) }
    button("Refresh") { courses.refresh() }
  }
}

test "an empty course is 0 percent" {
  check(percent(Course { id: "a", name: "A", attended: 0, total: 0 }) == 0)
}
```

## Files

- One file is one module, named after the file. `use vtop` gives `vtop.read_courses()` whether the file is
  `vtop.drip` or `login/api/vtop.drip`. Moving it keeps its name in the module, in releases and in saved values.
- Start at the file and go up to the nearest folder with `main.drip`, `app.drip` or a `plugins` folder. Stop at the
  repository root or the user's home. Without such an app, use just the file's own folder.
- Every app file needs a different name, even an unused one. An app file wins over a plugin of the same name,
  so moving it into a folder can't change what a `use` means. Plugins stay in `plugins/name.drip` or `plugins/name/name.drip`.
- A repository with `plugins/` and no `.drip` file at the top can also be a plugin collection. Checking a plugin
  alone or reading its docs leaves unrelated examples out, since they can belong to different apps.
- Drip skips folders beginning with a dot, `plugins`, `texts`, `release`, `native`, links, other repositories and
  folders with their own `main.drip`, `app.drip` or `plugins` folder. It skips simple folder names in the parent's `.gitignore`
  so the editor can leave out builds without running Git on every change.
- Everything is private to its file unless it has `pub`.
- Modules can't use each other in a circle.
- A line break ends a statement. A line goes on when it ends with an operator, a comma or an open bracket,
  or when the next one starts with `.name` (with a small letter), `?.` or `else`. A line that starts with `.Name`
  (with a capital letter, a case of an `enum`) begins a new item or statement, in lists, calls, maps and blocks as well as `match`.
  For a `.name` with a small letter (such as `.accent` or `.small`) to begin a new item, end the line above with a `,`.
- Short statements can share a line, with two spaces between them: `a()  b()`.
- `//` starts a comment. `///` describes the thing below it, and the editor shows it.
- Values and functions are `lower_case`. Types, views, screens and effects are `Capital`.

## Types

| Type | Holds |
|---|---|
| `int` | Whole numbers, 64 bits |
| `num` | Decimals, 64 bits |
| `bool` | `true` or `false` |
| `text` | Text that never changes |
| `[T]` | A list, counted from 0 |
| `[K: V]` | A map that keeps its order. Keys are `int`, `text`, a plain `enum`, or a `new` type of these |
| `T?` | A `T` or `nil` |
| `T!` | A `T` or an error. Only as the result of a function |
| `type` | A record with named fields |
| `value type` | [The same](#records-that-are-values), but like a number: nobody can change one, and `==` compares what is inside |
| `enum` | One of several cases, each with its own values |
| `(A, B) -> C` | A function. See [Functions as values](#functions-as-values) |
| `type CourseId = new text` | A `text` that can't be mixed up with another `text` |
| `duration` | A length of time: `300ms` `5s` `2m` `1h` `1d` |
| `time` | A moment |
| `date` | A day, without a time zone |
| `private T` | A `T` that stays out of logs, traces and replays |
| Handles, such as a `Session` | Something that a plugin keeps open |
| `Image` | The name of a picture in a file |

Types are written on records, function inputs and results, and values that start empty, such as `[]` or `nil`. The
compiler works out the rest, so `saved dark = false` is a `bool`. There is no `any`.

- **Lists and maps can hold a `T?`**, as in `let marks: [int?] = [80, nil, 92]`. A `T??` is the same as a `T?`: something is there or it isn't. Nobody writes
  the second `?`, and for a `T` that is an `int?`, a `T?` is an `int?` too.
- So what gives `nil` for "not there" gives `nil` for an item that is `nil` as well: `xs.get(i)`, `xs.min()` and `m[key]`. Whether a map has a key says
  `m.has(key)`.
- An `enum` has at most 256 cases.

### Types of your own from others

`CourseId("AP1")` makes one and `id.raw` gives the text back. Without that, neither can stand in for the
other. It costs nothing while running. A bare number is never a `duration`, so `wait(300)` doesn't build.

`time - time` gives a `duration`. A `time` becomes a `date` only with a time zone: `t.date(in: zone)`. `t.time_of_day(in: zone)` gives the `duration` since midnight on that clock, from `0ms` to before `24h`.

- `day.plus(days: 3)` goes forward three calendar days, `day.plus(days: -1)` back one. A calendar day can last more or less than 24 hours, so `day + 1d` doesn't build.
  `day.days_until(other)` gives an `int`, negative when `other` comes first.
- `day.weekday()` and `Language.first_weekday()` give a `Weekday` (`.Monday` through `.Sunday`). Its `show()` and `show(.Short)` use the phone's names.
- `"2026-12-24".date()` is a `date!`, and `"2026-12-24T18:45:00Z".time()` a `time!`, so a text that is none is an error and no bug. A time ends with
  `Z` or an offset such as `+05:30`, `+0530` or `+05`, the seconds and what is after them can be left out, and a space can stand for the `T`.
- `"{day}"` and `"{t}"` are written like that, a time always in UTC, and with three digits after the seconds when it isn't a whole one:
  `2026-12-24T18:45:00.250Z`. A year outside of 0 to 9999 has a sign and six digits.
- `Clock.epoch()` is the beginning of 1970 in UTC. So a number of milliseconds becomes a time with `Clock.epoch() + n * 1ms`, one of seconds
  with `n * 1s`, and `(t - Clock.epoch()) / 1ms` is the way back.

### Numbers

- An `int` becomes a `num` by itself. The other way needs `round`, `floor` or `ceil`.
- `/` always gives a `num`. `div(a, b)` gives an `int`. `%` takes the sign of the right side.
- `div` rounds down, also below zero: `div(-7, 2)` is `-4`. So `div(a, b) * b + a % b` is always `a`. `ceil(a / b)` rounds up.
- An `int` that gets too large, or `div` by zero, is a bug.
- `min` `max` `abs` `round` `floor` `ceil` `div` `sin` `cos` `ln` and `n.is_whole` are built in. `sin` and `cos` take radians, `ln` is the natural logarithm, and they give the same result on every phone.
- `num` follows the usual rules of IEEE 754, so `1.0 / 0` is infinity.
- `"12.5".num()` is a `num!` and `"12".int()` an `int!`, so a text that is none, or too large a number, is an error and no bug. The `num` is the
  closest one there is. `-3e8`, `+7`, `.5` and `5.` are numbers, and nothing with a space, a `,` or a word in it is one.

### Text

- `"Hello {name}"` puts values in. `\{` writes a brace, `\"` a `"`, `\\` a `\`, `\n` and `\r` the two ends of a line and `\t` a tab.
- `\u{915}` is the character with this number, `क`. It has 1 to 6 digits from 0 to F, and a number that no character has is a mistake.
- `+` doesn't join text. Use `"{a}{b}"` or `parts.join(", ")`.
- A `num` in a text has the fewest digits that read back as the same number, and never an exponent: `1.5`, `0.1`,
  `100000000000000000000`. A whole one has no point: `"{2.0}"` is `2`. Zero can be `-0`, and
  what isn't a usual number is `NaN`, `inf` or `-inf`.
- A `duration` in a text looks as in the source, with the largest unit that leaves nothing over: `90s`, `1500ms`, `0ms`.
- `sort` keeps equal items in their order. A `num` that isn't a number comes last.
- `<` and `sort` compare texts by the numbers of their Unicode characters. So `Z` is before `a`, and `é` after `z`. The order of a
  language is for a plugin.
- `"a, b".split(", ")` gives the parts. Without it in the text that is the whole text, and `split("")` gives each character.
- `"milk".find("l")` gives the place where it first starts, or `nil`, and `has` only whether it's there. `"milk".starts("mi")` and
  `"milk".ends("lk")` check the start and end. `"milk".slice(1, 3)` gives the characters 1 and 2. When one of them isn't there, that is a bug.
- `"ab".repeat(3)` repeats a text (`0` gives `""`, below `0` is a bug). `"a-b".replace("-", "+")` replaces every match from the start
  without looking again at what it put in (an empty first text is a bug). `"7".pad(2, "0")` fills at the start (or at the end with
  `end: true`) up to that many characters, with a space by default; a fill that isn't one character is a bug.
- `" Café ".trim()`, `"Café".lower()` and `"Café".upper()` change case for Latin with accents (including Vietnamese), Greek and Cyrillic, leaving other letters and multi-character pairs (such as `ß`) as they are.
- `"aé".codes()` gives the number that Unicode has for each character, `[97, 233]`, and `character(233)` the character with a number, `é`. One that no
  character has is a bug, as for a place in a list. A list of numbers is the quick way through a long text: any place in it is found at once, and a
  number is compared faster than a text.
- `tr("Hello {name}")` is a text that has [translations](languages.md), with forms for one and many. `n.show()`, `day.show()` and
  `t.show()` [write as the user's language does](languages.md#numbers-dates-and-times).
- `n.fixed(digits)` writes an `int` or `num` with `digits` places after `.` (0 to 15), always using `0-9`, `-` and `.` with no groups,
  rounding half away from zero and never writing `-0.00`. It works everywhere, also in a `worker fn`, a file `let` and a `rule`.
- `text.len` counts Unicode characters. Some emoji are made of several, so they count as more than one.

### Lists and maps

**A list or a map is a value, like a number.** After `var ys = xs`, changing `ys` never changes `xs`. Nothing is copied
until one of them changes.

- `xs[3]` is a bug when it isn't there. `xs.get(3)` gives a `T?`.
- `m["a"]` always gives a `V?`.
- `[]` is an empty list and `[:]` an empty map.
- Only a `var`, a state or a record's field can change: `items.push(x)`. An input can't, so a function that changes a
  list gives the new one back.
- A change copies the list when it's in a state or a record. So a loop with many changes takes a `var` and puts it back once
  after it. `drip check` warns about one that doesn't (`W08`).
- `==` compares what is inside, in order.
- Built in: `push` `insert` `remove` `clear` `len` `get` `find` `has` `count` `sum` `min` `max` `sort`
  `filter` `map` `slice` `join` `reverse`.
- `cards.sum(.likes)` is short for `cards.sum(c => c.likes)`.

### Records

- `Item { id: 1, name: "Milk" }`. Fields with a default can be left out. Commas can be line breaks.
- `Item { id, name }` is short for `Item { id: id, name: name }`. `drip fmt` writes the short one.
- `let { attended, total } = course` takes two fields out by their own names, in a function or a view. `course` is worked out once. Another name, or a
  field of a field, is a `let` of its own. What can be `nil` or fail has its `else` after it: `let { total } = load() else fail`.
- A record can be in several places. Changing it in one changes it everywhere. **That also holds for a copied list:** it is a
  new list of the same records. To change one only in the copy, put a changed copy of it there:

```
var draft = courses
draft[0].name = "New"                          // also changes it in courses
draft[0] = Course { ..draft[0], name: "New" }  // only in draft
```

- **Only the file that declares a type can set its fields.** Others read them and call that file's functions:
  `vtop.pin(course)`. So a screen can't change fetched data by accident.
- `Item { ..old, count: 2 }` makes a changed copy.
- `key id: text` marks the field that tells records of this type apart. A type has one at most, and it
  can't change. `courses.find("AP1")` then looks it up directly. See [Sources](#sources).
- `first_name: text as "firstName"` has the second name outside of the app, such as in JSON, and so has the case `AtRisk(days: int) as "at_risk"`. A
  default comes after it: `kind: text as "type" = "new"`. In the app, and in what a `saved` keeps, only the first one counts. No two fields can have the
  same name outside.
- `==` on records asks whether they're the same record. Everything else compares by value, also [records of a `value type`](#records-that-are-values).

### Records that are values

```
value type Point { x: num, y: num }

let a = Point { x: 1, y: 2 }
let is_same = a == Point { x: 1, y: 2 }  // true
let b = Point { ..a, x: 3 }              // a changed copy
```

- **Two of them are equal when all in them is.** `points.has(Point { x: 1, y: 2 })` finds one that was made somewhere else.
- **Nobody can set a field**, not even its own file, and a list in one doesn't change either. So whoever gets one keeps it as it is, and a copied
  list has nothing to do with the old one.
- A field holds only values: numbers, texts, `bool`, times, dates, an `enum`, lists, maps, a `T?`, `new` types and other value types. A record of a `type`
  can't be in one, not even inside of an `enum`, and neither can a function or a handle.
- With a `rule`, making one gives a `T!`, as for [every type](#rules).
- What an app has saved stays when `value` is written before a `type`, or taken away. JSON, sources and native code get the same as for a `type`.

| Question | Decision | Why |
|---|---|---|
| When is it the right one? | For what has no life of its own: a place, a size, a price with its currency, a range of days | A course that somebody pins is the same course before and after. Two prices of ₹5 are the same price |
| Can it have a `key`? | No | A `key` says which one it is, also after a change. Two values with the same inside are the same one |
| Can it be the key of a map? | No, as for an `enum` with values | Keys of a map are one number or text, also in JSON and in what is saved. `"{p.x}, {p.y}"` or a `new int` does it |
| In a source? | A new answer takes the place of the old one. `changed` goes through a list by `key`, so it needs records of a `type`, and these count as changed when a value in them is another one | Nobody holds on to a value to see it change |
| Can it be for any `<T>`? | No | `T` could be something that changes. It comes when somebody needs it |
| A number that isn't one, `NaN`? | Not equal to itself, so a value with it in isn't either | As everywhere. Otherwise, one would see if two are the same in memory |
| `==` on something with a `private` field? | It gives a `private bool` | As for a list with something private in it |

### Rules

```
type Outing {
  leave: date
  back: date
  note: text = ""
  rule back > leave, "Come back after you leave"
  rule note.len <= 200, "At most 200 letters"
}

let outing = Outing { leave, back } else err { return say(err.message) }
let longer = Outing { ..outing, back: later } else fail
```

- **Making a record of a type with a `rule` gives a `T!`**, also a changed copy. The error has the text of the first rule that is broken.
- **Its fields can't be set later**, not even in its own file: a changed copy looks at the rules again. So whoever gets an `Outing` never has to look. A field that
  holds another record can still change inside. A rule that names such a field belongs into the type of that record.
- A rule names at least one field, and its text belongs to the first one: a form shows it there. The text stands right there, because translators
  get it as if it was in a `tr("..")`. It can hold a field, as in `"At most {MOST} letters"`, or be a `tr("..", about: "..")`.
- A rule sees the fields, each `let` of a file, and functions that only work something out. It can't read a state or pause: what is right now would be wrong later.
- **In a `let` of a file such a record needs no `else`.** The build makes it, so a broken rule there is a mistake of the build. That is the place for samples, for tests
  and for the first value of a `state`.
- What the phone saved under an older rule comes back as it is. A new rule says what can be made from now on, so nobody loses anything to it, and
  `drip release` has nothing to say. The next changed copy says what is wrong.
- `json.decode` fails with the text and the place. Native code can get such a record, but not give one.
- A type with `<T>` has no rules. A field can be called `rule`.

| Decision | Reason |
|---|---|
| A `T!`, and no `is_valid` to ask | Nobody can forget it, and the message is there where it's needed. With `else` it's handled like anything else that can fail |
| The fields can't be set | Between two that belong together, such as `leave` and `back`, the record would be wrong, and every screen that shows it would see that |
| One text, of the first rule that is broken | For a person one thing to do is enough. A form looks at each rule by itself, see `rules` in a [`Shape`](#functions-made-from-a-type) |
| `==` is still about the same record, unless it's a `value type` | A rule that somebody adds must not change what a comparison far away means |
| A saved value isn't looked at when it's read | It would have to go, or the app couldn't start. A wrong date in an old draft is better than no draft |

## Names

| Word | Meaning |
|---|---|
| `let` | Never changes. Only the fields of a record it holds still can. Inputs of functions work the same way |
| `var` | Can be set again. Only inside a function |

**A `let` outside a function is worked out once.**

- The build works it out. **A bug in it is a mistake of the build,** and so is one that never ends. It can't pause, change anything or read state.
- A plain value, such as a number or a short text, then stands wherever it's used. A list, a map, a record or a function is made when the app starts, before the
  first value of any state. Work that takes long there makes the start slower.
- Everyone gets the same one. So a record in it that somebody changes is changed for all, until the app closes. For something that should
  stay or that many places change, a `state` says it better.
- When a new version comes while the app runs, it stays as it is, with the changed records, as long as the new version would make the same.

A name can't hide another one in the same function.

## State

| Word | Lives | Who can change it |
|---|---|---|
| `state` in a file | Until the app closes. With `pub`, other files can read it | That file |
| `state` in a view | While that view is on the screen. In a `list` it follows its item. A row or a loop has none itself | That view |
| `saved` | On the phone, after the app closes. See [Saved values](#saved-values) | The file, scope or view that has it |
| `source` | As `state`, or as `saved` with `saved source` | The fetch, and that file |

- Drawing never changes state. Only events do.
- Another file can read `pub state` but not set or change it.
- `state count = 50 for query` starts again at 50 when `query` changes. A field that starts with a saved name
  is `state name = profile.name for profile.name`. Several can start again together. When a new `otp` comes, the typed code and
  the message under it are gone, and drawing again for any other reason keeps them:

```
view OtpField(otp: Otp) {
  state code = "" for otp
  state problem: text? = nil for otp

  input(value: code) { new => code = new }
  if let why = problem { text(why, .bad) }
}
```

## Saved values

```
saved dark = false                       // the whole app
saved recent: [Search] = []

scope Account(key number: text) {
  saved pinned: [CourseId] = []          // one for each account
}

screen Marks() in Account {
  saved filter = Filter.All              // this screen
}

button("Dark") { dark = !dark }          // nothing else to do
```

- **Setting it saves it.** The next time the app opens, it has that value before the first screen is drawn.
  There is no load, no save, no JSON and no loading state.
- The name is the key. The file, the scope's `key` and a screen's inputs are part of it, so two never clash.
  See [In a screen or a view](#in-a-screen-or-a-view).
- Everything that one event changes is saved together, or not at all. It's written soon after the event, and
  at the latest when the app goes to the background. An event that pauses is saved up to each pause, because the screen and other
  events see that already. So what comes back after a crash is what was on the screen.
- Only records that changed are written, not the whole list.
- Each `saved` stands alone. A record that is in two of them comes back as two, so keep it in one, and only its id in the other.
- **A value with something `private` in it is sealed** by the phone's secure store before it goes into the file, all of it. Nothing
  else is different. On another phone it can't be opened, and then it's as if it was never saved. A scope with a private `key` can't
  have a `saved`, because the file finds a value by its key.
- By default the phone may clear the answer of a `saved source` when it's short of space, because it can be fetched again. Use
  `saved(in: .device) source`, `saved source in .device` inside a `scope`, or `saved source in .device` in `app.drip` (nearest wins) for
  answers that must stay when the cache is cleared. Plain `saved` values and answers in which the user set something are never cleared.
- `saved(in: .cache)` may be cleared by the phone too, and then has its first value again. `saved(in: .device)` stays out of backups.
  A later release can [change the place](saved.md#where-a-value-is-kept) for any `saved` or `saved source`, and nothing is lost.
- Text, numbers, records, enums, lists and maps can be saved. Functions and handles can't, and the build says
  so.
- `Account.forget("23BCE0001")` removes everything saved for that account.

### In a screen or a view

```
view StopRow(stop: Stop) {
  saved open = false                       // one for each stop, by its `key`
}

view Section(key title: text, body: view) {
  saved open = true                        // one for each title
}
```

- **A screen** has one value for each set of its inputs. A record counts by its `key`, and a function doesn't count. An input that is neither
  a record with a `key` nor something that can be the key of a map doesn't build.
- **A view** goes by the records among its inputs that have a `key`, and by the inputs with `key` in front. The other inputs change nothing
  about whose value it is. In a `list`, a view with a `saved` and without any key doesn't build. Elsewhere, all that are drawn share one value.
- Two views with the same key show the same value, and setting it in one changes both.
- The first value is worked out where the line stands, so it can use the inputs. It isn't on the phone until an event sets it, so a later
  release can begin with something else.
- Its name for the phone is the file, the view and its own: `home.StopRow.open`. `was` gives it a new one, and a view with another name
  stops the release.
- In a view with a type to fill in, each concrete type gets a key of its own, such as `home.Pick<int>.chosen` in `home.Pick<int> saved`.
- `saved note = "" for version` starts again when `version` changes, also across a restart. `version` has to be saved and compared;
  a record with a `key` counts by its `key`, and one of a `value type` by what is inside.

### When an update changes them

- A new field with a default needs nothing, and neither does a field that is gone. A default that reads a state gets what that one starts with,
  because the values from before are read first.
- Any other change of a saved type doesn't pass `drip release`. Give the new value a new name, and make it from the old one.
- **For a new name, say the old one: `saved per_week = false was weekly`.** The value goes along, and the old line goes at once. It's the same for a
  `saved source` and for a scope: `scope Account(key id: text) was User { }`. From another file it's `was app.weekly`.
- **For another type, say the old one too, and how the new value comes from it:**
  `saved theme: Theme = .Light was dark: bool => if dark { .Dark } else { .Light }`. It sees only the old value, and may do nothing but
  work something out. Several names can be there, each with its type or without: `was look, dark: bool => ..`. When it has a bug, the new
  one has its first value and the old one stays for the [next try](saved.md#a-new-type).
- **A type with a new name says the old one too, `type Task was Todo { .. }`,** when a view with a type to fill in saves something for it. The same goes for an `enum`.
- A `saved` that is gone, or has another name, file or scope, stops the release until you say that it may be lost. Then it also
  leaves the phone, once no release there can still read it.
- Each release lists what it saves, and the build compares that with every release ever sent, because a phone can still
  hold what an old one saved.

### When the phone closes the app

A phone closes apps in the background to free memory. After that, the open screens, their `state` and how far
they were scrolled come back too. When the user closes the app, only `saved` stays, unless [a job runs](native.md#an-engine-without-a-screen): then the app stays as it is until that is over.

## Choices and loops

```
if a && !b { } else if c { } else { }

match load {
  .Failed(why) => show(why)
  _            => {}
}

for item in items { }
for item, i in items { }
for i in 0..10 { }            // 0 to 9
for i in down(10, 0) { }      // 9 to 0
while waiting { }
```

A condition has to be a `bool`. A `match` has to cover every case.

```
let advice = match standing {
  .AtRisk(n) if n > 10 => "Attend all of them"
  .AtRisk(n) => "Attend {n}"
  .Safe(0) => "Just enough"
  .Safe(n) => "Can skip {n}"
}

if let .AtRisk(n) = standing { warn(n) }
```

- The first case that fits counts. With an `if`, it fits only when that is true.
- `.Safe(0)` fits only this value. A number, a text, `true`, `false`, `nil`, a length of time or a case can stand there.
- **A case with an `if` or such a value doesn't count as covered,** because it may not fit. So `.Safe(n)` or `_` has to follow.
- `if let .AtRisk(n) = standing` asks for one case. `else` takes all others.

After `if`, `while`, `for` or `match`, the first `{` always starts the branch. A call there that takes a block needs
brackets: `if (ready { load() }) { }`.

`if` and `match` give a value when every branch is one expression:

```
let advice = if must > 0 { "Attend {must}" } else { "Can skip {spare}" }
```

Each branch takes the same short forms as the whole choice, so `pad: if big { 12 } else { 6 }` gives two sizes.

## Nothing and errors

Both use `else`:

```
let note = item.note else { return }          // T?
let page = Http.get(url) else err { return }  // T!
let cached = Http.get(url) else nil           // T?
let count = item.name.int() else 0            // T
let name = item.nickname ?? item.name
let mentor = student.mentor?.name ?? "None"

if let note = item.note { text(note) }        // in a view
```

- `else` with a block, `else fail` or `else undo` comes after the value of a `let` or an `=`, or after a call on its own line. Its block has to leave
  with `return`, `break`, `continue` or `fail`.
- `else` with a value stands after anything that can fail (`T!`), with the precedence of `??`. The fallback is worked out only when the left side failed, and the error is dropped.
  When the fallback is `nil` or a `T?`, the result is `T?` (or stays `T?` if the good value is already `T?`); otherwise it fits `T`.
  `else name { }` stays the block with the error's name, while `else Name { .. }` (with a capital letter) is a record.
  In `if let page = Http.get(url) else nil { }`, the `{` starts the `if` block; parentheses such as `if let page = (Http.get(url) else fallback) { }` work too.
  On a `T?` use `??`, not `else` with a value; on a `T!` use `else`, not `??`.
- `student.mentor?.name` looks inside only when it's there, and gives a `T?`. It's short for `if let x = student.mentor { x.name } else { nil }`.
  What comes after the `?.` is left out when there is no mentor, also the inputs of a call: `student.mentor?.name.upper()`. A field that is a `T?` itself
  doesn't become a `T??`.
- `?.` is for reading and calling. It can't be set, a value that is always there doesn't take it, and what can fail is handled before it.
- `fail("why")` ends a function that gives a `T!`. When its errors have a kind, that is `Other(.Failed("why"))`.
  A name or a call giving text works too. `fail(if offline { .Offline } else { reason() })` converts only the text branch, so the other keeps its kind. The same goes for `match`.
- `let page = Http.get(url) else fail` hands the error to the caller as it is. After `else err { }`, `fail(err)` does the
  same, so being offline stays `.Offline`. `fail(err, "Couldn't load your marks")` keeps the kind and changes the message. A new text alone, as in
  `fail("Couldn't load your marks")`, builds with a warning there, because it loses the kind.
- **An error is expected**, such as no network, and has to be handled.
- **A bug is a mistake in the code**, such as `xs[99]`. It stops that event, undoes the state it changed
  since its last pause and reports the line. An app can [hear of it](native.md#the-log-and-bugs) with `answer Bugs`.

### Kinds of errors

An error is an `enum`. A plain `T!` uses the built-in `Error`: `.Offline` `.TimedOut` `.Denied` `.Full` and
`.Failed(message)`, which is what `fail("why")` makes. A function with reasons of its own names them:

```
enum LoginError {
  WrongPassword "VTOP didn't accept your password"
  CodeExpired "That code has expired"
  Other(Error)
}

fn sign_in(login: Login) -> Session!LoginError {
  let page = Http.post(url) else fail        // becomes Other
  if is_rejected(page) { fail(.WrongPassword) }
  return read_session(page)
}

let session = sign_in(login) else err {
  if err == .WrongPassword { rejected = true }
  show(err.message)
  return
}
```

- `err.message` always works. A case without a text uses the message of the error inside it.
- `else fail` passes an error on when the kinds are the same, when the function gives a plain `T!`, or when its
  `enum` has a case that holds an `Error`. Otherwise it doesn't build.
- A `match` on an `enum` from the engine or a plugin needs a `_`, because a newer engine can add a case.

What must not be done twice, such as an order, can be sent again only when the first try surely had no effect. The kind says so,
and every plugin has to keep to it:

| Kind | When | Its effect | Why |
|---|---|---|---|
| `.Offline` | No connection could be made | Surely none | Nothing was sent. A connection that breaks later is `.Failed` |
| `.Denied` | The phone, the user or `needs` said no before it began | Surely none | The work was never started. A server that says no has answered, and that is no `.Denied` |
| `.Full` | The phone has no space for it | Surely none | Half of it is taken away again before the script hears of it |
| `.TimedOut` | No answer came in time | Maybe | The request may have arrived, and only the answer is late. `timeout` can't know either |
| `.Failed(message)` | Everything else | Maybe | Also an answer that can't be read, an exception in a plugin, and `fail("why")` of a script |

- When a plugin isn't sure, it gives `.TimedOut` or `.Failed`. A wrong maybe costs a question, a wrong "surely none" a second order.
- A kind that is added later counts as a maybe, because the `_` of an older script knows nothing about it.
- The kind speaks of the call that failed. What a function did before that call is done.
- After a maybe, a script asks the server first, or sends a number of its own with the order that the server knows again. [arrive.md](arrive.md) has an app for each.

### `else undo`

```
fn like(card: Card) {
  card.likes += 1
  Http.post(like_url(card)) else undo
}
```

The screen shows the like at once. If the request fails, `undo` reverses what this event did to state and
ends the event. It only works where an effect can fail.

- **Everything is as if this event had never written, and what others wrote stays.** Two quick likes make 12 out of 10. When one of them
  fails, it's 11, whichever it was and whenever it hears of it.
- `+=` and `-=` say how much more or less, so the others count on without this one. `=` says what it is now: what another event or the server
  set since stays as it is.
- It reverses everything this event changed since it started, also before an earlier pause.
- In a function that the event calls, or in one part of `together`, it does the same: the whole event is taken back and over.
- A `single fn` may have several callers. So there it takes back only its own changes, and the callers get the error. It needs a
  `T!`, and a function that a `single fn` calls can't use `else undo`.
- It can't take back what was sent to the phone or the network.

### `always`

```
state sending = 0

fn send(card: Card) -> nil! {
  sending += 1
  always { sending -= 1 }
  Http.post(like_url(card)) else fail
}
```

**The block runs once when the function around it ends, however that is:** with a value, a failure or a bug, by `else undo`, or because a `timeout` or a
closed screen or scope stopped it. It counts from the line where it stands, and several run last one first.

- It stands right in the body of a function, an `on` or another block that is a function, and not in an `if` or a loop.
- It can change state and tell plugins something. It can't wait, use `else undo`, open or close a scope, or go to a screen or back.
- The result is worked out before it, so `return sending` still counts this one.
- **After a bug**, what changed since the last pause goes back first, and then the block runs. What it changes stays. One that began since that
  pause doesn't run, because what stands before it never happened either.
- **With `else undo`** it runs before all is taken back, and what it changed goes back too. So a count that went up and down is right in the end.
- **Count with `+=` and `-=`**, on a state or on a field of a record. `busy = false` and `count[name] = ..` say what it is now, also for what others did
  meanwhile.
- It doesn't run when the phone ends the app. So don't keep such a count in a `saved`.

## Sources

A `source` is state that is fetched, kept and fetched again when it gets old. It's how anything is cached.

```
source courses: [Course] = fetch_courses()
source marks(course: CourseId): [Mark] = fetch_marks(course)
saved source profile: Profile = fetch_profile() fresh for 6h
```

| Part | Meaning |
|---|---|
| `courses.value` | The last good answer. An empty list or map at first, and `nil` for any other type |
| `courses.loading` | A fetch is running |
| `courses.error` | Why the last fetch failed, or `nil` |
| `courses.updated` | When the last good answer came, or `nil` |
| `courses.is_old` | It is past its `fresh for` |
| `courses.state` | The same as `loading` and `updated`, without showing the source when a view reads it |
| `courses.refresh()` | Fetch again now. While one is running, this joins it |
| `courses.expire()` | Count it as old from now on |
| `courses.get()` | For code without a screen, such as a job: the value if it's fresh, or else a new one. Gives a `T!` |

- The right side gives a `T!`. It runs when a screen first shows the source, not before.
- **Looking without fetching:** `courses.state.loading` and `courses.state.updated` give the same values as `loading` and `updated`, and a view that reads only `state` still draws again when they change, but doesn't show the source, so no fetch begins.
- A failure keeps the old value. `saved` also keeps it after the app closes.
- A source with inputs has one value for each set of inputs: `marks(course.id).value`.
- When no open screen shows it any more, its fetch is cancelled.
- **With a `key`, a new answer is merged.** A record with the same key keeps its place in memory and gets
  the new fields, so views keep their state and only changed rows are drawn. Records that are gone leave
  the list. The same key twice in one answer is an error.
- Fetches run at the same time, as many as are needed. `flow.limited` [limits them](flow.md).
- `on courses.changed { changes => }` runs after a new answer differs from the last. Each change is
  `.Added(new)`, `.Removed(old)` or `.Changed(old, new)`, matched by `key`. The first answer isn't a change.
- A field that the answer leaves out keeps its value. That is how `pinned` can belong to the app alone.

### Getting old

```
saved source courses: [Course] = fetch_courses() fresh for 6h
saved source rates: [Rate] = fetch_rates() fresh for 5m keep for 1d
source seats(bus: BusId): int = fetch_seats(bus) fresh for if boarding { 10s } else { 5m }

fn register(course: Course) -> nil! {
  Http.post("/register", form: ["id": course.id.raw]) else fail
  courses.expire()                        // the list has changed on the server
}

page(courses) { items => list(items) { c => CourseRow(c) } }
if courses.is_old { if let t = courses.updated { text("Updated {t.show()}", .small) } }
```

- **`fresh for 6h`: older than that, and it's fetched again by itself.** The old value stays on the screen until the new one
  is there, so nobody looks at an empty page.
- That happens when it's shown, while it's on the screen, when the app comes back and when the network does. What no
  screen shows, or only one under another, isn't fetched.
- Without `fresh for`, it's fetched once each time the app opens.
- **`keep for 1d`: older than that, and it isn't shown at all.** It's removed from the phone too. Use it when an old answer
  is worse than none. Without it, the answer stays until the phone needs the space, and the ones not used for longest go
  first.
- Both take any `duration`, also one that is worked out from state. It can't pause. Less than a second counts as one second, or
  an answer that is over at once would be fetched without an end.
- After a failure it tries again when the network is back, and otherwise waits longer each time, from 2 seconds up to
  5 minutes. `refresh()` never waits. `expire()` doesn't end the wait, or a server in trouble would hear of every change.
- Each set of inputs has its own age: `seats(a)` can be old while `seats(b)` is fresh.
- When the phone's clock was set back, an answer from the future counts as old.

### Staying connected

```
saved source messages: [Message] = connected { to => follow(to) }
```

- **For what a server sends by itself.** The block opens a connection, asks for everything, says `to.give(all)`, and says it again whenever something has changed.
- All screens that show it share one connection. It ends with the last of them, and when the app goes to the back. It begins again when it's shown,
  so it always asks for everything first.
- When it breaks off, the last value stays and `is_old` is true. It tries again like any source.
- `connected` is the whole right side. Such a source has no `fresh for` and no `get()`, and `refresh()` begins it again.

[sources.md](sources.md#sources-that-stay-connected) has the rest, with the reasons.

## Scopes

A `scope` holds everything that belongs to one account, one semester or one document.

```
scope Account(key number: text) {
  saved source semesters: [Term] = fetch_semesters()
}

scope Semester(key term: TermId) in Account {
  saved source courses: [Course] = fetch_courses(term) fresh for 6h
}

screen Attendance() in Semester { list(courses.value) { c => CourseRow(c) } }
```

- `Account.open("23BCE0001")` opens one, gives it back and closes the one before. `Account.close()` closes it
  and every scope inside it.
- Closing stops its fetches, its events and every `single fn` in it where they wait, and its screens go away. An
  answer that comes later is dropped, also when the same account is open again by then. So nothing has to ask whether
  the same student is still signed in.
- `saved` values are kept apart by `key`. Opening the same account again finds them.
- Only code marked `in Account` can use its names. The compiler works this out for functions without `pub`.
  Elsewhere, `Account.current` gives an `Account?`, and `account.page(path)` calls a function that is
  `in Account`.
- `Account.open("demo") { answer(semesters, demo_semesters) }` fills in sources by hand. The screens don't
  know the difference. Outside tests, `answer` works only there and only for sources.

## Events

A tap is an event, and so is everything that happens outside the screen. `on` handles those:

```
on App.active { visits += 1 }
on App.background { report.send() }
on Push.opened { note => go(push.page_of(note)) }
on every(1s) { now = Clock.now() }
on change(next_class, after: 300ms) { alerts.show(next_class) }

on open { wait(350ms)  warm = true }          // only in a screen or a view
```

- `on back { }` takes the phone's back while it's there, also in an `if` of a screen or a view. See [the phone's back](views.md#the-phones-back).
- At the top of a file, `on` works for as long as the app runs. In a screen or view, it works while that is
  shown, and what it waits for is cancelled after that.
- A tap runs to its end, also when its screen has closed. The state of that screen stays until then.
- `on open` runs once, when the screen or view first shows.
- `wait` counts from the moment that `Clock.now()` gives, and that stays the same until the script waits. So after work that took 30 ms,
  `wait(50ms)` needs only 20 more.
- `wait(until: ..)` waits [for something that is true](#waiting-for-something).
- **`on change` can't change state.** It only brings something outside in step, such as a notification or
  the calendar. So one change never sets off a row of others. It runs once after the event, not while
  drawing.
- `every` waits first, and keeps its rhythm however long the block takes. Of the turns that were missed meanwhile, one comes.
- `after: 300ms` runs once the value stayed the same for that long.
- One `on` never runs twice at the same time. What comes in meanwhile waits in order. `every` and `change`
  keep only the newest.
- An event may pause by itself, so there is no word for starting work without waiting for it. For work that is nobody's event there are
  [effects that are only told](open.md#work-that-nobody-waits-for).
- A plugin says what it sends: `effect Push { on opened: Note }`.
- Work without a screen is a `job`, from a plugin. See [Words that make a name](#words-that-make-a-name).

### Waiting for something

`wait(until: sending < 3)` goes on when this is true, and at once when it is already.

- It looks again when something that the app holds has changed, never by the clock. So `Clock.now()` in it doesn't build.
- Those that wait go on one after another. The one that waited longest looks first, and each sees what the one before changed.
- The condition only reads, and it has to use a state. A `let` of the function stays as it is, so it would wait for ever.
- It has no limit of its own: `timeout(10s) { .. }` around it gives one.
- `drip sim` says `hang` when a test waits for one and nothing is left that could make it true. On a page it says nothing, because a tap could still do it.

## Several things at once

```
let marks, exams = together(fetch_marks(id), fetch_exams()) else err { return }
```

Each part has to give a `T!`, and its inputs are worked out before any part starts. They all start at once, and the first
failure cancels the others. This is the only place where `let` takes several names.

```
let marks = timeout(5s) { fetch_marks(id) } else err { return }
```

`timeout` does the same with the clock. When the block takes longer, it fails with `.TimedOut` and whatever it still waits for is
cancelled. What it changed before that stays, as after any other failure. A `single fn` in it goes on, because others may wait for it too.

## Functions

```
fn area(w: num, h: num = 1.0) -> num { w * h }
fn first<T>(xs: [T]) -> T? { xs.get(0) }

let size = area(2, h: 3)                      // = 6
let liked = cards.filter(c => c.likes > 0)
```

- A body with one expression gives its value. A longer body uses `return`.
- Inputs can be given by name. `area(w:, h: 3)` is short for `area(w: w, h: 3)`. `drip fmt` writes the short one. The `:` stays, because `area(w)` gives the first
  input, whatever its name is. A line that ends with this `:` doesn't go on.
- A small function can read the names around it but can't set them. It can change state.

### Calls with a dot

`course.percent()` is the same as `percent(course)`, and both are fine:

```
use html

fn low(courses: [Course]) -> [Course] { courses.filter(c => c.percent() < 75) }
fn percent(c: Course) -> int { div(c.attended * 100, c.total) }

fn read(page: html.Page) -> [text] {
  return page.rows("#table").map(row => row.join(" "))   // `html.rows(page, "#table")`
}
```

The sample HTML plugin also takes a table already found: `page.rows_of(table)`. A form can send several values for one name, including empty ones.
`page.fields(name)` keeps them in page order. `page.field(name)` prefers the first nonempty one so an empty placeholder cannot hide it.

After the dot it finds:

1. a field, or a function that the language has for this type
2. a function of this file whose first input takes such a value
3. a `pub fn` of the file where the type is written, such as `rows` beside `Page` in `html`. That needs no `use`

- **Two that fit don't build**, and the message shows both. So a call never changes what it means in silence, also when the
  language gets a new function. A field that holds no function can't be called, so it doesn't count.
- The functions of any other file keep their name in front: `money.format(12.5)`.
- There is nothing else to it: no classes, and no functions inside a type. `drip at` lists what fits after a dot.

### Functions as values

- **A function that gets another one takes on what that one does.** `items.map(f)` may pause when `f` may. The compiler
  works this out for every call and refuses it where pausing or changing state isn't allowed, such as while drawing.
- **A function that gives nothing may do what an event may, and one that gives a value only works something out.** So a `() -> nil`, an `(int) -> nil` or
  a `() -> nil!` may change state, pause and use effects. All of them can be kept in a variable, a record, a list, a map, an `enum` or a state, passed on,
  given back and called later.

  ```
  type Choice { name: text, run: () -> nil }
  let choices = [Choice { name: "Remove", run: () => { items.clear() } }]
  view Menu(all: [Choice]) { for choice in all { button(choice.name) { choice.run() } } }
  ```

- **Calling a kept one that gives nothing counts as all of that**, because nobody knows which function it is. So it isn't allowed while drawing, in the first
  value of a state, in a `worker fn` or in a function that gives a value and is kept. A read from before the call is old after it. Making one and passing it on is
  fine everywhere, also while drawing.
- One that gives a value may do more only where it's given right to a `fn` that calls it, as in `timeout(5s) { fetch_marks(id) }`. Then it counts as a part of
  that call.
- **A function belongs to the screen, view or scope that it's written in.** When that is gone, the event that calls it ends as soon as it uses state from there
  or pauses. What the event changed before stays, and its `always` blocks run. A tap is different only in that its own view keeps its state until the tap is
  over. A function that has to go on is written outside of the view: `fn remover(id: ItemId) -> Choice { Choice { name: "Remove", run: () => { remove(id) } } }`.
- It can't take along [something that has to be closed](#effects), such as the `camera` of `Camera.open`: that is closed by the time it's called.
- For a `pub fn`, the editor shows whether it may pause or change state. A release of a plugin can't change that
  without a new major version.

### Functions for any type

```
fn largest<T>(xs: [T], by: (T) -> num) -> T? { xs.max(by) }
fn unique<T: Equal>(xs: [T]) -> [T] {
  var seen: [T] = []
  for x in xs { if !seen.has(x) { seen.push(x) } }
  return seen
}
type Page<T> { items: [T], next: text? }
view Picker<T>(items: [T], row: (T) -> view) { list(items) { item => row(item) } }
```

A `T` can be kept, passed on and given back. For anything else, the function takes another function, or asks
for one of four abilities:

| Ability | Allows | Who has it |
|---|---|---|
| `Equal` | `==` | Everything except functions, and lists or maps of them |
| `Order` | `<` and `sort` | Numbers, text, dates and times, and a `T?` of these, with `nil` first |
| `Key` | Being the key of a map | `int`, `text`, plain enums, and `new` types of these |
| `Save` | Being `saved` | Everything except functions and handles |

Types have these by themselves. Nobody writes them down for a type, and there are no others. The build makes
one version for each way a value is stored, and only those that are used.

### One run at a time

`single fn sign_in()` never runs twice at once. A second call with the same inputs joins the first and gets
its answer. A call with other inputs waits, and so does one from a newer version of the code. Once started, it goes on when its callers are gone, but not when its
scope closes.

So whoever calls it may have to wait, also when it never waits for anything itself. It can't be called where nothing can pause, such
as in the first value of a state.

### Work on another thread

```
worker fn parse(raw: text) -> [Course]! { json.decode(raw) }
```

A `worker fn` only works something out, and taps and drawing go on meanwhile. So its call may pause, and its body can use no state, no effect
and no clock. What goes there and comes back is a copy, and has to be `Save`. A bug in it ends the event that called it. See
[Workers](workers.md).

## Screens and views

- A `screen` is a whole page. A `view` is a part. Both only describe what to show.
- `go(Detail(item))` opens a screen, and `back()` closes it.
- A screen can give an answer: `screen PickDay(from: date) -> date { }` closes with `back(day)`.
  `let day = ask(PickDay(today)) else { return }` opens it and waits. It is `nil` when the user leaves
  without an answer, or when no screen is open.
- `screen Sure(question: text) -> bool over dialog { }` opens over the page instead of replacing it, using `dialog`, `sheet`,
  `menu`, or any view of the app with `(open: bool, close: () -> nil, body: view)`. `above(close, shade: 0.4) { }` builds a
  panel of one's own over the screen.
- An app starts at its `fn main()`, which opens the first screen: `fn main() { open(Home()) }`.
- `toast("Saved")` shows a few words over the screen for a moment.
- A button takes no second tap while its event is still running.
- `page(courses) { items => }` shows a source with its loading, empty, offline and error states.
- `tap { }` makes the part around it react to a tap.
- `list(items) { item => .. }` builds only the rows that can be seen.
- `input(value: name) { new => name = new }` shows a text field. `focus` runs when it gets the focus, `leave` when the user goes on to something else, and `about` is what a screen reader calls
  it. When `autofocus` becomes `true`, also later, the field gets the focus.
- A view can take other views: `view Card(title: text, body: view) { text(title)  body() }`.
- `key(value) { .. }` begins all views, states, `on open`s and parts inside anew when `value` changes, and lets the old ones leave as when an `if` turns.
  It adds no layout part of its own. `value` can be an `int`, `text`, `num`, `bool`, `date`, `time`, `duration`, plain `enum`, `new` type, or a record
  with a `key` field.

## Built-in parts

A renderer draws only seven basic parts. The rest of the kit is made from them in this language, so it can change
over the air, and a theme can restyle or rebuild it.

| Basic part | What it does | Android | iPhone, later |
|---|---|---|---|
| `box` | Fill, border, corners, shadow, taps, drags | Our own view | `UIView` |
| `text` | Text with styled pieces | Our own view, `StaticLayout` | `UILabel` |
| `image` | Pictures (`fit: .Fill`, `.Fit` or `.Stretch` when both sides are set) | Our own view | `UIImageView` |
| `canvas` | Lines and shapes | Our own view, `Canvas` | `CALayer` |
| `input` | Typing | `EditText` | `UITextField`, `UITextView` |
| `scroll` | Scrolling | Our own view | `UIScrollView` |
| `counting` | A text whose number [counts](views.md#numbers-that-count) | Our own view, `Canvas` | `UILabel` |
| `phone` | A view that a plugin brings | `FrameLayout` | `UIView` |

| Made from them | Parts |
|---|---|
| Layout, done by the engine | `column` `row` `stack` `grid` `space`, and [`arranged`](layout.md#a-layout-of-ones-own) for one of your own |
| `box` and `text` | `card` `divider` `button` `badge` `toggle` `checkbox` `radio` `slider` `choice` `progress` `skeleton` `tabs` `top_bar` `tab_bar` |
| With `image` or `canvas` | `icon` `avatar` `loading` |
| With `scroll` | `list` `pager` `select` `pick_date` `pick_time` |
| Above the screen | `above` `dialog` `menu` `popover` `sheet` `toast` `tooltip` |
| `phone`, from a plugin | `web` `map` `video` `camera`, and the phone's own date picker for those who want it |

What a `look` can set:

| Group | Values |
|---|---|
| Space | `pad` `pad_x` `pad_y` `pad_start` `pad_end` `pad_top` `pad_bottom` `gap` `width` `height` `least_width` `least_height` `most_width` `most_height` `align` `justify` |
| Fill | `fill` `gradient` `gradient_angle` `opacity` `blur` |
| Edge | `corners` `corners_top` `corners_bottom` `corners_start` `corners_end` `corners_top_start` `corners_top_end` `corners_bottom_start` `corners_bottom_end` `border` `shadow` `clip` |
| Text | `ink` `font` `slanted` `underline` `strike` `even_digits` `text_align` `lines` `shrink_to` |
| Motion | `enter` `exit` `transition` `scale` `move_x` `move_y` `rotate` |

- Anything else is a `view` made from these, with its own looks.
- A part made of smaller ones names them, so a theme can reach each: `look toggle.track` and `look toggle.knob`.
- Every part says what it is to a screen reader. `says(.Switch, on: value)` tells it for a `box` of one's own. A theme can't change that.
- What a swipe does has a name too, for whoever can't swipe: `action("Remove") { away() }`. The check asks for it.
- `paragraph { text("I agree to the ")  link("terms") { } }` is one text with links in it.
- A plugin's part has a size and a place like any other. The phone draws what's inside it, so looks can only
  set its space and edge.

## Themes and looks

A view says what is there and how it's arranged. A `look` says how a kind of part appears. A `theme` holds the
values that looks use. It's the split between HTML, CSS classes and CSS variables, but checked by the build.

```
// The view: no colours, sizes or corners
view CourseRow(course: Course) {
  card {
    row(justify: .between) {
      text(course.name, .title)
      text("{percent(course)}%", if is_low(course) { .bad } else { .good })
    }
    button("Pin", .main) { pin(course) }
  }
}

// The design system
theme Base {
  colors {
    page: #F7F7F8  card: #FFFFFF  ink: #16181D
    accent: #2B6CFF  on_accent: #FFFFFF  good: #1B7F4B  bad: #C0322B
  }
  dark { page: #0F1115  card: #1A1D24  ink: #F2F3F5 }
  space { small: 8  medium: 12  large: 16 }
  corners { card: 16  button: 12 }
  fonts { body: font("Sans", 16)  title: font("Sans", 20, bold: true) }
}

look card { fill: .card  corners: .card  pad: .large  gap: .small }
look text.title { font: .title }
look text.good { ink: .good }
look text.bad { ink: .bad }
look button.main {
  fill: .accent
  ink: .on_accent
  corners: .button
  pressed { scale: 0.97 }
  disabled { opacity: 0.4 }
}
```

`font` also takes `weight` (`1..1000`), `line_height`, `letter_spacing` and `slanted: true`; its sizes grow with the phone's letter setting on both `text` and `input`.

Another theme starts from one that exists and changes what it wants:

```
theme Paper from Base {
  colors { page: #F4ECD8  card: #FBF6E9  ink: #3B2F1E }
  corners { card: 0  button: 0 }
  look card { border: 1  shadow: .none }
  view TabBar(tabs: [Tab], selected: int) { }     // built in another way, with the same inputs
}

Theme.use(Paper)                                  // the whole app, in an event

themed(Paper) { CourseRow(sample) }               // only this part, such as a preview
```

A theme can change three things, from small to large: **values**, **looks** and **how a view is built**.

- **Swapping doesn't run the app's code again.** A screen keeps the names of looks, not colours. New colours are
  only drawn again. New sizes, fonts or spaces are also laid out again. A view that the theme builds itself
  starts with fresh `state`. Everything else keeps its state.
- **There is no cascade.** What counts is, in this order: a value written in the view, the look with a name
  (`button.main`), the plain look (`button`). A theme's own looks come before those outside it. Nothing
  depends on where in a file a look is, and no look reaches into the parts of another view.
- **Only text passes down:** `ink` and `font` go to the parts inside, as in CSS.
- States are `pressed` `focused` `selected` `disabled`. `focused` also counts for what is around the part with the focus, up to the next part
  that takes taps itself. Conditions are `dark` `wide` and `less_motion`.
- `pressed` changes `opacity`, `scale`, `fill`, `corners`, `move_x`, `move_y` and `rotate`: what can change without laying out
  the screen again. The phone does it on its own, so a press shows at once.
- `wide` goes by the window and not by the phone: 600 units or more. So it changes when a phone is unfolded or two apps share the screen, and every
  `state` stays. A view can ask too: `if App.wide { row { .. } }` shows a list and its detail next to each other.
  In a test the window has 400 units, and `resize(600)` makes it wide.
- `edges()` gives `Edges { top, bottom, start, end, keyboard }` in units: how much the bars of the phone and the keyboard cover at each edge.
  Only the views that read it are drawn again when they change.
- `behind_bars { .. }` lets what is inside run up to every edge of the window, behind the phone's bars and the keyboard, keeping clear by itself with `edges()`.
- `in_sight()` in a row or column keeps all of that part above the keyboard while a field inside has the focus; when the part is taller than the room that is left, the field itself counts more.
- `sized { width, height => .. }` builds what is inside once its own inner width and height are known in units, and again when they change. Give it `.Fill`, `.Part`, or a number, never `.Content` or `.Least`. On a side set to `.Fill`, what is inside cannot ask for more room. On a side left out it can.
- `clipped(by: (width, height) => [PathStep])` inside a box cuts that part by a path, for the eye and for a finger; `clipped(by: a, to: b, at: track)` moves from one shape to the other along `at` (0 to 1, a number or a track). Shapes with several closed parts (such as a ring) mix part by part when both have as many; any extra part opens from or shrinks to its own centre.
- The theme without `from` decides which names exist. An unknown name doesn't build. The build warns about text
  that is hard to read on its fill, in every theme, and about looks that nothing uses.
- A view of your own gets looks as well: `look CourseRow { }` and `look CourseRow.compact { }`.
- A value can be written in a view, such as `pad: 12`. The editor offers the name with the same value.
- A `Color` is what a look takes, and may be one of the theme. An `Rgb`, such as `#3355FF` or `rgb(51, 85, 255)`, is one whose red, green and blue
  are known, and fits wherever a `Color` does. `blend` and what changes a theme need an `Rgb`.
- A theme can come over the air or be made by the user: `Base.with(colors: mine, corner_scale: 1.2)` gives a
  `Theme`, which can be `saved`, and shared as a text with `mine.raw` and `Theme(text)`. It holds colours, also `dark:` ones, and the scales of
  spaces, corners and letters, but no code.
- A view of your own can name its smaller parts: `look CourseRow.icon { }`, then `box(.icon)` in that view. This works in the file of the view.
- A design system is a plugin with a theme, looks and views, such as [`design`](pages.md). An app can `use` one and change parts of it. A theme
  can also build a view of another file: `view design.detail(label: text, value: text) { }`.

## The phone

- `Http.get(url)` starts with a capital because the script may pause there. Other events go on. State can
  be different afterwards.
- **`Clock.now()`, `Random.int(1, 7)` and `Random.num()` give their answer at once.** They are no pause, so nothing else runs in between.
  - `Clock.now()` stays the same until the script pauses. Read twice in one go, it gives the same time, however long the work in between took.
  - They work in events, functions, `on`, `always { }` and the first value of a `state`, as in `state opened = Clock.now()`.
  - They don't build where a value has to come from what is written there alone: while drawing, in a `let` of a file, a theme, a rule, a default,
    `wait(until: ..)`, a `word fn` or a `worker fn`, and in a function that is kept in a value. Read them before, and pass them in.
- **The build warns when an old value is written back after a pause:**

```drip W01
let left = account.balance - 100
Http.post(url) else fail                 // others may change the balance meanwhile
account.balance = left                   // warning: worked out before the pause on the line above
```

  The message shows the read, the pause and the write, also when the pause is inside another function. Read the value again
  after the pause, or use `account.balance -= 100`.
- A function that may pause can't be called while drawing. The compiler follows this through every call.
- `needs Http("example.com")` at the top of a file says what the file may use. An address can also come from a text environment name, as in `needs Http(API_URL)`.
  `"*.example.com"` stands for everything that ends with `.example.com`. `Http.get("/marks")` goes to the only address of the file.
- `screen Scanner() needs Camera.scan { }` exists only where that feature does.
- `if has Camera.scan { } else { }` checks for it. Without one of these two, the build fails when a
  supported engine lacks the feature. `if has maps.map { }` does the same for a view of a plugin that shows a
  [native one](native.md#native-views).
- The language brings `App`, `Clock`, `Random`, [`Memory` and `Saved`](settings.md), `Permission` and `Reason` for [what the user has to allow](design.md#asking-the-user),
  `Log`, `Bugs` and [`Replay`](replay.md) for [what the developer wants to hear](native.md#the-log-and-bugs), and [`Updates`](release.md#updates-from-a-script). `Updates.now` holds the running release number, channel, available channels and data. `Updates.state` describes the next update. `on Updates.changed` receives changes, including `.Ready(weight, data)`. Both data fields are text, empty when absent.
  `Updates.join(channel, data: key)` takes optional channel and private text and returns `.Joined(channel, channels)`, `.Refused(channels)` or `.Failed(why)`. The other calls are `check`, `restart` and `ready`. Put timing in `settings updates` in `app.drip`. `Http`, `Camera` and
  the rest come from [plugins](#plugins).

## Plugins

A plugin is a package that others `use`. It can hold Drip code, native code (Rust, Kotlin or both), or all of them.

| A plugin can add | How | Looks like |
|---|---|---|
| Functions and types | `pub fn` `pub type` | `money.format(12.5)` |
| Something the phone does | `pub effect` | `Http.get(url)` |
| Blocks that read like keywords | A function whose last input is a block | `retry(3) { sync() }` |
| Words that make a name | `pub word fn` | `job CheckForChanges(every: 2h) { }` |
| Parts | `pub view`, or a native view in `phone` | `chart(marks)` |
| Names for a type or a screen of the app | A function that takes its `Shape` | `use form.of(Outing) as outing` |
| Behaviours for any part | `pub behavior` | `card { Swipe { remove(c) } }` |
| Looks, themes, a whole design system | `pub look` `pub theme` | `Theme.use(Paper)` |

Only effects and native views need native code. The rest is Drip, so it can change over the air. **The features that come
with the engine use the same things**, so nothing is possible for them alone.

### Effects

```
// The plugin `http`: only what it looks like
pub effect Http(host: text) {
  get(url: text, cookies: private text = "") -> Page!
  post(url: text, form: private [text: text] = [:], cookies: private text = "") -> Page!
}

// The plugin `camera`
pub effect Camera { photo() -> Image!  on code: text }

// The plugin `http_android`: it does the work, in native code
use http
answer Http
```

- **What an effect looks like and who does the work are apart.** The plugin that does it says `answer Http`. So a plugin that
  needs `Http` works with any of them, and an app can bring its own. It's in the app [when the effect is](native.md#which-plugins-are-in-an-app), without a `use`.
- Two plugins that do the same effect don't build until the app picks one, with `answer Http with http_android` in its
  `app.drip`.
- **A function without `->` is only told, and nobody waits for it:** `event(name: text)` in `Track`. It doesn't pause, also not without a network. Whoever answers has to keep
  what couldn't be sent. `-> nil` waits until it's done. The plugin gets copies, and nothing after a bug or `else undo`: an event is told whole or not at all.
- **An answer can be written in Drip**, with the effects that this plugin `needs`. So it can come over the air. It has every function of the effect, one that is told gets one call after the
  other, and each call is an event of its own: it can change state, and `else undo` in it takes back only that. What asks for web addresses or opens something for a block needs native code.
- **Its file sends the events of the effect**, with `happen(Notices.pressed, press)` anywhere in it. Each `on` for it hears of it as from native code, and nobody waits for them. No other file of an app can send one, except in a test. An app that Android started for something stays awake until these `on`s are over too.
- **What was told starts when the event that told it pauses or ends**, so never after a bug or `else undo` before that. Work in Drip belongs to
  the `scope` that told it, such as `Account`, and ends when that one closes. A screen isn't one: what a tap told goes on when its screen closes.
- **A plugin with an effect may bring a default answer.** It counts when the app picks none and no other plugin answers.
- **[`test answer`](#a-stand-in-for-tests) stands in for the native code in tests.** It's no answer in the app.
- **Something that has to be closed takes a block:** `open<T>(run: (Session) -> T!) -> T!`, with a `type Session { }`. It's called as below. The
  engine closes it once, also after a `return`, a failure, a bug or when the user leaves. `camera` can go into functions, but not into a
  state, a field, a list, a screen or a `single fn`, so nothing can use it later.
- Native code gets only plain values, records and enums. An `enum` that can be an error stays in Drip. [native.md](native.md) says the rest.
- What `needs` allows is checked by the engine before a plugin hears of the call. It only knows web addresses: an effect for them has
  `(host: text)` without a default, and `url: text` as the first input of its functions.
- An effect with `(part: text)` is for [Android itself](os.md): `needs Os("android.webkit")` says what the texts of this file name, and the build compares the two.
- Tests answer effects without the native code. For one with a block they only say whether it opens: `answer(Camera.open, nil)`.

```
let code = Camera.open() { camera =>
  Camera.focus(camera, on: .Middle) else fail
  return Camera.scan(camera)
} else { return }
```

```
// The plugin `track`, with a default answer
use http
needs Http("track.example.com")
pub effect Track { event(name: text) }
answer Track {
  event(name: text) { Http.post("/event", form: ["name": name]) else { return } }
}
```

### Targets

A target is a kind of phone that an app is built for:

| Target | For |
|---|---|
| `android-arm64` | Nearly every phone |
| `android-x86` | Emulators and Chromebooks, with 64 bits |
| `android-arm32` | Old and cheap phones, only when the app lists it |
| `ios` | A known name that can't be built yet |

- **`targets android-arm64, android-x86` in `app.drip`** lists them. Without that line, an app is built for these two. `android-arm32` makes a
  download larger that has all libraries in it, or needs an APK of its own, so an app asks for it.
- `drip build app.drip out/app` checks `has` and `needs` for each of them, and `--target android-arm64` only for this one.
- **A plugin runs on all targets**, or says on which: `targets: android-arm64` in the block `android` of its `plugin.drip`. On the others `has` is false for its effects and
  its native views. Who uses them there without asking `has` first gets an error with the name of the target.
- A module is the same for every processor. So `drip build` writes one, and one for each target only when a plugin makes a difference.
- **A release is for all targets of the app**, so `drip release` stops when a plugin doesn't run on one of them.

### A stand-in for tests

```
// In the plugin `background`, beside the effect
pub effect Jobs { plan(name: text, at: time?) }
test answer Jobs { plan(name: text, at: time?) { Clock.wake(name, at) } }
```

- **It answers each function of the effect in every test of an app** that says no other `answer(..)` for it. So whoever uses the plugin tests what comes of a call, and not only that there
  was one. The plugin can have functions for tests to ask it, such as which notifications are there.
- A function in `answer Effect { .. }`, `test answer Effect { .. }` or directly in `answer(Effect.call, f)` keeps the input names, order and types.
  It can leave off trailing inputs with defaults. Checking names prevents two inputs of the same type from trading places.
  A small function can use `_` for an ignored input. A stored function value has no input names, so it must take the full list.
- It stands in the file of the effect, has every function, and may use state. Each test begins with new state.
- **Only `drip test` and the other commands of the computer have it.** It's in no module for a phone, and neither is a state that nothing else uses.
- What the language waits for inside of it, such as `wait`, isn't possible where nobody waits for the function.
- **`Clock.wake(name, at)` is the alarm of a test:** when `Clock.move` gets there, the word with this name runs. Another moment takes the place of the last, and `nil` takes it away. It works only in
  tests and in a stand-in.

| Decision | Reason |
|---|---|
| Written by the plugin, and not by each app | The plugin knows what the phone would do. Apps would each write their own idea of it |
| `test` in front of `answer`, and no plugin of its own for tests | It has to match the effect, so it stands next to it. Nobody has to install or pick anything |
| `answer(Jobs.plan, ..)` in a test still counts first | A test of what happens when the phone says no needs only that line |

### Words that make a name

```
// In the plugin `background`
pub word fn job(name: text, every: duration, run: () -> nil!) -> Job { Job { name, every, run } }

// In the app
use background
job CheckForChanges(every: 2h) { sync() }

// The same thing without the word
let check_for_changes = background.job("CheckForChanges", every: 2h) { sync() }
```

- **The name that the word gets is the whole one**, with the file: `main.CheckForChanges`. So `CheckForChanges.name` is what the phone knows it by, and two files can have the same.

- **The function that it keeps may do more than the block it got**, such as `run: () => draw(name, scenes)`. The engine runs it later as an event of its own, so it may pause.
- **Every new word has this one shape:** `word Name(inputs) { body }`. A plugin can't change how code is
  read, so the editor, the formatter and the build understand it without running the plugin.
- A new variable always starts with `let` or `var`. So `job Something` can't be one, and `let job = 1` still
  works.
- Inputs, body and result are checked like any other call. No plugin code changes the app's code.
- Words work only at the top of a file or in a scope. They can't use effects or read state, so what they make is the same each
  time. It goes into the release, so the phone finds its jobs before any script of the app runs. [How they run](native.md#an-engine-without-a-screen).
- A word counts only in files that `use` its plugin. When two plugins have the same one, `background.job`
  says which. A plugin can't take a word that the language has.
- When the language gets a word that a plugin already had, files that use the plugin keep the plugin's.

### Functions made from a type

A function for any type can only pass a `T` on. One that has to look into it, as for JSON or a table, is `made by` another function:

```
// In the plugin `table`
pub fn row<T>(of: T) -> [text] made by cells

fn cells(shape: Shape) -> text! {
  if let .Record(fields) = shape.kind {
    let parts = fields.map(field => "\"\{of.{field.name}}\"")
    return "return [{parts.join(", ")}]"
  }
  fail("only a record has cells")
}

// In the app
fn line(mark: Mark) -> text { table.row(mark).join(" | ") }
```

- **`cells` runs while the app is built, once for each type that `row` is used with, and writes its body.** For a `Mark` with a `name` and a `grade` that is
  `return ["{of.name}", "{of.grade}"]`. The phone gets only the finished function.
- The name, the inputs and the result stand in the file, so everybody sees each function that exists.
- A `Shape` has the `name` of the type, its `kind`, and `types` with the kind of every type inside, by its name. A `kind` is `.Record` with fields, `.Enum`
  with cases, `.New`, `.List`, `.Map`, `.Maybe`, `.Private`, one such as `.Int`, or `.Other` for what nobody can look into. A field
  has its `name`, its `outside` name, its `type`, its `default` as it's written, and whether it's the `key`. `otherwise` is a call
  that gives the default, since the default itself can use what only its own file sees. The engine can get new kinds, so a `match` needs a `_`.
- `rules` has the [rules](#rules) of each type inside that has some, by its name. A rule has the names of its `fields`, and `broken` is a function that takes those and gives
  the text or `nil`: `if let why = {rule.broken}(draft.back, draft.leave) { .. }`.
- With `<A, B>` the function gets two shapes.
- **What was made is checked like code by hand:** its types, private values, what it `needs` and whether it may pause. It sees what the plugin's file sees, and the type,
  also one without `pub`. It can call `row` for the types inside, also for its own.
- It may ask the addresses that the plugin's file `needs`, and no others.
- The result is private when something in an input can be, such as a field, and in a function for any type always. Only a result with the same `T` in it, such as `-> T` or
  `-> Draft<T>`, isn't: there the fields say it themselves.
- `cells` has no effects and no state, and a limit on steps and memory. So the same source always gives the same app. `fail` says at the call why a type doesn't fit.
- `drip expand app.drip 'table.row<Mark>'` shows what was made, and a mistake in it shows it too.

### Names made from a type

What a plugin makes can need several names, and which ones depends on the type. Then the app gives it a name, and finds them behind that:

```
// In the plugin `sample`
pub fn of(shape: Shape) -> text! {
  if let .Record(fields) = shape.kind {
    let parts = fields.map(field => "{field.name}: {value_of(field)}")
    return "pub fn one(n: int) -> {shape.name} \{ {shape.name} \{ {parts.join(", ")} } }"
  }
  fail("only a record has samples")
}

fn value_of(field: ShapeField) -> text {
  if field.type == "int" { "n" } else { "\"{field.name} \{n}\"" }
}

// In the app
use sample.of(Mark) as marks

let two = [marks.one(1), marks.one(2)]
```

- **`of` runs while the app is built and writes a file.** What is `pub` in it is there as `marks.one`. The name after `as` is for this file alone, like that of any `use`.
- It's a `pub fn` that takes a `Shape` for each type in the brackets and gives a `text` or a `text!`. `use sample.of(..) as ..` doesn't bring the plugin's other names: that is `use sample`.
- A screen can stand in the brackets as well. The `kind` of its `Shape` is `.Screen`, with its inputs, the type of its answer and the `scope` that it's in, so what it writes can say `go(app.Course(id))`.
- The file has only `fn`, `type`, `enum`, `view` and `let`. It sees what the plugin's file sees, and the types and screens that it was made from, also without `pub`.
- The rest is as for [functions made from a type](#functions-made-from-a-type): it's checked like code by hand, has the same limits, and is the same each time.
- `drip expand app.drip marks` shows it.

### Warnings from plugins

A plugin can look at how its own things are used, and warn about it:

```
// Also in the plugin `background`
pub word fn job(name: text, every: duration, run: () -> nil!) -> Job checked by often { Job { name, every, run } }

fn often(of: Use) -> [UseWarning] {
  match of.inputs[1].value {
    .Duration(every) if every < 15m => [UseWarning { code: 1, input: "every", message: "Android starts a job every 15 minutes at most", write: "15m" }]
    _ => []
  }
}
```

- **`often` gets each use of `job` in the app and gives what to warn about.** The app's author sees `warning background/1` at that input, and `drip fix` writes `15m` there.
- `checked by` stands before the block of a `fn`, a `word fn`, a `view`, a `behavior`, a `screen` or a `type`, after `made by`, and at the end of a `type Id = new text`.
- A `Use` has the `name`, a `Shape` for each `<T>` in `types`, and the `inputs` or fields in their order. The `value` of each is what is written there: `.Text`, `.Int`, `.Num`,
  `.Bool`, `.Duration`, `.Case` with its name, or `.Nil`. It's `.LeftOut` when the default counts, and `.Unknown` for everything that has to be worked out.
- `message` says what is wrong. `input` names the input to mark, `fix` says in words what to do, and `write` is what `drip fix` puts there. Without an `input` that is another name for what
  was called.
- **It's never an error**, and runs only in `drip check` and `drip fix`. When it has a bug or doesn't come to its end, that is the warning `background/0`.
- A check is an ordinary function, so a `test` calls it with a `Use` of its own.
- `ignore background/1` in `app.drip` turns a warning off for the whole app. The warnings of the language can't be turned off.

### Behaviours

A behaviour adds something to the part around it, as `tap { }` does. It draws nothing itself.

```
pub behavior Swipe(away: () -> nil) {
  let drag = drag(.Across)
  action("Remove") { away() }
  look { move_x: drag.x }
  on drag.end { if abs(drag.x) > 120 { away() } }
}

card {
  Swipe { remove(course) }
  text(course.name)
}
```

- It can use `state`, `on`, `tap` and `drag`, and set what a `look` can set for that part. Something that draws doesn't build.
- `on drag.began`, `on drag.moved` and `on drag.end` say how far the part is from its own place (`drag.x`, `drag.y`) and how large
  the part is (`drag.width`, `drag.height`). `.Across` changes only `x`, `.Down` only `y`, and `.Both` both (with `end` giving the distance
  from 0). `rest` takes a list of places for `.Across` or `.Down`, and `place` names the place from `rest` (or the closest one).
- **A value that follows a finger, such as `move_x: drag.x`, is moved by the renderer.** The script hears of the end.
- Several on one part work in the order they are written. Two that want the same drag don't build.

## Private values

```
type Login { user: text, password: private text }
```

- A `T` fits where a `private T` is asked for, never the other way.
- **What is made from a private value is private too:** a text, a list, a map or the answer of a comparison. So a form with
  a password in it is private as a whole.
- A record isn't private because one field is. Only that field is.
- **A list, a map and an `enum` are compared by what is in them.** So `==`, `has` and looking for a private key give something private when a private value is
  in there. Records are only compared by which one it is, except those of a `value type`, and `way == .No` only says which case it is, so these stay plain.
- A function for any `T` that it can compare, such as `T: Equal`, gives something private when that `T` is, unless the `T` is in its result. What else
  it does with the answer isn't followed.
- What is read through a `private Account` of a `scope` is private too.
- **`type Token = new private text` makes every `Token` private**, wherever it stands, and what `.raw` gives too. So a field or an input is only `token: Token`.
- `-> private text!` gives a private text or an error. The error isn't private, so its message may not say the text.
- It can go to the screen and to an effect that asks for a private value, such as the form of `Http.post`. It can't go
  to `log`, a `span` name or a plain `T`.
- An `if` may ask about a private value. What its branches then do isn't followed.

## Tests and tracing

```
test "shows an error without network" {
  answer(Http.get, fail("offline"))
  open(Attendance())
  check(shows("offline"))
}

log("reads the page")
span("read page") { parse(page) }
```

- `log("text")` says something to whoever builds the app, and `span("name") { }` how long its block took, with the time it waited.
- Both work everywhere, also while drawing and in the first value of a state. They are no pause and change nothing.
- **What was said stays**, also when the event ends with a bug or `else undo`. A `span` ends with its task.
- Neither takes a private value. `drip` shows both on its console, and a phone in Android's log, unless a plugin
  [answers `Log`](native.md#the-log-and-bugs).

```
test "old courses are fetched again" {
  answer(fetch_courses, sample)
  open(Attendance())
  Clock.move(7h)
  check(calls(fetch_courses) == 2)
}
```

`answer(Http.get, url => page(url))` can [leave off inputs with defaults](#a-stand-in-for-tests).

`answer` works for effects, and for any function that may pause. Effects without an answer fail the test. So do random numbers, and the clock of a test starts at 0,
so a test always gives the same result. Only the states of the app get their first values before a test can answer: their random numbers are the same in every run.

```
test "a like without network goes back" {
  let card = cards[0]
  answer(Http.post, fail("offline"), after: 1s)
  event { like(card) }
  check(card.likes == 1)
  Clock.move(1s)
  check(card.likes == 0)
}
```

- **`event { }` runs its block as an event of its own**, as a tap does. So `else undo` ends that event and not the test. It's a normal
  function: tests get no syntax of their own.
- **`happen(Push.opened, note)` stands for a plugin that sends something.** Every `on Push.opened` of the app runs, at the top of a file and in what is open, and the test waits as after a tap. It also waits so when the file that [answers the effect in Drip](#plugins) sends it in a test.
  A plugin uses it in functions for the tests of its apps, such as one that presses a button on a notification. `drip build` refuses it there: on a phone, only who answers the effect sends its events.
- The test goes on when nothing in the app moves any more without time going by. `event` then gives `true` if the block came to its end.
- **`earlier { }` is an earlier start of the app.** It runs its block, then the app closes, and the test begins with what is saved. It comes
  first in a test, and two of them are two starts. In it, `older("weekly", true)` is what an older release saved under a name that is gone now, so a
  [`was`](saved.md#a-new-name) can be tested. It has to be of the type that the `was` says, when that says one. The test begins with new state and none of the answers. Pending waits are lost. Time goes on, and planned jobs keep their times and how often they failed.
- `Clock.move` also runs each `job` that is due, one at a time: whatever a [word](#words-that-make-a-name) made with a function in it and a field
  `every` or `at`, or that a [stand-in](#a-stand-in-for-tests) planned with `Clock.wake`. One that fails is tried again after 30 seconds, and then after twice as long each time, as Android does it.
  An `at` is a time of day, and the days of a test are in UTC. Each tick of an active `on every` runs during `Clock.move` because it can change state, so moving over years hits the wait limit; move the clock before opening the screen with `on every`, or use `answer(Clock.now, ..)` for a fixed time.
- `after:` says how long an answer takes. `answer(Clock.now, ..)` and `answer(Random.int, ..)` have none, and their function can't pause. The clock of a test stands still until `Clock.move(1s)` or `wait(1s)`.
- In a test, `check` accepts a `private bool`. When a comparison is private the report keeps neither side, since even the other side can identify the value.
  A list of private items can count with a private condition. The count stays private.
- **A test ends at its first false `check`, and the message says what was there:** both sides of a comparison, which half of an `&&` was false, and
  after a look at the screen all of its texts, each with the line that drew it, and the one that is most like the text that was looked for. A `press` that finds nothing
  says what can be pressed. Private texts are only named as that.

| Decision about `earlier` | Reason |
|---|---|
| A block at the start, not a call that closes the app in the middle | Names, state and calls that wait are gone when an app closes. After such a call, the build would have to refuse half of the names above it |
| `older` takes a name as text | Nothing in the app has that name any more, except its `was` |
| `older` takes a value of a type that the app has now | A type that changed is what `drip release` looks at, with the types that the last release really had |

## How it runs

### No casting

Every type is settled when the app is built. While running, a value is a raw 64-bit slot. The instruction
already knows what is in it, so nothing asks for a type or converts one.

| Type | In a slot | In a list or a record's column |
|---|---|---|
| `int` `time` `duration` | `i64` | `i64` |
| `num` | The bits of an `f64` | `f64` |
| `bool`, plain `enum` | A number | One byte, so 256 cases at most |
| `date` | A number | `i32` |
| A record | Its row number | `u32` |
| `text`, lists, maps | A reference | A reference |
| Handles, such as a `Session` | The number of a call | The same |
| `Image` | A text | The same |
| `enum` with values | Which case, then a slot for each value | One column each |
| A function | Its number and the values it uses | A reference |
| `T?` of a record or reference | 0 is `nil` | The same |
| Any other `T?` | A second slot says if it's there | A second column of bits |
| `T!` | The slots of the value, then one for the error | |
| `new` and `private` types | As the type inside | As the type inside |

- **`int` to `num` is the only conversion that happens by itself.** The build puts it in, and works it out
  early for constants.
- **Values are checked once, on the way in:** fetched data, `saved` data, what a plugin gives back and the
  instructions of an update. After that, their type is never checked again.
- Overflow, `div` by zero, the end of a list and the limits on time and memory are always checked.

### Sharing with Rust

A plugin in Rust gets owned values copied across the border: `int`, `duration`, `time` and `date` are `i64`, `num` is
`f64`, `bool` is `bool`, `text` is `String`, `[T]` is `Vec<T>`, `[K: V]` is `drip_plugin::Map<K, V>`, `T?` is
`Option<T>`, and each `type` or `enum` is a generated `struct` or `enum`. Nothing borrows from the VM's heap or columns,
so a plugin can keep its inputs or move them to another thread and answer later while the engine goes on.
[native.md](native.md#in-kotlin) has the full table.

### Work on whole columns

These run as compiled code over all items at once, not one instruction at a time:

- `sum` `count` `filter` `map` `find` `min` `max`, and the `by:` of `sort`, when their function is **simple**.
- A `for` loop over a list that only adds up, counts, finds the smallest or largest, or puts items in a new
  list, when what it does with each item is simple. A range such as `0..n` counts as a list of numbers.

```
let likes = cards.sum(.likes)                         // yes
let low = courses.filter(c => percent(c) < 75)        // yes, percent is simple
for c in courses { if c.pinned { total += c.total } } // yes
for i in 0..n { total += i % 7 }                      // yes, 256 at a time
for i in 0..n { t = t * 0.9 + i }                     // no, each step needs the last one

for c in courses { save(c) }                          // no, it uses an effect
```

Simple means that it reads fields, constants and names from outside, and uses numbers, comparisons, `if`,
`&&`, `||` and other simple functions. It changes nothing, uses no effect and makes no text, list or record.

- **The answer is always the same as one by one.** The right side of `&&` counts only where the left is true.
  An overflow is still a bug at that line. `num` values are added in order, on every phone.
- The editor marks a loop over a list that can't work this way and says why.

### How it runs

An interpreter runs everything: what ships inside the app, what comes over the air, and what somebody develops. So all of it gives the same answers, stops at the same bugs
and has the same limits. Steps that often come together are joined into one instruction at build time, which changes speed only.

## Words

16 words can't be used as names:

`let` `var` `fn` `return` `if` `else` `match` `for` `in` `while` `break` `continue` `true` `false` `nil`
`fail`

41 more mean something only in their place, such as at the start of a line and before a name. Anywhere else
they are ordinary names, so `let key = 1` is fine. The 16 reserved words can't name an input, a field, a `let`,
a loop variable or a function either (only the built-in time functions keep `in:` at call sites, as in `t.date(in: zone)`):

| For | Words |
|---|---|
| Files and functions | `use` `as` `pub` `single` |
| Types | `type` `value` `enum` `key` `rule` `private` `new` |
| State and events | `state` `saved` `source` `fresh` `keep` `was` `scope` `on` `undo` |
| Screens | `screen` `view` `look` `theme` `from` `behavior` |
| The phone | `effect` `answer` `with` `needs` `has` `targets` `settings` `env` |
| Plugins | `word` `made` `by` `checked` `ignore` |
| Tests | `test` `always` |

A word is in the language only when the compiler has to know about it. The rest are built-in functions,
which can change without a new language: `text` `button` `list` `sheet` `tap` `go` `wait` `every` `change`
`together` `ask` `page` `check` `log` `span` `exclusive` `busy` `always`.

From strongest to weakest: `.` `()` `[]`, then `!` `-x`, `* / %`, `+ -`, `..`, `< <= > >=`, `== !=`, `&&`,
`||`, `??`, `else`. `=` `+=` `-=` `*=` `/=` are statements and have no value.

Everything is worked out from left to right. Only `x.count += f()` calls `f` first, and then changes what `x.count` holds by now. So nothing is
lost that others added while `f` waited.

## Left out

Classes, inheritance, `async` and `await`, exceptions, macros that change code, new operators, hidden
conversions, global names, and hooks that change state when a value changes.

## Still open

- How much one app may save, and what happens when the phone is full.
- Two scopes of the same kind open at once.
- How a plugin's own view, such as a web page, scrolls and clips inside our parts.
- Animation, drags and sheets. All of them as built-in functions and inputs, without new words. The owner's proposal is in
  [later.md](later.md#motion).
- Work that a screen repeats on every draw, such as sorting a long list. The compiler could keep the last
  answer of a function that only reads.
- How a fetched record says that a field was left out, for merging.
- A name for the language. It's called Drip for now.
