# After version 1

These were in the first draft of the language. Each is useful, but none is needed to show that the idea works. The
words they need (such as `cached`) aren't in version 1. They mean something only in their place, so adding them
later breaks no code.

| Feature | Example | Waits for |
|---|---|---|
| Tools: "may pause" next to each call | Shown in the editor, as a hint. [`drip lsp`](editor.md) says it for the name under the cursor | Someone who misses it |
| Named places and custom stores behind `saved` | `place offline { in: .device  folder: "offline"  limit: 20 MB }`, `place synced with cloud_store(..)`, `Saved.size(offline)`, `Saved.clear(offline)` | An app or plugin that needs per-place budgets or a custom store. Step 1 (`.device` / `.cache` on sources, scopes and `app.drip`) is built; see [Named places and custom stores](#named-places-and-custom-stores) |
| iPhone | A renderer for UIKit, with the same three calls | The owner, see the [backlog](#backlog) |
| The web, desktop | [Other screens](#other-screens) | The same |
| Build targets | [`--target`](#targets) | See [next](#next) |
| More for tablets, foldables and a mouse | [Other screens](#other-screens) | An app that needs it |
| The lock screen, and [more for widgets](widgets.md#why-like-this) | Widgets on the home screen are there | An app that needs it |
| Sending a user's screen, with their consent | The change blocks, without private values | Tracing |
| A scroll bar for a `scroll` or `list` that asks for one | A field of its look | An app that wants one. Now there is none |
| Relative time in words (`ago(when)`) | `"5 minutes ago"` | A plugin, because it needs translations ([languages](languages.md#later-or-in-a-plugin)) |
| A message when a kept function outlives its view | A function made in a view and kept in a file's `state` stops at its first pause once that view is gone, and nothing says so. Made in a `fn` outside the view, it runs to its end | An app that trips over it |
| Passing or storing a `Source<T>` as a value | `fn show_status(s: Source<T>)` | A local `let s = seats(bus)` works; dynamic source values wait for an app that needs them |

## The order

The owner wants these after steps 5 to 10 and 12 of the [plan](plan.md), before a real screen of an app. What helps most apps comes first, and what
needs something else comes after it:

1. **Tools:** the [language server](editor.md) and [replaying what a user did](replay.md). Both are there, and help with everything that is written after them.
2. **Plugins that most apps need:** notifications, links to a place in the app, jobs at a moment, downloads in the background. [All four are there](phone.md)
3. **[Workers](workers.md), [sources that stay connected](sources.md#sources-that-stay-connected) and [calls that have to arrive](arrive.md).** All are there.

The short forms `?.`, `area(w:)` and `let { attended, total } = course` [are there](spec.md#nothing-and-errors). Another one makes the language bigger for
everybody, so it has to show first what it saves in real code.

### A failure as nothing

Three ideas for turning `T!` into `T?`. None is in the language.

| Possible spelling | What gets lost |
|---|---|
| `let day = input.date() else nil` | The kind and message disappear at this call. The fallback is visible, but it treats every kind alike. |
| `let day = input.date() else err { nil }` | The block could inspect or log the error. A bare `nil` can look like it leaves the function, as today's [handlers](spec.md#nothing-and-errors) must. |
| `let day = optional { input.date() }` | A block can cover several calls. The reader may miss which ones can fail and which changes have already happened. |

Prefer `else nil` for one call because the loss is visible beside it. A successful `nil` and a failure would look alike for `T?!`.
Never infer that a write had no effect from a missing answer.

## Next

The owner took the first three out of the backlog on 25 December 2026, and 4 to 11 later on that day. They come after [the order](#the-order) above, and
each begins with a design.

| | What | Begins with |
|---|---|---|
| 1 | Updates from a script, with a weight and a note for each release | [It's there](release.md#updates-from-a-script) |
| 2 | [Compiled modules](#compiled-modules) | Left out on 26 December 2026: the interpreter is fast enough |
| 3 | [Build targets](#targets) | [arm64, arm32 and x86 are there](spec.md#targets). The name of iOS is kept free |
| 4 | Short forms: `?.`, short names for inputs, taking a record apart | [They're there](spec.md#nothing-and-errors), and become what the longer form makes |
| 5 | Looking into the network, screens and themes, in the developer's tools | [It's there](look.md) |
| 6 | [Shaders](#shaders) | [It's there](views.md#shaders): pure Drip functions compiled to AGSL for box fills and `canvas` figures, with `else:` fallback, symbolic theme colours, tracks, and zero cost for apps without shaders |
| 7 | [A release manager](#a-release-manager) | [Its server](server.md) takes releases, [for some phones and at a set time](server.md#which-phones-and-when), and has [a dashboard](server.md#the-dashboard). [Counts and memory](guide/counts.md) and [switches](switches.md) work on the phone, in the dashboard and with `drip counts` and `drip switch`. Automatic stops are a proposal |
| 8 | `undo` for single changes: `+=` and `-=` note what they added, not only the old value | [It's there](live.md#what-a-note-holds). Two quick likes from 10, of which one fails, make 11 in any order of the answers |
| 9 | Records that are values | [They're there](spec.md#records-that-are-values). A list doesn't hold them directly, because [reading would get slower](speed.md#lists-that-hold-values-directly) |
| 10 | [Search for bad timing](#ideas-to-pick-from), `drip sim` | [It's there](sim.md) |
| 11 | [Checks of the screen](#ideas-to-pick-from), `drip check --ui` | [They're there](checks.md), without "what moved since the last time" |
| 12 | The memory limit as a setting in `app.drip`, and a soft one before it | [They're there](settings.md#memory-in-order). [Counts](guide/counts.md) shows warnings, stops and peak bands |
| 13 | More for the `canvas`, together with 6 | [It's there](views.md#labels-gradients-and-dashes): `labels` following canvas size and letter scale, linear/radial/arc gradients, dashes on figures and `box` borders, tried on a line chart, gauge and timeline |
| 14 | `bytes`, for pictures, files and protocols | In the [backlog](#bytes) since 26 December 2026, until an app or a plugin needs it |
| 15 | One place for the plugins that come with Drip | [It's there](plugins.md): all shipped plugins live in `plugins/`, embedded in `drip`, with `drip plugin`, `add`, `status` and `sync`, `drip.plugins`, `drip new` integration and sample-parity checks |
| 16 | More of these plugins | The clipboard, touch feedback, opening other apps, [choosing photos and files](phone.md#choosing-files), network and battery, [screen lock](phone.md#screen-lock), [web sockets](sockets.md), [file uploads](uploads.md) [the camera with its codes](camera.md), [short sounds](sound.md#short-cues-built), [longer ones](sound.md#one-player) and [sensors](sensors.md) work. Widgets come last, with a design of their own |
| 17 | Values from the environment while building, with a type | [They're there](settings.md#environment-at-build-time) |
| 18 | More limits as settings, and settings of a plugin | [They're there](settings.md), with `drip settings` for the list. What keeps users safe is never a setting |
| 19 | [Motion between screens](#motion) | Keyed `for`, `shared: key` (same-screen and between screens, with the back gesture), `on scroll.past`, [springs](views.md#springs), [whole-screen transitions](views.md#screens-coming-and-going), [numbers that count](views.md#numbers-that-count) and a pager that shows its neighbours (`peek`) are there. Tried on one app with the rest, with frame times |
| 20 | [A warning when a script holds up the screen](slow.md), while developing | [It's there](slow.md): thread CPU timing excluding GC, cheap sampling, phone log, `tools/android-edit`, `drip profile` and [the guide](guide/slow.md). Nothing in a release |
| 21 | [Cheaper copies for workers](#cheaper-copies-for-workers) | [It's there](#cheaper-copies-for-workers): column and text blocks instead of a `Value` tree, with no `unsafe` and nothing changed in the language. Step 3 wasn't needed |
| 22 | [`always`, `wait(until:)` and the plugin `flow`](#always-and-flow) | What an app needs to write its own limits, locks and retries in Drip. **Built** |
| 23 | [`drip new` and a nicer command line](#drip-new-and-a-nicer-command-line) | [They're there](first-app.md). Only `drip`, nothing in the language |
| 24 | [Files in folders](spec.md#files) | It's there. `use otp` finds `login/otp.drip` anywhere in the app |
| 25 | [Scroll to a part from a script](views.md#scrolling-to-a-part) | It's there: `mark: key` and `where.show(key, at: .Center)` work on `list` (including unbuilt rows with unknown heights) and `scroll`, sideways and nested |
| 26 | [What a finger feels](#what-a-finger-feels) | The plugin `feel` is there: `Feel.select()`, `Feel.confirm()` and `Feel.reject()`. The phone's settings decide whether anything is felt. A pager or a drag can tick when it snaps |
| 27 | [The order of the fields for "Next" and Tab](field-order.md) | It's there, without a word in the language: "Next" goes from field to field, and Tab also to what can be tapped |
| 28 | [The display size of the whole app, set in Drip](settings.md#display-size) | It's there: `display width 412` / `display limit 15%` in `app.drip` and `Display.use(.Medium)` at runtime; letter size stays, tablets keep their own size, plugin views scale |

The owner added 12 to 22 on 26 December 2026. The order from here on: the rest of 7, the first app on the server, 20, 21, 22, 6 with 13, 19, 15, 16.
All of these come before the backlog.

### Compiled modules

**Not planned any more**, since 26 December 2026. The interpreter [runs everything](spec.md#how-it-runs). What was thought through stays here, for an app that needs more.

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

## Backlog

**Nobody works on these until the owner brings them back** (decided on 24 December 2026). Android stays the only renderer. What is decided about
them stays as it is, and nothing before them waits for them or gets another shape because of them.

- **The web**, with all that is decided [about it](#the-web). A desktop version would be the web version in a window, so it waits too.
- **iPhone.** It can't be built or tried on the machines that build Drip now, so the owner also has to decide where.
- **Checking a function at its first call too.** It would take about 8 of the 16 ms from a start of Mate on a cloud machine. But then a broken update
  fails while somebody uses it, and not before anyone sees it. It would need a whole check once, when an update arrives.
- **[Changing a list in place](#changing-a-list-in-place)** when it's in a state or a record.
- **[A memory limit for each scope](#a-memory-limit-for-each-scope)**, and memory of its own for each. Tried and left out on 25 December 2026.
- **[More proofs](#more-proofs).** The owner put them here on 26 December 2026.
- **[`bytes`](#bytes)**, a type for pictures, files and protocols. The owner put it here on 26 December 2026.

### More for the bridge

From two looks at [NativeScript](https://docs.nativescript.org), which has a bridge as well, and from the first app. The owner hasn't decided about them. They
stand in the order in which they would help most.

- **Libraries that aren't a part of Android.** A plugin could bring a `.jar` or `.aar`, and `drip android` write its types, as
  [`ns typings`](https://docs.nativescript.org/guide/native-code/generate-typings) does. Then scripts could use a library in the APK over the air. Each library needs the owner's yes.
- **What the bridge keeps**, shown to the developer: the names, their classes, and which view or event has them. NativeScript [counts them by their class](https://docs.nativescript.org/guide/object-lifetime).
- **`X-Requested-With`.** A web view sends the name of the app with each page, and some servers refuse it. Only Google's library `androidx.webkit` can turn that
  off, so an app that needs it brings a small plugin with that library.

What it does and we don't want:

| NativeScript | Here |
|---|---|
| Scripts hold Android's objects, so two garbage collectors have to agree. Something can stay for ever, or be gone while a script still has it | A script has only names, and what a view or a call keeps goes with it |
| Of several functions with one name it takes [the one that fits best](https://docs.nativescript.org/guide/android-marshalling) | The name has the types, so it's always the same one |
| Scripts run on the main thread | They have a thread of their own, and only the steps run there |
| Without a list, [everything of Android](https://docs.nativescript.org/guide/metadata) is allowed | Only what the files need |

### What the port of Mate still lacks

Sent by the port on 2026-12-31, checked against `754d769e`. (r) was seen again that day, the others are from earlier versions, so each begins with a small
file that shows it. The owner's order: the [updates](updates.md) are finished first, then every point is checked and planned, and only then built. New words in
the language need the owner's yes.

**First, mistakes of ours**

1. A `list` with high rows jumps when it's drawn again while somebody scrolls up in it.
2. `Clock.now()` goes on from the old time when the phone's clock is set while the app is open.
3. A `time` is shown with 24 hours in a `job` and at `App.active`, on a phone that writes PM. `82f03015` may have repaired it.
4. `drip build` and `drip test` of the whole app panicked for a look with an `if` around `drag.y` ("no entry found for key"). A small one gives E100 (r).
5. W03 says that `look text.tab` is unused beside `look Bar.tab`, but not why (r).
6. `drip release` takes `android.permission.POST_NOTIFICATIONS` of `notices_android` for a class that `os` calls, so it has to be in `allow`.

**Then notices, before Mate's next APK, because they are native code**

7. A bar that fills, a time that counts down, a chip in the status bar, a word next to the app's name, an end by itself, and staying when it's wiped.
8. A button that opens the app or one of its pages.
9. A loudness for "on the lock screen, but without a sound".
10. After an update or a restart of the phone they are gone, and the same `news` stays away as if the user had wiped it.

**What is missing**

11. Receiving a file or a text from Android's Share menu. Native too.
12. Which row of a scroll or a list is at the top.
13. `where.show(key, at: .Center)` that leaves out a bar lying over the scroll.
14. Reading `source.updated` or `.loading` while drawing without a fetch.
15. How wide a text is, and how many lines it takes.
16. `zoom`: hearing how large it is, and setting it.
17. A base64 picture as an `Image` without a plugin.
18. A word for what stays above a `shared` flight, which lies on top about 0.2 s longer than it seems to move.
19. `slip(..)` that stays where the finger leaves it.
20. The distances of `popover` and `above(beside: true)`: always 8 from the edge and 4 from the part.
21. A `Replay` record as a file to share. As text a phone copies less than 1 MB of its 2 MB.
22. A logarithm for a `num` (r).

**What is awkward**

23. `press("..")` in a test takes a text with `opacity: 0` (r), and one with `says(.None)`.
24. `answer(..)` works only directly in a `test`, not in a function that several tests call.
25. What `Jobs.plan` planned in `earlier { }` is gone after it.
26. `Clock.move` over years with an `on every(10s)` stops after a million waits (r).
27. `answer Bugs { .. }` in a file of the app is E083, though the guide reads as if it could stand anywhere (r).
28. `"".slice(0, 1)` stops the event, and `drip check` says nothing (r). Something that takes less when there is less would help.
29. The shade of `above` and what lies in it fade together, so a sheet can be seen through on its way out.
30. `gap` of a `pager` makes each page smaller on both sides, also without `peek`.
31. In a `scroll` that goes across, `arranged` is asked with `room` nil first, and an answer as wide as the phone counts.
32. A part placed beyond the size of its `arranged` makes the page around it higher.
33. `on where.past(place)` says nothing when the scroll is already past a place that moved.
34. `where.follow(..)` with a `scrolled()` that no `scroll` uses acts as if the page weren't at 0.
35. What an `on open` waits for ends without a word when its view goes away.
36. `drip check` doesn't see a native view outside the plugin with its Kotlin. Only the APK build fails.
37. A plugin that reads what `downloads` has loaded needs the inner classes of `downloads_android`.

**Sent later on 31 December, seen on `88adffb1`**

38. A mistake of ours: `sized(height: .fill)` grows with what is inside, though its size must come from outside. When the parts inside are higher together
    than the `height` it gave them, it gets higher and tells them the new one, and what stands below it leaves the screen. Only a phone shows it (Android 14),
    and `drip test` passes. In this one "foot" is gone from the first frame on:

    ```
    pub view Page() {
      column(width: .fill, height: .fill) {
        stack(width: .fill, height: .fill, clip: true) {
          sized(width: .fill, height: .fill) { wide, high =>
            box(width: 40, height: high, fill: .primary) { }
            column { space(100)  text("{round(high)}") }
          }
        }
        box(width: .fill, height: 60) { text("foot") }
      }
    }
    ```

    With one `stack(width: .fill, height: .fill)` inside the `sized` the part below still sinks a little each time a slide fades into the next.
39. A `pager` turns with any throw over Android's smallest speed, 50 units a second, where Compose wants 400. So a pull of 40 units in half a second turns
    the page. 400 as the usual, or a way to set it.

### Older Androids

Found on 30 December 2026, when every test ran on the emulators of Android 8 and 11. All of these fail on `d9c1a333` too, so none came
with the last work on screens. Only the message of each test is known, not its cause. On Android 11 five more tests of sound and one of updates fail in a
whole run and pass alone.

| What | Android | Test |
|---|---|---|
| **A page of a site:** a form that goes to another site, a page that isn't there, and the whole screen | 8 | `site:`, three tests |
| **Downloads** that go through a redirect or end at a sign-in page | 8 | `loads:`, two tests |
| **The network:** a change to mobile data isn't seen, and `unlock` gets no answer | 8 | `nets:`, three tests |
| **The display size** isn't followed while the app is open | 11 | `display_size, narrow, large` |
| **Sound:** its notification isn't marked as one of a running service in time | 11 | `audio has buttons in a notification` |
| **Classes that an app fills in** never answer | 8, 11 | `fills:` |
| **Location:** the listener isn't let go in time on 11. On 8 the test can't give itself the permission | 8, 11 | `place_android respects permission` |
| **`os`** takes 26 to 34 ms for 50 settings, and one method that the test asks for isn't in Android 8 | 8 | `browse:`, two tests |
| **The end of a page** moves by 16 pixels in about half of the runs | 8, 11 | `slips: the end of a page` |
| Probably only the test: the picture it makes, a permission or a thread it needs, the sensors of the emulator, or one more line that it reads | 8, 11 | `pick_android previews`, `small: clipboard`, `sounds plays a loaded cue`, `leans: parts glide`, `sensors_android reads`, `broken:` |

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

### Bytes

A type that never changes, as `text` does. Reading and cutting it, working on single bits, hex and base64. Hashes and unpacking are effects of a plugin on Android's own code, and **nobody writes cryptography in Drip**.

It changes the language, the engine and the model together, so it's built alone. **What there is instead:** a plugin works on bytes in its native code.

**Taken up again when** an app or a plugin has to read a binary format in Drip.

### A memory limit for each scope

Then one account that takes too much would meet its own limit, and the rest of the app would always have room. Three ways, the first of which is there:

| | What it does | Result |
|---|---|---|
| **Cleanup when a scope closes** | What an account had is freed in small pieces, right after it's closed | [It's there](design.md#memory). The most memory at a time over 20 changes of the account went from 30.5 MB to 3.1 MB |
| A count and a limit for each scope | One heap as today. The app keeps a reserve that no account can take | Built and tested, **left out**. A tap took 9% longer, sorting 10%, and a call into another scope 53%, with about 1,500 more lines in the part where a mistake is worst |
| Memory of its own for each scope | Closing an account frees all of it at once | Only designed. What two scopes share has to be copied, or may be gone when it's read. It would touch nearly all `unsafe` code, and could keep an app from saving |

The times are from a cloud machine.

**What there is instead:**

- The app has one limit, 128 MB for all that lasts. The event that goes over it ends with a bug that names its line, and the app goes on.
- **What stays open:** while one account fills nearly all of it, events elsewhere in the app can fail too, until that account is closed or lets go of something.
- `drip profile` shows how much memory each step of a test makes, so one finds it before the users do.
- An app keeps less by fetching pages of a long list, and by closing the scope of an account that isn't used.

**Taken up again when** one of these is seen in a real app: it reaches the limit because of one scope while others need room, or closing a large scope makes a frame late. The
longest piece of cleanup took 0.8 ms with 100,000 records in the account.

**It then has to** cost an app nothing that can be measured in a tap, a sort and a call. So count at cleanup, which visits everything anyway, and not at each new value.

### More proofs

What [the model](../model/README.md#not-proved) could say next, the one with the largest return first. A proof is about the model and not about the Rust code, so random tests of the
same sentence come before each:

| | What it would say | Why |
|---|---|---|
| 1 | What is `private` changes nothing that gets out: no log, replay, plain file or key of a kept answer | A leak can't be taken back after a release. Time and sizes aren't in it |
| 2 | After any order of offers, starts and crashes, a phone runs a release that worked, or the one inside the app. It never takes back one that was undone | A mistake here can't be repaired over the air |
| 3 | Two programs that write the log of the server at once lose nothing | "Only if there is none" is all that a bucket promises |
| 4 | A view that was kept is what working it out again gives, also with `-0.0` | A wrong picture without an error |
| 5 | A saved value is the same after reading it, and a file that was cut anywhere gives the old values or the new ones | What a user wrote |
| 6 | A change that [has to arrive](arrive.md) is sent, refused or not known, and never sent twice by itself | Payments |

### Ideas to pick from

Written down on 25 December 2026. Nothing here is designed or decided, and the names are only examples. 5 and 10 were taken out, and the others keep their numbers.

| | Idea | What it would do |
|---|---|---|
| 1 | **Search for bad timing**, `drip sim` | Runs an app in many random orders: slow answers, answers in another order, fast taps, back, restarts, a clock that jumps, an update in the middle. The app says what always has to be true. A failure is made as small as possible, with a number that brings it back and a file for [`drip replay`](replay.md) |
| 2 | **The last minutes before a bug** | A small buffer on the phone that always has the newest events and answers, without what is `private`. A user who agrees sends it with a report. [Replays](replay.md) keep the beginning of a start today, because one from the middle would need the state too |
| 3 | **Checks of the screen**, `drip check --ui` | Draws each screen light and dark, with letters of 200%, from right to left, on a narrow phone and on a wide one. Finds text that is cut or covered, weak contrast, small places to tap, missing names for a screen reader and translations that are too long. Also says what moved since the last time |
| 4 | **`private` with a destination** | `private(for: SchoolHttp)` may only go to that plugin and the hosts it's allowed to reach. The compiler refuses the rest, so it costs nothing on the phone |
| 6 | **Work without a network, and sync**, as plugins | [Changes wait on the phone](arrive.md) already. Types that merge changes from two phones, and sync between phones that are near each other. On top of `saved`, `Table` and `derive` |
| 7 | **Smaller updates** | Modules named by what is in them, updates that hold only the bytes that differ, and screens that are rarely used and come signed when they're needed |
| 8 | **A map of the app**, `drip graph` | Finds screens that nobody can reach, ways without an end, links that go around a `scope`, and steps of an `enum` that can't happen. Draws the screens, scopes and sources |
| 9 | **Code from a server's description** | A plugin with `made by` reads OpenAPI, GraphQL or SQL and writes the records, errors, `json` and sources. `derive Fake` fills an app with made-up data, to show or test it without an account |

## Rules for these

- **A plugin when it can be one** (the owner, 25 December 2026). What it lacks is added to the public interface, for every plugin. An app without the plugin
  has none of its code. Only what changes the language, the engine or the build stays outside of plugins.
- **Its choices can be set**, each with a default that is right for most apps, so nobody has to set one. What a line of code means is never a setting: the same code does the same
  in every app.
- **Saved values:** the old value stays until the new release has started well, so going back finds it.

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
| 7 | Sending what must not be sent twice | An outing whose reply got lost | [Kinds of errors](spec.md#kinds-of-errors), `single fn`, `saved` | Nothing: [an app writes it](arrive.md#what-must-not-be-sent-twice). [Calls that have to arrive](arrive.md) are the other case, where a repeat is safe |
| 8 | Widgets | The next class on the home screen | Views and looks | Nothing: [`widgets`](widgets.md) |
| 9 | A view as PNG or PDF | Sharing Wrapped, a timetable or grades | Views, themes, the [private values](spec.md#private-values) | PNG works with [`still`](widgets.md#a-view-as-a-picture). PDF is open |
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
8. A part that a widget can't show stops its drawing, and the last picture stays. The widget and the app use the same function for what comes next.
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

## Named places and custom stores

**One idea** covers three later needs that used to sit apart: named places with their own folder and budget, setting a place for a whole scope,
and plugging another `Store` behind `saved`.

### How it looks in `app.drip` and code

A `place` declared in `app.drip` is a named storage bucket — either backed by one of the phone's built-in folders with its own subfolder and
byte cap, or backed by a plugin's [`Store`](saved.md#another-store):

```
// In app.drip: a folder and a cap of its own
place offline { in: .device  folder: "offline"  limit: 20 MB }

// In app.drip: a store brought by a plugin (replaces separate `store Synced with ..`)
place synced with cloud_store(..)
```

Every `saved`, `saved source`, `scope` and `app.drip` default names a place in the same way:

```
// One source or value
saved(in: offline) source map_areas(region: text): [Area] = fetch_area(region)
saved(in: synced) draft = ""

// A whole scope (nearest wins: declaration, innermost scope, outer scope, app.drip)
scope Account(key id: text) {
  saved source in offline        // fetched answers in this scope
  saved in synced                // plain `saved` values in this scope (optional step 2)
}

// Inspecting and clearing a named place from a screen (e.g. "Offline maps: 14 MB — Clear")
let used = Saved.size(offline)
Saved.clear(offline)
```

### Rules

- **Built-ins are just predefined places:** the default (`filesDir`), `.device` (`noBackupFilesDir`), and `.cache` (`cacheDir`). A named
  `place` adds a subfolder under its base (`in: .device` or `in: .cache`), its own byte cap (`limit`, at most `saved`), and its own eviction
  pool (oldest unused answers first, never what is on screen or edited by the user).
- **`Saved.size(p)` and `Saved.clear(p)`** take only a declared `place` (checked at build time). `Saved.clear(offline)` removes fetched
  answers and plain values placed in `offline` without touching anything in `filesDir` or other places; user edits inside a source answer
  still live in `filesDir` and survive.
- **Plugin `Store`s** use the same `place <name> with <plugin_store>(..)` form and keep the same [promises](saved.md#another-store) checked by
  `promises::check`. A store that syncs across phones still belongs above `saved` (`on notes.changed` + `source`), because conflict resolution
  is app logic.
- **Moving a value or source between any two places** (`.cache`, `.device`, `offline`, `synced`) needs no `was` and loses nothing, because the
  place is never part of a key.

### Why step 1 doesn't get in its way

Step 1 (`saved(in: .device) source`, `saved source in .device` inside a `scope` and in `app.drip`) was chosen so step 2 is a pure extension:

1. **Syntax:** every form already takes a place after `in:` or `in`. Step 2 only allows a declared `place` identifier wherever `.device` or
   `.cache` stands today.
2. **Scope clarity:** step 1 writes `saved source in .device` inside `scope { .. }` instead of overloading `scope Foo saved(in: .device)`. That
   keeps `saved in <place>` completely free if step 2 adds a scope-wide place for plain `saved` values.
3. **Precedence:** nearest-wins (`source` -> innermost `scope` -> outer `scope` -> `app.drip` -> `.cache`) works unchanged with named places.
4. **Limits:** step 1 reuses the existing global `saved` / `saved warn at` limits without adding a one-off `saved device` setting that would
   clash with per-place `limit: 20 MB`.
5. **Module and files:** `ScopeState.place` encodes `0 = Files`, `1 = Device`, `2 = Cache`. Step 2 appends a `places` table to the module and
   assigns indices `3..` to named places without changing keys or records.

Not built yet: waits for an app that needs separate offline storage budgets or a plugin-backed store. **SQLite still gains nothing here**,
because all `saved` values live in memory before the first screen; large queryable tables belong in a plugin such as `table`.

## One feature, many backends

Decided on 24 December 2026, from the owner's fifth list: code that says the same everywhere, a default, a backend that `app.drip` picks once, and a stand-in for tests. **What can be a
plugin is one.** The engine only gets what a plugin can't do, and that is open to every plugin.

| Nr | Idea | Decision | What the public interface still needs |
|---|---|---|---|
| 1 | Logs and bugs | `log` and `span` belong to the language, because the build refuses private values there. Where they go is a plugin: `answer Log with ..`, `answer Bugs with ..` | Done, see [native.md](native.md#the-log-and-bugs) |
| 2 | Translations over the air | A plugin, all in Drip | Nothing. `Language.fill` works. See below |
| 3 | Policies for sources | **Works today**, as a function | Nothing |
| 4 | A place for a whole scope | Built for `saved source` (`saved source in .device` inside a `scope`); plain `saved in <place>` waits for [named places](#named-places-and-custom-stores) | Nothing for step 1; step 2 adds `place` |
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

## A script that holds up the screen

**Built.** See [slow.md](slow.md) and [guide/slow.md](guide/slow.md). While developing, Drip measures each run of the engine's thread (including drawing and layout) with thread CPU time excluding GC, warns once per place over 16 ms with the event, file and line and a fitting way out, and compiles none of it into a release.

## Cheaper copies for workers

**The gap:** what goes to a [`worker fn`](workers.md) and what comes back is copied, on the thread of the screen. The owner measured
[workers.drip](../trials/speed/workers.drip) with 10,000 records, in ms:

| | Without | Press | Answer | Until it shows |
|---|---:|---:|---:|---:|
| Sort | 1.07 | 0.91 | | 4.12 |
| Search | 0.23 | 0.67 | | 2.69 |
| Read json | 30.80 | 0.03 | 1.72 | 34.15 |

The owner's idea was to copy nothing when a value can't change: large texts, `bytes`, and lists of a `value type`.

**Where the time goes:** measured on [workers.drip](../trials/speed/workers.drip) with 10,000 `Expense` records (6 fields, 2 of them texts),
15 rounds after 1 warmup, median (min–max) in ms. Cloud is a release build on an 8-core AMD EPYC (Linux glibc); emulator is the Android 14
x86_64 emulator built as the phone library (`opt-level = s`, `drip-vm` at `3`, bionic and Scudo) run via `adb shell` with the same headless
screen:

| Part (10,000 records), ms | Cloud: sort beside | Cloud: search beside | Cloud: json beside | Emulator: sort beside | Emulator: search beside | Emulator: json beside |
|---|---:|---:|---:|---:|---:|---:|
| **Press total** | **4.25** (3.08–5.60) | **6.44** (4.45–8.56) | **0.14** (0.11–0.15) | **4.18** (3.79–6.62) | **6.03** (4.15–11.87) | **0.73** (0.42–0.89) |
| — measure (`Ask`) | 0.40 (0.30–0.60) | 0.58 (0.37–1.08) | 0.00 (0.00–0.00) | 0.40 (0.35–0.98) | 0.65 (0.47–1.01) | 0.00 (0.00–0.00) |
| — make tree | 3.53 (2.62–4.96) | 5.47 (3.74–7.09) | 0.10 (0.09–0.12) | 3.25 (2.94–5.00) | 4.61 (3.36–10.16) | 0.65 (0.37–0.81) |
| — size + queue | 0.17 (0.13–0.30) | 0.25 (0.17–0.41) | 0.01 (0.01–0.02) | 0.47 (0.29–0.97) | 0.64 (0.28–0.91) | 0.04 (0.03–0.05) |
| — draw | 0.01 (0.01–0.02) | 0.02 (0.01–0.02) | 0.00 (0.00–0.00) | 0.01 (0.01–0.02) | 0.02 (0.01–0.02) | 0.01 (0.00–0.01) |
| **Answer total** | **1.04** (0.85–1.21) | **0.21** (0.15–0.29) | **8.69** (5.13–10.35) | **0.55** (0.42–0.97) | **0.27** (0.23–0.50) | **12.04** (6.97–13.51) |
| — check tree | 0.07 (0.04–0.10) | 0.01 (0.00–0.01) | 0.72 (0.35–1.18) | 0.05 (0.04–0.21) | 0.01 (0.00–0.01) | 1.14 (0.75–1.38) |
| — fill heap | 0.26 (0.19–0.39) | 0.02 (0.01–0.05) | 4.88 (2.35–5.19) | 0.27 (0.19–0.43) | 0.03 (0.02–0.04) | 7.89 (4.37–9.45) |
| — free tree | 0.53 (0.40–0.74) | 0.00 (0.00–0.00) | 2.94 (1.87–3.79) | 0.05 (0.05–0.08) | 0.00 (0.00–0.00) | 2.85 (1.69–3.27) |
| — draw | 0.11 (0.08–0.14) | 0.12 (0.09–0.21) | 0.13 (0.08–0.16) | 0.12 (0.10–0.42) | 0.18 (0.16–0.42) | 0.18 (0.11–0.31) |
| **Until it shows** | **17.85** (13.38–20.64) | **15.91** (13.30–18.80) | **91.40** (83.97–93.58) | **18.66** (17.03–28.74) | **17.26** (15.72–22.47) | **110.88** (103.39–148.01) |

Across three cloud runs, `sort beside` press medians ranged 3.96–7.24 ms (`search beside` 3.88–8.04 ms) and `json beside` answer medians
8.69–11.41 ms (freeing the tree up to 5.80 ms); across two emulator runs, `json beside` answer medians were 11.39 and 12.04 ms. On the
worker thread, unpacking and freeing the 10,000 input records took 8.3–11.5 ms on cloud (9.0–13.5 ms on the emulator)—more than the sort
(2.8–3.3 ms) or search (0.6–1.1 ms) itself.

**What the emulator can't tell:** it runs on the host's x86_64 processor via KVM, not on a phone's ARM cores, caches, memory bandwidth or
thermal limits; and the headless screen skips Android `View` drawing and GPU work (the emulator has no GPU either). It does test Android's
bionic/Scudo allocator, the `opt-level = s` library build and Android threads, so it shows which parts dominate and whether a change helps,
not phone frame times.

**How the numbers refine the plan:** the guess that making, filling and freeing the tree dominate is right (drawing is 0.01–0.18 ms here),
but two more costs stood out:

- **Extra full-tree walks** take 0.6–1.3 ms on press (`measure` at `Ask` plus `size` in the queue) and 0.7–1.2 ms on answer (`all_fit`
  type-checking). With a packed block, `size` is O(1) from the block lengths, type-checking validates compact headers and slices instead of
  walking 70,000 `Value` nodes, and `measure` should walk flat record lists column by column so it doesn't become the press bottleneck.
- **Filling the heap** is the largest single cost on Android (7.9 ms, two thirds of the `json beside` answer), because `make` allocates two
  temporary `Vec`s per record and inserts rows and texts one by one through `new_row`, `store` and `text_from`. Bulk column appends and
  batched text/place allocation in step 2 attack both `fill heap` and `free tree` (cross-thread `free` of 30,000 blocks drops to a handful).

**The plan, each step only when the one before is measured:**

1. **Measure** the parts of a press and an answer: making the tree, filling the heap, freeing the tree, and drawing. Also on the emulator. *(Done above.)*
2. **One packed block instead of the tree.** The numbers go into one block, column by column, and all texts into a second one. The other side adds whole columns at once, batches text and place allocation, checks the packed block directly without walking a `Value` tree, and `measure` scans flat record lists by column. It
   still copies, but with a few large blocks. It works for every type, also for a `type` that changes, so nobody has to rewrite a record for it. *(Done below.)*
3. **An answer that is still long is unpacked in pieces between frames** (only if `json beside` answer is still over a third of a frame at 10,000 records after step 2). The event begins when all of it is there, so nobody sees half of a list. *(Not needed after step 2; see below.)*
4. **`bytes` can go there and back without a copy**, when [they're built](#bytes). They're a new type that never changes, so a large one can be shared between threads from
   its first day, and no other value gets slower.

**After step 2 (packed column and text blocks):** measured the same way on [workers.drip](../trials/speed/workers.drip) with 10,000 `Expense` records
(15 rounds after 1 warmup, median (min–max) in ms; three cloud runs and two emulator runs):

| 10,000 records, ms | Cloud before | Cloud after | Emulator before | Emulator after |
|---|---:|---:|---:|---:|
| `sort beside` press | 4.25 (3.08–5.60) | **1.61** (0.28–1.88) | 4.18 (3.79–6.62) | **1.53** (1.32–2.07) |
| `sort beside` answer | 1.04 (0.85–1.21) | **0.32** (0.07–0.50) | 0.55 (0.42–0.97) | **0.29** (0.25–0.56) |
| `sort beside` shown | 17.85 (13.38–20.64) | **8.28** (6.17–10.13) | 18.66 (17.03–28.74) | **6.94** (6.57–9.97) |
| `search beside` press | 6.44 (4.45–8.56) | **0.40** (0.23–0.53) | 6.03 (4.15–11.87) | **1.39** (1.17–2.18) |
| `search beside` answer | 0.21 (0.15–0.29) | **0.10** (0.05–0.20) | 0.27 (0.23–0.50) | **0.19** (0.12–0.33) |
| `search beside` shown | 15.91 (13.30–18.80) | **3.02** (2.67–3.73) | 17.26 (15.72–22.47) | **4.54** (3.97–5.39) |
| `json beside` press | 0.14 (0.11–0.15) | **0.14** (0.11–0.16) | 0.73 (0.42–0.89) | **0.80** (0.49–2.41) |
| `json beside` answer | 8.69 (5.13–10.35) | **3.80** (2.29–8.32) | 12.04 (6.97–13.51) | **4.63** (1.37–21.36) |
| `json beside` shown | 91.40 (83.97–93.58) | **83.98** (76.75–89.59) | 110.88 (103.39–148.01) | **106.07** (96.09–128.20) |

Across three cloud runs, medians were 1.61–2.00 ms for `sort beside` press, 0.38–0.49 ms for `search beside` press and 3.42–4.08 ms for `json beside` answer
(down from 3.96–7.24, 3.88–8.04 and 8.69–11.41 ms). Across two emulator runs, medians were 1.53 and 2.75 ms for `sort beside` press, 1.39 and 1.97 ms for
`search beside` press, and 4.25 and 4.63 ms for `json beside` answer (down from 11.39 and 12.04 ms). Both press and answer beat the 2× gate at 10,000 records.
No interpreter hot path changed, and `scripts` kept the same ratios against Rust (1.0× `total`, 1.7–1.8× `still_open`, 1.4× `by_day`, 1.2× `by_amount`, 0.9× `by_name`).

**Step 3 left out for now:** `json beside` answer medians are 3.42–4.08 ms on cloud and 4.25–4.63 ms on the emulator, below a third of a 16.7 ms frame (5.56 ms),
so unpacking in pieces between frames isn't needed now. Individual emulator rounds still spiked over 5.56 ms and a real phone is slower than KVM, so step 3 stays
the next step if a real app misses frames on a phone.

| Question | Decision | Why |
|---|---|---|
| Share a list of a `value type` without a copy? | Not now | Such a list holds the numbers of rows, and they mean nothing in another heap. Each read would have to ask which heap it is, or lists would need a second kind, which was [slower to read](speed.md#lists-that-hold-values-directly) |
| Share large texts? | Not now | The text of 10,000 records takes 0.03 ms to send, so nothing can be felt. Each read of any text would have to ask which kind it is |
| Wait for `bytes`? | No | Steps 1 to 3 don't need them, and `bytes` wait until an app does |

**It has to:**
- make press and answer at least twice as fast with 10,000 records, or it's left out
- cost nothing in an app without a worker: the same taps, sorts and reads as before
- add no `unsafe` code, and nothing that threads share while a script reads or writes values
- count the block in the 64 MB of the workers until the app has it, and then in the memory of the app
- give the same as today: a changed copy changes nothing on the other side, and `private`, replays and `drip sim` stay as they are.

**Look again at sharing lists** when steps 2 and 3 are there and a real app still misses a frame because of a copy.

## Always and flow

**Built** on 28 December 2026. [`always`](spec.md#always) and [`wait(until:)`](spec.md#waiting-for-something) are in the language, because only the engine can do
them. [`flow`](flow.md) is a plugin with limits, retries and a pause for a broken server. [The rules](live.md#rules) say what happens after a bug or `else undo`.

**The gap was:** when a call is cancelled in the middle, nothing after it runs. A trial counted runs with `running += 1` before and `running -= 1` after, and after a
`timeout` the count stayed at 1 for ever.

## Drip new and a nicer command line

**Both are there** since 27 December 2026. [Your first app](first-app.md) begins with `drip new`, and `drip help` shows the rest.

| Decision | Why |
|---|---|
| The template is an app, in [crates/drip/template](../crates/drip/template), and is built into the program | No network, and the tests check the same files that people get |
| It brings `json` and all of `http_android`: `http`, `lines` and `pictures` | A plugin without what it uses can't be built. A test uses every one of them |
| `drip.commit` names the commit that `drip` was built from. Without git it's `origin/main`, with a warning | Both name something that `mise run drip-install` can get. Changes without a commit can't be named, so nobody hears of them |
| A question only in a terminal, and each has a proposal | A script never waits |
| A folder with anything in it is refused, also one with only `.git` | One rule, and nobody loses a file |
| `git init`, but no commit | The first commit is the developer's |
| `clap` reads the command line | It has the help, the options and the nearest name. It's what most programs in Rust use |
| Tab asks `drip` itself, with `clap_complete` and three short scripts of our own | Names of tests have spaces and quotes, which its script for bash doesn't mark. Its version is fixed, because this part of it can still change |
| Plain words first, and colours are added to them at the end | What tests and other programs read can't change by a colour. A test takes the colours away and compares |
| The time and the next step come only in a terminal. The hint about an older `drip` goes where errors go, and never with `--json` | Other programs read the rest |
| The hint says that one of the two "may be older" | Which one it is, only the history of Drip knows, and the network isn't asked |
| An unknown word at the start of a line gives the hint only when it's a word that this version doesn't know and no slip of one that it does | `scren` is a mistake, and an update doesn't help |
| `drip test app.drip part` runs the tests with that part in their names | Tab offers their names, so they have to be of use there |
| Usage mistakes end with 2, as before. The same option twice is one now | The last one won without a word |

**Left out:** a name for the app file that is taken when none is given, man pages, PowerShell, an `app.drip` and an `AGENTS.md` in a
new app, updates over the air in it, a version code that counts up, new versions of the plugins in an
app that is there ([one place for them](#next) is number 15), and names of channels that only the server knows, because Tab doesn't ask the network.

## Motion

The owner's proposal of 23 December 2026 for an open question of the [spec](spec.md#still-open), with changes. It's decided when the
looks of [step 7](plan.md#7-screens-without-a-phone) are designed, and the bytes for fingers in step 9. **How it's written and what it becomes is
now in [views.md](views.md#motion).**

**Built since then:** [tracks](views.md#tracks), `move` and `rotate`, places to rest, a pager and a sheet that a finger pulls, keyed `for`, same-screen [`shared: key`](views.md#shared-parts) and `on scroll.past`. The points went into the
change itself and not into a table, [for a reason](screen.md#what-moves-without-the-engine).

**The goal: as flexible as Jetpack Compose, and always smooth.** Motion is described as data and the renderer runs every frame. It
always has a target, so no frame waits for the engine. Given up on purpose: any code of an app in every frame.

| Nr | Layer | Example | Proposed for |
|---|---|---|---|
| 1 | Coming, going and changing, with a time and curve or a spring. A row that moves does it by itself | `enter` `exit` `transition` | Version 1. The bytes are [there](screen.md#present-what-changed) |
| 2 | Several steps, and rows one after another | A badge that grows from 0 to 1.2, then back to 1 | Version 1, as a track |
| 3 | What follows a finger or scrolling | A header fades while the list scrolls from 0 to 120 | Version 1, as a track. Sheets, pull to refresh and headers that shrink need it |
| 4 | A function of your own | `fn wobble(t: num) -> num { sin(t * 12) * (1 - t) * 8 }` | Version 1, as a track |
| 5 | A part that flies to another place, found by its key | A row in a day flies into its block in the week, or into the next screen | One screen is [there](views.md#shared-parts). Between two screens (with the [back gesture](screen.md#the-back-gesture)) stays in number 19 of [these](#next) |
| 6 | Shapes in a `canvas` that change | A ring that fills, a line that is drawn | Later, the length of a line first. It's a track too |
| 7 | Views of plugins with their own motion | Lottie, Rive, shaders, video | Step 10, as any native view |

**Rules**

- No script runs in a frame. Motion changes `opacity`, `move`, `scale`, rotation and colour, so nothing is laid out again.
- When it's interrupted, it goes on from where the part is now, and a [spring](views.md#springs) keeps its speed too.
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
| A finger | `move_x: drag.x`, as now |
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
| `look header` reads `scroll.offset` | A theme can't know which list is meant | Only in a view or a [behaviour](spec.md#behaviours), as `move_x: drag.x` now |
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

The owner wants them, as the last of [these](#next). A shimmer, the usual case, doesn't need one: it's a box with a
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
| `--target` | [In version 1](spec.md#targets), for Android | iOS gets its name there when it has a renderer |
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

[The spec](spec.md#targets) has what is there: `targets` in `app.drip`, `--target`, arm64, arm32, and x86 with 64 bits. The rest of the owner's list of 25 December 2026:

- **`android-arm32` needs a try on a real phone** before an app relies on it. The tests ran on a processor with 32 bits of another kind, and in emulators.
- **`ios` comes later.** Its name is kept.
- **A release for targets that can't do the same.** "Made for" names what a build can do, so each kind of build would get a list of its own, as two versions of an app do today. Until an
  app needs it, `drip release` wants every plugin on every target.

## A release manager

[Planned](#next) for after the weights and notes of [updates from a script](release.md#updates-from-a-script). It changes nothing in step 10.

A plugin for the developer's tools adds to `drip release`: a service that hands out releases, which anyone can run on a server of
their own, and a dashboard for it that can be left out. Mate does something like it for Google Play: it promotes a release, sends it
to more phones step by step and announces it. That is in `admin/src/components/ReleasesPanel.svelte` and `backend/convex/releases.ts`.

- **It shows** which installed builds can take a release over the air, which need the store and why, and how many phones have each
  release, with its list of changes.
- **It does** channels, sending to a part of the phones first, moving a release from one channel to the next, and pausing, also by
  itself when crashes go up.
- **Going back** is a new signed release with the last good code, which [`drip rollback`](release.md#going-back) makes. The phone never takes an older number.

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

### What a finger feels

Use an optional effect plugin so an app without it ships no code for it.
`Feel.select()` marks a change of day or choice with Android's clock tick.
`Feel.confirm()` and `Feel.reject()` mark success and error on Android 11 and up.
On Android 8–10 both use a long press. Android decides what is felt, with no permission.
Tests count requests with `calls(Feel.select)`, even on a machine without a motor.

With `tick: true` on a pager or a drag with `rest`, Android asks for the same clock tick
when the finger lets go and chooses another place, including a tap on a neighbour.
Android’s [number picker](https://android.googlesource.com/platform/frameworks/base/+/main/core/java/android/widget/NumberPicker.java)
changes its value as the wheel turns. Here the release speed can still change the choice.
The renderer knows it that frame, before the script hears. Returning to the same place
and changes by the script stay quiet. Less motion skips movement, not feedback.
Omit `tick` for silence. Neither form needs the plugin.

### Android plugin ideas

From [the Android plugin robustness audit](plugins-robust.md), kept out of the current fixes because they add features or change interfaces:

- `downloads`: `If-Range` with `Last-Modified` when a server has no strong `ETag`, `Retry-After` header delays, and a foreground-service fallback for OEM battery killers.
- `audio`: restarting playback from a media-button receiver after process death, artwork in `MediaMetadata`, and an optional ducking mode in `Playback`.
- `background` and `notices`: Direct Boot (`LOCKED_BOOT_COMPLETED`) support and an OEM battery-exemption settings helper.
- `camera`: zoom and exposure controls and video recording.
- `http` and `sockets`: HTTP/2 transport plugin and WebSocket `permessage-deflate` or binary frames.

### A newer Kotlin for the tests

`tools/apk` turns every warning into an error, and it was last clean with Kotlin 2.2. Kotlin 2.5 warns 86 times, mostly about values that nobody uses, such as the
result of `runCatching { .. }`. Apps build with it, because `drip` lets warnings pass.
