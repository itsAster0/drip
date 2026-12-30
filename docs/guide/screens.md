# Screens and views

A `screen` is a whole page, a `view` is a part. Both only say what to show for the state there is now.

```
type Stop { key id: text, name: text, starred: bool = false }

state stops: [Stop] = []

view StopRow(stop: Stop) {
  state open = false
  let label = if stop.starred { "Remove star" } else { "Star" }

  card {
    tap { open = !open }
    text(stop.name, .title)
    if open { button(label) { stop.starred = !stop.starred } }
    button("Details") { go(Detail(stop)) }
  }
}

screen Search() {
  state query = ""

  column(pad: 12, gap: 8, height: .fill) {
    input(value: query) { new => query = new }
    list(stops.filter(s => query == "" || s.name == query)) { stop => StopRow(stop) }
  }
}

screen Detail(stop: Stop) {
  text(stop.name, .title)
  button("Back") { back() }
}
```

- **Drawing can't pause and can't change state.** Both belong in an event: the block of a `button`, `tap`, `input` or `on`.
- `tap { }` makes the part around it react to a tap, also a single text: `box { text("Terms")  tap { open = !open } }`. Of a `tap` inside another one, only the inner one runs. `tap_twice { spot => .. }` beside it runs after two taps in a row, and only parts with it delay their single tap. `touch(down: spot => { .. }, up: spot => { .. })` hears when a finger goes down and always once when it leaves, without keeping a `tap` or scroll from working. `hold { }` beside it runs after a long press, and then the `tap` doesn't. `carry(words)` lets a long press drag plain text out (never `private` text, and never beside `hold` or `action`), and `takes { words => .. }` hears plain text dropped on a part; also offer copy and paste for screen readers and keyboards. `strokes { points => .. }` in a `box` around a `canvas` collects finger points (`x`, `y`, `force`, `time`) at most once a frame and claims the finger from scrolls around it. What only a `hold` reaches is hard to find, so let something that can be seen do it too.
- `list(items) { item => }` builds only the rows that can be seen. A row's state follows its item. With `list(rows, stays: row => row.day) { row => }`, such a row stays at the top until the next one comes. A `for` over keyed records, numbers or text keeps each item's view and state by key too; without a key it goes by place. With `let where = scrolled()`, `where.show(key, at: .Center)` scrolls to a `mark: key` part or a keyed `list` row (even unbuilt); in `on open` it opens straight there.
- `input` shows `value` and hands each new text to its block, which sets the state. What the block doesn't take goes from the field too.
  It takes `hint`, `keyboard`, `secret` for passwords, `disabled`, `autofocus`, `submit` for Enter, `focus` when it gets focus, `leave` when focus moves, `selection` and `select` (with `Selection { from, to }`, counted like `text.len`) for the cursor, and `about` for a screen reader. By default Next follows enabled fields in reading order and ends with Done. With `lines: 5` in its look, the field grows from one to five lines and then scrolls inside, and Enter starts a new line. Tab also reaches buttons and tappable labels.
- A `button` or `tap` takes no second tap while its event is still running. Two buttons that must not run together both get an `exclusive("code") { }` around their block, and show it with `button("Sign in", disabled: busy("code")) { }`.
- `page(source) { value => }` shows a source with its loading, empty, offline and error states.

## Asking for an answer

```
screen Sure(question: text) -> bool over dialog {
  text(question)
  button("Yes") { back(true) }
  button("No") { back(false) }
}

fn clear() {
  let yes = ask(Sure("Remove all stops?")) else { return }
  if yes { stops.clear() }
}
```

`ask` opens the screen and waits. It gives `nil` when the user leaves without an answer, or when no screen is open. Without `over`, it's a whole page; `over dialog`, `sheet`, `menu` or a view like `view Panel(open: bool, close: () -> nil, body: view) { }` puts it over the page, styled with `look dialog.panel { }` or built with `above(close) { }`.
`back()` closes the screen that it's in, also after a pause. `if step > 0 { on back { step -= 1 } }` in a screen or a view takes the phone's own back instead, as long as it's there. A `dialog` still closes first. `toast("Saved")` shows a few words over the screen for 4 seconds.

