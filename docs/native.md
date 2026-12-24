# Native halves of plugins

A plugin does what only the phone can do in Kotlin, in Rust or in both. This page says how such code is called. Everything here works
from types that the build writes from the Drip side, so code that doesn't fit an effect doesn't compile. **Our own plugins use the
same interface.** There is no other way in.

- What an effect looks like, and who does its work: [spec.md](spec.md#effects)
- What a plugin needs from the phone, such as permissions: [design.md](design.md#what-a-plugin-needs-from-the-phone)

## A plugin with a native half

```
plugins/http_android/
  http_android.drip          use http  answer Http
  plugin.drip                What it needs from Android
  native/HttpAnswer.kt       In Kotlin, one file for each effect
  native/lib.rs              Or in Rust: one file for all its effects, with what it needs beside it
```

`drip native main.drip out/native` looks at an app and its plugins, and writes:

| File | Holds |
|---|---|
| `kotlin/http.kt` | For each plugin with effects or native views: its types and an interface for each of them, in the package `plugin.http` |
| `kotlin/Plugins.kt` | Which class does which effect, and which class draws which native view |
| `rust/plugins.rs` | The same for the plugins in Rust |
| `kotlin/files` | The files in Kotlin to compile, one on each line |
| `made` | A name for all native code of the app, which is also in the code itself. [`drip built`](release.md#whether-the-list-of-an-app-build-is-true) compares it with the list of a release |

- **It stops when `http_android` says `answer Http` and has no code for it**, or when both languages have some. The types and interfaces
  are written before that, because whoever writes the code needs them.
- `drip build` and `drip release` stop when the app uses an effect that nobody answers, or waits for its event, and show the line. What a
  test does isn't looked at, because tests answer effects themselves.
- It begins each file with a line that says where it comes from, and only takes away files with that line.
- The library in Rust is built with `DRIP_PLUGINS=out/native/rust/plugins.rs`. Without it, there are no plugins in Rust.

## In Kotlin

```
package plugin.http_android

class HttpAnswer(private val app: App) : Http {
    override fun get(call: Tries<Page>, url: String) = call.work {
        val connection = URL(url).openConnection() as HttpURLConnection
        call.onCancel { connection.disconnect() }
        ..
        call.done(Page(body, status))
    }
}
```

- The class is called like the effect with `Answer` after it, in the package of the plugin that answers. It gets the `App`.
- It imports the interface and the types from `plugin.http`, and `App`, `Call` and the others from `drip.plugin`.
- `Engine(context, Plugins(App(context)))` runs an app with the plugins in Kotlin. [android/README.md](../android/README.md) says the rest.
- There is one object, made when the app first uses the effect. It ends with the engine, so it can keep what is open in fields.
- Rust has the same: `pub struct HttpAnswer` with `fn new(app: App) -> Self`, which implements the trait
  `crate::plugin::http::Http`.

| In the effect | In Kotlin | In Rust |
|---|---|---|
| `get(url: text) -> Page!` | `fun get(call: Tries<Page>, url: String)` | `fn get(&mut self, call: Tries<Page>, url: String)` |
| `name() -> text`, `flush() -> nil` | `fun name(call: Call<String>)`, `Call<Unit>` | `Call<String>`, `Call<()>` |
| `event(name: text)`, which is only told | `fun event(name: String)` | `fn event(&mut self, name: String)` |
| `open<T>(run: (Session) -> T!) -> T!` | `fun open(call: Tries<Unit>)` | `Tries<()>` |
| `on code: text` | `CameraEvents(app).code("..")` | `CameraEvents(app).code(..)` |

| Type | In Kotlin | In Rust |
|---|---|---|
| `int`, `num`, `bool`, `text` | `Long`, `Double`, `Boolean`, `String` | `i64`, `f64`, `bool`, `String` |
| `duration` and `time`, `date` | `Long`: milliseconds, days since 1970 | `i64` |
| `[T]`, `[K: V]`, `T?` | `List<T>`, `Map<K, V>`, `T?` | `Vec<T>`, `drip_plugin::Map<K, V>`, `Option<T>` |
| `Image` | `Image(file)`, with its `path` | `Image::file(path)` |
| A `type` with fields | A `data class` | A `struct` |
| An `enum` | A `sealed interface`, with an object or a class for each case | An `enum` |
| A `type` without fields, which is a handle | A class with its `number` | A `struct` with its `number` |

- A name that means something else in the other language gets `_`: an input `for` is `for_`, and a function `use` is `use_`.
- `private` is only a rule for scripts: the plugin gets the value, and must not log it.
- **`drip check` refuses what native code can't get**: functions, views, scopes, a `type` with `<T>`, what the language keeps open, such as a
  `Theme`, and an `enum` that can be an error. Its messages take room in the value, and the list of a release doesn't have them. So an
  update could change that room while the native code still has the old one.

## A call

| Call | From | Does |
|---|---|---|
| `call.done(value)` | Any thread, at any time | The script goes on |
| `call.fail(Error.Offline)` | The same | Only in `Tries`, for `T!`. `Error.Failed("..")` has a text for the user |
| `call.onCancel { }` | Any thread | Runs once, on the engine's thread, when nobody waits any more. At once if that already happened |
| `call.work { }`, `call.main { }` | Any thread | Kotlin only: runs the block on a thread for slow work, or on Android's main thread |

- **The functions of an answer run on the engine's thread and must return at once.** While one runs, the screen can't change. Slow
  work goes to `work`, and Android's views to `main`.
- The first answer counts. A second one, or one after a cancel, does nothing, so nobody has to check.
- **An exception in the function, in `work` or in `main` is a failure:** the script gets `.Failed`, and the developer hears the plugin and the kind of
  exception. Its message may hold something private, so it isn't told. Without a `T!` there is no failure to give: the task waits, and the
  developer hears why.
- **`.Offline`, `.Denied` and `.Full` promise that nothing happened,** so a script may do it again. When that isn't sure, such as after a
  connection that broke off, it's `.TimedOut` or `.Failed`. See [the kinds](spec.md#kinds-of-errors).
- A plugin only fails with the `Error` of the language, because a script that has another plugin tomorrow should still know the reasons.
  An effect with an `enum` of its own for failures can only be answered in Drip.
- What is told has no `call`. It happens in the order of the script, when the event pauses or ends without a bug. Whoever answers keeps what
  can't be sent yet.
- When the engine ends, everything that is still open is closed, and every call that waits is cancelled.
- **The engine asks before the plugin:** an address outside `needs` never reaches the plugin. The script gets `.Denied`, and the developer
  the address and the reason. Without a `T!` the task waits.

A function that needs the user's yes, such as for the camera, is called [only after it](design.md#asking-the-user). So a plugin asks nobody, but
the user can take the yes back at any time.

## Handles

- **A function with a block opens something.** `call.done(Unit)` says that it's open. The script gets a handle, `Session`, and its `number` is
  `call.number`. The plugin keeps what is behind it, such as in a map by that number.
- `call.onCancel { }` closes it. The engine calls that once: when the block is over, also after a failure or a bug, when the
  user leaves, or when nobody waits for the opening any more.
- Other functions get the handle as an input: `fun scan(call: Tries<String>, camera: Session)`. One that is closed can't come, because it
  can't leave its block.

## Pictures

- **An `Image` is the path of a file, and the plugin keeps the file.** So the engine holds nothing for it, and nobody has to close it. The renderer
  reads the file when the picture comes on the screen, about as large as it's shown.
- Another picture gets another file name, because the renderer keeps what it has read by that name. When the file is gone, nothing is shown.
- A picture from the web is an effect like any other: `source photo: Image? = Pictures.load(url)`. So `needs`, waiting, failing, trying again and tests
  are those that every `source` has, and a row far down fetches nothing.
- A script can keep an `Image` in a state, but not in a `saved`, because Android may clear the folder.

## Examples

The app in [samples/phone](../samples/phone/main.drip) has plugins that use nothing but this page:

| Plugin | Shows |
|---|---|
| [http_android](../samples/phone/plugins/http_android) | Slow work, cancelling, which failure is which, and two effects done by one plugin. It only follows a server to itself, because the engine has checked no other address. Cookies are missing: a script can't say yet whose they are |
| [html](../samples/phone/plugins/html.drip) | Needs no native code: a reader for web pages in Drip, so it changes over the air |
| [share_android](../samples/phone/plugins/share_android) | Work on Android's main thread with the app's screen, and `.Denied` without one |

## Native views

```
// plugins/maps/maps.drip
pub view map(place: text, moved: (Spot) -> nil) { phone("Map", place: place, moved: moved) }

// plugins/maps/native/Map.kt
package plugin.maps
class Map(app: App) : MapView {
    override val view = ..
    override fun show(place: String, moved: (Spot) -> Unit) { .. }
}
```

- `phone` works only in a plugin. The name is written out, so that the build finds the class. **All that the class gets comes after it, each
  with a name.** `drip native` writes the interface `MapView` from that, so a class that doesn't fit doesn't compile.
- The object is made on the main thread when the part comes on the screen. `show` is called there right after that, and again when something
  in it is another one. When all is the same as before, nothing is sent. The part has the size that Drip gives it.
- **Values are those that an effect takes**, and a `private` one gets there under the same rule. A record is copied. When a script
  changes a field of it, the view gets it again, although no script read that field.
- **A function gives nothing back**, because a native view can't wait for a script. It can be called on any thread, and what it gets goes to the engine
  right then. One that takes nothing runs once at a time, like that of a button. One that takes values hears of every call.
- **An old function does nothing.** It's old when the script gives one in its place that does something else, such as one that took another value
  along, and when the view is gone. One that is the same after drawing again goes on, so a finger that drags isn't cut off because a number
  beside the map changed.
- A name that is part of a look, such as `width`, belongs to the look. The value says the type, so one that doesn't, such as `[]`, first has to be an
  input of the view around it.
- A class gets the same names, types and order wherever it's shown, because it has one `show`.
- `if has maps.map { maps.map(place) } else { .. }` asks whether the app from the store has it, **with these inputs**. Until everybody has a build
  with the view, `drip release` wants it. A permission for it stands in `plugin.drip` as for an effect: `permission: ".." for Map`.
  The view itself has to do without until the user has [allowed it](design.md#asking-the-user).

### Views inside a native view

```
// plugins/sheets/sheets.drip
pub view sheet(open: bool, close: () -> nil, content: view) {
  phone("Sheet", open: open, close: close) { content() }
}

// plugins/sheets/native/Sheet.kt
class Sheet(app: App) : SheetView {
    override val view = FrameLayout(app.context)
    override fun content(view: View) { this.view.addView(view) }
    override fun show(open: Boolean, close: () -> Unit) { .. }
}
```

- **Drip owns the size and what is inside. The plugin owns where that goes and what happens around it.** So a layout never waits for a
  plugin, and a plugin never has to know a script.
- With a block, `SheetView` has one function more. **`content` gets everything in the block as one view**, once, before the first `show`. The plugin puts
  it into its own `view`, and may move it, turn it, clip it, make it fainter, and take it out and put it back. Nothing else changes these values.
  The keyboard closes when the field that has it goes out.
- The content is always as large as the part, also when the plugin's view leaves it less room. Then a part of it can't be seen.
- **The engine takes the content out at the end**, and also what was in it. A plugin keeps no list of what to clean up. After another activity
  there is a new object of the class, with a new `content`.
- For everything else the part is a `box`: it has a look, a `pad`, taps, drags and motions, and it's as large as its content when nothing else is
  said. Inside, a tap, a state, a `saved`, a track and an update over the air work as anywhere. The plugin hears nothing of them.
- **The finger belongs to the innermost view that can move its way. What that doesn't need goes to the one around it.** Parts of Drip keep to
  that by themselves. A plugin that wants drags keeps to it with Android's nested scrolling: say yes in `onStartNestedScroll` for its direction, take
  a drag in `onInterceptTouchEvent` only while `nestedScrollAxes` hasn't that direction, and use what comes in `onNestedPreScroll` and
  `onNestedScroll`. [Pull.kt](../android/demo/plugins/stand_in/native/Pull.kt) does all of this.
- Focus, the Tab key, screen readers and dialogs go through the plugin's view as if it weren't there. For that it has to be in the same window: a view that
  opens a window of its own, such as Android's `Dialog`, can't have the content in it.
- A shadow that reaches out of the content is cut off by Android, unless the plugin's view has `clipChildren = false`.
- `if has` and `drip release` tell a class with a block from one without. A class has a block everywhere or nowhere.

## What comes later fits in here

- **`log`, and reports of bugs:** both are only told. Their plugins in Kotlin are made before the first event, so a report can be sent
  when no script runs. That is the one thing they need that isn't here yet.
- **`timeout`** ends a call like any other cancel, so plugins have nothing to do for it.
- **`Language.fill`** gives a list of texts for a list of texts, which is an ordinary function with `T!`.
- **An engine without a screen**, for jobs: `app.activity` is `null` there. A plugin that needs a screen fails with `.Denied`.

## Decisions

| Decision | Reason |
|---|---|
| Written types and interfaces instead of lists of values | A wrong answer was a bug on the phone, and now it doesn't compile |
| Two classes, `Call` and `Tries` | Only what can fail has `fail` |
| `onCancel` at the call, and no function `cancel` | The code that stops something is next to the code that began it, and there's no list of calls to keep |
| A handle is the number of its call | It needs no counting, and it closes with the call |
| No `enum` that can be an error, and nothing that the language keeps open | The room that they take isn't in the list of a release, so an update could change it unseen |
| An `Image` is a path, and not a handle with a number | The plugin that made it knows best how long to keep it. Bytes in the engine would be there twice |
| How values lie next to each other belongs to the version of the code | An app with older native code refuses a newer module. So a change of the layout needs a new version |
| `on` for an event that nobody sends stops the build | It would never come, and nobody would hear why |
| Failures only with `Error` | Every plugin for an effect then fails for the same reasons |
| `drip native` is a command of its own | A build of an app without native plugins doesn't need it |
| A native view gets values with types and not one text | Every plugin had to write and read a text of its own, and a mistake in it showed on the phone |
| The inputs of `phone` are declared nowhere | The view around it names their types already. A second list would only repeat them |
| A function of a native view ends when another one takes its place, and not each time the view is drawn | Whoever holds it now would have to be told each time, also when nothing changed |
| A plugin gets one view for its whole block | With each child on its own, a plugin would have to keep up with every row that comes and goes. [open.md](open.md#many-children-that-a-native-view-places) has a design for pins on a map |
| A native view with a block is a part of its own, known when it's made | A part that holds nothing, and any other part, does no work for it |
| The inner view goes first when both want a drag | So does Drip inside itself. A list in a sheet has to scroll before the sheet closes |
| The inputs of a native view are in the list of a release | A script over the air would otherwise give a class what its `show` doesn't take |
