# The next instructions

The contract that comes after version 1 of [the module](module.md). Nothing has shipped, so version 1 goes away. When this is
built, its rules move to [drip-code](../crates/drip-code/src/lib.rs) and this page goes too.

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

- Where two ways through the code meet with different states, the register is not set after that. Only owned and lent input
  give lent input.
- Only a list, a map or an `Opt` of one can be lent. Everything else that is set is owned.
- `TryL`, `TryM` and `JumpNil` set a only when they don't jump, and `Each` only when it does.
- The check goes through a function until nothing changes any more. A loop needs that, because what its end leaves also
  counts at its start.
- `Checked` can tell the states at an instruction. Cleanup starts from the registers that are set there, so nothing has to
  be zero for it. The interpreter asks only when it cleans up, and keeps the answer.
- `NewL`, `NewM`, `Nil` and the constants stay. A record that is zero needs an instruction of its own: `NoRow a`.

### Frames lie on each other

`Call a, k`: the inputs are in a + 1, a + 2, .., and the results come to a, a + 1, ..

- The new function's registers start at a + 1 of the caller, so no input is copied.
- During the call, a holds the way back. Cleanup leaves out a and all after it in a function that waits for a call.
- After the call, a and all after it are not set, except the results.
- `Func::result` becomes `results`, a list of types, at most 8. `Ret a` gives back a, a + 1, .. A `T!`, an `int?` and an
  `enum` with values no longer make a record.
- `RetNone` goes. It's a `Ret` with no results.

### Lending and taking

| Instruction | |
|---|---|
| `Move a, b` | As now. Both own it, and it's marked as shared |
| `Take a, b` | a = b, without the mark. After it, b is not set. b isn't a |
| `Lend a, b` | a = b, without the mark. a is lent from b, or from what b is lent from |

- `Func::lent` says which inputs are only read. The caller may lend those. Every other input has to be owned, and the function
  may change it and give it back.
- Changing a list or map, taking it and giving it back need it to be owned.
- When register s is set, changed or taken, all that is lent from it is not set any more. So nobody sees a change through a lent
  register.
- What goes into `Call a` as lent is an input itself, or lent from a register before a. Otherwise the function could get
  the same list twice, and change one of them.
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
| `Each a, b, c, k` | c = c + 1. If b has an item c, a = that item, then at k. Goes back and uses a step | One instruction less for each item |
| `SumF a, b, k` | a = the sum of field k over the records in b | One field: 36 to about 2 µs |
| `Insert a, b, c` | Puts c before a[b]. b may be the length | No loop that copies |
| `Append a, b` | Puts all items of b at the end of a | The same |
| `JoinL a, b, c` | a = the texts in b, with c between them | The same |

- **`SumF` of `Int`** is `Bug::Overflow` only when the whole sum is too large, whatever the order.
- **`SumF` of `Num`** adds item n to lane n % 4, then lanes 0 and 1, 2 and 3, and those two. A loop can give another last digit.
  So the compiler uses it for `sum` in the library, and never in place of a loop.
- `SumF`, `Append`, `Insert` and `JoinL` use one step more for each 64 items.
- **Copying is limited too.** The interpreter counts the items that a change copies, up to a limit that is `Bug::Time`. The model
  doesn't know about copies, so the two are compared without this limit.

## Third: text and numbers

- `NumT a, b`: a `Num` as text. The shortest one that reads back as the same number.
- `LtT a, b, c`: b comes before c, by its Unicode characters. The order of a language is for a plugin.
- `SplitT a, b, c`: a = the list of texts that c separates in b. One instruction, because a loop would count the characters from
  the start each time.
- `FindT a, b, c`: a = the place of c in b, or -1. `CutT a, b, c`: a = the characters of b from place c up to place c + 1, which
  are two registers.
- These use one step more for each 512 bytes they read.
- `RemN a, b, c`: `%` for `Num`, with the sign of c.

## Not now

- **Changing a list inside a record or a list in place.** It needs `TakeF` and marks that are set when reading instead of
  storing. `undo` keeps old values, so this comes with [state](plan.md#6-state-and-events).
- **Records and lists that never change, kept in the module.** They can be state that is set once, so this waits for state.
- **Calling a function by its number.** Asking which one it is works. First measure what it costs.
- **Small functions built into their caller.** This saves a whole call, more than any instruction can. It's the compiler's
  work and changes nothing here.

## Who does what

1. `drip-code` with the new check, and `docs/module.md`
2. At the same time, the interpreter, the compiler and the model with its proof. Each has its own crate or folder
3. All of them joined, with the random programs, the damaged modules and the comparison
