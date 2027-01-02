# Texts in several languages

Decided on 24 December 2026, from the owner's third list, for version 1. What doesn't work yet says so.

## Marking a text

```
text(tr("Hello {name}"))
text(tr("{left} classes left", one: "One class left"))
```

- **The text in the source is the original**, so an app reads the same as before and no key has to be made up. `tr` is a function and not
  a new word. Its input has to be a plain text, as for `needs`, because the build looks for all of them. So `let title = tr("Home")` outside
  of a function is refused too: the build works it out, but the language can change later. Write a function.
- **The original is English**, `en`. An app that is written in another language works, but `one:` is then only for exactly one.
- **What isn't marked stays as it is**, such as a name from the server. `drip check --texts` lists the plain texts
  that parts, screens and toasts get without a `tr`, as W06. It leaves out plugins, tests, and what has no letters. An app with one language never sees this.
- Two equal texts that mean something else get `about:`, as in `tr("Leave", about: "a day off")`. The translator sees it too.
- **`one:` is for a single one of the first `int` in the text.** It may leave that number out. The sign doesn't count, so `-1` is a single one too.
- **The messages of errors need no `tr`**, because an `enum` has no place for one. They are looked up like the others. So are the
  "Loading" and "Try again" of `page`.
- What has a private value in it is private in each language.

## The translations

One file for each language, `texts/hi.txt`, with the original and what it becomes:

```
Hello {name}
  = नमस्ते {name}

Leave
  about a day off
  = छुट्टी

{left} classes left
  one = {left} कक्षा बाकी
  other = {left} कक्षाएँ बाकी
```

- An original starts its line, and what belongs to it is indented. A text is written as in the source, but `"` needs no `\`. Values can
  be in any order, and more than once.
- The name is the code of the language, such as `hi`, `pt-BR` or `zh-Hant`.
- **The build checks** that each translation has the same values in braces, and the forms that its language needs: 2 for English, 6 for
  Arabic. A mistake stops it, and says which lines to add. A form for a single number, such as Arabic's `two`, can leave the number out.
- A missing translation stops nothing and shows the original. So does an empty one, `=`. One that nothing uses any more does no harm.
- **`drip texts app.drip`** adds the missing ones at the end of each file, with an empty line for every form of the language, and names those that
  nothing uses any more. It changes and deletes nothing that is there. `drip texts app.drip hi` begins a new file.
- **Translator files:** `drip texts app.drip hi --export po` (or `--export json`) writes the file of that language to the screen, and
  `drip texts app.drip hi --import hi.po` reads it back. Without a language, one file in `texts` is taken and an imported file is named
  by its file name or its `Language:` header. PO maps `about` to `msgctxt`, the original to `msgid`, and forms to `msgid_plural` and
  `msgstr[n]`, with a `#. forms: ..` comment that keeps their names. JSON is one flat object with the original (and `\nabout ..` when
  there is one) as key, and a text or an object of form names as value. Importing updates translations and adds new texts, keeps every
  other line of the `.txt` file, and refuses a damaged file before changing anything.
- **Forms go by the rules of Unicode (CLDR 46)**, for whole numbers. French, Spanish, Italian, Portuguese and Catalan have a form of
  their own for exactly a million, "1 million de fichiers". Nobody is asked for that one, and it gets `other`.
- **Translations come over the air**, because they are part of the release. A change of one is a change of code, signed and undone in the same way.

### Without a release

`Language.fill("hi", words)` changes texts while the app runs, for one language that the app has, also for the original `en`.

- **`words` is a map from the original to the translation, both written as in the files.** An `about` goes on a line of its own after the
  original, and each form on a line of the translation. So the server sends this:

```
{ "Hello {name}": "नमस्ते {name}",
  "Leave\nabout a day off": "छुट्टी",
  "{left} classes left": "one = {left} कक्षा बाकी\nother = {left} कक्षाएँ बाकी" }
```

- Each call takes the place of all that came before for this language. A text that isn't in it shows what the release has.
- An entry with other values, a brace left open or a form missing is left out, and the `log` names it. One plain text for a `one:` text
  counts for every number. Nobody hears of an original that this release doesn't have, because the same answer is for others too.
- It lives until the app closes, so keep the answer in a `saved source` and call `fill` in an event before the first screen.
- What shows a text is drawn again, so call it only when there is something new.

### In the module

`tr` becomes plain code: a comparison with the language for each one that has this text, then the original. The rules for forms are
functions in Drip, so only those of the app's own languages get into a module, and the phone's library knows nothing about any of this. An app
without translations pays nothing for its `tr`.

Measured on 24 December 2026, in bytes of a module:

