# Where the time of a script goes

Measured for step 8 of the [plan](plan.md#8-speed), on a cloud machine with an AMD Ryzen 9 9950X. [Two phones and a tablet](#real-devices) were measured, and only with the trial app. Compare times
only within one table, because the machine isn't always equally fast.

| What | How |
|---|---|
| A test or an app of one's own | `drip profile stops.drip "a test"`: each step, line and instruction |
| [trials/speed](../trials/speed) | `cargo run --release -p drip-compiler --example scripts`: the middle one of 12 rounds, next to the same in Rust. With `code by_day` it shows the instructions of a function |

`--release` builds with all cores: `drip` takes 66 seconds instead of 322 on a machine with 8, and its scripts run about 12% slower than in the library
for phones, which [tools/android-library](../tools/android-library) builds with one core. To measure what a phone gets, set
`CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` first.

## Real devices

"Speed test" in the [trial app](../samples/trial/README.md), version 6, on 25 December 2026, none of them hot. The fast phone has a Snapdragon 8 Gen 3,
Android 17 and 120 Hz, and ran it once. The older one is a mid-range phone from 2020 with Android 11 and 60 Hz. The tablet has a
Snapdragon 695, Android 14 and 90 Hz, and its battery saver was on. These two ran it twice, one right after the other.

| Script, median of 7 | Fast phone | Tablet | Phone from 2020 |
|---|---|---|---|
| Add up 1,000,000 numbers | 10.3 ms | 13.3 ms | 20.3 and 19.3 ms |
| Call a function 250,000 times | 1.5 ms | 2.1 ms | 2.7 and 2.6 ms |
| Make 10,000 records | 2.3 ms | 3.7 ms | 4.7 and 4.7 ms |
| Sort 10,000 records by name | 1.3 ms | 2.1 ms | 3.1 and 2.7 ms |
| Search 10,000 names | 125 µs | 305 µs | 345 and 345 µs |
| 1,000 records to JSON and back | 5.9 ms | 8.9 ms | 11.1 and 11.4 ms |

| Screens | Fast phone | Tablet, first run | Tablet, second run | From 2020, first run | From 2020, second run |
|---|---|---|---|---|---|
| Opening one of nine examples, first time | 18 to 35 ms | 21 to 75 ms | 15 to 48 ms | 43 to 135 ms | 29 to 50 ms |
| The same, median of 5 more | 20 to 27 ms | 19 to 35 ms | 20 to 38 ms | 45 to 85 ms | 32 to 54 ms |
| Frames in 8 flings through 10,000 rows | 1,112 at 90 Hz | 1,096 at 90 Hz | 1,064 at 90 Hz | 731 at 60 Hz | 679 at 60 Hz |
| Late ones | 3 (0.3%) | 4 (0.4%) | 2 (0.2%) | 7 (1.0%) | 0 |
| Median and longest frame | 6.0 and 23.7 ms | 7.1 and 25.3 ms | 7.9 and 27.6 ms | 5.1 and 21.2 ms | 4.7 and 15.9 ms |

- **Scripts take about twice as long on the older phone,** and a search nearly three times. The tablet is between them.
- **Opening** counts from making the engine to the first frame. Android's own start isn't in it. The first run on the older phone was much slower than the second,
  and [this is why](#why-the-first-opening-is-slower). On the tablet only the first time of some examples was.
- **The fast phone showed 90 Hz and not 120.** Drip didn't tell Android how fast a page goes, and [now it does](screen.md#how-many-frames-in-a-second). The
  flings of this test also come from the app itself, so Android sees no finger and doesn't give more frames for one, as it does for a real one. The phone
  has to be measured again. At 120 Hz a frame has 8.3 ms, so the median fits, but there is less room.
- The interpreter in that version was still built to be small. [Since then](#the-interpreter-in-the-library-for-phones) it's built to be fast.
- A phone for the lowest price, with 2 or 3 GB of memory, hasn't been measured.

### Why the first opening is slower

A new process does much for the first time, and Android runs a new app before it has compiled it. A profile on an emulator with Android 11 and two cores shows where the time of
the very first screen goes, in ms of the processor:

| What | Before | What was done |
|---|---|---|
| Android checks some classes of Drip again, among them the renderer and the list. They named something that only a newer Android has, so it can't check or compile them ahead | 13 | They no longer name it: [Newer.kt](../android/renderer/Newer.kt). `tools/apk` stops when one does again |
| Finding and linking all other classes | about 30 | [A baseline profile](native.md#what-a-phone-compiles-at-the-install), for apps from a store |
| Code that isn't compiled, on the engine's thread alone | about 9 | The same |
| Android's line breaker, which only larger letters need | 3 to 6 | Made when a text needs it |
| The graphics chip and its programs | 23 to 27 | Nothing. Android does it once in each process, and later screens take 2 |
| Loading the library | 6 to 7 | Nothing. The engine can't begin without it |
| The time zone, and measuring the first letters | 4 and 5 | Nothing. The first screen needs both |

Fonts and layout are no cause of their own. The same nine examples before and after, on that emulator, each version in turns in a new process:

| | Before | Installed by hand | From a store |
|---|---|---|---|
| Very first screen, median of 18 starts | 226 ms | 191 ms | 201 ms |
| Of that on the processor | 74 ms | 76 ms | 58 ms |
| Of that on the main thread | 30 ms | 26 ms | 18 ms |
| The other eight, first time, median of 6 runs | 118 ms | 96 ms | 99 ms |
| Of that on the processor | 51 ms | 46 ms | 43 ms |
| All nine, opened again | 81 ms | 88 ms | 83 ms |

- **What is sure is the direction, and not each number.** One opening can take twice as long as the next there, because the emulator draws without a graphics chip. In an earlier
  round of 7 runs, the other eight took 100, 107 and 90 ms, and 65, 61 and 47 ms on the processor.
- **No phone has been measured with it yet.** Its processor is slower and its graphics chip faster than here, so code that isn't compiled should matter more there.
- **The older phone had the app installed by hand,** so its second run was probably faster because Android had compiled some of it during the first. A baseline profile
  changes nothing for such an app. In one from a store it's there from the start.
- Loading classes and measuring a text ahead, on a thread of its own, gave nothing: 131 ms instead of 127, median of 18. So it isn't built.

## Ordinary screens

All tests of both examples and of the ten [tasks](../trials/tasks/tasks.md), 23 in all:

- **The script of a tap takes at most 0.05 ms**, and layout takes 3 to 8 times as long as the script. A test with a screen runs 1,300 to 2,200 instructions.
- Half of these put a number or a text into a register for the next `Ask`, which tells a part. Each part is an `Ask`, and these take most of the time.
- So nothing that makes numbers or loops faster can be felt there.

## Long lists

[list.drip](../trials/speed/list.drip) has 10,000 rows that are searched, sorted and added up:

| 10,000 rows | Drip µs | Rust µs | Times slower |
|---|---|---|---|
| Sum of a field | 5.3 | 4.4 | 1.2 |
| Filter, then sum | 159 | 12.5 | 12.7 |
| Count | 144 | 3.4 | 43 |
| Count with two conditions | 211 | 6.0 | 35 |
| The largest | 130 | 3.6 | 36 |
| Search in two texts | 723 | 113 | 6.4 |
| Sort by a whole number | 4,665 | 112 | 42 |
| Sort by a decimal | 4,721 | 187 | 25 |
| Sort by a text | 7,951 | 1,178 | 6.8 |
| Add up by shop, in a map | 453 | 215 | 2.1 |

From the tap until the bytes for the renderer are ready, on the screen with these rows:

| | µs |
|---|---|
| Sort by amount | 13,696 |
| Sort by name | 15,105 |
| "Pick", which changes a number next to the list | 11,188 |
| Typing "Coffee" into the search | 6,440 |

A screen has 16.7 ms for a frame, or 8.3 ms with 120 of them in a second. On a phone all of these miss it. In the order of what they take:

1. **Sorting.** 150,000 turns of a loop of about 20 instructions for 10,000 rows.
2. **Half of a tap that sorts isn't the script.** See [below](#rows-in-a-new-order).
3. **Work that is done again though nothing in it changed.** "Pick" filters, sorts and counts all rows again.
4. **The small function in `filter`, `count` and `sort`.** Each row makes a call to a function that looks up which one is meant, and that calls it.
   In [views.drip](../trials/speed/views.drip) this is 9 of the 14 instructions for each row.
5. The loops themselves, one row at a time.

## What was done about it

Each table comes from one run or from two right after each other, on a machine that did nothing else. A cloud machine isn't always equally fast, so
compare only within a table.

### Rows in a new order

- The engine put each row that moved into its new place by itself, and each moved all lengths after it. Now neighbours go in together.
- A view notes each cell that it reads. A sort reads the same ones 300,000 times, and all these notes were sorted at the end. Now
  they are folded after 1,024, and a column that counts as a whole takes no more notes.

| Until the bytes for the renderer, in µs | Before | After |
|---|---|---|
| Sort by amount | 8,151 | 5,155 |
| Sort by name | 8,828 | 6,896 |
| "Pick" | 7,361 | 6,138 |
| Typing "Coffee" | 3,774 | 2,125 |
| Attendance for one of 6,000 classes | 6,687 | 2,924 |
| Another name for a course with them | 905 | 368 |

Since then a row that moves stays the same row, for which the engine looks for the most rows that can stay where they are. After a sort of a long list these
are only rows by chance that nobody sees, and the engine changed the list around each of them. Now only rows that are in the tree count then. When a few rows move,
all others stay as before. The middle one of twelve runs, which took turns:

| Until the bytes for the renderer, in µs | Before | After |
|---|---|---|
| Sort by day | 1,790 | 1,394 |
| Sort by amount | 1,834 | 1,740 |
| Sort by name | 2,812 | 2,804 |

### Answers that a view keeps

[How it works](views.md#answers-that-a-view-keeps). Both columns are from one run:

| Until the bytes for the renderer, in µs | Worked out each time | Kept |
|---|---|---|
| "Pick" next to 10,000 rows, searched and sorted | 9,932 | 175 |
| "Pick" when the search left 1,250 | 2,377 | 95 |
| Another name for a course of 6,000 classes | 662 | 30 |
| A clock next to them | 40 | 18 |
| Sort by amount | 8,787 | 8,673 |
| Typing "Coffee" | 4,202 | 4,229 |
| Attendance for one of 6,000 classes | 4,774 | 4,980 |

Work whose input changed takes as long as before. Noting what it depends on can't be seen among these numbers.

### Direct calls of functions that are values, and tests with a known answer

[How they work](ir.md#small-functions). `all.count(e => !e.paid)` called a function for each row that looked up which one is meant, and that called it.
Now all of it is one loop with 4 instructions. All columns come from one machine, "without" and "with" always from one run:

| 10,000 rows | Without both µs | With both µs | Rust µs | Without the first µs | With it µs | Without the second µs | With it µs |
|---|---|---|---|---|---|---|---|
| Filter, then sum | 121 | 54 | 8 | 151 | 64 | 62 | 64 |
| Count | 118 | 36 | 3 | 132 | 44 | 56 | 41 |
| Count with two conditions | 153 | 45 | 5 | 220 | 63 | 76 | 50 |
| The largest | 95 | 39 | 3 | 106 | 62 | 60 | 50 |
| Search in two texts | 418 | 334 | 72 | 618 | 483 | 525 | 517 |

| Until the bytes for the renderer, in µs | Without both | With both |
|---|---|---|
| Typing "Coffee" | 2,060 | 1,748 |
| Attendance for one of 6,000 classes | 3,034 | 1,004 |
| "Pick" next to 10,000 rows | 62 | 37 |

The attendance example has 1,899 instructions with both and 1,910 without. 1,000 lines have 5,711 and 5,690. Building them takes as long as before.

### Functions that are values, in an app with many views

`cargo run --release -p drip-compiler --example crowd` makes an app with one screen of 100 rows, each with a handler, and many other views with a button of their
own. Until now a function value was a record with room for what every other function of its type takes along. One function looked up which one is meant, and it
grew with each of them. So each button cost more the more buttons there were, and above about 250 the app didn't build.
Now each function has [a place in a table](module.md), and what it takes along is a record of its own.

The lowest of 4 runs of each, taken in turns:

| Other views | Module before | Module now | Show the 100 rows, script before µs | Now µs | All others on one screen, script before µs | Now µs |
|---|---|---|---|---|---|---|
| 0 | 15 kB | 15 kB | 101 | 100 | | |
| 60 | 89 kB | 47 kB | 142 | 104 | 45 | 31 |
| 120 | 234 kB | 79 kB | 191 | 104 | 104 | 66 |
| 240 | 742 kB | 143 kB | 254 | 114 | 291 | 121 |
| 500 | doesn't build | 281 kB | | 149 | | 618 |
| 2,000 | doesn't build | 1,089 kB, packed 144 kB | | 125 | | 2,971 |

The last two rows are from one run. Drawing 2,000 views on one screen takes 40 to 60 ms, of which the script is 3 ms. A tap there takes 0.2 to 0.4 ms, and 5 µs on
the screen with the rows, as with no other views.

Without other views nothing changed: counted in instructions of the processor, opening, tapping and scrolling take 0.1% less than before. The tests of `samples/phone` take 0.8%
less and those of `samples/shop` 15% less. Times say nothing about differences this small, because two runs of the same program were up to 50% apart.

### Sorting in one instruction

`sort` was a loop in Drip, 150,000 turns for 10,000 rows. Now `SortL` gives the places of the values in their order, and `sort` takes the rows from there.

- Each value becomes a whole number that comes in the same order, with its place after it. So no two are the same, and any sort keeps equal ones in their
  order. Of a text these are its first 8 bytes. Only when those are the same, the whole texts are compared.
- It takes steps by the length of the list and of its texts, so a script that sorts too much still runs out of them.
- The [model](../model/README.md) says what comes out, not how. All proofs hold with it.

Each number is the average of two runs, which took turns on one machine:

| 10,000 rows | In Drip µs | `SortL` µs | Rust µs |
|---|---|---|---|
| By a whole number | 4,692 | 230 | 123 |
| By a decimal | 5,284 | 312 | 208 |
| By a text | 9,760 | 1,229 | 1,307 |

| Until the bytes for the renderer, in µs | In Drip | `SortL` |
|---|---|---|
| Sort by amount | 8,511 | 3,586 |
| Sort by name | 12,236 | 6,294 |
| Emptying the search, which sorts all rows again | 10,224 | 3,410 |

### Many rows at a time

A loop over a list or a range ran each instruction of its body for one row, and for each one the interpreter had to find out what comes next. Now it does that once for
up to 256 rows. [many.rs](../crates/drip-vm/src/many.rs) runs an instruction of the body for all of them, and then the next one. After an `if`, a byte for each row
says whether it goes there.

- **A script can't notice it.** Nothing is changed until it's clear how many rows go through. The first row that needs anything else runs one by one: a call, a new
  record, a `break`, a sum that is too large, a new largest value. So a bug has the same line, and a script that runs out of steps ends at the same row.
- It is only in the interpreter. The module, its format, its check and the model stay as they are.
- The fields of items that stand one after the other in memory are copied in one go. That is so in most lists that were filled once.
- When a row often needs something else, the next try comes later each time, up to 512 rows, and is a small one. So a loop that gains nothing also
  loses little.
- Decimals are added in their order, one after the other. Whole numbers of 2^48 and more go one by one.
- **One rule for what happens at the end:** sums, pushes and the notes of what was read use what a register held when their instruction ran. When a later one
  sets it, they have a copy.
- [loops.rs](../crates/drip-compiler/tests/loops.rs) runs random loops over records, numbers and ranges both ways. Also with too few steps, too few
  copies and too little memory. It was tried with 16 faults put in on purpose, and finds each.
- With fewer than 24 rows left they go one by one. A loop with another loop in it always does: the inner one can take many.
- The profiler also counts one by one, so it shows more time for such a loop than an app takes.
- A view hears of a column that such a run read a lot of as a whole. Noting each cell took longer than the counting itself.

The middle one of four runs of each, which took turns:

| 10,000 rows | One by one µs | Many at a time µs | Rust µs | Now against Rust |
|---|---|---|---|---|
| Filter, then sum | 75 | 35 | 22 | 1.6 |
| Count | 59 | 14 | 8 | 1.7 |
| Count with two conditions | 79 | 28 | 9 | 3.0 |
| The largest | 95 | 38 | 8 | 4.8 |
| `t += i % 7` for a range | 61 | 27 | 17 | 1.6 |
| Search in two texts | 630 | 430 | 174 | 2.5 |
| Sort by a whole number | 298 | 225 | 169 | 1.3 |
| Sort by a decimal | 387 | 324 | 277 | 1.2 |
| Sort by a text | 1,425 | 1,426 | 1,563 | 0.9 |

| Until the bytes for the renderer, in µs | One by one | Many at a time |
|---|---|---|
| Attendance for one of 6,000 classes | 2,111 | 535 |
| Typing "Coffee" | 2,907 | 2,437 |
| Sort by amount | 3,529 | 3,061 |

**What gains nothing.** Each of these runs 10,000 times, the middle one of five runs:

| | One by one µs | With many at a time µs |
|---|---|---|
| A loop over 5 items | 306 | 316 |
| A loop over 17 items | 866 | 846 |
| `for j in 0..4` | 232 | 240 |
| Every third row changes a map | 220 | 238 |
| Every 40th row changes a map | 112 | 114 |

The goal of 1.5 times Rust is reached for sorting, and nearly for sums and counts. Each further condition costs a pass over all rows, and to find the largest
number a run stops at each new one.

**Searching a text** for a short part, up to 32 bytes, now looks at 8 places at a time for its first and its last byte
([find.rs](../crates/drip-vm/src/find.rs)). `str::find` first works something out about the part, which took longer than to look through a name.

### A layout of one's own

A view with 1,000 boxes in 4 columns, once in the `grid` of the engine and once in [the same as a plugin](../crates/drip-compiler/tests/boxes.drip). The best of 60 frames in µs, on a server:

| What changes | `grid` | As a plugin | The least that a layout can do |
|---|---|---|---|
| Something else on the screen | 5 | 5 | 5 |
| One box gets taller | 431 | 750, asked once | 680, asked once |
| The room for it | 75 | 641, asked twice | 292, asked once |

So a question about 1,000 parts takes about 0.3 ms, and most of that is giving the parts to the function and taking the places back. **A screen without such a layout is as fast as before:** 1,000 rows
of 8 parts took 1.43 ms to lay out, before 1.45, and with known texts 0.58 both times. The best of 16 runs each, in turns.

`cargo test --release -p drip-compiler --test layouts -- --ignored --nocapture speed` measures it.

### The interpreter in the library for phones

The library is built to be small, but since then its interpreter to be fast (`opt-level = 3` for `drip-vm`). It costs 33 kB in the library for ARM, 1,782 kB instead of
1,750, or 16 kB of the download. Medians of 6 rounds in turns, on a server without the flags of [config.toml](../.cargo/config.toml), because these change nothing on ARM:

| 10,000 rows | Small, µs | Fast, µs |
|---|---|---|
| Filter, then sum | 109 | 82 |
| Count | 76 | 49 |
| Count with two conditions | 151 | 110 |
| The largest | 164 | 127 |
| Search in two texts | 672 | 558 |
| Sort by a text | 2,163 | 1,680 |

- A tap on the screens of these scripts takes as long as before. The rounds differ by more than that.
- `opt-level = 2` needs about as long as 3, or a little longer.
- **No phone was measured with it yet.** [The real devices](#real-devices) still had the small one.
- On ARM all instructions share one jump to the next one, which small processors guess badly. LLVM never copies a jump through a table there. Another
  way needs the tail calls of Rust, and these aren't stable yet.

### The start of a large app

`drip-code`, which reads and checks the module at each start, is built to be fast too. The library for ARM has 2,566 kB with it instead of 2,544, or 11 kB more of
the download. An app of 75,563 lines needs about 11 ms before its first screen can begin, and 31 before: [what was done](updates.md#b-a-start-that-hardly-grows-with-the-app).

### Changing a list or map in a state or record field in place

Pushing to a list or setting keys in a map stored in a `state` or record field used to copy the whole list or map on every
change, because reading it out marked it shared. Now each list and map tracks whether one register, one state slot, or one
record field owns it (`Owner` in `drip-vm`), and the interpreter joins `GetS`/`GetF`, the change (`Push`, `SetL`, `Insert`,
`Append`, `RemoveL`, `SetM`, `RemoveM`), and `SetS`/`SetF` into one step when the temporary register isn't read again.

- The first change after a pause copies and notes the old value for undo, marking the old value shared and the new lasting
  copy owned by that state or field. Further changes in the same part of the event, or on a record made since the last pause,
  change it in place.
- Reading the state or field (`GetS`, `GetF`, `GetLF`) or overwriting it marks the value shared, so any later change copies.
- The module format and check stay as they are, and the [model](../model/README.md#proved-about-who-owns-a-list-or-map)
  proves that nothing observable changes (`mutField_same`, `mutField_others`, `changeState_safe`).

Measured with `drip profile` on the same cloud machine (4,000 changes in one loop):

| 4,000 changes | Before | After |
|---|---|---|
| `items.push(i)` in a `state` list | 2.357 ms | 0.056 ms |
| `box.items.push(i)` in a record field | 1.949 ms | 0.068 ms |
| `counts[i] = i` in a `state` map | 11.454 ms | 0.213 ms |
| `box.counts[i] = i` in a record field | 11.467 ms | 0.224 ms |
| `xs.push(i)` in a local `var` (reference) | 0.017 ms | 0.018 ms |

## What isn't built, and why

The [design](design.md#from-source-to-instructions) names three more improvements. Before building one, a copy of the interpreter counted what each could save at most, in
all tests of both examples, of the ten tasks and of [views.drip](../trials/speed/views.drip). These are the 11 tests that draw a screen:

| | Of all instructions, at most |
|---|---|
| Work out constants: everything that is worked out has only constants as inputs | 0.3% to 2.4% |
| Move repeated work out of loops: an instruction gets the same inputs as the last time | 1.3% to 3.6%, and 22% in views.drip |
| Drop a constant that its register holds already | 1.6% to 13% |
| Join steps: the most frequent pair, two whole numbers put into registers one after the other | 8% are such a pair, in all tests |

- The script takes 8% to 30% of the time of such a test, and layout takes the rest. Even all of these together would change little that can be
  felt, and none of them alone gains 10%.
- views.drip goes over 6,000 classes. Its loops now run for many rows at a time, except in the profiler that counted this, so moving something out of them
  would save less than the 22%.
- Tests without a screen run up to 200 instructions. There up to 13% of them have only constants as inputs, which takes less than a millionth of a second.

So they wait until a real script shows that it needs them. What can be felt now is layout, and a new order of many rows.

**Fewer bytes for each number.** A module has 4 bytes for a length and 8 for an instruction, and most of them are 0. With as many bytes as each number needs, the
modules of the 26 trial apps would have 36% fewer bytes. But an app and a download carry them packed, and there it's 8%, or 11% with each part of the
instructions on its own. For that a phone would read each number byte by byte before the first screen, so it stays as it is.

### Lists that hold values directly

A record of a [`value type`](spec.md#records-that-are-values) is a row like any other: the list holds its number, and each field is in a column. A list could hold the
fields themselves instead, because nobody can tell the difference. A trial wrote such a list of `Point { x: num, y: num }` by hand, as a `[num]` with two numbers for
each point. No list like that was built into the engine. So for reading there are two numbers: by hand with `2 * i + 1`, and with one plain read for each point, which
is the best that a new instruction could do one by one. The middle one of five runs on a cloud machine with 4 processors, for each point:

| | As rows, now | Directly |
|---|---|---|
| Memory, 1,000 points | 25.8 bytes | 16 bytes |
| Memory, 100,000 points | 32.1 bytes | 16 bytes |
| Make 1,000 | 11.9 ns | 5.3 ns |
| Add up `p.x * p.y` of 1,000 | 1.8 ns | 11.4 ns by hand, 2.4 ns at best |
| Add it up for 100,000 | 1.2 ns | 11.3 ns by hand, 1.8 ns at best |
| Move 1,000 into a new list | 14.1 ns | 14.4 ns by hand |

- For 1,000 points it saves 10 kB and 7 millionths of a second when they are made. A screen has no use for that.
- **Reading gets slower**, and lists are read more often than made. [Many rows at a time](#many-rows-at-a-time) needs all `x` next to each other, and in such a list
  each second number is a `y`.
- A copy of the list takes two numbers for each point and not one, so changing one point of a shared list costs more.
- Every side would have to know a second kind of list: the module and its check, the interpreter, cleanup, `saved`, the model and its proof.

So it isn't built. A script with 100,000 points that has too little memory would be a reason to look again.