## Views inside views

```
view Section(title: text, body: view) {
  text(title, .title)
  body()
}

screen About() { Section("Stops") { text("{stops.len} stops") } }
```

## Parts

- To arrange: `box` `card` `column` `row` `stack` `grid(2)` `space()` `divider()`, `scroll` for a page that can be longer than the phone, and `zoom { }` for a map or photo. Swipe the card or its list to turn both together in `pager(days, at, new => { at = new }, peek: 24, gap: 12) { day => card { list(day.lessons, height: 240) { lesson => text(lesson) } } }`. Tap the 24 units of the next day across the gap of 12. Omit both for full pages. For many pages give it a `height` such as `.fill`: then only those near the seen one are made. Add `tick: true` to a `pager` or a `drag` with `rest` to feel a tick when a finger chooses another place. Add `settle: 250ms` to either to change how it gets there, or give `settle` a spring such as `spring(300, damping: 0.9)`.
- To show: `text` `badge("New")` `icon("bell")` for the file `icons/bell.png`, `image(photo, about: "Ada")` (add `fit: .Fit` to show the whole picture inside fixed sides instead of cutting it, or `.Stretch`) for an `Image` from a plugin or `picture("logo.png")`, the file `pictures/logo.png`, `canvas("Chart", width: .fill, height: 160) { w, h => [line(0, h, w, h, .line, dash: [6, 4])] }` with `line`, `rect`, `circle`, `arc`, `path`, `svg_path("M4 4h16v16z")`, `joined`, `gradient`, `gradient_around`, `gradient_arc` and sibling `labels(at: (w, h) => [anchor(0, h, down: .Above)]) { text("0") }`, `avatar(name)` `progress(0.4, "Loaded")` `skeleton()` `loading()` `top_bar(title) { }` For links and inline pictures in a text: `paragraph { icon("bell")  text(" I agree to the ")  link("terms") { go(Terms()) } }`. In it, `text(word, fill: .line)` has a colour behind it, and an `icon` or `image` without a size is as tall as the letters next to it. Add `selectable: true` to `text` or `paragraph` so the user can mark and copy it (never with a `private` value). `counting(share, .Percent, digits: 1, from: 0, transition: 500ms)` takes what `show` takes, and its digits run to each new value. Only with `from` do they also run when it first comes.
- To set: `toggle(on, "Alarms") { new => on = new }`, also `checkbox` and `slider(n, from: 0, to: 9, about: "Volume")`. `tabs(titles, at) { new => at = new }`, also `tab_bar`. `select(size, sizes, name_of) { new => size = new }` for one of a list, and `choice` for a few short ones. `radio(at == 1, "Bus") { at = 1 }` `pick_date(day, from: first) { new => day = new }` and `pick_time(at) { new => at = new }` for a `date` and a `time`. What isn't chosen yet can be `nil` in these three. For a whole form there is `plugins/form.drip`: `use form.of(Outing) as outing`, `saved draft = outing.draft()`, and `outing.Form(draft, send: "Send") { new => send(new) }`. See [forms](../forms.md).
- Above the screen: `dialog(asking, () => { asking = false }) { }`, also `sheet`, `menu`, and `above(close) { }` for a panel of your own. Each stays as long as its first input is `true`. `popover(sorting, () => { sorting = false }) { }` does too, next to the part before it. `tooltip("Remove") { }` around a button with only an icon says what it is.
- Pictures of views: `still(Ticket(it), width: 320, height: 200)` draws a view off the screen into a `Still`, and `capture("ticket")` captures the part with `mark: "ticket"` that is on the screen now. Both refuse anything `private`, non-empty `secret` fields and native views of plugins.
