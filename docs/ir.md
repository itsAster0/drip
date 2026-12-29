# From the tree to a module

How `drip-compiler` makes a module from an app without mistakes. What a module is stands in
[drip-code](../crates/drip-code/src/lib.rs), and what the tree promises in [typed.rs](../crates/drip-compiler/src/typed.rs).

| Step | Where | What it does |
|---|---|---|
| Take apart | `src/core_tree/` | Makes the core tree, without shorthand |
| Lower | `src/lower/` | Makes a draft of small steps in blocks. Settles the order of things, the slots of each type and errors |
| Set once | `src/ssa/from.rs` | Makes the IR from the draft: there each value is made in one place |
| Build in | `src/ssa/inline.rs` | Puts small functions in the place of their calls, also the ones that are values |
| Simplify | `src/ssa/simplify.rs`, `src/ssa/known.rs`, `src/ssa/twice.rs` | Leaves out what is known already and what nobody reads |
| Emit | `src/emit/` | Puts the blocks in order, chooses instructions and gives each value a register |
| Build | `src/build.rs` | Finds what is used, puts it into one module and lets `drip_code::check` look at it |
| Show | `src/show.rs` | Writes a value of the module as Drip again, for `drip run` and `drip test`. Hides what is private |

## The core tree

What comes after it knows only the core tree, so new shorthand in the language changes nothing there.

- There is one kind of choice, an `If` with a test and two blocks. `if let`, `??`, what comes after an `else`, `while`, `&&` and `||` are
  that. A `Match` stays, because it reads the case once for all of its arms.
- A test asks for a `bool`, for a value in a `T?`, for the case of an `enum`, for how a `T!` went, or for what the app build has. `Not`,
  `And` and `Or` join them. The names that a test gives are there only in the block where it's true, and the one of an error where it isn't.
- A block with `leaves` never gets to its end. The one after an `else` is one, so no value has to be made there.
- A `duration` and a colour are numbers by now. A value that only changes its type is an `As`.
- A `check` keeps its test whole, because its report shows both sides.
- Names that the source doesn't have come after its own, so the numbers of those stay the same.
- Each function's tree is made once, when somebody asks for it. `drip check`, `drip test` and `drip build` use the same one.

## The IR

Lowering makes a draft (`src/ir.rs`), where a slot is set as often as the source sets it. From that comes the IR (`src/ssa/`), and
everything after it works on that.

- **A value is made in one place and never changes.** So whoever reads one finds out what it is by looking at the step that made it. What is
  in the source, such as a number, is a value without a step.
- A block says which values it takes, as a function does, and whoever goes there gives them. That is where two ways through an `if` or the
  rounds of a loop meet.
- A block has steps and one end. The end can give the first values itself: the item of a loop over a list and its place, or what is in a `T?`.
- A step that changes a list takes the old one and makes a new one. Whether that happens in the same place is settled only when they get
  registers.
- Values, steps and blocks lie in flat lists, and a number of 32 bits names each.
- `ssa::check` looks whether a function keeps these rules. In tests it runs after each improvement.
- Each step has its place in the source. The place of an instruction is kept beside the module, not in it.

## How values are kept

| Type | Slots |
|---|---|
| `nil` | None |
| `T?` of a text, list, map or record | One, an `Opt` |
| Any other `T?` | A `Bool` that says if it's there, then those of `T` |
| `enum` | Which case, the text from `fail(err, "why")` if it can be an error, then the values. Cases share slots |
| `T!` | Whether it failed, then the error, then the value |
| A function | One, a `Func`: which one it is, and what it takes along |

- An `enum` that holds itself, is nested deeply or takes more than 7 slots is kept in a record. So a `T?` of one has 8 at most.
- A list and a map hold one slot. A value with several goes into a record there. Nobody can see it. So `[text?]` holds an `Opt` for each
  item, and `[int?]` a record.
- No type is a `T??`. Where a `T` that is an `int?` goes into a `T?`, that is an `int?`.
- A function gives up to 8 slots as its results. One with more gives them in a record too.
- A function for any type is made once for each type that it's used with.
- The functions of one type that the app makes a value of are the cases of that type, in one table of the module. `NewF` makes a value and
  `CallF` calls one, so nothing asks for the number of a case. What a case takes along is a record of its own, and one that takes nothing
  needs no memory.
- An input of the type is lent when every case only reads it.

## Small functions

A call is the slowest thing in a script, so a call of a small function is replaced by what the function does.

- Small is a function with at most 16 instructions or so, after others were built into it, and at most 16 inputs. One function
  takes in at most 800 instructions.
- A function that calls itself, directly or through others, is never built in. So each loop still has a `Back`, a `Loop` or a
  `Call`, and a script that never ends still runs out of steps.
- What the small function takes is the value of the caller itself, and what it gives is taken by the block that goes on.
- Each step keeps its own place and the call that it came from. So a bug shows the line in the small function, and the lines of
  its callers.
- A function that nothing calls any more isn't in the module, unless it was asked for.

`all.count(e => !e.paid)` calls `count`, and that calls a value for each row. This was 9 of the 14 instructions for a row.

- **A call of an input that is a function waits** when small functions are built into `count`. Whoever calls `count` makes the value, so there it's
  known which function it is, and the call goes to that one. Then it can be built in too.
- A function that calls such an input may have 40 instructions when the value is made at its caller. `max` has 25.
- One that an `if` picks is still looked up.

## What is known already

These take turns until nothing changes any more.

