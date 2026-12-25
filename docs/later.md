# After version 1

These were in the first draft of the language. Each is useful, but none is needed to show that the idea works. The
words they need (such as `worker`) aren't in version 1. They mean something only in their place, so adding them
later breaks no code.

| Feature | Example | Waits for |
|---|---|---|
| Tools: looking into the network, screens and themes. [Replaying what a user did](replay.md) is there | "may pause" shown next to a call in the editor. [`drip lsp`](editor.md) says it for the name under the cursor | See [next](#next) |
| Calls that have to arrive | `saved fn save_note(id: CourseId, note: text) -> nil!` | A decision about waiting calls whose inputs change in an update |
| Workers with their own thread | `worker Search { fn find(words: text) -> [int] }` | A script that holds up the screen. Plugins can already use threads |
| Plugin words in front of a function | `cached(5m) fn rates() -> [Rate]! { }` | Someone who needs it. `cached(5m) { }` as a block works already |
| Asking whether a field changed during a pause | `let seen = watch(account.balance)`, then `seen.changed`. It counts changes, so going back to the old value counts too | A case that the warning and `source` don't solve. It costs memory and time while running |
| Short names for inputs | `sessions(attended:, total:)` for `sessions(attended: attended, total: total)` | See [next](#next) |
| Records that are values | `value type Point { x: num, y: num }`, equal by what is inside, and nobody can change one | A case that an `enum` with one case, or a list, doesn't cover |
| Another store behind `saved`, from a plugin | `store Synced with cloud_store(..)` in `app.drip`, then `saved(in: Synced)` | A plugin that needs it. The engine is ready for it. [Why not now](#another-store-behind-saved) |
| A promise that a function only works things out | `pure fn percent(..)`. The compiler knows it already without the word, so this only stops a later change | A public function where that matters |
| Types with a limit | `type Percent = new int where 0..100`, checked once where the value is made | Someone who needs it. It's the same idea as a [`rule`](spec.md#rules) in a type |
| Looking into something that can be `nil` | `student.mentor?.name ?? "None"` | See [next](#next) |
| Taking a record apart | `let { attended, total } = course` | See [next](#next) |
| `undo` for single changes | Two quick likes, where the first fails, leave one | An app where the simple `undo` gives a wrong result |
| JIT on Android | | Measurements on a phone that show the interpreter is too slow |
| Compiled modules | [Updates replace single ones](#compiled-modules) | Its trial, see [next](#next) |
| iPhone | A renderer for UIKit, with the same three calls | The owner, see the [backlog](#backlog) |
| The web, desktop | [Other screens](#other-screens) | The same |
| Build targets | [`--target`](#targets) | See [next](#next) |
| Updates that a script starts or sets up | [With a weight and a note](#updates-from-a-script) | See [next](#next) |
| More for tablets, foldables and a mouse | [Other screens](#other-screens) | An app that needs it |
| Widgets and the lock screen | | |
| Sending a user's screen, with their consent | The change blocks, without private values | Tracing |

## The order

The owner wants these after steps 5 to 10 and 12 of the [plan](plan.md), before a real screen of an app. What helps most apps comes first, and what
needs something else comes after it:

1. **Tools:** the [language server](editor.md) and [replaying what a user did](replay.md). Both are there, and help with everything that is written after them.
2. **Plugins that most apps need:** notifications, links to a place in the app, jobs at a moment, downloads in the background. [All four are there](phone.md)
3. **Calls that have to arrive, and workers.** [Sources that stay connected](sources.md#sources-that-stay-connected) are there.

The short forms, such as `?.`, short names for inputs and taking a record apart, come [next](#next). Each one makes the language bigger for everybody, so
each has to show first what it saves in real code.

## Next

The owner took the first three out of the backlog on 25 December 2026, and 4 to 7 later on that day. They come after [the order](#the-order) above, and
each begins with a design.

| | What | Begins with |
|---|---|---|
| 1 | [Updates from a script](#updates-from-a-script), with a weight and a note for each release | A design. What was open is decided there. Phone, signed list, tools and script exist, so it adds to all four |
| 2 | [Compiled modules](#compiled-modules) | The trial, which decides whether the rest is built |
| 3 | [Build targets](#targets) | The processors of Android phones: arm64, arm32 and x86. The name of iOS is kept free |
| 4 | Short forms: `?.`, short names for inputs, taking a record apart | The apps in `samples`: each place that gets shorter, and whether it's still easy to read. One that saves little stays out |
| 5 | Looking into the network, screens and themes, in the developer's tools | What `drip run` and `drip profile` know already. Nothing `private` is shown, and a released app has none of it |
| 6 | [Shaders](#shaders) | The device check and the `else` that are written down there. An app without one pays nothing |
| 7 | [A release manager](#a-release-manager) | Weights and notes from 1, because it shows them. What the service has to know, and what it never learns about a user |

### Compiled modules

The [spec](spec.md#three-ways-to-run) says that scripts inside the app are compiled to Rust. Until then the interpreter runs everything.

**The idea:** the app from the store holds every module as compiled Rust. Calls between modules go through a table. An update over the air replaces
only the modules that changed with instructions, and all others stay compiled:

| The called module | The table points to |
|---|---|
| Is as it was in the store | Its compiled function, so the call costs one look into the table |
| Came with an update | The interpreter, with the new instructions |

Both sides use the same memory: the heap, the columns of records, the event's memory and the registers of a task. So nothing is copied or translated
between them. The rule that [updates hold only instructions](design.md#updates) stays as it is.

**What it has to get right:**

- **Pauses.** A compiled function that calls something that pauses can't keep its values on Rust's own stack. It has to become steps, as an `async`
  function in Rust does, and keep them in the registers of the task.
- **Cleanup and `else undo`** look at the registers of a task. So compiled code keeps its records there, and writes the same notes for each change.
- **Limits.** Compiled code has to count its steps and memory too, or a loop without an end would stop the app.
- **What crosses a border.** Nothing that an update may replace can be built into another module. A `pub` function with other inputs, or a record with
  another field, also sends every module that uses it to the interpreter. One change to a record that all screens use could mean most of the app.
- **The proofs.** The model describes the instructions. Compiled code needs its own comparison: each app runs in both ways, also half and half, with the
  same result.
- **The size of the app**, and what a developer has to install to build one.

**Measure first,** in a trial with a few functions compiled by hand: what the look into the table and the registers of a task cost, how much of a real tap is
script at all ([the profiler](design.md#the-profiler) says that), and how many modules a usual update changes. The steps of [step 8](plan.md#8-speed) come before it, because they
also help the modules that came with an update.

### Updates from a script

Today native code [looks for updates](release.md#the-download) by itself, and the next start shows the new release. A script has no part in it.

**What a script could do:**

- **Look now**, for a button "Check for updates", and hear what came of it: nothing new, one that is ready, or why it failed.
- **Start the ready one now**, for a bar "Restart to update". `saved` values stay, `state` begins anew. Never by itself while the user does something.
- **Set it up** in one place of the app: how early to look, how often, and whether a ready release starts when the user leaves the app.
- **Follow the download**: how much of it is there, for a bar or a loading screen.

**The app draws all of it** (decided by the owner on 25 December 2026). Drip has no dialog, bar or loading screen of its own for updates. It gives a script the
state of the update, its weight and its note, and the app makes from them what fits: a line "Tap to update", a full screen with its own animation, or nothing.
While the new release starts, no script runs. So the last picture of the old one stays on the screen until the new one has drawn its first.

**A weight for each release** (also the owner's idea). Whoever makes the release says how much it matters, and the app decides what it does with that:

| Weight | What an app could do |
|---|---|
| Usual | Nothing. The next start shows it, as today |
| Important | Show the bar "Restart to update" |
| Urgent, such as a hole in the safety | Show a full screen that says the app needs the update, with a button |

**No weight restarts the app by itself** (decided by the owner on 25 December 2026), not even an urgent one. The weight only tells the script. The app asks, the user
taps, or the next start brings it.

It belongs into the signed list, so that a server in the middle can't change it. A release that was skipped still counts: a phone that goes from 3 to 6
takes the highest weight of 4, 5 and 6. An urgent release that doesn't work is undone like any other.

**A short note for each release**, such as "Fixes sign-in", for the app to show next to the button. It's signed like the weight. It has at
most 300 letters, may be there once for each language of the app, and falls back to the app's first language. A phone that skipped releases shows the newest note only.

Whoever makes the release sets both, and a script reads them from the release that is ready. The script that reads them is the one already on the phone. So an
app needs that code before the first release where it matters, and an older one takes the update at the next start, as today.

**What has to stay:**

- The look from native code goes on. A script can add looks and make them earlier. It can't stop, delay or hide one, because a broken release or one from
  a thief would then hold back its own repair.
- A release that a script starts goes through the same trial as every other, and is undone in the same way.
- A loop in a script can't ask the server all the time.

**Measure first** what an early look costs the first screen. If a user can feel it, that choice stays out.

## Backlog

**Nobody works on these until the owner brings them back** (decided on 24 December 2026). Android stays the only renderer. What is decided about
them stays as it is, and nothing before them waits for them or gets another shape because of them.

- **The web**, with all that is decided [about it](#the-web). A desktop version would be the web version in a window, so it waits too.
- **iPhone.** It can't be built or tried on the machines that build Drip now, so the owner also has to decide where.
- **[Changing a list in place](#changing-a-list-in-place)** when it's in a state or a record.

### Changing a list in place

A list or map in a state or a record is copied by each change, because an `undo`, a view or another name may still have the old one. A `var` isn't.
One event with so many changes, on a cloud machine, from one run of `drip profile`. A phone takes several times as long:

| | Script, ms | Memory made for it |
|---|---|---|
| 1 push into a list of 10,000 | 0.002 | 240 kB |
| 1,000 pushes into a list in a state | 0.4 | 12 MB |
| 4,000 pushes | 2.1 | 192 MB |
| 10,000 pushes | 10.6 | 1.2 GB |
| 4,000 new keys in a map | 9.7 | 714 MB |
| 4,000 pushes into a `var`, and then into the state once | 0.01 | 64 kB |

An event may copy 100 million items, so about 14,000 pushes into one list end it.

**What there is instead:** `drip check` warns about such a loop (`W08`) and shows the `var`. What it can't see, such as a push in another function, ends
with a bug that names the change and the way out.

**The rule, when it's built:** a list changes in place when only its state or field leads to it, and nobody wants to go back to what it held. A bit on
the list says the first, and the engine answers the second, because it notes old values. So the first change after a pause copies, and later ones don't.
The interpreter joins taking the list out, changing it and putting it back into one step. The format of a module stays.

**What the proof has to cover:** [Share](../model/Drip/Share.lean) says that every list in a state or field has the mark and never changes in place. It
needs the bit, and a proof that nobody sees the change: no register, note, view, loop or other task. Nothing may read the list's register after the
joined step. Until that is proved, the step stays switched off.

**Taken up again when** an app really changes thousands of items in one event, and a `var` doesn't help it.

### Ideas to pick from

Written down on 25 December 2026. Nothing here is designed or decided, and the names are only examples.

| | Idea | What it would do |
|---|---|---|
| 1 | **Search for bad timing**, `drip sim` | Runs an app in many random orders: slow answers, answers in another order, fast taps, back, restarts, a clock that jumps, an update in the middle. The app says what always has to be true. A failure is made as small as possible, with a number that brings it back and a file for [`drip replay`](replay.md) |
| 2 | **The last minutes before a bug** | A small buffer on the phone that always has the newest events and answers, without what is `private`. A user who agrees sends it with a report. [Replays](replay.md) keep the beginning of a start today, because one from the middle would need the state too |
| 3 | **Checks of the screen**, `drip check --ui` | Draws each screen light and dark, with letters of 200%, from right to left, on a narrow phone and on a wide one. Finds text that is cut or covered, weak contrast, small places to tap, missing names for a screen reader and translations that are too long. Also says what moved since the last time |
| 4 | **`private` with a destination** | `private(for: SchoolHttp)` may only go to that plugin and the hosts it's allowed to reach. The compiler refuses the rest, so it costs nothing on the phone |
| 5 | **Small apps from others inside an app** | Runs code that nobody trusts with few effects, its own `scope`, its own room for `saved`, and limits for steps and memory. Also themes that a user can install, which are only data |
| 6 | **Work without a network, and sync**, as plugins | Changes wait on the phone and are sent once, also after a restart. Types that merge changes from two phones, and sync between phones that are near each other. On top of `saved`, `Table` and `derive` |
| 7 | **Smaller updates** | Modules named by what is in them, updates that hold only the bytes that differ, and screens that are rarely used and come signed when they're needed |
| 8 | **A map of the app**, `drip graph` | Finds screens that nobody can reach, ways without an end, links that go around a `scope`, and steps of an `enum` that can't happen. Draws the screens, scopes and sources |
| 9 | **Code from a server's description** | A plugin with `made by` reads OpenAPI, GraphQL or SQL and writes the records, errors, `json` and sources. `derive Fake` fills an app with made-up data, to show or test it without an account |
| 10 | **Proofs for an app's own rules** | A tool on the developer's computer shows that a plain function never divides by zero, stays inside its limits and keeps its rules, or gives an example where it doesn't |

## Rules for these

- **Saved values:** the old value stays until the new release has started well, so going back finds it.
- **Calls that have to arrive** may run more than once with the same `call.id`. The other side has to ignore repeats.
  Before building them, decide what happens on a conflict, and to waiting calls when the user signs out.
- **Workers** get copies, so two threads never share a record. A bug in one also stops the event that called it.

## Plugins after the language

Ideas from thinking through VIT-AP Mate in Drip. **None is built before the language is done.** Their place is in [the order](#the-order). Each is a plugin or app code through the public interface. If one needs a private way in, the interface is
wrong. The code here is only an example of how it could look.

| Nr | Idea | In Mate | Already there | Still needs |
|---|---|---|---|---|
| 1 | Another semester on one screen | Grades shows last semester, and the reminders stay on the active one | [Sources](spec.md#sources) with inputs, in a [scope](spec.md#scopes) for the account | Nothing new: a pattern and a test |
| 2 | One clock for the campus | Countdowns to the next class, exam and meal | `Clock`, `on`, [jobs](spec.md#words-that-make-a-name) | Nothing: [`background`](phone.md#jobs-at-a-moment) wakes the app at a moment |
| 3 | Downloads that go on in the background | Course files, a few at a time, with one progress for all screens | [Effects](spec.md#effects), `saved` | Nothing: [`downloads`](phone.md#downloads) gives them to Android |
| 4 | Sources that stay connected | Community: posts arrive by themselves and are there offline | [`connected { to => .. }`](sources.md#sources-that-stay-connected), and server-sent events in `http_android` | Nothing new. A web socket is a plugin with a library |
| 5 | Changes to single fields | One entry and one notification for a new room, mark or attendance | `on courses.changed` with the old and new record | An inbox plugin. A notification plugin |
| 6 | Forms | Outings: which fields count depends on the kind, then a review before sending | The plugin [`form`](forms.md) | Nothing new. The review is a screen that shows the record before it's sent |
| 7 | Sending what must not be sent twice | An outing whose reply got lost | [Kinds of errors](spec.md#kinds-of-errors), `single fn`, `saved` | A plugin for the steps below. "Calls that have to arrive" [above](#after-version-1) is the other case, where a repeat is safe |
| 8 | Widgets | The next class on the home screen | Views and looks | "Widgets and the lock screen" [above](#after-version-1): a renderer for the few parts that Android allows there |
| 9 | A view as PNG or PDF | Sharing Wrapped, a timetable or grades | Views, themes, the [private values](spec.md#private-values) | A renderer that can draw off the screen |
| 10 | Links to a place in the app | A notification opens one mark. A friend opens a shared timetable | `go(Detail(item))` with typed inputs, scopes | Nothing: [`links`](phone.md#links) makes them from a screen's inputs, and checks the account when one is opened |
| 11 | Gestures that work together | A week that is swiped while attendance is fetched | [Behaviours](spec.md#behaviours), and the renderer moves what a finger holds | A pager in the renderer's contract that says where it came to rest |
| 12 | Many reads with a limit | Wrapped, or the attendance history of ten courses | [`together`](spec.md#several-things-at-once), scopes that cancel | A function in the library, in Drip alone |
| 13 | A field for a code from a message | Signing in: a new code empties the field and its error | [`state .. for ..`](spec.md#state) does the emptying | A plugin with the field and its looks. Reading the message needs a native one |
| 14 | Pages that read like what they show | `section("Academic") { detail("Programme", student.programme) }` on the profile | The plugin [`design`](pages.md) with `page`, `section` and `detail` | Nothing new |
| 15 | Settings | `toggle("Dark mode", bind: dark_mode)` and `choice("Refresh every", bind: refresh_interval, options: [1h, 3h, 6h, 12h])` | `saved` | The parts of 14, and `bind` through a public `Binding<T>`, an [open question](plan.md#decisions-still-needed) |

What each has to get right:

1. A slow answer for one semester never replaces another. Looking at a semester starts no reminders and no notifications.
2. A pure function takes the schedule, a moment and the campus time zone. It gives what to show and when that changes next. After
   a late wake, a new clock or a holiday it goes to the right answer and doesn't replay what was missed.
3. It goes on after the app closes, and picks up where it stopped if the server allows that. Cancelling removes the half file.
4. Several screens share one connection, and it ends with the last of them. After connecting again it asks for the whole state
   before it takes changes. A late one from an old connection is dropped. Events where each counts are kept apart from states
   where only the last one does.
5. The first answer, another order or an old semester are no news. The same change makes one entry, also after a crash.
6. A field that is hidden isn't checked or sent. What is sent is what the review showed, checked once more.
7. There are three answers: confirmed, rejected and **not known**. It's written down before it is sent. After "not known", the app
   looks at the server's list and never sends again by itself. If it can't tell, the student sees that and decides. One empty
   list doesn't mean that it was rejected.
8. A build error names a part that a widget can't show. The widget and the app use the same function for what comes next.
9. The picture gets only the data chosen for it, so nothing hidden is in it or in what a screen reader reads. A `private` value
   can't be in one.
10. A link holds no name or number of a student that others could read. If it is for another account, it says so and shows nothing
    of either.
11. The finger wins: new data doesn't move the page back. A tap on another day during a swipe wins over the swipe. If the day is
    gone, it goes to the nearest.
12. It gives what worked and what didn't. Trying again reads only what failed. It's for reads: a write goes through number 7.
13. A new code empties the field and its error together. Nothing else does.
14. Space, scrolling, fonts, lines between rows and what a screen reader says are right without being told. An app or a theme can
    change each of them through looks and views.
15. A setting is an ordinary `saved` value, without a syntax of its own. A row only shows and sets it. Permissions and jobs that
    follow from one belong to the plugins for these.

Outings, Wrapped and Community are the apps to try them on, because each uses several at once.

## Another store behind `saved`

The owner's idea of 24 December 2026: the files of [saved.md](saved.md) as one store of several, as `Vault` is for secrets. **The engine's side is there:** [the interface,
its promises, and one set of tests for every store](saved.md#another-store). Not there yet is `store Synced with cloud_store(..)` in `app.drip`, and the call that brings
a plugin's store into the app on the phone. They wait for a plugin that needs them, because:

- **SQLite gains nothing here.** All values are in memory, so nobody ever asks the store a question. Tables that are too large for that are a plugin with effects.
- **A store that syncs is more than a store.** Two phones change the same value, and someone has to decide which wins. That belongs above `saved`: `on notes.changed` sends,
  and a `source` brings what others changed. It works today, and shows an error where there is one.

## One feature, many backends

Decided on 24 December 2026, from the owner's fifth list: code that says the same everywhere, a default, a backend that `app.drip` picks once, and a stand-in for tests. **What can be a
plugin is one.** The engine only gets what a plugin can't do, and that is open to every plugin.

| Nr | Idea | Decision | What the public interface still needs |
|---|---|---|---|
| 1 | Logs and bugs | `log` and `span` belong to the language, because the build refuses private values there. Where they go is a plugin: `answer Log with ..`, `answer Bugs with ..` | Done, see [native.md](native.md#the-log-and-bugs) |
| 2 | Translations over the air | A plugin, all in Drip | Nothing. `Language.fill` works. See below |
| 3 | Policies for sources | **Works today**, as a function | Nothing |
| 4 | A place for a whole scope | After version 1 | It can't be a plugin. An app has few `saved`, so writing it at each is clear enough until one shows otherwise |
| 5 | Jobs | A plugin with `job` and `answer Jobs with ..` | [The engine runs a job without a screen](native.md#an-engine-without-a-screen), and in a test `Clock.move(2h)` runs what is due. [Done](phone.md#jobs-at-a-moment) |
| 6 | Settings from a server, and trying something with a part of the users | A plugin, all in Drip: a `saved source` of a type whose fields have defaults | Nothing |
| 7 | Pictures | A plugin, [as decided](plan.md#10-plugins-and-updates) | A folder that the phone may clear, for the native half. The `.cache` of a `saved` isn't for this: it's all in memory |
| 8 | Counting what users do | A plugin: `Track.event("opened")` | Nothing any more: [effects that nobody waits for](spec.md#effects) work |
| 9 | Links | A plugin that says `on Links.opened`, and writes and reads the links of a screen | [Done](phone.md#links). What was open when the phone closed the app is for the engine, [as the spec says](spec.md#when-the-phone-closes-the-app) |
| 10 | Options on an effect, `with timeout(5s), retry(3)` | No. `retry(3) { .. }` and `timeout(5s) { .. }` do it for any function, and one way is enough | `timeout` is in the library. A plugin with an own one needs an error that carries a value |

**A policy is a function** that takes the fetch. This runs today:

```
fn patient<T>(run: () -> T!) -> T! {
  for n in 0..2 {
    let got = run() else {
      wait(10s)
      continue
    }
    return got
  }
  return run()
}

saved source courses: [Course] = patient(() => fetch_courses()) fresh for 6h
```

"Offline first" needs none, because every `saved source` is that. After the policy gives up, the engine tries again later, as always.

**Translations over the air.** They come with every release already, and a release with one changed text is a small download. `Language.fill("hi", words)` is for changing one without a release. It works, and [languages.md](languages.md#without-a-release) says how:

- `words` is a map from the original to the translation, the same as in the files. So one answer of the server fits several releases.
- The engine drops an entry whose values in braces differ from the original, and says so in the `log`. The original or the translation of the release shows instead.
- Only for languages that the app has, because the forms for one and many come with the build. It can change words and never code, but nobody signs it, so it's as safe as the server.
- The plugin keeps them in a `saved source` and calls `fill` before the first screen, so no text changes while someone looks.

**What a backend can't do:** see a private value that the effect doesn't ask for, hold up a tap, or half of an event. The engine sees to that and not the plugin. A plugin for bugs has
one more duty: its native half sends them even when no script runs any more.

## Motion

The owner's proposal of 23 December 2026 for an open question of the [spec](spec.md#still-open), with changes. It's decided when the
looks of [step 7](plan.md#7-screens-without-a-phone) are designed, and the bytes for fingers in step 9. **How it's written and what it becomes is
now in [views.md](views.md#motion).**

**Built since then:** [tracks](views.md#tracks), `move` and `rotate`, places to rest, a pager and a sheet that a finger pulls. The points went into the
change itself and not into a table, [for a reason](screen.md#what-moves-without-the-engine).

**The goal: as flexible as Jetpack Compose, and always smooth.** Motion is described as data and the renderer runs every frame. It
always has a target, so no frame waits for the engine. Given up on purpose: any code of an app in every frame.

| Nr | Layer | Example | Proposed for |
|---|---|---|---|
| 1 | Coming, going and changing, with a time and curve or a spring. A row that moves does it by itself | `enter` `exit` `transition` | Version 1. The bytes are [there](screen.md#present-what-changed) |
| 2 | Several steps, and rows one after another | A badge that grows from 0 to 1.2, then back to 1 | Version 1, as a track |
| 3 | What follows a finger or scrolling | A header fades while the list scrolls from 0 to 120 | Version 1, as a track. Sheets, pull to refresh and headers that shrink need it |
| 4 | A function of your own | `fn wobble(t: num) -> num { sin(t * 12) * (1 - t) * 8 }` | Version 1, as a track |
| 5 | A part that two screens share, found by its key | The picture in a row grows into the one on the next screen | Later. `go` and the [back gesture](screen.md#the-back-gesture) are there |
| 6 | Shapes in a `canvas` that change | A ring that fills, a line that is drawn | Later, the length of a line first. It's a track too |
| 7 | Views of plugins with their own motion | Lottie, Rive, shaders, video | Step 10, as any native view |

**Rules**

- No script runs in a frame. Motion changes `opacity`, `move`, `scale`, rotation and colour, so nothing is laid out again.
- When it's interrupted, it goes on from where the part is now.
- "Remove animations" and `less_motion` count without being asked for. What follows a finger still does.
- Tests count late frames.
- The renderer runs on the phone's main thread, so what else happens there must be short too. While something moves, a large change of
  the screen is made in parts: new views are made ahead of time or spread over frames, never all in one.

### One track for layers 2, 3, 4 and 6

**A track is a list of points: for this input, this value.** The input is the time, a finger or a place in a scroll. Between two
points the renderer draws a straight line, and outside of them it stays at the last one or starts again.

- Steps are a few points. A mapping from scrolling is two.
- **A function is worked out before it's needed**, at 64 places of its input, and only the points are sent. For `wobble` they are at most
  0.04 degrees off. So the renderer never runs code, the check on the phone needs no new rule, and the function may use anything that a
  pure one may, also a list.
- Points are data, so a theme can hold them, also one from a user.
- The cost of a frame is known: find two points and mix them.

**Written as normal functions**, as the owner decided. The points are an ordinary map, so there is nothing new to learn, and mistakes get
the usual messages. The names are examples:

| For | How it could look |
|---|---|
| Steps | `scale: steps(400ms, [0: 0.0, 60: 1.2, 100: 1.0])`, in percent of the time |
| Scrolling | `opacity: follow(scroll.y, [0: 1.0, 120: 0.0])` |
| A finger | `move: drag.x`, as now |
| A function of your own | `rotate: over(600ms, wobble)` |

What a track can't do is a value that depends on two moving things at once, or on how fast the finger was. For the second there are
springs, which start with the speed of the finger. If a real screen needs the first, the way is a small checked program in the
renderer, as the first proposal had it for layer 4.

### Places to rest

The proposal has nothing for the moment when the finger lets go. A sheet stops at half or at the top, and a pager at a page. If the
engine picks the place, that frame waits for it. So a drag gets its **places to rest** in advance, as data. The renderer takes the
nearest one in the direction of the finger, moves there with a spring, and says where it came to rest. The pager in number 11
[above](#plugins-after-the-language) needs just this.

### Where the proposal doesn't fit

| The proposal | Against | Way out |
|---|---|---|
| `0%:` in a list of steps, `0..120 -> 1..0`, `go(..) with .shared(..)` | The spec wants no new words here. `0..120` leaves out 120, and `->` stands before a result | Functions with named inputs |
| `look header` reads `scroll.offset` | A theme can't know which list is meant | Only in a view or a [behaviour](spec.md#behaviours), as `move: drag.x` now |
| `look icon` calls `wobble` | A theme [holds no code](spec.md#themes-and-looks), and can come from a user | The points of a track, worked out when the app is built |
| Only `opacity`, `move`, `scale`, rotation and colour change | `place` has a motion for width and height too, and a card that opens needs it | The engine works out the last layout once. Only the edge of the part moves, and what is inside doesn't break its lines anew |
| `rotate` | No look and no byte has it | Both get it together with tracks |
| Late frames are measured on a real graphics chip | Only the emulator may be used, and that one draws with the processor | Tests count script runs and layouts during a motion, which must be 0. Frame times come from the emulator for now, only to compare two versions |

**New bytes** in [screen.md](screen.md): a table of tracks, as for motions. For a node: which value follows which track, and what its
input is. For a drag: its places to rest. A part that goes needs none, because [the engine's clock](views.md#coming-going-and-changing) says when
it has ended.

## Shaders and parts

Decided on 23 December 2026, from the same list as [what screens needed](screen.md#what-needs-no-bytes-of-its-own).

| What | Decision | Why |
|---|---|---|
| Selecting a piece of a text | After version 1 | A `text` is our own view, so handles and the menu have to be built. Copying all of it works without |
| Two quick taps as an event | After version 1 | Each single tap would have to wait about 0.3 seconds to see if a second one comes. Zoom has its own |
| Gradients and dashes in a `canvas`, a border with dashes | After version 1 | Small. When a real chart needs them |
| Cutting a part to any shape, and one shape that turns into another | After version 1 | Mate's round badges are a `canvas` behind an icon |
| A text that shrinks until it fits, or runs sideways | After version 1 | The first belongs to the engine, which measures anyway. The second is a track |
| Text and pictures as shapes of a `canvas` | No | Parts over it do the same, and a screen reader finds them |
| Vibrating, the clipboard, dragging to another app, moving pictures | Plugins | No other part needs them. Changing the order of a list isn't one: that's a drag and rows that move by themselves |

### Shaders

The owner wants them. **After version 1, as the first addition to looks.** A shimmer, the usual case, doesn't need one: it's a box with a
gradient that a track moves. A plugin can bring a view with a shader from step 10 on.

`fn shimmer(x: num, y: num, t: num) -> color` is an ordinary pure function, and `fill: shader(shimmer, t: over(1.2s, repeat: true), else: .card)`
uses it. The names are examples.

- **One source for each platform.** The compiler writes AGSL for Android, later Metal and WGSL. That happens on the developer's
  computer, because [the phone's library never contains the compiler](../AGENTS.md#rules).
- **It allows less than a pure function:** numbers, colours, `if`, and loops with a fixed count. No lists, texts or records. The build
  counts the steps for one pixel and has a limit, so a mistake can't hold up the phone.
- **`else:` has to be there.** AGSL needs Android 13, and Drip starts at 8. The build asks for the other fill, so nobody has to think of
  old phones, and `has Shader` isn't needed.
- **A theme** may name one of the app's shaders. One that a user made can't bring its own, because it [holds no code](spec.md#themes-and-looks).
- **The phone can't check the text of a shader** as it checks a module. The signature of the release has to be enough. When Android
  refuses one, the other fill counts.
- **Pictures can differ a little** between phones, because graphics chips count less exactly. So the rule that a `num` is the same
  everywhere doesn't hold in a shader, and a test compares the function and not the picture.
- **Android gets it ready before it's first seen**, because that can take longer than a frame. Measure this first.

**In the bytes:** a table of shaders, and one more kind of colour that is a place in it. Kinds 3 and up are free, so nothing has to be
kept for it now. Its inputs are tracks.

## Other screens

Decided on 24 December 2026, from the owner's third list. Its first point, texts in several languages, is [in version 1](languages.md).

| What | Decision | Why |
|---|---|---|
| The web | In the [backlog](#backlog) | It's a third renderer. What it needs from the language is there |
| `--target` | One of the [next three](#next) | With one target there is nothing to choose, so first it needs a second one |
| Tablets and foldables | `wide` in version 1. The rest later | [One condition](spec.md#themes-and-looks) covers a list next to its detail |
| Several windows of one app, and where the fold is | After version 1 | Each window needs open screens of its own. The fold is one more field of `window` |
| Mouse and keyboard | [The basics](screen.md#a-mouse-and-a-keyboard) in version 1 | People who can't use a finger need them too |
| `hovered` in looks, and shortcuts such as `keys("ctrl+s")` | With the web | Nothing on a phone uses them. The renderer changes the look alone, as for `pressed` |
| Desktop | No renderer of its own | The web version in a window does it. Look again when an app needs more |

### The web

- **Everything runs on the page's main thread**, the engine too. Then `measure` can answer at once, with a `canvas` that is never shown, and the server
  needs no special headers for threads. Events are short, and the limits on steps hold there as well.
- **The renderer is JavaScript** and gets the same bytes of [screen.md](screen.md): `div`, `span`, `img`, `canvas`, `input` and a `div` that scrolls. The
  engine still does the layout, so a screen looks the same everywhere.
- **Try first:** whether a line measured in a `canvas` always breaks in the same place as in a `span`. If not, each line becomes a `span` of its own.
- **Browsers refuse many requests to other sites.** An app that reads someone else's site, as Mate does with VTOP, needs a server in between.
  No renderer can change that.
- Each plugin with a native half needs one for the web. Without it, `has` is false there.
- It's for apps, and not for pages that a search engine should read.

### Targets

- **For now a target is a processor of an Android phone** (the owner's list of 25 December 2026):

  | Target | For | Today |
  |---|---|---|
  | `android-arm64` | Nearly every phone | Built |
  | `android-arm32` | Old and cheap phones | New. Pointers have 32 bits there, so every `unsafe` and every size has to be tried on such a machine first |
  | `android-x86` | Emulators and Chromebooks, with 64 bits | Built |
  | `ios` | Later. The name is kept, and `--target ios` says that it can't be built yet | - |

- **Modules don't know the processor.** One release over the air fits all three, and only the engine and native plugins are built for each.
- **`app.drip` lists what the app is for**, and `drip build` builds all of them. `--target android-arm64` builds only one.
- **`needs` and `has` are checked for every target in that list**, from the same [list of what a build can do](release.md) that already
  tells two Android builds apart. So `screen Scanner() needs Camera.scan` needs an `else` when one target has no camera.
- **The modules stay the same for all targets.** Each target gets its own signed release, because "Made for" names the builds, and what is the same is stored once.

## A release manager

[Planned](#next) for after the weights and notes of [updates from a script](#updates-from-a-script). It changes nothing in step 10.

A plugin for the developer's tools adds to `drip release`: a service that hands out releases, which anyone can run on a server of
their own, and a dashboard for it that can be left out. Mate does something like it for Google Play: it promotes a release, sends it
to more phones step by step and announces it. That is in `admin/src/components/ReleasesPanel.svelte` and `backend/convex/releases.ts`.

- **It shows** which installed builds can take a release over the air, which need the store and why, and how many phones have each
  release, with its list of changes.
- **It does** channels, sending to a part of the phones first, moving a release from one channel to the next, and pausing, also by
  itself when crashes go up.
- **Going back** is a new signed release with the last good code. The phone never takes an older number.

What it has to get right:

- It uses the planning and signing of [`drip release`](release.md) and has no rules of its own about what may go which way.
- The key stays on the developer's computer or in CI. The service only ever gets signed releases, so it can hold one back but not
  change one.
- The phone finds, checks and undoes updates in native code without it. So a broken script or a service that is gone can't stop a
  repair.
- Nothing of it is in the engine on the phone. Counting phones and crashes is a plugin of its own that an app chooses.

### Sending only the part of a change that is safe

One change repairs the attendance parser and also adds a new scanner, which needs a native camera plugin. Today a build without
that plugin gets neither, unless the script asks with `has`. If nothing connects the two, that build could get the repair now and
keep its old scanner until the store brings the new one. The compiler and the planner of `drip release` work this out for each
group of builds, and the manager only shows it.

- **A part may go alone** only when the whole result fits, not just the modules that changed: everything they use, also through
  others, the old code that calls them, shared state and the types that go between them, saved values, what plugins have to offer,
  and permissions.
- **What can't be taken apart stays together.** When it isn't known whether two changes fit, both wait, and the message says why.
- **The exact mix is built and tested** against that group of builds before it's signed.
- **What is sent is a whole release:** one signed list that names every module, the kept ones and the new ones. The phone downloads
  only the files it lacks and changes to all of them at once. Neither the server nor the phone ever puts modules together.
- **It proves less than it sounds.** The build can show that names, types and features fit. It can't show that old and new code
  mean the same thing by a number. So the tests run on the mix, and the message says what was checked and what wasn't.
