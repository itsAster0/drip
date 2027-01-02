# Engine and renderer

The bytes between the engine and a renderer. The engine decides what is on the screen and where. The renderer draws it and
says what the user did. Both sides use it, but only for screens made in Rust. It is a draft until [step 7](plan.md) draws views.

## Rules

- Numbers are little-endian, without padding. `u8` `u16` `u32` `i32` `f32` have their usual size. A `text` is a `u32` with its
  number of bytes and then UTF-8. A `bool` is a `u8`, 0 or 1.
- Places and sizes are whole pixels of the phone. The engine turns the units of a script into pixels, so nothing is rounded
  twice. Font sizes are pixels too, with the user's font scale already in them, as `f32`.
- A **node** is a `u32` that the engine picks. Node 0 is the window: a box that always exists. The renderer only compares the
  numbers. For the engine the lower 20 bits are a slot, and the upper 12 count how often the slot was used, so the next node in
  a slot has another number.
- `x` starts at the left, also for languages written from right to left. The engine has mirrored already.
- The renderer checks every read against the end of the bytes. A block with a mistake is an error with the position in it, and
  never a crash without a message. What came before the mistake may be on the screen.
- Numbers have limits: an opacity is from 0 to 1, a place at most 2²⁹ pixels away. The renderer refuses others. A script can
  work out anything, so the engine moves a number to its limit first, and a colour or motion that no table has becomes none.
- The engine has a thread of its own. `present` and `deliver` never wait for the other side. `measure` is called on the
  engine's thread and answers at once.
- **One exception:** when the phone itself stood still for a moment, a fling can jump further than a list has rows. Then the renderer waits for the next
  block before it draws, for at most 16 ms, because a hole is worse than a frame that is a little late.

## `present`: what changed

One block for each change of the screen. It is shown in one frame. It starts with the version, `u8` 1. Then come changes until
the end, each a `u8` and its values:

