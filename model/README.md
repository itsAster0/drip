# The model

What [drip-code](../crates/drip-code/src/lib.rs) says, in Lean, without any other package. `./check` builds it, runs the
modules made by hand, and fails if a proof has a gap. It needs [elan](https://github.com/leanprover/elan).

`drip-model` reads the stream in [docs/module.md](../docs/module.md) from standard input and prints one line for each
module. Besides the lines there, it could print `wrong type` or `no end`. Either would be a mistake in the model.

| File | Holds |
|---|---|
| [Code](Drip/Code.lean) | Types, instructions, modules |
| [Read](Drip/Read.lean) | A module from its bytes |
| [States](Drip/States.lean) | What is known of a register: set, lent, owned |
| [Check](Drip/Check.lean) | What is refused |
| [Num](Drip/Num.lean) and [Text](Drip/Text.lean) | The rest of two decimals, a decimal as text, and work on text |
| [Run](Drip/Run.lean) | The interpreter |
| [Show](Drip/Show.lean) | The line for a module |
| [Proof](Drip/Proof.lean) | The proof |
| [Share](Drip/Share.lean) | Who owns a list: a second interpreter with memory and marks, and the proof that nobody sees a change in place |
| [Live](Drip/Live.lean) and [Live/](Drip/Live) | The engine while requests run and code changes, in [docs/live.md](../docs/live.md) |

`./compare-live` runs the same apps in the Rust engine and in `drip-live`: all 20,160 orders, and 100,000 random apps that
`drip-live run` reads from standard input.

## Proved, for every instruction

- One step from a good state gives a good state or a good end (`step_good`). In a good state each register that the check says
  is set, and each field, item and key, holds a value of its type (`set_holds`).
- So a module that passes the check never ends in `wrong` (`never_wrong`): it never reads a register that holds nothing, or a
  value of another type. The results are as many as the function promised, and of those types (`results_good`).

## Proved about who owns a list

For `Move`, `Take`, `Lend`, `Call`, `Ret`, `Push`, `SetL`, `GetL`, `NewL`, `Int`, `AddIK`, `Jump`, `Back`, `JumpLtI` and
`Stop`, with lists of numbers and of lists, and the states that the real check works out:

- Changing an owned list in place when it has no mark gives the same as when lists are plain values, at every step
  (`unseen`). So nothing that can still be read changes.
- A list without the mark has at most one owner, in all functions that run or wait, and is never inside another list
  (`one_owner`).
- What is in a list always has the mark already. So `GetL` and copying a list never have to set one (`share_same`).

At the end of the file, one small module for each of five rules shows what goes wrong without it.

## Not proved

- That each run ends. The steps make sure of it, but there is no theorem.
- That reading the bytes, or writing the line, follows `docs/module.md`.
- Who owns a list for the other instructions, such as `Append`, `Each` and `Some`, and for maps and records.
- Anything about the limit on memory or on copied items, or cleanup, and that frames can lie on each other.
- That the Rust check and interpreter do the same. Random modules test that.
