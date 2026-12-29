# Live swap: the rules

How step 2 of the [plan](plan.md) should be built. A small model of the engine in Lean shows that these rules hold in every order of
steps: [Live.lean](../model/Drip/Live.lean). Names in `code` below are theorems there. `model/check` checks them.

## Where the docs don't work

| Rule in the docs | An order that breaks it | Instead |
|---|---|---|
| Undo: a value goes back if nothing else changed it since | Two likes without network, 0 to 1 to 2. The first fails: 2 stays. The second fails: back to 1, for good (`mine_leaves`) | The rule for undo below, with linked notes |
| One old value is noted, before an event's first change | An event writes 1, waits, writes 2, has a bug. It has to go back to 1, not to the start (`bug_after_pause`) | A note for each part between two pauses |
| A call carries the number of its scope and run | Call 1 is answered, call 2 goes out in the same run, answer 1 comes again. It's taken for answer 2, with the wrong type (`answer_twice`) | Each call has its own number |
| State of another shape starts again, and paused tasks finish on the old code | A task waits, `count` becomes a text, the task writes a number into it (`type_waits`) | Such a swap stops all waiting tasks first |
| State is compared by its shape | No account is open. An old task waits, the new version changes a type in `Account`, the old task opens one (`compare_code`) | Compare the new code with the loaded code |
| The old code goes after its last task | A task waits, swap, a task waits, swap, and so on: no limit (`third_version`) | At most two versions |
| When a task ends, its notes go (this page, before it had parts) | A part sets 2 and ends, then the event fails. If the part's notes went with it, 2 would stay (`part_settles`) | What a part changed belongs to the task around it |
| A scope opens one key at a time, and a refresh joins the fetch that runs. Both taken for `seats(bus)` | Two rows show bus 5 and 6: one closes the other (`input_closes`). Or 6 joins the fetch for 5 and shows its seats (`input_shared`) | A small scope for each set of inputs, and many can be open |
| A second call of a `single fn` joins the first | It runs in the old version, new code calls it and gets the old type (`single_waits`) | Join only a run of the same version |
| `else undo` in a part: the part takes back its own, then the one around it does | An `after` runs in between and sees half of it (`after_undo_part`) | All of the event at once |

## Rules

**Numbers.** Scopes, tasks, calls and versions take theirs from one counter that never goes back. An answer names its call. If no
task waits for that call, it's dropped. Nothing else has to be compared.

**Scopes.**
- A task has the scope it began in and those around it. Opening the key that is open already changes nothing.
- Closing stops all tasks that wait in the scope or inside it, and cancels their calls. What they changed outside it stays.
- The running task may close its own scope. It still sees that state until it waits or ends, and then the state goes. If it
  waits, it's stopped and its call isn't made (`close_own`). Only a `single fn` of a scope that is still open runs all the same, and
  nobody waits for it.

**Versions.**
- A swap comes between events. New events use the new code, waiting tasks their old one.
- **The code of a task says what a source is.** An old task that calls `get()` fetches the source and sets it as its own version does, also when
  the new one has no such source (`get_removed`).
- State is found by its name, not by its place in the module. State that the new version lacks goes with the old code.
- Two reasons to stop tasks: a state has another type in the new code than in a loaded version, which stops all of them, or a
  third version would be loaded, which stops those of the oldest.
- A screen that old code opened and that isn't drawn yet needs its version only until its view is found in the new one. That comes with the next
  picture, and in the background there is none. So before a third version, `load` finds it itself.
- **While developing, the tasks are stopped. In a released app, the new version waits for the next start.**
- A refresh joins a fetch of the same version, and replaces an older one. A `single fn` of an older version is waited for.