| Nr | Change | Values | What it does |
|---|---|---|---|
| 1 | `make` | node, part `u8` | A new node, not on the screen yet |
| 2 | `put` | parent, node, index `u32` | Puts it into a `box` or `scroll`. One that is already somewhere is taken out first, and keeps its state. Then it goes before the child that has this index, or to the end when the index is the number of children |
| 3 | `drop` | node | Removes it and everything in it |
| 4 | `place` | node, x, y, width, height `i32`, motion `u16` | Where it is in its parent. Motion `65535` moves along with the phone's keyboard animation, or jumps when none runs |
| 5 | `look` | node, look, motion `u16` | How a `box` is drawn; a `text`, `counting` or `canvas` uses only `opacity` |
| 6 | `text` | node, paragraph | What a `text` shows |
| 7 | `image` | node, source text, fit `u8`, tint colour, four corners `f32` | 0 `fit`, 1 `fill`, 2 `stretch`. The source is a file in the app, or a path that begins with `/` for a file of a plugin. Radii run clockwise from top left in pixels (0 to 100,000), each capped at half the shorter visible side |
| 8 | `canvas` | node, shapes | What a `canvas` draws |
| 9 | `input` | node, run `u32`, value text, hint text, style, hint colour, kind `u8`, lines `u16`, on `bool`, purpose `u8`, bits `u8`, most `u16`, enter `u8` | See [typing](#typing) |
| 10 | `scroll` | node, flags `u8` (`0..=7`), width, height `i32` | The size of what is inside. Bit 0: across. Bit 1: clips across the scroll axis (`clip_cross`). Bit 2: shows Android's scroll bar (`bars`) |
| 11 | `scroll_to` | node, x, y `i32`, way `u8` | `0` jumps at once and ends a drag or fling. `1` moves smoothly (or jumps with "Remove animations") and yields to an active finger drag. `2` refines a running smooth scroll as unknown `list` heights become known, and is ignored once a user touch, wheel or screen reader action intervenes |
| 12 | `hears` | node, bits `u16` | 1 tap, 2 long press, 4 drag across, 8 drag up and down, 32 a drag that only gets what a scroll inside doesn't need, 64 touch, 128 tap twice, 256 strokes, 512 takes dropped text, only for a `box`. 16 scrolling, only for a `scroll` |
| 13 | `says` | node, role `u8`, state bits `u8`, label text, value text | For screen readers |
| 14 | `colors` | count `u16`, that many `u32` | The whole table of colours. Everything that uses one is drawn again, and nothing else happens |
| 15 | `motions` | count `u16`, that many motions | The whole table. Motion 0 is none and isn't in it, so the first one is 1 |
| 16 | `focus` | node | 0 takes the focus away and closes the keyboard |
| 17 | `phone` | node, name text, data | Of a `phone` or a `holder`: a view from a plugin, such as `maps.Map`. `data` is a `u32` with its size, and bytes that the renderer only passes on: the values of its inputs, as effects get theirs. A function is a number for `called` |
| 18 | `scroll_by` | node, x, y `i32` | Moves from where it is now, at once. A finger or a fling goes on from there. See [lists](#lists) |
| 19 | `follow` | node, count `u8`, that many follows | Values of a `box` (or `opacity` of a `text`, `counting` or `canvas`) that change by themselves or with a finger. All of them, so 0 ends it. See [what moves without the engine](#what-moves-without-the-engine) |
| 20 | `rest` | node, count `u16`, that many places `f32`, place `u16`, motion `u16` | Where a `box` that hears a drag, or a `scroll`, comes to rest, and the number of the place where it is |
| 21 | `light` | flags `u8` (`0..=3`) | Bit 0: whether the page is light (dark letters in the phone's bars). Bit 1: whether any `behind_bars` part is on the screen (turns off bar contrast scrim and opens display cutout on Android 9–14 while on screen, restoring both when gone). It has nothing to do with one node |
| 22 | `offers` | node, count `u8`, that many names | What else can be done with a `box`, for whoever can't swipe. See [another way](#another-way-than-a-swipe) |
| 23 | `zoom` | node, most `f32`, now `f32` | How much larger two fingers can make the only child of a `box`, and how much larger it is. Both from 1 to 100, and a most of 1 ends it |
| 24 | `tip` | node, text | What a `box` is, in Android's [tooltip](#a-tooltip). Empty ends it |
| 25 | `share` | to node, from node, motion `u16`, along `u8` | Moves `to` from `from`'s live visual bounds, look and content. Emitted after `to` is placed and before `from` is dropped. `along`: 0 own motion, 1 back gesture (reserved for between-screens) |
| 26 | `marks` | node (`scroll`), count `u16`, that many `(place i32, past bool)` | Thresholds in pixels (`0..=2²⁹`) that the renderer watches for `passed`, each with whether the engine currently considers it past. One below 0 is no place, but how far the user has to scroll the other way until it counts as a turn, and `past` says that it went down last. No marks clear them |
| 27 | `rest_tick` | Same as `rest` | Also ask for a clock tick when a finger chooses a different place |
| 28 | `scale` | pixels for one unit `f32`, font scale `f32` | Effective display density and font scale (`0.001..=100`) chosen by the engine for the screen and native plugin views. Emitted before `make` on frame 1 and whenever display size changes |
| 29 | `shaders` | developing `bool`, count `u16`, that many AGSL texts | The whole table of shader programs, omitted when the app uses none. Compiled once off the UI thread; refused programs fall back to each paint's `else` colour and log one line when `developing` is true |
| 30 | `paints` | count `u16`, that many shader fills | The whole table of live shader fills referenced by colour kind 3, omitted when none are live. Each fill is `program u16`, fallback colour (kind 0–2), count `u8` of uniforms (0 float `f32`, 1 colour kind 0–2, 2 track: `along` + `again bool` + `u16` points of 2 × `f32`, 3 int `i32`) |
| 31 | `counting` | node, paragraph, run `u32`, motion `u16`, from and to `f64`, decimals `u8` (0 to 18), then texts: ten digits, the point, the sign between groups; three `u8`: the digits in the last group, in the others, and how many have to be before the first sign; then texts: minus, before and after the number | Of a `counting`. The paragraph is what it says at the end. A new `run` begins a count from the number that is seen, and the first one from `from`. Motion 0 shows the paragraph at once |
| 32 | `takes_back` | on `bool` | Whether the app does something with the phone's back: a page to go back to, something over the page, or an `on back`. A new renderer begins with no. See [the back gesture](#the-back-gesture) |
| 33 | `slip` | node, height `f32`, place `u8`, flags `u8` | How far a bar can go away with the upright scrolls in a `box`, in pixels. A height of 0 ends it. Place 0 leaves it where it is, 1 begins with the bar away, and 2 brings it back. Flag bit 0 (`first`) makes the bar take the finger's and fling's way before the scroll moves, in both directions. Flag bit 1 (`stay`) leaves the bar where the finger leaves it instead of going to an end. See [below](#what-moves-without-the-engine) |
| 34 | `event` | number `u32`, value `f32` | What a plugin sent last with the event of this number, for all that follows it. It comes before or after the first `follow` with it |
| 35 | `select` | node (`input`), run `u32`, from `i32`, to `i32` | Moves the cursor or marked range of a non-hidden `input`, counted in Unicode code points (`0..=2²⁹`). Dropped if `run` is older than what the user has typed; places past the end move to the end |
| 36 | `carries` | node, text | Plain text that a long press on a `box` drags out to this or another app (`startDragAndDrop` with `DRAG_FLAG_GLOBAL`). Empty ends it |
| 37 | `outline` | node, at `f32` (0 to 1), first path (count `u32` ≤ 50,000, steps as in a canvas path with points in -100,000..100,000), second path (same; when non-empty, both together ≤ 2,000) | Cuts a `box` or `holder` by a path, for the eye and for a finger. An empty first path clears it. With a non-empty second path, `at` (or follow value 7) mixes between the two shapes: directly when both have the same step kinds in order, otherwise evenly sampled part by part when both have as many closed parts, and any extra part opens from or shrinks to its own centre |
| 38 | `effects` | node (`box` or `holder`), count `u8` (0 to 8), that many effects | Visual effects on the box and everything in it, in list order (0 ends them). Each starts with its kind `u8`: 0 blur (`radius f32` in pixels, 0 to 200), 1 colour table (20 × `f32` in `-100..=100`, offsets in 0..1), 2 shader (`paint u16` into `paints`) |
| 39 | `capture` | token `u32` (not 0), node (not window) | Draws the node to a PNG file in the background and answers with `captured`. The renderer double-checks that no native view or non-empty secret field is inside and that the picture is at most 16,000,000 pixels |
| 40 | `above_flights` | node (`box` or `holder`, not window), above `bool` | Keeps the box drawn and hit-tested above flying `shared` parts while they move, when attached, visible and not on an exiting page or behind a modal |

Parts: 1 `box`, 2 `text`, 3 `image`, 4 `canvas`, 5 `input`, 6 `scroll`, 7 `phone`, 8 `holder`, 9 `counting`. Children are drawn in order, the last on
top. A `holder` is a `box`, but nobody can zoom it, and its children are inside a [view from a plugin](native.md#views-inside-a-native-view), which it
gets with `phone`.
A box doesn't cut off its children unless its look says so. A scroll clips both axes unless `clip_cross` is false, in which case it clips only along its scroll axis. It shows no scroll bar unless `bars` is true. A field with several lines keeps Android's scroll bar while its text moves, because nothing else there says that there is more.

**Colour**: a kind `u8` and a `u32`. Kind 0 is none, 1 is `0xAARRGGBB`, 2 is a place in the table from `colors`, 3 is a place in the table from `paints` (only on box fill, pressed fill, and canvas figure fill or line).

**Look**: fill colour, second colour `gradient` and its angle `f32` in degrees as in CSS (180 goes down), corners 4 × `f32` (top left, top right, bottom right, bottom
left), border width `f32`, colour and dash length `f32` (0 is solid), shadow blur `f32`, down `f32` and colour, opacity `f32`, scale `f32`, to the right and down from its place 2 × `f32`, turned clockwise in degrees `f32`, blur behind `f32`, cut
off `bool`, cut top `f32`, cut bottom `f32`. Then `pressed` `bool`: when 1, the opacity, scale, fill, corners, place and turn while a finger is on it follow, as above. So a press shows at once,
without asking the engine.

**Paragraph**: a style, align `u8` (0 start, 1 centre, 2 end), lines `u16` (0 is no limit, and a cut-off end shows `…`), `selectable` `bool` (1 allows Android text selection handles and copy menu), and a
count `u16` of pieces. Each piece starts with its kind `u8`:
- `0` is a text piece: a text, a style and a link `u16` (0 is none, and a tap on another one sends its number; pieces next to each other with the same number are one link).
- `1` is an inline picture: source text, width `f32` and height `f32` (pixels, 0.01..10,000), fit `u8` (0 fit, 1 fill, 2 stretch), tint colour, corners 4 × `f32` (pixels, 0..100,000), and spoken description text (`about`, empty if none). The renderer reserves the fixed box while measuring without loading the file, and decodes the image asynchronously to draw.
The first style is for an empty text.

**Style**: font text (empty is the phone's own), size `f32`, weight `u16`, slanted `bool`, line height `f32` (0 is the font's
own), space between letters `f32`, colour, colour behind the letters, bits `u8` (1 underline, 2 strike through, 4 digits of the same width).

**Shape**: 1 line (4 × `f32`), 2 rectangle (4 × `f32`, corner `f32`), 3 circle (3 × `f32`), 4 path (a count `u32` of up to 50,000 steps: 0 move
2 × `f32`, 1 line 2, 2 curve 6, 3 close), 5 joined (a first path as in 4, a count `u8` of 1 to 64 operations, and each an op `u8` — 0 union, 1 difference, 2 intersection, 3 xor — followed by its path; total steps at most 50,000; if `Path.op` returns false, the first path is drawn). Each starts with its kind `u8` and ends with fill colour, line colour, line width `f32`,
round ends `bool`, optional fill gradient, optional line gradient, and dashes: a count `u8` (0 for solid, or an even number from 2 to
32) followed by that many non-negative lengths `f32` in pixels (at most 100,000, sum > 0). A gradient starts with its kind `u8`: 0 is
none, 1 linear (`x1, y1, x2, y2` `f32`), 2 radial (`cx, cy` `f32`, `radius` `f32` in 0.001..100,000), 3 sweep (`cx, cy` `f32`, `from`
`f32`, `by` `f32` in -360..360 with `|by| >= 0.001`), followed by a stop count `u8` (2 to 32) and that many non-decreasing `(at f32 in 0..1, colour)` pairs.
The count of shapes is a `u32` in front.

**Motion**: kind `u8`. 1 is a time in ms `f32` and a curve of 4 × `f32`, as `cubic-bezier` in CSS. 2 is a spring with a mass of 1: stiffness and
damping `f32`, in units of a second. A new change to the same node starts from where it is now, and a spring keeps its speed. With "remove animations" on, everything jumps to the
end.

**Roles**: 0 none, 1 button, 2 switch, 3 checkbox, 4 radio, 5 heading, 6 image, 7 link, 8 slider, 9 tab, 10 progress. State bits: 1 can be on,
2 is on, 4 selected, 8 disabled, 16 hidden from screen readers, 32 lies over the screen as a dialog does, 64 is said when it comes and when it changes, wherever the reader is. A screen reader finds nothing of what
comes before a node with 32 in the window, and announces the first text in it. A slider that hears drags across can be moved by a screen reader
too: the renderer sends a drag of a twentieth of its width, and of more when the value stayed the same.

What has a role or a label speaks for all that is in it, so a screen reader stops there once.

### A renderer that starts anew

Android can make the activity again, and with it the renderer. The engine stays, with every state. A new renderer has only the window, so the
engine sends it one block with all there is. That needs no change of its own.

1. The old renderer sends `scrolled` for each scroll, also for one that doesn't hear it. The engine keeps those places. After that it sends nothing.
2. The new one sends `window`. The engine sends nothing before that, because it knows no size.
3. The first block has both tables, every node, a `scroll_to` for each place that was kept, and `focus` for the field that had the keyboard.
   Nothing comes in with a motion, and what was on its way out is gone. All texts are measured again.

**A block that the old one never showed:** Android closes it while blocks are still on their way. So the engine counts a `scroll_to` or
`scroll_by` as done once it's sent, until a `scrolled` says otherwise. Else a list whose guesses just changed would jump by the difference.

**Why the old one tells the places:** otherwise each scroll would have to tell the engine of every frame, only for this. What only the renderer
has is lost: the marked part of a text, a fling, and what the view of a plugin holds itself.

## `measure`: how large a text is

The engine sends a count `u32` of questions: the greatest width `i32` (-1 is no limit; -2 asks only for the widest unbroken word,
used under a layout of one's own or `.Least`) and a paragraph. For each, the answer is
width, height, first baseline and number of lines as `i32`, rounded up (for -2, `[word, 0, 0, 0]`). A width that is rounded down would break a line that
fits. The renderer keeps the layout and draws the same one later, so both always agree.

## `deliver`: what the user did

The renderer doesn't wait, so an event can come after its node has gone or has stopped hearing it. The engine drops those. A
mistake in the bytes is an error with its position, as in `present`.

One block for each event. It starts with a `u8`:

| Nr | Event | Values |
|---|---|---|
| 1 | `tap` | node, x, y `f32` from the left and the top of the box. The middle when it came from a keyboard or a screen reader |
| 2 | `long` | node |
| 3 | `drag` | node, state `u8` (0 begins, 1 moves, 2 ends, 3 taken away), x, y `f32` since it began, speed x, y `f32` in pixels a second when it let go (0 before), from x, y `f32` where in the box the finger went down (the middle when it came from a keyboard or a screen reader) |
| 4 | `scrolled` | node, x, y `i32`. At most once for each frame |
| 5 | `typed` | node, run `u32`, value text |
| 6 | `submit` | node. The enter key of a one-line input |
| 7 | `focus` | node, on `bool`. A field, or a box that the Tab key reached |
| 8 | `back` | The phone's back |
| 9 | `window` | width, height `i32`, pixels for one unit `f32`, font scale `f32`, free edges 4 × `i32` (left, top, right, bottom), keyboard height `i32`, dark `bool`, less motion `bool`, right to left `bool`, display short side `i32` (`0` means `min(width, height)`). What lies on the window goes on behind the free edges and the keyboard, and the engine keeps what is inside clear of them. When one part with a colour fills a page from edge to edge, that part goes on behind them too |
| 10 | `pictured` | node, width, height `i32`. An image is ready. 0 and 0 is a failure |
| 11 | `rests` | node, place `u16`. A finger has let go, and the part goes to this place |
| 12 | `link` | node, link `u16`. A tap on a link in a text |
| 13 | `offer` | node, which `u8`. One of the names of `offers`, where the first is 0 |
| 14 | `backs` | on `bool`, from the right `bool`. The phone's back gesture begins, or was given up and the page is in its place again. `back` comes when the user goes through with it |
| 15 | `arrives` | node. A box that a finger let go of has come all the way to its place |
| 16 | `zoomed` | node, scale `f32`. What is in a box with `zoom` is so much larger now, and rests |
| 17 | `called` | node, function `i64`, then [values](../android/README.md) with their count. The view of a plugin calls a function whose number was in its data |
| 18 | `passed` | node (`scroll`), which `u16`, past `bool`. Sent once each time the scroll crosses mark `which` (`offset > 0` for place 0, `offset >= place` otherwise), or turns for a mark below 0: `past` is true when it goes down now, and false when it goes up or is at 0. Never per frame |
| 19 | `slipped` | node, away `bool`. The bar of a `slip` is away now (past half its height), or back. Sent when it comes to rest, not per frame |
| 20 | `stands` | node (`scroll` with `rest`), place `u16`. It has come all the way to this place, after `rests` or another place from the engine. Until then the engine keeps every page that can be seen on the way |
| 21 | `selected` | node (`input`), run `u32`, from `i32`, to `i32`. Sent at most once per message round when the cursor or marked range changes in a non-hidden field that listens (bit 8 of `input` bits), counted in Unicode code points (`0..=2²⁹`). Never sent for a `secret` field or while the text isn't known by the engine. Old runs are dropped by the engine |
| 22 | `touched` | node, down `bool`, x, y `f32` from the left and the top of the box. `down` false always comes once after `down` true |
| 23 | `tapped_twice` | node, x, y `f32` from the left and the top of the box, after two taps within Android's double-tap timeout |
| 24 | `dropped` | node, words text (non-empty, at most 100,000 UTF-16 code units). Plain text from `item.text` dropped onto a `box` that hears `takes` (URIs and Intents are never opened) |
| 25 | `strokes` | node, count `u16` (1 to 256), then that many `(x f32, y f32, force f32 in 0..1, time i32 >= 0)` points from the left and top of the box. `time` is 0 at the first point of each stroke and at least 1 for every later point of that stroke. Sent at most once a frame; queued batches for the same node are merged. **Thinning rule** (same in the renderer and the engine inbox): whenever a batch already has 256 points and another point arrives, it is thinned in place before appending — every pinned point stays (index `0`, index `255`, every stroke start with `time == 0`, and every stroke end right before a `time == 0`), and in each run of interior points between them every second point starting with the first (1st, 3rd, 5th, …) is dropped; only when all 256 points are pinned are indices `0`, `255` and even indices kept |
| 26 | `captured` | token `u32` (not 0), ok `bool`, text (file path when `ok`, error message otherwise). Answers `capture` even if the node has since left the screen |

## Lists

A list only has the rows near the visible part. The engine guesses how tall the others are. When a guess above the visible
part was wrong, the rows get new places and the same block has a `scroll_by` with the difference, so nothing seems to move.
The engine can't use `scroll_to` for this, because the user has scrolled on since the last `scrolled`.

In one block a `scroll_by` after a `scroll_to` counts from there, and one before it does nothing.

A scroll is only kept inside its content after the whole block, because the size can come before or after the `scroll_by`.
When that moves it, the renderer sends `scrolled`.

## What moves without the engine

No frame waits for the engine, and no script runs in one. The engine sends in advance what will move, and the renderer finds two points and mixes them.

**A follow** is one value of a box: which one `u8`, what it goes along `u8`, a number `u32`, again `bool`, and points: a count `u16`, then for each
the place on the way `f32` and the value there `f32`.

| Value | | Goes along | | The number |
|---|---|---|---|---|
| 0 | Opacity | 0 | Milliseconds since it was told | Another one begins it again |
| 1 | Scale | 1 | How far a finger has moved a `box` to the right, and where that box rests | Node |
| 2 | Pixels to the right | 2 | The same down | Node |
| 3 | Pixels down | 3 | How far a `scroll` is from its left or its top | Node |
| 4 | Degrees, clockwise | 4 | How far the back gesture is, from 0 to 1 | 0 |
| 5 | Pixels cut from the top | 5 | How far the bar of a `slip` has gone away, in pixels | Node of the `box` with the `slip` |
| 6 | Pixels cut from the bottom | 6 | The number that a plugin sent last with an event, in its own unit | Of the event, as in `event` |
| 7 | How far an `outline` is on its way, from 0 to 1 | 7 | How far a `scroll` with places to rest (a `pager`) is across its pages, where 1 is one page | Node |
| 8 | Number of an effect (followed by its `u8` place `0..7` in `effects`) | | | |

- Between two points it goes straight, and outside it stays at the last one. With `again` it begins at the first point after the last. Without any
  point the value is the way itself, so a sheet that is moved by a finger needs no points. A time needs at least one.
- What follows counts in place of the same value of the look.
- **The points are in the change, and not in a table as motions are.** A table would never get shorter, because points can come from a state. Most
  tracks are used once, and the longest has 65 points, which is half a kilobyte.
- A `follow` comes after all that is made in the same block, so a header can follow a list below it. When what it follows leaves the screen, the
  engine sends the ones that are left.
- **What follows the scroll that it's in lies over the others there**, for the eye and for a finger. That is a header that stays at the top of a list.
- With "remove animations" a time is at its last point at once, or stays at the first one when it repeats. What follows a finger goes on.

**Scroll marks (`marks` and `passed`).** A `scroll` with `marks` checks its offset against each mark in pixels (`offset > 0` for place 0, `offset >= place` otherwise) on scroll and after `settle` (once `scroll_to`, `scroll_by` and range clamping have run). Only when the boolean side differs from `past` does it update `past` and send `passed`. Because `marks` carries the engine's last known `past` state and `deliver` updates it when `passed` arrives, a changed threshold, shorter content, or a returning screen fires once if and only if the side actually changed, and never per frame.

**Shared parts (`share`).** When a `shared` box leaves and one with the same key arrives in one block — on one screen, or between two pages that change places on `go`, `back` or `open` — the engine sends `share` after `make`/`put`/`place`/`look` for `to` and before `drop` for `from`. Both `to` and `from` must be existing child boxes (`box` or `holder`, never the window, and `to != from`), `motion` must be in the table, and `along` is 0 (own motion) or 1 (back gesture). For `along` 0, `from` is dropped in the same block (even if its departing page fades out over 200 ms with `says` hidden and disabled so fingers and screen readers pass straight to the new page). The renderer captures `from`'s live window bounds (including scroll or an active flight), look and children before `drop` removes `from`, then starts the flight after `scroll_to`/`scroll_by` settle so both scroll positions count. For `along` 1 (back gesture), `to` is on the newly woken page below and `from` stays live on the top page (not dropped): one overlay copy interpolates from `from` to `to` along the gesture progress (0 to 1), with zero engine traffic per frame. While flying, `to` draws in the window overlay above neighbours and unclipped by scrolls; any active non-exiting box with `above_flights` draws and receives touches above the flights, touches otherwise hitting a flight go to `to`, and screen readers see only one screen and one copy. With `motion` 0 or "remove animations" on, it jumps at once.

**A bar that goes along (`slip`).** The renderer adds up how far each upright scroll in the box really moved by a finger, a fling, a wheel or a screen reader's page, and keeps the sum
between 0 and the height. The stretch at an end moves nothing, and neither do `scroll_to`, `scroll_by`, a place that is restored or other sizes. When no finger is down and
nothing flies, a sum in between goes to the closer end with a spring (stiffness 1400, damping ratio 0.9), or at once with "remove animations". With the `stay` flag, it stays
where the finger leaves it instead, and `slipped` says it is away past half the height. It goes to 0 when it is at the top of the outermost scroll that moved last,
or the one that is here now, also when there is none, with place 2, or for a screen reader. `slipped` tells the engine whether it is away, so that a renderer that begins anew gets it back.

**An event of a plugin (`event`).** A sensor speaks some times in a second and not in each frame. So the renderer brings what follows it two thirds of the way in 60 ms, and to the
number itself 420 ms after the last one. Then no frame is drawn any more until the next. It begins at 0, and with "remove animations" it stays there: this is only for the eye. A renderer that
begins anew gets the last number of each again. The engine tells the plugin to listen only while the renderer has something that follows the event.

**Coming to rest.** When the finger lets go, the renderer takes the next place in its way, or the closest one when it's slow. It uses the given motion (0 means the usual spring that never goes too far) and sends `rests` at once, so the script can begin while the part still moves. A box without places goes back to 0. The
finger can't pull it past the first or the last one.

- A new `place` in `rest` goes there by the same motion. New places, as in a wider window, count at once.
- When another place is more than 7 places away, the renderer first jumps to 7 before it. The engine makes the pages of a pager by the same number.
- `place` is the one that the engine knew last. It takes over what `rests` says, so nothing is sent back.
- **With 32 in `hears`** a list in a sheet goes first: pulled down, it scrolls to its start, and what is left moves the sheet. Pulled up, a sheet that
  isn't all the way open goes there first.

A box with places says in `drag` where it is, and one without says how far the finger went. Only the first can begin somewhere else than at 0.

## How many frames in a second

From Android 15 on each view says how many frames it needs, and most get about 60. Drip only says what Android can't see by itself.

| What moves | Who asks | For how long |
|---|---|---|
| A list or a page, by a finger, a fling or the script | A scroll box tells Android its speed, as Android's own `ScrollView` does. Fast gets 120 Hz, slower 80 and very slow 60 | One frame, so a page at rest asks for nothing |
| A part that goes to another place | Android sees it and gives more | While it moves |
| Anything under a finger | Android, for each touch | Until a moment after it |
| What only fades, grows, turns or changes its colour | Nobody, so it's about 60 Hz | A turning sign can go on for minutes, and would cost battery for nothing |

Before Android 15 the phone decides alone, and a [tablet with 90 Hz](speed.md#real-devices) used them all. An app could only ask for its whole window
there, and Android can drop a frame at each change, so Drip doesn't.

## The back gesture

From Android 14 on the page follows the finger that comes in from the edge, and the one below can be seen.

1. The renderer sends `backs`. The engine draws the page below (hidden from screen readers while peeking, with its scroll position and typed text kept), under the other one, and lets that one follow the gesture: to nine tenths of its size and a little
   aside. That is a `follow` along 4, so no frame waits for the engine. Matching `shared` parts that are in sight on both pages receive `share` with `along` 1 (`to` on the page below, `from` on the top page, without dropping `from`), so one overlay copy moves smoothly from `from` to `to` along the gesture's 0 to 1 progress.
2. When the user gives up, the renderer brings the page and any shared part back to `from` by a spring (keeping the finger's speed), and then sends `backs` again. The page below goes, and keeps its state.
3. When the user goes through with it, `back` comes as ever. The top page fades from where it is (ignoring touches and screen readers immediately), the one below is there already, and the engine sends `share` with `along` 0 for each matching pair (dropping `from`) so the flight continues from its live mid-gesture place without jumping back.

- **A shared part goes its way with the finger.** `share` with `along` 1 comes in the block that draws the page below, and both boxes stay. The part is seen once, over both
  pages: at 0 where `from` is, at 1 where `to` is. Both are read anew for each frame, so their pages' motion and scroll count, and so does a flight that hadn't landed. When the user
  gives up, the part goes back with the page. When not, `share` with `along` 0 goes on from where it's seen. Until then taps do nothing, and a screen reader finds only `from`.
- **A page that is only seen this way starts no fetch**, because it's still under another one.
- What lies over a page, such as a dialog, just closes, and an [`on back`](views.md#the-phones-back) just runs. No page moves for either.
- **From Android 13 on the renderer asks for the back exactly while `takes_back` is true.** Without that Android leaves the app and
  shows its home below the finger, which it can do only for an app that said so before the finger came. On Android 12 and older every press
  comes through `onBackPressed`, and the engine leaves the app.
- Before Android 14, and for a back by a key, there is only `back`.

**`arrives` is the only end of a motion that is sent.** How long all others take is known to the [engine's own clock](views.md#coming-going-and-changing). Only a part that a
finger let go of moves by a spring that begins with the speed of that finger.

## Zoom

The renderer does it alone. The engine only keeps the last scale, for a renderer that starts anew.

- Two fingers scale what is between them, and so do two quick taps, to 2.5 times and back. The wheel does with the control key. Then one finger moves it, up to its
  edges, and throws it.
- **At an edge, a scroll or a pager around it goes on**, so a larger picture doesn't hold anyone.
- Everything in it can be tapped at its new place, and a screen reader finds it there. Letters stay sharp, and pictures get more pixels when it rests.
- **It's a box and not a property of `scroll`**, as planned first. A scroll goes one way, and a larger page goes both ways. A box works in a pager and in a page that
  scrolls too.

## Links in a text

- A tap up to 12 units next to a link counts, because letters are smaller than a finger. A tap further away goes to the part around the text.
- While a finger is on a link, and when the keyboard is at it, its colour lies behind it.
- The Tab key stops at each link, and Enter follows it.
- A screen reader reads the text as a whole and lists its links, as in a page of the web. A box that speaks for what is in it leaves a text with links
  out, because that has a stop of its own.

## Another way than a swipe

Some people can't swipe, and a screen reader takes the finger for itself. `offers` gives a box names for what a swipe does.

| Who | Finds them |
|---|---|
| A finger or a mouse | In a menu, after a long press or with the other button |
| The keyboard | In the same menu, with the menu key or shift and F10. Enter opens it too when the box takes no tap. The Tab key stops there |
| A screen reader | In its own menu of actions |

- **The menu is Android's own**, so that it looks as in other apps and works with everything above.
- They are a change of their own and not in `says`, because few boxes have any, and one can have them without any role.

## A tooltip

`tip` says what a box is, such as a button with only an icon. The renderer gives the words to Android, which shows them after a long press and under
a mouse that rests, at a place with room. When the box has no text and no label, a screen reader calls it that.

- **It's Android's own**, so it looks and goes away as in other apps. A theme can't change it.
- **It takes no tap away.** Android gives every touch to a view with a tooltip. So the renderer passes a tap on to the card around it when the box
  itself takes none.
- A box that hears a long press (`hold`) or has `offers` keeps those, and shows its tooltip only under a mouse.

## A mouse and a keyboard

The renderer does all of this alone, without bytes of its own. Some people can't use a finger, and a tablet can have both.

- The wheel scrolls what is under it, and what that can't use goes to the scroll around it. With the shift key it goes sideways. A scroll with places to
  rest goes one place further for each turn. The renderer looks for the part under the mouse by itself, because Android 14 takes the x of the mouse for its
  y there.
- The other button of a mouse is a long press.
- Tab goes to the next part that can be tapped, and Android shows a frame around it. The first press after a finger does that too, and isn't lost. Enter and the space bar tap it. What is off, and what lies
  behind a dialog, is left out. On a slider, left and right move it as a screen reader does.

## Typing

The user types faster than a script answers, so the field always shows what was typed. Each `typed` counts the run up by one.
An `input` from the engine carries the last run it knew. If the user has typed since, the renderer drops its value and takes the
rest. The engine then hears the newer value anyway.

An empty value is different, because nobody would empty the field again: a tap on "send" comes only once. If the user has only added letters since that run,
the renderer takes away what was there then, keeps the new letters and sends `typed`. For that it keeps how long the text was at each of the last 16
runs, and no text.

When the field with the keyboard leaves the screen and no other one gets the focus in the same block, the engine sends `focus` 0, so the keyboard
closes.

| | |
|---|---|
| Kind, which keyboard | 0 text, 1 number, 2 email, 4 web address, 5 phone number, 6 search |
| Purpose, so that the phone can fill it in | 0 none, 1 user name, 2 password, 3 new password, 4 a code from a message |
| Bits | 1 what is typed is hidden, 2 the keyboard corrects nothing, 4 each sentence begins with a capital, 8 reports cursor and selection changes with `selected` |
| Most | How many letters fit, as UTF-16 counts them. 0 is no limit. A value from the engine is shown whole |
| Enter, what the key says | 0 the phone decides: "next" when there is a field below, and otherwise "done". 1 next, 2 done, 3 go, 4 search, 5 send |

- Hidden text is never kept by the renderer, never read out and never in a log. The keyboard learns nothing from it, nor from one with bit 2.
- **Hiding is a bit and not a kind**, so a button that shows the password loses neither a letter nor the cursor, and a PIN has the keyboard with numbers.
- "Next" goes to the next field without asking the engine. All others send `submit`.
- **A word that is being composed** stays so when the engine changes it, and the keyboard goes on with it. The keyboard is another process and writes the
  whole word again with each letter. So when the engine takes the word away, the renderer cuts it off what the keyboard writes from then on.
- The keyboard hears that the word is gone only with its next letter, or when none has come for 200 ms. Then it begins anew. If it heard at once, that
  could cross with a letter, and some keyboards would write the one after it in its place.
- **What is left:** a letter that crosses with this end of the 200 ms is lost, because Android drops what comes for the old word. And a keyboard that doesn't
  listen to the field shows words for the old and the new letters together until the word ends.
- When a field for a password that someone has typed in leaves the screen, the renderer tells the phone that signing in is over. A password manager can
  offer to keep it then.

## The phone's language

The app asks for it with an effect, `Phone.language`, so `present` and `deliver` have no bytes for it. **Why an effect:** the phone can only
choose when it knows which languages the app has, and those change over the air. So there is a question in any case, and an event would be a
second way for the same answer. The engine's library knows nothing about languages.

| | Value | What it is |
|---|---|---|
| Input 1 | text | What `Language.use` picked, such as `hi`. Empty when the app only asks |
| Input 2 | list of texts | The languages of the app, the original first |
| Answer | list of texts | First the one of input 2 that fits best, then the table below. With fewer than the first 52 texts only the language counts, and what comes after 59 is left out. An app build from before places 52 to 58 gets the long names of the days there. An empty list changes nothing |

| Place | What | Example, and where Android has it |
|---|---|---|
| 0 | The language | `hi` |
| 1 | The ten digits, each one character | `0123456789`. `DecimalFormatSymbols` |
| 2, 3 | The point, and what is between groups of digits | `.` and `,` |
| 4 | Three digits: the size of the last group, the size of the others, and how many digits have to be before the first sign | `331`, in India `321`, in Spanish `332`. `000` never groups. `DecimalFormat` |
| 5 | Minus | `-` |
| 6 | A percentage, with `0` for the number | `0%`, `0 %`, `%0` |
| 7 | A time | `HH:mm` or `h:mm a`: `DateFormat.getBestDateTimePattern` with `Hm` or `hm`, by `DateFormat.is24HourFormat` |
| 8, 9 | A date, and a long one | `d MMM y`, `d MMMM y`: the same function with `yMMMd` and `yMMMMd` |
| 10, 11 | The halves of a day | `am`, `pm` |
| 12 | The first day of the week, where 1 is Monday | `1`, in India `7` |
| 13 to 24 | The short names of the months, as in a date | `Jan` .. `Dec` |
| 25 to 36 | The long ones, as in a date | `January` .. `December` |
| 37 to 43 | The names of the days, Monday first | `Monday` .. `Sunday` |
| 44 | A month with its year | `MMMM y`, in Japanese `y年M月`: as for 7, with `yMMMM` |
| 45 to 51 | The shortest names of the days, for the top of a calendar, Monday first | `M` .. `S`. `DateFormatSymbols.NARROW` |
| 52 to 58 | The short names of the days, Monday first | `Mon` .. `Sun`. `DateFormatSymbols.ABBREVIATED` |

The table is for the language of place 0 with the region of the phone, always in the Gregorian calendar. In a pattern these letters
have a meaning: `y` `u` `M` `L` `d` `E` `c` `H` `h` `K` `m` `a` `b` `B`, and `'` around words.

**`Phone.zone`** has no input. Its answer is a list of whole numbers in milliseconds: how far the phone's time zone is ahead of UTC, then a time and
how far from there on, and so forth: `[3600000, 1774746000000, 7200000, ..]`. The times are since 1970 and go up, from 1970 to ten years from now. India is
`[19800000]`. `ZoneRules.getTransitions` and `nextTransition` have them. An empty list changes nothing. Both effects are asked in the same way
and only by an app that uses them.

What the phone does, on Android in [Languages.kt](../android/engine/Languages.kt):

1. **It sends `App.active` before the first frame**, and each time the app comes to the front. That runs every start whose name ends with
   ` App.active(nil)`. The built-in handlers begin with `/language.on `. A file named `language.drip` in an app or plugin gives `language.on `.
2. It keeps a pick that isn't empty: `LocaleManager.setApplicationLocales` from Android 13 on, a setting of its own before that. When such a phone
   gets Android 13, the pick moves over.
3. It answers with the pick when that is among the languages, also with one that was picked in the phone's settings. Otherwise with the best one for
   the first of the phone's languages that the app has, else with the first of input 2. Not with `LocaleList.getFirstMatch`: that says which language
   of the phone fits, and not which of the app's.
4. The engine asks before `main`, even when only a job starts, and again before the app handles `App.active`. Android answers both at once.
   The engine takes those answers right away. If one is missing it goes on without waiting.
5. It sends `window` again when the language of the app is written in the other direction. The activity handles a change of `locale` and
   `layoutDirection` itself, so Android doesn't start it again.
6. From Android 14 on it tells the phone which languages the app has, so the settings of the phone offer them. A file in the app can't, because
   they change over the air.

**The direction is the one of the app's language, and not of the phone's.** An app in English on a phone in Arabic reads from the left, because its
texts do. The next start knows it before the first frame. Only the very first start can show one frame in the direction of the phone, when that
is another one. An app without translations never asks, and goes by the phone.

## What needs no bytes of its own

From a list of the owner's of 23 December 2026, and from what Mate needed. All that needed bytes is built.

- **Headers that stay at the top of a list** are a track: the header moves with the scroll from its own place to the next header's. The
  engine knows both places. So it's never a frame late. [How to write one](views.md#lists-and-pages).
- **Pull to refresh** is a drag that begins where the list ends, a track and a place to rest. It's a [view in Drip](views.md#lists-and-pages).
- **Stretching at the end of a list** and **a scroll in a scroll** work already.
- **Text on a chart** is a `text` with `move` over a `canvas`, both in a `stack`. The engine measures it, and a screen reader finds it.
- **Copying a room number** is a long press and an effect of a small plugin for the clipboard.
- **A menu next to a button** is a [`popover`](views.md#next-to-a-part). The engine knows where the button is. A `scroll` that nobody listens to
  tells its place just before a tap in it, because the engine can't know how far a finger went.

## Older Android and accessibility

The renderer supports Android 8 (API 26) and newer. Where an older version lacks a platform feature, it falls back cleanly:

| Before | What Android lacks | Fallback |
|---|---|---|
| Android 9 (API 28) | Hardware-accelerated blurred shadows | A 1 dp border in the shadow's colour (at most 16% opacity) when the box has no border of its own |
| Android 9 (API 28) | `accessibilityPaneTitle` and `isAccessibilityHeading` | Dialogs call `announceForAccessibility`; headings are read as plain text |
| Android 9 (API 28) | Custom font weights (`Typeface.create` with weight), `ImageDecoder`, and display cutout mode | Bold at weight >= 600; `BitmapFactory` for images; no cutout mode needed on Android 8 |
| Android 9 (API 28) | Hardware-accelerated `Picture` bitmap for `capture` | `capture` draws the marked view onto a software `ARGB_8888` canvas |
| Android 9 (API 28) | The enter key of a number pad, in a one-line field | It writes a line break (seen on Android 8; the other enter key works) |
| Android 10 (API 29) | Tinted text cursor drawable and bar contrast opt-out (`isNavigationBarContrastEnforced`) | System default cursor colour; transparent bar colours alone |
| Android 11 (API 30) | `stateDescription` | Value is joined to `contentDescription` and fires `CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION` |
| Android 11 (API 30) | `NumberFormatter` minimum grouping digits | Four-digit numbers in Spanish get a grouping sign (`331` instead of `332`) |
| Android 11 (API 30) | `WindowInsets.Type`, `WindowInsetsController`, `WindowInsetsAnimation`, and `ALWAYS` cutout mode | `systemWindowInset*`, `stableInsetBottom`, `systemUiVisibility`, `SHORT_EDGES` cutout mode on Android 9–10, and keyboard moves jump at once |
| Android 12 (API 31) | Blur behind and `effects` (`RenderEffect`), stretch overscroll, bold text setting | Blur behind and `.Blur` omitted; `.Colors` runs through a hardware layer; glow `EdgeEffect`; normal font weight |
| Android 13 (API 33) | Per-app language (`LocaleManager`), `OnBackInvokedCallback`, and `RuntimeShader` | App keeps picked language in `SharedPreferences`; `onBackPressed` handles back; fill shaders draw their `else` colour and effect shaders are skipped |
| Android 14 (API 34) | Predictive back gesture (`OnBackAnimationCallback`) and `LocaleConfig` | Plain back on release; app language list not exposed to system settings |

### Tested on emulators

| Android | Image | Tests | Passed | Failed | Accessibility and display checks |
|---|---|---|---|---|---|
| Android 8.0 (API 26) | `android-26;google_apis;x86_64` | Every test, on 30 December 2026 | All but 18 | 18, all of them also before the last work on screens: see [older Androids](later.md#older-androids) | Accessibility nodes and events (`phone`, `demo`, `kit`), dark + font scale 2.0, RTL, 540 dpi, remove animations, shadow hairline fallback |
| Android 11 (API 30) | `android-30;google_apis;x86_64` | Every test, on 30 December 2026 | All but 7 | 7, all of them also before the last work on screens. Six more failed only in the whole run, and pass alone: see [older Androids](later.md#older-androids) | Accessibility nodes and events (`phone`, `demo`, `kit`), dark + font scale 2.0, RTL, 540 dpi, remove animations |
| Android 16 (API 36) | `android-36;google_apis;x86_64` | 167 full (`3c7cd67`) + 16 targeted (`b8d46c4`) | 167/167 full, 16/16 targeted | 0 | Live TalkBack (`com.google.android.marvin.talkback`) on `phone`, `demo`, `kit` + dialog; live `font_scale=2.0`, 540 dpi, bold +300, colour inversion, remove animations |
