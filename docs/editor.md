# In the editor

`drip lsp` is a language server: it speaks the usual protocol for editors over standard input and output. It has no compiler of its own and
no crate from outside. This page says how it works and why. How to set up an editor is in [Editors](editors.md).

## What it answers

| Question | From |
|---|---|
| Errors and warnings | The check of `drip check`, with the same words, codes, notes and fixes |
| Fixes | The exact changes that come with a mistake, and all of them at once as in `drip fix` |
| What is this | The declaration as `drip docs` shows it, its `///`, its type, and "may pause", "may change state" and "may fail" |
| Where is it made, and who uses it | The names that the check found |
| A new name | The same, for each place that uses it |
| What can stand here | `drip at` for what fits, and then all other names |
| Formatting | `drip fmt` |
| The shape of a file | Its tree |

## Which files

**The server checks what `drip check *.drip` checks in the folder of the open file.** These are all files of the app, the plugins that it uses, and `texts`.
What is open in the editor counts instead of what is on the disk. An open plugin is checked as well.

- After each change the files are read from the disk again. That takes about a millisecond for 100 files, and nothing can be old.
- When something else changes a file, such as a switch to another branch, the editor says so if it can. Otherwise the next letter brings it.
- Several folders are several apps, and a letter in one leaves the others alone.

## Fast enough for each letter

An answer has 50 ms for an app of 10,000 lines. A second compiler that keeps everything and works out only what a letter changes would be the usual
way. It would be as large as the first one, and could say something else. Reading and checking all of it is fast enough with four small changes:

1. **Only the trees of files are kept.** A file with the same text is read once. Nothing that follows from other files is kept, so nothing can be
   out of date. A tree that wasn't needed for a few checks goes.
2. **The names of `use form.of(Outing) as outing` need no whole check.** To know what has to be made, the types of declarations are enough. What a
   plugin wrote for the same types is there already and isn't written again.
3. **The answer comes in two steps.** Mistakes in names and types come at once. When there are none, the rest follows as soon as no other
   letter waits: functions that are made from a type, translations, what can't run yet, and the warnings of plugins.

4. **A question about one place looks at one file.** The declarations of all files are enough for the rest. "Who uses it" looks at the files
   that have the name in their text.

While the second step runs, what it said the last time stays, so no message goes and comes back with each letter.


Measured by `cargo test --release -p drip --test lsp -- --ignored --nocapture`, from the letter to the answer, for 85 files with 10,115
lines on a rented machine with 4 shared cores. Half of the answers were there after:

| Answer | Time |
|---|---|
| Mistakes in names and types | 36 to 44 ms |
| Who uses it | 27 ms |
| What it is, what can stand here, where it's made | 7 ms |
| Formatting, the shape of the file | 1 to 3 ms |

The slowest of 40 took 57 ms. A question that comes while a check runs waits for it, up to 54 ms. When all 10,000 lines are in one file, the mistakes
take 52 to 59 ms, because that file is read again with each letter.

What takes longer than that doesn't run by itself: `drip fix` for the whole app, and a new name.

## A new name

**A new name never changes what the app does.** So after the change the server checks the app again, and compares what each name in it means with
what it meant before. When a `let` in between would catch the new name, or something else is wrong, nothing changes and the message says why.

| Case | What happens |
|---|---|
| The app has a mistake | Refused, with the first one. The compiler can't know every place that uses the name |
| `Item { id }` | It becomes `Item { number: id }` or `Item { id: number }`, whichever changed |
| A `saved`, a `saved source` or a `scope` that a release has | It gets `was old`, so phones keep their values. Without a release nothing is on a phone, so it needs no `was` |
| A type, a field or a case inside such a `saved` | Refused. There is no `was` for these, and phones would lose the value |
| A record or an enum that only stands after a `was`, as in `was weekly: Old => ..` | The type gets the new name, because what it's called doesn't count there. Its fields don't. The `weekly` is a name that phones have, so it stays |
| A field that a `rule` names | The rule and its text follow |
| A view with a released `saved` in it | Refused, for the same reason |
| A field or a case that a plugin makes something from, as `json.decode` does | It gets `as "old"` when the outside sees its name. The server still sends `score` |
| Names that a plugin made from it, such as `draft.place` | They get the new one too |
| A plugin writes the name into a text, as in a link to a screen | The change is made, and the editor says which text is another one now |
| A value in a `tr("Hello {name}")` | `texts/hi.txt` follows. When another `tr` still has the old text, the new one gets an entry of its own |
| A name of the language, of a plugin or of a file | Refused. In its own file, a plugin's name can change |

## Small decisions

| Decision | Reason |
|---|---|
| Places are counted in UTF-16 | Every editor can do that, and it's what the protocol has when nobody asks |
| Nothing stops the server but the end of its input or `exit` | A request that it doesn't know gets an error as an answer |
| A file of the language, or one that a plugin made, opens as a copy that can't be written | The compiler has them inside. The copies go when the server ends |
| A mistake in what a plugin made stands where the app asks for it | An editor has no file for the other place |
| Names that fit come first, and all others after them | Someone who types may want to change the type next |
| No names in a comment, in a text and after `let` or `fn` | There a list is only in the way |
| Formatting changes from the first other line to the last one | The cursor and the marks in all other lines stay |
| `drip fix` for all comes only when someone asks for actions | An editor asks at each move of the cursor, for the lamp beside a line |
| It works for one person at one computer: no cache on the disk, no second process | Nothing can be old after an update of `drip` |
