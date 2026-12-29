# Design

23 December 2026. This is the plan for the inside. [The plan](plan.md) says what is built.

## Goal

Write most of an app in a small typed language, change it over the air, and keep the app fast, small and safe. The
engine and its plugins are one Rust library, so a script crosses no language border to reach them.

Perigee, with Luau, is the thing to beat. Both are experiments.

## Decisions

| Topic | Decision |
|---|---|
| **Built in** | Rust 1.100 or newer for everything except the phone's own side. Kotlin for the Android renderer, kept thin |
| **Nothing from outside** | The phone's library uses no crate that isn't ours. What the phone can do itself, we ask it to do |
| **Types** | Every value has one known type at build time. While running, it's a raw 64-bit slot that nobody checks or converts |
| **Compiling** | On the developer's computer. Phones get instructions, never source or machine code |
| **On the phone** | Check the signature, then check the instructions. A signature shows who sent them, not that they are safe |
| **Plugins** | Drip, Rust, Kotlin or a mix. HTTP, crypto, storage beyond `saved` and the rest are plugins. They add functions, effects, parts, behaviours, handles and words of one shape, never instructions |
| **Screens** | A script describes a screen and holds no pointers to it |
| **Renderer** | Seven basic parts and three calls, so it can be swapped |
| **Tracing** | Built in. Every instruction keeps its place in the source, which only the developer has |

## Parts

```
source -> compiler -> module -> check -> vm -> engine -> renderer
          computer    a file    phone    phone  phone     phone
```

| Crate | Holds | Uses |
|---|---|---|
| `drip-code` | The instructions, the module file and the check | Nothing |
| `drip-vm` | The interpreter, memory, record tables, work on columns | `drip-code` |
| `drip-engine` | State, events, effects, sources, scopes, saved values, looks, layout | `drip-vm` |
| `drip-compiler` | Reading, types, IR, writing modules, the formatter | `drip-code` |
| `drip` | The command: `check` `fmt` `test` `run` `build` | All of them |
| `android/` | A thin Rust library and the Kotlin renderer | `drip-engine` |

**The phone's library never contains the compiler.** A check in the build keeps it so. A crate is made when its step in
the [plan](plan.md) starts, not before.

## Three contracts

These are the only borders. Each side can be replaced alone.

| Between | Calls |
|---|---|
| Engine and vm | `run(function, inputs)` and `resume(task, answer)`. Both end as `Done`, `Paused(effect)` or `Bug(place)` |
| Engine and renderer | `measure(texts)` and `present(changes)` from the engine, `deliver(event)` from the renderer |
| Engine and phone or plugin | `start(call)` and `cancel(call)` from the engine, `complete(call, answer)` back |

- Everything in `present` is one block of bytes for each change of the screen, as [screen.md](screen.md) says. No addresses or
  script values cross.
- Every call has a number of its own, which is never used again. An answer that no task waits for is dropped.
- For tests there is a second one of each: a renderer that keeps the changes in a list, and a phone that gives the
  answers a test wrote.

## Instructions

An instruction is 8 bytes: what to do, three registers, and a 32-bit constant or place to jump to. It names its types:
"add two ints", not "add two values".

**A register has one type for a whole function.** This makes two things simple:

- The types of a function are checked in one go. Jumps need no comparing of the types that each path left behind.
- The phone works out by itself which registers point to memory. It doesn't trust the compiler for that.

**Only a register that is set can be read.** The check follows the state of each one along every path: not set, owned, or lent
from another. So nothing has to start as zero, a call copies no inputs, and a list goes into a function without a mark that
would make the next change copy it. Cleanup asks the check which registers are set.

The check refuses a module with a wrong type, a jump to a wrong place, or a function, field or effect that this engine
doesn't have. All instructions are in [drip-code](../crates/drip-code/src/lib.rs). After it, the interpreter skips those checks. It still checks
overflow, `div` by zero, the ends of lists, and the limits on time, memory and depth of calls.

**The whole module is checked before anything runs, and each function is made ready at its first call.** Making it ready puts what the types say into
its instructions, joins some that come together, and finds loops that can take many rows at a time. A start needs few of an app's functions, so
the others cost it nothing.

**The interpreter uses Rust's `unsafe` where that makes it faster, so a hole in the check is a hole in the app.** Four
things guard against one:

