# Plan

Steps are done in order. The two riskiest ideas come first, before the language exists. Each step ends with a check. **If
it fails, stop and think again**, don't go on.

Status: steps 1 to 4 are done, and most of steps 5, 6, 7 and 9. Step 10 is being built, and step 8 hasn't started.

Weak parts were made anew in [the rebuild](rebuild.md), which is done. [Android from Drip](os.md) and [more for screens](more-ui.md) came after it
and are done too. **Next are [better updates](updates.md).**

| Step | What | Risk it removes |
|---|---|---|
| [1](#1-the-interpreter) | The interpreter | Is it fast enough with memory cleanup? |
| [2](#2-live-swap) | Live swap | Can code change while requests are running? |
| [3](#3-reading-source) | Reading source | |
| [4](#4-types) | Types | Are the errors easy to follow? |
| [5](#5-from-source-to-running) | From source to running | |
| [6](#6-state-and-events) | State and events | |
| [7](#7-screens-without-a-phone) | Screens, without a phone | |
| [8](#8-speed) | Speed | |
| [9](#9-android) | Android | Does it feel right on a phone? |
| [10](#10-plugins-and-updates) | Plugins and updates | |
| [11](#11-a-real-screen) | A real screen, against Perigee | Is it worth going on? |

## 1. The interpreter

Programs are written by hand as instructions. There is no source yet.

- [x] A workspace with Rust 1.100.1 and one command that runs every check
- [x] An arena for each event
- [x] The arena measured on Android
- [x] The instructions for numbers, jumps, calls, text, lists, maps and records
- [x] The check, and random and damaged modules for tests
- [x] The model in Lean: the instructions, the check and a simple interpreter
- [x] The fast interpreter, with limits on time, memory and depth
- [x] Memory that lasts: tables, the shared mark on lists, cleanup
- [x] The trials from [trials](../trials), run against Luau on the same machine
- [x] The arena in the interpreter, and values that stay between runs
- [x] How long a whole cleanup stops the script, with 1,000 to 100,000 records
- [x] Cleanup that marks one table at a time, and works in small pieces between events. No stop longer than 1 ms with 100,000
      records in use. [The longest was 0.36 ms](design.md#memory)

**Done when**, with cleanup and limits on:
- none of the five trials is slower than Luau's interpreter. Joined steps are allowed
- calls and number loops take at most 6 times as long as compiled Rust. The trial without cleanup took about 4
- 1,000,000 random programs that pass the check give the same answer in Rust and in the model
- a warm tap makes no call to the system's allocator
- 1,000,000 damaged modules are refused or run safely

Done, on two cloud machines with AMD processors, in µs. Every answer was the same:

| Trial | Drip | Luau interpreter | Luau native code | Rust | Against Luau's interpreter | Against Rust |
|---|---|---|---|---|---|---|
| Calls | 2,053 to 2,174 | 7,906 to 8,564 | 6,010 to 6,437 | 401 to 430 | 0.24 to 0.27 | 5.1 |
| Whole numbers | 2,240 to 2,518 | 5,239 to 5,315 | 2,885 to 3,027 | 765 to 820 | 0.42 to 0.48 | 2.9 to 3.1 |
| Sorting | 983 to 1,008 | 1,722 to 1,753 | 735 to 753 | 63 | 0.57 to 0.58 | 15.7 to 16.1 |
| Decimals | 3,839 to 3,855 | 5,975 to 6,076 | 3,647 to 3,762 | 1,451 to 1,497 | 0.63 to 0.64 | 2.6 |
| One field of 10,000 records, in a loop | 24 to 26 | 54 to 55 | 37 to 38 | 1.3 to 1.4 | 0.45 to 0.47 | 19 |
| The same with `SumF` | 1.9 to 2.4 | | | 1.3 to 1.4 | 0.04 | 1.5 to 1.8 |

Before the [change of the instructions](#the-change-of-the-instructions), calls took 6.3 to 9.1 times as long as Rust. These programs are
written by hand. What the compiler makes from source is still slower. A warm tap asks the system for no memory.
With these instructions, 1,300,000 random programs gave the same answer in Rust and in the model.

## 2. Live swap

Two versions of one module, written by hand, and a pretend network. The rules are in [live.md](live.md), where a proof corrected
seven of the first ones.

- [x] Tasks that pause and go on
- [x] A number for every call, and scopes
- [x] The notes that `undo` and bugs use
- [x] Swapping between events
- [x] The rules proved in the model, for every order of steps
- [x] The proof for all instructions, without memory cleanup: what passes the check can't go wrong in the model
- [x] The engine gives the same trace as the model for all 2,160 orders
- [x] The two joined: [what the engine needs](events.md#the-calls) from the interpreter
- [x] Sources with inputs, such as `seats(bus)`, in the rules and the engine

**Done when** this gives the right result in every order: start a refresh, swap the code, move the rows, switch
accounts, open the first account again, deliver the old answer. The old answer is dropped, no state of one account
shows up in the other, and the old code is gone from memory.

## 3. Reading source

- [x] Words, line breaks and text with values in it
- [x] The tree for everything in the [spec](spec.md)
- [x] Errors that show the line and go on to find the next one
- [x] `drip fmt`
- [x] `drip guide` with its topics. Every example in it and in the spec has to be readable

**Done when** both [examples](examples) and every piece of code in the spec can be read, formatting twice changes nothing
more, and damaged source never crashes it.

## 4. Types

- [x] Working out types, `T?`, `T!`, kinds of errors, functions for any type
- [x] What may pause or change state, followed through every call
- [x] A warning when a value read before a possible pause is written back to the same field after it. It follows
      expressions, branches, loops, helpers, functions passed in and plugin calls, and other names for the same record
      where that is certain. It costs nothing while running
- [x] `Swipe { remove(c) }` is a behaviour with a block, and `Item { id }` is a record. Reading can't tell them apart, so this
      step does
- [x] Private values
- [x] Fields that only their own file can set
- [x] An error message for each rule in the spec, with a way to fix it
- [x] Two plugins that do the same effect stop the build. The plugin that does it says `answer Http`
- [x] A code for each error, `drip explain`, `--json` and `drip fix`
- [x] Messages that show the way: the shortest chain of calls to a pause, and where an error became a text
- [x] A question to the tool for one place in a file: which type is wanted, which names fit, and whether it may pause
- [x] The same question for types, looks and theme values. Every code of `drip explain` has an example, except a mistake of the compiler

**Done when** both examples pass, using stand-ins for the plugins they need, and every rule in the spec has one
program that builds and one that doesn't.

The warning about old values has tests for both sides. It warns for a pause inside a helper and for one that only happens in
a branch. It stays quiet for a value read again after the pause, another field, an input that can't change, and a copy
that is kept on purpose and not written back.

Then **someone who hasn't seen Drip** gets ten broken programs and only the messages. If they can't fix eight, the messages
come first.

Done: all ten were repaired, with at most four runs of the tool each. In a first round it was seven, and what misled there now says
what to write.

## 5. From source to running

- [x] [The IR](ir.md), and instructions from it
- [x] The built-in functions for numbers, text, lists and maps
- [x] Those that need new instructions: `split`, sorting text, and a `num` or `duration` in a text
- [x] Modules that use each other
- [x] `drip check`, `drip run` and `drip test`
- [x] The checker refuses `1 + fail("x")`, and `v == nil` works for every `T?`, also without `Equal`
- [x] Every example in the docs is checked by the tests, and run when it uses no screens. `drip docs`
- [x] Ten [small tasks](../trials/tasks/tasks.md) for an agent that has only the guide and the tool. Eight have to pass.
  Tried on 24 December 2026, each by an agent of its own, on a machine without this repository: all ten passed, each at its first run after the change
- [x] What these ten missed: a trial of a release without a key, a test that begins with what an older release saved, what the screen showed when
      a `check` fails, and in the guide [what a failed call did](guide/errors.md#did-the-call-do-anything)
- [x] A failed `check` shows its line and the value of each side. Each side is worked out once, and private values stay hidden
- [x] A bug such as a place outside a list shows its line, and the lines of the functions on the way there. For a release,
      [`drip bug`](release.md#the-line-of-a-bug) reads them from a file that stays with the developer
- [x] [The attendance example](examples/attendance.drip) with an `enum` for where a student stands, so that "safe" and "has to attend" can't both be true

**Done when** the three tests in [attendance.drip](examples/attendance.drip) pass, a file of 1,000 lines is ready to run
in less than 100 ms after a change, and the proof has no gaps left open.

## 6. State and events

- [x] What this adds to a module, and the work of the interpreter and the engine: [events.md](events.md)
- [x] `state` and `on`. `state code = "" for otp` starts again when `otp` is another one, and keeps what was typed when anything
      else is drawn again
- [x] Effects, `else`, `else undo`, `together`, `single fn`
- [x] [`source`](sources.md) with merging, `fresh for`, `keep for` and trying again after a failure
- [x] `scope`
- [x] Closing a scope starts cleanup at once. The most memory at a time over 20 changes of the account went from 30.5 MB to 3.1 MB
- [ ] Memory of its own, or a limit, for each scope: built, measured and left out, because it made every tap slower for a rare fault.
      [The numbers, and what would bring it back](later.md#a-memory-limit-for-each-scope)
- [x] The [files of `saved`](saved.md), written once for each event. They carry a version, so that a later release can change them
- [x] `saved` itself
- [x] Which fetched answers go first when the limit is near
- [x] [Places for a `saved`](saved.md#where-a-value-is-kept): `.cache` and `.device`. A source that is
      [not sure](saved.md#not-sure-after-a-crash) after a crash, and nothing written for a change that was taken back
- [x] A saved value that doesn't fit its type counts as never saved, and its bytes stay until the script sets it
- [x] A saved name that is gone, or has moved to another file, stops `drip release` and shows what would be lost

**Done when** the test in [signin.drip](examples/signin.drip) passes, every line under
[Getting old](spec.md#getting-old) has a test that moves the clock, a late answer for the search "app" never replaces the
results for "apple", and stopping the program at any point while
saving leaves either all of an event's changes or none.

## 7. Screens, without a phone

- [x] What a screen becomes in a module, and how the engine finds what to run again: [views.md](views.md)
- [x] `screen`, `view`, `list`, `go`, `back`, and tests that open a screen, tap and read it
- [x] `page`, and fetching what the open screens show
- [x] `ask`
- [x] `saved` in a [screen or a view](views.md#saved-in-a-view), and `state` in a view with a type to fill in
- [x] What else was missing: `saved` in a view with a type to fill in, and `saved .. for`
- [x] Layout, and rows made only near what can be seen
- [x] Looks and themes as tables, so that another theme runs no script
- [x] [Behaviours](views.md#behaviours), and `on` in a view
- [x] Motion when a part comes and goes
- [x] What of [the proposal for motion](later.md#motion) is in version 1. How it's written is in [views.md](views.md#motion). By the numbers there:
  - 1, coming, going and changing: yes, with a time. A row that moves does it by itself, also to another place in its list. The language has no way
    to write a curve or a spring for it, though the bytes have both. What a finger lets go of moves by a spring
  - 2, several steps: yes, as `steps`. Rows one after another have no word of their own. Each row can wait in its first steps
  - 3, a finger or scrolling: yes, with `follow`, places to rest, a pager, a sheet and pull to refresh
  - 4, a function of one's own: yes, as `over`
  - 5, a part that two screens share: not in version 1
  - 6, shapes that change: with `canvas`, in [step 12](#12-open-for-plugins)
  - 7, views of plugins: they move by themselves, as any native view
- [x] [Texts of different sizes](layout.md) in a row on one line of writing
- [x] `measure`, `present` and `deliver`, and the renderer for tests
- [x] `drip show`, a screen as text, at the end of a test. A test already says what is answered and what is tapped, so there is no
      second way to say that. Without a test it's what `main` opens, and there an effect waits for ever, as it's the only answer that
      nobody has to make up. The ten tasks had screens already when they were [tried](#5-from-source-to-running)
- [x] A failed test of a screen shows its texts, each with the line behind it, and the one that is most like what was looked for
- [x] It also shows the order of the effects, and why a late answer was [used or dropped](ir.md)
- [x] The kit in Drip: switch, sheet, tabs and the others
- [x] [Headers that stay in a list, and pull to refresh](views.md#lists-and-pages)
- [x] [Texts in several languages](languages.md): `tr`, the files, `show` for numbers and dates, `Language.use`
- [x] `wide`, in looks and in views
- [x] Blocks for taps, in the library: [`exclusive`](views.md#a-view-is-a-kind-of-scope-and-a-start) first, so that "Sign in" and "Send a new code" can't run together. It lets go
      after success, failure and cancelling. `latest`, `debounce` and `throttle` when an app needs them

**Done when** a test can open the attendance screen, tap and read what it shows, one changed course sends changes for its row
only, and a new theme runs no script.

## 8. Speed

- [x] The improvements from the [design](design.md#from-source-to-instructions), one at a time. Three of them [would gain less than 10%](speed.md#what-isnt-built-and-why)
- [x] Work on columns and [256 numbers at a time](speed.md#many-rows-at-a-time). Sorting takes at most 1.3 times as long as compiled Rust, sums and counts 1.6 to
      1.7 times, two conditions 3 times and the largest number 4.8 times
- [x] [Keeping the answers](views.md#answers-that-a-view-keeps) of pure work in a view: a new name for a course doesn't add up all classes again
- [x] [The profiler](design.md#the-profiler): time for each line of a script, and for a tap which views were drawn again, layout time and
      memory made
- [x] It also says [why a source was fetched](design.md#the-profiler)

**Done when** work on columns takes at most 1.5 times as long as compiled Rust, and every test passes with the improvements
off and on. A joined instruction is proved equal to the steps it replaces. An improvement that gains less than 10% in a
real script is taken out again.

## 9. Android

- [x] [The renderer](../android/README.md): every part and every event of [screen.md](screen.md), with a demo in place of the engine
- [x] The thin library that joins it to the engine: 1,149 kB for ARM phones with the interpreter, saved values and all else that runs an app.
      `drip build` makes its module, and both examples of the docs are used by tests on the emulator. There, half of the taps are shown
      within 0.8 ms
- [x] [The whole screen again](screen.md#a-renderer-that-starts-anew) for a renderer that starts anew, and
      [a page for errors](../android/README.md#when-the-engine-cant-go-on) in place of closing the app
- [x] What a screen reader needs from the parts. Trying it with TalkBack itself comes with the first real screen
- [x] Every part of the kit on the emulator, light and dark, with large letters and from right to left, and what a screen reader finds there
- [x] [The phone's language](screen.md#the-phones-language) and its time zone
- [x] [Links in a text](screen.md#links-in-a-text), a colour behind a piece, and [another way than a swipe](screen.md#another-way-than-a-swipe)
- [x] Bytes for where a tap was, for the end of a motion, and for [a screen that follows the back gesture](screen.md#the-back-gesture)
- [x] [What moves without the engine](screen.md#what-moves-without-the-engine): tracks, moving and turning, places to rest, `pager`, a sheet that a finger pulls, and a drag that a script names
- [x] [Zoom](screen.md#zoom), and the rest of what was missing in screen.md
- [x] Late events for a node whose number was used again are dropped
- [x] Flings on a real graphics chip: [3 of 1,112 frames were late](speed.md#real-devices) on a fast phone, 7 of 1,410 on one from 2020 and 6 of 2,160 on a tablet
- [ ] The same on a phone with 2 or 3 GB of memory, and at 120 Hz
- [x] [An edit shows on the emulator](live.md#an-edit-on-the-phone) with its state kept

**Done when** the attendance screen works on the emulator with TalkBack, an edit shows in less than a second, and the
library for ARM phones is about 1.5 MB. That is a guide and no limit (the owner, 24 December 2026): it's 1.53 MB with the whole screen. The size
is measured from the first build on, so that a jump is seen.

## 10. Plugins and updates

- [x] `app.drip` picks who answers an effect
- [x] [The interface for native halves](native.md), and native views
- [x] [Words](events.md#what-the-language-becomes) and [behaviours](views.md#behaviours) from plugins
- [x] [Design systems from plugins](pages.md)
- [x] [Many backends for one feature](later.md#one-feature-many-backends): effects that nobody waits for, answers in Drip, a default answer
- [x] `log` and `span` on the console of `drip`. `timeout` in the library. `Language.fill`
- [x] [The effects `Log` and `Bugs`](native.md#the-log-and-bugs)
- [x] [What a user did](replay.md), written down on the phone without anything private, and `drip replay`
- [x] [The engine without a screen](native.md#an-engine-without-a-screen), for a job
- [x] [Jobs at a moment](phone.md#jobs-at-a-moment), and [stand-ins for tests](spec.md#a-stand-in-for-tests) from a plugin
- [x] [Notifications](phone.md#notifications), and [events that wake the app](native.md#a-plugin-that-wakes-the-app)
- [x] [Links to a place in the app](phone.md#links), from the web and from a notification
- [x] [Downloads](phone.md#downloads) that go on while the app is closed
- [x] [Functions made from a type](spec.md#functions-made-from-a-type), and `drip expand`
- [x] [`json`](open.md#the-plugin-json), the first plugin that uses them
- [x] [Calls with a dot](spec.md#calls-with-a-dot), and `if` in a case of a `match`
- [x] The four rules for [work that nobody waits for](open.md#work-that-nobody-waits-for), each with a test
- [x] [Things that have to be closed](events.md#what-is-open): `Camera.open() { camera => }` closes once, also after a failure, a `return`
      or cancelling, and `camera` can't leave the block
- [x] Three [examples](native.md#examples) outside the engine: `http_android`, `html` and `share`. Pictures through a plugin
- [x] The list of what an app build can do, `has` and `needs`, for effects. Parts and `needs` on a screen come with the screens
- [x] `plugin.drip`, and the comparison with the finished `AndroidManifest.xml`
- [x] [Asking the user](design.md#asking-the-user) for permissions, with a screen that the app or a plugin can bring
- [x] `drip release`, which decides between over the air and the store
- [x] [Signed releases](release.md) that go back by themselves, on the phone's side and the computer's
- [x] Two tries before a release counts as bad, going back after crashes, and a [second key](release.md#the-two-keys) for the day
      when the first one is lost
- [x] The start of the engine calls `hold`, `shown`, `let_go` and `went_well` in the [right order](release.md#what-the-start-of-the-engine-calls)
- [x] [WebSocket notifications](server.md#live-checks) for updates and notices, with polling as an option
- [x] [Looking for updates](release.md#the-download) from native code, so that a broken script can't stop the repair
- [x] The build compares the [list of an app build](release.md#whether-the-list-of-an-app-build-is-true) with its native code
- [x] The [download](release.md#the-download) without the network, and `drip release` as a command
- [x] The requests of the download, in the app's native code

**Done when**
- a plugin in another repository adds an effect, a word, a behaviour and a part, without a change to the engine
- `http_android` can be swapped for another one without a change to the app's scripts
- one release runs on an app build with a new native plugin and on one without it, and each gets the version that fits
- a release that uses something without `else` doesn't build, and one made for the wrong build is refused by the phone
- a bad release goes back by itself
- using the camera without its permission doesn't build, and the message shows the line to add
- `drip release` picks the right way for a change in Drip code, in a native half and in a permission
- an update with a new permission is refused by the build and by the phone

## 11. A real screen

**Put off by the owner.** After step 10 comes step 12, then [what was kept for later](later.md#the-order), and this step when the owner asks for it.

VIT-AP Mate's attendance: sign in, fetch, read the page, work out the numbers, save, draw. Written in Drip and
compared with the one on Perigee.

**Done when** the app's saved test pages give the same answers, and there is a table with start time, time of a tap, memory,
size and lines of code. **That table decides which of the two goes on.**

## 12. Open for plugins

What is decided in [open.md](open.md) for after version 1, in this order:

- [x] [Layouts](open.md#layouts), with `column`, `row`, `stack` and `grid` written as plugins in a test
- [ ] [Shaders](later.md#shaders) with more for the `canvas`, in [the order of later](later.md#next), and the rest of the [kernels](open.md#kernels) when a screen needs it
- [x] Other stores behind `saved`, with [tests that every store has to pass](saved.md#another-store)
- [x] [`Table` as a plugin](tables.md)
- [x] `derive`, for [names that a plugin adds](open.md#names-that-a-plugin-adds) to a file: links, forms and sample data
- [x] [Warnings from plugins](open.md#warnings-from-plugins)

**Done when** a plugin in another repository brings a layout, a table and a shader without a change to the engine, and each of them goes wrong on purpose in a test
while the app goes on.

## Decisions still needed

| Question | Before step | Proposal |
|---|---|---|
| Lists and maps as values. This is new since the first draft | 1 | Yes. A change to a list can't surprise code elsewhere, and `==` works on them |
| Only a type's own file can set its fields. Also new | 4 | Yes |
| `text.len` counts Unicode characters, not what a reader sees. That avoids a large table in the phone's library | 5 | Yes |
| `if course != nil { course.name }`: after a test, the compiler knows that it's there | 4 | Yes for a `let` and an input. Not for a field or a state, because something else may change it. `if let` is there for those |
| When does a second call of a `single fn` join the first? Records are the same only when they are the same record, and one can change during a pause | 4 | Only without inputs, or when all of them are plain values such as `int`, `text` and ids. With anything else it waits its turn and then runs. Never across a scope |
| The order in which things happen | 4 | Written down in the spec: from left to right, each input once, `&&` `\|\|` `??` stop early, `sort` keeps the order of equal ones, a `for` goes over the list as it was at the start. Every improvement has to keep it |
| More for `match`: `.Safe(n) if n >= 5`, `.Page(0)` and `if let .AtRisk(n) = standing` | 5 | Yes to all three, and all three are built. A case with an `if` doesn't count as covered |
| Inputs that have to be named, for ones that are easily swapped | 4 | Try it: two neighbours of the same type get a warning when they aren't named |
| What the guide couldn't say, because the spec doesn't: the inputs of `toggle` and `select`, how an app picks its first theme | 7 | |
| Reading JSON, and splitting a text | 5 | Splitting is built in. JSON is a plugin that fills a record type that the script names |
| Whether `Http.get` takes a path or a whole address | 10 | A whole address, checked against `needs` |
| Whether another file can make a record of a type | 4 | Yes, but only its own file can change one |
| Whether what a source fetches with may change state | 6 | Yes, because signing in again does. It counts as an event of its own |
| Whether `.field` for a small function works beyond `sum` | 4 | Yes, wherever a function with one input is wanted |
| The nine [questions about live swap](live.md#questions-for-the-owner) | 2 | Each has one there |
| The name | A public release | Drip until then |
| One [change of the instructions](#the-change-of-the-instructions), with everything that the interpreter and the compiler miss | 6 | Together in one go, once both are merged. Each change needs a measured gain or makes something simpler |
| The oldest Android | 9 | Android 8 (API 26). Shadows need Android 9 and blur Android 12. Older ones leave these out |
| `input(bind: name)` as a short form of `input(value: name) { new => name = new }`, open to any view through `Binding<T>`. It would write only during events, and only to what the caller may change | 7 | Try it on `input` and `toggle`, with a view from a plugin |
| Renaming a `saved`, or moving it to another file, loses what people saved, because the name is the key | 6 | `drip release` stops, and a line in `release/gone` says that it can go. [A new `saved` that starts with the old one](saved.md#a-new-name) takes its value along. Never a guess |
| A map or list can't hold `T?`, because `T??` doesn't exist | 4 | Yes. An `enum` or a record says what is missing |
| `?` for a part that isn't written yet, as in `go(CourseDetail(?))` | 4 | No new sign. Ask the tool for that place instead, and see if that is enough |
| How a fetched record says that a field was left out | 6 | It doesn't. A field with a default that [no `Course { .. }` of the fetch gives](sources.md#fields-that-the-answer-leaves-out) belongs to the app |
| Should a function say which sources it makes old, instead of calling `expire()`? | 6 | Try `expire()` first |
| How much an app may save, and what happens when the phone is full | 6 | 1 MB for a value and 32 MB together, because all of it is in memory. When the phone is full, fetched answers go first, and the app hears of it |
| Two scopes of the same kind open at once | 6 | Not in version 1 |

## The change of the instructions

Version 2 of [the module](module.md), with everything that the interpreter and the compiler missed, in one go. The exact rules
are in [drip-code](../crates/drip-code/src/lib.rs).

- [x] Calls whose frames lie on each other, several results, lending and taking lists, and where a bug was
- [x] Lists: one field of an item, a loop in one step, sums, inserting and joining. A limit on copying
- [x] Text and numbers: a `num` as text, comparing, splitting and cutting
- [x] The compiler uses `FindT` and `CutT`, and jumps straight to a `Ret`, which makes `if n < 2 { return n }` faster
- [x] Random programs from source with the new functions for text

What waits:
- **Changing a list inside a record or a list in place.** Not now: `drip check` warns about a loop that needs it. [The rule and the
  numbers](later.md#changing-a-list-in-place) are in the backlog.
- **Calling a function by its number.** Asking which one it is works. First measure what it costs.
