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
way. It would be as large as the first one, and could say something else. Reading and checking all of it is fast enough with three small changes:

1. **Only the trees of files are kept.** A file with the same text is read once. Nothing that follows from other files is kept, so nothing can be
   out of date. A tree that wasn't needed for a few checks goes.
2. **The names of `use form.of(Outing) as outing` need no whole check.** To know what has to be made, the types of declarations are enough. What a
   plugin wrote for the same types is there already and isn't written again.
3. **The answer comes in two steps.** Mistakes in names and types come at once. When there are none, the rest follows as soon as no other
   letter waits: functions that are made from a type, translations, what can't run yet, and the warnings of plugins.

While the second step runs, what it said the last time stays, so no message goes and comes back with each letter.

