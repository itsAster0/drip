# Android from Drip

The plugin `os` lets a script use Android itself. **Kotlin only passes things on, and Drip decides everything.** What is built on it, such
as a web view with its settings, changes over the air.

| Step | What | State |
|---|---|---|
| [1](#1-the-trial) | The bridge, tried with a web view | done |
| [2](#2-types-from-android) | Types written from Android's own classes | done |
| [3](#3-the-plugin-web) | The plugin [`web`](web.md), all in Drip | done |
| [4](#4-an-app-moves-over) | An app moves over, with one new base APK | |
| [5](#5-our-own-plugins) | Our own plugins, without fixed values in Kotlin | done |
| [6](#6-plugins-from-other-repositories) | Plugins from other repositories | done |
| [7](#7-a-list-for-each-plugin) | Each plugin has its own list, and the small ones move to the bridge | done |
| [8](#8-android-wakes-a-script) | What runs while the app is closed, from Drip | done |

## How it works

A script doesn't hold Android's objects. **It describes what to do as a value, and the bridge does it.** So a description can be worked out
while drawing, compared, kept and looked at in a test. The language needs nothing new for it.

```
let page = web_view.new_web_view(.Here).keep_web_view("vtop")

os.place(page.it, steps: [
  page.get_settings().set_text_zoom(zoom),
  page.get_settings().set_java_script_enabled(true),
])

Os.tell([page.reload()])
let title = Os.run([page.get_title()]) else { return }
```

`page.get_settings().set_text_zoom(zoom)` is a tree: on what `getSettings()` of `vtop` gives, call `setTextZoom(int)` with `zoom`.

| A value | Is |
|---|---|
| Nothing, a `bool`, `int`, `num`, `text`, `private text`, a list | Itself |
| `.App`, `.Here`, `.Screen` | The `Context` of the app, the one of the view or screen, and the open screen as an `Activity`. Without a screen, the last one is `.Denied` |
| A call | An object, a constructor or a class, the name with its exact types, and the inputs |
| A kept object | Made the first time under a name, and the same one after that |
| A listener | A class or an interface of Android, and what to do for each function that counts |
| An input | What Android gave to the function of a listener |
| A choice | One of two values, by a third |

- **A name has its types with it**, such as `setTextZoom(int)`. The bridge never guesses between two functions with the same name, and finds each
  only once.
- **Steps go together.** All of a `tell` run in one go on the main thread, so 40 settings aren't 40 trips. `run` waits and gives what
  each step gave.
- **A view does only what changed.** Its steps run in order when it's made. After that, a step that is the same as before isn't done again.
- **`Os.hear` waits for what Android answers later**, such as the result of a script in a page. `Os.open` opens a screen of another app and does its steps
  with what comes back.
- **What begins can always be stopped.** `Os.hear(steps, over:)` does `over` once: after the answer, when a step fails, or when nobody waits any more, as after
  a `timeout`. `Os.in_front(steps, over:)` is for what counts only while the app is in front, such as a receiver. It does `over` when the user leaves, and
  also when an update takes the place of the app.
- **What a view keeps goes with it**, and so does what `Os.hear` keeps. What another event keeps stays until `drop` or until the engine ends.
- **`Os.kept()` lists every live object the bridge currently keeps**, with its keep name, Java class name (`type`), and owner (`"app"`, `"view:<id>"`, or `"hear:<id>"`).
- **`os.same` asks Android whether two things are the same one**, such as whether the screen is still the one from before.
- **`on Os.reached`** hears whether any server has answered the app, and never which one.

### The types

**Nobody writes the names of Android by hand.** `drip android` reads them from the SDK on the developer's computer and writes files in Drip:

```sh
drip android android.webkit.WebView android.webkit.WebSettings --to plugins
drip android android.webkit.WebView android.webkit.WebSettings --to plugins --file webkit
drip android --jar library.aar com.example.Client --to plugins
```

- Pass `--jar <path>` (repeatable) to read third-party `.jar` or `.aar` libraries alongside `android.jar` (for `.aar`, `classes.jar` and any `libs/*.jar` are unpacked automatically). It also works with `--extend`.

- Each class is a type, and each function of it one in Drip, with its types. So a wrong name or a wrong input is a mistake in `drip check`.
- `loadUrl` is `load_url`. A second one with the same name says what it has more, such as `load_url_additional_http_headers`.
- Without `--file` each class has its file, and only those that name each other share one. With it a name that two classes have gets the class before it.
- The files go into the repository, so nobody else needs the SDK. **A function that nobody uses isn't in the app.**
- A function that is newer than the oldest phones says so, and has `@33` at the end of its name for Android API 33. **On an older phone it does nothing and
  gives nothing**, and so does what is called on that.

### When Android calls

```
web_view.web_view_client_with("page", [
  web_view.when_on_page_finished((it, url) => os.Does { hear: [url] })
  web_view.when_should_override_url_loading_view_request((it, request) => os.Does {
    give: os.isnt(os.among(hosts, request.get_url().get_host()))
  })
])
```

For each function, the description says up to five things:

| | |
|---|---|
| `then` | Steps to do right there |
| `hear` | Which values the script gets, worked out right there. So no object of Android goes to the script, and none is kept by accident |
| `give` | What Android gets back |
| `ask` | How long Android waits for an answer of the script. After that it gets `give` |
| `only_if` | A test on what Android gave. The first description whose test is true counts, so a guard can stand before the others |

- **Prefer `give` to `ask`:** Android waits on the main thread for most of them, and then nothing on the screen moves.
- What isn't named does what Android does without us. One that only has `hear` does that as well.
- For an interface nothing has to be written. **A class needs a real one in the APK**, and `drip native` writes that for each `type` in the files of the app.
  Nobody has to list them.

### Classes to fill in

```
os.Listener { type: "java.util.TimerTask", calls: [os.Reply { to: "run()", hear: [.Words("ran")] }] }
```

- **A class whose constructor needs something** has the types of that behind its name, as in every other call, and `with` has the values:

  ```
  os.Listener { type: "android.view.WindowInsetsAnimation$Callback(int)", with: [.Whole(1)], calls: [..] }
  ```

  Without the `( )`, it's made with nothing. One that only wants a `Handler` gets the one of the main thread then.
- **Interfaces that it has besides** stand in `also`. Android looks at them for a `TelephonyCallback`, and calls only what they have. An interface as the `type` can have some too:

  ```
  os.Listener { type: "android.telephony.TelephonyCallback", also: ["android.telephony.TelephonyCallback$SignalStrengthsListener"], calls: [..] }
  ```
- **1,489 classes of Android 16 can be filled in**: those that aren't `final`, with a constructor that an app can call. The rest needs a plugin in Kotlin. In
  185 of them Android calls nothing, so those only help with interfaces besides.
- Not among them are services, activities and content providers, because Android makes those itself from the manifest. A class with a `<..>` of its own isn't either, and neither is
  one for exceptions or lists. What is `protected` in a class stays as Android has it, unless it's `abstract`, so no view can draw itself this way.
- A function that is `abstract` and always has to give something needs a `give`, such as `onProgress` of that `Callback`. Without one, Android gets nothing and stops the app.
- 20 are in every app with the plugin, because most need them, such as `WebViewClient`, `BroadcastReceiver` and `NetworkCallback`.
  [plugin.drip](../plugins/os/plugin.drip) has the list. An update can always use these.
- **For another one an update needs an APK that has it**, with the same constructor and the same interfaces. `drip release` knows which build has what, and names what is missing.
- What a file names is in the APK also when nothing uses it yet. So a file can name a class for a later update.
- `type` and `also` are written out as whole texts. `drip check` finds one that is only known on the phone, and a `with` that fits no constructor.
- `drip native` reads the class from the Android SDK, as the build of an APK needs it anyway. `drip check` and `drip release` don't need it.
- [tools/os](../tools/os) writes the list of all and the Kotlin of the 20. `tools/os --every` compiles the Kotlin of all.

## Rules

- **An app has the bridge only when it uses it**, like every plugin.
- **Each file says which parts of Android it names**, as it says which addresses it asks. So a script can't use by mistake what only a plugin needs:

  ```
  use os
  needs Os("android.webkit")
  needs Os("android.content.Intent")
  ```

  A package has all that is in it. `drip check` finds a name that isn't in the `needs` of its file, and shows the line to write. The files that `drip android`
  writes have theirs already.
- **What all files of an app need is the list in its APK.** `drip native` writes it. The bridge refuses everything else, and an update over the air can't
  change that. So a build that is older than a part of the list doesn't get what uses it.
- `settings os { allow: "android.location, android.nfc" }` in `app.drip` adds what no file needs yet, so that a later update can use it without a new APK. With `all`
  everything is allowed. Each app picks for itself: a short list is safer, a long one means fewer new APKs.
- `drip plugin add` shows which parts a plugin may use.
- Texts, numbers, lists, `Uri`, `Color` and the like are always there, because they can do nothing to the phone. **Loading code, starting programs and
  Java's own reflection never are**, also not with `all`, because they lead around the list. [plugin.drip](../plugins/os/plugin.drip) has both.
- What is on the list, whoever has the key for updates can use. `needs` for web addresses doesn't hold for it, because nobody can say which
  function of Android goes to a server.
- **A name is written out as a whole**, such as `"android.webkit.WebView.reload()"`. From `"android.webkit.{name}"` `drip check` can't read which class it
  is. The bridge still refuses what isn't allowed.
- **Classes of the app's own and of its libraries** can be used too, when their package is in `settings os { allow: ".." }` and R8 keeps their names. Those of Drip itself never are.
- **Kotlin and Rust stay, and whoever writes a plugin picks.** It can use the bridge, native code, or the bridge for most of its work and native code for
  the rest. Nobody who uses the plugin has to know which.
- **No value goes into a log**, and neither does the message of an exception: only the class, the function and the kind of the failure.
- In a `tell`, a step that fails is told to the developer, and the next one runs. A `run` stops there and fails. A missing permission is `.Denied`.
- **Only what Android has made public.** Hidden functions change without a word.
- A test of an app gets no Android. It sees the steps, and says what `run` gives and what a listener hears.

## What needs an APK all the same

| What | Why |
|---|---|
| Permissions, services, receivers, widgets | Android reads them at the install |
| Libraries that aren't a part of Android | Their code has to be there |
| [A class to fill in](#classes-to-fill-in) that the APK doesn't have | Android can't make one from a script |
| Work for each frame, each picture of a camera or each piece of a sound | Too many trips. It stays in Kotlin or Rust, with its settings in Drip |

## 1. The trial

- [x] The plugin `os`: the values, `place`, `Os.run`, `Os.tell`, `Os.heard`, and their Kotlin
- [x] Listeners: interfaces, `WebViewClient`, `WebChromeClient` and messages of a page
- [x] A small app with a web view and descriptions written by hand: settings, CSS, scripts, messages, back, a refused address
- [x] Tests on the emulator, against a server of the test

**Done when**, on the emulator:
- the app has no Kotlin of its own, and an update over the air changes a setting, the CSS and a script
- a step costs less than 0.05 ms on the main thread, and 50 settings of a new view less than 5 ms
- after 200 pages that come and go, no web view is left
- a wrong name, a missing function, a wrong type and an exception of Android each end with a message, and the app goes on

Done, on an emulator with a debug build:

| | |
|---|---|
| 50 settings of a web view | 2.1 ms, and 1.9 ms from Kotlin. So the bridge adds 0.006 ms to each |
| The first time, with looking up the names | 2.0 ms |
| A function that does nearly nothing | 0.002 ms |
| 200 web views that came and went | None was left. The tests do it 40 times |

- What came over the air here was an edit of the running app. It changed the zoom, the CSS and a script, in the same web view.
- A native view now hears when it leaves the screen, with [`gone`](native.md#native-views). Any plugin can use that.

## 2. Types from Android

- [x] `drip android` reads Android's own list on the developer's computer and writes files in Drip: a type, its functions and constants, with
      what can be `nil`
- [x] It says from which version of Android a function is there. On an older phone it does nothing, so nobody has to ask first
- [x] The Kotlin for classes that Android asks an app to extend: 20 in every app, and what the files of an app [fill in](#classes-to-fill-in) besides
- [x] The list of allowed parts, in the APK and in `drip release`
- [x] `drip plugin add` shows which parts a plugin uses

The files are part of the plugin, so nobody needs Android's tools to use it. **Done when** the trial runs with written files only, a wrong name
or type is a mistake in `drip check`, and tests that try to get around the list are refused.

Done. `tools/apk` writes the files for the demo from the SDK each time and builds with them, so a change in the tool or in Android shows there. Ten
classes of `android.webkit` take 1.7 s and are 1,173 lines. An app gets only the functions that it uses.

## 3. The plugin `web`

- [x] A view with an address, allowed addresses, headers, CSS and scripts at the start and the end of a page
- [x] Every setting. What isn't set stays as Android has it. What can be dangerous, such as files, is off
- [x] Cookies, messages both ways, progress, errors, downloads, choosing a file, dialogs, full screen, camera and location. A new window opens in the
      same page, as Android has it
- [x] Open, back, reload, stop, run a script, mark words, clear
- [x] [A page in the guide](guide/web.md), and a stand-in for tests
- [x] For it, and for others: `Os.hear` for what Android answers later, `Os.open` for a screen of another app and its answer, `only_if` for an answer that
      only counts sometimes, and `touch` for whose a finger is

**Done when** every function of `WebView`, `WebSettings`, `WebViewClient` and `WebChromeClient` can be used, and a test finds a new one that can't.

Done. `webkit.drip` has all of them, and `tools/apk` stops when Android's SDK has something else than that file. Nine tests on the emulator use the plugin as an
app would.

## 4. An app moves over

Its own web view goes, and its menu, look, scripts and session become Drip. **Done when** it does what it did before, and a change of the page's
look reaches the phone without a new APK. A base APK and a release for phones need the owner's yes.

## 5. Our own plugins

- [x] Each limit, time and number of tries in the Kotlin of a plugin becomes a setting or an input with a default, so an update can change it
- [x] A test finds a number that nobody can change. One that has to be fixed has a comment that says why

Done. An app changes one for itself in `app.drip`, and one call can bring its own:

```
settings downloads { tries: 20 }

Audio.file(song, how: audio.Playback { queue: 5 })
```

- What belongs together is one record, whose fields have the settings as defaults. So a call has one input more, and not twenty.
- A download keeps the limits that it began with, also after an update. One from before this has the ones that were fixed until now.
- What nobody would notice stays in Kotlin with its reason, such as the size of a buffer or how long a file's name may be.

## 6. Plugins from other repositories

- [x] `drip plugin add <address of a repository>`, pinned to a commit with the hashes that `drip.plugins` has already
- [x] It shows the permissions, addresses and classes of Android that a plugin uses, before it's added
- [x] `drip plugin status` and `sync` work with them

Done, with [the commands and how to publish one](plugins.md). Git only fetches: no file is checked out and nothing of the repository runs. Addresses with a
password or a token are refused, because they would stand in `drip.plugins`. The tests use repositories on the same computer, so signing in to a server is untested.

## 7. A list for each plugin

With one list for the whole app, each script could use every `Intent` as soon as `clipboard` is on the bridge.

- [x] A file says which parts of Android it uses, as it says which addresses: `needs Os("android.content.Intent")`. `drip check` finds a name that isn't in the
      `needs` of its file
- [x] The list in the APK is what the app allows and what its files need. `drip plugin add` shows it before
- [x] `clipboard`, `battery` and `apps` without Kotlin, with the same interface (without `on Battery.changed`) and the same tests on the emulator
- [x] `network` and `unlock` without Kotlin. The bridge got `over`, `Os.in_front`, `on Os.reached` and a comparison of Android's things for them, and a plugin in
      Drip can bring a [manifest](native.md#what-android-has-to-know) with its permissions

**It keeps mistakes out, and not the owner of the key:** on the phone there is one list for all scripts.

## 8. Android wakes a script

Android starts only what stands in the APK. So a service, a receiver and a job have to be there, but they can be ones that know nothing and ask a script.

- [x] A trial: the bridge in an app that is closed. With the process ended, a planned job started the app and showed a notice, and an alarm did it while the
  phone slept
- [x] One of each in the APK, which wake the app and pass on what Android says
- [x] The answers of a plugin in Drip can send its events, such as `Notices.pressed`
- [x] `notices` on it, with the same interface and the same tests as in Kotlin
- [x] `background` stays in Kotlin, and what is known to go wrong there is [fixed](plugins-robust.md)
- [x] `audio` and `downloads` keep the part in Kotlin that moves bytes

It needs a new base APK once.

| Part | What Android starts it for | How a script asks |
|---|---|---|
| `plugin.os.Waking` | A press on a notice, an alarm, and whatever the app's manifest names it for, such as the end of a restart | An `Intent` with this class in a `PendingIntent` |
| `plugin.os.Works` | A job, once or again and again, with the network or a charger | A `JobInfo` with this class, and `name` in its extras |
| `plugin.os.Staying` | Work that the user sees a notice about, such as a route | An `Intent` with a `Notification` as `notice` and its `kind`. Only in the APK when the app's manifest names it, because the shop asks what for |

All of them say `on Os.woken { it => }`, with who woke the app, the name and the extras. The app stays for as long as this runs, within the time that Android
gives. `android/demo/awake.drip` has one of each of the first two.

- [A recording](replay.md) has what Android gave a script. A secret has to be asked for with `os.hide(..)`, and is `hidden` there.
- A press on a notice can take it away at once, before the script runs: with a text `takes` in the `Intent`, `Waking` cancels the notice with this tag and the number 1.
- An alarm that comes while the phone sleeps can be late, because Android decides when. In the trial, one for 20 seconds came after 33.
- The numbers of jobs are the script's own, except `0x44724f73`, which `Waking` uses.
- Not tried yet: `Staying`, a restart of the phone, and phones older than the one in the emulator.

## Decisions

| Decision | Reason |
|---|---|
| A description, and not an object in the script | It needs no waiting, no cleaning up and no new kind of value. Drawing may make one |
| Kept under a name that the script picks | A number would have to be counted in a state, and a name can be read in a trace |
| The types stand in the name of a function | A guess between two functions could be another one on the next version of Android |
| `hear` works values out on the spot | Most objects that Android gives to a listener are only good during the call |
| Both the bridge and native code, for good | Most plugins only call Android, and some need speed or a library |
| Whoever has the key for updates can use all that is on the list | The owner takes that risk. A release is signed, and the app can keep its list short |
| `background` stays in Kotlin | After a restart or another clock it plans everything again without starting the app, which saves battery. In Drip, the language would need a way to hear which jobs an app has and to run one by its name |
| `over` belongs to the call, and isn't an `always` in the script | Only the bridge knows whether the steps have begun. It also counts when the engine ends, and then no script runs any more |
| `drip` has the list of all classes that can be filled in | So `drip release` can tell a class from an interface without the Android SDK |
| The constructor is a part of the `type`, with its types | It's written as in every call of the bridge, and nobody has to guess between two that take as many inputs. `drip release` can compare it, because it's a text of the file |
| A class with other interfaces is another class in the APK | Android decides by its interfaces what it calls and which permissions it wants, so one with all of them would be wrong |
| Classes come from what the files name, and not from a setting | Nobody has to know which ones are classes, and nobody can forget one |
| A plugin, and nothing in the engine | The public interface is enough for it |
| Written types, and not only names in texts | A mistake shows on the computer and not on the phone |
| What an older phone doesn't have does nothing there | A setting that is missing is no reason to stop, and nobody has to write the question. Who has to know asks `android.os.Build$VERSION.SDK_INT` |
