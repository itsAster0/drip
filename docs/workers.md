# Workers

A `worker fn` runs on another thread, so sorting, searching or reading json doesn't hold up taps, scrolling or drawing.

```
worker fn parse(raw: text) -> [Course]! { json.decode(raw) }

fn load() -> nil! {
  let page = Http.get("/courses") else fail
  courses = parse(page.body) else fail
}
```

## In the language

- `worker` means something only before `fn`, so it's still a name everywhere else.
- **The call may pause**, as one of an effect does. So it isn't allowed while drawing, and `together`, `timeout`, `else undo` and the warning
  about old values work as for any other pause.
- **The body only works something out.** It may use a `let` of a file, call other pure functions, and `log` and `span`. The build refuses
  state, effects, the clock, random numbers, the language of the phone, navigation, another worker and `else undo`: the event is on the other
  thread. It may change its own records.
- **What goes there and comes back is a copy.** So only what [`saved`](saved.md) could keep is allowed, and `back == sent` is false for a record.
- **A function never goes there or back**, also not inside of a list or record: it leads to what it took along, which belongs to its thread. The body may have
  functions of its own. The build refuses one that uses state if it's kept in a value that the body may get to, such as a `let` of a file.
- **`private` stays private** on both sides. The body can't log it, and what comes from it is private at the call.
- `worker fn` can't be `in` a scope. A call from inside of one ends with it.
- In a test, `answer(parse, ..)` stands in for it, and without that it really runs.

## What it costs and saves

How long the thread of the screen was busy, in ms, on a cloud machine with an AMD EPYC processor: the middle one of 9 rounds. `Press` is the event that
calls, with the copy that goes there. `Answer` is the event that gets the result. No phone was measured, and one is some times slower. A frame has 16.7 ms.

| Work on records with 6 fields | Records | Without | Press | Answer | Until the result shows |
|---|---:|---:|---:|---:|---:|
| Sort by a name | 10,000 | 0.9 | 1.1 | 0.2 | 5.8 |
| | 100,000 | 13.9 | 11.8 | 2.3 | 63.4 |
| Search in two texts | 10,000 | 0.3 | 1.1 | 0.03 | 4.4 |
| | 100,000 | 2.9 | 11.6 | 0.1 | 42.9 |
| Read json | 1,000 | 4.7 | 0.01 | 0.3 | 4.9 |
| | 10,000 | **39.9** | 0.1 | **3.3** | 46.7 |
| | 20,000 | 70.7 | 0.1 | 10.3 | 101.8 |
| | 50,000 | 194.2 | 0.3 | | `Memory` after 175.9 |
| | 100,000 | `Memory` after 131.4 | 0.6 | | `Memory` after 161.6 |

- **Json is what it's for.** 10,000 records held up more than two frames, and with a worker a fifth of one. An app without a worker is as fast as before.
- **A sort or a search of records gains nothing**, also for the screen: copying all of them there and back takes about as long as the sort, and four times as long as
  the search. So sort and search where the records are, or let the worker that reads them do it too, and give back only what is shown.
- **Json needs many times its own size while it's read.** So 50,000 records (7 MB) go over the 64 MB of the workers, though not over the 128 MB of the app, and 100,000
  over both. Ask the server for less at once.
- Four busy workers didn't make a fling miss a frame: in 400 steps none took over 8.3 ms, and the slowest 2.1 ms.

`drip build` makes a module of [trials/speed/workers.drip](../trials/speed/workers.drip), with `plugins/json.drip` in a folder `plugins` next to it, and
`cargo run --release -p drip --example workers -- <module> 10000` presses its buttons.

## How it works

- **Nothing new in the module.** The build makes a start with the name `worker:main.parse(text)`, which asks for `worker.gave` with the result. The
  call is an effect of the same name. An app build that has no workers refuses such a release, as for each effect that it doesn't know.
- **An interpreter for each thread.** Its values never leave their thread. The app and the thread give each other a packed block (`Packed`),
  with numbers and record columns in one `Vec<u64>` and all texts in one `Vec<u8>`, so nothing is shared.
  The pool is in [drip-vm/src/workers.rs](../crates/drip-vm/src/workers.rs) and the packing in [drip-vm/src/pack.rs](../crates/drip-vm/src/pack.rs),
  both without `unsafe`. The phone, `drip run` and `drip test` all use it.
