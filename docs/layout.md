# Layout

How the engine decides where everything goes. It is close to flexbox. The code is in
[layout](../crates/drip-engine/src/layout.rs), and what goes to the renderer in [screen.md](screen.md).

**Widths come first, from the window inwards. Heights follow from them.** So a width never depends on a height, except for
a picture with a fixed height.

| Kind | Its children |
|---|---|
| `column`, `box` | Below each other |
| `row` | Next to each other |
| `stack`, the window | On top of each other, the last in front. `align` is across, `justify` is down |
| `grid` | In columns of the same width, row by row. A row is as tall as its tallest child |
| `scroll` | As a column, or as a row when it goes across. They never shrink along it |
| `space` | None. It takes what is left, or has a fixed size |

| Size | Means |
|---|---|
| fit, the default | As large as what is inside, but not larger than there is room |
| fill | A share of what the others leave. Across the direction of the parent, all of it |
| fixed | This many units. It never shrinks |
| part | A part of the parent without its pad and gaps, so two halves fit next to each other. In a scroll, a part of what can be seen |
| least | As small as it goes without breaking a word: the longest word of a text, the sum of a row, or the largest child of a column |

- **Without `align`**, children of a column, stack or grid are as wide as their place, and children of a row are centred.
  A picture is never stretched. With `align`, children are only as wide as they need.
- **`align: .baseline` in a row** puts all children on one line of writing: a price next to its small currency, and a button next to both. Of a column or a
  button the first text counts. What has no text stands on the line. For anything but a row it's the start.
- `smallest` and `largest` count for every kind of size. When they disagree, `smallest` wins.
- `between` puts what is left between the children. A single child is at the start.

## When there isn't enough room

- **In a row, the longest child gets shorter first**, until all fit or it is as long as the next one. So a long title wraps
  and "82%" next to it stays whole. Text and pictures can shrink to nothing, but a pad and a fixed size can't.
- Children with `fill` get what the others leave, but together at least a quarter of the row when they need it. So a name
  doesn't vanish next to a long address.
- In a column only a scroll shrinks. A list above a button leaves room for the button.
- What still doesn't fit sticks out at the end. Nothing wraps into a second row. That is what `grid` is for.

## `fill` inside `fit`

The parent is as large as if the child had `fit`, and then the child takes what is left of that. Several with `fill` get
enough for the one that needs the most, so "OK" and "Not now" are equally wide. In a scroll, `fill` takes what is left of the
visible part, and what it needs when there is nothing left.

## Text, pictures and lists

- A text is as wide as its longest line, wraps when it gets less, and is as tall as its lines. An input with one line
  is as large as its hint, so typing moves nothing.
- A picture keeps its shape when only one of its sides is given or when it has to shrink.
- A `list` is a scroll that only has the rows near the visible part, and half as many again on each side. In a fast fling there are up to two screens
  on the side it goes to, because a slow phone shows what the engine made two or three frames later. So it can't be as tall as its rows, and has
  `fill` or a fixed size.

## A layout of one's own

`arranged(across, down) { .. }` asks two functions of the app or a plugin where its parts go. `across` comes first, for all parts, and then `down`. Each gets an `Area` and gives a `Placed`:

```
fn in_columns(area: Area, columns: int) -> Placed {
  let room = area.room ?? 400
  let wide = (room - area.gap * (columns - 1)) / columns
  var parts: [Place] = []
  for _, at in area.parts { parts.push(Place { at: (at % columns) * (wide + area.gap), size: wide }) }
  return Placed { parts }
}
```

| Of an `Area` | Is |
|---|---|
| `room` | How much there is without the pad, or `nil` when the question is how much it would like to have |
| `gap` | The `gap:` of the `arranged` |
| `parts` | What there is to place |

| Of a `Piece` | Is |
|---|---|
| `wants` `least` `word` | How much it takes when there is enough, what it can't get smaller than, and across: the smallest width that keeps every word inside unbroken (`0` without wrapping text) |
| `fills` `part` `bends` | What its look says: `.fill`, `.part(0.5)`, or nothing |
| `size_in(room)` | How much it takes in so much room, by all of the above. `stretch: true` makes one that `bends` as large as the room |
| `base` | For `down`: from its top to its first line of writing |
| `at` `size` | For `down`: where `across` put it |

- **A `Placed` has one `Place { at, size }` for each part, in their order.** `at` counts from where reading begins, or from the top. All are units.
- The layout is as large as its parts reach, or `size` when that is more.
- There are up to three questions for each direction: how much it wants (`room` is `nil`), how much it needs (`room` is 0 and each part wants its least), and where everything goes in the room that it
  got. Final placement always passes a definite `room`, even when it equals what was wanted.
- **An answer is kept until something about it changes:** a size of a part, the room, the gap, the function with what it took along, or a state or field that it read.
- After a bug the parts are below each other. It's asked again once something in it has changed, and after three bugs only when the function is another one.
- An `arranged` without parts isn't asked.
- **A look belongs at the `arranged`, so a view with a layout has inputs for it,** such as `gap: num = 8`. `gap:` at the view itself is for a box around it.

**What it costs:** [the times](speed.md#a-layout-of-ones-own) of a grid with 1,000 parts. A screen without one pays nothing.

## Pixels

- Pads and gaps are rounded to whole pixels. For everything else **the edges are rounded and not the sizes**, so neighbours
  touch, and three thirds of 100 pixels are 33, 34 and 33 wide. Along a scroll each child is rounded on its own.
- From right to left, start and end change sides. Only the engine knows: what goes out has `x` from the left.

At most 200 nodes can be inside each other.
