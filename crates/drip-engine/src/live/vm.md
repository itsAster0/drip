# What `live` needs from `drip-vm`

[`Outside`](../live.rs) is the border. The engine numbers tasks, versions and scopes, and never looks at a value.

1. **Run and go on.** Start a function of a version with one input, or go on with an answer or a failure. It comes back with a
   call for the phone, a call of a `single fn`, parts to wait for, or an end: done, failed, undone, bug, stopped. `else undo` in any function inside
   ends the whole task as undone.
2. **A stack for each task that waits**, with its arena, found by the task's number and freed at `Out::Ended`. That can be told
   for other tasks while one runs, because an event can close a scope. Used stacks are kept for the next event, or a tap
   asks the system for memory.
3. **Two modules at once over the same memory.** Types that are equal in both have the same table, column and shape. A name has
   the same number in every version. `unload` frees the code.
4. **State cells**, by scope and name. Never set or forgotten reads as zero. What is set is copied out of the arena.
5. **`Running::changes(cell, old)` before each `SetF` and each write of state.** The note is a second place for the old value, so a
   list or map in it is marked as shared, and it's copied out of the arena too.
6. **Values that outlive their task:** the result of a `single fn` or source, the input of a `single fn`, and the input of an
   event that waits for its `on`. An answer from the phone is made in lasting memory, or in the arena of its task.
7. **Cleanup starts from** state, the stacks of all tasks, and `Live::roots`. Call `roots` once to mark, and again when rows moved: it
   gives the slots, and the rows in `Cell::Field`, to be changed. In the middle of a task it's `Running::roots`.
8. **`same`** compares two inputs of a `single fn` by their content. Several inputs are one slot.
9. **Parts of `together`.** The interpreter names each one with `Running::part` and comes back with `Rest::Together`. It goes on with
   `With::Parts` or `With::Failed`. `Outside::part` brings each answer when its part ends, which can be long before, so the answer is
   copied to the stack of the task that waits. The inputs of parts are copied to their own stacks. `else undo` in a part ends that
   part as undone, and the engine does the rest.
10. **Sources with inputs.** `Live::source` finds or makes the scope for some inputs, and its number goes into `refresh` and `leave`. The
   fetch starts with the key, so the inputs are found by it. To read `seats(bus).value`, ask `running.live().find(..)`. `None` is the
   empty value. The compiler gives each such source a kind of its own, and its shape covers the types of its inputs. Call
   `forget(out, 32)` after a leave, and `forget(out, 0)` when the phone is short of memory.
11. **Keys of scopes are numbers.** Equal keys have the same one. The text behind it is kept for the names of `saved` values.
