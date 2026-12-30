# More for screens

What other toolkits have and Drip lacks: text that can be styled and marked, more gestures, more about sizes, and more to draw. Nothing here is new syntax.
It's all looks, views, lines in a view and functions, as before.

Four parts were built at the same time, and all of them are done. This page says what each one makes, and gives out the numbers, so that two parts never took the same one.

## Rules for all of it

- **No script runs in a frame.** What moves is told in advance, as a [track](views.md#tracks), and the renderer mixes the points.
- **The engine decides where everything is.** The renderer draws and says what the user did.
- **An app that doesn't use it pays nothing:** no bytes, no question, no listener.
- **Each new byte is described once** in `wire.rs` and `screen.rs` or `deliver.rs`, and read by the Kotlin renderer with the same limits. The tests that damage bytes cover it on both sides.
- **An older app says so.** Each thing has a name for `has ..`, and `drip release` finds what a build can't do.
- **What is `private` stays inside.** It can't be marked, dragged away or be in a picture.
- **Android 8 to 16.** What an older Android can't do has a fallback, in the [table](screen.md#older-android-and-accessibility).
- **No motion with "remove animations"**, except for what follows a finger.
- **A screen reader and a keyboard can do it too**, or it isn't the only way.
- Each thing has tests of the compiler, the layout and the renderer, a part in the [guide](guide/guide.md), and a row here that is ticked.

## A. Text and typing

- [x] **Looks for letters:** `slanted`, `underline`, `strike` and `even_digits`, each a `bool`. They go down to the parts inside, as `font` does. `even_digits` makes all digits equally wide,
  so a column of numbers stands straight. They count for `text`, `link`, `counting`, `button` and the pieces of a `paragraph`, and the first and the last for `input` too.
- [x] **Icons and pictures in a `paragraph`**, between the letters. Without a size, one is as tall as the letters next to it.
- [x] **`shrink_to: 12`** in a look: the letters get smaller, down to this size, until the text fits into its `lines` or its fixed `height`. The engine tries at most 6 sizes, and keeps the answer.
- [x] **`input` with more lines:** `lines: 5` in its look grows from one line to five, and then scrolls inside. Enter begins a new line there.
- [x] **The cursor:** `input(value, selection: at, select: new => { at = new }) { .. }` with `type Selection { from: int, to: int }`, counted as `text.len` counts. A `secret` field tells nothing.
- [x] **`text(value, selectable: true)`** and `paragraph(selectable: true)`: the user can mark and copy it, with Android's own handles and menu. A `private` value there is a mistake of the build.

## B. Fingers and scrolls

- [x] **More of a `drag`:** `from_x` and `from_y` are where in the part the finger went down. `speed_x` and `speed_y` are units in a second when it let go, and 0 before.
- [x] **`touch(down: spot => { .. }, up: spot => { .. })`**: a finger is on the part, and it's gone, also when a scroll took it.
- [x] **`tap_twice { spot => .. }`** besides a `tap`. Only a part that has it waits with the single tap, for as long as Android says.
- [x] **A slanted swipe** goes to the scroll or to the `drag` that lies closer to its way, and never to both. The first few units decide, for `scroll`, `list`, `pager` and `drag` in each other.
- [x] **`pager(.., scroll: at)`** with `let at = scrolled()`: `at.follow([0: 1, 100: 0])` counts in percent of a page, over all pages.
- [x] **`rest: [0, .Part(0.5), .Part(1)]`**: places of a `drag` can be parts of the part's own size. A number stands for units, as in `width`. `on drag.end` still gives units.
- [x] **A header that gets smaller:** `cut_top` and `cut_bottom` in a look take a number or a track, and hide so many units at that edge, for the eye and for a finger. Nothing is laid out again.
- [x] **`slip(74, first: true)`**: the bar takes the way of the finger before the scroll does, so a header is gone or back before the list moves.
- [x] **Dragging to another app:** `carry(words)` lets a long press take a text away. `takes { words => .. }` hears a text that was dropped on the part. A `private` text doesn't build.
- [x] **`strokes { points => .. }`** for a `canvas` to draw on: all places of the finger since the last time, with `x`, `y`, `force` and `time`, at most once a frame. What the engine hasn't fetched yet is put together.

## C. Sizes and the window

- [x] **`edges()`** in a view gives `Edges { top, bottom, start, end, keyboard }` in units. What reads it is drawn again when they change.
- [x] **`behind_bars { .. }`**: what is inside goes on behind the bars of the phone and the keyboard, and keeps clear of them by itself, with `edges()`.
- [x] **The page goes along with the keyboard**, from Android 11 on: whatever the engine moves because of the keyboard moves in the same frames as the keyboard. Nobody has to write anything.
- [x] **`in_sight()`** in a row says that all of this part stays above the keyboard while a field in it has the focus, and not only the field.
- [x] **`width: .Least`** and `height: .Least`: as small as it goes without breaking a word. `.Content` is as large as it wants, as before.
- [x] **`sized { width, height => .. }`** builds what is inside once its own size is known, and again when that changes. Its size can't come from what is inside, so it has `.Fill` or a fixed one, as a `list` does.
- [x] **`clipped(by: (width, height) => [PathStep])`** cuts the part around it by a path, for the eye and for a finger. `clipped(by: a, to: b, at: track)` goes from one shape to the other.

## D. Drawing and pictures

- [x] **`joined(first, [.And(b), .Without(c), .Common(d), .Either(e)], fill: ..)`** on a `canvas`: paths put together, from the left to the right.
- [x] **`svg_path("M4 4h16v16z")`** gives the steps of a path. A text that is written out is worked out when the app is built, and a wrong one is a mistake there.
- [x] **`effects: [.Blur(8), .Colors(grey(1)), .Shader(ripple(..))]`** in a look, for a box with all that is in it, one after the other. Before Android 12 a blur isn't drawn and colours still are.
  Before Android 13 a shader isn't either.
- [x] **`capture("ticket")`** gives a `Still` of the part with this `mark`, as it's on the screen now. It fails when something `private` or a view of a plugin is in it, as [`still`](views.md) does.

## The numbers

What one part takes, no other does. The rest of each description is in [screen.md](screen.md), once it's built.

| | A | B | C | D |
|---|---|---|---|---|
| Changes of `present` | 35 `select` | 36 `carries` | 37 `outline` | 38 `effects`, 39 `capture` |
| Events of `deliver` | 21 `selected` | 22 `touched`, 23 `tapped_twice`, 24 `dropped`, 25 `strokes` | | 26 `captured` |
| What a follow moves | | 5 `cut_top`, 6 `cut_bottom` | 7 how far an `outline` is on its way, from 0 to 1 | 8 a number of an effect |
| What it goes along | | 7 pages of a `scroll` with places to rest, where 1 is a page | | |
| Kinds of a shape | | | | 5 `joined` |
| Motions with a meaning | | | 65535 along with the keyboard | |

- **Fields of a look** in `told.rs` go to its end, after `mark`: those of A, then B, then D. Their numbers have no gaps.
- **`hears` becomes a `u16`.** 64 is `touch`, 128 `tap_twice`, 256 `strokes`, 512 `takes`. This is part B's.
- **A piece of a paragraph** begins with a `u8`: 0 a text, 1 a picture. This is part A's, and so is a `bool` for `selectable` in a paragraph (`shrink_to` is resolved by the engine via `measure` and sent as the scaled `Style.size`, so no extra wire `f32` is needed).

## Decisions

| Decision | Reason |
|---|---|
| No stream of all touches to a script | It would run a script up to 240 times a second. A `drag`, `touch` and `strokes` say what an app wants to know, and the renderer moves things by itself |
| No connection between scrolls that a script fills in | The same reason. `slip`, `rest` and `cut_top` say in advance what Compose's `NestedScrollConnection` works out in each frame |
| No part says how large it became, after it was drawn | It would need a second frame, and could go on for ever. `sized` knows it before, and `arranged` works it out |
| A header is cut and not laid out smaller | A layout for each frame of a scroll would need the engine in each frame |
| `selectable` stands at each text and not around many | Marking over several texts needs a layout for all of them together. A `paragraph` is one text already |
| Paths are put together in the renderer | Android can do it since version 5, and the engine would need much code for it |