- **Fold.** A sum of two numbers from the source is a number. So is a comparison of them, and the field of a record that was made right here and
  that nobody else can see. A step that can be a bug stays, unless its numbers show that it isn't one.
- **A test whose answer is known** becomes a jump: one of `true`, of a `T?` that was just made, or of something that a block before it asked too.
- **A test whose answer is known on some of the ways to it.** A small function that can fail gives whether it did, and the code around
  it asks just that. Once it's built in, each way with a known answer goes right on to where the test leads. A block there takes the
  values that are read after the test (`src/ssa/known.rs`).
- **Nothing twice.** A step that does the same as one before it with the same values gives way to that one, when each way to it goes past the
  first (`src/ssa/twice.rs`). Reading a field or a state isn't such a step, because it can be another one by then.
- A value that a block takes goes away when it's the same on every way.
- What nobody reads goes away, when it does nothing else. A value that only goes around in a loop is read by nobody.
- Other steps are never left out. So a bug stays where it was.

## State and effects

[events.md](events.md) says which instruction each thing becomes, and `tests/events.txt` shows a module for most of them.

- `src/lower/state.rs` makes the tables: scopes, states, effects, starts and groups. Only what the code uses gets into the module.
- What isn't written in the source is a hidden state or a function too: the last value of a `for` or an `on change`, one part of a
  `together`, and in a test the answers and the counts. Its name says what it stands for, so a new version finds it again.
- What a function gets from outside, such as the scope that it's `in`, comes before its inputs.
- `src/build.rs` works out for each function whether it may pause or change state, also through its calls. A first value may do neither.
  When it shares a function with something that does, it gets a copy of its own.
- First values stand in the order in which they read each other. The check refuses a circle.
- `drip run` and `drip test` run a start that asks for one more effect at the end, `gave`, with its results. So nothing else has to
  know how to read them.
- In a test, `wait` and answered effects are pauses, but the time is made up. So a test finds what goes wrong while something else runs,
  and gives the same each time.
- `Now` reads the clock or a random number, and is no pause. Two of them never become one, and none is left out. So the numbers of a seed stay the same.
- The pause of an answered effect is an effect of its own, `answered Http.get`, with the time and then the inputs. So the command sees all that a test was
  asked for, and the engine knows nothing of it. Private inputs don't go along, and neither do the records that a function of the app gets,
  because they may hold half of the app.

## Lists that nobody shares

Changing a list that is marked as shared copies it, so the mark is only set where it has to be.

- A second name for a list is the same value, as long as neither changes.
- An input is lent when the function only reads it. It isn't when its last use copies it, gives it back or gives it to a function
  that wants its own. `emit::lent` works this out for all functions together, because one depends on the ones that it calls.
- What isn't needed again is moved with `Take`. What is needed again goes to a lent input with `Lend`, and anywhere else with `Move`,
  which shares it.
- Only the inputs of a call are lent. So each register has the same state on every way.

## Registers

- First, values share a slot (`src/emit/slots.rs`): what a block takes with what is given to it, and a changed list with the old one. That
  works when no two of them are needed at once, or when they are the same value then. Otherwise there is a copy.
- Then each slot gets a register for the times in which it's needed (`src/emit/registers.rs`). A register has one type.
- A call takes all registers from its row on. What is needed after it gets one before the row, and what is made only for the
  row is made right in its place.
- A row leaves room before it when its result is for a place in another row. So `f(g(x), h(y))` moves nothing.
- **An instruction names one of 256 registers.** When a function needs more at once, the values that are needed for long and read rarely go
  to registers after those (`src/emit/far.rs`). A `MoveW` brings one near right before an instruction that reads it. A list comes
  with a `LendW`, so it isn't shared by that. Only functions that need it have any of this, and one with more than 4,096 is an error.

## Rules that later steps have to keep

- From left to right, each input once. When a later input can set a `var`, the earlier value is copied first.
- A bug is a part of what a program does. Only steps that can't be one are left out when nobody reads them.
- Every value is made on each way to where it's read. Both checks refuse anything else.
- The end of a loop over a list comes after its start, because `Each` only goes back. One that never gets there twice isn't a loop.
- In `if n < 2 { return n }` the `return` goes behind what follows. Then the number is a part of the comparison, and the
  interpreter does both in one step.
- One `SumF` replaces a loop only when the sum starts at zero. Otherwise it could be too large at another item.
- What can't run yet is an error with the code E100 at the place that needs it. `drip run` and `drip test` show it when
  something runs that uses it, `drip check` for everything in the files that it got, and `drip build` for what it had to
  leave out. What only a test can do is fine in a helper that only tests use.
- Which functions a function needs is read from its steps, only by `Tables::needs`. Nothing keeps a list next to them.

## Built-in functions

They stand in `src/language.drip`. Most are written in Drip there. The ones with an empty body are in `built_in` in
`src/lower/calls.rs`, or can't run yet.

`sort` is a loop over `in_order(values)`, which is a `SortL`: the places of the values from the first to the last.

## Tests

- `tests/programs.drip`: programs with what they give.
- `tests/events.drip`: tests that use state, scopes and effects. `tests/events.txt`: the modules of small programs with these.
- `tests/random.rs`: random programs, compared with a second way to work them out. Each runs with all improvements, with none and with each one
  alone. One of these is having all near registers. Without it there are 24, so random programs need far ones too. After a change to one of them, run the 200,000 programs that are left out otherwise. They take about an hour.
- `tests/damage.rs`: damaged source never stops the build and never makes a module that is refused.
- `tests/speed.rs`: the time for 1,000 lines.
