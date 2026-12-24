# Speed trials

Small interpreters written by hand, to compare languages and ideas. They have no memory cleanup and don't become part of
Drip. The results are in [the design](../docs/design.md#speed).

| File | What |
|---|---|
| `r.rs` `c.c` `z.zig` | The same interpreter in Rust, C and Zig. `vm.h` has the types |
| `main.c` | Runs and times all of them. Its first lines say how to build |
| `native.blood` | The same in Blood, with columns, joined steps and 256 numbers at a time |
| `raw.blood` | Blood with raw pointers |
| `native.luau` | The same work in Luau |
| `run` | Drip's own interpreter against Luau and plain Rust, in one table. The programs are in [drip-trials](../crates/drip-trials) |

`speed` has scripts in Drip, for [what real ones take](../docs/speed.md). `tasks` is something else: [ten small changes](tasks/tasks.md) to try the language with.

They ran on 23 December 2026 with Rust 1.97.1, Zig 0.17.1 and its Clang 22.1.8, Blood 0.0.19 and Luau 0.751.