| What | Shows |
|---|---|
| A model in Lean: the instructions, the check and a simple interpreter | It can be run, so it is the reference for tests |
| A proof about that model | A module that passes the check never mixes up types or leaves its memory |
| Millions of random programs, run by the model and by the Rust interpreter | Both give the same answer |
| Miri while testing, and Kani for small `unsafe` functions | No forbidden use of memory in what they cover |

**This doesn't prove that the Rust code has no bugs.** It proves the design, and tests how well the code follows it. Lean
can't read Rust with raw pointers yet. Memory cleanup is tested first and proved later, if at all. Each new instruction
needs its line in the model and in the proof, which is one more reason to have few.

**`unsafe` is only where it has to be**, and the compiler refuses it in the rest of the interpreter: the loop
([run.rs](../crates/drip-vm/src/run.rs)), the two places that hand out memory (`arena.rs`, `space.rs`), the search in texts by 16
bytes at a time (`bytes/`), one clock for `drip dev` (`clock.rs`), and two promises of the heap (`heap/trusted.rs`). Cleanup, tasks and
views get the registers as a normal list, so a wrong number there ends in a panic and not in the memory of something else.

## Memory

**Each event has an arena.** The texts, lists and maps it makes go there, by moving a pointer. When the event ends, all of
it is freed at once. What is stored in a state or a record is copied out, so only things that last need cleanup. Records
always last. When the arena is full, what the event still uses moves out, and the arena starts again. A paused event is to
keep its arena, which isn't built yet.

One event with the system's allocator and with the arena, best of 3 rounds on a cloud machine. On a slower machine both
took about twice as long, and the arena was still 2.7 and 4.6 times faster:

| Event | System | Arena | Calls to the allocator |
|---|---|---|---|
| A tap that makes 300 short texts | 13.7 µs | 3.9 µs | 818, then 0 |
| Reading a page of 600 KB with 20,000 words | 517 µs | 97 µs | 41,000, then 8 |

**The gain isn't from fewer system calls.** Both made almost none once warm: 3 in 1,000 taps against 0. It comes from less
bookkeeping. The program is [examples/arena.rs](../crates/drip-vm/examples/arena.rs).

The same on Android 14, with Android's allocator, best of 3 rounds. This was an emulator on a cloud machine: it shows which
is faster, not how fast a phone is.

| Event on Android | System | Arena | Faster | System calls, system and arena |
|---|---|---|---|---|
| A tap | 28.7 µs | 3.9 µs | 7.4 times | None for either once warm |
| Reading a page | 1.8 ms | 0.68 ms | 2.7 times | 20 and 8 for each page |

Rust 1.100 made this simple: `Vec` and `Box` can use our arena, without a crate from outside. In the interpreter, a tap that
makes 300 texts and keeps 100 asks the system for no memory at all once warm. Before the arena it did so 790 times.

What lasts longer than an event:

| What | How it's kept |
|---|---|
| Records | One table for each type, one column for each field. A record is its row number |
| Lists and maps | A block with a "shared" mark. Storing it in a second place sets the mark, and changing a marked one copies it first |
| Text | A block that never changes |
| Handles | A number and a version. The engine or a plugin owns the thing itself |

- **Cleanup marks what is reachable and frees the rest**, once as much was stored as was left the last time. The engine asks
  for pieces of it between events, and chooses how large they are. A long event does pieces at its loops and calls.
- **It marks a table at a time.** Each table has bits for what was found and what was read, 64 rows in a word. A word waits
  in a queue, and by its turn more of its rows were often found. Then it's read column by column.
- **Nothing gets lost between two pieces.** While cleanup marks, what is stored in something that lasts is marked, and so is
  everything new. Registers and states cost nothing extra: they are looked at once more, in one go, before anything is
  freed. Storing a number never costs more.
- **Pieces get larger when a script makes things faster than they clean up.** When there is no memory for something, cleanup
  ends in one go and the instruction runs again. Only then it's a bug.
