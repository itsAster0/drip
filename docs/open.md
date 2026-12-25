# What plugins can extend

Decided on 24 December 2026, from the owner's sixth list. The owner wants Drip open through plugins: what a plugin can do is a plugin, and the core only gets what no
plugin can, as an interface that every plugin may use. **Nothing here is built yet**, unless it says so. The names are examples until then.

The compiler runs only on the developer's computer. So a plugin that works while the app is built costs the phone nothing.

| Nr | What | Decision | When |
|---|---|---|---|
| A | [Functions made from a type](#functions-made-from-a-type), for JSON, forms and tables | Yes | **Built**, see the [spec](spec.md#functions-made-from-a-type) |
| B | [Names that a plugin adds](#names-that-a-plugin-adds) to a file (`derive`) | Yes, with what A builds | **Built**, see the [spec](spec.md#names-made-from-a-type) |
| C | [Warnings from plugins](#warnings-from-plugins) | Yes, about uses of the plugin's own things. Built | After version 1 |
| D | [Layouts](#layouts) | Yes, as functions. **Built** | After version 1, first of the hooks on the phone |
| E | [Work that nobody waits for](#work-that-nobody-waits-for) | Yes, and it needs no new hook. Built | **Version 1** |
| F | [Tables](#tables), and other stores behind `saved` | Both yes, as plugins. [The interface and the tests for stores](saved.md#another-store) are there | After version 1 |
| G | [Kernels](#kernels): one kind of function for tracks, shaders and hard motion | Yes. Tracks come first | Tracks in **version 1**, the rest after it |
| H | Native views and effects | Being built, see step 10 of the [plan](plan.md#10-plugins-and-updates) | **Version 1** |
| I | [More from native views](#more-from-native-views): a size of its own, and pins on a map | Designed | After version 1, once a plugin needs it |
| | [Calls with a dot](#calls-with-a-dot) | Yes | **Built**, see the [spec](spec.md#calls-with-a-dot) |
| | `.AtRisk(n) if n > 10 => ..` in a `match` | Yes, as decided [before](plan.md#decisions-still-needed) | **Built**, with `.Page(0)` and `if let .AtRisk(n) = ..` |
| | Abilities of one's own | No, until a real case needs them | |

## What stays true for all of them

- **A plugin never adds an instruction.** So the check on the phone and the proofs in Lean hold for what plugins make as well.
- **What a plugin makes is checked like code that was written by hand**, also for `private`, `needs` and pausing.
- **What runs while building has no effects:** no files, no network, no clock and no random numbers. It's ordinary Drip in the interpreter, so it has the usual limits on steps and
  memory, and gives the same result every time.
- **What runs on the phone has a limit** on steps, pixels or memory, and the app goes on when a plugin goes over it.
- **Every interface has a version and tests that a plugin can run.** Built-in parts pass the same ones.

## Functions made from a type

```
// In the plugin `json`
pub fn decode<T>(from: text) -> T! made by decoder
fn decoder(shape: Shape) -> text { .. }

// In the app
let marks: [Mark] = json.decode(page) else fail
```

**`decoder` runs while the app is built, once for each type that is used, and writes the body of `decode` for it.** The phone gets only finished functions, with nothing left to look up.
`Shape` is an ordinary record: the name of the type, its fields with their types and defaults, the cases of an `enum`, and what is in a list, a map or a `T?`.

| Decision | Reason |
|---|---|
| Ordinary Drip that gives a text, and no way to loop over the fields of a `T` in a normal function | The second one needs types as values, a second language inside the first |
| A plugin writes only the body. Name, inputs and result are in its file | Whoever reads the app sees each function that exists, and no code changes by itself. So the spec's "no macros that change code" stays true |
| Nothing is written at the type, such as `derive Json` | It works for a type from another plugin too |
| The type comes from where the result goes | It's how functions for any type work already, so there's no new way to call one |
| A field with `private` in it makes the text of `encode` private | The rule for [private values](spec.md#private-values) says it already, and the body is checked by it |

- `drip expand app.drip 'json.decode<Mark>'` shows what was made. A mistake in it shows that code, and says that the plugin wrote it. The app is
  named because the types are in it, and the quotes keep the shell away from the `<`.
- `decode` gives a `T!`. What came from outside is checked once, there.

Decided while it was built:

| Decision | Reason |
|---|---|
| `Shape` has a map with each type once, `types`, and a field says its type by the name there | A type can contain itself, so a shape inside a shape would never end |
| A `T` for each `Shape`: `made by copier` with two gets two | So one record can be turned into another |
| What was made sees the names of the plugin's file, and the types it is for, also without `pub` | It stands for code of the plugin. The app gave it these types by calling it |
| The result is private when an input can hold something private. In a function for any type nobody knows that, so there it always is, unless the same `T` is in the result: its fields say it themselves | The result `text` says nothing about the type. Without the rule, `encode` around a `T` would let a password out |
| The function that writes can give a `text!`, and `fail` says why a type doesn't fit | "a `Socket` has no JSON" at the call is better than a mistake in made code |
| Each one that is made can pause and needs an effect only as its code says | It's the rule for any function, so there was nothing to add |

### The plugin `json`

[`plugins/json.drip`](../plugins/json.drip) is ordinary Drip: `json.decode` and `json.encode`, with nothing in the engine for it. `drip docs json` says how each type is written. A
mistake says its place, such as `marks[3].grade isn't a number`, but doesn't quote a private value.

Reading 1,000 records of 8 fields, 141 KB, on a cloud machine. The middle one of 41 runs:

| | Time |
|---|---|
| `json.decode` | 6 ms, and 9 when it compared texts and not the numbers of characters |
| By hand, one character after the other | 14 ms |
| By hand, cut at each `"`, knowing the order of the fields and checking nothing | 2 ms |
| `json.encode` | 1 ms |

In a list of 1,000, a whole number takes 0.4 µs, a `num` 0.5 and one with 17 digits 2, and a `time` 1.3.

Half of a pair such as `\ud83d\ude42` without the other one becomes `�`. No text can hold it, and some servers cut a text there: losing half an emoji is
better than losing the page.

Another name for a field, such as `firstName` or `class`, is written at the field: `first_name: text as "firstName"`.

| Decision | Reason |
|---|---|
| No rule such as "`first_name` also reads `firstName`" | Reading could try both, but `encode` has to choose one, and a server drops a name that it doesn't know without a word. Nor does it help with `class`, `type` and `_id`. A server that uses both kinds needs the names at the fields anyway |
| `as` and a text, after the type | It's how other languages say "under this name", it can hold any name, and it's found with a search for `firstName` |
| Cases of an `enum` too | A server says `"at_risk"`, and a case in Drip begins with a capital |
| It's in the `Shape`, as `outside` | So each plugin gets it, such as one for a table or a database. JSON is nothing special in the language |
| A `saved` keeps the first name | Nobody outside reads it, and `was` is there to rename |

A `num` and an `int` [from a text](spec.md#numbers):

| Decision | Reason |
|---|---|
| `"..".num()` and `"..".int()` can fail | People and servers write these texts. A bug would stop the app for a letter in a field |
| An instruction, `ReadN`, for the `num` | The last digit is right only when it's worked out with whole numbers of up to a thousand digits. Rust has that already |
| `int` is a few lines of Drip | It needs nothing new, and is fast enough for what people type |
| `1,5` is an error | In another language it's 15 tenths, or 1500 when three digits follow. Only the app knows what its field asks for |
| `.5`, `5.` and `+5` are fine, and `inf` is an error | People type the first ones. Nobody means the last one, and it would go on through every sum |

A `date` and a `time` [from a text or a number, and back](spec.md#types-of-your-own-from-others):

| Decision | Reason |
|---|---|
| `"..".date()` and `"..".time()`, as `t.date(in: zone)` is there already | One word to look for, and a dot after the text finds it |
| `"{t}"` is `2026-12-24T18:45:00Z`, and `t.show()` stays for people | It's the same for a number: `"{n}"` is for servers. No third way to write a time is needed |
| A number becomes a time with `Clock.epoch() + n * 1ms` | The unit stands there. With `time(n)` one of seconds would be in January 1970, and nothing would say so |
| A time without `Z` or an offset is an error | Nobody can tell which moment it is, and a guess is right on the phone of the developer only. An app that knows better writes `"{it}Z".time()` |
| `json` writes a time as a text, and reads a number as milliseconds | The text says what it is. For a server that wants a number, take a `duration` since `Clock.epoch()` |
| A `date` in JSON with a time in it is an error | Which day it is depends on the zone, which the app has to say. It takes a `time` and then `t.date(in: zone)` |

## Names that a plugin adds

A function made from a type has one name, which stands in the plugin. A form for a record needs several, and what they look like depends on the fields: a type for what
was typed so far, a view, a function that reads it. The line that asks for them says what they are called:

```
use form.of(Outing) as outing          // `outing.Form`, `outing.Draft` ..
use links.to(Course) as course_link    // `course_link.write(id)`, `course_link.read(link)`
use sample.of(Outing) as samples       // `samples.one(3)`, `samples.many(20)`

saved draft = outing.draft()

screen Plan() { outing.Form(draft) { new => save(new) } }
```

This one is a real plugin, see [forms](forms.md). **`form.of` runs while the app is built, gets the `Shape` of `Outing` and writes a small file.** What is `pub` in it is there as `outing.Form`, like the names of any other file.

| Decision | Reason |
|---|---|
| Every name that was added stands behind one that the app wrote, `outing.` | Who reads `outing.Form` finds `outing` in the same file, at the top, with the plugin and the type in that line. Nothing appears in a file by itself, and no name of the app can clash |
| A form of `use`, and no new word | It does what `use` does: it brings names from somewhere else. `as` means "under this name" already |
| `form.of` is an ordinary `pub fn of(shape: Shape) -> text!` | The same `Shape`, the same limits and the same way to run as after `made by`, so a plugin's author learns one thing |
| It stands at the use, and not at the type | It works for a type of another file or plugin, and a type has only what somebody needs |
| A screen can stand there too. Its `Shape` has the kind `.Screen`, with its inputs and what it answers | A link needs them, and a screen is no type |
| Only types and screens stand in the brackets, and no other inputs | None of the three examples needs one. A link's address can come with links themselves |
| What is written can have `fn`, `type`, `enum`, `view` and `let` | They do nothing by themselves. A `state`, an `on`, an `answer` or a `needs` reaches the whole app, and has to stand where the app's reader sees it. A view can have a `state` as always |
| The same line in two files gives the same names, made once | So a draft that one file makes fits what the other takes |
| It can be made from what another line made: `use sample.of(outing.Draft) as drafts` | It's a type like any other. In a circle, the build says so |

- `drip expand app.drip outing` shows the file. A mistake in it shows its line and the `use` that asked for it, and `fail` in the plugin says at that `use` why a type doesn't fit.
- `drip at` offers these names where they fit, like any others.
- Sample data alone doesn't need any of it: `fn one<T>(seed: int) -> T made by ..` works, and is better for a single function.

**Not there:** a list of all screens for a plugin, so that one function opens any link. An app writes a `match` or tries one after the other, and sees there what can be opened from outside.

## A `let` of a file

It's [worked out once](spec.md#names), as a state of the app that nobody sets.

| Decision | Reason |
|---|---|
| The build runs each one, also those that nothing uses | A bug at the start would keep the app from opening at all, for everyone. It can't read anything from outside, so on a phone it does the same as in the build |
| Plain values go into the code where they're used | Reading a state takes longer than a number that is there. That is up to 8 numbers and texts of 200 bytes, such as an `enum` |
| Lists, maps and records are made at the start, and not when they're first used | The first use can be while drawing, where nothing can be set. The start is after the check of the build, so it's known to work and to end |
| They are made by code and not kept in the module as values | It needs no new instruction, and most are written as lists anyway. For a table with thousands of entries, values in the module could be faster |
| A changed record stays changed, for all | It's what a record does everywhere else. Refusing it would need a second kind of record that can't change |
| The name of the state has a number made of its code | A new version with another list gets that one, and one that changed elsewhere keeps the records that a state may point to |

## Calls with a dot

`course.percent()` is the same as `percent(course)`. It finds, in this order:

1. a field, or a function that the language has for this type
2. a function of this file whose first input has that type
3. a `pub fn` of the file where that type is written. So `page.rows("#table")` works, because `html` has both `Page` and `rows`

- **Two that fit don't build.** A field counts only when it holds a function, because nothing else can be called. The rule also counts when a later version of the language gets a function with the same name, so a call never changes its meaning in silence.
- Functions of any other file need their name in front, as now: `money.format(12.5)`. Else one more `use` could change what a call means.
- Nothing else is new: no classes, and no functions inside a type. `drip at` lists what fits after the dot, and that is most of the use.

## Work that nobody waits for

The spec has no word for it, [on purpose](spec.md#events): an event may pause, and a tap runs to its end, also when its screen has closed. So this is only for work that is nobody's
event. **An effect that is only told, with an answer in Drip, does that**, and both are part of step 10:

```
// plugins/sync/sync.drip
pub effect Sync { note(id: int) }
answer Sync { note(id: int) { .. } }
```

What has to be true, with a test for each:

- It starts only when the event that told it went well up to there. After a bug or an `else undo` before that, it never starts.
- It's an event of its own, so it can change state, and an `undo` in it undoes only that.
- It belongs to the scope that told it, and ends when that scope closes. So nothing goes on for an account that signed out.
- An error has to be handled in the answer, or it doesn't build. A bug goes to [`Bugs`](native.md#the-log-and-bugs), as any other.

All four are true, with tests in `crates/drip-compiler/tests/told.rs`. The scope is the one of the last function that runs inside of one, so a helper of the app
that is called from `Account` tells for `Account`. A screen doesn't count, because a tap runs to its end too. Something that has to go out after signing out, such as
`Track.event("signed_out")`, is told by the app, and not in `Account`.

**Left out: `background { .. }` around any block.** Its errors would have no place to go, and the block would hold names of an event that is over.

## Layouts

A timetable, a circle of icons and lines of tags become plugins. **A layout is an ordinary view around the part `arranged`, which gets two functions:**

```
pub view masonry(columns: int = 2, body: view) {
  arranged(area => in_columns(area, columns), area => below_each(area, columns), gap: 8) { body() }
}

fn in_columns(area: Area, columns: int) -> Placed { .. }
fn below_each(area: Area, columns: int) -> Placed { .. }
```

The first says where each part begins across and how wide it is, the second the same for down. [layout.md](layout.md#a-layout-of-ones-own) has all that they get and give.

| Decision | Reason |
|---|---|
| Two functions, and no `pub layout Masonry(..) { }` | A `view` has inputs with defaults, a block and a place in a file already. A new word would be a second way to say all of that, and the module needs no new instruction |
| Across first, then down | The [two rounds](layout.md) that the engine has. So each part is measured once, however deep layouts are inside each other |
| They get sizes and give a list of places, in the same order. They can't ask a part for anything | So none can be asked twice. What can still go wrong is a wrong number of places, and that is a bug |
| Places count from where reading begins, in units | From right to left needs no word in a plugin, and neither does another screen |
| They may read a state or a record, but can't change one or pause | The engine notes [what a view reads](views.md#what-a-view-reads) anyway. With the same notes for a layout it knows when to ask again, and doesn't even draw the view |

- **It never runs in a frame.** Scrolling, a motion and another theme don't lay out anything, and that stays.
- When it has a bug, goes over its steps, or gives a wrong number of places or a place that is no number, its parts are placed like in a `column`, and the bug is reported. A screen is never
  empty because of it.
- **`column`, `row`, `stack` and `grid` stay in Rust.** They work out only what has changed, and every screen is made of them. But they have no other abilities: [a test](../crates/drip-compiler/tests/layouts.rs)
  writes [each of them as a plugin](../crates/drip-compiler/tests/boxes.drip) and compares every place in random screens. That is how we know that the interface is enough.

## Tables

A list in memory is right up to some thousands of records. For more, a plugin brings `Table`, with SQLite in its native half:

- `Table` is an effect, with handles. [Functions made from a type](#functions-made-from-a-type) turn rows into records and back. So the engine needs nothing new.
- A screen shows a page of it through a `source`, and a change makes that source old. So it's shown, fetched and tested like everything else.
- It isn't `saved`: an event that changes a state and a table isn't one whole. The guide has to say so.

[Another store behind `saved`](saved.md#another-store) is there for the engine, with tests that stop it at every point. `Table` gets such tests too.

## Kernels

A kernel is a pure function with numbers, colours, `if` and loops with a fixed count. **It's an ordinary `fn`, without a word of its own**, and the compiler checks it where it's used as one:

| Used for | What it becomes | When |
|---|---|---|
| A [track](later.md#one-track-for-layers-2-3-4-and-6) | A list of points, worked out before it's needed. Any pure function will do | Version 1 |
| A [shader](later.md#shaders) | AGSL, later Metal and WGSL, with the other fill for phones that can't | After version 1 |
| Motion that depends on two moving things | A small program in the renderer, that the phone checks before it runs | After version 1, once a screen needs it |

- The cost of one pixel or one frame is counted when the app is built, and has a limit.
- A library of kernels is a plugin with `pub fn`. Its own tests use them as kernels, so a mistake shows there and not in an app.
- **One rule doesn't hold in a shader:** a `num` can differ a little between phones. And a phone can't check the text of a shader, so there the signature of the release has to be enough.

## Warnings from plugins

```
// In the plugin `time`
pub fn shown(at: time, as: text) -> text checked by pattern { .. }

fn pattern(of: Use) -> [UseWarning] {
  match of.inputs[1].value {
    .Text("YYYY") => [UseWarning { code: 1, input: "as", message: "`YYYY` is the year of the week", write: "\"yyyy\"" }]
    _ => []
  }
}
```

**`pattern` runs in `drip check`, once for each different use of `shown` in the app, and gives what to warn about.** The app's author sees `warning time/1` at their own line, and
`drip fix` puts what `write` says in place of the input.

| Decision | Reason |
|---|---|
| `checked by` and an ordinary function, as with `made by` | The reader of `shown` sees that somebody looks at its uses. A function that is found by its name alone would be hidden, and wrong without a word when its name is misspelt |
| It stands at a `fn`, a `word fn`, a `view`, a `behavior`, a `screen` or a `type` of the same file | So a plugin sees only uses of its own things. If it saw all code, the way the compiler keeps code would be fixed for good, and a plugin could complain about what isn't its business |
| Not at the functions of an effect | `needs` looks at addresses already, and most plugins have functions around their effect. Open again when a plugin shows a case |
| A `Use` has the types and what is written out: a text, a number, a case, `nil`, or that it's left out. All else is `.Unknown` | More would be the source itself. A value that is worked out can be anything, and a warning about it would be a guess |
| The number is the plugin's, and the name before it comes from the file: `code: 1` is `time/1` | No plugin can use the code of another one, or of the language |
| `ignore time/1` in `app.drip` turns it off for the whole app | An app has one opinion about it, and `app.drip` holds what the app decides about plugins already. The reason fits behind it as a comment |
| Only for code of the app. Not for other plugins, nor for the plugin's own file or what was made | Nobody who reads the warning could do something about it |
| It runs only in `drip check` and `drip fix`, and only when the app has no mistakes | So it can't stop or slow a build, a test or a release |
| A check that has a bug, never ends or gives nonsense is the warning `time/0`, once. The app can ignore that one too | The author of the app has to know that nobody looks any more, but can't mend it |
| `drip fix` keeps a change of a plugin only when the app still has no mistakes with it | The plugin's author can't know each place where the change goes |

## More from native views

A native view gets values, functions and [other views](native.md#views-inside-a-native-view). Two things are missing. Both are only designed.

### A size of its own

A web page or a chart knows how tall it is at a width, and Drip doesn't. Today a script has to say a height.

```
class Page(app: App) : PageView, Sized {
    override fun show(html: String) { ..  sizes.tall(at = width, is = 1840) }
}
```

| Decision | Reason |
|---|---|
| **The plugin says its height, and the engine never asks** | Android measures views only on its main thread, and layout runs on the engine's. In a fast fling the main thread waits for the engine, so an engine that waits for it too would stop both |
| It says it for one width, in pixels. One for another width than the part has now does nothing | The part can have become wider on the way, as when the phone is turned |
| Until then the part has the last height that it had at this width, and at first the `height` of its look or none | After a second visit nothing jumps. In a list a row that grows moves only what is below it |
| A `height` that a script writes always counts | The rule for every part |
| It goes the way of `pictured`, by which a picture tells its size: one event more, and no other wire | The engine knows already what to do with a size that comes late |
| After three new heights for the same width and the same values, the engine keeps the last one and tells the developer | A page that asks how tall it is and then grows would lay out the screen in each frame |
| Not together with a block | With one, the size comes from the content. Two owners of one size would never agree |

Only a class with `Sized` gets `sizes`, and `drip native` writes nothing new. The list of a release has a mark for it, so `if has` works as before.

### Many children that a native view places

Pins on a map: each one is a small Drip view, and only the map knows where 12.97 north is.

```
phone("Map", centre: centre) {
  for shop in shops { pin(shop.id, at: shop.place) { badge(shop.name) } }
}

class Map(app: App) : MapView {
    override fun pin(key: Long, at: Spot, view: View) { .. }
    override fun gone(key: Long) { .. }
}
```

| Decision | Reason |
|---|---|
| Each child is laid out alone and is as large as its content. Then the plugin gets it with its values, `at` here | So a new pin changes no other one, and nothing has to know where it is |
| The plugin only moves it. It never sets its size | Moving 100 views in a frame needs no layout and no engine |
| A key says which child is which, as in `for` | A pin that stays keeps its state and its motion |
| **The plugin says which places it shows, and only what is there gets drawn.** Scripts give the pins as a list, not as a loop that runs through all | 10,000 shops with 20 of them on the screen should cost as much as 20. It's what a `list` does with its rows |
| A screen reader goes through them in the order of the script | The order on a map changes with each move |
| Fingers follow the rule of a block: the innermost goes first | One rule for both |

- **What to do until then:** give the map a list of values, with an `Image` for each pin, and let it draw them. For hundreds of pins that stays the better way.
- **What has to be found out first:** how much later than its map a pin moves when both are drawn by different parts of Android, and whether anybody misses it. A map plugin that draws
  on a surface of its own is a frame ahead of the views above it.

## Why no abilities of one's own

`ability Codec { .. }` is the largest change in the list: every type would have to say what it can do, and each call would have to look for it. What the list wants it for is done by smaller things.
A function takes another function (`by: (T) -> num`), and a codec is a function made from the type. When a plugin shows a case that neither can do, this is open again.
