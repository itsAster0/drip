# From the tree to a module

How `drip-compiler` makes a module from an app without mistakes. What a module is stands in
[drip-code](../crates/drip-code/src/lib.rs), and what the tree promises in [typed.rs](../crates/drip-compiler/src/typed.rs).

| Step | Where | What it does |
|---|---|---|
| Lower | `src/lower/` | Makes the IR: small steps in blocks. Settles the order of things, the slots of each type and errors |
| Build in | `src/inline.rs` | Puts small functions in the place of their calls |
| Emit | `src/emit/` | Puts the blocks in order, chooses instructions and gives each slot a register |
| Build | `src/build.rs` | Finds what is used, puts it into one module and lets `drip_code::check` look at it |
| Show | `src/show.rs` | Writes a value of the module as Drip again, for `drip run` and `drip test`. Hides what is private |

## The IR

- A function has slots and blocks. A slot holds one value of one type of the module. There can be any number of them.
- Most slots are set once. The ones of a `var`, of a loop and of what an `if` gives are set again.
- A block has steps and one end. Only `Loop` and a `Jump` to a block marked with `again` go back.
- Each step has its place in the source. The place of an instruction is kept beside the module, not in it.

## How values are kept

| Type | Slots |
|---|---|
| `nil` | None |
| `T?` of a text, list, map or record | One, an `Opt` |
| Any other `T?` | A `Bool` that says if it's there, then those of `T` |
| `enum` | Which case, the text from `fail(err, "why")` if it can be an error, then the values. Cases share slots |
| `T!` | One: a record with "it failed", the error and the value |
| A function | One: a record with its number and what it takes along |

- An `enum` that holds itself, is nested deeply or takes more than 8 slots is kept in a record.
- A list, a map and the result of a function hold one slot. A value with several goes into a record there. Nobody can see it.
- A function for any type is made once for each type that it's used with.
- Calling a value goes through one function for each function type. It asks for the number and calls the right one. It only knows
  the functions that the app makes a value of.

## Small functions

A call is the slowest thing in a script, so a call of a small function is replaced by what the function does.

- Small is a function with at most 16 instructions or so, after others were built into it, and at most 16 inputs. One function
  takes in at most 800 instructions. When it then needs more than 256 registers, it keeps all of its calls.
- A function that calls itself, directly or through others, is never built in. So each loop still has a `Back`, a `Loop` or a
  `Call`, and a script that never ends still runs out of steps.
- An input is the slot of the caller itself, because nobody else sets a slot while the function runs. The result goes right into
  the slot of the caller where that is possible. A list, a map or an `Opt` that would need a copy keeps its call: the copy
  would be shared, and the next change would copy all of it.
- Each step keeps its own place, so a bug shows the line in the small function.
- A function that nothing calls any more isn't in the module, unless it was asked for.

## Rules that later steps have to keep

- From left to right, each input once. When a later input can set a `var`, the earlier value is copied first.
- A bug is a part of what a program does. Only steps that can't be one are left out when nobody reads them.
- A type that has no zero of its own in the code, such as a record, has a register that is never set.
- What can't run yet is an error with the code E100 at the place that needs it. It is only shown when something runs that uses it.

## Built-in functions

They stand in `src/language.drip`. Most are written in Drip there. The ones with an empty body are in `built_in` in
`src/lower/calls.rs`, or can't run yet.

## Tests

- `tests/programs.drip`: programs with what they give.
- `tests/random.rs`: random programs, compared with a second way to work them out.
- `tests/damage.rs`: damaged source never stops the build and never makes a module that is refused.
- `tests/speed.rs`: the time for 1,000 lines.
