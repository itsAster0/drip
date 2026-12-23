# The model

What [drip-code](../crates/drip-code/src/lib.rs) says, in Lean, without any other package. `./check` builds it, runs the
modules made by hand, and fails if a proof has a gap. It needs [elan](https://github.com/leanprover/elan).

`drip-model` reads the stream in [docs/module.md](../docs/module.md) from standard input and prints one line for each
module. Besides the lines there, it could print `wrong type` or `no end`. Either would be a mistake in the model.

| File | Holds |
|---|---|
| [Code](Drip/Code.lean) | Types, instructions, modules |
| [Read](Drip/Read.lean) | A module from its bytes |
| [Check](Drip/Check.lean) | What is refused |
| [Run](Drip/Run.lean) | The interpreter |
| [Show](Drip/Show.lean) | The line for a module |
| [Proof](Drip/Proof.lean) | The proof |
| [Live](Drip/Live.lean) and [Live/](Drip/Live) | The engine while requests run and code changes, in [docs/live.md](../docs/live.md) |

`./compare-live` runs the same apps in the Rust engine and in `drip-live`: all 2,160 orders, and 100,000 random apps that
`drip-live run` reads from standard input.

## Proved, for every instruction

- One step from a good state gives a good state or a good end (`step_good`). In a good state each register, field, item
  and key holds a value of its type.
- So a module that passes the check never ends in `wrong` (`never_wrong`), and a result has the type that the function
  promised (`run_good`).

## Not proved

- That each run ends. The steps make sure of it, but there is no theorem.
- That reading the bytes, or writing the line, follows `docs/module.md`.
- Anything about the shared mark on lists and maps, the limit on memory, or cleanup. The model has none of them, so it
  doesn't show why a list in an input can't be changed or given back.
- That the Rust interpreter does the same. Random modules test that.
