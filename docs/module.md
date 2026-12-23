# The module file

What the instructions mean is in [drip-code](../crates/drip-code/src/lib.rs). This is how a module is written to bytes, and
how the Rust interpreter and the Lean model are compared.

## Bytes

Numbers are little-endian. A list is its length as `u32`, then its items.

| Part | Bytes |
|---|---|
| Start | `DRIP`, then the version as `u32`, now 1 |
| `types` | A list of 5 bytes each: the number of the case (`Int` 0, `Num` 1, `Bool` 2, `Text` 3, `List` 4, `Map` 5, `Record` 6, `Opt` 7), then two `u16`. What a case doesn't use is 0 |
| `records` | A list of lists of `u16` |
| `ints` | A list of `i64` |
| `nums` | A list of the 64 bits of each |
| `texts` | A list of lists of UTF-8 bytes |
| `funcs` | A list. Each has `inputs` as `u8`, `result` as `u32` (`0xFFFFFFFF` for none), `regs` as a list of `u16`, and `code` as a list of 8 bytes each: `op` `a` `b` `c`, and `k` as `i32` |

Nothing may follow. Bytes that break a rule are refused, never a crash.

## Comparing

A stream holds any number of modules, each with its length in bytes before it as `u32`. For each, function 0 runs without
inputs, with 10,000 steps and at most 200 calls inside each other. Function 0 is the first of the 200. A call uses its
step before it looks at the depth. A module without functions, or
whose function 0 has inputs, counts as `refused`. Each module gives one line:

| Line | When |
|---|---|
| `refused` | The bytes or the check |
| `bug Overflow`, `bug Stop 3` | A bug, by its name in `Bug` |
| `none` | It ended without a result |
| A value | It ended with one |

| Value | Written as |
|---|---|
| Int, Bool | `-12`, `true` |
| Num | `0x` and its 64 bits as 16 hex digits, or `nan` for each kind of not-a-number |
| Text | `"` and its UTF-8 bytes as hex, then `"` |
| List | `[1 2 3]` |
| Map | `{"61":1 "62":2}` in its order |
| Record | `(1 2)`, its fields. Inside 4 other records, `(..)` |
| Nothing | `nil` |