- **Threads start with the first call**, at most one less than there are cores, and never more than 4. One without work ends after 30 s. On a phone they
  have the priority of background work, so drawing goes first. An app without workers has no thread and no copy of its module.
- **Each call finds every `let` as the app began.** What a call changes in one is gone after it, or the answer would depend on the thread that has the time.
- **It runs in pieces** of 2,000,000 steps, and between two of them the thread looks whether anybody still waits. So when a scope closes, a `timeout` is over
  or a part of a `together` fails, it soon ends, and nobody hears of its result, its bug or its `log`. A long instruction such as a sort is
  one piece.
- **The result is an event of its own**, like the answer of a plugin. So is a refusal: nothing ends inside of the event that calls.
- **A bug ends the event that called**, with the places in the worker first and then those of the call. The app and other workers go on.
- **A new version** only counts for calls that begin after it. One that runs ends with the code it began with.

### Limits

| What | Limit | More is |
|---|---|---|
| Steps of one call | As for an event of the app | `Time` |
| Calls that wait for a thread | 64 | `Time` at the call |
| Memory of all workers and of all copies that wait | 64 MB together | `Memory` |
| Lines of `log` and `span` of one call | 1,000 | Left out, and counted |

Two threads that ask at once can go over the memory by one block each, until the next cleanup.

### Replay

A [replay](replay.md) works each result out again, on one thread, when the recording says `worked`. So nothing of the inputs or results is in the file. Too little
memory and too many calls depend on what else ran on the phone, so of these the file has the bug and its places.

## Decisions

| Question | Decision | Why |
|---|---|---|
| Where is the pool? | In `drip-vm` | The phone and the tests need the same one. Miri runs its tests there, and it's no new crate |
| `worker fn`, or `worker Name { }` with functions? | `worker fn` | It has no state, so there is nothing that a name could stand for |
| What if there is no room? | A bug, also without a `!` | As for a place outside of a list: the app asked for too much at once |
| Who is told first in a test? | The call that was asked first | Or a test would go another way each time |
| Does closing the app wait for the threads? | No | They have nothing of the app, and end after their piece |
| May a worker change its records? | Yes, and only state is refused | `json.decode` itself counts its place in a record |

## What was checked

| What could go wrong | Where |
|---|---|
| Two threads share something | Nothing in the pool is `unsafe`. Its tests also run in Miri. `record_isolation_json_decode_and_together` changes both copies |
| Something private gets out | `privacy_is_preserved_across_worker_border`, `workers_replay_without_payload_and_log_once` |
| Something that isn't pure is accepted | `body_must_be_pure_and_call_site_may_pause`, `what_a_worker_changes_in_a_let_is_gone_with_the_call` |
| A function crosses over, or uses state there | `a_function_never_goes_to_another_thread`, `a_worker_has_functions_of_its_own` |
| A rest in the middle breaks a value | `two_tasks_take_turns_in_pieces`, and random programs in pieces in `drip-vm`, `drip-fuzz` and `drip-compiler` |
| It never ends, or nobody waits any more | `a_long_instruction_doesnt_hold_up_a_cancel`, `cancelled_infinite_loop_stops_quickly_and_worker_stays_reusable` |
| Too many, or too large | `too_many_and_too_much_are_bugs`, `a_result_that_is_too_large_outside_is_a_bug`, `worker_shared_budget_reached_by_two_workers_at_once` |
| A replay goes another way | `a_replay_has_the_same_bug_without_the_crowd` |
| A new version comes meanwhile | `new_release_and_edit_while_worker_runs`, `new_release_with_new_record_while_worker_with_records_runs` |
| Packed copy differs from `Value`, is damaged, or runs during cleanup | `random_values_match_old_value_tree_exactly_including_shifted_record_ids`, `damaged_packed_blocks_are_refused_without_panic_or_heap_change`, `damaged_worker_block_ends_only_its_event`, `unpacking_during_active_gc_mark_and_sweep_preserves_all_values_and_counts` |
| The real threads on Android | `works: taps go on while a worker does its part, and its bug ends one event`, in the emulator |
