# When an app needs a new APK

A release goes to an app over the air when the engine in that app can do all that the release uses. Nobody counts versions, and what an
app doesn't use never stands in its way. Plugins are compared in the same way, by [what each call looks like](release.md#the-list).

## What an engine can do

[`Can`](../crates/drip-code/src/can.rs) is one thing that an engine does: run an instruction, understand a part or an input of it, a look,
one more case of an `enum`, a state such as `dark`, or a setting. There are two lists of them:

- **`Can::all()`** is what this engine does. It's made from the tables that the engine itself reads by: the instructions, the
  [things that are told](../crates/drip-code/src/told.rs) with their inputs, and the settings. So nobody keeps it up to date by hand.
- **`Can::used(module)`** is what a module uses. It's read from the finished module, so nothing about it has to be in there.

Each app build has the first list in [its own list](release.md#the-list), and each release has the second. `drip release` compares them,
says what is missing at which line, and what to write behind `if has`. The phone compares them again before it downloads, and
looks at the module itself before it runs anything.

## The rule behind it

**A number or a name never means anything else later.** Something new gets a new one:

| New | What to do | Who needs a new APK |
|---|---|---|
| A function in `language.drip` with a body | Nothing | Nobody |
| An instruction, a look, a state, a setting | Add it at the end of its table | Who uses it |
| An input of a part | Give it the next number. When it isn't told, it's 0, `false`, an empty text or nothing, and that has to mean what it meant before | Who uses it |
| A case of an `enum` of the engine | Add it at the end | Who uses it, or lets the script choose between the cases while it runs |
| Another meaning, unit or order of something | Give it a new number, and don't use the old one any more | Who uses it |
| Something in a module that it also runs without | [A section](module.md) from 128 on, which older engines skip | Nobody |
| Another form of the module | Raise `FORMAT` | Everybody |

When the compiler tells something that the engine doesn't know, or with another type, every test that builds an app fails.

## A plugin call with more inputs

New inputs of an effect go to the end and have a default that does what the call did before. Then `drip release` compares the call with
what each build has. When all calls leave the new inputs at their defaults, that build gets the old, shorter call, and its native half
stays as it is. A call that needs more is an error for that build, unless the script has another way behind `if has`.

## Decided here

| Decision | Reason |
|---|---|
| The list names what is used, and has no hash of the text of `language.drip` | A hash also changed when only a comment or an unused input did, and it couldn't say what was missing |
| No smallest version in a module | It can't say what is missing, and it keeps out apps that don't use the new thing |
| Inputs by number, not by name | A name would have to be looked up on each drawing |
| A module with a new section below 128 is refused | An engine must never run something that it only understands in part |
