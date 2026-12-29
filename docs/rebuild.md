# The rebuild

Weak parts of Drip are made anew here, before anybody depends on them. What is strong stays: the layout, the Android
renderer, the test runner that always gives the same result, and every test. After each step everything builds and all tests
pass.

| Step | What | State |
|---|---|---|
| 1 | One graph of calls | done |
| 2 | A small core tree | done |
| 3 | The language, cleaned once | done |
| 4 | Values that are set once, and no limit of registers | done |
| 5 | How the compiler talks to the engine | done |
| 6 | Hot code | done |

Steps 4 and 5 change the module. They come out as one break, with one new base APK.

## 1. One graph of calls

Which functions a function needs is read from its finished steps, in one place: `Tables::needs`. Before, a list was kept next
to them while they were made, and it missed some. Then the compiler stopped with a panic.

- [x] A test that can't run doesn't change what another test needs
- [x] `drip check` shows mistakes before warnings, so that many warnings don't hide one
- [x] What can't run yet is a mistake, also in `drip check`
- [x] `drip build` says what it left out, and fails
- [x] A helper of a test may move the clock

Mate had 6 places that `drip check` wrongly said can't run. They are gone, and its module has the same size and the same
counts as before.

## 2. A small core tree

Between the tree with types and the steps comes a smaller tree. Shorthand is taken apart on the way there, so new syntax
changes nothing behind it. `drip check`, `drip test` and `drip build` all go through it, so they find the same mistakes.

- [x] [The core tree](ir.md#the-core-tree), and one way into it
- [x] Lowering reads only the core tree
- [x] The three commands give the same mistakes for the same source, with a test that compares them

Loops and tests take the same number of instructions as before. Mate's module is 0.3 % larger, because a view now keeps the answer
of `a ?? b` with a long search in it, as it already did for an `if let`.

## 3. The language, cleaned once

`drip fix` changes what a machine can change. All changes, each with an example: [What changed in the language](changes.md).

- [x] Faults that nobody sees: a write that is lost around `Clock.now()`, sums with the number of a theme colour, and looks
      that a part ignores
- [x] Limits that need a workaround: functions that set state as values, `key` for a view, `else nil`, `[T?]`, numbers as text
      in a `worker fn`
- [x] One vocabulary for the two directions, and one meaning for a drag
- [x] The examples, the guide and the spec

## 4. Values that are set once

The steps in blocks (`ir.md`) set a slot more than once, so each improvement has to look first who else sets it. In the new
form each value is made once, and a block says which values it takes, as a function does. Then the improvements are short
and can be used in any order.

- [x] The form, in flat lists with small numbers as names instead of a tree of boxes, and a check of it that runs after each
      improvement in tests
- [x] The improvements, each with the tests that it has now
- [x] Registers, with places in the frame for what doesn't fit. The limit of 256 for a function is gone
- [x] The interpreter and the check know these places
- [x] The model with its proof knows them

## 5. How the compiler talks to the engine

- [x] Fixed numbers and types instead of long rows of inputs, and no text that is taken apart again while drawing. Tracks, shaders and
      rows that stay are lists of numbers, and the names of events are told once for each version
- [x] The engine says itself [what it can do](shapes.md)
- [x] A part of a module that an engine doesn't know and doesn't need is skipped
- [x] Fewer instructions in the module: 19 % fewer for Mate, because a `Tell` has all that it tells in one row and what is the same each time
      isn't put into registers first. The set of instructions stays. Joined ones, such as an `Add` with a constant, are each under 1 % of
      Mate, but without them a module would only get larger, and the interpreter joins the common pairs by itself when it loads them
- [x] `unsafe` only [where it has to be](design.md#instructions), and the compiler refuses it elsewhere. Each file says why it's safe, and has
      tests for its edges. Only the loop of the interpreter isn't a small one

## 6. Hot code

After the new instructions, because those change what is hot.

- [x] Measure first where the time goes. In Mate, searching texts, HTML, sums and layout hardly show. The start does, and so did finding the look
      of each part among hundreds
- [x] A function is only made ready at its first call, so most of an app costs a start nothing
- [x] SIMD for ARM64 and x86-64 where it wins, each in a file of its own. The plain version stays, and tests compare the two
      at every length, at places that aren't aligned, and at the edges
- [x] A drawing that changes little takes almost no new memory: what a frame needs lives in buffers that the next one uses
      again, in the engine, the interpreter and `drip-embed`
- [x] One buffer for each frame goes to Android, without a copy, and writes of saved data that come together are one write. Both were so already
- [x] What doesn't win in a measurement goes out again

A tap that changes one row asks the system for no memory. A part that comes or goes takes the room of the last one that went: typing into a
search field that changes which of 111 rows are there asks 168 times instead of 643, and takes about a tenth less time. A call from
`drip-embed` only makes the answer that it gives away.

SIMD is there for finding a text in another one, counting characters and finding the place of one. On x86-64 each takes a half to a quarter of the time
of the plain version from 100 characters on, and the same for a name. Two more were used nowhere, and went out.

## Numbers

Mate at `8535201`, on one cloud machine. They compare two versions; a phone is slower. The times
are those of both versions in turn: the best of three for the commands, of six for the module.

| | Before | After |
|---|---|---|
| Module | 3,422,761 bytes | 3,235,026 bytes |
| Packed with zstd | 746,775 bytes | 688,326 bytes |
| Packed with gzip | 969,269 bytes | 882,728 bytes |
| Functions | 8,641 | 8,250 |
| Instructions | 273,606 | 222,319 |
| Moves among them | 10.6 % | 9.7 % |
| `drip build` | 7.0 s, 416 MB | 7.2 s, 439 MB |
| `drip check` | 3.2 s | 2.9 s |
| Read and checked | 18.0 ms | 10.9 ms |
| Loaded, started and drawn | 8.8 ms | 5.5 ms |

`cargo run --release -p drip --example module -- <module>` counts what is in a module and measures the last two.
