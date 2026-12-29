# Widgets on the home screen

A widget shows something of the app on the home screen, such as the next class. It lives in the plugin [`widgets`](../plugins/widgets.drip), and
`widgets_android` puts it there.

```
use widgets

widget NextClass("Next class", width: 250, height: 110) { place =>
  let next = next_class() else { return [widgets.Scene { from: Clock.now(), show: Free() }] }
  let after = class_after(next)
  return [
    widgets.Scene { from: Clock.now(), show: ClassCard(next) },
    widgets.Scene { from: next.ends, show: ClassCard(after) }
  ]
}

view ClassCard(it: Class) {
  column(look: .card, mark: widgets.opens("day/{it.day}")) {
    text(it.course, .title)
    text("{it.room}")
    row(look: .chip, mark: widgets.presses("here {it.id}")) { text("I'm here") }
  }
}

on Widgets.pressed { press => if press.button.starts("here ") { say_that_i_am_here() } }
```

- **The parts are ordinary views, with the app's looks, themes and fonts.** The same `ClassCard` can stand on a screen. The page around it has the
  size of the widget and no colour of its own, so the view brings its background.
- **It gives a list of what to show from which moment on.** All of it is drawn before, so the picture changes without starting the app.
- **`place` is the size, and whether the phone is dark.** The block runs once for each. Colours of the theme follow by themselves.
- **It's a word, as `job` is.** The app can have several. The user finds each under its title and can change its size.

| Part | Does |
|---|---|
| `widget Name("Title", width: 180, height: 110) { place => .. }` | A widget that starts about this large, in units |
| `widgets.Scene { from: time, show: Card(it) }` | What it shows from this moment on. Work out what the view needs before, because it's drawn later |
| `mark: widgets.opens(link)` | A tap on this part opens the link, from the plugin [`links`](phone.md#links) |
| `mark: widgets.presses("done")` | A tap on this part is an `on Widgets.pressed` with this `button`, and the app stays closed |
| `Widgets.draw(NextClass.name)` | Draws it again soon, such as after news from a server |

A tap beside all marks opens the app.

## When it's drawn

- When the user leaves the app.
- After a job, or an event such as a pressed button on a notice, while nobody sees the app. Also after `on Widgets.pressed`.
- When the last scene begins, but not within 15 minutes of the last drawing by default (`widgets.rest`, changeable with `settings widgets { rest: 30m }` in `app.drip`).
- When somebody puts it there or changes its size, after a restart, and with another clock, time zone or language.

**Nothing runs without such a widget on the home screen.** The block doesn't, and Android starts nothing for it.

- **When the block fails or a view has a bug, the last picture stays.** So a widget without a network still shows what it had. `Bugs` hears of the bug.
- **Nothing `private` is on a widget**, because whoever holds the phone sees the home screen. When a view shows such a value, the drawing fails
  with "the view shows something that is private". The build doesn't find it, so try each widget in a test.
- When no account is open, give a scene that says so, such as "Sign in". The app is drawn again when the user leaves it, so also after signing out.
- **A scene can begin some minutes late, ten at most while the phone is awake.** Android 12 and newer keep the exact minute for apps that the user has
  [allowed it](phone.md#jobs-at-a-moment).

## In tests

```
test "it shows the next class" {
  widgets.place(NextClass) else { return check(false) }
  check(widgets.words(NextClass, Clock.now()) == "Physics, AB1 204, I'm here")
  check(widgets.tap(NextClass, "I'm here", Clock.now()))
}
```

`place` puts it on the home screen and draws it, for a size and `dark: true` if you like. `words` is what a screen reader says at that moment.
`tap` finds a part by its mark or its words, and says whether it was there.

## What it costs, and what it can't

- **It's one picture.** Motion, what a finger drags, lists that scroll, text fields and native views do nothing in it. A view with a native view of a plugin fails.
- **It's drawn without the graphics chip.** So a [shader](shaders.md) shows its colour for phones that can't, and a blur behind a box shows only the fill.
- **The boxes for taps lie over the picture**, each with its own words for a screen reader.
- **Memory:** the home screen holds four bytes for each pixel, for each size that the phone gives it and for light and dark. Android refuses more than one
  and a half displays. The plugin first leaves out the other mode, then the other sizes, and then halves the picture.
- **Android 8 to 11 have one picture.** It changes to dark with the next drawing.
- **Which widgets there are, their titles and their first sizes need the store**, because Android reads them from the app. They are written out for
  that, so `"Class {n}"` is no title. What a widget shows changes over the air. `drip release` warns about a widget that the app from the store doesn't have.
- The app needs an [`Application` with `Home`](native.md#a-plugin-that-wakes-the-app), and its build has to [compile the resources](native.md#files-for-each-word).

## A view as a picture

The plugin has no way of its own to draw. `still` is there for every app, such as for a picture to share:

```
let it = still(Ticket(ticket), width: 320, height: 200) else fail
Share.image(it.image)
```

| Field | Holds |
|---|---|
| `image` | The picture, in a file that stays for a day |
| `words` | What a screen reader would say about it |
| `spots` | Each part with a `mark`: the mark as a text, its words, and `at` with `x`, `y`, `width` and `height` in units |

- It works without a screen, as in a job. The screen of the app doesn't change, and no `on open` of the view runs.
- **What the view reads isn't fetched.** A source that has nothing yet shows that, so wait for it before.
- It's as in the end, without motion. `dark: true` draws it for dark mode.
- It fails for a size over 4,000 units or 16 million pixels, for a view with a bug or a native view, and for something `private`.

## Why like this

| Decision | Reason |
|---|---|
| One picture, and no parts of Android's own | Everything looks as in the app, also fonts, charts and gradients. Android allows only a few kinds of parts there, and none of the app's fonts |
| Marks for taps | The plugin only needs to know where a part is. A `tap` in a view is code that would need the app to be awake |
| The scenes are drawn before | Android starts no app each time that a lesson ends. The alarm only puts another picture there |
| Drawn when the user leaves, and not at each change | Nobody sees the home screen before |

**Later:** lists that scroll, the lock screen, widgets that the user sets up such as which bus stop, a preview in Android's list of widgets, and iPhone.
