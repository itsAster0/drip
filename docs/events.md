# State and events in a module

What step 6 of the [plan](plan.md) adds to version 2 of [the module](module.md), and how the interpreter and the
[engine](live.md) share the work. Not built yet.

**The interpreter runs instructions and owns every value. The engine decides what runs, and never looks at a value.** The border
is `Outside` in `drip-engine`, with the list of what it needs in [vm.md](../crates/drip-engine/src/live/vm.md).

## New parts of a module

| Part | Holds |
|---|---|
| `scopes` | For each kind: its name, the kind it's in, and the type of its key. Kind 0 is the app |
| `cells` | For each `state`: its scope, name, type, whether it's `saved`, and the function that gives its first value |
| `effects` | For each effect that is used: its name, the types of its inputs and of its results |
| `starts` | Functions that the engine may start, by name: each `on`, tap, fetch and `single fn` |

- Names are texts. The interpreter gives each name one number that stays the same in every version, so the engine compares numbers.
- Two types of different versions are the same when they look the same all the way down, with the names of records and
  fields. The interpreter works that out when it loads a module, and gives equal ones the same table.
- **`Func::may`** says whether a function may pause and whether it may set state. One that may not can't call one that may, and
  the check refuses it. Drawing starts only functions that may do neither.

## New type

`Scope(kind)`: an open scope, by its number. Numbers start at 1 and are never used again, so 0 is `nil` and `Opt` of it works like that
of a record. It points to nothing, so cleanup ignores it.

## New instructions

| Instruction | |
|---|---|
| `GetS a, k` | a = state k. Shares a list or map |
| `SetS b, k` | State k = b. Shares, like `SetF` |
| `CallIn a, b, k` | Like `Call a, k`, inside the scope in b. b is before a. Afterwards the function is where it was before |
| `Ask a, k` | Effect k. Inputs and results lie as in `Call`. The task pauses, and goes on after it with the results |
| `Single a, k` | The same for a `single fn` |
| `Undo` | Ends the task. Everything it changed since it started goes back |

- **Which scope.** A task has at most one open scope of each kind that it's in. `GetS` finds the state through that. A function says in
  which scope it runs, and the check wants a caller to be in the same one, in one inside it, or to use `CallIn`.
- **A closed scope.** `GetS` of a state that is gone reads the zero of its type, and `SetS` does nothing. The engine stops a task of a closed
  scope at its next pause.
- **Failures.** `T!` is already several results: whether it failed, the error, and the value. An effect gives the same, so a failure
  needs no rule of its own. For `else undo` the compiler tests the first one and uses `Undo`.
- `together` needs tasks inside a task, and rules for them in the model first. So it isn't here.
- `value`, `loading`, `error` and `updated` of a source are cells that only the engine sets. `refresh`, `expire`, opening and closing a
  scope are effects of the engine itself, by name. So sources and scopes need no instruction.

## Notes

`undo` and bugs put old values back. The interpreter tells the engine before the first change of a cell or of a field that lasts, with
the old value. An old value is in a second place then, so a list in it is marked as shared: the first change of an event
copies it, and later ones don't.

- A record made by this event needs no notes. A bug or `undo` leaves nothing that leads to it.
- While drawing and in `drip run` there is nobody to tell, and that costs one test.

## Stacks

- A task that pauses keeps its registers and its place. What it made in the arena moves out then, so an event that waits for the
  network holds only what it still uses, and the arena starts again for the next one.
- Stacks that are done are kept for the next task. A tap on a warm app asks the system for no memory.
- Cleanup starts from the states of all open scopes, the stacks of all tasks, and what the engine holds: notes, inputs and answers
  that wait. It finds which registers count as it does for a function that waits for a call.

## What the check adds

- `Ask`, `Single` and `CallIn` follow the rules of `Call`. Inputs of `Ask` and `Single` are owned, because they outlive the call.
- `SetS` in a function that may not set state, and a pause in one that may not pause, are refused.
- The function for a first value has no inputs, may do neither, and gives the type of its cell.

**Done when** two versions of one module run on the real interpreter through all 2,160 orders of the [live](live.md) model with the same
trace, a bug in the middle of an event leaves every state as it was, and a warm tap that sets a state asks the system for no memory.
