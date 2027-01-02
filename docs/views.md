# Views while running

What a `screen`, a `view`, a `list` and a look become in the module, and how the engine finds what to run again. How to write
them is in the [guide](guide/screens.md). What the interpreter and the engine say to each other is in [events.md](events.md),
and what goes to the renderer in [screen.md](screen.md).

**In short:** drawing is running a function that *tells* the engine its parts, one after the other. The engine compares them with
the parts from the last time and changes the tree. It keeps which states and fields each view read, and after an event it draws
only the views that read something that changed.

## Five goals

| Goal | How | What it costs |
|---|---|---|
| One changed course changes only its row | Each view and each row of a `list` is drawn by itself, and keeps the cells that it read | 4 ns for a row with 5 cells, and 16 bytes for each |
| A new theme or palette runs no script | Parts name their look. Looks and themes are tables in the engine, which works out the values again | The tables stay in memory, some kilobytes |
| A tap is answered in the same frame | Everything between the tap and the next pause runs at once, then what it changed is drawn, all in one call | What the handler does. Its steps are limited |
| Scrolling and motion never run a script | Rows are made ahead, half a view on each side. Motion is data for the renderer | Twice the rows that can be seen. A jump further than that draws new rows |
| A warm redraw of one row asks for no memory | Told parts go into buffers that stay, and nodes, cells and rows of the tables are used again | The buffers are as large as the largest view so far. A cleanup may still ask |

**Measured** with 1,000 courses, each a card with two texts and a button: from a tap on "Pin" until the bytes for the renderer are ready
takes 7 µs, and 1 of 100 taps over 12 to 17 µs. That's on a cloud machine with an AMD processor, not on a phone. 9 of 20,000 warm taps asked
for memory, each time because of a cleanup. `drip-vm/tests/redraw.rs` checks this.

## A part is told, not returned

A part is an effect with the mark `tells`, and the instruction `Tell` is for it. It gives nothing, is no pause and doesn't stop the run.
So a view that only draws needs neither `pauses` nor `sets`, and the check refuses a part with results.

**Each input has a number,** which is in [told.rs](../crates/drip-code/src/told.rs) for the compiler and the engine: the `disabled` of a button is
always 3, and the `gap` of a look begins at 256 + 8 * 7. So a part brings only what it says. An input that isn't told is 0, `false`, an empty text
or nothing, and one that is exactly that is left out. A new input gets a new number, so what was there before keeps its meaning.

**What is the same each time is in a table,** `tells`: who hears it, and the inputs that are known when the app is built, such as the site, the
look and most of the numbers. Only the others lie in registers. In a large app that was 3 of 4 inputs, and more than half of all parts have
no other. The interpreter keeps them ready, so drawing such a part again sets no registers.

| Source | Tells |
|---|---|
| `text(course.name, .title)` | `draw.text`: the site, the look, the text |
| `column(gap: 8) { .. }` | `draw.column`: the site, the look, the gap. Then what is inside, then `draw.end` |
| `CourseRow(course)` | The start `view home.CourseRow`: the site, the course |

- **The site** says which call in the source it was: a number made from the view, what it calls and the how-manieth of these it is. So
  it stays the same when something else in the file changes, and after an update a view finds its state again.
- **`draw.end`** closes the last holder. What a bad module tells can't break the engine: an end too many does nothing.
- One step for each part. So the limit for steps is one for parts too.
- Parts have names, as other effects have. So the release list finds an app that wants a part which the installed engine doesn't have.
- `go`, `back` and `toast` tell too. They count when the task comes to rest. After a bug or `else undo` they never happened.

Against returning a list of parts: that is a record for each part, which is then thrown away. Against an instruction for each part: every
new one would change the interpreter, the model and the format.

## A view is a kind of scope and a start

`view CourseRow(course: Course) { state open = false .. }` becomes:

| In the module | What |
|---|---|
| A kind of scope `home.CourseRow` | Only when it has `state`. Its states belong to it, so events, undo and updates treat them as any other |
| A start `view home.CourseRow` | The body. It takes the scope, then the inputs. A view that uses it tells this start, and the engine keeps the inputs, so it can run it by itself |

- **Children are drawn after their parent, not inside it.** When the new inputs are the same as before, the child isn't drawn at all. A
  function counts as the same when it's the same code and took the same along.
- **`state` begins in the body**, where it stands. The first time, the body works out its value and sets it. So it can use any `let` above
  it. `state draft = "" for course` keeps the last `course` and begins again when it's another one. Setting its own state is the one change
  that drawing makes, and only the compiler can write it.
- **Which state belongs to which view:** the engine goes through the new parts and the old ones side by side. The same site is the same part. A part
  of the old ones that was passed over is gone, with its state. In a `list`, a row is found again by its item. In a `for` that draws parts, an item
  with a `key` field, or a number or a text (including ranges and map keys of those types), is found again by that key too, with duplicate keys
  matched in order. A `for` whose items have no key stays by place, and a `for` that draws nothing (such as one in a `canvas`) emits no loop markers.
  When a keyed `for` adds, removes or reorders items:
  - **`state`** in a view inside the loop stays with its item, and is dropped only when that item leaves.
  - **`saved`** in a view inside the loop keeps its value on disk by the view's own keys; while the item stays on screen, the view keeps both its
    `saved` scope and its live nodes.
  - **A field with the keyboard** keeps its focus, cursor and open keyboard when its item moves; only removing its item closes the keyboard.
  - **A finger holding or dragging a part** keeps its touch target when other items come, go or move around it, because the renderer moves existing
    children in place without recreating their views.
  - **A part with a `transition`** animates smoothly from its old place to its new place when its item shifts.
- **`key(value) { .. }`** uses the same `draw.loop` / `draw.item` keying for any block of views. When `value` changes, all view `state`s, `on open`s
  and nodes inside begin anew, and what was there leaves as when an `if` turns (exit motions included). When `value` stays the same, everything inside
  stays as it was. `value` may be anything that can be a key (`int`, `text`, `num`, `bool`, `date`, `time`, `duration`, plain `enum`, `new` type, or a
  record with a `key` field). It isn't a part of its own, so its children belong directly to the part around it and it takes no look. A view's `saved`
  inside stays keyed by that view's own `key` inputs as before.
- **A row and a loop have no `state` themselves**, and the check says to move it into a view. That view has a name, so its state is found again after
  the list or the source changed. State directly in a loop would have no name of its own across updates.
- A view that is gone is closed as [events.md](events.md) says: its events run to their end, and its state stays until then.
- `body: view` is a function, and `body()` draws right where it's called. What it reads counts for whoever calls it.
- A bug in a view shows an empty place there, and the rest of the screen works. Tests fail.
- **A view that draws itself ends.** 100 views inside each other, 20,000 at once and 100,000 parts are the most. What is more than that isn't
  drawn, so the app doesn't hang and the phone has room for it.

**A view with a type to fill in**, such as `Picker<T>`, has a kind of scope for each type it's used with, because its state has another type in
each: `home.Picker<text>`. The start has the same name.

