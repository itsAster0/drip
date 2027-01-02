# The model

What [drip-code](../crates/drip-code/src/lib.rs) says, in Lean, without any other package. `./check` builds it, runs the
modules made by hand, and fails if a proof has a gap. It needs [elan](https://github.com/leanprover/elan).

`drip-model` reads the stream in [docs/module.md](../docs/module.md) from standard input and prints one line for each
module. Besides the lines there, it could print `wrong type` or `no end`. Either would be a mistake in the model.
`drip-model share` does the same with lists and maps that are changed in place. `drip-model apps` does the calls of an engine to the interpreter again, one app after the other.

| File | Holds |
|---|---|
| [Code](Drip/Code.lean) | Types, instructions, modules |
| [Read](Drip/Read.lean) | A module from its bytes |
| [States](Drip/States.lean) | What is known of a register: set, lent, owned |
| [Check](Drip/Check.lean) | What is refused |
| [Same](Drip/Same.lean) | When types, states and scopes of two versions are the same |
| [Num](Drip/Num.lean) and [Text](Drip/Text.lean) | The rest of two decimals, a decimal as text, and work on text |
| [Run](Drip/Run.lean) | The interpreter. It stops where a task asks the engine for something |
| [World](Drip/World.lean) | What all tasks have together: records, scopes, states and notes, from any number of versions |
| [Show](Drip/Show.lean) | The line for a module |
| [Proof](Drip/Proof.lean) | The proof for one task |
| [Quiet](Drip/Quiet.lean) | The proof that a run for a first value or an order stays without effect |
| [Tasks](Drip/Tasks.lean) | The proof for many tasks of many versions |
| [Wrong](Drip/Wrong.lean) | What goes wrong without two of the rules for versions |
| [Saved](Drip/Saved.lean) | Reading what another release saved, from its bytes |
| [SavedGood](Drip/SavedGood.lean) | The proof that this never gives a value of a wrong type |
| [Replay](Drip/Replay.lean) | Does the calls of an engine again |
| [Share](Drip/Share.lean) | Who owns a list or map: a second interpreter with memory and marks |
| [ShareGood](Drip/ShareGood.lean) | The proof that nobody sees a change in place |
| [Others](Drip/Others.lean) | The same for what states, notes and other tasks hold |
| [Live](Drip/Live.lean) and [Live/](Drip/Live) | The engine while requests run and code changes, in [docs/live.md](../docs/live.md) |

`./compare` runs random modules and random apps in Rust and here, and reads random saved values with both. `./compare-live` runs the same apps in the Rust engine and in `drip-live`: all 40,680 orders, and 100,000 random apps that
`drip-live run` reads from standard input.

## Proved, for every instruction

- One step from a good state gives a good state or a good end (`step_good`). In a good state each register that the check says
  is set, and each field, item and key, holds a value of its type (`set_holds`).
- So a module that passes the check never ends in `wrong` (`never_wrong`): it never reads a register that holds nothing, or a
  value of another type. The results are as many as the function promised, and of those types (`results_good`).
- `Tell` is no pause: the run goes on in the same step, and its row is unset after it. Whoever hears it gets every input of the table, in
  order, and each has its type, whether it's there each time or comes from a register (`told_good`). What a start is told is all that its
  function takes after its scope, but for the number for the engine (`told_start`).
- `Now` reads what the phone says. Nothing is assumed about its clock and its random numbers but their types.
- That includes calls of functions that are values: the called one is always in the table of its type and gets inputs of its types.

## Proved about first values, defaults and orders

What gives a state its first value or a list its order may do nothing that others notice. The compiler refuses a script that tries it. A module
doesn't say it of a `CallF`, because which function runs is only known then. The interpreter looks at it there.

- **Such a run never waits for an answer, sets no state, closes no scope and takes nothing back** (`quiet_good`), in every module that passes the check.
  It can only open one of many scopes, or tell something and go on.

## Proved, for tasks that wait and for several versions

An app starts tasks, answers them, stops them and loads versions, in any order (`Move` in [Tasks](Drip/Tasks.lean)). While a task
waits, others may change everything they can reach. The steps that a task may still take can be any number at any time, so the limit for
a whole event changes nothing here.

- **No task ever reads a value of the wrong type, or a register that holds nothing** (`never_wrong_tasks`). An answer has to have
  the types that the module says. Nothing else is assumed about it.
- Two versions share a state only when its scope, name, meaning and types are the same all the way down (`sameState_right`). So what one version
  puts there, the other can read (`state_read`, `state_write`). Two kinds of scope aren't the same when many of only one can be open.
- Loading a version leaves all values good for the older ones (`load_good`).

Two rules can't be weaker, and `Wrong` has the smallest app for each: the types in the key of a scope belong to what a state means, and a
`single fn` only gives its results to a caller of its own version.

## Proved about saved values

[Saved](Drip/Saved.lean) reads the bytes of [docs/saved.md](../docs/saved.md) as `live/shape.rs` in the engine does: it compares the shapes in the file
with those of the module, then reads the value and each record that it leads to.

- **Reading a saved value never gives one of a wrong type** (`saved_good`). It holds for every module that passes the check and for any bytes, also damaged
  ones and those that no release wrote. Either nothing is read, or every slot, item, key and field has its type. That includes fields that are new, fields
  that are gone or at another place, an enum in a record that nobody sees, and records that lead to themselves.
- So the state can hold it, and every version that shares that state can read it (`state_good`).
- Two parts of the check are needed for it: the names of the fields of a record are apart (`target_own`), and the slots of a shape are what its parts make
  of them.

Assumed is only that the function of a new field gives what it promises, which `results_good` proves. `./compare` reads the same values with the engine and
here. In 4 of 10 cases a few bytes are damaged.

## Proved about who owns a list or map

[Share](Drip/Share.lean) runs a module with lists and maps as places in memory, as the Rust interpreter does. Each list or map
tracks its owner: one register (`reg`), one record field (`field`), one state slot (`state`), or `shared`. It has every instruction
that a task runs by itself, and follows the states that the real check works out:

- Changing an owned list or map in place when it has no mark gives the same as when they are plain values, at every step
  (`unseen`). So nothing that can still be read changes. The fields of all records show the same too.
- A list or map owned by a register has at most one owner, in all functions that run or wait, and is never inside another one
  (`one_owner`).
- Changing a list or map owned by a record field in place when nobody wants its old value back (`kept = false`) gives the same
  as copying it, for every list and map change (`mutField_same`, `changeField_note`). Reading the field (`GetF`/`GetLF`),
  overwriting it, or taking a note marks the old value `shared`, so the next change copies instead.
- What is in a list, a map, an optional value or a function value always has the mark already. So reading it, or copying what
  it's in, never has to set one (`share_same`).
- A record is never copied, so it needs no mark. All who hold it see its new fields, here and in `Run`.

`drip-model share` runs modules this way. `./compare` does it with 20,000 random modules in each round, and they give the same lines. Only what
reads the clock or a random number is left out there, about a fourth.

**Between tasks, what goes to a note, an answer or another task gets the mark first, and a state or field owns its list or map
until it is read or noted** ([Others](Drip/Others.lean)). These hold for every module, also one that the check refuses, and for the same instructions:

- Whatever a task does until its next pause, all that states, notes and other tasks hold shows the same (`others_same`, `mutField_others`).
- Changing a list or map owned by a state slot in place when no note needs its old value keeps every other state, note and task
  unchanged (`changeState_safe`). Reading (`getState_safe`) or setting (`setState_safe`) a state marks the value `shared`.
- When another task goes on then, that is true for it too (`turn`).
- Giving a value away with the mark, or taking one that has it, keeps it true (`pass_safe`, `take_safe`).

At the end of `ShareGood` and `Others`, small modules show what goes wrong without each rule: reading or noting before an
in-place change, or mutating under the wrong field or state owner, as well as the five register-ownership rules.

## Not proved

- What the engine does with values on the phone. [Live swap](../docs/live.md) lists all that `Live` lacks.
- What an engine with screens does, but for the order of `go`, `ask` and `back`: which cells a run reads, which values it keeps, and which of them are alike. A value that it keeps
  and gives to a new task is any input of the right type for the proof, so `never_wrong_tasks` holds for it.
- That a value is still the same after it was saved and read again, or what an update makes of it. Random updates in the tests of the engine say that.
  How the engine writes a value isn't here.
- That each run ends. The steps make sure of it, but there is no theorem.
- That reading the bytes, or writing the line, follows `docs/module.md`.
- What a `Tell` for a plugin copies. In Rust, more than 100 values inside each other are `Bug::Depth` there, and too many copies are
  `Bug::Copies`. The model goes on, and the random apps tell no plugin.
- For `GetS`, `SetS`, `Ask`, `Tell`, `Single` and `Together`, only that marking the lists and maps that they pass on is enough, not that each of them does it.
- That Rust sets each mark and looks at it. Random modules test that: with one of eight such places in Rust broken, at least 55 of 100,000 gave
  another answer, or the interpreter crashed. So the random modules have enough maps and records as they are.
- That what an engine does is always a `Move`. `drip-model apps` looks at each call
  and says `wrong` when the engine may not make it.
- Anything about the limit on memory or on copied items, or cleanup, and that frames can lie on each other.
- That the Rust check and interpreter do the same. Random modules test that.
