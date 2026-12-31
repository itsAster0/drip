# What a plugin can add

| What | How | Looks like |
|---|---|---|
| Functions and types | `pub fn` `pub type` | `money.format(12.5)` |
| Something the phone does | `pub effect` | `Http.get(url)` |
| Blocks that read like keywords | A function whose last input is a block | `retry(3) { sync() }` |
| Words that make a name | `pub word fn` | `job Sync(every: 2h) { sync() }` |
| Functions that look into a type | `made by` | `table.row(mark)` |
| Names for a type or a screen of the app | A function that takes its `Shape` | `use form.of(Outing) as outing` |
| Warnings about its own things | `checked by` | `warning background/1: ..` |
| Parts | `pub view`, or a native view in `phone` | `chart(marks)` |
| Layouts | `pub view` around `arranged` | `masonry(3) { tags() }` |
| Behaviours for any part | `pub behavior` | `card { Swipe { remove(c) } }` |
| Looks and themes | `pub look` `pub theme` | `Theme.use(Paper)` |

What only calls Android needs no native code: the plugin `os` does it [from Drip](../os.md), and `drip android <class>` writes the types.
Only other [native views and most effects](../native.md) need native code, in Rust or Kotlin. `drip native main.drip out` writes the interfaces for it.

```
pub effect Torch {
  turn(on: bool) -> nil!
  on changed: bool
}

pub type Job { name: text, every: duration, run: () -> nil! }
pub word fn job(name: text, every: duration, run: () -> nil!) -> Job { Job { name, every, run } }
pub behavior Swipe(away: () -> nil) {
  let drag = drag(.Across)
  action("Remove") { away() }
  look { move_x: drag.x }
  on drag.end { if abs(drag.x) > 120 { away() } }
}
```

- An effect only says what it looks like. Whoever does the work is apart, so an app can bring its own and tests can answer it. An effect checked against a host takes an input, as in `pub effect Http(host: text) { get(url: text) -> Page! }`, with `url: text` first.
- A native answer to an effect with `on` events can override `listening(event, yes)` to start work on the first visible listener and stop on the last, hide or shutdown. Without an `on`, nothing runs. See [native.md](../native.md#observing-an-app).
- A function without `->`, such as `event(name: text)`, is only told: nobody waits for it. With `-> nil` the caller waits until it's done.
- `answer Track { event(name: text) { send(name) } }` does the work in Drip, with every function of the effect. Beside the effect it's the default.
- In `plugins/reports.drip`, `answer Bugs { found(bug: text, release: text) { } }` hears of [each bug](../native.md#the-log-and-bugs) once. Choose it with `answer Bugs with reports` in `app.drip`. After `Replay.record(true)`, `Replay.now()` in it gives [what the user did](../replay.md), without anything private.
- Append optional inputs to a plugin call only when their defaults preserve the old behaviour. For example, a printer can add `copies: int = 1` if it used to print one copy. Give different behaviour a new name.
- An answer in Drip can leave out trailing inputs with defaults. Keep the other names in order so two texts cannot trade places.
- `test answer Torch { turn(on: bool) -> nil! { lit = on } }` beside the effect answers in the tests of every app that uses the plugin, and is in no app. It may use state. `Clock.wake(name, at)` in it runs the word with this name at that time.
- What has to be closed takes a block that gets it: `(Session) -> T!`, with a `type Session { }`. The engine closes it however the block ends, and nothing can keep it: `Camera.open() { camera => Camera.scan(camera) }`. A test says `answer(Camera.open, nil)`. For a connection it also has a function that gives [the next messages](../native.md#connections).
- A word works at the top of a file or in a scope. It can't use effects or state. Its name stands for what it made: `CheckForChanges.name` is `"main.CheckForChanges"`.
- `pub fn row<T>(of: T) -> [text] made by cells` has no body. The function `cells` takes a `Shape` and gives a text with the body, in the build and for each type. The result is private when a field is. `drip expand app.drip 'table.row<Mark>'` shows what was made. The plugin `json` is built so.
- `use form.of(Outing) as outing` asks the plugin `form` for a file about `Outing`: its function `of` takes a `Shape` and gives the text of it, in the build. What is `pub` in it is there as
  `outing.Form`. A screen can stand there too, as in `use links.to(Course) as course_link`. `drip expand app.drip outing` shows the file. It can hold `fn`, `type`, `enum`, `view` and `let`.
- With `checked by year` before the block of a `fn`, `view`, `behavior`, `screen` or `type`, the function `year` looks at each use in the app, in `drip check`. It takes a `Use` and gives
  a `[UseWarning]`. `of.inputs[0].value` is what is written there, such as `.Text("YYYY")`, or `.Unknown`. `UseWarning { code: 1, input: "pattern", message: "No year", write: "\"yyyy\"" }`
  marks that input, and `drip fix` puts `write` there. The app turns it off with `ignore dates/1` in `app.drip`.
- A `pub fn` that takes `[ScreenPart]` and gives `[ScreenWarning]` is a check of its own in `drip check --ui`. It gets each screen as a list of its parts, and says which `part` is wrong.
- A behaviour draws nothing. It adds something to the part around it: a `look`, a `tap`, a `drag` or an `on`. With `move_x: drag.x` in the `look` the part [follows the finger](../views.md#tracks), and no script runs for that.
- A `private` value fits only where a `private T` is asked for. What is made from it is private too.
- `arranged(across, down) { body() }` asks two functions [where its parts go](../layout.md#a-layout-of-ones-own), first across and then down. Each gives one `Place { at, size }` for each part, in units from where
  reading begins:

```
pub view steps(by: num = 20, body: view) {
  arranged(area => aside(area, by), below, gap: 8) { body() }
}
fn aside(area: Area, by: num) -> Placed {
  var parts: [Place] = []
  for it, at in area.parts { parts.push(Place { at: at * by, size: it.wants }) }
  return Placed { parts }
}
fn below(area: Area) -> Placed {
  var top = 0.0
  var parts: [Place] = []
  for it in area.parts {
    parts.push(Place { at: top, size: it.wants })
    top += it.wants + area.gap
  }
  return Placed { parts }
}
```

With `use feel`, call `Feel.select()` for a new choice, `Feel.confirm()` for success or `Feel.reject()` for an error. Android respects the user's settings. Test a request with `check(calls(Feel.reject) == 1)`.

With `use sounds`, put `tick.wav` in `sounds/` and call `Sounds.play("tick")` for a quiz answer or a scanned item. Test with `check(calls(Sounds.play) == 1)`. See [short cues](../sound.md#short-cues-built) for defaults (changeable in `settings sounds`). For longer sound see `drip guide sound`.
