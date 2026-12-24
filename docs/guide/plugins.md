# Plugins and the phone

The language itself brings only `App`, `Clock`, `Random`, `Permission`, `Reason`, `Log` and `Bugs`. `Http`, `Camera` and the rest are effects from plugins.

```
use camera
use http
needs Http("bus.example.com")

screen Scanner() needs Camera.scan {
  state found = ""

  button("Scan") {
    let code = Camera.scan() else err {
      found = err.message
      return
    }
    found = code
  }
  text(found)
}

view ScanButton() {
  if has Camera.scan {
    button("Scan a code") { go(Scanner()) }
  } else {
    text("This phone can't scan")
  }
}
```

- `needs Http("bus.example.com")` says what the file may use. Anything else is refused. It takes only the host, also as `"*.example.com"`.
  `Http.get("/stops")` goes to the only one, and with several each call has the whole address, with `https://`.
- A feature that an engine may lack needs `needs` on its screen or `if has`. Without one, the build fails. `if has maps.map` asks for a native view.
- The first use asks the user for permission, and a no is the error `.Denied`. A plugin with `answer Reason` can show [a screen before that](../design.md#asking-the-user), and `Permission.ask(Camera.scan)` asks early.
- An effect starts with a capital, because it may pause: use it in events, never while drawing.
- The plugin that does the work of an effect says `answer Http`. When there are two, `app.drip` picks one: `answer Http with http_android`.
- `drip release app.drip AndroidManifest.xml` makes an update, or says why the store is needed. A native half in `plugins/camera/native`
  says what it needs in `plugins/camera/plugin.drip`. The block `android` there has a line for each permission, such as
  `permission: "android.permission.CAMERA" for Camera.scan`.

## What a plugin can add

| What | How | Looks like |
|---|---|---|
| Functions and types | `pub fn` `pub type` | `money.format(12.5)` |
| Something the phone does | `pub effect` | `Http.get(url)` |
| Blocks that read like keywords | A function whose last input is a block | `retry(3) { sync() }` |
| Words that make a name | `pub word fn` | `job Sync(every: 2h) { sync() }` |
| Functions that look into a type | `made by` | `table.row(mark)` |
| Names for a type or a screen of the app | A function that takes its `Shape` | `use form.of(Outing) as outing` |
| Parts | `pub view`, or a native view in `phone` | `chart(marks)` |
| Behaviours for any part | `pub behavior` | `card { Swipe { remove(c) } }` |
| Looks and themes | `pub look` `pub theme` | `Theme.use(Paper)` |

Only [native views and most effects](../native.md) need native code, in Rust or Kotlin. `drip native main.drip out` writes the interfaces for it.

```
pub effect Torch {
  turn(on: bool) -> nil!
  on changed: bool
}

pub type Job { name: text, every: duration, run: () -> nil! }
pub word fn job(name: text, every: duration, run: () -> nil!) -> Job { Job { name, every, run } }
pub behavior Swipe(away: () -> nil) {
  let drag = drag(.sideways)
  action("Remove") { away() }
  look { move: drag.x }
  on drag.end { if abs(drag.x) > 120 { away() } }
}
```

- An effect only says what it looks like. Whoever does the work is apart, so an app can bring its own and tests can answer it.
- A function without `->`, such as `event(name: text)`, is only told: nobody waits for it. With `-> nil` the caller waits until it's done.
- `answer Track { event(name: text) { send(name) } }` does the work in Drip, with every function of the effect. Beside the effect it's the default. `answer Bugs { found(bug: text, release: text) { } }` hears of [each bug](../native.md#the-log-and-bugs) once.
- What has to be closed takes a block that gets it: `(Session) -> T!`, with a `type Session { }`. The engine closes it however the block ends, and nothing can keep it: `Camera.open() { camera => Camera.scan(camera) }`. A test says `answer(Camera.open, nil)`.
- A word works at the top of a file or in a scope. It can't use effects or state. Its name stands for what it made: `CheckForChanges.name`.
- `pub fn row<T>(of: T) -> [text] made by cells` has no body. The function `cells` takes a `Shape` and gives a text with the body, in the build and for each type. The result is private when a field is. `drip expand app.drip 'table.row<Mark>'` shows what was made. The plugin `json` is built so.
- `use form.of(Outing) as outing` asks the plugin `form` for a file about `Outing`: its `pub fn of(shape: Shape) -> text!` writes it in the build. What is `pub` in it is there as
  `outing.Form`. A screen can stand there too, as in `use links.to(Course) as course_link`. `drip expand app.drip outing` shows the file. It can hold `fn`, `type`, `enum`, `view` and `let`.
- A behaviour draws nothing. It adds something to the part around it: a `look`, a `tap`, a `drag` or an `on`. With `move: drag.x` in the `look` the part [follows the finger](../views.md#tracks), and no script runs for that.
- A `private` value fits only where a `private T` is asked for. What is made from it is private too.