| What | Grows by |
|---|---|
| 100 `tr` without a translation | 0 |
| The same with one language, whose texts are 2,390 bytes | 11,046 |
| A second language | 6,828 |
| `n.show()` for an `int`, then also for a `num` | 2,308, 3,439 |
| `t.show()`, then also a date in all three ways | 4,837, 5,281 |

The phone's library stays the same.

**Only an app that uses `Language.fill` pays for it.** The build sees whether any file does. Then each `tr` asks a map first, with its original as
the key, and goes on as before when there is nothing. Without it a module has neither the map nor the question: 100 `tr` with one value each
take 4,022 bytes, and 21,733 in an app with `fill`. With one translation these are 13,480 and 34,739.

## Numbers, dates and times

`"{n}"` stays the same in every language, because it also goes into addresses and to servers. `n.fixed(2)` does the same with a fixed number of
digits after `.`, and works everywhere including in a `worker fn`. Writing for people is asked for:

| Example | Gives, for English in India |
|---|---|
| `n.show()` | `12,34,567` |
| `mark.show()`, `mark.show(digits: 2)`, for 8.5 | `8.5`, `8.50`. Without `digits` at most 3 after the point |
| `share.show(.Percent)`, for 0.756 | `76%`. With `digits: 1` it's `75.6%` |
| `day.show()`, `.Long`, `.Weekday` | `24 Dec 2026`, `24 December 2026`, `Thursday` |
| `day.show_to(other)`, `.Long` | `24–27 Dec 2026`, `24 Dec – 3 Jan 2026`, `24 Dec 2026 – 3 Jan 2027` |
| `day.weekday().show()`, `day.weekday().show(.Short)` | `Thursday`, `Thu` |
| `Language.first_weekday()` | `Weekday.Sunday` |
| `t.show()` | `6:45 pm`, or `18:45` when the phone is set to 24 hours. `t.show(in: zone)` is for another time zone |
| `Clock.zone()`, `Language.week()` | The phone's time zone, and the first day of its week: 0 is Monday, 6 is Sunday |

- **The phone sends a small table** with its [language](screen.md#the-phones-language): the signs for numbers, how digits are grouped, the names
  of days and months, the order of a date, and 12 or 24 hours. It has all of this already. So drawing never waits for the phone, and a
  view may call `show`. What shows such a value is drawn again when the table changes.
- **All of it is written in Drip**, in the language's own file. The phone's library doesn't grow, and an app that never calls `show` has none of it.
- `.Percent` and not `.percent`: these are cases of an `enum`, and those begin with a capital everywhere else.
- `Clock.zone()` gives its answer without a pause, so a view may use it too. It was an effect in the first plan.
- `tr("{n.show()} seats", one: "One seat")` counts by `n`.
- An app that has no translations, but is on a German phone, shows English names in the German order: the table is for the language of the app
  and the region of the phone.
- A test and `drip run` always have the same table: English with 24 hours, as in `24 Dec 2026`, and UTC.
- Only the Gregorian calendar, which is the usual one on Android in every language.
- `day.show_to(end)` writes a range: one day as `24 Dec 2026`, days of one month as `24–27 Dec 2026`, and otherwise the shared year once or
  both days whole, in the order of the phone's table.
- **Relative time:** the [`ago`](plugins.md#shipped-plugins) plugin has `ago.ago(when, now)`, which says `just now`, `5 minutes ago`,
  `in 2 hours`, `yesterday`, `3 days ago`, `2 weeks ago`, `4 months ago` or `2 years ago`. Its texts use `tr` with `one:` forms, so
  they are in `texts/<lang>.txt` like any other.

## Which language

- The one that the user picked for this app in the phone's settings, else the first of the phone's languages that the app has, else the original.
- `Language.use("hi")` changes it in the app. What shows a text is drawn again, and every `state` stays. One that the app doesn't have is a
  mistake when it's written right there, and changes nothing otherwise. `Language.all()` has the codes of all, the original first, and
  `Language.now()` is the one that is shown.
- **The phone keeps the pick, not the app.** Android has a setting for it, so the app and the settings always say the same, and
  a pick is there before the app's first frame. The phone also finds the best match, because it knows that `pt-PT` can do for `pt-BR`.
- The app asks the phone at each `App.active`, so before its first frame and when the user comes back from the settings. An app
  without translations never asks. [What the phone answers](screen.md#the-phones-language) is an effect and no new event of the renderer.
- A test and `drip run` have no phone. They start with the original, and `Language.use` works in them.
- Right to left follows from the language of the app, and not from the phone's. [The phone says it](screen.md#the-phones-language) with `window`.

## Later, or in a plugin

Deferred i18n items (multi-number and gender forms, short day names, and `with Language("hi")` in tests) are tracked in [later.md](later.md#d-language-engine-and-runtime).
