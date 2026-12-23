# Design

23 December 2026. This is the plan for the inside. Nothing is built.

## Goal

Write most of an app in a small typed language, change it over the air, and keep the app fast, small and safe. The
engine and its plugins are one Rust library, so a script crosses no language border to reach them.

Perigee, with Luau, is the thing to beat. Both are experiments.

## Decisions

| Topic | Decision |
|---|---|
| **Built in** | Rust for everything except the phone's own side. Kotlin for the Android renderer, kept thin |
| **Types** | Every value has one known type at build time. While running, it's a raw 64-bit slot that nobody checks or converts |
| **Compiling** | On the developer's computer. Phones get instructions, never source or machine code |
| **On the phone** | Check the signature, then check the instructions. A signature shows who sent them, not that they are safe |
| **Plugins** | Rust, with the same public interface as the built-in features. They add functions, effects, parts, handles and words of one shape, never instructions |
| **Screens** | A script describes a screen and holds no pointers to it |
| **Renderer** | Seven basic parts and three calls, so it can be swapped |
| **Tracing** | Built in. Every instruction keeps its place in the source, which only the developer has |

## Parts

```
source -> compiler -> module -> check -> vm -> engine -> renderer
          computer    a file    phone    phone  phone     phone
```

| Crate | Holds | Uses |
|---|---|---|
| `drip-code` | The instructions, the module file and the check | Nothing |
| `drip-vm` | The interpreter, memory, record tables, work on columns | `drip-code` |
| `drip-engine` | State, events, effects, sources, scopes, saved values, looks, layout | `drip-vm` |
| `drip-compiler` | Reading, types, IR, writing modules, the formatter | `drip-code` |
| `drip` | The command: `check` `fmt` `test` `run` `build` | All of them |
| `android/` | A thin Rust library and the Kotlin renderer | `drip-engine` |

**The phone's library never contains the compiler.** A check in the build keeps it so. A crate is made when its step in
the [plan](plan.md) starts, not before.

## Three contracts

These are the only borders. Each side can be replaced alone.

| Between | Calls |
|---|---|
| Engine and vm | `run(function, inputs)` and `resume(task, answer)`. Both end as `Done`, `Paused(effect)` or `Bug(place)` |
| Engine and renderer | `measure(texts)` and `present(changes)` from the engine, `deliver(event)` from the renderer |
| Engine and phone or plugin | `start(call)` and `cancel(call)` from the engine, `complete(call, answer)` back |

- Everything in `present` is one block of bytes for each change of the screen. No addresses or script values cross.
- Every call and answer carries the number of its scope and of its run. An answer with an old number is dropped.
- For tests there is a second one of each: a renderer that keeps the changes in a list, and a phone that gives the
  answers a test wrote.

## Instructions

An instruction is 8 bytes: what to do, three registers, and a 32-bit constant or place to jump to. It names its types:
"add two ints", not "add two values".

**A register has one type for a whole function.** This makes three things simple:

- The check reads a function once, from start to end. Jumps need no comparing of what each path left behind.
- The phone works out by itself which registers point to memory. It doesn't trust the compiler for that.
- A JIT can later start from the instructions.

The check refuses a module with a wrong type, a jump to a wrong place, a register that may be read before it's set, or a
function, field or effect that this engine doesn't have. After it, the interpreter skips those checks. It still checks
overflow, `div` by zero, the ends of lists, and the limits on time, memory and depth of calls.

**The interpreter uses Rust's `unsafe`, so a hole in the check is a hole in the app.** For that reason there is also a
slow interpreter without `unsafe`, used only in tests. Random programs that pass the check have to give the same answer in
both.

## Memory

| What | How it's kept |
|---|---|
| Records | One table for each type, one column for each field. A record is its row number |
| Lists and maps | A block with a "shared" mark. Storing it in a second place sets the mark, and changing a marked one copies it first |
| Text | A block that never changes |
| Handles | A number and a version. The engine or a plugin owns the thing itself |

- **Cleanup marks what is reachable and frees the rest.** It runs between events, when enough was made since the last
  time. In a long event it can also run at a loop or a call.
- **No counting of references.** Counting would add work to nearly every instruction, and records can point to each other.
- Cleanup can move rows back into the order of their list, so that work on columns stays fast.
- Each screen, scope and app has a limit. Reaching it is a bug at that line, not a crash of the app.

The speed trials had no cleanup at all. This is why step 1 of the plan measures with it.

## Pausing and swapping

- An event is a task with a small stack of its own. Pausing keeps the stack and costs no thread.
- Before an event first changes a value, the old one is noted. A bug and `else undo` use those notes.
- **A new version is swapped in between events.** Paused tasks finish on the old code, which is dropped after the last
  one. Everything new uses the new code.
