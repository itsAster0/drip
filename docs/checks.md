# Checks of the screen

`drip check --ui app.drip` draws each screen that the tests of an app open on other phones than the one of a test, and says what nobody can read, tap or hear
there. It needs no phone. Seven of the samples take a third of a second each, and the weather with its many drawings two seconds.

```
main.drip:238:9: warning ui/contrast: "Remove" is #FFFFFF on #FF9A93, a contrast of 2.0. Letters like these need 3, in the dark. Seen in the test "a basket"
  238 |         button("Remove", .danger) { remove(line) }
      |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  Fix: write `bad: #D17E79` into the `dark` of your theme

20 screens of 3 tests on 6 phones: 1 finding
```

**A wrong finding costs more than a missed one**, because nobody reads the next list after three wrong ones. So each check is silent when it can't be sure.

| Check | Finds | Is silent about |
|---|---|---|
| `cut` | What ends outside of the window where nothing scrolls. Letters that don't fit the box around them. A word that breaks inside | A text with `lines`, because somebody wanted that. An address |
| `covered` | Two texts that lie on each other | A page under a question. What only touches |
| `contrast` | Letters under 4.5 to 1, or 3 for large ones and for signs, as WCAG 2.2 counts it | A picture, a `canvas` or something that moves behind them. What is disabled, and what a screen reader leaves out with `says(.None)`. The worse end of a gradient |
| `tap` | A place smaller than 48 with another one so close that a finger hits both. Any under 24 | One with room around it, and links in a text |
| `name` | What can be tapped or typed into, and a screen reader has no name for | |

- **The same finding is there once**, with the phone where it's worst. The same two colours are one, however many texts have them, and so is a page that is too long.
- **Each has one way to mend it.** For a colour that is the closest one that is enough, of the letters or of what is behind them, whichever changes less.
- It's a warning, so the command ends with 0. `--json` gives the same as for `drip check`.

## Which screens, on which phones

After each step of each test, such as a tap, the screen is drawn on all phones, unless it was there before with the same texts. Then the test goes on as if nothing
had happened. So more tests find more, and a screen that no test opens isn't looked at.

The usual phone is 400x800 with light colours. **Each of the others differs from it in one thing:** dark, 320x640, 800x1280, letters of 200%, from right to left, and each
language in `texts`, in its own direction. All of them together would be many, and hardly find more. A test that makes its letters larger itself isn't made larger again.

`ui.txt` next to the app changes that. Each line can be left out:

```
phones 360x740, 800x1280      // `phones` alone is only the usual one
letters 130%, 200%
languages de, ar
dark no
right_to_left no
checks cut, contrast          // without it, all of them
tap 44
contrast 7
```

## When it's right as it is

A comment says so, on the line or on one of its own above, with a reason. Without a reason it counts for nothing.

```
text("SOLD", ink: .pale) // ui: contrast ok, the price above says it too
```

## A check from a plugin

Any `pub fn` of a plugin or of the app that takes `[ScreenPart]` and gives `[ScreenWarning]` is one. It gets each screen on each phone as a list: what each part is, what it
shows, its place, its colours and how large its letters are. `drip docs ScreenPart` has the fields.

```
pub fn capitals(all: [ScreenPart]) -> [ScreenWarning] {
  var found: [ScreenWarning] = []
  for it, at in all {
    let first = it.text.slice(0, 1)
    if it.kind == "button" && first != first.upper() {
      found.push(ScreenWarning { part: at, code: 1, message: "A button begins with a capital" })
    }
  }
  return found
}
```

In the plugin `words` this is `words/1`. `ignore words/1` in `app.drip` turns it off, and a comment too. It runs only in this command, never in an app.

## Decisions

| Decision | Reason |
|---|---|
| The screens of the tests, and no list of them | The tests know how to get there, with which answers. A second list would be old soon |
| 48 only where another place is close | A button of the language is 44 high, and works well alone. Where a finger hits the wrong one, 48 is what Android asks for |
| A field counts with the box around it | An app can't make the field in it larger |
| Letters have a fixed size, as in a test | A phone's differ by a few units. So a word has to miss a fifth of its room before it's told |
| Settings in a file beside the app, and not in `app.drip` | They change nothing in the app, so the language needs no words for them |
| Nothing `private` is in a finding | It's [the same build](look.md#nothing-private) as for `drip look`. A place to tap with a private text isn't told as too narrow |
| `clip: true` still reports text that doesn't fit its box | `clip: true` is also used on cards to clip corners or images, so silencing it automatically would hide text cut off at 200% letters. Intentional cuts (like a digit roller) use `// ui: cut ok, <reason>`; children clipped inside a box that fits on screen don't trigger window-edge findings |
| No picture of the screen | The line says where it is, and `drip look screen` shows the rest |

**The samples** were gone through by hand on 26 December 2026: 9 findings in 8 apps, and all 9 are right. The first try had 31, and 22 of these were wrong or the
same thing twice. [Each rule above](../crates/drip/tests/ui.rs) that says when a check is silent comes from one of them, and a test has the 9, so that a new one is looked at.