**Undo.** One rule: **a cell holds what it would hold if the writes that were taken back had never been.** `else undo` takes back all writes of
its event, a bug those since the last pause. [Below](#what-a-note-holds) is what a note holds, and what happens to `+=`.
- Notes are one list, newest first: task, part, cell, old value, and what a `+=` added. A part ends at each pause.
- Before a write, a note is made, unless the newest note for that cell is from the same part of the same task.
- Taking back a note: the next newer one for the cell gets its old value. If that one is a `+=`, the one after it gets the new sum, and so on up to
  a `=`, which stays as it is. When there was none, the cell gets the last sum.
- `undo` goes on after it. What comes later in the event stays (`undo_goes_on`). `quit` ends the whole event and takes nothing back, so
  `else undo` is both (`undo_from_part` `quit_stays`).
- When an event ends, its notes go. A `=` takes all older notes for the same cell with it. A `+=` stays as a note of nobody while an older one is
  there, because that one can still go back below it (`undo_leaves_others`).
- An answer from the server counts as a write for each field it brings, also when the value is the same (`same_forgets`).

**Several things at once.** One rule: **an event stays one event, however many parts it has.** For each part of `together`, a task
starts in the scopes and the version of the one around it. That one waits until all parts are over, and parts can have parts.
- **All good:** each answer goes to the task around it when its part ends. That task goes on after the last one.
- **One fails:** the others are cancelled, with their own parts and calls. Then the one around them hears of it (`parts_fail`).
- **State.** What a part changed belongs to the task around it once the part is over, also if it failed or was cancelled. If the event
  goes on after `else`, it stays, as after any function that fails. `else undo` takes all of it back (`parts_undo`).
- **`else undo` in a part** ends the whole event and takes all of it back, as in a function that the event calls. Nothing after `else` around it
  runs (`undo_in_part`).
- **A bug in a part** ends the event too. Only what this part changed since its last pause goes back (`bug_in_part`).
- **Stopping.** A closed scope or a new version stops the event with all parts or none of them. What they changed elsewhere stays (`parts_close`).
- **A `single fn` that a part calls isn't a part.** It goes on when the part is cancelled, because others may wait for it (`part_shares`). Two
  parts that call the same one share its run (`parts_join`).

**An answer in Drip to something that was told** runs like an `on` of the app: one after the other, as an event of its own. It also stops when
the scope that told it closes, although none of its functions is inside of that one. The model doesn't have this.

**`always`.** A function that comes to its end runs its own blocks, last one first, and says for each that it's over. So the engine keeps only those of functions
that still run. A block counts from the next pause of its task on, like all else that a task tells.
- **A bug** takes back what changed since the last pause. Then each block from before that pause runs as an event of its own, and what it changes stays. One that
  already ran since that pause runs again, because what it did was taken back.
- **A stop** (a closed scope, a cancelled part, `timeout`, a new version) takes nothing back, and all blocks run. They come before any other event, and before the state
  of a closed scope goes. What the block of a part changes belongs to the task around it, as all that the part did.
- **`else undo`** first runs the blocks of all tasks of its event, and then takes everything back, also what they changed. What they told a plugin stays.
- **A block that has a bug** changes nothing, and the others run all the same. A block can't pause, so nothing ever waits for one.

**`wait(until: ..)`** is a loop in the function: it looks, and when the condition isn't true it asks the engine to be woken. The engine counts the changes of all cells.
- When a task comes to rest and something changed since a waiting one last looked, the one that waits longest looks again. Then the next one does, and it sees what the one before changed.
- A look costs its event no steps. So many that wait for the same thing don't use up each other's.
- An event or an answer that comes in between waits until all have looked.

**Sources with inputs**, such as `seats(bus)`. **Each set of inputs has a small scope of its own**, inside the scope where the source is
declared. Its key is the inputs. Its value, age, error and fetch belong to it, so the rules for scopes and answers do the rest:
an answer for bus 5 never reaches bus 6 (`inputs_apart`). It differs from other scopes in three ways:
- **Many are open at once.** Opening one closes no other. The same inputs find the same one.
- **It leaves the screen:** its own fetch is cancelled, and no other (`input_leaves`). What it holds stays, so coming back shows no empty
  page (`input_kept`).
- **It's forgotten later.** After one leaves, the 32 that left last are kept. When the phone is short of memory, none is. A forgotten
  one is closed: its state goes, and an old answer is dropped, also when the same inputs are shown again (`input_late`). What a
  screen shows, or a task still fetches, is never forgotten (`input_busy`).

An event may ask for one that no screen shows. It counts as left from then on. Reading the value of inputs that nobody asked for
gives the empty value and makes nothing (`input_read`). When the scope around it closes, all of them go.

**First values.** A new scope gets them before anyone sees it (`first_each`). They aren't a change of the event: nothing takes them back. When one
has a bug, the scope doesn't open, and the event that wanted it ends with that bug (`first_bug`). A new version gives them to the states that
are new or have another type, and the others keep what they hold (`first_load` `first_type`). With two versions open, the newest one says
what a state starts with, also when it gives none.

**Starts with `after`.** When a task comes to a pause or an end and something changed, all of them have to run, once in each open scope of their kind.
- They come before any other event or answer (`after_changes`).
- Each runs once at a time. One that still waits runs again when it's over, once for all changes (`after_once`).
- Taking back what others may have seen before a pause is a change too (`after_undo`).
- What they change themselves, or what a task that they start changes, starts none again. So there is no circle.

**What the engine does by itself.** It begins an `every` again and looks after the [sources](sources.md), only when no task runs.
- What it sets isn't part of any event, so nothing takes it back (`set_stays`). It can set it while an `after` has to run, which then sees it.
- It cancels a fetch only when no `get()` waits for it (`get_waits`).
- An `every` that waits for its next turn needs no old version. A swap stops it, and it begins again in the new code (`every_rests`).
- `forget` closes the place for some inputs, as if it had left long ago, whatever shows it (`forget_one`).

**Screens.** `go`, `ask` and `back` count when the task comes to a pause or its end. After a bug or `else undo` they never happened, also when the bug is
a `single fn` of a scope that is closed. What comes after an `undo` counts again (`undo_tells`).
- Whoever asked a page waits for a call like any other. The page that closes gives the answer, and the task goes on in its turn.
- `back` closes the page that its event came from. When that one is gone, nothing closes (`back_late`).
- A question whose asker was stopped stays until the next drawing, which closes it (`question_has_asker`).
- An `after` can ask again each time that its question closes, if that also makes what it reads change. Each frame still ends, because the engine draws
  only a few rounds for one, and the app hears taps in between. So this is a mistake in the app that the engine survives. The random apps say `draws on`
  for it on both sides, and end there.

**Cleanup.** It starts from state, registers and answers of all tasks, inputs of `single fn`, **and the notes**: their cells and
their old values. Otherwise an undo brings back somebody else's record (`notes_are_roots`).

## What a note holds

Two quick likes from 10 show 12. When the first fails, 11 is right, whatever comes first. So a `+=` or `-=` notes what it added, and taking
back works the rest out again, without what is taken back:

| Order | Without the first like |
|---|---|
| 10, `+= 1`, `+= 1` | 10, `+= 1`: 11 |
| 10, `+= 1`, `= 5` | 5. A `=` says what it is now, whatever was there |
| 10, `= 5`, `+= 1` | 10, `+= 1`: 11 |

| Question | Decision | Why |
|---|---|---|
| What counts as an addition? | `+=` and `-=` on an `int`, `num`, `duration` or `time` that is a state or a field of a record | `x = x + 1` says what `x` is now. `*=` is rare, and can't be put in another order. An item, as in `counts["a"] += 1`, is a change of the whole list or map, which is one value |
| `x += f()`, and `f` waits | `x` is read after `f`, in the same step as it is set | Read before, the sum would lose what others added in between, also without any `undo` |
| Several changes of one event to one field between two pauses | One note. Additions are added up. With a `=` among them, the note is one of a `=` | Nothing takes back only a part of them |
| Events that ended well | Those next to each other, for one cell, become one note. It goes with the last older one | So a like that waits for an hour keeps no more notes than there are events that wait |
| A sum that is too large while taking back | It stops at the largest or smallest `int` | The event that is taken back can do nothing about it, and neither can the others. A bug would belong to nobody |
| `num` | It's added up again, never subtracted, so 0.1 `+= 0.2` goes back to 0.1 and not to 0.10000000000000003. Only when several additions became one note can the last digit differ | a + b - b isn't always a |
| A source brings an answer in between | It stays, and `undo` doesn't touch the fields that it brought | The server knows whether it counted the like. Taking 1 from its answer could be wrong, and the next refresh would show it |
| A bug | The same rule for what the event changed since its last pause | One rule |
| `together`, and a part that ends | Its notes go to the event around it as they are | `else undo` takes back the whole event |
| `single fn` | As an event. Its additions are its own, also when several wait for it | It runs once, so it added once |
| A scope closes | An event that waits in it is stopped, and what it added elsewhere stays. The cells of the scope are gone, and nothing goes back to them | As before |

**What it costs.** An addition is one instruction in place of a read, a sum and a write. A note is as large as before.

## An edit on the phone

`tools/android-edit app.drip` shows an app on the emulator and looks at the files in its folder. After each edit it builds the app and sends the module to the
[demo](../android/demo/Edits.kt), which gives it to [`Engine.edit`](../android/engine/Engine.kt). The engine swaps it as above: state, saved values, open pages and
what is typed stay, and tasks that wait are stopped.

| Decision | Reason |
|---|---|
| Neither `fn main()` nor `on App.active` runs again | The app is open already, and a second first screen would hide what the developer looks at. So a change in `main` shows after the next start |
| An edit that doesn't build never reaches the phone, and a damaged module changes nothing | The app stays as it was |
| An engine with [updates](release.md) takes no edit | Nobody signed it. The refusal is in Rust, so no mistake in the Kotlin of an app opens a way around the signature |
| Only the demo asks the computer, and only when it was started with the port. The library takes an edit only when it was built with `EDITS=1` | An app for the store has no code that could run a script nobody signed, and is 12 kB smaller |
| What a new plugin in Kotlin or Rust does needs `tools/apk` | Native code can't be swapped |

## Proved, for every module and every order of steps

| What | Theorem |
|---|---|
| A step changes state only in the scopes of its task, or drops state that is gone. A task's step doesn't depend on other scopes | `changes_own` `reads_own` |
| When the engine sets a state, no other one changes | `sets_one` |
| An answer that nobody waits for changes nothing, at any later time: a second one, an old run, a closed scope | `late_answer` `answered` `closed_answer` |
| A closed scope never comes back, also with the same key | `closed_stays` |
| A task goes on in the version it began in, and that code is there | `same_code` `code_there` |
| At most two versions. Between events, the older one has a task. Both give each state the same type | `two_versions` `old_code_is_used` `versions_agree` |
| Never two fetches of one source, or two runs of one `single fn`, in one scope | `one_run` |
| The rule for undo, also for what was added. Two likes from 10 of which one fails make 11, in every order | `state_is_history` `undo_leaves_others` `one_like_stays` `set_and_added` |
| While a part is there, the task around it waits for its parts, in the same scopes and version. When a task goes on, none is left | `waits_for_parts` `parts_are_over` |
| `else undo` leaves nothing that the event or any of its parts ever wrote. One in a part goes outwards | `undo_is_whole` `undo_goes_out` |
| After `undo` nothing of the event is left, and the task goes on | `undo_goes_on` |
| While a start with `after` has to run and can, every other step changes nothing, but for what the engine does by itself | `after_is_first` |
| When a task comes to a pause or an end and something changed, all of them have to run | `changes_are_seen` |
| What a start with `after` changes, or a task that it starts, makes none of them run | `quiet_starts_none` `quiet_passes_on` `after_is_quiet` |
| Each set of inputs has one place. What a task for one of them does never reaches another | `one_input` `input_stays_apart` |
| Forgetting stops no task. What a screen shows stays, and so do those that left last | `forget_stops_nobody` `forget_keeps` |
| With cleanup or without it, the outside sees the same | `cleanup_unseen` |
| All of this is true with the time too, whatever comes from outside. An `after` or `every` never runs twice at once in a scope | `alive_reached` `one_on` |
| The engine fetches by itself only what a screen shows right now, that has nothing or something old, and that has waited after a failure. Only a fetch that a new version stopped begins again without that | `look_begins` |
| After a failure it waits a random time, at least half of the full wait and never longer than that | `delay_between` |
| All of this is true with pages too | `lives_reached` |
| When everything waits, the page is open for each task that waits for one. So no asker is forgotten | `asker_has_page` |
| After drawing, somebody waits for each question that is open | `question_has_asker` |
| `back` from a page that is gone closes nothing | `back_late` |

## Not proved, or not in the model

- That the Rust engine does this. The traces below test it.
- That every task ends. A call may never be answered, and a `single fn` can wait for itself.
- That starts with `after` come to an end. One can wait for ever, or start a `single fn` that does.
- That `loading` always says whether a source is fetched, and that what is shown is fetched in the end. The orders below test both.
- Answers in Drip to what was told.
- `always` and `wait(until: ..)`. Tests of the engine and of whole apps cover the rules above.
- First values that a source with inputs has, and saying that a new version has a bad one. In the model each first value is a number or a bug.
- What is on a page besides its buttons and the sources of the app that it shows: toasts, fields, lists, and views inside others.
- That a page under another one fetches nothing. The random apps test it.
- Sources whose fetch stays connected, and what an app in the background does with them.
- Merging lists by `key`, `saved`, `on x.changed`, state of views, and limits on time and memory.
- That a value has the type of its state. Only that no two loaded versions disagree about it, and that a changed one starts at 0.
- How long an `every` waits. In the model it asks for something first, and the answer comes at any time. [Time](events.md#time) has the rules.
- What `Forget` removes from the phone. The model has no phone that keeps something.
- That no more than the wanted number stay after forgetting. The traces test it.
- Records belong to no scope. `reads_own` and `changes_own` are about state, not about the fields of records.

## Traces

`drip-live orders` runs all 720 orders of the six steps in the plan, for a new version with the same state (`same`), with another
type while developing (`other`) and in a released app (`released`). Each step runs until all tasks wait. A second, much simpler
calculation says what has to be on the screen. All 2,160 are right.

It also runs all 720 orders of these steps for an event with two parts: it starts, each part gets its answer, a new version comes, the
account closes, and another event writes the same state. The second answer is good, fails (`fails`), or is undone around the parts
(`undone`) or in its part (`inside`). All 2,880 are right.

And it runs all 5,040 orders of seven steps for a source with one input: a screen shows it for 5 and for 6, both answers come, each
leaves, 5 comes back, and one step ends some. That one forgets all that nobody shows (`none`), or all but one (`one`), or closes the account
(`close`). All 15,120 are right.

And it runs all 5,040 orders of seven steps for a source that is old after a minute, next to an `every`: a screen shows it, no screen does, its answer
comes, `expire()`, a minute passes, a new version comes, and the `every` has its turn. All answers are good (`good`), or the first one fails (`fails`).
All 10,080 are right.

And it runs all 120 orders of five steps for a source that maybe only one version has: an event starts that waits for it with `get()`, another one does,
the first call of both gets its answer, the fetch gets its own, and a new version comes. Both versions have the source (`both`), or only the `old` or
the `new` one. All 360 are right.

And it runs all 5,040 orders of seven steps for a page that is a question: an event of the account asks it, one button answers, another one answers after a
request, that request gets its answer, the phone goes back, the account closes, and all is drawn. Every step is drawn (`each`), or only the last one named
(`rare`), so that taps and answers come before the window knows. All 10,080 are right.

Each trace is a line with its order, then one for each step:

`switch: began 8 7, cancel 6, ended 5 stopped, closed 4 | code 7 | tasks - | 1.12=(9 0) 9.10=0`

After the name come the outputs in order, the loaded versions, newest first, the waiting tasks as `task@version`, and state as
`scope.name=value`. A record is its fields 20 and 21, and `-` is nothing. Outputs: `began task version`, `start call effect input`,
`cancel call`, `dropped call`, `ended task how`, `opened scope`, `closed scope`, `loaded version`, `later`, `joined task`. With a
source or an `every`, the line has all state, how many rows and notes there are, and `next` with the time at which something gets old. With pages, `page` says which view the
window shows, and `leave` that the app was left. Drawing takes numbers in the engine that the model doesn't have, so the traces leave them out. Each app
stands above its orders in [Orders.lean](../model/Orders.lean). `drip-live rules` finds the shortest order that breaks each simpler undo.

## Questions for the owner

| Question | Proposal |
|---|---|
| A scope closes while a like waits that changed state of the app. Nobody hears whether it worked (`stopped_stays`) | The change stays. A warning when an event changes outer state and then waits with `else undo` |
| A `single fn` calls itself, also through others, and waits for ever (`waits_for_itself`) | Doesn't build |
| A `single fn` has a bug, or uses `else undo`. What do its callers get? | A bug stops them too. `else undo` takes back its own changes, counts as a failure, and builds only in a `T!` |
| How many sources with inputs are kept after they leave the screen? | 32 in the whole app. `saved` ones are on the phone anyway |
| `else undo` in one part: only that part, or the whole event (`undo_in_part`)? | The whole event, as in a function that it calls |
| Code outside calls `account.page()`, or keeps `account` and uses it after it closed. Not in the model | While it runs, the task belongs to that scope too. Using a closed one stops the task |
| A state of the app keeps a record of an account, and the next account reads it (`record_outlives`) | Allowed, because the code says so. A warning when it builds |
| An event reads the state of a view that is gone. The spec only speaks of changes | As for a scope: its state stays until the last event that sees it ends |
| `Semester` with the same key in two accounts: are `saved` values apart? | Yes. The keys of all scopes around it are part of the name |
| Events that wait for an `on` when a new version comes | They run in the new code. If the type of their input changed, they are dropped |
