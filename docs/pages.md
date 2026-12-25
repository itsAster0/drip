# Pages that read like what they show

[`plugins/design.drip`](../plugins/design.drip) is a design system: one theme, its looks, and a few views for pages. It's plain Drip on the public
interface, so an app can take another one instead, or write its own.

```
use design

state quiet = false

screen Profile() {
  design.page("Profile") {
    design.section("Academic") {
      design.detail("Programme", "B.Tech")
      design.detail("Specialisation", "Computer Science and Engineering")
      design.item("Courses", "7") { go(Courses()) }
    }
    design.section("Phone") {
      design.switch("Quiet hours", quiet) { on => quiet = on }
    }
  }
}
```

| What | It is |
|---|---|
| `design.page(title) { }` | A whole screen that scrolls when it has no room. Around a `list` it says `moves: false`, because a list moves by itself |
| `design.section(title) { }` | Rows that belong together, with a line between them. The title can be left out |
| `design.detail(label, value)` | What something is called, and its value |
| `design.item(label, note) { }` | A row that does something, such as opening a page. The note is the small text at its end |
| `design.switch(label, value) { on => }` | A row with something that is on or off |
| `design.entry { }` | Any other parts as a row, such as a field |
| `design.heading(title)` | The title of a page. `page` draws it, and a theme can build it in another way |
| `design.Calm` | The theme. `use design` is enough: it's the first theme of an app that writes none of its own |

What comes with it, so that no page has to think of it:

- **The same spaces**: 16 at the edges and in a row, 28 between sections, 8 between a title and its rows.
- **Light and dark**, with colours that the build checks for reading.
- **Large letters.** A label and its value are on one line while both have room, and below each other when they don't. Nothing is cut off.
- **Right to left**: the value goes to the left and the label to the right.
- **A screen reader** hears a row as one thing: "Programme, B.Tech". Titles are headings, so it can jump from one to the next, and an `item` is a button.
- **On a wide window** the page is at most 640 units wide and in the middle, because long lines are hard to read.

## Changing parts of it

From small to large:

```
// An app that changes parts of it
use design

// One look, in the whole app
look design.section { gap: 4 }

// A theme with other values, looks and parts
theme Mine from design.Calm {
  colors { accent: #B3261E }
  corners { card: 4 }
  look design.entry.body { pad: .medium }
  view design.detail(label: text, value: text) {
    design.entry {
      says(.None, "{label}, {value}")
      text(label, .label)
      text(value)
    }
  }
}

fn main() {
  Mine.use()
  open(Plain())
}

screen Plain() {
  design.page("Marks") { design.section { design.detail("Physics", "81") } }
}
```

- `view design.detail(..)` in a theme builds that view in another way, wherever the app says `design.detail`. It has the same inputs, and the build says so when it doesn't.
- An app with a theme of its own from nothing, `theme Own { }`, still gets every name that only `design` has, such as the space between sections.

## Another one instead

No page changes in either case:

- **A plugin with a theme from this one**, as above but with `pub theme Loud from design.Calm`. The app says `loud.Loud.use()`, also while it runs, or
  `themed(loud.Loud) { }` for a part of a page.
- **A file `design.drip` next to the app**, with the same views. It comes before the plugin of that name.

The first way is for a different appearance, and what isn't said there stays as it is. The second takes over everything.

## Decisions

- **`entry` draws its own line, and the section leaves out the first.** So a row in an `if` or a `for` needs no thought, and a section never has a line at its edge.
- **`moves` is an input of the page** and not found out by itself: a list inside something that scrolls would have to build all its rows.
- **No arrow back**: Android has a gesture and a key for that. An app that wants one builds `design.heading` in its theme.
- **No `detail` for private values yet**: its value is a plain `text`. Such a row is an `entry` with a `text` that may show them.
- **A field has no edge here**, only the colour of the page behind it and an edge while someone types. Among rows with lines, one more frame is too much.
- **What the plugins lacked** and every one has now: a theme that builds a view of another file, smaller parts with names in a view of one's own
  (`look entry.body`), the names of a plugin's theme in an app that has a theme from
  nothing, and `says(.None, "Programme, B.Tech")`, which now gives a screen reader these words for all that is inside, and before hid it.
