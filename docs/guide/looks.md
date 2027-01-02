# Looks and themes

A view says what is there. A `look` says how a kind of part appears. A `theme` holds the values that looks use.

```
theme Base {
  colors { page: #F7F7F8  card: #FFFFFF  ink: #16181D  accent: #2B6CFF  on_accent: #FFFFFF  bad: #C0322B }
  dark { page: #0F1115  card: #1A1D24  ink: #F2F3F5 }
  space { small: 8  large: 16 }
  corners { card: 16 }
  fonts { body: font("Sans", 16)  title: font("Sans", 20, bold: true) }
}

look card { fill: .card  corners: .card  pad: .large  gap: .small }
look text.title { font: .title }
look text.body { font: .body }
look text.bad { ink: .bad }
look button.main {
  fill: .accent
  ink: .on_accent
  pressed { scale: 0.97 }
  disabled { opacity: 0.4 }
}

view Notice(title: text, late: bool) {
  card {
    text(title, .title)
    text("Leaves soon", if late { .bad } else { .body })
    button("Go", .main) { back() }
  }
}
```

- `.main` in a view picks `look button.main`. A view of your own gets looks as well: `look Notice { }` and `look Notice.small { }`, and in it `box(.small)` is a part with that look. Inside `Notice`, `.small` picks `Notice.small` even when `box.small` exists.
- **There is no cascade.** What counts, in this order: a value written in the view, the look with a name, the plain look. No look reaches into another view. The theme without `from` decides which names exist, and an unknown name doesn't build. Theme names like `.accent` go directly in a look or part input (such as `box(fill: if done { .good } else { .track }) { }`), not in an untyped `let`.
- **Colours and theme colours:** `Color` is what a look takes, including theme colours such as `.accent` and `with_alpha(.accent, 0.2)`. Concrete colours from `#3355FF`, `rgb` and `rgba` have type `Rgb`, which fits wherever a `Color` does, also in a list or a map. `red`, `green`, `blue`, `alpha`, `blend`, theme `colors`/`dark` and `Theme.with` take `Rgb`.
- `ink`, `font`, `slanted`, `underline`, `strike` and `even_digits` go down to the parts inside. `even_digits: true` gives all digits the same width, so a column of numbers stands straight. `shrink_to: 12` makes letters smaller down to that size until they fit into `lines` or a fixed `height`. `font("Sans", 16, weight: 500, line_height: 24, letter_spacing: 0.4, slanted: true)` sets weight (`1..1000`; `bold: true` stays `700`), line height, letter spacing and slant; sizes grow with the phone's letters on `text` and `input`. A view that draws nothing takes no `gap`. An empty `box` does.
- States: `pressed` `focused` `selected` `disabled`. `focused` also counts for a `row` around the field. Conditions: `dark` `less_motion`, and `wide` for a window of 600 units or more. A view asks `if App.wide { }`, or `edges()` for `Edges` (`top`, `bottom`, `start`, `end`, `keyboard`) in units, `behind_bars { }` lets a part go up to every edge of the window, `in_sight()` in a row or column keeps all of that part above the keyboard while a field in it has the focus, `sized { width, height => }` builds what is inside once its own inner room is known, and `clipped(by: shape)` or `clipped(by: start, to: end, at: track)` cuts a box by a path for drawing and touches.
- `says(.Tab, on: at == chosen)` in a part of your own tells a screen reader what it is, and makes it `selected`. With `disabled: true` it takes no taps.
- `fill: #2B6CFF  gradient: #7A3CFF` runs from the first colour down into the second, and `gradient_angle: 90` to the right. `fill` on a box (and `fill` or `line` on a `canvas` figure) also takes a [shader](../views.md#shaders): `box(fill: shader(shimmer, t: over(1400ms, repeat: true), base: .card, sheen: .line, else: .card)) { }`. `box(effects: [.Blur(8), .Colors(grey(1))]) { }` puts blur, colour tables (`grey`, `saturated`, `brighter`, `contrast`, `tinted`), or effect shaders on a box and everything inside it in list order, and `.Blur` also takes a track. `width` and `height` are a number, `.fill`, `.content`, `.least` (as small as it goes without breaking a word) or `.part(0.5)` for half of what is around. `least_width`, `least_height`, `most_width` and `most_height` clamp any of those (and when smallest and largest disagree, smallest wins).
- `enter` and `exit` are `.fade`, `.grow` or `.slide`. `transition` takes a time such as `200ms` or a `spring()`, also for `enter` and `exit`: `spring(300, damping: 0.8)` sets how hard it pulls and how much it swings (`1` settles without swinging past). A `text` or `canvas` can fade or slide, an `image`, `icon`, `scroll` or `list` can only slide, and a box can do all three. With `box(shared: item.id, transition: 400ms) { }`, a part that moves elsewhere on the screen — or between two screens on `go` and `back` — flies from its old place.
- **Ignored fields warn (`W11`):** only boxes draw borders, shadows, gradients, blur, transforms and `pressed` states (of `opacity`, `scale`, `fill`, `corners`, `move_x`, `move_y` and `rotate`). `text`, `counting` and `link` take `fill` as a highlight and `opacity`; `image` and `icon` take `corners`; `scroll` and `list` take layout and pass `ink`/`font` down. `drip check` warns (`W11`) when a built-in part gets a look field it ignores — put it into a `row` or `box` with that look, or leave the field out.
- For whole screens, write `look screen { enter: .Slide  transition: 250ms }` at the top of a file or inside a `theme`, and `look Detail { enter: .Fade }` to override one screen. `enter` is `.None`, `.Fade`, `.Slide` (from the reading end) or `.Grow`, and `back()` plays it in reverse. `open()` switches tabs at once, and when a `shared` part flies the old page fades out over `transition`.
- `move_x` `move_y` `rotate` `scale` `opacity` `cut_top` and `cut_bottom` also take something that moves: `box(scale: steps(400ms, [0: 0, 60: 1.2, 100: 1]))` in percent of the time, or `box(rotate: over(600ms, lean))` with a function that gets 0 to 1. `repeat: true` never ends, and `again: count` runs it once more. `cut_top` and `cut_bottom` clip drawing and touches at that edge without laying out again.
- For what follows scrolling: `let where = scrolled()`, then `list(names, scroll: where) { name => text(name) }` (or `pager(items, at, next => { at = next }, scroll: where)` where `100` is one page) and `box(opacity: where.follow([0: 1, 120: 0]))`. To react once when it crosses a place: `on where.past(120) { up => folded = up }`, and each time the user turns: `on where.turned { up => shown = up }`. A bar that goes away with the finger and comes back: `let away = slip(74)` (or `slip(74, first: true)` so the bar moves before the list in both directions, or `slip(74, stay: true)` to leave it where the finger lets go) in the view around the pages and the bar, then `box(move_y: away.y) { }`, and `away.show()` in an event. To scroll to a marked part or list row from an event: `where.show(key, at: .Center)`.
- For what follows a finger: `let drag = drag(.Down, rest: [0, .Part(0.5), .Part(1)])` (or plain numbers in units) in a behaviour, then its `look` has `move_y: drag.y`, or the `opacity` is `drag.follow([0: 1, 320: 0])`. Also add `action("Refresh") { refresh() }` in the behaviour for everyone who can't swipe.

| Group | What a look can set |
|---|---|
| Space | `pad` `pad_x` `pad_y` `pad_start` `pad_end` `pad_top` `pad_bottom` `gap` `width` `height` `least_width` `least_height` `most_width` `most_height` `align` `justify` |
| Fill | `fill` `gradient` `gradient_angle` `opacity` `blur` `effects` |
| Edge | `corners` `corners_top` `corners_bottom` `corners_start` `corners_end` `corners_top_start` `corners_top_end` `corners_bottom_start` `corners_bottom_end` `border` `border_dash` `shadow` `clip` |
| Text | `ink` `font` `slanted` `underline` `strike` `even_digits` `text_align` `lines` `shrink_to` |
| Motion | `enter` `exit` `transition` `scale` `move_x` `move_y` `rotate` `cut_top` `cut_bottom` |

## Another theme

```
theme Paper from Base {
  colors { page: #F4ECD8  card: #FBF6E9  ink: #3B2F1E }
  corners { card: 0 }
  look card { border: 1  shadow: .none }
}

view PaperButton() {
  button("Paper") { Theme.use(Paper) }
}

view Sample() {
  themed(Paper) { Notice("Harbour", late: false) }
}
```

- It changes values, looks, or how a view is built: a `view` inside a theme replaces the one with that name and those inputs. `Theme.use`
  changes the whole app, `themed` only the parts in its block. State stays, except in a view that the theme builds.
- `Base.with(colors: ["accent": mine], font_scale: 1.2)` gives a `Theme` that the user made. `saved look: Theme = Base` keeps one, `look == Paper`
  compares it, and `look.raw` is a text to send, which `Theme(text)` reads again.
- Smaller parts have looks too: `look toggle.track`. `use design` brings a theme and views for whole pages, as in `design.page("Profile") { text("Ada") }`.
  A theme `from design.Calm` changes them, and `view design.detail` in it builds that view in another way.
- `drip look theme app.drip` lists each name with its value, the line that says it, and the parts that have the colour. `--set accent=#C0322B` tries another.
