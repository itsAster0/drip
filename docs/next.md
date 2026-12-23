# The next instructions

Why version 2 of [the module](module.md) is as it is. The instructions, the check and the bytes are built, and their exact
rules are in [drip-code](../crates/drip-code/src/lib.rs), which wins over this page. When the interpreter, the compiler and
the model follow them, this page goes.

The numbers come from measuring the interpreter. Calls took 2,185 µs in its last run and one field of 10,000 records 36 µs.

## First: calls and who owns a list

These four depend on each other, so they come together.

### Only what is set can be read

Registers no longer start as zero. At each instruction the check knows one of these for every register:

| State | What is allowed |
|---|---|
| Not set | Nothing but setting it |
| Lent from register s | Reading it, storing it with the mark, and lending it on |
| Lent input | The same |
| Owned | Everything |

- Where two ways through the code meet with different states, the register is not set after that. This also holds for owned
  and lent input: if they gave lent input, the order in which the check goes through the code could decide what it accepts. To
  have such a register after an `if`, the compiler uses `Move` on the way with the input, so both ways own it.
- Only a list, a map or an `Opt` of one can be lent. Everything else that is set is owned.
- `TryL`, `TryM` and `JumpNil` set a only when they don't jump, and `Each` only when it does.
- The check goes through a function until nothing changes any more. A loop needs that, because what its end leaves also
  counts at its start.
- `Checked::states` tells the states at an instruction. Cleanup starts from the registers that are set there, so nothing has
  to be zero for it. The interpreter asks only when it cleans up, and keeps the answer. It starts from lent ones too: an
  owned list can go into a lent input, and then nobody else holds it.
- **How long the check takes:** about 40 ns for each instruction in normal code, also with 1,000,000 of them. The worst case is
  257 times through the code. A function of 21,000 instructions made for that took 1.9 s on a cloud machine.
- `NewL`, `NewM`, `Nil` and the constants stay. A record that is zero needs an instruction of its own: `NoRow a`.

### Frames lie on each other

`Call a, k`: the results come to a, a + 1, .., and the inputs are in a + r, a + r + 1, .. Here r is the number of results, but
at least 1.

- **Inputs come after all results**, because a register has one type for the whole function. With inputs from a + 1, a function
  that takes an Int and gives a Text and a Bool could never be called.
- The new function's registers start at a + r of the caller, so no input is copied.
- During the call, the r registers before them are free, and the way back is there. Cleanup leaves out a and all after it in a
  function that waits for a call, and also what was lent from one of those: the called function may have changed it.
  `Checked::waiting` gives the rest.
- After the call, a and all after it are not set, except the results.
- `Func::result` becomes `results`, a list of types, at most 8. `Ret a` gives back a, a + 1, .. A `T!`, an `int?` and an
  `enum` with values no longer make a record.
- `RetNone` goes. It's a `Ret` with no results.

### Lending and taking

| Instruction | |
|---|---|
| `Move a, b` | As now. Both own it, and it's marked as shared |
| `Take a, b` | a = b, without the mark. After it, b is not set. b isn't a |
| `Lend a, b` | a = b, without the mark. a is lent from b, or from what b is lent from, which isn't a |

- `Func::lent` says which inputs are only read. The caller may lend those. Every other input has to be owned, and the function
  may change it and give it back.
- Changing a list or map, taking it and giving it back need it to be owned.
- When register s is set, changed or taken, all that is lent from it is not set any more. So nobody sees a change through a lent
  register.
- What goes into a lent input of `Call a` is owned, an input itself, or lent from a register before a. Otherwise the function
  could get the same list twice, and change one of them.
- `Append a, b` needs b to be another list than a, and not lent from a. Otherwise it would read a list while changing it.
- The compiler lends what a function only reads, takes what isn't needed again, and moves the rest.

This way `push` in a function, or after a call that only read the list, copies nothing.

### Where a bug was

`Vm::run` gives a bug with its function and instruction, and those of the callers. The compiler already knows the line of each.

**Done when** calls take at most 2,050 µs where they took 2,185, a `push` after a call that only read the list copies nothing, and
a bug shows its line.

## Second: lists

| Instruction | | What it gives |
|---|---|---|
| `GetLF a, b, c, k` | a = field k of b[c], with the bugs of `GetL` | One field: 36 to about 29 µs |
| `Each a, b, c, k` | c = c + 1. If b has an item c, a = that item, then at k. Goes back and always uses a step | One instruction less for each item |
| `SumF a, b, k` | a = the sum of field k over the records in b | One field: 36 to about 2 µs for `Int`, and more for `Num`, where each step waits for the last one |
| `Insert a, b, c` | Puts c before a[b]. b may be the length | No loop that copies |
| `Append a, b` | Puts all items of b at the end of a | The same |
| `JoinL a, b, c` | a = the texts in b, with c between them | The same |

- **`SumF` gives the same as adding one by one**, as the [spec](spec.md) wants for work on whole columns. So a loop that adds up can
  use it too. For `Int` the interpreter can add in any order while no sum can be too large, and only then go one by one.
- `SumF`, `Append` and `JoinL` use a step for each 64 items of b, and `Insert`, `RemoveL` and
  `RemoveM` for each 64 of a. Fewer than 64 use none. Steps
  come before any other bug.
- **Copying is limited too.** The interpreter counts the items that a change copies, up to a limit that is `Bug::Time`. The model
  doesn't know about copies, so the two are compared without this limit.

## Third: text and numbers

- `NumT a, b`: a `Num` as text. The fewest digits that read back as the same number, never with an exponent. Also `NaN`,
  `inf` and `-inf`.
- `LtT a, b, c`: b comes before c, by its Unicode characters. The order of a language is for a plugin.
- `SplitT a, b, c`: a = the list of texts that c separates in b. One instruction, because a loop would count the characters from
  the start each time. An empty c gives each character.
- `FindT a, b, c`: a = the place of c in b, or -1. `CutT a, b, c`: a = the characters of b from place c up to place c + 1, which
  are two registers. Places outside b are `Bug::Range`.
- `SplitT`, `FindT` and `CutT` use a step for each 512 bytes of b, and `LtT` for each 512 of the shorter text.
- `RemN a, b, c`: `%` for `Num`, with the sign of c. With c = 0 it isn't a number, and no bug.

## Not now

- **Changing a list inside a record or a list in place.** It needs `TakeF` and marks that are set when reading instead of
  storing. `undo` keeps old values, so this comes with [state](plan.md#6-state-and-events).
- **Records and lists that never change, kept in the module.** They can be state that is set once, so this waits for state.
- **Calling a function by its number.** Asking which one it is works. First measure what it costs.
- **Small functions built into their caller.** This saves a whole call, more than any instruction can. It's the compiler's
  work and changes nothing here.

## Who does what

1. `drip-code` with the new check, and `docs/module.md`. This is done
2. At the same time, the interpreter, the compiler and the model with its proof. Each has its own crate or folder
3. All of them joined, with the random programs, the damaged modules and the comparison
