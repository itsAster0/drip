# Widgets on the home screen

**A proposal, nothing is built.** The owner decides first, see [the questions](#questions-for-the-owner).

A widget shows something of the app on the home screen, such as the next class. Android draws it in another app, the launcher, and none of our code runs there. The app hands
over a finished description (`RemoteViews`) made of a few kinds of parts: texts, pictures, bars, clocks and boxes. So our renderer can't draw it.

## How it would look in an app

```
use widgets

widget NextClass("Next class", wide: 2..4, high: 1..2) {
  [
    Scene { from: now, show: ClassCard(next) },
    Scene { from: next.ends, show: ClassCard(after_it) },
  ]
}

view ClassCard(it: Class) {
  column(look: .card, tap: day_link.write(it.day)) {
    text(it.course, .title)
    text("{it.room}, until {t.time(it.ends)}")
  }
}
```

- **The parts are ordinary views with the app's own looks and themes.** The same `ClassCard` can stand on a screen.
- **A widget gives a list of what to show from which moment on.** It's worked out before, so the picture changes on time without starting the app.
- **It's a word, as `job` is.** The app can have several, and `drip test` can ask what each shows and when.

## Three ways to draw it

| Way | Good | Bad |
|---|---|---|
| **A. Boxes from our own layout (recommended).** The engine lays the view out for the size of the widget, and the plugin writes each part as a part of Android at that place | Real texts, which stay sharp and which a screen reader reads. Each part can have its own tap. Same views and looks | Only simple parts. Android allows no fonts of the app there |
| **B. A picture.** The view is drawn off the screen, and the widget shows the image | Everything looks as in the app, also fonts, charts and gradients | One description for a screen reader, one tap for all, more memory, and a new picture for each size and for dark mode |
| **C. Records of its own**, such as `Card { title, line }`, for a few fixed forms | The least work, nothing new in the engine | Every widget of every app looks the same, and nothing of the app's views is used |

With A, a `canvas` can still go in as a picture of its own (B for that part alone), described by its `label`. That can come later.

## Rules

- **What a widget can't show doesn't build**, and the message names the part: a `list` that scrolls, `input`, `pager`, native views, motion, shaders, `drag`.
  `text`, `image`, `icon`, `box`, `row`, `column`, `grid`, a bar for progress and `tap` work.
- **A tap** opens a place in the app, by a link of the plugin `links`. A button can also run an event without opening the app, as `on Notices.pressed` does.
- **When it's worked out again:** when a `state` that it reads has changed and the event is over, at the end of a job, after the last scene, and when the user puts it
  there or changes its size. In between the app doesn't run.
- **Nothing runs when no such widget is on the home screen.**
- **A `private` value in one doesn't build.** Whoever holds the phone sees the home screen.
- **Dark mode:** the plugin hands over the colours for light and dark, and Android picks. On Android 11 and older the widget is worked out again instead.
- **No account is open:** the app says what to show then, such as "Sign in". The widget never keeps the picture of an account that was closed.
- **After a bug** the last good picture stays, and `Bugs` hears of it. A release that fails there counts as one that failed in a job.
- **Which widgets there are, their sizes and their titles need the store**, because Android reads them from the app. What they show can change over the air.

## What it needs

| Step | What | Where |
|---|---|---|
| 1 | The engine draws a view that is on no screen, for a given size, and gives its boxes. Public for every plugin: a view as a picture or a PDF needs the same | Engine, Kotlin |
| 2 | The compiler refuses parts that a plugin's drawing can't show, by a list that the plugin gives | Compiler |
| 3 | The plugin `widgets`: the word, the scenes on the disk, the alarms, the taps, and `drip native` writes what Android wants to know | Plugin |
| 4 | Tests on the emulator with a small launcher of our own, and `drip look` shows a widget at each size | Tools |

Nothing in it is in an app that doesn't `use widgets`, but for step 1, which is small.

**Later:** lists that scroll in a widget, the lock screen, widgets that the user sets up (such as which bus stop), iPhone.

## Questions for the owner

| Question | Proposal |
|---|---|
| Which way to draw? | A, with a `canvas` as a picture later |
| Are the app's own fonts needed at once? | No. With A a widget has the phone's font. Who needs another one waits for pictures |
| Buttons that run something without opening the app in the first version? | Yes. Notices have it already, so it's little |
| Should a widget be allowed to show `private` values when the app says so? | Not in the first version |
