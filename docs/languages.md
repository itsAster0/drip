# Texts in several languages

Decided on 24 December 2026, from the owner's third list. **In version 1, and not built yet.** The names are proposals.

## Marking a text

```
text(tr("Hello {name}"))
text(tr("{left} classes left", one: "{left} class left"))
```

- **The text in the source is the original**, so an app reads the same as before and no key has to be made up. `tr` is a function and not
  a new word. Its input has to be a plain text, as for `needs`, because the build looks for all of them.
- **What isn't marked stays as it is**, such as a name from the server. `drip check --texts` lists the plain texts in parts that
  `tr` is missing for. An app with one language never sees this.
- Two equal texts that mean something else get `about:`, as in `tr("Leave", about: "a day off")`. The translator sees it too.

## The translations

One file for each language, `texts/hi.txt`, with the original and what it becomes:

```
Hello {name}
  = नमस्ते {name}
{left} classes left
  one = {left} कक्षा बाकी
  other = {left} कक्षाएँ बाकी
```

- **`drip texts`** writes the missing ones into each file and names those that nothing uses any more. It deletes none.
- **The build checks** that each translation has the same values in braces, and the forms that its language needs: 2 for English, 6 for
  Arabic. A mistake stops it. A missing translation doesn't, and shows the original.
- **Forms go by the rules of Unicode (CLDR)**, by the first `int` in the text. They are worked out when the app is built, so only the rules for the app's own
  languages are in it.
- **Translations come over the air**, because they are part of the release. A change of one is a change of code, signed and undone in the same way.

## Numbers, dates and times

`"{n}"` stays the same in every language, because it also goes into addresses and to servers. Writing for people is asked for:

| Example | Gives, for English in India |
|---|---|
| `n.show()` | `12,34,567` |
| `share.show(.percent)`, for 0.756 | `76%` |
| `day.show()`, `.long`, `.weekday` | `24 Dec 2026`, `24 December 2026`, `Thursday` |
| `t.show(in: zone)` | `6:45 pm`, or `18:45` when the phone is set to 24 hours |

**The renderer sends a small table** when it starts and when the language changes: the signs for numbers, how digits are grouped, the names
of days and months, the order of a date, the first day of the week, and 12 or 24 hours. The phone has all of this already. So:

- the engine's library gets no tables of all languages
- drawing never waits for the phone, and a view may call `show`
- a test always gets the same table, English with 24 hours, or another one with `with Language("hi")`

## Which language

- The one that the user picked for this app in the phone's settings, else the first of the phone's languages that the app has, else the original.
- `Language.use("hi")` changes it in the app, and is kept. Then everything is drawn again, as for another theme, and every `state` stays.
- Right to left follows from the language.

## Later, or in a plugin

| What | Where |
|---|---|
| Money, "5 minutes ago", the order of names in a language | A plugin |
| Forms for more than one number in a text, and for "he" and "she" | After version 1. Until then, two texts and an `if` |
| Files for the programs of translators | A tool that turns `texts` into theirs and back |
