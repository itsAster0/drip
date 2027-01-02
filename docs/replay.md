# Replaying what a user did

A user says "I tapped on my course and it was empty". The app can write down what happened, and with that file a developer sees the same on a
computer:

```
$ drip replay report.txt app.drip
1     0.0s  the app starts          asks Http.get
2     0.0s  the window is 392x800
3     0.4s  Http.get answers
4     2.1s  press("Attendance")     asks Http.get
5     2.9s  Http.get answers        has the bug Range 12:34 7:5

The bug at step 5:
app.drip:21:35: There is no item at this place of a list
```

`drip replay report.txt app.drip 3` shows the screen after step 3, as [`drip show`](design.md#docs-for-agents-and-people) does. `drip replay report.txt app.drip --test` writes the
whole thing as a `test` of the app.

## In an app

```
// app.drip
answer Bugs with reports
view Help() {
  toggle("Write down what I do, to find a mistake", on: helps) { on => helps = on; Replay.record(on) }
}

// plugins/reports.drip: only a plugin can answer an effect
answer Bugs {
  found(bug: text, release: text) {
    let said = Replay.now() else { return }
    reports.push(Report { bug, release, said })
  }
}
```

| Call | What it does |
|---|---|
| `Replay.record(on)` | Writes down what happens from the next start of the app on, or stops at once and deletes all of it |
| `Replay.now() -> text?` | What happened since this start |
| `Replay.before() -> text?` | What happened in the start before, for after a crash |
| `Replay.lately() -> text?` | What happened since this start, though nobody asked for `record` before. See [below](#a-bug-that-nobody-expected) |

- **Nothing is written before the app asks for it, and nothing leaves the phone by itself.** The app asks the user, shows the text if it wants, and
  sends it, as with [`Bugs`](native.md#the-log-and-bugs).
- It begins with the next start, because a replay needs all that happened from the beginning.
- The text can be read. So an app can show a user what it sends, and a developer can change a line of it.

Each of them gives its text once the app is done with what happens at the moment. So a report from `answer Bugs` has the step with the bug too.

## A bug that nobody expected

`record` has to be on before the bug. Most users never turn it on, so for them there is `lately`:

```
// plugins/reports.drip
state kept: text? = nil
pub fn report() -> text? { return kept }
pub fn done() { kept = nil }
answer Bugs { found(bug: text, release: text) { kept = Replay.lately() } }

// app.drip
use reports
answer Bugs with reports
view Sorry() {
  if let what = reports.report() {
    text("Something went wrong. May we send what happened? What you typed isn't in it.")
    button("Look at it") { go(Shows(what)) }
    button("Send it") {
      sent.push(what)
      reports.done()
    }
    button("No") { reports.done() }
  }
}
```

- **An app that calls `Replay.lately` anywhere has a recording from each start on, only in memory.** It's in no file, and gone when the app ends. No other
  app has it, and nothing has to be turned on.
- **What the user types, drops or draws is `hidden`**, also when it isn't `private`, because nobody had agreed yet. The number of letters is hidden too. Everything else is as in
  [what is in it](#what-is-in-it), so an answer of the web is there when it isn't `private`. So ask before you send it. What a native view hands over itself is there too, unless it's `private`.
- **It can be replayed**, because it begins with the start. Ten minutes of use are about 46 kB, so 1 MB is enough for most. After that the beginning stays, then comes
  `full`, and then the newest 64 kB. `drip replay` goes through the beginning and shows the newest lines for reading. A line has at most 1,000 bytes there.
- When `record` is on, `lately` gives the same as `now`. `Replay.record(false)` ends this one too, until the next start.
- **After a crash of the whole app it's gone.** For that there are `record` and `before`.

## What is in it

Everything that the engine hears from outside, because the rest follows from that:

```
drip replay 1
release 3-1f0c
module 8d0c2b1e..
clock 1780000000000
random 1234567890
5 start
saved main.name "Ada"
> ask http.Http.get 1
9 window 1080 2340 2.75 1.0 0 84 0 48 0 0 0 0
412 answer http.Http.get 1 false 0 nil "" ("[]", 200)
2100 tap 4f2a.0/99.0#3/77.1 500 500
> ask http.Http.get 2
+ active
9000 typed 11.0+0 hidden
9100 wake
```

- A line begins with the milliseconds since the engine began. `+` is the same moment as the line before, without a look at the screen between them. `>` is what the app did
  then. A replay compares the asks, tells and bugs.
- If the phone answers `Phone.language` or `Phone.zone` at once, `> answer` under `start` or `active` gives the effect, call number and result.
  A replay reads these answers before `main` or the app's `on App.active` runs. A later answer gets its own step. The app never waits for it.
- **A part of the screen** is named by the calls in the source that drew it, from the outside in, each with how many of the same there were before it. `#3` is the row of
  a list, and `+0` the first thing inside a part. These names stay when other code changes. Only a new `button` before other `button`s of the same view
  moves those on.
- **A list tells which row is at its top**, as in `scrolled 99.0 row 50 250`, where a quarter of that row is gone. It doesn't tell how far it is scrolled, because the
  letters on a computer have another size.
- `happened` is an event of a plugin, and `wakes` one that Android woke the app for, such as a button on a notice: `wakes notices.Notices.pressed 540000 ("lesson", "come")`.
  The number is how many milliseconds the app had for it. One that waits longer than that for `main` never happens.
- `wake` is a moment when only time went by, such as the end of a `wait`.
- `worked` is when a `worker fn` was done: `worked worker:main.parse(text) 1`. What it gave isn't there, because the replay works it out again. Only a bug that came from
  what else ran on the phone is, with its places in the worker: `worked worker:main.parse(text) 1 Memory 12:34`, or `Time` when too many calls waited.
- `saved` is what the phone had kept, when the app read it. Without a value there was nothing. Its records come at the end: `@0 | ("Ada", 3)`.
- `before` in the first lines says that the app also has the start before, and `lately` that it was only in memory.
- `clock` comes again when the user changed the time of the phone. Random numbers all come from the one after `random`. The script reads both without a pause,
  and its clock only moves between two runs, so a replay gives it the same times and numbers.

**What isn't in it:** what an effect was asked with, `log` lines, the size of any text, and how the screen looked. The first is known again in the
replay, and the last two would say something about a private text.

## Nothing private

The build knows what is [`private`](spec.md), so nobody has to think of it here:

| What | What the file has |
|---|---|
| A private part of an answer, of an event or of a `saved` | `hidden`. Whether there is a value at all is told, and of an `enum` in a list or one that contains itself, which case it is |
| Text in a field that is `secret` or shows something private | `typed .. hidden`, once for all letters after each other, so nobody can count them |
| A tap, a drag or a choice that gave something private a value at once, such as a key of an app's own PIN pad | `hidden`, without where it was, and once for all that come after each other |
| An event of a plugin that nothing in the app listens to | Its name, and `hidden` for each value |

One thing can still be counted: when the app does something after each letter, such as asking the web, there is a line for each time.

A replay puts something in place of what is hidden: `"hidden"`, 0, `false` or an empty list. It says where, and whoever knows a better value for the case can
write it into the file. A tap that is hidden does nothing in the replay until a part is written there.

What isn't `private` is in the file, such as the name in an answer. So a type that holds a password or a session has to say `private`, as for
[`log`](native.md#the-log-and-bugs) and the files of `saved`. For HTTP replies that carry OAuth tokens, mail bodies or one-time keys, use
[`Http.request`](native.md#headers-forms-in-parts-and-where-an-answer-came-from) with `private_body: true` or `extract_private: [...]`: `secret_body` and `secrets`
on `PrivatePage` are `private` and recorded as `hidden`. What Android gives a script over the [bridge](os.md) is `.Words` for the build, so a script that asks for a
secret has to ask with `os.hide(..)`. Then it's `.Secret`, and hidden.

## Where it is, and what it costs

- In the folder of the app that is in no backup: `no_backup/saved/replay/now` and `before` next to it, at most 2 MB each. After that comes a last line `full`, and the rest of the start is
  missing. Whoever wants to see more of it starts the app again.
- Each line goes to the file at once, so it's there after a crash. It isn't forced onto the disk, because only the app crashes and not the phone.
- **Off**, it costs a look at one file at the start and one comparison for each event and each changed value. **On**, it costs one short write for each event.
  A drag or a scroll that changed nothing is only written once.

### Measured

On 25 December 2026, on a server with 4 cores, so a phone takes longer. The time of the engine for one event, without what Android does with it. Each number is a median of 10 to 25 runs.

| | Before | Off | On |
|---|---|---|---|
| A tap that changes a text | 19.0 µs | 19.4 µs | 3 µs more |
| A letter in a field | 55.5 µs | 53.5 µs | 6 µs more |
| A step of a scroll | 17.2 µs | 16.4 µs | less than 1 µs more |

- **Off**, the difference is smaller than the one between two runs of the same version, which is up to 5 µs.
- The library for a phone with 64 bits is 62 kB larger, 1674 kB instead of 1611, or 31 kB of the download.
- `cargo test --release -p drip-android -- --ignored --nocapture what_it_costs` measures off and on again.

Only in memory, for `lately`, costs the same: on 31 December 2026, on another server, a tap took 10.9 µs without it and 11.9 µs with it, a letter 30.8 and 31.2, and a step of a scroll 10.0 and 10.8.

On the emulator, which has the storage of Android but the processor of a server:

| | Off | On |
|---|---|---|
| The engine for a tap | 26 µs | 30 µs |
| The engine for a letter | 44 µs | 48 µs |
| The engine for a step of a scroll, so for a frame | 22 µs | 20 µs |
| The thread of the engine for a tap in `demo`, with everything around it | 617 µs | 618 µs |
| The same for a frame of a thrown list | 272 µs | 275 µs |

- The first three are medians of 3 runs, the others of 8, and one run differs from the next by up to a third. The 4 µs for a tap and a letter fit what the server
  showed. For a frame there is nothing that can be measured: a scroll is written once, with what comes after it.
- **After ten minutes** of `report` in use without a rest, with 160 taps, 137 scrolls, 72 times back and 13 loaded pages, the file had 46 kB. 28 of them are the pages, and a tap is about 40 bytes. An app that
  loads larger pages has a larger file, up to the limit of 2 MB.

### Tried on a phone

[tools/android-replay](../tools/android-replay) lets a user do things in two apps on the emulator, brings what was written down to the computer, and goes through it there: with
[`report`](../android/demo/report.drip), who signs in with a password and a PIN, throws a list, goes to the home screen and comes back, and gets a new activity as after a change of the settings. Then Android wakes
the closed app for a job, the user presses a button of its notice, and opens the app. The other app is [`samples/phone`](../samples/phone/main.drip), which has pictures and marks from the web. Each step has to do the same as on the phone, the end has to show the
same texts, and nothing private may be in a file.

Two of these recordings are kept in [crates/drip/tests/replays](../crates/drip/tests/replays), so a change of the format can't break the old ones unseen. The test also takes a line away, or changes an answer, and has to
see it.

## Which release it needs

`Replay` is part of the engine, so it comes with an app from the store. The marks for what is private are in the module, so each update brings its own. An app that also runs with
an older engine asks with `has Replay`.

## The replay

- **It's the same code as on the phone**, with the renderer that tests have. Only the letters are others, so a list can have some more or fewer rows on
  the screen, and ask for the next page earlier or later.
- **With another version of the app** it goes on as far as it can, and says at which step the app first did something else: asked for something that it didn't ask
  for then or the other way round, had another bug, or has nothing at the place of a tap. So a developer sees whether a repair helps, with the file from
  before the repair.
- An answer goes to the same call of the same effect: the third answer of `Http.get` to the third call.
- A call without an answer in the file stays open, as it did on the phone.

**As a test:** `--test` writes what a person did with `press` and `write`, what came with `answer` and `happen`, what was saved with `earlier`, and the time with `Clock.move`. It has a
comment where something was hidden, and where no test can do a step, such as a drag or a `saved` of another file. A test has one answer for all calls of an effect in
the same step, so a comment is also where there were more. The last line is a `check` to fill in.

| It shows | When |
|---|---|
| The steps, each with what the app did then | Always |
| The line of each bug | It had one in this version |
| `From step 4 on it isn't the same as on the phone: ..` | The app did something else than its `>` lines say, or a step isn't possible |
| `Another version of the app wrote this down` | The module isn't the one that ran on the phone |

## Decisions

| Decision | Reason |
|---|---|
| It's written where events come into the engine, not in Kotlin and not in a script | Every event passes there once, with its order, and a replay is the same code from there on |
| It begins at the next start | From the middle, the state would have to be in it, with everything that somebody typed before they agreed |
| `lately` also begins with the start, and isn't a small window of the last minutes | A window can't be replayed, because the state at its begin is missing. Copies of the state would cost more and could have something in them that nobody thought of |
| Calling `lately` turns it on, and nothing else does | An app that never sends it doesn't pay for it, and nobody forgets to turn it on before the bug |
| `lately` stays in memory | A file would be something written down that nobody agreed to |
| The window has one pixel for each unit in the replay | Places are the numbers of the source then, as in `drip show`, and not those of one phone |
| Text, and not bytes | A user can see what is sent, and a developer can change it. It's a third larger, and nobody sends many |
| `>` lines, although they follow from the rest | Without them, a replay couldn't say that it differs |
| Marks for private values are in names in the module: ` ~2` after the name of an effect, a record or a state is its third place, and ` ~4:1` after that of an `enum` the second place in its case 4 | The format of a module stays, and so does what is proved about it. An engine that knows no marks doesn't look at them |
| A tap that sets something private is hidden, also when it's harmless | A PIN pad of the app itself looks like any other buttons. Whether a tap says something can only be seen by what it did. One that only empties something is told, so "Sign out" is there |
| Inputs of effects aren't written down | They are the largest part and often what a user typed, and the replay has them anyway |
| 2 MB, and the beginning stays, not the end | A replay from the middle is none. It's a day of taps or some forty large pages |
| `Replay.record(false)` deletes | Someone who says no doesn't want the old ones there either |
| Hidden letters and keys after each other are one line, with the time of the last | A real recording had six lines for a password of six letters |
| `--test` writes events with `happen` | A plugin's event can be repeated in a test, so only a drag, a scroll and a job are left as comments |
| A line of a wake has the time that Android gives it, as the line of a job | An event that waits for `main` for longer never happens, so a replay without the time could do more than the phone |
| No list of recordings, only this start and the one before | The app that wants more can save the text |
| No question to the user in the engine | How an app asks belongs to its design, and `Bugs` does the same |
