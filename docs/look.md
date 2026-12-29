# A look inside a running app

`drip look` shows what `print` can't: what an app asked the outside for, why a part of the screen isn't where it's expected, and which theme says
what a colour is. Three views, one command:

```
drip look network app.drip                       what `main` opens
drip look screen  app.drip "a failure"           a test, up to its end
drip look theme   app.drip --from report.txt     what somebody did on a phone, from a recording
```

| Setting | What it does |
|---|---|
| `--json` | The same for an editor or a script, one object |
| `--long 200` | So many letters of a value are shown. 80 without it |
| `--step 3` | With `--from`: up to this step, as [`drip replay`](replay.md) counts them |
| `--set accent=#C0322B` | Another value for one name of the theme, without a change of a file. `corners.card=8` when two groups have the name |

## The network

```
1  0s     `stops` was on the phone: ["a", "b"]
2  0s     Http.get("/stops", private)
     app.drip:9 in `fetch_stops`, for the source `stops`: `Stops` shows it, and it's older than `fresh for`
     after 1200ms: Page { body: "[..]", status: 200, cookies: private }
3  361s   Http.get("/stops", private)
     app.drip:9 in `fetch_stops`, for the source `stops`: `refresh()` was called
     after 80ms it failed: .Offline
```

It answers: which line asks twice, why a source is fetched again, what a server sent, whether an old answer came last. Each effect is there, also one
that nobody waits for, and each function that a test answers. A `saved` that the app read from the phone is a line too, because then nothing was
fetched for the first picture.

## The screen

`drip show` with the parts that only arrange others, so that the sizes add up, and with a reason behind each part that nobody can see:

| Reason | Found by |
|---|---|
| `no room: the row at app.drip:12 is 368 wide, and app.drip:13 takes all of it` | Its width or height is 0 |
| `out of sight: 340 below what the scroll at app.drip:8 shows` | It ends outside of a scroll or of the window |
| `covered by app.drip:20` | Something later in the order has a full colour and lies over all of it |
| `invisible: opacity is 0` | Its look, or that of a part around it |
| `cut after 2 lines` | The text needs more than its `lines` |

Then it says which views were drawn again in each step, and why, such as ``StoryRow of app.drip:123, 25 times: a `bookmarked` that it reads changed``.
Look fields that a built-in part ignores altogether (such as `corners` on a `text` or `fill` on a `scroll`) are caught before running by `drip check` as `W11`.

## The theme

Each name of the theme that counts now: its value, the line that says so, whether that is the app, a plugin or the language, what it is in the dark, and
how many parts of this screen have the colour. First comes what the phone adds: its size, dark or not, less motion. In the sample `shop` it shows that the
red of its button is a pale one of the language in the dark, because the app has only the light one.

With `--set`, all three views show the app with the other value. **On a phone, [an edit](live.md#an-edit-on-the-phone) of the line does it**: the
app goes on with its state, and the new colour is there in about a tenth of a second.

## Where it comes from

Nothing new runs in an app. There are two sources, and both are on the computer:

1. **A test, or `main`.** `drip` runs the app with the engine of the phone, and notes what the engine says anyway: what is asked for, with the places in
   the script that wait for it, and what `drip profile` keeps.
2. **A recording** of a real phone, which [`Replay`](replay.md) writes line by line while the app runs. `drip look` goes through it with the same engine.
   So the times and answers are those of the phone. `tools/android-look network app.drip` gets it from the app that runs on the emulator, without a
   change in that app. A recording ends with an edit, so the app has to be started again after one.

| Decision | Reason |
|---|---|
| The phone sends nothing new | A released app then has not a byte and not a step of this, and there is no door in an app that has to be shut |
| A recording, and not a connection to the app | What is private is taken out before it leaves the phone. It also works for a user's report, and a minute later |
| A command of its own, and not more in `drip show` | `drip show` is for a quick look and for tests. Its lines stay short |
| `after 80ms` is the time of the recording, or the one that a test says | A computer without a network has no other |
| Letters have a fixed size, as in tests | A recording has no sizes, because they would say how long a private text is |
| No filter and no search | A terminal has `grep`, and a script has `--json` |
| Left out: every value of every look, and each layout step | They are long, and no question in the samples needed them |

## Nothing private

What is [`private`](spec.md#private-values) is `private` in every line, by its type. That covers a part of an answer too, such as the cookies above.

**Its length isn't told either.** The size of a text on the screen would say it, and so would the place of what comes after it. So the build for `drip look`
marks each private text where it's drawn, and the letters of a test measure all of them like the word `private`. The app still has the real one, so
`shows` and `press` in a test do the same as always. `drip show` is built in the same way.

What an `if` or a `for` does because of a private value isn't followed, as everywhere in the language: five rows for five private items are five rows.