**A screen** is the same. `Stops()` as a value is a function that tells this one view, so `go` and `ask` need nothing more. The engine keeps
the open screens in a row. A page hides all below it except while [a finger drags back](screen.md#the-back-gesture).

**`ask(Sure())`** tells the engine to open the screen, and then waits for the effect `screen.answer`. `back(true)` tells the answer: a record with
the slots of a `bool?`, which the engine keeps for a moment and gives on as it is. So any type can be an answer.

- Leaving without an answer gives the record that reads as `nil`. So does a new version in which the screen or the type of its answer is another one,
  and `ask` when no screen is open.
- When nobody waits any more, because the account closed or the other part of a `together` failed, the question closes too.
- After a bug or `else undo` in the same event, none of `go`, `ask`, `back` and `toast` since its last pause happened.
- **`back` closes the screen whose button was tapped**, also when it comes late. When that one is gone already, nothing closes and the answer is
  dropped. Without this, a slow answer would close whatever is there by then, such as the page below.

### A screen over a page

```
screen Sure(question: text) -> bool over dialog {
  text(question)
  button("Yes") { back(true) }
  button("Cancel") { back() }
}
```

- The screen chooses once, so `ask`, `go` and a test all open it alike. `over` also takes `sheet`, `menu` or a view of the app.
  The compiler calls that view with `true`, a function that does `back()`, and the body of the screen. The screen keeps its inputs,
  state and answer as usual. The effect `screen.over` tells the engine to keep drawing below and goes on the list for a release.
- For another look, write `look dialog.panel { corners: 8 }`. For another panel, write a view with
  `(open: bool, close: () -> nil, body: view)`. Use `above(close, shade: 0.4)` (with `shade` from `0` to `1`, and `fill` for another tint) for the shade and a box with `tap { }` around `body()`
  to catch taps inside. Its looks and behaviours decide where it lies and how it moves.
- Draw down to the first page. Only the top panel takes taps or is read. A change below still shows, but only the top screen
  starts automatic fetches. Asking a question shouldn't start work on a page the user can't act on.
- Back, a finished back gesture, a tap outside or pulling a sheet away all close without an answer. A gesture that stops
  leaves it open. On any close the same parts go out as when `open` turns false. The answer never waits for motion.
- Tests can still see the page with `shows`. `press` and `write` reach only the panel. `answer` skips drawing as usual.
  An update finds the same screen by name and inputs, and `saved` uses the same keys whether the screen is a panel or a page.

**`toast("Saved")`** is a view of the language, `toast_shown`, over the page for 4 seconds, also when the clock is set back. A new one
takes the place of the last, because a row of them would tell about things that are long over. Its look is `row.toast`, and a theme can
[build it anew](spec.md#themes-and-looks), as a `dialog`: `view toast_shown(message: text) { row(.toast) { says(.None, message, live: true)  text(message) } }`.
When it comes, how long it stays and where are the same for each. Its `says` is a part of the view, so leave it in for screen readers. It stands above
the keyboard and above a bar at the bottom of the screen, so a tap meant for a tab reaches it. **What a bar is** needs no name: all that
comes after the part of a `column` that takes the rest of the height, as under a `list`. So a button of one's own that stays at the
bottom counts as well as a `tab_bar`.

`back` on the last screen leaves the app, as people know it from the phone. The engine tells the app around it, which decides.

### The phone's back

The phone's back closes what lies over the screen, or else the screen. `on back { .. }` in a screen or a view takes that press instead:

```
state tab = 0

screen Library() {
  if tab != 0 {
    on back { tab = 0 }
  }
  text("tab {tab}")
  button("Shelves") { tab = 1 }
}
```

- **It counts only while it is there**, so an `if` around it says when. That needs no word of its own, such as `on back(when: ..)`, and the
  engine knows before the press whether anybody wants it. Android has to know that from version 13 on. Any other `on` still stands at the top
  of a view: what `on open` or `on every` should mean in an `if` that comes and goes isn't plain to see, and a small view says it.
- **The innermost one runs**, and of several next to each other the last one, as what is drawn last lies on top. Only one runs. In a `pager`,
  only those on the page that can be seen count.
- **A `dialog`, a `sheet` and whatever else is made with `above` closes first.** An `on back` inside it comes before that, because it's further in:
  so a sheet with steps goes one step back.
- **`back()` in a script doesn't ask it.** So a button "Close" closes, and the block itself can end with `back()` after a question.
- **Nobody gets locked in.** When the block has a bug, the same press goes on to what it would have done without it: the next `on back` around it, or
  the page closes. A press while the block still waits, such as for the network, does the same. A question that it asks lies over the page and closes first.
- **No page moves with the gesture**, because this one stays. The block runs when the user goes through with it.
- **Android leaves the app by itself** when there is no page to go back to and no `on back`, and shows on the way what is behind. The app then
  goes on where it was when the user comes back soon, as after the home button. On Android 12 and older the app closes by its own `back`.
- In a test, `press_back()` presses it. `back()` there closes the screen, as anywhere else. `has on.back` says whether the build that a user has can do it.

**Handlers** are functions, kept by the engine with the part. A tap starts a task that calls it. It took its `let`s along when the part was
drawn, and reads `state` new each time. A button takes no second tap while its task runs.

**`exclusive("code") { .. }`** keeps two buttons from running together, such as "Sign in" and "Send a new code". While one with this name runs, another one does nothing
and gives false.

- **`busy("code")`** is true meanwhile, in any view: `button("Sign in", disabled: busy("code"))`.
- **The name is free again however the event ends**: after the block, a `return`, a failure, a bug, `else undo`, or when its page or account is gone. A `state` of one's
  own would stay true after a bug. So the engine keeps the names, each with its task, and `else undo` changes nothing about them.
- The second one is dropped and doesn't wait. A tap that runs seconds later, when the page has changed, is one that nobody expects any more.
- A name is a text and counts in the whole app, so two files can share one.
- `latest`, `debounce` and `throttle` come when an app needs them. `on change(query, after: 300ms)` does the most common of these.

**A field** shows what is typed at once, and its block hears of each change, also while the one before still runs. When the block is over,
the field shows its `value` again. So `if new.len <= 6 { code = new }` keeps the seventh letter out of the field too, and one that waits before
it sets anything loses nothing that was typed meanwhile. A tap on its edge puts the keyboard there.
The enter key runs its `submit`, and the keyboard stays for the next line of a chat. Without a `submit`, that key goes to the
next field when there is one below, and otherwise ends the typing. `enter: .send` gives it another word.
With `lines: 5` (any number above 1, or 0 for no limit) in its look, a non-`secret` field grows from one line up to that many lines by what `measure` says, and then scrolls inside itself; Enter begins a new line there and `submit` comes only from a button. While it grows, the field and its cursor stay above the keyboard.
`selection: at` and `select: new => { at = new }` read and move the cursor or marked range as `Selection { from: int, to: int }`, counted in Unicode characters as `text.len` counts; places past the end move to the end, and a `secret` field never reports or exposes it. `has input.selection` checks support for older builds.

**`purpose` says what a field is for**: `.user_name` `.password` `.new_password` or `.code`. Then a password manager or a message fills it in, as if it was
typed, and the keyboard learns nothing. It's apart from `secret`, which only hides what is typed: a button can show the password by changing that. `most: 6` keeps
more letters out before they are shown, which a block can only do afterwards.

### `saved` in a view

`view CourseRow(course: Course) { saved open = false .. }` becomes a scope of its own, `home.CourseRow saved`, with the key of the course. In it is a
`saved` as in any other scope. So files, releases, `was` and `Account.forget` need nothing new. The view's own scope holds that one, in a
state that the engine finds by its name.

| Question | Decided | Why |
|---|---|---|
| What tells two of them apart? | The name of the view and its keys: records with a `key`, and inputs with `key` in front | Not the place in the source, as for `state`. Moving a line on the screen would lose what people saved, and nobody would hear of it. A name that changes stops the release |
| An input with `key` | The same word as in a type and a scope | A `Section(title, body)` has no record. By itself a text says nothing: it could be the count beside the name |
| A view without a key that is drawn twice | One value for both | It's the same as a `saved` in the file, only closer to where it's used. In a `list` that is never meant, so there it's E073 |
| A screen | All its inputs | They are what the screen is about. Nobody has to think of it |
| The first value | It's in no file until an event sets it | A list of 1,000 rows would write 1,000 values that nobody chose, and a later release couldn't begin with another one |
| How long is it in memory? | As long as a view shows it. Of the others, the last 32 stay, together with sources that have inputs | Scrolling back finds it without reading |

**In a view with a type to fill in**, such as `view Pick<T: Save>(key name: text, all: [T]) { saved chosen: T? = nil }`, each concrete type
that the app uses gets a `saved` scope and state of its own:

- **The key** has the filled-in type's path, not its fields: `home.Pick.chosen in home.Pick<int> saved(text)`, or
  `home.Pick.chosen in home.Pick<main.Stop> saved(text)`. So adding a field with a default to `Stop` keeps the key.
- **Which inputs are keys** is worked out for each concrete type by the same rules: records with a `key`, and inputs with `key` in front.
  So `view Row<T>(item: T) { saved open = false }` uses `stop.id` for `Row<Stop>`, and refuses `Row<int>` in a `list` with E073.
- **In a new release**, `drip release` checks every concrete type in the app. Stopping use of `Pick<int>`, renaming `Pick`,
  or changing `chosen`'s type stops the release until it's in `release/gone`. A `was` on `chosen` covers every concrete type at once,
  and `type Task was Todo { .. }` (or `enum Status was Stage { .. }`) keeps the saved values of every generic view filled with that type.
- **Cleanup** is the same as for any other `saved` in a view: kept in memory while shown, 32 idle scopes kept when it leaves,
  removed by `Account.forget`, and removed from disk by `Live::clean` once no installed release reads it.

**`saved x = first for y`** starts again at `first` when `y` is another value, also after the app closes and opens again:

- **What is kept:** one record `InViewFor<T, K> { value: T, last: InView<K>? = nil }` under the same key as `saved x = first`, so a
  mutation through a field (`draft.stars += 1`) writes both together. `InView<K>?` wraps `last` so `K` can itself be a `T?`.
- **What `y` may be:** anything that can be compared and saved. For a record with a `key`, its `key` field is kept and compared,
  because `==` on records asks for the same row in memory and would always differ after a restart. A record without a `key` is refused.
- **Nothing untouched is written**, as for any `saved` in a view. When `y` changes for a value that was already on disk, the reset
  is written so the old value never comes back after a restart.
- **In a new release:** adding `for` reads the old `InView` with `last: nil`, keeps the value, and notes the current `y` on the next
  draw. Removing `for` reads `InViewFor` into `InView`, dropping `last` and keeping the value. Changing `y` to another type that doesn't
  fit starts the value anew. A `was` brings both `value` and `last` along.
- **At the top of a file or in a scope**, `saved x = first for y` keeps `last` in a sibling saved state (`home.x last`) in the same
  scope and place, and checks it after every event and at start-up.

## Canvas

```
canvas("75% done", width: 80, height: 80) { width, height =>
  let r = min(width, height) / 2 - 4
  return [
    circle(width / 2, height / 2, r, line: .line, stroke: 6)
    arc(width / 2, height / 2, r, from: -90, by: 360 * done, line: .accent, stroke: 6, round: true)
  ]
}
```

`canvas(about: text = "", draw: (num, num) -> [Figure])` asks a plain function for the shapes to draw once the engine knows the part's
size. Without a fixed `width` or `height` it fills the room that is there, as `phone` does.

| Function | Draws |
|---|---|
| `line(x1, y1, x2, y2, color, stroke: 1, round: false, dash: nil)` | A straight line |
| `rect(x, y, width, height, corners: 0, fill: nil, line: nil, stroke: 1, round: false, dash: nil)` | A box, rounded when `corners > 0` |
| `circle(x, y, radius, fill: nil, line: nil, stroke: 1, round: false, dash: nil)` | A circle around `(x, y)` |
| `arc(x, y, radius, from, by, fill: nil, line: nil, stroke: 1, round: false, dash: nil)` | An arc in degrees, 0 to the right, positive clockwise |
| `path(steps, fill: nil, line: nil, stroke: 1, round: false, dash: nil)` | A path of `PathStep`: `.Move(x, y)`, `.Line(x, y)`, `.Curve(x1, y1, x2, y2, x, y)`, `.Close` |
| `svg_path(words)` | Parses SVG path data (`M L H V C S Q T A Z`, absolute and relative) into `[PathStep]`. A written-out text is parsed at build time (mistakes point at the exact place, and no parser ships in the module); a dynamic text gives `[PathStep]!` |
| `joined(first, joinings, fill: nil, line: nil, stroke: 1, round: false, dash: nil)` | Combines `first` with up to 64 `Joining`s from left to right: `.And(steps)`, `.Without(steps)`, `.Common(steps)`, `.Either(steps)`. Combined once per change and size in the renderer (`has joined`) |

- **Only pure work:** `draw` can't pause or change state. It runs after layout with the canvas's inner width and height in units,
  and only again when its function, its size, the scale, the reading direction, or a state or field that it read changes. Sources that it
  reads count as shown by the screen.
- **Theme colours stay symbolic:** `.accent` and `.line` become places in the renderer's table of colours, so a new palette or dark mode
  redraws the canvas without running any script.
- **Right to left:** as in `arranged` and `tap_at`, `x` counts from where reading begins. The engine mirrors every figure across the
  canvas's width when reading goes from right to left, so a progress ring sweeps from the right and a signature lines up with the finger.
- **Arcs need no new bytes:** the engine turns each `arc` into cubic curves in a `Path` (at most 45 degrees a piece, under 0.0004% off a
  circle), so the wire format and Kotlin renderer stay as they are.
- **No text shape on a canvas:** as decided in [screen.md](screen.md#what-needs-no-bytes-of-its-own) and [later.md](later.md#shaders-and-parts),
  words on a chart stay real `text` parts placed with `labels` next to the `canvas`, so the engine measures them, scales letters, and a
  screen reader finds them.
- **`about` is for screen readers**, as `Role.Image`, matching `image` and `icon`. Empty leaves it out.
- **Limits:** at most 10,000 figures and 50,000 path steps at once. Going over stops the canvas with a clear message and shows an empty
  place without breaking the rest of the screen. Figures with `NaN`, infinity, or coordinates, radii or strokes beyond 100,000 pixels
  are skipped so nothing undrawable reaches the renderer; `drip run` logs this once per canvas, never on a phone and never on each frame.
- **Measured** on a cloud machine (`drip-compiler/tests/canvas.rs`): a frame with a 1,000-point line chart takes 275 µs when its data
  changes and 8 µs after an unrelated tap.

### Labels, gradients and dashes

```
view Gauge(value: num) {
  stack(width: .fill, height: 180) {
    canvas("Gauge {value}%", width: .fill, height: .fill) { w, h =>
      let cx = w / 2
      let cy = h * 0.62
      let r = min(w / 2 - 20, h * 0.5)
      return [
        arc(cx, cy, r, from: 150, by: 240, line: .line, stroke: 10, dash: [6, 4])
        arc(cx, cy, r, from: 150, by: 240 * value / 100,
            line: gradient_arc(cx, cy, [.good, .accent, .bad], from: 150, by: 240),
            stroke: 10, round: true)
      ]
    }
    labels(at: (w, h) => [
      anchor(w / 2, h * 0.62, across: .Center, down: .Center)
      anchor(w / 2 - min(w / 2 - 20, h * 0.5) * 0.866, h * 0.62 + min(w / 2 - 20, h * 0.5) * 0.5 + 8, down: .Below)
      anchor(w / 2 + min(w / 2 - 20, h * 0.5) * 0.866, h * 0.62 + min(w / 2 - 20, h * 0.5) * 0.5 + 8, down: .Below)
    ]) {
      text("{value}%", .title)
      text("0", .small)
      text("100", .small)
    }
  }
}
```

- **Labels that follow the drawing:** `labels(at: (num, num) -> [Anchor]) { .. }` sits beside a `canvas` in a `stack` and defaults to
  `width: .fill, height: .fill` so both get the same width and height (with `width: .content` or `height: .content`, an outer axis strip
  grows to fit its labels at 200% letters). `at` is pure, receives `(width, height)` in units, and returns one
  `anchor(x, y, across: .Center, down: .Center)` per child (`across` is `Align`: `.Start`, `.Center`, `.End`; `down` is `Side`:
  `.Above`, `.Center`, `.Below`). Each child is measured by the engine, wrapped if wider than the box, clamped inside the box so nothing
  is cut off, and mirrored in right-to-left layouts.
- **Overlapping labels:** placed in drawing order with a 2-unit breathing gap (or the look's `gap`). Any later label whose measured box
  would overlap an earlier kept label is hidden (`0 × 0`, not painted and skipped by screen readers and UI checks), so every shown label
  stays truthful to its point at 200% letters. Put endpoints first when both ends must stay visible.
- **Gradients on a `canvas`:** `fill` and `line` (and `line`'s `color`) take a `Brush`, and any `Color` or theme colour (`.accent`) fits
  as a `Brush` automatically. Three constructors cover point-to-point, radial and gauge sweeps:
  `gradient(x1, y1, x2, y2, colors, stops: nil)`, `gradient_around(x, y, radius, colors, stops: nil)` and
  `gradient_arc(x, y, colors, from: 0, by: 360, stops: nil)` (same `from`/`by` degrees as `arc`). Stops stay symbolic in the colour table,
  so dark mode and theme switches redraw with zero script runs. Right-to-left mirrors linear endpoints, radial centres, and sweep
  start (`180 - from`) and direction (`-by`). At most 32 stops; one colour collapses to solid, zero colours draw nothing, and non-finite
  coordinates, non-positive radii or mismatched stops skip the figure safely.
- **Dashes:** `dash: [num]? = nil` on any canvas figure gives alternating dash and gap lengths in units (odd lengths repeat once; up to
  32 intervals; negative, non-finite or out-of-range lengths skip the figure). On a `box`, `border_dash: num` in a look draws a dashed
  border with that dash and gap length in units (`0` is solid).

| Decision | Reason |
|---|---|
| `labels(at: (w, h) -> [Anchor])` instead of a helper on `arranged` | `arranged` runs `across` before height is known, so a gauge with `r = min(w, h) / 2` cannot place `x` without repeating height. `labels` reuses `BOX` on the wire (no new renderer part) and matches `canvas`'s `(w, h)` shape |
| Hide later overlapping labels instead of shifting them | Shifting moves an axis tick off its value; dropping later colliding labels in order keeps every shown label truthful at 200% letters |
| `Brush` with `Color` coercion and `gradient` / `gradient_around` / `gradient_arc` | Matches `Transition` and `Moving`, keeps all existing `canvas` calls unchanged, reuses `box`'s word `gradient` and `arc`'s `from`/`by`, and avoids two overlapping ways to write fills |
| Gradients on `Shape`, not a new wire `Color` kind | Leaves `Color` kind 3 untouched for shaders, keeps every gradient stop symbolic in the colour table, and adds zero bytes to apps without a canvas |
| `border_dash: num` on `Look` | One `f32` on the wire with no heap allocation or new type; works in looks, themes, states and transitions at minimal cost |

## Parts made from others

`toggle`, `tabs`, `dialog` and the like are views in the [language's own file](../crates/drip-compiler/src/language.drip), made from `box`, `row` and
`text`. The engine knows none of them, so another version of one needs no new engine. Three small parts do what a box alone can't:

| Part | What it does |
|---|---|
| `says(.Switch, on: value)` | What the part around it is to a screen reader. With `on` or `disabled`, the looks for `selected` and `disabled` count for that part and all inside. A disabled one takes no taps |
| `above(close)` | Lies over the whole screen, wherever it was told. A tap next to its body and the phone's back call `close`. A toast is still on top |
| `image(photo, about: "Ada", fit: .Fit)` | A picture that a [plugin](native.md#pictures) keeps, or `picture("logo.png")` for the file `pictures/logo.png` of the app. It keeps its shape. When its look sets both sides, `fit` defaults to `.Fill` (cuts off what doesn't fit); `.Fit` shows the whole picture inside its place, and `.Stretch` stretches it to both sides |
| `icon("bell")` | The picture `icons/bell.png` of the app in the colour of the text, 1.25 times as large as its letters |

- **What a screen reader needs is a part of each control.** `slider(n, about: "Volume")` and `progress(n, "Loaded")` have no words of their own, so
  `about` is their name. A tick, the letters of an `avatar` and what lies behind a dialog aren't read.
- **`says(.None)`** hides what is only for the eye. With words, as in `says(.None, "Programme, B.Tech")`, a reader says those for all that is inside.
- **`says(.None, "3 results", live: true)`** is said when it comes and when it changes, wherever the reader is. A toast does that by itself.
- **Sideways means forwards.** Where reading goes from right to left, a slider fills from the right, and a finger to the left makes it more. So does
  every `drag`.
- **Letters grow as the user wants, in two cases less.** In a part with a fixed size below 48 in both directions they stay as they are, because it's a
  symbol, such as a tick or initials. And where a word has no room, the renderer makes the text smaller until no word is broken, but
  never smaller than the app wrote it.
- **`says` is for everyone**, because an app has switches of its own too. `above` is a view too, because it holds a body and has a place of its own. The slider follows the finger with a plain [behaviour](#behaviours).
- **A view with a look gets a box around it**, which wears the look. One without any gets none. So `look Notice { }` and `Notice("Hi", .small)` work for
  one's own views as for `badge`. The box is outside of the view, so a `says` at the top of the view
  tells the screen reader but changes no look.
- **The smaller parts have names**: a theme changes `look toggle.track` and `look toggle.knob`.
- **A label belongs to its switch.** `toggle(on, "Alarms") { .. }` shows it and takes taps on it, which is easier to hit than the switch alone.
- `select` opens a screen with all options, because that works for 3 and for 300. `choice` shows them next to each other.
- `dialog(open, close) { .. }` is there while `open` is true. The script says when, so nothing closes by itself and keeps a `true`.

### Next to a part

```
view Tools(sort: (bool) -> nil, remove: () -> nil) {
  state sorting = false

  row {
    button("Sort") { sorting = true }
    popover(sorting, () => { sorting = false }) {
      button("By name") { sort(false) }
      button("By date") { sort(true) }
    }
    tooltip("Remove") {
      box {
        tap { remove() }
        icon("bin")
      }
    }
  }
}
```

- **A `popover` lies next to the part before it**, which is its button in nearly every app. Without a part before it, it lies next to what is around it.
  To name the part would take one more word each time. And to always take what is around it would put it next to the whole row here, which looks like a
  mistake of the engine.
- **The engine finds its place, after everything else has one.** It begins where the button begins, `offset` units below (4 by default). Without room below it goes above.
  Near the other edge it ends where the button ends. It stays `edge` units away from the edges, the bars and the keyboard (8 by default), and moves when they do.
  With room on neither side it covers its button, because all of it can be seen then. A test without a phone sees the same places.
  `popover(open, close, edge: 16, offset: 8) { .. }` and `above(close, beside: true, edge: 16, offset: 8) { .. }` change both distances.
- **The page behind it stays bright**, because the popover belongs to one part of it. Otherwise it is like a `dialog`: a tap next to it and back call `close`,
  and a screen reader finds only what is in it.
- Where a button in a `zoom` is, or one that a finger moved, the engine doesn't follow. The popover is next to its place without that.
- **A `tooltip` is [Android's own](screen.md#a-tooltip)**: the user knows it, and the long press, the mouse, the place and the screen reader come with it. So
  it takes only words, and no theme. It belongs to the first part inside that takes taps, because that gets the finger. A test presses a button without
  words by its tooltip.

### Which day, and which time

```
view When(at: time, set: (time) -> nil) {
  pick_date(at.date(in: Clock.zone()), from: Clock.epoch().date(in: Clock.zone())) { day => log("{day}") }
  pick_time(at) { new => set(new) }
}
```

- **Both are a button that shows the value**, and a tap opens a screen, as with `select`. So back leaves without a change.
- **A value that nobody chose yet is `nil`**, also for `select`, and the button shows `hint` then. `about` says to a screen reader what it is, as the field has its name above it.
- **`pick_date` shows a month.** The arrows go to the one before and after it, and a tap on the title shows twelve years at a time, so a year of birth is a few
  taps away. Days before `from` and after `to` take no tap. Today is bold.
- **`pick_time` shows all hours, and every fifth minute.** The arrows go minute by minute. It keeps the day, in the phone's time zone, and leaves out the seconds.
  `at.with(day, in: zone)` is the same time on another day.
  When the clocks go forward, a time that isn't there becomes one an hour later. When they go back, it's the first of the two. A time that nobody changed isn't set.
- **The phone says how**: the first day of the week, 12 or 24 hours, the names, the digits and where the year stands. "Earlier", "Later", "Hour", "Minute"
  and "Done" are texts to translate, as "Loading" is.

| | Android's own | Ours |
|---|---|---|
| What the user knows | The same as in other apps | A month as a grid is the same everywhere. A clock face with hands is Android's alone |
| Size | Nothing for the plain ones. The ones of Material need a library | 10 KB for one and 16 KB for both in an app that uses them, a third of that when zipped, and none otherwise |
| Themes | Colours of the whole app only, and set in XML | `calendar.day`, `calendar.week`, `calendar_step.step` and `clock_face.number`, as any other part |
| A test without a phone | Can't open them | `press("24 December 2026")` |
| An iPhone, later | Another one | The same |

So they are ours. Whoever wants Android's can bring it [in a plugin](native.md).

## Links in a text

```
screen Terms() { text("Be kind") }

view Agree() {
  paragraph {
    text("I agree to the ")
    link("terms") { go(Terms()) }
    text(".")
  }
}
```

- **A paragraph is one text**, so its lines break as if it was written in one go. Its pieces are the parts that are there already, with their looks: `font`, `ink`, and
  `fill` for a colour behind the letters. A part of its own for pieces would be a second way to say the same.
- Only `text`, `link`, `icon` and `image` go into it, also in an `if` or a `for`. Anything else doesn't build, because it has no place among letters. `text_align` and `lines`
  belong to the paragraph. An `icon` or `image` without `width` or `height` is a square as tall as the letters next to it; a screen reader reads its `about` text or nothing.
- **`text(value, selectable: true)`** and **`paragraph(selectable: true)`** let the user mark and copy the words with Android's own handles and menu. Selection works inside a `scroll` and a `list`, next to `tap` on a part around it, and with links in a `paragraph`, and goes away when the text changes or leaves. A `private` value there doesn't build.
- **`link` works alone too.** It's a text and no button, so it takes no more room than its letters. A link is underlined always, because not everyone sees a colour.
- In a test, `press("terms")` follows the link.
- What was found in a search is a loop:

```
view Found(name: text, query: text) {
  paragraph {
    for part, at in name.split(query) {
      if at > 0 { text(query, fill: .line) }
      text(part)
    }
  }
}
```

## Behaviours

```
pub behavior Swipe(away: () -> nil) {
  let drag = drag(.Across)
  action("Remove") { away() }
  state far = false
  look { fill: if far { .accent } else { .card } }
  on drag.moved { far = abs(drag.x) > 120 }
  on drag.end { if abs(drag.x) > 120 { away() } }
}
```

**A behaviour is a view that draws nothing.** It has the same start, the same kind of scope for its `state`, and is told where it stands. So
state, updates and closing work as for any view, and there is little that is new. What it does to the part around it is told in lines too:

| Line | What the engine does |
|---|---|
| `tap { }` | The part around it takes taps, as with a `tap` in the view itself |
| `look { }` | One line for each value. It counts after what the view writes at the part, and before the look of the part. The behaviour written last comes first |
| `drag(.Across)` | The part around it hears a finger that goes this way (`.Across`, `.Down`, or `.Both`) |
| `hold { }` | The part around it takes a long press. See [below](#a-long-press) |
| `tap_at { spot => .. }` | As `tap`, for a block that needs the place: `spot.x` and `spot.y`, and how large the part is. For five stars or a colour to pick. It works in any view |
| `touch(down: spot => { .. }, up: spot => { .. })` | Fires when a finger goes down on the part around it, and once when it leaves (also when a scroll takes it, the part leaves, the app goes away or the window loses focus). Never keeps a `tap` or a scroll from working. Disabled parts hear nothing. `has touch` guards it |
| `tap_twice { spot => .. }` | Runs after two taps in a row on the part around it. Only a part that has `tap_twice` delays its single `tap`, by Android's double-tap timeout. A screen reader gets it as an action named `about` (default `tr("Double tap")`). `has tap_twice` guards it |
| `carry(words)` | Lets a long press drag plain text out of the part around it to this or another app. A `private` text doesn't build. A part has only one of `carry`, `hold` and `action` (E072). A screen reader and a keyboard get a "Copy" action instead, and an app should still offer a button or paste path. `has carry` guards it |
| `takes { words => .. }` | Hears non-empty plain text (at most 100,000 letters, from `item.text` only — never opening URIs or Intents) dropped onto the part around it. Disabled parts hear nothing. Because a screen reader or keyboard can't drag between windows, also offer paste or a button. `has takes` guards it |
| `strokes { points => .. }` | Collects finger moves and their history on the part around it (for example a `box` holding a `canvas`), delivering `[StrokePoint]` with `x`, `y` (in units, mirrored in right-to-left), `force` (0 to 1) and `time` (`0` at the first point of each new stroke, at least `1` after) at most once a frame. Takes the finger from scrolls around it. Past 256 points a batch thins evenly while keeping every stroke's first and last point. Disabled parts hear nothing. `has strokes` guards it. See [below](#drawing-with-strokes) |
| `action("Remove") { }` | [Another way](screen.md#another-way-than-a-swipe) to do the same, by name: in the menu of a long press, and in that of a screen reader. It works in any view |
| `on ..` | Its block as a function, and when to call it. Any view can have one |

- **All behaviours of a part hear a tap**, in the order in which they are written. When the part is disabled, none does.
- **The check asks for an `action`** where something can be dragged, as W07. It's a warning and no mistake, because a drag that only moves
  something to look at needs none. A slider needs none either: `says(.Slider)` can be moved without a finger. In a test, `press("Remove", by: "Milk")` does it.
- A part that goes both ways listens to the way in which the finger went first.
- **Something that draws in a behaviour doesn't build**, because it would lie anywhere in the part. `says` is fine.
- `drag.x` and `drag.y` always say how far the part is from its own place, `drag.width` and `drag.height` how large the part is, `drag.from_x` and
  `drag.from_y` where in the part the finger went down, and `drag.speed_x` and `drag.speed_y` the speed in units a second when it let go (0 before).
  With `.Across` only `x` and `speed_x` change (`y` and `speed_y` are 0); with `.Down` only `y` and `speed_y`; with `.Both` both follow the finger.
  In right-to-left, `x`, `from_x` and `speed_x` mirror with the reading direction. When something else takes the finger, such as a
  scroll, a drag without `rest` is back at 0. With `rest`, `on drag.end` hears the place where it comes to rest, also after a scroll took the finger;
  without `rest`, it hears `x` for `.Across`, `y` for `.Down`, and the distance `sqrt(x^2 + y^2)` for `.Both`. `on drag.moved` runs in the frame of
  the finger. When its block still waits, only the newest place is kept for it.
- **`move_x: drag.x` follows the finger [without a script](#tracks).** Anything worked out from it, such as `drag.x * 2`, doesn't build, because nobody knows the
  value while drawing: `drag.follow([0: 0, 100: 200])` says the same as data.
- At the top of a row or a screen, a behaviour hears the finger, but its look has no part to go to. Put a `box` there.

### A long press

`hold { .. }` stands wherever `tap { .. }` does, also beside one, and its block runs once a finger stayed on the part for as long as this phone asks:

```
state playing = ""
state picked: [text] = []

view SongRow(name: text) {
  row {
    text(name)
    tap { playing = name }
    hold { picked.push(name) }
  }
}
```

- **The finger that held doesn't tap as well** when it goes up. One that scrolls does neither.
- **The innermost part under the finger that takes a tap, a long press or has an `action` gets it.** So a long press on a button inside does nothing
  for the row. A part with only a `hold` gives a tap on to the part around it, because it has no use for one.
- **Nothing on the screen says that it's there**, so it's hard to find. Let a tap or a button lead to the same place, and use `hold` for the
  short way. A screen reader offers it as its long press, and so do the menu key and the other button of a mouse. When it's off or its last
  event still runs, it takes none, as with a `tap`.
- `hold` and `action` on one part don't build (E072): Android opens the names of the actions with the same long press, and one of the
  two would never come. Beside a `tooltip`, `hold` gets the finger, and the tooltip comes with a mouse and a screen reader.
- In a test, `press_long("Blue")` does it, with `by:` as for `press`. It isn't called `hold` for the same reason as `press`: that is a part already.
- `has hold` says whether the build that a user has can do it.

### Drawing with strokes

`time` is `0` at the first point of each stroke and at least `1` for every later point of that stroke. Starting a `.Move` whenever `point.time == 0` draws two separate lines cleanly, even when both strokes arrive in one batch:

```
state lines: [PathStep] = []

view SketchPad() {
  box(width: .fill, height: 240, fill: .card) {
    canvas("Sketch pad", width: .fill, height: .fill) { _, _ =>
      if lines.len == 0 { return [] }
      return [path(lines, line: .ink, stroke: 3, round: true)]
    }
    strokes { points =>
      var now = lines
      for point in points {
        if point.time == 0 {
          now.push(.Move(point.x, point.y))
        } else {
          now.push(.Line(point.x, point.y))
        }
      }
      lines = now
    }
  }
}
```

### `on` in a view

| | When its block runs |
|---|---|
| `on open` | Once, after the view was drawn for the first time. Not again when it's scrolled back or shown again |
| `on every(10s)` | While the view can be seen. Under another screen no time runs, and what is due when it comes back runs at once |
| `on change(value)` | When the value was another one while drawing. With `after:`, once it stayed the same for that long |
| `on back` | When the user goes back with the phone while the view is there. See [the phone's back](#the-phones-back) |
| `on Push.opened { note => }` | As long as the view is there, also under another screen, so nothing gets lost |

- A block never runs twice at the same time. What comes meanwhile waits.
- **When the view goes, its `on`s stop**, also in the middle. A button's block goes on, because somebody wanted what it does.
- `on courses.changed` belongs at the top of a file. In a view it says so when it's built.

## Lists and pages

`list(items) { item => .. }` tells the list and one function. The engine draws only the rows near what can be seen, each by itself
with the function and its item.

- **An item is found again** by its record, by its number, or by its text. The same one twice counts by order.
- After a change of the list, the engine compares both from the front and from the back. What is between is looked up. So one row that
  comes or goes in 1,000 costs a comparison of 1,000 numbers, about 1 µs, and draws one row.
- The rows stay as they are when their item and what the function took along are the same.
- **A row that goes to another place moves there.** It's the same row, so its state, its field with the keyboard and the finger on it stay, and nothing in
  it is drawn again. With a `transition` in its look it's seen on its way. As many rows as possible stay where they are, and the others are put between
  them. One that goes where nobody can see it leaves the tree, as if it had been scrolled away. A list where rows only come and go doesn't pay for this.
- **A row that is scrolled away keeps its state**, and so does a screen under another one. Only their parts leave the tree. So an opened row is
  still open when it comes back, and `back` finds the list where it was.

**Scroll bars (`bars: true`)** are off by default on a `scroll` and a `list`, so Android's grey bar stays hidden. Passing `bars: true` shows it along the scroll direction: vertical for an upright `scroll` and a `list`, horizontal for a sideways `scroll`. It fades while idle and comes back while scrolling. `has scroll.bars` checks whether a build supports it.

**`list(rows, stays: row => row.day) { row => .. }`** keeps a row for which this is true at the top while those after it pass, until the next one like it pushes it
away. The rows are one flat list, with the day above its classes, because then an item that comes or goes is found as in any other list.

- **It's a track, so it is never a frame late**: the engine knows where the row and the next one like it begin, and gives the renderer the way between.
- The engine also keeps the last such row above those that are in the tree. So whatever a finger can reach without the engine has its header.
- `stays` is asked for every item when the list is told. 10,000 rows cost about as much as a `filter` of them.
- Such a row has the colour of the page, because the others pass below it. A box in it can have another one.

**`pull_to_refresh(courses.loading, () => courses.refresh()) { list(..) }`** calls its block when a finger pulls down what is in it, from its start, and stays down until
`loading` is false again. It's written in Drip, with a [drag that rests](#tracks).

- Only a finger opens it. What the engine fetches by itself moves nothing, because nobody asked for it.
- A screen reader takes the finger for itself, so it finds a button "Refresh" there. In a test, `press("Refresh")` does it.
- `loading` comes from outside, as `open` of a `dialog` does. So it can't stay down when a fetch fails.

**`zoom(most: 4, at: scale, set: next => { scale = next }) { image(map) }`** lets [two fingers](screen.md#zoom) make what is in it larger. It takes the room that is there, so it belongs into a `box` with a size when that is
too much. `set` hears how large it is when the fingers let go, and also after two quick taps or the wheel, never once for each frame. Another `at` makes it that large, clamped to `1..most`; without it, it stays where the user left it. The choices behave as a `pager`'s `at` and `set`.

**`page(source) { .. }`** is a choice right where it stands, on what the source holds. It needs no instruction.

| There is | It shows |
|---|---|
| A value | The body |
| A value, and the last fetch failed | Why, in small letters, and the body below it. An old answer is worth more than none |
| An empty list or map, and `empty:` was written | That text |
| Nothing yet | "Loading" |
| Nothing, and the fetch failed | Why, and a button "Try again" |

It reads only what it needs for that. So a refresh in the background draws nothing until something is different.

## Which sources a screen shows

**A screen shows a source when one of its views read it.** The engine knows the cells of each view already, so nobody has to say it. After
each drawing it tells its [sources](sources.md#what-the-engine-does) which these are. A fetch that begins then is on the screen in the same
frame.

- **Reading `source.state` doesn't show the source.** Its `loading` and `updated` are for looking without asking: the view still draws again when they change, but no fetch begins. Reading `value`, `error`, `updated`, `is_old` or `loading` does show it.
- **A screen under another one starts no automatic fetch**, even when it can be seen under a panel. One that runs already goes on,
  and what the screen has stays. When `back` shows it again, what got old by then is fetched.
- A row that is far away doesn't count, also in a screen under another one. Each row can have a source of its own, such as `seats(bus.id)`,
  and 1,000 rows then fetch only for those near what can be seen.
- **A field that gets what it had is no change.** Merging writes all fields again, so 1,000 courses with one other number draw one row.

## What a view reads

Every `GetS`, `GetF` and the other instructions that read a state or a field tell the engine the cell. **Two ways to keep it** were measured, with the
real interpreter, 1,000 courses, 20 rows on the screen, and 5 cells for a row:

| In nanoseconds, best of 9 | Nothing kept | Cells for each view | Marks on columns | An index by cell |
|---|---|---|---|---|
| Draw a row | 287 | 291 | 282 | 384 |
| Draw a header that adds up all courses | 3,969 | 9,347 | 4,051 | |
| Find the views of one change | | 60 | 10 | 5 |
| Views drawn again after a pin | | **1** | 20 | 1 |
| A pin, with all that follows | | **401** | 5,769 | |

**Decided: cells for each view.** Marks on columns are quicker to keep, but a pin draws all rows, and that is 14 times the work. An index finds
views faster, but makes every drawing a third slower, and with 20 or 40 views on the screen there is little to find.

- **A view that reads more than 64 cells of one column keeps the column.** Then the header above costs little memory, and any change of
  the column draws it again, which it has to anyway.
- **Only drawing pays.** The loop of the interpreter is built twice: once that tells what it reads, and once that doesn't, for events. So
  events are as fast as before. The price is the size of that loop in the library.
- An event that changes 2,000 fields sorts them once. Then each view looks up its own cells: 10 µs together.
- `Current` counts as a read too: whether an account is open is a cell of its scope.
- In a `scroll(across: true)`, an `arranged` first says how wide it wants to be with `room` set to `nil`. The scroll can give it that whole width, even beyond the screen.
- What the functions of an [`arranged`](layout.md#a-layout-of-ones-own) read is kept with it. A change of that asks them again and doesn't draw the view.

## Answers that a view keeps

A tap that changes a number next to a list draws the whole view again, and with it would come each filter, sort and sum in it. So a view keeps
the answers of such work, and works one out again only when something in it changed. Nobody writes anything for that, and nobody can see it.

| Kept is | Because |
|---|---|
| A call, an `if` or a `match` in a screen or a view that has a loop in it, also in a function that it calls. Not in a `for`, a row, or a view for any type | Keeping costs a test and four states. That is more than anything short |
| Of a chain such as `all.sort(.day).filter(..)` each part | Another filter doesn't sort again |
| Nothing that makes a record | A record is only like itself, so one could see whether it's the same one |
| Nothing that logs, or that a test answers or counts | Each call counts there |

**When it's worked out again:**

- **A state or a field that it read changed.** The engine knows what was read between `kept.begin` and `kept.end`, which the view tells around the work.
  When one of these cells changes, it sets the state back that says that the answer is good. When the view had the answer, it tells
  `kept.used`, and all these cells count as read again. No new instruction, and nothing new in the format.
- **A `let` or an input is another one.** The view keeps them too and compares, when that takes a few steps: numbers, texts, records and an `enum`
  of these.
- **A list isn't compared.** For one that is itself a kept answer, the view compares how often that was worked out. For an input of the view,
  the engine sets the answer back when the input is another one. Any other one is read again as part of the work, so its cells count. A `var` with a list
  can't be followed like that, so work with one isn't kept, and neither is work with a list that a `let` took by the value of a `var`.
- **A `var` counts by its value at that place**, also when its first value is a kept answer: `var at = first(all)` can get another one a line later.
- **There is a new version.** The same place can be other work now.

**A drawing doesn't have to come to an answer:** an `if` goes the other way, a bug comes before it, or the one around it is still good. So the engine
looks at each answer by what that read itself, and not by what the view read last. It doesn't let go of one only because a drawing didn't
come to it: then two tabs in one view would work out everything again at each change between them.

A bug in the middle leaves no answer. In memory there is at most one answer for each place in an open view. Its list goes when something that it read
changes, also when nobody comes back to it. A screen with a sorted and filtered list of 10,000 rows keeps two more lists of 80 KB each.
How much time all this saves is in [speed.md](speed.md#answers-that-a-view-keeps).

## Looks and themes

A `theme` and a `look` hold no code, but they are values in the source. So the build makes a start for each, which tells its values. **The
engine runs these once when the version is loaded** and keeps tables. After that no script is needed: not for another theme, a new
palette, `dark` or `pressed`.

- **In a view**, a part tells the number of its look and only the values that are written there, such as `gap: 8`.
- **A name such as `.accent` stays a name**: a negative number for a colour, a space or a corner. No written value is negative there.
- What counts is looked up by the engine: written in the view, then the look with a name, then the plain look. In each of them the theme's
  own come first. `ink`, `font`, `slanted`, `underline`, `strike` and `even_digits` go down to the parts inside.
- **New colours** send only the table of colours, because parts have places in that table. New spaces and fonts work out looks again,
  and then the layout, for the nodes that exist.
- **`font(family, size, bold: false, weight: 0, line_height: 0, letter_spacing: 0, slanted: false)`** sets a font in a theme or look. `weight` takes `1..1000` (`0` uses `700` when `bold: true` and `400` otherwise). `size`, `line_height` and `letter_spacing` are in units and scale with the phone's letter size (and with `Theme.with(font_scale:)` for named theme fonts) on both `text` and `input`.
- **`slanted`, `underline`, `strike` and `even_digits`** are `bool` fields on `Look` that go down to the parts inside, as `font` does. `even_digits` gives all digits equal width (`tnum`), also in `measure`. They count for `text`, `link`, `counting`, `button` and the pieces of a `paragraph`; `slanted` and `even_digits` count for `input` too.
- **`shrink_to: 12`** on `Look` lets a `text`, `link`, `counting`, `button` or `paragraph` scale its letters down (at most down to this unit size) until it fits into its `lines` or its fixed `height`. The engine tries at most 6 smaller sizes by halving the range, caches the answer by text, width, height limit and style so redraws ask `measure` nothing again, and sends the chosen size to the renderer. Without `lines` or a fixed `height`, `drip check` warns (`W11`).
- **`measure(text, .title, width: 200)`** gives a `TextSize` with `width`, `height` and `lines` of a text in the look of a `text`, with the phone's real fonts and the user's letter size; in a test it uses the test letters. `width` is the most units a line may take; zero or less is as wide as it likes. The look's fields can also be written on the call, as on `text`, and its `lines` limit sets the most lines shown. It waits for the phone, so call it in an event or `on open`.
- `themed(Paper) { .. }` is a holder that says which theme counts inside. It begins with the plain `ink` and `font` of that theme: the ink
  from outside may not be readable on it.
- **The first theme** is the last one in the app that isn't made from another one. The app's own come after those of the libraries, so it
  has only to write one. `Paper.use()` changes it. A name that only another theme from nothing has, such as a space of a plugin, is still what that
  one says, so an app's own theme leaves no part of a plugin without its spaces.
- **A plain `button` has a pad**, so that it's large enough for a finger without a look.
- **Smallest and largest sizes use four `Space` fields on `Look`**: `least_width`, `least_height`, `most_width` and `most_height`. They clamp any `width` or `height` (including `.fill`, `.content` and `.part`), take theme space names, and follow `Base.with(space_scale:)`. When smallest and largest disagree, smallest wins.
- **Padding by side uses six `Space` fields on `Look`**: `pad_x` (start and end), `pad_y` (top and bottom), `pad_start`, `pad_end`, `pad_top` and `pad_bottom`, alongside `pad` (all four). Each layer expands `pad`, `pad_x` and `pad_y` into the four sides before filling from lower layers, so `card(pad_top: 0)` overrides only the top of `look card { pad: .large }`, `card(pad: 8)` overrides a look's `pad_top`, and `selected { pad_start: .large }` changes one side with a transition. Because all of them are plain `Space` fields, theme names (`.medium`), `Base.with(space_scale:)`, `if` branches and looks work without a new type or syntax, and `pad_start`/`pad_end` mirror automatically where reading goes from right to left.
- **Corners by corner use eight `Corner` fields on `Look`**: `corners_top`, `corners_bottom`, `corners_start`, `corners_end`, `corners_top_start`, `corners_top_end`, `corners_bottom_start` and `corners_bottom_end`, alongside `corners` (all four). Each layer expands `corners` and its side pairs into the four corners before filling from lower layers, so grouped rows can write `corners: .small, corners_top: .card` on the first row and `corners: .small, corners_bottom: .card` on the last. Theme names, `Base.with(corner_scale:)`, state overrides and transitions work unchanged, and `start`/`end` corners mirror automatically in right-to-left layouts.
- **`clip: true` cuts off children at the part's own corners** (`cut_off` in [screen.md](screen.md#looks)): it's a `bool` field on `Look`, off by default, works in a `look`, on a part, and in states like `selected { }`. A `zoom` part always stays cut regardless of `clip`. A direct `text` inside a narrow `clip: true` box wraps to that box's width; to clip text cleanly without wrapping (for instance while `width` has a `transition`), give the inner box or text its full fixed width: `box(width: if wide { 160 } else { 40 }, clip: true, transition: 200ms) { box(width: 160) { text("Hello") } }`.
- **`gradient` is a second colour that `fill` runs into**, down or by `gradient_angle` in degrees as in CSS. Not a list of colours: two of the
  theme are what apps use, a new palette changes them like any colour, and the build can warn about text on both. For more there is an `image`.
- **`focused` counts for the part that has the focus and what is around it**, up to the next part that takes taps itself. So the row around a
  field and its label gets the border, as people expect, but not a card with a button in it, where nobody would know which of them a key
  presses. The part is a field with the keyboard, or anything that takes taps and that the Tab key of a keyboard reached. A finger gives a button no focus. An `input` also runs `focus` when it gets the focus and `leave` when it loses it.
- **A `view` in a theme is a view of its own for the build**, with the path `home.Paper.TabBar`. The theme tells its name, and a view for any type
  has one for each. When a view is reached and the theme there builds another one than before, the engine drops it with its state and begins the
  other. All else keeps its nodes and its state, also when another theme comes from the same one. Without such a view in the app, nothing is looked up.
  A view of another file is told with it, as in `view design.detail(..)`, and then its path is `home.Paper.design.detail`.
  In a theme's view, its own name means the same as everywhere: what the theme builds. So a comment can hold comments. To put a frame around the
  usual one, its parts have to be in a view with a name of their own. What the engine draws, such as `button`, a theme can only give a look.
- **A theme as a value is a text**: its path, such as `main.Paper`, and after `Base.with(..)` each change on a line of its own. So `mine == Paper`
  compares by value, `saved` needs nothing more, and `mine.raw` can be sent and read again with `Theme(text)`. A record would be another one each
  time. `with` on top of `with` puts the changes together. What was made larger and smaller again is the same theme as before.
- **The engine makes a table from such a text** when it sees it for the first time, with the theme at that path below it. When there is none any
  more, that's the first theme of the app. What it can't read does nothing, because the text can come from anywhere, and scales are kept from 0
  (letters: from 0.1) to 10. When there are many, it throws away those that no view uses, so a slider for a colour leaves nothing behind.
- **`with` changes only what has a name in the theme**: `pad: .small` grows and `pad: 12` doesn't. Without `dark:`, a dark colour of the theme stays,
  as in a theme with `from`. A name that is written there has to exist.

## Motion

### Coming, going and changing

This works, in any look:

```
look card.note { enter: .fade  exit: .grow  transition: 300ms }

view Notes(count: int) {
  if count > 0 { card(.note) { text("{count} notes") } }
}
```

| | What it does |
|---|---|
| `transition` | When the look or the place of the part changes, it takes this long. A row that moves up does so too |
| `enter` | How a new part comes: `.fade`, `.grow` or `.slide`, which is from below by its own height |
| `exit` | The same, for a part that is gone |

- **Without `transition`, `enter` and `exit` take 200 ms.** Otherwise a look with only `enter: .fade` would do nothing, and nobody would see why.
- **Only what is new on a screen that is already there comes in.** Not the parts of a screen that opens, or a hundred of them would move at once,
  except for a panel over the page, and not a row that is scrolled into view. The same for going: a row that is scrolled away and a screen that closes just go.
- **The outermost part that is gone decides how long all of it stays.** Those inside it go their own way meanwhile, so a sheet slides down while
  the shade around it fades. The shade of an `above` fades by itself, while what lies in it keeps its opacity and moves by its own `exit`; a
  body without one stays until the shade is gone. A part inside of one that has no `exit` goes at once.
- **A part that is gone stays with the renderer, not in the layout.** The others take its room right away. Its view is closed, it hears nothing, and
  what is behind it can be tapped. When a part with the same site comes back before the end, it's a new one.
- **The engine's own clock says when it has ended**, as for a toast. The plan was an event from the renderer. This needs no new bytes and no work on
  each platform, and a late clock can't be seen, because the part has faded or moved by then.
- `less_motion` leaves out both, and a test runs with it. So it sees at once what is there at the end.
- **Only a box can grow; a `text` or `canvas` can also fade.** An `icon`, `list` or `scroll` can slide, or go into a `box`.
- `dialog`, `menu`, `sheet` and a toast have their own, which a theme can change.

### Springs

`transition` takes either a `duration` such as `300ms` or a `spring`:

```
look card.slot { transition: spring(300, damping: 0.8) }

view Slot(name: text, wide: bool) {
  card(.slot, width: if wide { 320 } else { 140 }) { text(name) }
}
```

- **`spring(stiffness: num = 300, damping: num = 0.8) -> Transition`**, so `transition: spring()` works without numbers. `stiffness` is how
  hard it pulls, and `damping` is a damping ratio: `1` comes to rest without swinging past, below `1` it swings past and settles softly.
- **The type of `transition` is `Transition`** (`enum Transition { Time(time: duration), Spring(stiffness: num, damping: num) }`), just as
  `opacity` and `scale` take `Moving`. Wherever a `Transition` is wanted — in a look, at a part, or beside a `spring()` in an `if` — a plain
  `duration` becomes `.Time`, so `transition: 300ms` stays as it is and `if fast { 150ms } else { spring() }` fits both branches.
- **Wrong values:** `0`, negative numbers, `NaN` and infinities are refused when written down (`E070`), and wrong types fail type checking.
  When worked out at run time, a bad `stiffness` or `damping` falls back to its default (`300` or `0.8`), and the engine clamps them before
  computing wire damping `2 * damping * sqrt(stiffness)` in `[0.01, 1e6]`.
- **Overshoot stays safe:** width and height never go below `0`, opacity stays in `[0, 1]`, scale in `[0, 1000]`, corners and borders `>= 0`,
  and colour blends stay in `[0, 1]`. Children are not laid out again or clipped during the spring.
- **A change in the middle keeps its speed.** Both place and look transitions keep each channel's position and speed from the closed-form
  spring formula (and from the slope of a timed curve when switching to a spring), so reversing a move mid-flight curves smoothly without a
  corner or extra layout.
- **`exit` and the test clock:** the engine computes the spring's settling time to `0.001` of the way (capped at 10 s), using the same formula
  as the renderer. `exit` keeps the node for that long and removes it, and `drip test`, `drip replay` and `drip look` agree with the phone.
- **`less_motion` and "Remove animations"** skip `enter` and `exit` and jump transitions to their end, as for a time.

| Decision | Reason |
|---|---|
| `enum Transition` with `duration` coercion in looks | Matches `Moving`, `Size` and `Shadow`; works in looks, parts, themes, `if` and editor completions without new syntax |
| Damping ratio in Drip, raw damping on the wire | A ratio (`1` = no bounce, `0.8` = soft settle) stays independent of stiffness; the wire format (`Motion::Spring`) stays unchanged |
| Defaults `300` and `0.8` | Gentle 1.5% settle in ~0.5 s; works well for cards, list rows and timetable blocks without tuning |
| Keep velocity per channel in the renderer | Position and velocity are linear in `(x0, v0)` with one shared basis per frame (~80 lines in Kotlin), fulfilling [later.md](later.md#motion) |
| Same settling formula in Rust and Kotlin | `exit` ends and drops the part without a new renderer event, and tests and recordings stay deterministic |

### Shared parts

A part that holds others (such as `box`, `card`, `row`, `column`, `button`, or a user `view`) can take `shared: key`, where `key` is a `text`, an `int`, or a `new` type of either. Empty text means not shared.

```
view Switch(big: bool) {
  if big {
    box(shared: "hero", transition: 300ms, height: 180, corners: 24, fill: .accent) { text("Now") }
  } else {
    box(shared: "hero", transition: 300ms, height: 48, corners: 12, fill: .card) { text("Later") }
  }
}
```

- **Same redraw, same key.** When a part with a key leaves in one place and one with the same key arrives in another in the same redraw, the new part moves from the old part's place, size, colours, corners, opacity and border with its own `transition` (200 ms when none is set). Its `enter` and the old part's `exit` don't run.
- **Content crossfades without re-wrapping.** The old content fades out while the new content fades in at its own layout size, clipped to the morphing box. While flying, the part draws above its neighbours and isn't clipped by a `scroll`, `list` or `cut_off` around it. Both scroll positions count.
- **Interrupted flights continue smoothly.** If the state flips back mid-flight, the next flight starts from where the part is seen right then, without jumping.
- **Taps and screen readers.** Taps go to the new part from the first frame. A screen reader sees only the new part, never two.
- **No partner, normal part.** A part whose key has no partner in that redraw enters or exits as usual.
- **Duplicate key on one screen.** Two parts with the same key on one screen never crash or disappear: the first one in drawing order counts, and while developing the engine logs a message once per key.
- **`less_motion` and tests jump at once.** No flight runs when "Remove animations" is on.
- **Between two screens.** The same `shared: key` works across `go`, `back`, `open`, and tabs that switch screens. Keys still count per screen so dialogs and stacked screens never collide; the engine pairs only the previous top page (ignoring `over` dialogs and sheets) with the new top page. Opening or closing a panel over a page leaves the base page unchanged, so nothing flies into it; navigating out from a dialog pairs the old base page with the new page. A screen opened twice has two distinct screen numbers, and two `go` calls in one block skip the never-drawn middle screen and pair the old page directly with the final one.
- **What the rest of the screens do.** When no key matches on both sides (or either partner is scrolled completely out of sight), screens switch as configured in [Screens coming and going](#screens-coming-and-going). When at least one part flies, the departing page fades out above the arriving page while the shared parts fly on top of both. The fade takes the screen's `transition` (200 ms by default), or that of the part that lands first when it's shorter, because a part that has landed lies in the arriving page and would be covered again. A fade avoids both a hard cut and a lateral slide that fights the flight, and matches the back gesture's fade-out. From the first frame, the departing page ignores taps, scrolls, Tab focus and screen readers, so a finger never hits the wrong screen and a screen reader sees only the new page and one shared part.
- **Interrupted anywhere.** Pressing `back` mid-flight or `go` while flying back continues from the live visual bounds and velocity. Turning the phone or closing the app cancels active flights cleanly. If a script removes the partner row below or it is scrolled out of sight, the page leaves without a flight.
- **Staying above flights (`above_flights`).** Any box-like view (`box`, `row`, `column`, `card`, `button`, or a user `view`) can take `above_flights: bool` (guarded by `has shared.above`) to keep a header or bottom bar drawn and tappable above flying `shared` parts while they move, instead of letting flights cross over it. Bars on a departing page fade out behind the flight as usual.
- **Zero cost without `shared`.** Tracking the last top page is one comparison per frame; pairing runs only when `shared` parts exist.

### Screens coming and going

An app sets how whole screens move once with `look screen`, and overrides a single screen with `look Name`. Both work at the top of a file and inside a `theme`:

```
theme Calm {
  look screen { enter: .Slide  transition: 250ms }
  look Photo { enter: .Fade  transition: spring(300, damping: 0.9) }
}

look Instant { enter: .None }
```

- **Default is today's behaviour.** Without `look screen` or `look Name`, pages change at once (`.None`), while a page leaving behind flying `shared` parts or after a committed back gesture fades out over 200 ms. Setting `transition` changes that time or spring too; setting `enter` without `transition` takes 200 ms.
- **Four ways, symmetric on `back`.** `enter` takes `.None`, `.Fade`, `.Slide` (horizontally from the reading end, mirroring automatically in right-to-left) or `.Grow` (from 0.8 scale and opacity 0). `go` and non-`over` `ask` play the arriving screen's `enter` forward on top while the old page holds underneath until it finishes. `back` plays the departing screen's `enter` in reverse on top while the revealed page is live underneath. `open` (tabs and root changes) switches at once unless `shared` parts fly.
- **Flights, dialogs and the back gesture.** When `shared` parts fly between two screens, the departing page fades out over the screen's `transition` (200 ms default) instead of sliding or growing. `over` screens (dialogs, sheets, menus) keep their motion on their panel look (`look dialog.panel`) and do not trigger page motion; navigating out from one transitions from the base page. Committing an Android 14+ back gesture finishes the departing screen's reverse way from its live mid-gesture scale and offset without jumping (fading out for `.None`, `.Fade` or flights; sliding off or shrinking out for `.Slide` and `.Grow`).
- **Taps, screen readers and "Remove animations".** From the first frame, any departing page (holding underneath on `go` or exiting on top on `back`) drops taps, scrolls, Tab focus and screen readers, so input and TalkBack reach only the new page immediately. `less_motion` and "Remove animations" jump every screen switch at once.
- **Interruptions and cost.** Pressing `back` while a page still enters reverses it from its live position and velocity (preserving spring speed) and drops the older holding page at once. Two `go` calls in one block skip the never-drawn middle screen; a second `go` or a back gesture mid-transition drops any older leaving page so at most one leaving page ever exists, and turning the phone drops leaving pages cleanly. When an app writes no screen look, nothing extra runs; while a page moves, the engine does no per-frame work (one block to start, one `drop` when the engine's clock ends).

| Decision | Reason |
|---|---|
| `look screen` and `look Name`, top-level or inside `theme` | Matches `look dialog.panel`, `look sheet.panel` and `look row.toast`; switches cleanly with `Theme.use`; keeps `screen` headers structural; needs no new syntax, types or module bytes |
| Only `enter`, `transition` and `dark`/`wide`/`less_motion` | A screen is not pressed or padded; disallowing `exit` keeps `go`/`back` symmetric and catches mistakes at build time |
| `look Name` inherits missing fields from `look screen` and theme chain | Matches `Looks::fill` for every other part, so overriding only `enter` keeps the app's `transition` (and vice versa) |
| `open` switches at once (unless `shared` parts fly) | Tabs and root swaps are peers, not a push onto the stack, so a global `.Slide` never slides tabs sideways |
| Horizontal slide uses `place`; fade and grow use `look` | Reuses existing wire changes and `MotionRun` velocity handoff; lets a mid-enter back gesture layer cleanly on top of a sliding page without jumping |
| Departing page stays in `leaving` with `HEARS = 0` and hidden `SAYS` | Zero per-frame engine work, deterministic test clock, and fingers/Tab/TalkBack hit only the new page from frame 1 |

### Numbers that count

`counting(share, .Percent, digits: 1, from: 0, transition: 500ms)` takes what `show` of a number takes and runs to each new value.
`transition` is the one of every look. Without it, it's `spring(300, damping: 1)`, which never goes past its goal. Without `from`, a new
part shows its value at once. Points, money, steps and percentages all have digits to count. Durations, dates and texts have none, so they are a mistake
of the compiler.

| Form | Why, or why not |
|---|---|
| A view of its own, `counting(n)` | **Chosen.** It has the number, so nothing has to be read out of a text, and other texts cost nothing more |
| `transition` on `text` | It would also count in a date or a name |
| `text(n.show(), counts: true)` | `show` gives a text, and the value and its rounding are gone |

- **What goes to the renderer.** The last words from `show`, both values, the decimals, and the digits and signs of the phone's language.
  At rest the part is a text like any other, so the last frame is exactly those words. Tests and a screen reader only know them, and hear them once.
- **On the way** the renderer writes each frame itself, with as many decimals as the last number, and rounds like `show`. No script and no layout runs.
- **The width.** All digits have the same width where the font can do that (`tnum`), and the layout keeps space for the longest number on the way: a minus,
  the signs between groups, how far a spring goes past its goal, and what a count that isn't over still shows. It keeps that until the next change.
- **A change on the way** goes on from the number that is seen, and a spring from its speed too.
- **At once:** a page that comes back, a row that scrolls into sight, "Remove animations", `less_motion`, and a number of 9 × 10¹⁸ or more, where `show`
  has no fixed digits.

### Tracks

Motion is data, [written with normal functions](later.md#motion). They give a `Moving`, and `opacity`, `scale`, `move_x`, `move_y` and `rotate` in a
look take one. A number still stands for itself, as `width: 8` does.

```
view Badge(count: int) {
  box(scale: steps(400ms, [0: 0, 60: 1.2, 100: 1], again: count)) { text("{count}") }
}

fn lean(t: num) -> num { 40 * t * (1 - t) }

view Bell() {
  box(rotate: over(600ms, lean)) { icon("bell") }
}

screen Stops(names: [text]) {
  let scroll = scrolled()

  box(opacity: scroll.follow([0: 1, 120: 0])) { text("Stops", .title) }
  list(names, scroll: scroll) { name => text(name) }
}

pub behavior Sheet(closed: () -> nil) {
  let drag = drag(.Down, rest: [0, 320, 640])
  action("Close") { closed() }
  look { move_y: drag.y  opacity: drag.follow([0: 1, 640: 0.6]) }
  on drag.end { place => if place == 640 { closed() } }
}
```

| | What it becomes |
|---|---|
| `steps(time, points)` | A track over time. The points are in percent of it |
| `over(time, f)` | The same. `f` is worked out at 65 places while drawing, and only the points go out |
| `repeat: true` | For both: it begins again at its end. `loading` and `skeleton` use it |
| `again: count` | For both: it runs once more when this number is another one. Without it, it runs when the part comes |
| `scrolled()`, `scroll.follow(points)` | A track over how far a `list`, `scroll` or `pager` with `scroll: scroll` is scrolled. While nothing uses that `scrolled()` for scrolling, the track reads 0. For a `pager`, points are in percent of a page (100 is one page) across all pages, guarded by `has pager.scroll` |
| `drag.follow(points)`, `move_x: drag.x`, `move_y: drag.y` | A track over how far the finger went, and the way of the finger itself |
| `slip(74)`, `slip(74, first: true)`, `slip(74, stay: true)`, `move_y: away.y`, `away.follow(points)` | How far [a bar went along](#a-bar-that-goes-along) with the scrolls next to it. With `first: true` (`has slip.first`), the bar takes the finger and fling before the scroll moves in both directions. With `stay: true` (`has slip.stay`), it rests where the finger leaves it until the top of a page or `away.show()` |
| `Sensors.roll.follow(points)` | A track over the number that [an event of a plugin](#what-moves-with-the-phone) brings |
| `place: if busy { 72 } else { 0 }` | For a `drag` with `rest`: the place in `rest` where the script wants it (or the closest one when none is equal). Default `nil` starts at the first place in `rest`. Another place goes there. After a finger, it goes back there when the block of `on drag.end` is over, as a field shows its `value` again |
| `rest: [0, .Part(0.5), .Part(1)]` | The renderer takes the next place in the way of the finger, moves there with a spring and tells which (in units). Plain numbers are units and `.Part(..)` is a part of the part's own size along the drag, updated when the size changes. Not used with `.Both` (a compile-time mistake when `way` is `.Both`, and ignored otherwise). `has drag.part` guards `.Part(..)` |
| `on drag.rested { place => }` | The part has come all the way to its place. `on drag.end` runs before that, when the finger lets go, so most need only that one |
| `pager(items, at, next => { at = next }) { item => .. }` | Pages next to each other. The block hears where a finger brought it, and another `at` goes there. On a pager or a drag with resting places, set `settle: 250ms` or `settle: spring(300, damping: 0.9)` to change how it gets there |

- **[The renderer does the rest](screen.md#what-moves-without-the-engine)**, so nothing runs in a frame, and a test on the emulator counts that. `less_motion` leaves out
  all but what follows a finger.
- `move_x` is towards the end of a line and `move_y` is down, because a card can do both. `rotate` is in degrees around the middle, clockwise. They
  move only what is seen: the others keep their places.
- **A box has all of these; a `text` or `canvas` also has `opacity`.** Put a `text` or `canvas` into a `box` for `move`, `scale` or `rotate`.
- **`scrolled()` is a number that the compiler gives to this call**, and no state. What follows it takes the closest list with that number: in its own view,
  or else in one around it. So the header and the list can be in two views, and a screen that is there twice has no mix-up.
- When a finger lets go of a `pager` at 400 units a second or faster, it turns to the next page in that direction. At a lower speed it goes to the nearest page.
- **A `pager` stays where the finger brought it** when it's drawn again with the same `at`, as a field keeps what was typed. While it settles, a
  tap goes to what was under the finger on the arriving page, never the one leaving.
- **Give a pager with many pages a `height`**, such as `height: .fill`. Then only the page that is seen and its neighbours are made, and those that a jump glides
  past, until it stands still. A year of days costs as little as three. Without a height, all its pages are made, because the tallest says how tall it is.
  - **A page that is let go of keeps its state and the places of its scrolls**, as a row of a `list` does. What only it shows isn't fetched meanwhile, and its
    `on open` runs when it's first made.
  - The pager fills that height. A shorter page stands in the middle of it, as it does beside a taller one, so give the page `height: .fill` to begin at the top.
  - A jump over more than 7 pages begins 7 pages before its goal, so it never makes a hundred on the way.
  - The rule is about views: the block of the pager still runs for each item, so let it call a view (`day => Day(day)`) and work things out in there.
- `gap` stands between pages, seen only while turning. Without `peek`, each page is as wide as the pager when it rests, so the
  places where it rests are the pager's width and the gap apart. `peek` shows that much of each neighbour beyond the gap, and
  makes each page smaller on both sides by the peek and the gap. Both default to zero. Centre even the first and last so the
  card in `peek` stays the same size and in the same place. A lone page gets the whole width. Tap a visible edge to turn the page
  safely, without pressing anything on it. A screen reader visits one page at a time.
- **A finger pulls a `sheet` down and away**, which calls its `close`. A list in it goes first. When `close` doesn't close it, it comes back.

- **A drag has a number like `scrolled()`.** What follows it takes the closest part around it that hears this drag, or itself. So one behaviour on ten cards
  moves each card alone.
- **A part with `rest` begins at the first place in the list, and a list in it goes first**, as in a `sheet`. A drag without `rest` goes back to 0 and takes
  the finger at once, as a slider has to. Drawn again, it stays where the finger brought it.

#### A header that gets smaller

`cut_top` and `cut_bottom` in a look take a number in units or a track, and hide so many units at that edge for drawing and touches without laying anything out again. Together with `move_y` they make a header that shrinks as a page scrolls (`has look.cut_top` and `has look.cut_bottom` guard them):

```
screen Trips() {
  let scrolled = scrolled()
  stack(height: .fill) {
    scroll(scroll: scrolled, height: .fill) {
      column(pad_top: 140, gap: 8) {
        for item in ["North", "East", "South", "West"] {
          card { text(item) }
        }
      }
    }
    box(width: .fill, height: 140, fill: .card, cut_bottom: scrolled.follow([0: 0, 80: 80])) {
      box(move_y: scrolled.follow([0: 0, 80: -40]), pad: 16) {
        text("Trips", .title)
      }
    }
  }
}
```

#### What moves with the phone

```
use sensors

view Card() {
  box(move_x: Sensors.roll.follow([-20: -12, 20: 12]), move_y: Sensors.pitch.follow([20: -12, 80: 12])) { text("Card") }
}
```

- **Each event of a plugin that gives an `int` or a `num` can be followed**, also one of your own plugin: how far the phone leans, how loud it is, how far a song is. The places in the points are in
  the unit of the event. They're whole numbers, so let a plugin send percent and not a part of 1.
- **No script runs for it, and no view is drawn again.** The renderer glides from one number to the next. For something that a script has to know, there is `on Sensors.roll { r => .. }`.
- **The plugin listens only while something on the screen follows it.** It stops under another screen, when the app is hidden and when the screen is off.
- **With "Remove animations" it stays at 0**, and the plugin isn't asked. So this is for what is nice to see. A needle that says something takes its number from a state.
- On a phone without the sensor it stays at 0 too. `Sensors.has(.Tilt)` says which it is.
- `move` goes to the right here also where reading goes from right to left, because the phone leans the same way for everybody.

### Shaders

An ordinary pure function that returns an `Rgb` or `Color` can paint a box or a `canvas` figure on the graphics chip. The compiler translates it
from its typed tree to AGSL on the developer's computer, so no compiler ships on the phone and no source text of the app ever enters a
shader.

```
fn shimmer(u: num, v: num, t: num, base: Rgb, glow: Rgb) -> Rgb {
  let wave = smoothstep(0.0, 0.25, 0.25 - abs(u - (t * 1.6 - 0.3)))
  return blend(base, glow, wave * 0.65)
}

look card.loading {
  fill: shader(shimmer, t: over(1200ms, repeat: true), base: .card, glow: .line, else: .card)
}

view Ring() {
  card(.loading) {
    canvas("Loading ring", width: 96, height: 96) { w, h =>
      [arc(w / 2, h / 2, min(w, h) / 2 - 6, from: -90, by: 270,
           line: shader(shimmer, t: over(1400ms, repeat: true), base: .accent, glow: .on_accent, else: .accent),
           stroke: 8, round: true)]
    }
  }
}
```

- **Where it may stand:** `fill` of a box (in a view, a `look`, or a `theme`'s `look`) and `fill` or `line` (and `line`'s `color`) of a
  `canvas` figure. All of these share the single `Brush` type, and any `Color` or theme colour (`.card`, `.accent`) fits as a `Brush`
  automatically. `fill` of a look takes a colour or a shader (box gradients keep using `gradient:` and `gradient_angle:`); `canvas`
  figures accept colours, gradients, or shaders. `ink` and `gradient` stay `Color`, and `theme { colors }` and `Theme.with` take `Rgb`, so a
  user-made theme can never bring code.
- **Inputs:** coordinate and size parameters are filled in per pixel by the renderer and are not passed to `shader(...)`:
  `x`, `y` (place in units from top-start), `u`, `v` (place as parts of the size, `0..1`), and `width`, `height` (size in units of the
  box or the canvas figure's bounds). All mirror horizontally in right-to-left layouts. Any other parameter is passed by name at
  `shader(...)` (or uses its default): `num` (accepting a number or any [track](#tracks) from `over`, `steps`, `scroll.follow` or
  `drag`), `int`, `bool`, or `Rgb` / `Color` (at `shader(...)` any `Color` fits, including symbolic theme colours like `.card` and
  `with_alpha(.accent, 0.5)` that stay in the colour table and update with dark mode or a new palette without running any script). `else: Color` is always required.
- **What the function may use:** `num`, `int`, `bool`, `Rgb`, `Color`, `let`, `var`, arithmetic and comparisons, `if`/`else`, `return`,
  calls to other pure functions (no recursion), fixed-count loops (`for i in a..b` where `a` and `b` are constant integers with
  `0 <= b - a <= 64`), and pure math and colour helpers (`min`, `max`, `abs`, `floor`, `ceil`, `round`, `sqrt`, `clamp`, `mix`,
  `smoothstep`, `fract`, `sin`, `cos`, `ln`, `atan2`, `rgba`, `rgb`, `blend`, `with_alpha`, `red`, `green`, `blue`, `alpha`). The build
  refuses anything else with a direct message: lists, maps, texts, records, enums, optionals, functions-as-values, `while` or
  non-constant loops, recursion, `state`/`saved`/`source`, effects, `private` values (both inside the function and passed to
  `shader(...)`), a missing `else:`, or going over the step limit.
- **Step counting:** at build time the compiler sums worst-case per-pixel work: `1` for each operator, binding, assignment, branch
  check, `return`, or simple helper (`min`, `max`, `abs`, `floor`, `ceil`, `round`, `clamp`, `fract`, `mix`, `rgba`, `rgb`,
  `with_alpha`, `red`, `green`, `blue`, `alpha`); `2` for `smoothstep` and `blend`; `4` for `sqrt`, `sin`, `cos`, `ln` and `atan2`;
  `max(then, else)` for `if`; `(b - a) * (1 + body)` for `for i in a..b`; and `1 + callee` for each helper call. The limit is
  **512 steps per pixel**, max helper depth 8, and max 16 KB of generated AGSL per shader.
- **Odd numbers and accuracy:** integer division and modulo guard against `0` and overflow; `clamp`, `smoothstep`, `sqrt`, `ln` and `atan2`
  guard out-of-domain inputs; and the final RGBA channels turn `NaN` to `0`, clamp to `[0, 1]`, and premultiply alpha for AGSL.
  Because graphics chips use 32-bit or 16-bit floats, rendered pixels may differ slightly from the interpreter (up to 2/255 per channel).
- **"Remove animations" and visibility:** with "Remove animations" on, a repeating time track holds at its first point, a one-shot
  track jumps to its last point, and no frames tick; finger and scroll tracks keep following. When a view is off screen, detached, or
  the app is in the background, animated shaders stop ticking.
- **Fallback and refusal:** on Android 8–12 (below API 33), on a software `Canvas`, or if Android refuses a shader at runtime, the
  renderer draws the `else:` colour. A refused shader logs one warning line while developing and stays silent in a release.
- **Box `effects`:** a look field `effects: [Effect]` applies up to 8 effects to a box and all that is inside it, in list order (`has look.effects`):
  `.Blur(radius)` (takes a number or any track so blur can follow a scroll without running a script; skipped before Android 12),
  `.Colors(table)` (a 4 by 5 colour table of 20 numbers; `grey`, `saturated`, `brighter`, `contrast` and `tinted` make one; works on every phone),
  and `.Shader(shader(fn, ..))` where `fn` takes `sample: (num, num) -> Rgb` to read the box's content and needs no `else:` (skipped before Android 13).
  Boxes without `effects` pay nothing, and effects never blur sibling text or clip sibling shadows.
- **Isolation:** a shader has no access to `state`, `saved`, `private` values, effects, other apps, or screen pixels outside its own box
  (only an effect shader reads its own box's content through `sample(x, y)`). Generated AGSL uses only synthetic names (`_f0`, `_v0`, `_u0`)
  and travels inside the signed module.
- **Measured first** on an Android 14 emulator (API 34, 1080×2201, SwiftShader software GPU): `RuntimeShader(src)` takes **4.35 ms**
  cold (first shader in the process), **0.11 ms** warm for a tiny shader, **0.30 ms** for a 16-iteration loop (~350 steps), and
  **0.23 ms** on a background thread. The first draw pays **10.9–21.4 ms** in `RenderThread` command issue (pipeline compilation), then
  drops to **0.6–1.0 ms** on every steady-state frame; `onDraw` on the UI thread stays **0.02–0.09 ms**. Full-page steady-state swap
  time scales linearly with work on SwiftShader (**14.8 ms** solid, **18.7 ms** tiny, **62.0 ms** 16-iter, **114.5 ms** 32-iter),
  and software `Bitmap` `Canvas` throws `IllegalArgumentException`. An offscreen `HardwareRenderer` 1×1 warm-up took **83.5 ms** and
  did not warm the window's pipeline (still **10.2 ms** `cmd` on screen). **What this tells and can't tell:** it proves SkSL parsing
  is cheap and thread-safe off the main thread, pipeline compilation happens once in `RenderThread` on first window draw (blocking only
  that first draw's render submission, never the UI thread or screens without shaders), and offscreen `HardwareRenderer` pre-warming
  wastes time without warming the window. Because SwiftShader compiles to CPU and shades 2.38M pixels on the processor, these swap
  times do not reflect real phone GPU frame times, driver compile times, or battery use.

| Decision | Reason |
|---|---|
| `Brush` with `Color` coercion on `Look.fill` and `canvas` figures | Matches `Moving`, `Transition` and `canvas` gradients; enforces at compile time that shaders only appear in fills/lines and never in `ink`, `gradient` or `Theme.with` |
| Automatic coordinate params by name (`x`, `y`, `u`, `v`, `width`, `height`) | Lets authors pick units or `0..1` fractions (or both) while keeping the function directly callable in Drip tests with plain numbers |
| AGSL emitted strictly from typed AST with synthetic identifiers | Zero app text can ever enter AGSL; one compiler pass produces deterministic, signed code with no compiler on the phone |
| Parse `RuntimeShader` once on the engine thread (`Tree.read`), compile pipeline on first draw | Keeps cold 4.35 ms SkSL parse off the main thread, caches one `RuntimeShader` per program (uniforms snapshot per draw), and avoids delaying first paint for unused shaders or wasted offscreen contexts |
| Wire `Color` kind 3 indexing shader fills + `shaders` program table | Keeps wire `Color` at 5 bytes, leaves kinds 4+ free, keeps theme colours symbolic, and emits 0 bytes and loads 0 shader classes when an app uses no shader |
| 512-step static limit with fixed-bound `0..N` loops (`N <= 64`) | Matches SkSL loop rules, prevents runaway per-pixel loops at build time, and still fits multi-layer backgrounds, shimmers and glows |
| Translucent `Color` values kept in theme colour tables (`colors`, `dark`, `Theme.with`) | `rgba`/`with_alpha` colours belong in themes for tints, scrims and shader highlights; status-bar lightness blends translucent fills over the page, `above` scales alpha by shade, and contrast checks already composite alpha |

### Crossing a scroll mark

When a screen only needs to know whether a `scroll` or `list` has passed a threshold (such as folding a header), write `on where.past(120) { up => .. }` with the same `scrolled()` value:

```
screen Feed() {
  let where = scrolled()
  state folded = false
  on where.past(120) { up => folded = up }
  scroll(scroll: where) {
    column {
      if folded { text("Compact") }
    }
  }
}
```

- **Once in each direction, never per frame.** The renderer watches the mark and tells the engine only when the scroll crosses it: `true` at or past the threshold (or past 0 for `past(0)`), `false` back before it.
- **Changing threshold, shorter content, or returning screen.** If the threshold moves across the current scroll position, if content shrinks so the scroll clamps back before the mark, or if the screen returns at a different scroll position, the renderer settles the scroll first and fires once if the side changed.

### Which way a scroll goes

A bar that hides while someone reads on, and is back once they look for something above, needs only the way: `on where.turned { up => .. }`.

```
screen Articles() {
  let where = scrolled()
  state shown = true
  on where.turned { up => shown = up }
  column {
    if shown { text("Search") }
    scroll(height: .fill, scroll: where) { text("Many lines") }
  }
}
```

- **Once for each turn, never per frame.** The renderer watches it, as it does for `past`. A turn counts after 24 units the other way, so a
  finger that trembles turns nothing. It begins with up, and says something only once that changes.
- **Only what the user moves counts**: a finger, a fling, a wheel or a screen reader. `where.show`, another size, or content that gets shorter or
  longer says nothing, because nobody looks for anything then.
- **At the very top it's always up**, whatever brought the page there. Else a bar could stay away where no scroll can bring it back.
- For a bar that goes along with the finger, no script has to run at all: see [below](#a-bar-that-goes-along).
- `has scroll.turned` says whether the build that a user has can do it. In the bytes it's a mark [below 0](screen.md), so it needed no event of its own.

### A bar that goes along

In a feed, a shop or a long article, the bar at the edge can make room while someone reads on, and come back with the finger as soon as they scroll up. `slip` is
the track for it: how far the page went since it last turned, from 0 up to a height.

```
state tab = 0

view Feed(name: text) {
  scroll(height: .fill, width: .fill) { for n in 1..50 { text("{name} {n}") } }
}

screen Shop() {
  let away = slip(74)
  stack(height: .fill) {
    if tab == 0 { Feed("Offer") } else { Feed("Order") }
    box(move_y: away.y, opacity: away.follow([0: 1, 74: 0])) {
      tab_bar(["Offers", "Orders"], tab) { at =>
        tab = at
        away.show()
      }
    }
  }
}
```

- **Each upright `scroll` and `list` in the part around it takes it along**, by the way that it really moved. So 30 units up bring back 30 of the bar,
  wherever the page is. It takes nothing from the scroll, and the stretch at the end of a page isn't a way. Of scrolls inside each other each only counts what it moved itself. What
  goes sideways doesn't count, and neither does a `dialog` or a `sheet`, because it lies over the screen.
- **Only what the user moves counts**, as for `turned`. `where.show`, a page that comes back where it was, and content that gets another size move nothing.
- **At rest it's away or there, never in between.** Once the finger is up and nothing flies, a spring brings it to the end that is closer. A finger that
  rests on the page starts none, and a new scroll takes it along from where it is. With "remove animations" it follows the finger all the same, and jumps to its end.
  With `stay: true` (`has slip.stay`), it stays where the finger leaves it instead of going to an end, and comes back only at the top of a page or with `away.show()`.
  It counts as away past half its height.
- **At the top of a page it's there**, and also on a page that is too short to scroll or has no scroll. This counts for the page that moved last or that comes, so nobody can lose the bar.
- **`away.show()`** in an event brings it back, such as the one that changes the tab. As for `where.show`, nothing happens after a bug or `else undo`, and
  an `on change(tab)` can't do it, since that one only hears of a change and makes none.
- **Away, it takes no taps.** What moved gets them at its new place, and what has only faded to 0 gets none. While somebody feels their way over
  the screen with a screen reader, it stays. The focus of a keyboard that goes into it brings it back.
- It's away again after another screen, and after a redraw. When the height changes, one that is all the way away stays so, and one in between stays
  clamped to the new height.
- **It fits wherever the tracks of `drag` and `scrolled()` do**, also as a number of a shader. No script and no engine runs in a frame.
- `has slip` says whether the build that a user has can do it, and `has slip.first` and `has slip.stay` say whether it has those options.

| Decision | Reason |
|---|---|
| Not `where.slip(74)` on the handle of a page | The bar stands outside the pages, and each has its own `scrolled()`. With one track for the part around all of them, nothing is handed up, and another tab changes no source, so nothing can jump |
| `let away = slip(74)` counts for the part around it, and there is no `box(slip: away)` | `drag(..)` works that way already. It's one line less, and nobody can make a track and forget to give it to a part |
| `away` is a value, and not only a name as for a `drag` | Pages and bars are often views of their own, and they can get it as an input, as they get a `scrolled()` |
| The spring can't be changed | It only ends what a finger began and takes a fifth of a second. An input can come later without changing an app |
| A box over it with a `drag` stays as it is | A `sheet` hears a drag and can hold a `slip` too, so they don't share the places where a drag rests |

### Scrolling to a part

To open a long day at the current class, or jump there on a tap, give the `scroll` or `list` a `scrolled()` handle and call `where.show(key, at: .Center)` from an event. In a `scroll`, a part names itself with `mark: key` (`text`, `int`, or a `new` type of either). In a `list`, rows whose item is a keyed record, `text`, `int`, or `new` type of either match automatically even before they are built.

```
type Slot { key id: text, title: text }

screen Day(slots: [Slot], now: text) {
  let where = scrolled()
  on open { where.show(now, at: .Center) }

  column(height: .fill) {
    button("Today") { where.show(now, at: .Center) }
    list(slots, scroll: where) { slot => text(slot.title) }
  }
}
```

- **First drawing opens there at once.** Because `on open` runs before the first frame goes to the renderer, the engine builds the rows around the target, measures their real heights, and opens straight at that place without moving.
- **Later calls move smoothly, and jump with "Remove animations".** Once a scroll is on screen, `show` glides there. In a `list` whose rows ahead aren't built or measured yet, the engine refines the glide as real row heights arrive until the target row lands in place.
- **A finger always wins.** Touching, dragging, scrolling with a wheel, or a screen reader action stops a glide at once, and any pending height refinement or later `show` during an active drag is ignored.
- **Missing or empty keys do nothing.** In development they log once (without printing `private` values); in a release they stay silent. After a bug or `else undo` in the same event, `show` never happened.
- **The first row that is seen** is readable with `on where.first { key => .. }`. It gives a `ScrollKey?`: its `text` (when `is_text`) or its `number`, or `nil` when there is none. A `new` type of `text` or `int` arrives as its raw text or number. It fires only when that row changes, never once for each frame, and never draws the list again for scrolling within the same row.
- **Nested, sideways, RTL, keyboard and screen readers.** `where.show` targets the scroll carrying `where`; if the marked part sits inside an inner scroll, that inner scroll aligns first. Sideways scrolls align from reading start in both LTR and RTL. When a scroll fills the page behind the keyboard or bars, `.Center` and `.End` align within the unobstructed area above the keyboard. Android sends spaced `TYPE_VIEW_SCROLLED` events so a screen reader updates focus bounds without stealing focus from a button outside the scroll.
- **Edge clearance (`inset`).** Pass `inset: 64` to keep the target clear of a floating header or bar: `.Start` places it `inset` units below the top (or past reading start on a sideways scroll), `.End` places it `inset` units above the bottom (or before reading end), and `.Center` centers within the inset region, all clamped to `[0, max_scroll]`. Works on `scroll` (upright, sideways, LTR/RTL) and `list` (including unbuilt rows with unknown heights). `has scroll.inset` checks whether a build supports it.
- **Cross-axis overhang (`clip_cross`).** A `scroll` clips both axes by default (`clip_cross: true`). Passing `clip_cross: false` clips only along the scroll axis so shadows or overhanging badges above/below a sideways row (or beside an upright scroll) draw unclipped while scrolled-off items stay clipped along the scroll axis. `has scroll.clip_cross` checks whether a build supports it.
- **Tests and recordings.** In `drip test`, `shows("..")` sees the rows built by a `list`, `visible("..")` checks whether a text is actually inside the viewport of enclosing `scroll`s and `list`s, and `on scroll.past` settles after `show`. Recordings replay `show` from the triggering event and never write private keys.

### Capturing a part on screen

`capture("ticket")` captures the visible part with `mark: "ticket"` as a `Still` (`has capture`), with its `image`, `words` and marked `spots` relative to the captured part, so sharing, saving and `image(shot.image)` work just as with `still(..)`.

- **Checked before drawing and again by the renderer.** It fails with a clear message when no part on screen has that mark, when the part exceeds the `still` size limits (4,000 units per side or 16,000,000 pixels), or when anything inside it is `private`, a `secret` field with text in it, or a native view of a plugin. Private parts outside the marked part do not block it, and an empty `secret` field is allowed.
- **No overlap, no later block, no bitmap kept.** The renderer records only the marked view and what is inside it right when its block is shown (into a `Picture` turned into a hardware bitmap through the GPU from Android 9 on, or a plain bitmap before), reads it back and writes the PNG on a background thread, recycles every bitmap right after, and answers through `captured`. Overlapping views from outside and later blocks cannot enter the picture. Concurrent captures, page switches and cancelled tasks all finish cleanly.

| Decision | Reason |
|---|---|
| `mark: key` on any drawn part or view, plus automatic keys on `list` items | `list` rows ahead of the viewport aren't built yet, so their body hasn't run; matching the item's key finds unbuilt rows with zero per-draw cost |
| `where.show(key, at: .Start \| .Center \| .End, inset: 0)` on `Scrolled` | Reuses `scrolled()`, matches `Align`/`Justify` naming (`Start`, `Center`, `End`), adds optional edge clearance for floating bars, and needs no stale scroll offset from a plain `scroll` |
| Event call (`tells`), not a view input | One-shot command: never fights a finger on later redraws, and rolls back on `else undo` or a bug |
| Automatic jump on first draw, smooth later, `Refine` (`way = 2`) for unknown list heights | No flicker on open; smooth glides converge to exact heights without ever overriding a finger touch |

## Tests

`open(Stops())` opens the screen in a window of 400 by 800 with letters of a fixed size. The engine lays it out and sends it to the renderer for
tests, so a test sees what a phone would.

```
state stops = 0

screen Count() {
  text("{stops} stops")
  button("Add") { stops += 1 }
}

test "a tap adds one" {
  open(Count())
  press("Add")
  check(shows("1 stops"))
}
```

- **`press("Pin")`** taps what shows this text or says it to a screen reader. `press("Pin", by: "Compilers")` takes the closest one to that text: first
  by what holds both, such as the row, then by distance. When there is none, the test stops and says so. It isn't called `tap`, because that is a part already.
- **`press_long("Blue")`** does the same with a [long press](#a-long-press).
- **`press_back()`** presses [the phone's back](#the-phones-back).
- **`write("Ada", by: "Your name")`** types into the field that shows this text, such as its hint, or else into the one closest to it. Without
  `by`, it's the first one. It replaces what is there, and a field that is `disabled` stops the test.
- **`open`, `press`, `write` and `shows` wait until nothing else is due now**, as `event { }` does. So an `answer(..)` without `after:` is on the
  screen in the next line.
- **`shows("..")`** looks for a text that has this in it, among what is really there. A row far down isn't.
- **`answer(Confirm, true)`** says what comes back from `ask(Confirm(..))`, as for an effect: also `after: 2s`, `nil` for someone who goes back, or
  a function with the inputs of the screen. Then it doesn't open, and `calls(Confirm)` counts. So a test of what happens after a yes doesn't
  depend on the words of a button. It counts where the screen is written in `ask( )`. One that comes as a value, as in `ask(which)`, opens.

## Updates

A new version draws every open screen again, with its start of the same name. Sites and names stay, so state does too. A part that is gone is
gone with its state, and a state with another type begins again. A screen that gets its first state, or loses its last one, stays open. When a screen itself is gone or takes something else, it closes. If it was
the last one, the app is left.

- **The engine keeps the view of a screen, not the function that `go` got.** Functions are numbered in each version, so an old one can't be
  called in a new one. When old code still opens a screen, that function runs in its own version, and the new version draws the view.
- A button does nothing between a new version and the next frame, because its function is an old one.
