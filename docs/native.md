# Native halves of plugins

A plugin does what only the phone can do in Kotlin, in Rust or in both. This page says how such code is called. Everything here works
from types that the build writes from the Drip side, so code that doesn't fit an effect doesn't compile. **Our own plugins use the
same interface.** There is no other way in.

- What an effect looks like, and who does its work: [spec.md](spec.md#effects)
- What a plugin needs from the phone, such as permissions: [design.md](design.md#what-a-plugin-needs-from-the-phone)

## Which phones

An Android answer can call `app.fits(key, share, rule)` off the main thread. Give it stable key bytes, a percentage from 0 to 100
and the UTF-8 bytes of a [release rule](release.md#channels-and-shares), empty for all. The same key draws the same phones,
even after an update. Include the plugin name in the key. Zero fits nobody. A bad rule never fits.
A partial share needs a chance that can be kept on this device. No phone facts go to a service.

## A plugin with a native half

```
plugins/http_android/
  http_android.drip          use http  answer Http
  plugin.drip                What it needs from Android
  native/HttpAnswer.kt       In Kotlin, one file for each effect
  native/lib.rs              Or in Rust: one file for all its effects, with what it needs beside it
  native/AndroidManifest.xml Services and receivers, if it has some
  native/res/                Layouts and other resources of Android, if it has some
  native/each/               Files for each thing that the app makes with a word
```

`drip native main.drip out/native` looks at an app and its plugins, and writes:

| File | Holds |
|---|---|
| `kotlin/http.kt` | For each plugin with effects or native views: its types and an interface for each of them, in the package `plugin.http` |
| `kotlin/Plugins.kt` | Which class does which effect, and which class draws which native view |
| `kotlin/More.kt` | With the plugin `os`: the [classes of Android](os.md#classes-to-fill-in) that scripts fill in |
| `rust/plugins.rs` | The same for the plugins in Rust |
| `kotlin/files` | The files in Kotlin to compile, one on each line |
| `AndroidManifest.xml` | [What the plugins bring](#what-android-has-to-know), put into the app's own manifest when that is the third word |
| `res/` | [Resources](#files-for-each-word) of the plugins, when there are some. `res_files` lists them for the next run |
| `baseline-prof.txt` | [What a phone compiles at the install](#what-a-phone-compiles-at-the-install) |
| `made` | A name for all native code of the app, which is also in the code itself. [`drip built`](release.md#whether-the-list-of-an-app-build-is-true) compares it with the list of a release |

- **It stops when `http_android` says `answer Http` and has no code for it**, or when both languages have some. The types and interfaces
  are written before that, because whoever writes the code needs them.
- `drip build` and `drip release` stop when the app uses an effect that nobody answers, or waits for its event, and show the line. What a
  test does isn't looked at, because tests answer effects themselves.
- It begins each file with a line that says where it comes from, and only takes away files with that line.
- The library in Rust is built with `DRIP_PLUGINS=out/native/rust/plugins.rs`. Without it, there are no plugins in Rust.

### Which plugins are in an app

Only those that it uses. One that just lies in `plugins` brings nothing: no `on App.active` that runs, no `saved`, no class and no permission. An app uses

- the files that its own files `use`, and those that these `use`. `drip` begins with the file that it's given.
- the plugin that does an effect of one of these files. Nobody has to `use` it: `use downloads` brings `downloads_android`, because that says `answer Downloads`.
- whoever does an effect of the language, such as `Bugs`, because every app has those.

When `app.drip` picks between two, the other one is out. It may also pick for an effect that the app doesn't use now. Two more things follow:

- **A mistake in a plugin that nobody uses isn't found with the app.** `drip check plugins/door/door.drip` looks at the plugin itself.
- **Taking out the last `use` takes the plugin's `saved` along.** [`drip release`](release.md) stops then and asks, as for a `saved` of the app.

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
| `on code: text` | `CameraEvents(app).code("..")`, or [`CameraEvents.code(wakes, "..") { why -> }`](#a-plugin-that-wakes-the-app) | `CameraEvents(app).code(..)` |
| `on level: num` that a look [follows](views.md#what-moves-with-the-phone) | The same call. Send it as often as it's worth, such as each 40 ms, and only when it changed | The same |
| `on` listener count (0→1, 1→0) | `override fun listening(event: String, yes: Boolean)` | `fn listening(&mut self, event: &str, yes: bool)` |

| Type | In Kotlin | In Rust |
|---|---|---|
| `int`, `num`, `bool`, `text` | `Long`, `Double`, `Boolean`, `String` | `i64`, `f64`, `bool`, `String` |
| `duration` and `time`, `date` | `Long`: milliseconds, days since 1970 | `i64` |
| `[T]`, `[K: V]`, `T?` | `List<T>`, `Map<K, V>`, `T?` | `Vec<T>`, `drip_plugin::Map<K, V>`, `Option<T>` |
| `Image` | `Image(file)`, with its `path` | `Image::file(path)` |
| A `type` with fields | A `data class` | A `struct` |
| An `enum` | A `sealed interface`, with an object or a class for each case | An `enum` |
| A `type` without fields, which is a handle | A class with its `number` | A `struct` with its `number` |

- A name that means something else in the other language gets `_`: an input `for` is `for_`, and a function `use` is `use_`. The names of the
  interface get one too, such as `call` becoming `call_`.
- **`drip check` compares the class with the generated interface.** Every function of the effect needs an `override fun` with the Kotlin name
  (so `call` is `override fun call_(..)`) and the same parameters. A missing override, or one with another number or type of parameters, stops
  `drip check` and names the function it expects. A plugin checked alone still needs no Kotlin.
- `private` is only a rule for scripts: the plugin gets the value, and must not log it.
- **`drip check` refuses what native code can't get**: functions, views, scopes, a `type` with `<T>`, what the language keeps open, such as a
  `Theme`, and an `enum` that can be an error. Its messages take room in the value, and the list of a release doesn't have them. So an
  update could change that room while the native code still has the old one.

## A call

| Call | From | Does |
|---|---|---|
| `call.done(value)` | Any thread, at any time | The script goes on |
| `call.fail(Error.Offline)` | The same | Only in `Tries`, for `T!`. `Error.Failed("..")` has a text for the user |
| `call.launch(intent) { result, data -> … }` | Any thread | Kotlin `Tries` only. Each call gets its own activity reply on the main thread. Losing the activity before a reply fails the call. |
| `call.onCancel { }` | Any thread | Runs once, on the engine's thread, when nobody waits any more. At once if that already happened |
| `call.work { }`, `call.main { }` | Any thread | Kotlin only: runs the block on a thread for slow work, or on Android's main thread |

- **The functions of an answer run on the engine's thread and must return at once.** While one runs, the screen can't change. Slow
  work goes to `work`, where 64 blocks run at once and more wait for their turn, and Android's views to `main`.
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
- **A plugin that goes on to another address asks for itself**, such as when a server sends it there. `call.hosts` has what the file `needs`. `sentTo(from, location)` reads
  where a server sends it, `isOn(call.hosts)` says whether the script may go there, and `sameServer(from, to)` whether what is private may go along. The connection then takes that very
  `URL`, so nobody reads the address in another way than the check.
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

## Connections

What a server sends whenever it has something comes through a handle too. Then a script can use it for [a source that stays connected](sources.md#sources-that-stay-connected):

```
pub type Line { }
pub effect Lines(host: text) {
  open<T>(url: text, cookies: private text = "", run: (Line) -> T!) -> T!
  next(line: Line) -> [text]!
}
```

- **The script asks for the next ones.** An event of the plugin, `on message: text`, would come to everybody, also after the end, and faster than the script is
  done with them.
- `next` gives all that came since the last time, in order. With none, it waits for one. When the connection is gone it fails, but only after the last message.
- **It holds a limited amount, and never leaves one out in silence.** When that is full, it stops reading. Then the server has to wait too. If a plugin can't do that, it ends the
  connection with a failure, and the script asks for everything again. Where only the last message counts, a plugin can take an input that says so, and keep one.
- It notices by itself that the other side is gone, because a phone that changes its network hears nothing of it.
- A function that takes a handle of the same effect needs no `url`: the engine has looked at the address when it was opened.

`http_android` does this with server-sent events, which every web server can send and Android can read. It holds 1 MB by default (`lines.event`), in which an empty message counts too, allows 15 s to connect (`lines.connect`), and treats a server that has said nothing for a minute (`lines.quiet`) as gone. So the server sends a line with `:` more often than that. Change them in `app.drip` (`settings lines { quiet: 2m  connect: 20s }`) or on `Lines.open`. The kind of an event and its number aren't given to the script. For bidirectional text over `wss://`, [`sockets`](sockets.md) implements RFC 6455 on Android's own TLS sockets without a library.

## Keeping something private

A plugin that has to keep a token or a cookie in a file seals it with `Sealed(File(noBackupFilesDir, "mine/key"))`: `seal(bytes)` and `open(bytes)`.
Only this phone can open it. [`downloads_android`](../plugins/downloads_android) keeps what signs in there while a file still loads, and
deletes it afterwards. What a script keeps in `saved x: private` is sealed already.

## Pictures

- **An `Image` is the path of a file, and the plugin keeps the file.** So the engine holds nothing for it, and nobody has to close it. The renderer
  reads the file when the picture comes on the screen, about as large as it's shown.
- Another picture gets another file name, because the renderer keeps what it has read by that name. When the file is gone, nothing is shown.
- A picture from the web is an effect like any other: `source photo: Image? = Pictures.load(url)`. So `needs`, waiting, failing, trying again and tests
  are those that every `source` has, and a row far down fetches nothing. Defaults in `plugins/pictures.drip` (64 MB `pictures.room`, 20 MB `pictures.each`, 24 h `pictures.fresh`, 15 s `pictures.connect`, 30 s `pictures.wait`, 5 `pictures.redirects`) change with `settings pictures { fresh: 7d  room: 128 MB }` in `app.drip` or per-call inputs on `Pictures.load` (all but `room`).
- A picture from base64 text is `pictures.from_base64(text)`. It does the decoding off the screen's thread, limits the bytes by `each` and the picture to 16,384 units on a side and 16,000,000 pixels, and fails with a plain message when the text isn't a picture. It keeps the file as `Pictures.load` does.
- A script can keep an `Image` in a state, but not in a `saved`, because Android may clear the folder.

## Examples

The app in [samples/phone](../samples/phone/main.drip) has plugins that use nothing but this page:

| Plugin | Shows |
|---|---|
| [http_android](../plugins/http_android) | Slow work, cancelling, which failure is which, a [connection](#connections), and three effects done by one plugin. It only follows a server to itself, because the engine has checked no other address. [Cookies](#cookies) are the script's |
| [html](../plugins/html.drip) | Needs no native code: a reader for web pages in Drip, so it changes over the air |
| [clipboard](../plugins/clipboard.drip) | A default answer written in Drip over the bridge [`os`](os.md), with `.Screen` for the open activity |

The four of [phone.md](phone.md) are larger ones: `background_android` has a service, a receiver and words, `notices_android` sends an event to an app that is closed and is all in Drip, over [`os`](os.md), and `links_android` has an activity.

### Headers, forms in parts, and where an answer came from

```
let page = Http.post("/code", form: ["code": code], headers: ["User-Agent": browser], send: .Parts) else fail
if page.url.has("/login/error") { fail("The code was wrong") }
```

- All six calls (`get`, `post`, `post_json`, `upload`, `put`, `request`) take `query: ["ticket": token]`. Names and values are encoded as UTF-8. Leave those names out of `url`. Only the first request gets them. They stay out of `page.url`.
- `headers` go with the question, also when the server sends it on to a page of its own. What the connection says by itself, such as `Host`, `Content-Type` and
  `Cookie`, isn't taken, and neither is a line end: then the call fails and nothing is sent. They're `private`, because a key for a server often is one of them.
- `send: .Parts` sends a form as `multipart/form-data`, as some servers want it. `Http.post_json(url, body)` sends already encoded UTF-8 JSON (`Content-Type: application/json`) and accepts `private text`. `Http.upload` streams 1 to 10 files by default (`http.file_count`) alongside `form`, and `Http.put` streams one file as the raw body (`PUT`). See [uploads.md](uploads.md).
- `Http.request` sends any valid ASCII HTTP method and returns `PrivatePage` (`status`, `body`, `secret_body`, `secrets`, `cookies`, `url`). With `private_body: true`, the whole answer lands in `secret_body: private text` and `body` stays `""`, keeping OAuth replies, messages and one-time keys out of [`Replay`](replay.md#nothing-private). With `extract_private: ["access_token", "user.key"]`, `http_android` removes those dot-separated JSON fields before `body` reaches Drip and returns them in `secrets: private [text: text]` (if the reply isn't a single JSON object, `body` stays `""` so nothing leaks).
- `page.url` is the last address. Some servers answer a wrong password with a redirect and a page that says 200, so only the address tells.
- `http_engine: true` (in `settings http` or per call) uses Android's Chrome-based `HttpEngine` on Android 14+ (or Android 12+ with S extension 7), and falls back to Android's default client on older phones.

### Cookies

A website that people sign in to answers with cookies, and wants to hear them again with each question.

```
let page = Http.post("/login", form: ["user": name, "password": password]) else fail
let account = Account.open(name)
account.cookies = page.cookies                       // `saved cookies: private text = ""` in the scope `Account`

let marks = Http.get("/marks", cookies: cookies) else fail
```

- **One form for all.** `Http`, `Downloads` and `Sockets` take the same text. A plugin of your own reads and writes it with `Cookies` in `drip.plugin`.
- **The plugin keeps none.** An answer has those that came, together with those that were given with the question. A question without `cookies` sends none.
- **They are private**, so the build lets them into no `log`, and what is `saved` of them is sealed. `Account.forget(name)` at signing out removes them.
- What they look like is up to the plugin, so a script only hands them on. Which server and folder gets which one, and for how long, is in there.
- One without a time of its own ends in a browser when that is closed. Here it stays as long as the script keeps the text.
- When a server renews them with other pages too, keep those of the newest answer.
- When a server sends the question on to another page of its own, that one gets the cookies that just came.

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

- `phone` works only in a plugin. For an Android app, `drip check` and `drip native` look for the named class in that plugin's `native` folder. Checking the plugin alone needs no Kotlin. **All that the class gets comes after it, each
  with a name.** `drip native` writes the interface `MapView` from that, so a class that doesn't fit doesn't compile.
- The object is made on the main thread when the part comes on the screen. `show` is called there right after that, and again when something
  in it is another one. When all is the same as before, nothing is sent. The part has the size that Drip gives it.
- **`gone()` says that the view has left the screen for good**, once and on the main thread. It's the place to end what the view has open. A class that has nothing
  open leaves it out.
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
  that by themselves. A plugin that wants drags keeps to it with Android's nested scrolling:
  - When the finger comes, `startNestedScroll`, with `isNestedScrollingEnabled` on. So a list around it leaves the finger to
    it, and gets the rest with `dispatchNestedScroll`.
  - Say yes in `onStartNestedScroll` for its direction, and take a drag in `onInterceptTouchEvent` only while `nestedScrollAxes` hasn't that
    direction. So a list inside goes first, and what it leaves comes in `onNestedPreScroll` and `onNestedScroll`.

  [Pull.kt](../android/demo/plugins/stand_in/native/Pull.kt) does all of this.
- Focus, the Tab key, screen readers and dialogs go through the plugin's view as if it weren't there. For that it has to be in the same window: a view that
  opens a window of its own, such as Android's `Dialog`, can't have the content in it.
- A `popover` opens where the engine has put the part that it belongs to. It doesn't know that a plugin has moved that part, so a plugin should be back in
  its place when it rests.
- A shadow that reaches out of the content is cut off by Android, unless the plugin's view has `clipChildren = false`.
- `if has` and `drip release` tell a class with a block from one without. A class has a block everywhere or nowhere.

**What it costs:** the list of the demo with 10,000 rows, alone and inside a `FrameLayout` of a plugin. The middle one of 12 rounds, each in turn, on one
emulator:

| | Alone | Inside a plugin's view |
|---|---|---|
| Until the first screen is shown | 702 ms | 701 ms |
| A tap on a row, until the main thread has shown it | 0.82 ms | 0.83 ms |
| A frame of a fling, the main thread's part | 0.27 ms | 0.27 ms |

The same build differs from itself by up to 16% there, so a holder costs less than this can show, but not nothing. It's four views, with the one of the
plugin, whatever is inside. No phone was measured. Other native views and screens without one do nothing for it.

## What Android has to know

Android starts a service or a receiver by its name in the manifest, also when the app is closed. A plugin that has some brings `native/AndroidManifest.xml`:

```xml
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
  <uses-permission android:name="android.permission.RECEIVE_BOOT_COMPLETED" />
  <application>
    <service android:name="plugin.background_android.JobsService" android:permission="android.permission.BIND_JOB_SERVICE" />
  </application>
</manifest>
```

- **It's the manifest of an ordinary Android library**, so a build with Gradle merges it by itself. Without Gradle, `drip native main.drip out AndroidManifest.xml` writes the app's own manifest with those of
  all plugins that the app uses.
- `${applicationId}` stands for the name of the app, as with Gradle. The `authorities` of a `provider` have to be others in each app.
- Names are written out in full. The app's own manifest wins: what it has already isn't added again.
- `drip release` stops when the finished manifest lacks something of a plugin that the app uses, and names it.
- It counts as native code, so a change of it needs the store.
- A plugin that does its work in Drip can have one too, as `network` does for its permission.
- **A part that stands only when the app sets a setting** is `native/AndroidManifest.<setting>.xml`. It is merged only when that text setting isn't empty (or a bool is true, or a number isn't zero). `${setting}` and `${<other setting>}` are XML-escaped values, and lines between `<!-- each: <setting> -->` and `<!-- end -->` repeat once for each comma-separated value, with `${item}` for each. `share_android` puts its `Receive` activity in the manifest only when the app sets `settings share { types: ".." }`.
- **R8 has to keep these classes by their names.** `aapt2 link --proguard` writes the rules, and Gradle does that without being asked.
  What Drip itself needs is in [android/keep.pro](../android/keep.pro): what Rust calls, and the fragment for `call.launch`, which Android restores by
  its name after an update. Give R8 that file too. The `android/build` of an app from `drip new` does all of this, and `android/keep.pro` in the app is for its own rules.

### What a phone compiles at the install

A phone doesn't compile all of a new app. It watches which code is used and compiles that later, and until then every new screen takes
[longer](speed.md#why-the-first-opening-is-slower). An app from a store can say it from the start, in a baseline profile. `drip native` writes one for Drip and the plugins, `baseline-prof.txt`.

- **With Gradle,** put it at `src/main/baseline-prof.txt` of the app. Gradle does the rest.
- **Without Gradle,** `profgen` of the Android SDK makes `assets/dexopt/baseline.prof` from it, as [tools/apk](../tools/apk) does for the release of the demo.
- **An APK that somebody installs by hand gets nothing from it,** because Android reads the profile only when a store hands it over. AndroidX has the library `profileinstaller`
  for such apps, which Drip doesn't need and hasn't tried.
- Code of the app's own isn't in it. Add lines for that, or a profile that Android's tools have recorded.

### Words for Kotlin

A plugin with a [word](spec.md#words-that-make-a-name) hears which ones the app has:

```kotlin
class JobsAnswer(private val app: App) : Jobs {
    override fun words(words: List<Word>) = later.execute { plans.know(words) }
}
```

- `Word` has the `word`, such as `background.job`, its `name`, such as `main.Sync`, and the `fields` of what it made that are one plain value: `"every"` is a `Long`.
- **It gets all of them, once `main` is over**, and again when there are others: after an edit, or when a scope opens or closes. So what isn't in the list is gone from the app.
- Only the words of its own plugin come, and only when the file of the effect has a `pub word fn`. That call makes the object of the plugin, so it should be quick.
- Only Kotlin hears of them, because only a class of Android can be woken.

### Files for each word

Android reads some things from the app before a script runs, such as the title of a widget. For those a plugin has templates. `drip native` writes them once for each
thing that the app makes with the word:

```
plugins/widgets_android/native/each/widgets.widget/
  AndroidManifest.xml        Its receiver, put into the manifest as above
  Widget.kt                  Its class, as kotlin/Widget_main_nextclass.kt
  res/xml/drip_widget.xml    Its resource, as res/xml/drip_widget_main_nextclass.xml
```

| In a template | For `widget NextClass("Next class", width: 250) { }` in `main.drip` |
|---|---|
| `${name}` | `main.NextClass`, as in `Word` |
| `${id}`, `${low_id}` | `main_NextClass` for a class, `main_nextclass` for a resource |
| `${title}`, `${width}` | The inputs of the word, `Next class` and `250`, or their defaults |

- **An input that a template needs is written out in the app.** One that is worked out stops `drip native`, which names it.
- `native/res` is for resources that are the same for all. Two plugins can't have a file with the same name.
- **The build of the app compiles them:** `aapt2 compile --dir out/native/res -o res.zip`, and `aapt2 link` takes `res.zip` at its end. Gradle takes the folder
  as `res.srcDirs`. The `android/build` of an app from `drip new` does it.
- They are compiled after the code, so a plugin finds its own with `resources.getIdentifier("drip_widget", "layout", packageName)`.
- `drip release` warns when the finished manifest lacks one that the app makes now. It comes with the next app from the store.

### A plugin that wakes the app

`context.applicationContext as? Home` is the app itself. Its `wakes` works with and without a screen, and says how it ended:

| Call | Does |
|---|---|
| `wakes.job(name) { why -> }` | Runs the block of a word |
| `NoticesEvents.pressed(wakes, press) { why -> }` | Every `on Notices.pressed` of the app hears it, also those in views |

```kotlin
class MyApp : Application(), Home {
    override val wakes by lazy { AppEngine({ Engine(this, Plugins(App(this))) }) { engine, phone -> engine.start(Updates(this, server), phone) } }
}
```

- **An app that uses such a plugin has an `Application` with `Home`**, because Android makes that before anything else, also when it only starts a service. `AppEngine` is a `Wakes`.
- The call comes from the main thread, and the answer from any.
- **An event waits until `main` is over, and for no job**, because a user stands behind it. When `main` still waits for something after five seconds, such as a server, it comes anyway.
- **`app.whenAtRest { work -> }` says when nobody sees the app any more:** with `null` when the user leaves, and with the name of a job or an event that is over
  while the app is closed. All is on the disk then. `widgets_android` draws at that moment.
- `why` is there when one of them ended with a bug, or took longer than nine minutes. Nobody runs it again then, because an event is no job.
- **What an engine took and never began goes to the next one, once.** An engine can fail, or end with a release that nobody has seen, while a job still waits in it.

## The log and bugs

Put this answer in a plugin, for example in `plugins/reports.drip`. In `app.drip` choose it with `answer Bugs with reports`.

```
answer Bugs {
  found(bug: text, release: text) { reports.push(Report { bug, release }) }
}
```

The language has two effects that no script calls. An app says who answers them, as for any other effect:

| Effect | When it's told | Who can answer |
|---|---|---|
| `Log.said(message)`, `Log.took(name, time)` | At each `log`, and at the end of each `span` | Native code |
| `Bugs.found(bug, release)` | At a bug of a script | Native code, or Drip |

- **How it came to it** is in [`Replay.now()`](replay.md), for an app that writes down what its user does.
- **`bug` is what it was and where**, such as `Range 3:7 0:2`. `release` is `3-1f0c`, the name of the file for `drip bug release/sent/3-1f0c.lines`, and
  empty in an app without releases.
- **Nothing in it is private.** The text has only the kind of the bug and [numbers of places](release.md#the-line-of-a-bug): no value at all, so
  nothing that is `private` and nothing that somebody typed into a form. The build refuses private values in `log` and `span`, also when a text is made from one.
  Other values in a `log` are up to whoever wrote it, so a plugin that sends the log away should say so.
- **Each different bug is told once** until the app starts again. So a bug in the answer can't call the answer for ever, and one in every frame
  doesn't fill a server. How often it came isn't told. `Phone.trouble` still hears of each, for the log of the developer.
- **An answer in Drip is an event of its own**, one after the other. It can change state, pause and fail like the answer of any effect without `->`.
- **After a bug that leaves no screen the engine ends**, and with it an answer in Drip that waits. So it should put the report in a `saved` first,
  and send it at the next start. A native answer goes on in threads of its own.
- **A native answer to one of the two is made before the first event**, and not when it's first needed. So it can send what the last start
  left behind, although no script runs. Any other plugin can ask for the same in `plugin.drip` with `early: true` inside `android { }`, and still
  stays out of apps that don't `use` it.
- Without an answer `log` and `span` go to Android's log with the tag `drip`, and bugs only to `Phone.trouble`.
- More than 1,000 lines of `log` and `span` in one go are left out, and `trouble` says how many.
- An exception in a plugin and an engine that fails are no bugs of a script. They go to `Phone.trouble` and `Phone.failed`, because the answer might be
  what failed.
- `drip run` and `drip test` don't call the answers. A test calls the function that the answer uses.

### Observing an app

An effect with `on` events gets an optional `listening(event, yes)` hook on its generated interface (Kotlin) and trait (Rust).
`event` is the qualified name, such as `"Sensors.light"` or `"Network.changed"`. The engine calls it on the engine's thread,
outside drawing, once when the first visible top-level or mounted-view `on` starts listening (`true`), and once when the last
one leaves, the app goes to the background or leaves, a live reload drops it, or the engine shuts down (`false`).
Redraws and covering a screen with `go` do not toggle it. Without an `on` handler, nothing is called and nothing is allocated.

For a listener needed only in front, call `app.whileVisible { startListening(); ::stopListening }` on the main thread
from an effect in `on App.active`. It skips a late start and stops once on background or engine exit.

A client calls `call.serverAnswered(true)` on any HTTP status or `false` when no connection was possible.
Skip cancellations. `app.hearServers { answered -> ... }` on the main thread returns a function to unsubscribe.
Only the boolean crosses between plugins. Without listeners nothing is posted.

Any plugin in Kotlin can watch how an app starts, runs and ends through `App.observe(AppObserver)` and read `app.info` (`AppInfo`: `id`, `release`,
`build`, `channel`, `server`, `undone` and `hasScreen`):

- `onStart`, `onShown`, `onWell`, `onBug` (once per distinct bug per start; `bug` holds only the bug kind and source location numbers, never any script
  or `private` value) and `onFailed` (stable kind only: `Engine`, `OutOfMemory`, `StackOverflow`, `UnsatisfiedLink`, `Security`, `Error` or `Runtime`,
  never an obfuscated class name or message) run **off the engine and main threads** in serial order on the plugin thread pool, guarded against exceptions.
- `onMemory` gives the highest sampled heap band and whether there was a warning or the phone lowered the limit. A hard failure comes through `onBug` with its place.
- `onSync` runs on the background thread of `Server` right after an update look finishes.
- When no plugin registers an observer, nothing is allocated or dispatched.

## An engine without a screen

A `job` of a plugin runs when the phone has time for it, also when nobody has opened the app. [`AppEngine`](../android/engine/AppEngine.kt) has
the one engine of the app:

```kotlin
val app = AppEngine({ Engine(context, Plugins(App(context))) }) { engine, phone -> engine.start(Updates(context, server), phone) }

// The activity: in onCreate, and in onDestroy when it isn't made anew
val engine = app.open(this, phone)
renderer.close() // so that the views of plugins end too, such as a website that plays something
app.leave(engine, phone)
// Whatever Android wakes for the job
app.job("main.Sync") { why -> jobFinished(params, why != null) }
```

- **There is one engine at a time, so nothing `saved` has two owners.** It's there while the app is open or a job runs or waits, and ends when neither is so. With
  the app open, the screen shows what a job changes.
- **When the user opens the app during a job**, the same engine goes on with the screen, and the job with it. Nothing is fetched twice, and
  the user waits for nothing.
- **When the user leaves the app during a job**, all that is saved is written, and the job goes on without the screen. Nothing is fetched for screens that nobody sees.
  Who comes back before it's over finds the app as it was, with its open screens.
- **One case ends the job with the screen:** a new release that nobody has seen yet. What it saves is held back until then, so the job couldn't
  say that it's done. It's told as failed, and Android tries it again.
- **Jobs run one after the other**, in the order in which they were asked for.
- **`main` runs to its end before any job begins**, because it opens the scopes and loads what they need. It also names the first screen, but
  nothing draws that, so no `source` on it is fetched. A job in a scope runs in each one that is open, and isn't there without one.
  `on App.active` waits for the user.
- **A job has nine minutes**, or fewer when `most` says so, including any time it waits for `main`. If `main` is still running when that time
  runs out — for instance if `main` waits for something that only the job does — the job never starts beside `main`; it ends as failed
  (`"it took too long"`), so Android tries it again and a headless start does not block forever. Once a job has begun, running out of time ends
  it like a task whose screen is gone, and what it changed before its last pause stays.
- **`done` hears how it ended when all that was saved is on the disk**, because Android may end the app right after that. The reason can be a text of
  the app, so it belongs in no log. A bug also goes to `Bugs`.
- `app.activity` is `null` there. **What needs a yes from the user that isn't there fails with `.Denied`**, and `explain` doesn't run: nobody would see its screen. A plugin that needs a screen does the same.
- **A job says nothing about a release**, good or bad: see [release.md](release.md#a-job-without-a-screen). It looks for no update either.
- [`background_android`](phone.md#jobs-at-a-moment) wakes the app for them. In a test, `Clock.move(2h)` runs [the jobs that are due](spec.md#tests-and-tracing).

## What comes later fits in here

- **`timeout`** ends a call like any other cancel, so plugins have nothing to do for it.
- **`Language.fill`** gives a list of texts for a list of texts, which is an ordinary function with `T!`.

## Decisions

| Decision | Reason |
|---|---|
| `use` decides whether a plugin is in the app, and not a call that is made in the end | Whoever reads the files sees it at once, and an app over the air can begin to call what its build has already |
| A pick for an effect that isn't used says nothing | An app can try something without it for a while. A wrong name in a pick that counts is still a mistake |
| Written types and interfaces instead of lists of values | A wrong answer was a bug on the phone, and now it doesn't compile |
| Two classes, `Call` and `Tries` | Only what can fail has `fail` |
| `onCancel` at the call, and no function `cancel` | The code that stops something is next to the code that began it, and there's no list of calls to keep |
| A handle is the number of its call | It needs no counting, and it closes with the call |
| No `enum` that can be an error, and nothing that the language keeps open | The room that they take isn't in the list of a release, so an update could change it unseen |
| An `Image` is a path, and not a handle with a number | The plugin that made it knows best how long to keep it. Bytes in the engine would be there twice |
| Cookies go through the script, and the plugin has no store for them | Only the script knows whose they are: two accounts can be open, and signing in begins before there is one. A store in the plugin would outlive signing out, and would need its own rules for backups and for what is private |
| How values lie next to each other belongs to the version of the code | An app with older native code refuses a newer module. So a change of the layout needs a new version |
| `on` for an event that nobody sends stops the build | It would never come, and nobody would hear why |
| Failures only with `Error` | Every plugin for an effect then fails for the same reasons |
| `Log` can't be answered in Drip | Lines come in the middle of drawing and in first values, where nothing else may run. Each would be an event, and an answer that shows its state in a view with a `log` would never end |
| Each bug is told once in a start | It ends every circle without a rule about what an answer may call, and a report twice says nothing new |
| `Bugs` gives a text and no list of callers | It's what `drip bug` reads. The lines of the source aren't on the phone, and shouldn't be |
| The app takes over the engine of a job, and leaves it to the job when the user goes | A job may be in the middle of sending something. Ending it would leave open whether that arrived, and people open an app for a few seconds all the time |
| `main` runs before a job | Only `main` knows who is signed in. A second way to start an app would be one more thing to write and to get wrong |
| Words are told to the plugin, and it doesn't ask for them | It would have to ask at the right time: after `main` has opened the scopes, and after each edit |
| `Home` is an interface of the app's `Application` | It's the one object that Android makes in every start. A field that somebody sets would be empty when Android starts a service first |
| A manifest of its own next to the code, and not more lines in `plugin.drip` | Android's own form can say everything that Android understands, people know it, and Gradle merges it |
| The baseline profile names all of Drip, and not only what one app used while somebody recorded it | It fits every app and never gets old. Drip's part is small: compiled, all code of the trial app takes about 1.2 MB |
| `drip native` is a command of its own | A build of an app without native plugins doesn't need it |
| A native view gets values with types and not one text | Every plugin had to write and read a text of its own, and a mistake in it showed on the phone |
| The inputs of `phone` are declared nowhere | The view around it names their types already. A second list would only repeat them |
| A function of a native view ends when another one takes its place, and not each time the view is drawn | Whoever holds it now would have to be told each time, also when nothing changed |
| A plugin gets one view for its whole block | With each child on its own, a plugin would have to keep up with every row that comes and goes. [open.md](open.md#many-children-that-a-native-view-places) has a design for pins on a map |
| A native view with a block is a part of its own, known when it's made | A part that holds nothing, and any other part, does no work for it |
| The inner view goes first when both want a drag | So does Drip inside itself. A list in a sheet has to scroll before the sheet closes |
| The inputs of a native view are in the list of a release | A script over the air would otherwise give a class what its `show` doesn't take |