- **State is kept only when its type has the same shape.** While developing, state of another shape starts again and the
  tool says so. In a released app, such an update waits for the next start.

Old and new code using the same state while requests are running is the riskiest idea here. Step 2 tries it before the
language exists.

## From source to instructions

```
source -> tree -> tree with types -> IR -> better IR -> instructions for each engine   (over the air)
                                                     -> Rust source                   (inside the app)
```

The IR is a list of small typed steps in blocks. Each value is set once. Each step knows its place in the source, and
whether it can fail, pause or change something. It never leaves the developer's computer.

Improvements, in the order they are built, each only after a measurement asks for it:

1. Work out constants, and drop what isn't used.
2. Put small functions where they are called.
3. Do a loop over a column, or 256 numbers at a time.
4. Join steps that come together.
5. Drop checks that can't fail, and move repeated work out of loops.

**The tests run with all of them off and on**, and the answers have to match. While developing, only the first two run.

## Speed

All of this comes from trials on cloud machines with Intel or AMD processors. No phone was measured.

The same small interpreter in µs, best of 7 rounds, without memory cleanup:

| Work | Rust | C | Zig | Compiled |
|---|---|---|---|---|
| Calls | 2,514 | 2,425 | 2,265 | 691 |
| Whole numbers, 1,000,000 steps | 2,746 | 2,200 | 2,218 | 681 |
| Sorting 400 numbers by hand | 782 | 809 | 719 | 54 |
| Decimals, 1,000,000 steps | 5,789 | 5,779 | 5,758 | 1,452 |
| Decimals, with joined steps | 3,634 | 3,639 | 3,593 | 1,460 |

What fewer instructions gave, in an earlier trial on another machine:

| Loop, 1,000,000 steps | One by one | 256 at a time | Luau interpreter | Luau native code | Compiled |
|---|---|---|---|---|---|
| `t += i % 7` | 5,423 | 1,021 | 8,431 | 3,044 | 951 |
| `t += i * 0.5` | 4,904 | 881 | 4,521 | 3,013 | 689 |

"Compiled" is Blood, another compiled language. Compare times only within one table. The programs are in
[trials](../trials).

### Hot code

In this order, and only after a measurement: better instructions, plain Rust, Rust with SIMD by hand, C, assembly.

- SIMD is for columns, blocks of 256 and searching text. It does little for choosing instructions or for layout.
- Adding decimals keeps its order, because another order can change the last digits.
- A version by hand has to be at least 20% faster on an ARM processor. The plain Rust version stays, and tests compare the
  two.
- Each is one small function, so it's easy to take out.

## The renderer

| Basic part | On Android |
|---|---|
| `box` | A `ViewGroup` of ours: fill, border, corners, shadow, taps, drags |
| `text` | A `View` of ours with a `StaticLayout`, the same one for measuring and drawing |
| `image` | A `View` of ours with Android's image decoder |
| `canvas` | A `View` of ours: icons, charts |
| `input` | `EditText` |
| `scroll` | A `ViewGroup` of ours with Android's scrolling physics |
| `phone` | A `FrameLayout` for a view that a plugin brings |

- Buttons, switches, sheets and the rest are views in Drip, so they change over the air.
- The engine does the layout. The renderer only puts things in their places.
- What follows a finger, and animations that are running, stay in the renderer. The engine hears where they ended.
- A `box` can say what it is, such as a switch that is on, for TalkBack.

## Updates

- A release is a set of modules, each named by what it contains. A phone downloads those it lacks and swaps all at once.
- It's built once for each supported engine. The build fails when one of them lacks something the code uses without `has`.
- A release that doesn't show its first screen is undone at the next start.
- Signatures use Ed25519.

## Where app logic goes

| Work | Place |
|---|---|
| Rules, sums, what a web page means | Script |
| Reading HTML, requests, cookies, image recognition | Plugin |

A page that can't be read is a failure, not an empty list, so saved data stays.

## Dependencies

None so far. These are proposed, and each needs a yes when its step comes:

| Crate | For | Step |
|---|---|---|
| `proptest` | Random programs, in tests only | 1 |
| `unicode-segmentation` | `text.len` counts what a reader sees. Adds tables to the phone's library | 5 |
| `taffy` | Layout | 7 |
| `memchr` | Searching text with SIMD | 8 |
| `ed25519-dalek` | Signatures | 10 |

## Risks

| Risk | Found out in |
|---|---|
| Memory cleanup makes the interpreter much slower | Step 1 |
| Live swap mixes up state while requests are running | Step 2 |
| Error messages are hard to follow | Step 4 |
| Lists as values copy more than expected | Steps 1 and 6 |
| Layout costs more than scripts. In Perigee it took 77% of a tap with 200 cards | Step 9 |
| Apple may refuse updates that add features | Before any iPhone work |
