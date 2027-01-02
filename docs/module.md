# The module file

What the instructions mean is in [drip-code](../crates/drip-code/src/lib.rs). This is how a module is written to bytes, and
how the Rust interpreter and the Lean model are compared.

## Bytes

Numbers are little-endian. A list is its length as `u32`, then its items.

| Part | Bytes |
|---|---|
| Start | `DRIP`, then the container format (`FORMAT`) as `u32`, now 20 |
| `types` | A list of 5 bytes each: the number of the case (`Int` 0, `Num` 1, `Bool` 2, `Text` 3, `List` 4, `Map` 5, `Record` 6, `Opt` 7, `Scope` 8, `Func` 9), then two `u16`. What a case doesn't use is 0 |
| `records` | A list. Each is its `name`, and `fields` as a list of `u16`. One that the compiler made has no name. No script changes those, so two are the same when their fields are |
| `values` | A list of the types of functions that are values. Each is its `name`, `inputs` as a list of `u16`, `lent` as a list of `u8`, `results` as a list of `u16`, and `cases` as a list. Each of those is its `func` as `u32`, and `takes` as 0 or as 1 and the record as `u16` |
| `scopes` | A list. Each is its `name`, `parent` as `u16`, `key` as a list of `u16`, and `many` as `u8` |
| `states` | A list. Each is its `scope` as `u16`, `name`, `means`, `saved` as 0 or as 1 and a `u16`, `private` as `u8`, `place` as `u8` (`Files` 0, `Device` 1, `Cache` 2), and `first` as `u32` |
| `shapes` | A list. Each is its `slots` as a list of `u16`, the number of its case as `u8`, and then the parts below |
| `effects` | A list. Each is its `name`, with the web addresses that it may reach after it (see below), `tells` as `u8`, then `inputs` and `results` as lists of `u16`. One that only tells has neither: each `tells` says itself what it brings |
| `tells` | A list of the ways to tell somebody something. Each is who hears it: 0 and an effect, or 1 and a start, as `u32`. Then its inputs as a list, by rising numbers: the number as `u16`, the type as `u16`, and what it always is, as a `u8` and more. That is nothing 0, when it lies in a register, zero 1, `false` 2, `true` 3, a whole number 4 and `i32`, a larger one 5 and `i64`, a decimal 6 and its 64 bits, a text 7 and its place as `u32`, or a start 8 and its place as `u32` |
| `starts` | A list. Each is its `name`, `func` as `u32`, and `after` and `every` as `u8`. **The first one is the `main` of the app**, so the phone has to know no name |
| `sources` | A list. Each is `fetch`, `value`, `updated`, `old`, `loading` and `error` as `u32`, then `fresh`, `keep`, `seen_updated` and `seen_loading` as `u32`, where 0 is none and n is place n - 1, and `changed` as a list of `u32` |
| `groups` | A list of lists of `u32` |
| `was` | A list of the names from before of [`saved` values](saved.md#a-new-name). Each is 0 and the number of a kind of scope, or 1 and the place of a state, both as `u32`, then the old `name`, and 0, or 1 with what makes [a value of another type](saved.md#a-new-type) from it: the `shape` of the old value as `u16`, and `func` as `u32` |
| `ints` | A list of `i64` |
| `nums` | A list of the 64 bits of each |
| `texts` | A list of texts |
| `funcs` | A list. Each has the parts below |
| `settings` | A list of non-default `(id: u16, value: u32)` pairs in strictly increasing `id` order |
| Sections | Any number of them, each as `tag` as `u8`, its length in bytes as `u32`, and that. Tag 1 are the functions for [callers from outside](embed.md), as a list by name: `name`, `start` as `u32`, `inputs` as a list of `(name, shape: u16)`, `result` as 0 or 1 + `u16`, and `error` as 0 or 1 + `u16`. **A tag from 128 on says something that the module also runs without**, so whoever doesn't know it skips it. Any other one that isn't known is refused |

[Limits](settings.md) have permanent numbers in `drip-code/src/settings.rs` (`memory` 0 through `display limit` 12). The reader checks bounds and relationships.
Values belong to the release and never enter the short name of a build.

| Case of a shape | Bytes |
|---|---|
| `Plain` 0 | The name |
| `List` 1, `Maybe` 3 | `u16` |
| `Map` 2 | Two `u16` |
| `Record` 4 | The name, and `fields` as a list. Each is its `name`, `shape` as `u16`, and `default` as 0 or as 1 and a `u32` |
| `Enum` 5 | The name, `error` as `u8`, and `cases` as a list. Each is its `name`, and `values` as a list. Each of those is its `shape` as `u16`, and `slots` as a list of `u8` |

| Part of a function | Bytes |
|---|---|
| `inputs` | `u8` |
| `pauses`, `sets`, `inside` | `u8` each |
| `lent` | A list of `u8`, one for each input: whether it may be lent |
| `results` | A list of `u16`, at most 8 |
| `regs` | A list of `u16` |
| `code` | A list of 8 bytes each: the number of `op`, then `a` `b` `c`, and `k` as `i32` |

A text, such as a name, is a list of UTF-8 bytes. What is yes or no is 1 or 0. What isn't a section after the module, or extra bytes inside of one, is refused, never a crash.

**Addresses of an effect.** What a file says with `needs Http("a.com")` is in the name of the effects that it asks for:
`http.Http.get a.com *.b.com`, in order and with spaces between them. Its first input is then the address, and
[`needs::allow`](../crates/drip-code/src/needs.rs) compares the two before a plugin hears of the call. It's in the name because
each file has its own addresses, and so neither the check, the interpreter nor the model has to know about it.

**An effect with a block**, such as `Camera.open() { camera => .. }`, has `{}` after its name, before any addresses: `camera.Camera.open {}`.
Its results end with an `Int`, which the engine fills in: the number of the call. When the block is over the module tells `close` with that
number, and [the engine cancels the call](events.md#what-is-open).

**An effect of a plugin that is only told**, such as `Track.event(name)`, has `tell ` before its name: `tell track.Track.event`. When a plugin
does its work in Drip, that is `answer ` and the path of the function, `answer own_track.Track.event`, which is the name of a start. The interpreter
gives the engine [copies](../crates/drip-code/src/views.rs) of the inputs of both, where the call is. A call that is waited for and answered in Drip
is only a `Call`, and in no table.

**A function that is a value** has the type `Func(t)`, and `values[t]` lists every function that such a value can be. So the check looks at each of them once:
its inputs are what it takes along and then those of the type, and its results are those of the type. Two entries that have cases never have the same
name, because the interpreter takes those that look the same for one, also from two versions.

What gives a state its first value, a field its default or a list its order may neither pause nor set a state. The compiler refuses a script that tries it.
The check makes sure of it for each `Call`, but not for a `CallF`. There the interpreter looks at the function that is called, and in a
damaged module the call is `Bug::NoRecord`. The app goes on and reports it like any other bug: the state starts at zero, or the scope doesn't open.

A module has no version for an effect. What the effect looks like is its version, and that is in the
[list of the release](release.md#the-list), which the phone compares with what the app build has.

**Exports.** Paths are nonempty and strictly increasing. Each names a start outside scopes that never runs
by itself and has no direct results. Its named inputs are unique and fill the start's input registers in order.
The slots of a built-in primitive must match its name. A new type uses its underlying slot.

The start waits for `worker.gave` with no reply values. Its inputs are the result slots, preceded for a fallible
function by a failure flag and the slots of an error enum. A start without a return instruction may omit this
effect. [The Rust loader](embed.md) also checks which other effects and instructions the module uses.

## Numbers of the instructions

| Group | Numbers |
|---|---|
| Constants | `Int` 0, `IntK` 1, `Num` 2, `Bool` 3, `Text` 4, |
| Registers | `Move` 5, `Take` 6, `Lend` 7, |
| Whole numbers | `AddI` 8, `SubI` 9, `MulI` 10, `DivI` 11, `RemI` 12, `AddIK` 13, `MulIK` 14, `RemIK` 15, |
| Decimals | `AddN` 16, `SubN` 17, `MulN` 18, `DivN` 19, `RemN` 20, `ToNum` 21, `Floor` 22, `ScaleN` 23, `MulAddN` 24, |
| Comparing | `EqI` 25, `LtI` 26, `LeI` 27, `EqN` 28, `LtN` 29, `LeN` 30, `EqT` 31, `LtT` 32, `EqR` 33, `Not` 34, |
| Going on elsewhere | `Jump` 35, `Back` 36, `JumpIf` 37, `JumpNot` 38, `JumpLtI` 39, `JumpLeI` 40, `JumpLtIK` 41, `Loop` 42, |
| nil | `Some` 43, `Nil` 44, `JumpNil` 45, |
| Functions | `Call` 46, `Ret` 47, `Stop` 48, |
| Records | `New` 49, `NoRow` 50, `GetF` 51, `SetF` 52, |
| Lists | `NewL` 53, `LenL` 54, `GetL` 55, `TryL` 56, `GetLF` 57, `Each` 58, `SumF` 59, `SetL` 60, `Push` 61, `Insert` 62, `Append` 63, `RemoveL` 64, `SortL` 65, |
| Maps | `NewM` 66, `LenM` 67, `TryM` 68, `SetM` 69, `RemoveM` 70, `KeyM` 71, |
| Text | `Join` 72, `JoinL` 73, `LenT` 74, `IntT` 75, `NumT` 76, `FindT` 77, `CutT` 78, `SplitT` 79, `CharT` 80, `CodesT` 81, `ReadN` 82, |
| Scopes and states | `GetS` 83, `SetS` 84, `KeyS` 85, `Outer` 86, `Current` 87, `Open` 88, `Close` 89, |
| Asking the engine | `Ask` 90, `Single` 91, `Together` 92, `Undo` 93, `Quit` 94, `Forget` 95, |
| Functions that are values | `NewF` 96, `CallF` 97, |
| Adding to what others can see | `AddF` 98, `AddS` 99, |
| Registers from 256 on | `MoveW` 100, `TakeW` 101, `LendW` 102, |
| Telling the engine | `Tell` 103, |
| Reading the phone | `Now` 104, |

## Rules of the check

[drip-code](../crates/drip-code/src/lib.rs) has them all: the tables, the types, the states of registers, what a call does to them,
and what a function may do.
A module is refused when one is broken, also in a function that nobody calls. States follow all ways through a function until
nothing changes. The order in which that happens doesn't matter: each register at each place either keeps one state or
becomes `Unset`, and then stays so.

## Comparing

`model/compare` does this with random modules, and then with random apps.

A stream holds any number of modules, each with its length in bytes before it as `u32`. For each, function 0 runs without
inputs, with 10,000 steps and at most 200 calls inside each other. Function 0 is the first of the 200. A call uses its
step before it looks at the depth. There is no limit on copied items here. A module without functions, or
whose function 0 has inputs, counts as `refused`. Each module gives one line:

| Line | When |
|---|---|
| `refused` | The bytes or the check |
| `asks` | The check takes it, and some function has an instruction from 83 to 95, `AddS` or `Tell`. It isn't run, because only an engine can do that. This comes before the look at function 0 |
| `bug Overflow`, `bug Stop 3` | A bug, by its name in `Bug` |
| `none` | It ended without results |
| `12 true` | The results, with a space between them |

| Value | Written as |
|---|---|
| Int, Bool | `-12`, `true` |
| Num | `0x` and its 64 bits as 16 hex digits, or `nan` for each kind of not-a-number |
| Text | `"` and its UTF-8 bytes as hex, then `"` |
| List | `[1 2 3]` |
| Map | `{"61":1 "62":2}` in its order |
| Record | `(1 2)`, its fields. Inside 4 other records, `(..)` |
| Function | `#1`, the number of its case. `#1(2 3)` with what it took along, or `#1(..)` inside 4 others, and `#` when there is none |
| Nothing | `nil` |

**Apps.** [apps.rs](../crates/drip-fuzz/examples/apps.rs) runs random apps with a small engine and writes down each call to
[`Interpreter`](../crates/drip-code/src/border.rs). The model does the same calls, so it has no engine whose mistakes could hide one.
Each app has its length in bytes before it. A call is its number, then `u32`s:

| Call | Then |
|---|---|
| `load` 0 | Version, length, the module |
| `unload` 1, `close` 4, `free` 11 | The version, scope or task |
| `open` 2 | Scope, answers of `current` |
| `fill` 3 | Answers of `current` |
| `set` 5 | Which change goes back, counted from the first one of the app |
| `forget` 6 | Scope, the function with the first values |
| `begin` 7 | Task, version, place of the start, scope, inputs |
| `begin_single` 8 | Task, caller |
| `begin_part` 9 | Task, caller, place |
| `run` 10 | Task, the steps of its event before, answers of `current`, the steps after |
| `answer` 12 | Task, results |
| `opened` 13 | Task, scope |
| `pass` 14 | Run, caller |
| `join` 15 | Caller, the number of parts, each part or 0 |

Answers of `current` are their number, then for each the scope around, the kind, and the scope or 0. Values are their number, then each with
its case in `Value` as a byte before it. Both sides print the same lines: what the call gave, and after each run how it ended, how many
changes there were so far, and all states. What a run or a first value tells comes before that, a line for each: `tells`, the name of the
effect or start, and its inputs, such as `3=true`, by their numbers. That is `held` for one that the engine can only keep, as for all that a start
gets, and `start` with its name for a start. After `forget` stands the key. The steps of an event also count what was copied, which the
model doesn't know, so it only looks whether they can be right. An app that needs too much memory is left out.