- **No counting of references.** Counting would add work to nearly every instruction, and records can point to each other.
- The app has a limit, 128 MB for all that lasts. Reaching it is a bug at that line, not a crash of the app. A screen or a scope has
  [none of its own](later.md#a-memory-limit-for-each-scope).

How long cleanup stops the script, median and longest in µs, on a cloud machine. A phone takes several times as long. Records
have 8 fields, three of them texts, and are in a list in a mixed order. A piece is 40,000 units of work here, and a unit is
about one field to read:

| Still in use | One at a time, in one go | A table at a time, in one go | All pieces together | One piece |
|---|---|---|---|---|
| 1,000 records | 12, 23 | 7, 16 | 7, 27 | 7, 27 |
| 10,000 records | 141, 171 | 78, 103 | 77, 112 | 62, 103 |
| 100,000 records | 2100, 2733 | 901, 1088 | 904, 1034 | 83, 172 |
| The same, and 100,000 texts to free | 3735, 5470 | 1469, 2143 | 1387, 2093 | 60, 364 |
| A chain of 100,000 records | 365, 558 | 677, 962 | 876, 1164 | 67, 196 |
| A chain in a mixed order | 963, 1102 | 1390, 2393 | 1538, 1812 | 121, 208 |

Marking takes most of the time, and then freeing texts. A table at a time is slower only for long chains of records, which
have to be found one by one. The program is [examples/cleanup.rs](../crates/drip-vm/examples/cleanup.rs).

- **Closing a scope starts cleanup at once**, in pieces, when a state in it held a text, list, map or record. If a cleanup is already
  running, one more cycle begins right after it. A scope that held only plain numbers starts none, and neither do those of
  sources with inputs, because they come and go while a list scrolls. A record kept outside the scope stays alive as
  [live.md](live.md) allows.

20 open/close switches of a 10,000-record account (8 fields, 3 texts each; 15 alternating rounds on a cloud machine):

| Case | Before | After |
|---|---|---|
| With idle cleanup between switches | 30.10 MB peak, 108.6 ms | 3.16 MB peak, 90.8 ms |
| Without idle cleanup (pieces during runs) | 30.50 MB peak, 97.3 ms | 2.71 MB peak, 81.5 ms |
| Accounts for each scope | tried (`cfcaa91`), cost +9% tap, +10% sort, +53% `call_in`, ~1,500 lines | not taken |

The speed trials had no cleanup at all. This is why step 1 of the plan measures with it.

## Pausing and swapping

- An event is a task with a small stack of its own. Pausing keeps the stack and costs no thread.
- Before an event changes a value for the first time since its last pause, the old one is noted, and with a `+=` what was added. A bug and
  `else undo` use [those notes](live.md#what-a-note-holds).
- **A new version is swapped in between events.** Paused tasks finish on the old code, which is dropped after the last
  one. Everything new uses the new code. At most two versions are loaded.
- **State is kept only when its type is the same in both versions.** While developing, other state starts again, waiting tasks are
  stopped and the tool says so. In a released app, such an update waits for the next start.

Old and new code using the same state while requests are running is the riskiest idea here. The exact rules, and the proof that
they hold in every order of steps, are in [live.md](live.md). Step 2 builds them before the language exists.

## From source to instructions

```
source -> tree -> tree with types -> core tree -> IR -> better IR -> instructions for each engine   (over the air)
                                                                  -> Rust source                   (inside the app)
```

The IR is a list of small typed steps in blocks. Each value is set once. Each step knows its place in the source, and
whether it can fail, pause or change something. It never leaves the developer's computer.

Improvements, in the order they are built, each only after a measurement asks for it:

1. Work out constants, and drop what isn't used.
2. Put small functions where they are called.
3. Do a loop over a column, or 256 numbers at a time.
4. Join steps that come together.
5. Drop checks that can't fail, and move repeated work out of loops.

What there is so far: 2, also for functions that are values, 3 in the [interpreter](speed.md#many-rows-at-a-time), and of 5 the [tests with a known
answer](ir.md#tests-with-a-known-answer). The others [would gain too little](speed.md#what-isnt-built-and-why).

**The tests run with all of them off and on**, and the answers have to match. While developing, only the first two run.

## Speed

All of this comes from trials on cloud machines with Intel or AMD processors. No phone was measured.

The same small interpreter in µs, best of 7 rounds, without memory cleanup:

| Work | Rust | C | Zig | Compiled |
|---|---|---|---|---|
| Calls | 2,514 | 2,425 | 2,265 | 691 |
| Whole numbers, 1,000,000 steps | 2,746 | 2,200 | 2,218 | 681 |
| Sorting 400 numbers by hand | 782 | 809 | 719 | 54 |
| Decimals, 1,000,000 steps | 5,789 | 5,779 | 5,758 | 1,452 |
| Decimals, with joined steps | 3,634 | 3,639 | 3,593 | 1,460 |

What fewer instructions gave, in an earlier trial on another machine:

| Loop, 1,000,000 steps | One by one | 256 at a time | Luau interpreter | Luau native code | Compiled |
|---|---|---|---|---|---|
| `t += i % 7` | 5,423 | 1,021 | 8,431 | 3,044 | 951 |
| `t += i * 0.5` | 4,904 | 881 | 4,521 | 3,013 | 689 |

"Compiled" is Blood, another compiled language. Compare times only within one table. The programs are in
[trials](../trials).

What real scripts take, and which improvements came of it, is in [speed.md](speed.md).

### Hot code

In this order, and only after a measurement: better instructions, plain Rust, Rust with SIMD by hand, C, assembly.

- SIMD is for columns, blocks of 256 and searching text. It does little for choosing instructions or for layout.
- Adding decimals keeps its order, because another order can change the last digits.
- A version by hand has to be at least 20% faster on an ARM processor. The plain Rust version stays, and tests compare the
  two.
- Each is one small function, so it's easy to take out.

## The renderer

| Basic part | On Android |
|---|---|
| `box` | A `ViewGroup` of ours: fill, border, corners, shadow, taps, drags |
| `text` | A `View` of ours with a `StaticLayout`, the same one for measuring and drawing |
| `image` | A `View` of ours with Android's image decoder |
| `canvas` | A `View` of ours: icons, charts |
| `input` | `EditText` |
| `scroll` | A `ViewGroup` of ours with Android's scrolling physics |
| `phone` | A `FrameLayout` for a view that a plugin brings |

- Buttons, switches, sheets and the rest are views in Drip, so they change over the air.
- The engine does the layout. The renderer only puts things in their places.
- What follows a finger, and animations that are running, stay in the renderer. The engine hears where they ended.
- A `box` can say what it is, such as a switch that is on, for TalkBack.

## Plugins

| Half | Holds | Changes |
|---|---|---|
| Drip | Functions, views, looks, behaviours, words, and what its effects look like | Over the air |
| Native | The work behind effects, and native views. Rust, Kotlin or both | Only with a new app from the store |

- **A native half gets three calls:** `start`, `cancel` and `complete`, as in the [contracts](#three-contracts). It never
  sees the engine's memory. Large data goes by handle.
- It can also hear when the app opens, goes to the background, runs low on memory or closes, and can bring a native view.
- Native code isn't fenced in: it can do what the app can do. Drip code can only do what its `needs` allow.
- **What we give:** the interface and small examples, such as [`http_android`](native.md#examples). It uses `HttpURLConnection`, which every
  Android has. An app can bring OkHttp or Android's `HttpEngine` instead.
- Each plugin is built and tested outside the engine's code. If one needs a private way in, the interface is wrong.
- Ideas for plugins once the language is done are in [later.md](later.md#plugins-after-the-language).

### What a plugin needs from the phone

A plugin with a native half is a folder: `plugins/camera/camera.drip`, its code in `plugins/camera/native`, and a `plugin.drip` that says
what the code needs. Its name is that of the folder:

```
android {
  permission: "android.permission.CAMERA" for Camera.photo, Camera.scan
  permission: "android.permission.WRITE_EXTERNAL_STORAGE" up_to 28 for Camera.keep
  min: 24
}
```

A line `targets: android-arm64` says that the plugin doesn't run on the [other targets](spec.md#targets).

`up_to` is the last version of Android that wants it. The line for the manifest has the same as `android:maxSdkVersion`, and newer phones ask the user nothing.

`drip release` puts together what the app's scripts really use, and compares it with the finished `AndroidManifest.xml`, after
Android has merged all the libraries into it.

| Found | Result |
|---|---|
| A used feature lacks its permission | The build fails, names the script's line and shows the line to add |
| A permission that nothing uses | A warning, because the store asks about it |
| The app supports older Android versions than the plugin | The build fails. `has` can't help, because it's worked out for an app build and not for a phone |

- **What else belongs into the manifest stands in the plugin's own `native/AndroidManifest.xml`**: a service, a receiver, and permissions that go with them. It's the manifest of an ordinary Android
  library, so Gradle can merge it. `drip native main.drip out AndroidManifest.xml` [merges it without Gradle](native.md#what-android-has-to-know), and `drip release` refuses a manifest in which it's missing.
- A plugin that only needs what others offer, such as a scanner on top of `camera`, gets their permissions without saying so.
- The same will hold for `Info.plist` on iPhone.

### Asking the user

Being in the manifest isn't enough for the camera and the like: the user has to allow it. The question comes at the first use, so
`Camera.scan()` just works. A no is the error `.Denied`, which the code already has to handle.

An app can show a screen of its own around Android's question. It's a normal screen that answers yes or no, in a plugin that answers
the language's effect `Reason`. That can be one of the app's own files in `plugins`, or one that several apps share:

```
// plugins/why.drip
answer Reason {
  explain(want: Want) -> bool {
    let yes = ask(WhyWeAsk(want)) else { return false }
    return yes
  }
}

screen WhyWeAsk(want: Want) -> bool {
  let reasons = ["Camera.scan": "To read the QR code on your ID card"]

  text(reasons[want.name] ?? want.name, .title)
  if want.blocked {
    button("Open settings", .main) {
      Permission.open_settings()
      back(true)
    }
  } else {
    button("Continue", .main) { back(true) }
  }
  button("Not now") { back(false) }
}
```

1. The script calls `Camera.scan()`. If it's allowed already, it runs at once.
2. Otherwise `explain` runs. "Not now" gives `.Denied`, and Android's own question isn't used up.
3. "Continue" shows Android's question. **Nobody can restyle or skip that one.**
4. Once Android no longer asks, because the user said no before, `want.blocked` is true and only the settings help.
   `Permission.open_settings()` waits until the user is back, and then the camera starts if it's allowed by now.

- **Without a screen nobody is asked:** in a job, or when a button on a notification was pressed, the call fails with `.Denied`, and `explain` doesn't run.
- Without such a plugin, only Android's question is shown. Two of them are picked between in `app.drip`, as for any other effect.
- `Permission.state(Camera.scan)` gives `.Allowed`, `.NotYet` or `.Blocked`, and `Permission.ask(Camera.scan)` asks early,
  such as on a welcome screen. That one shows only Android's question.
- **Two calls at once ask once.** Those for something else wait until the first question is over. So `explain` can't itself call something
  that needs a yes, and neither can a screen that it asks: it would wait for itself. `drip build` refuses that.
- **What the user can refuse has to be able to fail.** `drip build` refuses a function without `!` that `plugin.drip` names for such a
  permission. The build knows which ones Android asks about.
- It's the same when the plugin [answers in Drip](spec.md#effects). What that one asks of `os` is only the work.
- An event or a native view asks nothing by itself, because there's no call that could wait. The script asks before, with a function of
  an effect that needs the same permission.
- In a test nothing is asked. `answer(Camera.scan, fail(.Denied))` stands for the no, and `answer(Permission.ask, false)` for a screen that asks early.
- Who asked for the exact place and got the rough one has a yes. `plugin.drip` names both, because Android wants that.
- If new web addresses ever need a yes from the user, they can use the same screen.

| Decision | Reason |
|---|---|
| An effect `Reason` instead of a line `permissions:` in `app.drip` | It needs no new syntax, and a plugin can bring it like everything else |
| The build puts the question before the call | The plugin for the camera needs no code for it, and can't forget it |
| The script says what Android is asked for, not the app build | So a new release is right about it, also in an older build. The build still refuses what its manifest lacks |
| The build refuses an `explain` that needs a yes itself, and the phone doesn't let such a call through | Whoever writes the app sees it at once. On the phone only some users would ever get there, and the screen would explain a question without the question |
| `Permission` is an effect of the language that the engine for Android answers | A plugin can take its place with `answer Permission` |

## Updates

[release.md](release.md) has the bytes, the order of the steps, and what an attacker can do.

- A release is a set of modules, each named by what it contains. A phone downloads those it lacks and swaps all at once.
- A release that doesn't show its first screen in two starts is undone, and so is one that crashes in three starts in a row.
- **Signatures use the phone's own code**: ECDSA with P-256 and SHA-256, which every Android version we support has. The
  phone keeps only public keys: one for releases, and one that can only replace the first. Signing uses `openssl` on the developer's computer.
- Google Play doesn't allow downloading native code. So an update holds instructions only, never a native half.

### When a plugin adds native code

Every app build that goes to the store saves a **list of what it can do**: each instruction, effect, part and event, with its
types, and the permissions in its manifest. Later releases are built against the lists of all app builds still in use.

| Change | Way to the phone |
|---|---|
| Drip code, looks, themes, or a plugin that is only Drip | Over the air, to every build |
| A plugin with a new native half | A new app build. Older ones don't have it |
| Code that uses it | Over the air, to every build. Each gets the version that fits |

**Nobody has to work out which one it is.** `drip release` compares the app with the last store build:

| What changed since then | `drip release` does |
|---|---|
| Only Drip code, also inside plugins | Sends it over the air. The app's build number stays |
| A native half, a permission, the engine, or a new plugin that has one of these | Says which plugin it was, raises the build number and makes the app for the store |
| Both | Sends what older builds can run, and makes the app for the store |

A native half with a repaired bug but the same functions also needs the store. Until then, both builds get the same updates.
A plugin's own version follows the same rule: `drip plugin check` compares it with its last release and says whether its
native half changed, and whether an app that uses it would break.

**A new Android permission always needs the store.** A new web address in `needs` may come over the air, and `drip release`
lists it so that nobody adds one by accident. The risk: somebody with the update key could send data anywhere. This can
become stricter later, by asking the user or needing the store.

An example. Build 41 is in use, and the app gets a scanner:

1. Add the plugin `camera` and send build 42 to the store. Its list has `Camera.scan`. The list of 41 doesn't.
2. Write the screen: `if has Camera.scan { ScanButton() } else { TypeTheCode() }`. Without the `else`, the build fails and
   names build 41 and the line.
3. Release over the air. It's made twice: 42 gets the button, and 41 gets the text field without any trace of the scanner.
4. When nobody uses 41 any more, take it off the list. The build then says that the `else` can go.

- **`has` compares what a function looks like, not version numbers.** A native function that changes its inputs counts as
  another function, so old scripts never call it in the wrong way.
- So a plugin's native half may add functions freely. Changing one means keeping the old one until no build needs it.
- A phone that asks for an update sends the short name of its list and gets the release made for it. If there is none, it
  keeps what it has.
- The phone checks again that the release uses nothing it lacks, and refuses it otherwise.
- Two app builds with the same list share one release.

Expo solves this with one number for all native code: a build gets no updates made for another number. Here a build that
lacks one plugin still gets everything else.

## Docs for agents and people

Nobody has seen Drip before, and a coding agent guesses from the languages it knows. So the docs are part of the tool, always
match its version and work without a network.

| What | Holds |
|---|---|
| `drip guide` | The whole language on one page of at most 200 lines, then `drip guide sources` and other topics. `drip guide rename` shows where it has a word |
| `drip guide habits` | What people write from JavaScript, Kotlin, Swift and Rust, and what to write here |
| `drip docs Camera.scan` | Inputs, result, errors, whether it may pause, permissions and an example. Comes from the `///` in the source, also for plugins. `drip docs Error` does it for what the language has |
| `drip bug lines "Range 3:7"` | The line of a bug that a phone told of |
| `drip explain E012` | One error: a wrong example, the right one and why |
| `drip check --json`, `drip test --json` | Every message with its code, place and the exact change that fixes it. `drip fix` makes the safe ones |
| `drip replay report.txt app.drip` | [What a user did](replay.md), step by step on this computer, and from where this version of the app does something else. With a number it shows the screen after that step, and with `--test` it writes all of it as a test |
| `drip show app.drip "a test"` | The screen at the end of that test as text: its parts, their places and states, what a screen reader says and the line behind each. Without a test it's the screen that `main` opens, where no effect gets an answer. No phone needed. Like `drip test`, it also tells [what is cut off](#what-is-cut-off) on other phones |
| `drip profile app.drip "a test"` | For each step of a test, such as a tap: its time, that of the script and the layout in it, the memory made, which views were drawn and why, and which sources were fetched and why. Then the lines of the script that took the most time. It runs the test [more than once](#the-profiler) |
| `drip look network app.drip "a test"` | [Inside a running app](look.md): what it asked for, which line did and what came back. `look screen` says why nobody sees a part and what was drawn again, and `look theme` who says what a colour is. Also for a recording from a phone |
| `drip check --ui app.drip` | [What nobody can read, tap or hear](checks.md) on some phone: each screen that the tests open is drawn small, wide, dark, with letters of 200%, from right to left and in each language |
| `drip lsp` | The same in an [editor](editor.md) while someone types |
| `README.md` from `drip new` | A short page in each app: the commands, what is where, and the key of the APK |

- **Every example is built and run by the tests**, in the guide, in `///` and for each error. A wrong one can't be released.
- One source: the web page, `llms.txt` and the editor's help are made from the same files.
- A plugin's docs have the same form. `drip plugin check` complains about a public function without a line of its own.

**How we know that they're good:** an agent that has only `drip guide` and the tool gets ten small tasks, such as a list with
search or a form that saves. Eight have to pass their tests without help. Each failure is a fault in the language, the guide or
a message, and is repaired there. [Ten tasks](../trials/tasks/tasks.md) are written down, with [what to check](../trials/tasks/checks.md)
kept apart.

### What is cut off

A page with fixed heights can fit the window of a test and not somebody's phone. So `drip test` and `drip show` lay the last screen out twice more:

- **On a phone of 320 x 640 units**, about the smallest one, and on one of 360 x 740 with letters 1.3 times as large.
- **They tell what can be read or used and ends outside**, where nothing around it scrolls that way, each line of the app once. A picture may go over the edge, and so may what
  a `move` puts there, such as a drawer.
- **No test fails because of it.** Nobody can say for each app how small a phone may be. Only the last screen of a test counts, held upright.

### The profiler

- **It runs a test, because a test always does the same.** So it can run it again, and nobody has to repeat taps on a phone. Without a test it runs `main`.
- **Half of the runs ask for the time at each instruction**, and take off what the asking costs. That is much slower than usual, so these times only compare lines.
- **The other half measures whole steps.** There are up to ten of both, for about a second. The fastest run of each step and line counts, because in the others the computer did
  something else too.
- **The loop that asks is a copy of the usual one**, made by the compiler from the same source. Only the `drip` command has it. So the interpreter is as fast as before, and the phone's
  library stays as small. `./check` looks for it there.
- **A fetch has one of six reasons:** a view shows the source and it had no answer yet, the last fetch failed, it's older than `fresh for`, or `expire()`
  was called. Or the script called `refresh()` or `get()`. The view is named too, because a fetch that nobody expected mostly comes from a view that nobody thought of.
- The times are those of this computer. They say what is slow, not how long a phone takes.

**What a message should know:** the names, inputs and plugins of this very app. The checker is the same one for the editor and for
`--json`. `drip fix` changes something only when there is one right answer.

## Where app logic goes

| Work | Place |
|---|---|
| Rules, sums, what a web page means | Script |
| Reading HTML, requests, cookies, image recognition | Plugin |

A page that can't be read is a failure, not an empty list, so saved data stays.

## Dependencies

**None in the phone's library, and `check` keeps it so.** What others would take a crate for:

| For | Instead |
|---|---|
| Arena | Our own, about 200 lines, with custom allocators from Rust 1.100 |
| Layout | Our own rows, columns, stacks and grids. That's far less than all of CSS |
| Signatures and hashes | The phone's |
| HTTP, crypto, databases, image decoding | Plugins, and the phone's own |
| Searching text | Rust's library, then SIMD by hand if a measurement asks for it |
| Calling Java from Rust | The few functions we need, declared by hand |
| Random programs for tests | A small generator of our own |

Lean, Miri and Kani run on our machines only. A native half may use crates, and the app that picks it pays for their size.

## Risks

| Risk | Found out in |
|---|---|
| Memory cleanup makes the interpreter much slower | Step 1 |
| Live swap mixes up state while requests are running | Step 2 |
| The check has a hole | Steps 1 and 5, with the model and its proof |
| Our own layout has mistakes that a known one doesn't | Step 7 |
| Error messages are hard to follow | Step 4 |
| Lists as values copy more than expected | Steps 1 and 6 |
| Layout costs more than scripts. In Perigee it took 77% of a tap with 200 cards | Step 9 |
| Apple may refuse updates that add features | Before any iPhone work |
