# Where the time of a script goes

Measured for step 8 of the [plan](plan.md#8-speed), on a cloud machine with an AMD Ryzen 9 9950X. No phone was measured: one takes several times as long. Compare times
only within one table, because the machine isn't always equally fast.

| What | How |
|---|---|
| A test or an app of one's own | `drip profile stops.drip "a test"`: each step, line and instruction |
| [trials/speed](../trials/speed) | `cargo run --release -p drip-compiler --example scripts`: the middle one of 12 rounds, next to the same in Rust. With `code by_day` it shows the instructions of a function |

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
