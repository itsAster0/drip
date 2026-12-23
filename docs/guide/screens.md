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
- `tap { }` makes the part around it react to a tap.
- `list(items) { item => }` builds only the rows that can be seen. A row's state follows its item.
- `input` shows `value` and hands each new text to its block, which sets the state. What the block doesn't take goes from the field too.
  It can also have `hint`, `keyboard`, `secret` for a password, `disabled`, `autofocus`, and `submit`, a function for the enter key.
- A button takes no second tap while its event is still running.
- `page(source) { value => }` shows a source with its loading, empty, offline and error states.

## Asking for an answer

```
screen Sure(question: text) -> bool {
  text(question)
  button("Yes") { back(true) }
  button("No") { back(false) }
}

fn clear() {
  let yes = ask(Sure("Remove all stops?")) else { return }
  if yes { stops.clear() }
}
```

`ask` opens the screen and waits. It gives `nil` when the user leaves without an answer, or when no screen is open.
`back()` closes the screen that it's in, also after a pause. `toast("Saved")` shows a few words over the screen for 4 seconds.

## Views inside views

```
view Section(title: text, body: view) {
  text(title, .title)
  body()
}

screen About() { Section("Stops") { text("{stops.len} stops") } }
```

## Parts

- Basic: `box` `text` `image` `canvas` `input` `scroll` `phone`
- Layout: `column` `row` `stack` `grid` `space`
- Made from them: `card` `divider` `button` `badge` `toggle` `checkbox` `radio` `slider` `choice` `progress` `skeleton` `tabs`
  `top_bar` `tab_bar` `icon` `avatar` `loading` `list` `pager` `select` `pick_date` `pick_time`
- Above the screen: `dialog` `menu` `popover` `sheet` `toast` `tooltip`
