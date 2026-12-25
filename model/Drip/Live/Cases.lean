import Drip.Live

/-! Single orders of steps, each checked by the build. They show what simpler rules get wrong, and what the rules here
don't solve. `docs/live.md` refers to them by name. -/

namespace Drip.Live.Cases

/-! ## Undo

Tasks 1 and 2 both change one cell, such as the likes of a card, which starts at 0. -/

inductive Act where
  | write (task : Nat) (v : Int)
  /-- It fails with `else undo` -/
  | undo (task : Nat)
  | done (task : Nat)
  deriving DecidableEq, Repr

def x : Cell := .slot 1 0

/-- The rule here, with the notes -/
def ours (acts : List Act) : Val :=
  look x (acts.foldl (fun m a => match a with
    | .write task v => m.act (.write task 0 x (.set (.num v)))
    | .undo task => (m.act (.back task 0)).act (.settle task)
    | .done task => m.act (.settle task)) ({} : Mem)).cells

/-- Three simpler rules. Each task remembers what the cell held before its first change, and what it wrote last. -/
inductive Rule where
  /-- The old value goes back. -/
  | all
  /-- It goes back if nobody else wrote since. This is the spec, taken by its word. -/
  | mine
  /-- It goes back if the cell still holds what the task wrote. -/
  | same
  deriving DecidableEq, Repr

structure Simple where
  val : Int := 0
  writer : Nat := 0
  /-- Task, value before, value written -/
  known : List (Nat × Int × Int) := []

def Rule.result (r : Rule) (acts : List Act) : Val :=
  .num (acts.foldl (fun (s : Simple) a => match a with
    | .write task v =>
      let before := (s.known.lookup task).elim s.val (·.1)
      ⟨v, task, (task, before, v) :: s.known⟩
    | .undo task => match s.known.lookup task with
      | some (before, wrote) =>
        if (match r with | .all => true | .mine => s.writer = task | .same => s.val = wrote) then { s with val := before, writer := 0 }
        else s
      | none => s
    | .done _ => s) {}).val

/-- The likes that another event wrote are lost. -/
theorem all_loses : let acts := [.write 1 1, .write 2 2, .undo 1]
    Rule.all.result acts = .num 0 ∧ ours acts = .num 2 := by decide

/-- Two likes without network. Both fail, and the first one stays for good. -/
theorem mine_leaves : let acts := [.write 1 1, .write 2 2, .undo 1, .undo 2]
    Rule.mine.result acts = .num 1 ∧ ours acts = .num 0 := by decide

/-- A pin: the task sets 1, the server's answer says 1 too, then the request times out. The answer is a change, though
the value is the same. -/
theorem same_forgets : let acts := [.write 1 1, .write 2 1, .undo 1]
    Rule.same.result acts = .num 0 ∧ ours acts = .num 1 := by decide

/-- One note for each cell isn't enough. Undoing 1 gives what 2 wrote, and undoing 2 as well gives the start. -/
theorem many_notes : let acts := [.write 1 1, .write 2 2, .write 1 3]
    Rule.mine.result (acts ++ [.undo 1]) = .num 0 ∧ ours (acts ++ [.undo 1]) = .num 2 ∧
      ours (acts ++ [.undo 1, .undo 2]) = .num 0 := by decide

/-- A note for the event's first change only isn't enough either. It writes 1, waits, writes 2 and has a bug: back to 1,
which was there when it waited. -/
theorem bug_after_pause : look x ((((({} : Mem).act (.write 1 0 x (.set (.num 1)))).act (.write 1 1 x (.set (.num 2)))).act (.back 1 1))).cells
    = .num 1 := by decide

/-- What a value was worked out from isn't followed. Two likes with `likes = likes + 1`, only the first fails: 2 stays, not 1. -/
theorem not_followed : ours [.write 1 1, .write 2 2, .undo 1, .done 2] = .num 2 := by decide

/-- A step of a like: `+= 1`, `= 5`, and how it ends -/
inductive Like where
  | like (task : Nat)
  | set (task : Nat)
  | fails (task : Nat)
  | works (task : Nat)
  deriving DecidableEq, Repr

def counted (steps : List Like) : Mem :=
  steps.foldl (fun m a => match a with
    | .like task => m.act (.write task 0 x (.add 1))
    | .set task => m.act (.write task 0 x (.set (.num 5)))
    | .fails task => (m.act (.back task 0)).act (.settle task)
    | .works task => m.act (.settle task)) { cells := [(x, .num 10)] }

/-- Two likes from 10, and one fails: 11, whichever it was and whoever hears first. A note is left only while a task can go back. -/
theorem one_like_stays : ∀ ends ∈ [[Like.fails 1, .works 2], [.works 2, .fails 1], [.works 1, .fails 2], [.fails 2, .works 1]],
    look x (counted ([.like 1, .like 2] ++ ends)).cells = .num 11 ∧ (counted ([.like 1, .like 2] ++ ends)).notes = [] := by decide

/-- With what was set in between, that stays. Below what was set and then added to, what others added stays. -/
theorem set_and_added : look x (counted [.like 1, .set 2, .like 3, .fails 1]).cells = .num 6 ∧
    look x (counted [.set 1, .like 1, .like 2, .fails 1]).cells = .num 11 := by decide

/-- A record that only a note still knows. Cutting it off would leave the note with somebody else's record. -/
theorem notes_are_roots :
    let m := ((({ rows := 1 } : Mem).act (.write 1 0 x (.set (.row 0)))).act (.settle 1)).act (.write 2 0 x (.set (.num 0)))
    m.canCut 0 = false ∧ (m.act (.settle 2)).canCut 0 = true := by decide

/-- What a part changed isn't final when the part ends. Task 1 sets 1, and its part 2 sets 2 and ends. If the notes of 2 went
with it, `else undo` of 1 would leave the 2 for good. -/
theorem part_settles : let m := (({} : Mem).act (.write 1 0 x (.set (.num 1)))).act (.write 2 0 x (.set (.num 2)))
    look x ((m.act (.settle 2)).act (.back 1 0)).cells = .num 2 ∧ look x ((m.act (.give 2 1 0)).act (.back 1 0)).cells = .num 0
    := by decide

/-! ## The engine -/

/-- All of a task's steps, those of each `after`, and those of the tasks that can go on -/
def settled : Nat → Engine → List Step
  | 0, _ => []
  | n + 1, e =>
    if e.control.running.isSome || e.control.nextAfter.isSome then .go :: settled n (e.step .go).1
    else match e.control.tasks.find? fun t => match t.wait with | .got _ => true | _ => false with
      | some t => .wake t.id :: settled n (e.step (.wake t.id)).1
      | none => []

def full (e : Engine) : List Step → List Step
  | [] => []
  | s :: rest => let e := (e.step s).1; let more := settled 40 e; s :: more ++ full (e.run more) rest

/-- The steps from outside, each run to its end -/
def after (m : Module) (steps : List Step) : Engine := (Engine.begin m).run (full (Engine.begin m) steps)
def seen (m : Module) (steps : List Step) : List Out := (Engine.begin m).shown (full (Engine.begin m) steps)
def state (e : Engine) (scope name : Nat) : Val := look (.slot scope name) e.mem.cells

/-- State 5 of the app. Function 1 asks twice, one after the other, and adds up nothing: it keeps the second answer. -/
def asks : Module := ⟨[⟨0, 5, 0⟩], [(1, [.call 1 0 0 false, .call 2 0 0 false, .write 0 5 2, .done 0])], [], [], [], [], []⟩

/-- The first answer comes twice. Scope and run are the same for both calls, so only the call's own number tells that
the second one is old. -/
theorem answer_twice : seen asks [.event 1 1 0, .answer 3 (some 7), .answer 3 (some 7)]
    = [.began 2 0, .start 3 0 (some 0), .start 4 0 (some 0), .dropped 3] := by decide

/-- The same module, where state 5 has another type -/
def asksText : Module := ⟨[⟨0, 5, 1⟩], asks.funs, [], [], [], [], []⟩

/-- State changes its type while a task waits that would write the old one. A released app keeps the old version. -/
theorem type_waits : seen asks [.event 1 1 0, .load asksText false] = [.began 2 0, .start 3 0 (some 0), .later] := by decide

/-- While developing, the task is stopped first. -/
theorem type_now : seen asks [.event 1 1 0, .load asksText true, .answer 3 (some 7)]
    = [.began 2 0, .start 3 0 (some 0), .cancel 3, .ended 2 .stopped none, .loaded 4, .dropped 3] := by decide

/-- Accounts are scopes of kind 1 with state 6. Function 1 waits, then opens one and writes there. -/
def opens (ty : Nat) : Module := ⟨[⟨1, 6, ty⟩], [(1, [.call 1 0 0 false, .enter 0 1 1, .done 0])], [], [], [], [], []⟩

/-- No account is open when the type changes, so comparing with open scopes finds nothing. But the old code is about to
open one. So the code is compared, not the state that is there. -/
theorem compare_code : seen (opens 0) [.event 1 1 0, .load (opens 1) false] = [.began 2 0, .start 3 0 (some 0), .later]
    := by decide

/-- A third version waits too, as long as tasks need both others. -/
theorem third_version :
    seen asks [.event 1 1 0, .load asks false, .event 1 1 0, .load asks false, .answer 3 none, .answer 6 (some 1),
        .answer 7 (some 1), .load asks false]
      = [.began 2 0, .start 3 0 (some 0), .loaded 4, .began 5 4, .start 6 0 (some 0), .later, .start 7 0 (some 0),
        .start 8 0 (some 0), .ended 2 .done (some 0), .loaded 9] := by decide

/-- State 5 is a source, fetched by the function with its name. -/
def source : Module := ⟨[⟨0, 5, 0⟩], [(5, [.call 1 0 0 false, .done 1])], [], [], [], [], []⟩

/-- Its screen goes away and comes back. The answer to the first fetch comes last, and changes nothing. -/
theorem old_fetch : let steps := [.refresh 1 5, .leave 1 5, .refresh 1 5, .answer 5 (some 8), .answer 3 (some 7)]
    seen source steps = [.began 2 0, .start 3 0 (some 0), .cancel 3, .ended 2 .stopped none, .began 4 0, .start 5 0 (some 0),
      .ended 4 .done (some 8), .dropped 3] ∧ state (after source steps) 1 5 = .num 8 := by decide

/-- A refresh joins a fetch of the same version. After an update it starts again with the new code. -/
theorem fetch_again : seen source [.refresh 1 5, .refresh 1 5, .load source false, .refresh 1 5]
    = [.began 2 0, .start 3 0 (some 0), .joined 2, .loaded 4, .cancel 3, .ended 2 .stopped none, .began 5 4,
      .start 6 0 (some 0)] := by decide

/-- The new version has no state 5 any more. The old task still writes it, and it goes with the old code. -/
theorem removed_state : let steps := [.event 1 1 0, .load ⟨[], [], [], [], [], [], []⟩ false, .answer 3 (some 7)]
    let e := after asks steps
    e.control.declared 1 5 = true ∧ (after asks (steps ++ [.answer 5 (some 8)])).control.declared 1 5 = false := by decide

/-- An event of an account changes state of the app and waits. The account closes. The change stays, though nobody will
ever know whether the request went through. -/
def likes : Module := ⟨[⟨0, 5, 0⟩],
  [(1, [.enter 0 1 1, .done 0]), (2, [.num 1 1, .write 1 5 1, .call 2 0 0 true, .done 0]), (3, [.exit 0 1, .done 0])], [], [], [], [], []⟩
theorem stopped_stays : state (after likes [.event 1 1 0, .event 3 2 0, .event 1 3 0]) 1 5 = .num 1 := by decide

/-- Function 1 calls `single fn` 2, which asks for something. -/
def shares : Module := ⟨[], [(1, [.single 1 2 0 0 false, .done 1]), (2, [.call 1 0 0 false, .done 1])], [], [], [], [], []⟩

/-- Two callers in one version share a run. -/
theorem single_joins : seen shares [.event 1 1 0, .event 1 1 0, .answer 4 (some 7)]
    = [.began 2 0, .began 3 0, .start 4 0 (some 0), .began 5 0, .joined 3, .ended 3 .done (some 7),
      .ended 2 .done (some 7), .ended 5 .done (some 7)] := by decide

/-- After an update the second caller waits for its turn, because the old function may give another type. -/
theorem single_waits : seen shares [.event 1 1 0, .load shares false, .event 1 1 0, .answer 4 (some 7), .answer 8 (some 9)]
    = [.began 2 0, .began 3 0, .start 4 0 (some 0), .loaded 5, .began 6 5, .ended 3 .done (some 7), .ended 2 .done (some 7),
      .began 7 5, .start 8 0 (some 0), .ended 7 .done (some 9), .ended 6 .done (some 9)] := by decide

/-! ### Several things at once

State 5 is changed around the parts, and 6 and 7 in them. Function 1 has parts 2 and 3, and each asks for something. -/

def splits (undo : Bool) (two three : List Ins) : Module := ⟨[⟨0, 5, 0⟩, ⟨0, 6, 0⟩, ⟨0, 7, 0⟩],
  [(1, [.num 1 1, .write 0 5 1, .together 2 [(2, 0), (3, 0)] undo, .write 0 5 2, .done 3]), (2, two), (3, three), (4, single)], [], [], [], [], []⟩
where single : List Ins := [.call 1 4 0 false, .done 1]

/-- It sets its state to 1, asks, sets it to the answer, and ends. -/
def part (name : Nat) (undo : Bool) : List Ins :=
  [.num 1 1, .write 0 name 1, .call 1 name 0 undo, .write 0 name 1, .done 1]
/-- A part whose function fails with its call -/
def fails (name : Nat) : List Ins := [.num 1 1, .write 0 name 1, .call 1 name 0 false, .fail]
def three (e : Engine) : Val × Val × Val := (state e 1 5, state e 1 6, state e 1 7)

/-- All start at once. The one around them goes on when the last one is over. -/
theorem parts_all : seen (splits false (part 6 false) (part 7 false)) [.event 1 1 0, .answer 6 (some 9), .answer 5 (some 8)]
    = [.began 2 0, .began 3 0, .began 4 0, .start 5 6 (some 0), .start 6 7 (some 0), .ended 4 .done (some 9),
      .ended 3 .done (some 8), .ended 2 .done (some 8)] := by decide

/-- The first one fails. The other is cancelled before the one around them goes on, so it can't change anything later. -/
theorem parts_fail : seen (splits false (part 6 false) (fails 7)) [.event 1 1 0, .answer 6 none, .answer 5 (some 8)]
    = [.began 2 0, .began 3 0, .began 4 0, .start 5 6 (some 0), .start 6 7 (some 0), .ended 4 .failed none, .cancel 5,
      .ended 3 .stopped none, .ended 2 .done (some 0), .dropped 5] := by decide

/-- What the parts changed stays when one fails and the event goes on, as after a function that fails. With `else undo` all
of it goes back, also from the part that was over and from the one that was cancelled. -/
theorem parts_undo : let steps := [.event 1 1 0, .answer 6 none]
    three (after (splits false (part 6 false) (fails 7)) steps) = (.num 0, .num 1, .num 1) ∧
    three (after (splits true (part 6 false) (fails 7)) steps) = (.num 0, .num 0, .num 0) ∧
    three (after (splits true (fails 6) (part 7 false)) [.event 1 1 0, .answer 6 (some 9), .answer 5 none])
      = (.num 0, .num 0, .num 0) := by decide

/-- `else undo` in a part. If only that part went back and the others heard of a failure, the 1 in state 5 would stay, or
whatever stands after `else` would go on. The event is one: all of it goes back, and it's over. -/
theorem undo_in_part : let steps := [.event 1 1 0, .answer 6 none]
    three (after (splits false (part 6 false) (part 7 true)) steps) = (.num 0, .num 0, .num 0) ∧
    seen (splits false (part 6 false) (part 7 true)) steps = [.began 2 0, .began 3 0, .began 4 0, .start 5 6 (some 0),
      .start 6 7 (some 0), .ended 4 .undone none, .cancel 5, .ended 3 .stopped none, .ended 2 .undone none] := by decide

/-- A bug in a part ends the event. Only what this part changed since it waited goes back. -/
theorem bug_in_part : let bug := [.num 1 1, .write 0 7 1, .call 1 7 0 false, .write 0 7 1, .bug]
    let e := after (splits true (part 6 false) bug) [.event 1 1 0, .answer 6 (some 9)]
    three e = (.num 1, .num 1, .num 1) ∧ e.control.tasks = [] := by decide

/-- Part 2 calls `single fn` 4, and another event joins that run. Part 3 fails, but the run isn't a part: it goes on, and the
other event gets its answer. If the run were the part itself, it would be cancelled. -/
theorem part_shares : seen { splits false [.single 1 4 0 0 false, .done 1] (fails 7) with
      funs := (splits false [.single 1 4 0 0 false, .done 1] (fails 7)).funs ++ [(8, [.single 1 4 0 0 false, .done 1])] }
      [.event 1 1 0, .event 1 8 0, .answer 6 none, .answer 7 (some 9)]
    = [.began 2 0, .began 3 0, .began 4 0, .began 5 0, .start 6 7 (some 0), .start 7 4 (some 0), .began 8 0, .joined 5,
      .ended 4 .failed none, .ended 3 .stopped none, .ended 2 .done (some 0), .ended 5 .done (some 9),
      .ended 8 .done (some 9)] := by decide

/-- Both parts call the same `single fn`, so one run answers both. -/
theorem parts_join : let call := [.single 1 4 0 0 false, .done 1]
    seen (splits false call call) [.event 1 1 0, .answer 6 (some 9)]
    = [.began 2 0, .began 3 0, .began 4 0, .began 5 0, .joined 5, .start 6 4 (some 0), .ended 5 .done (some 9),
      .ended 3 .done (some 9), .ended 4 .done (some 9), .ended 2 .done (some 9)] := by decide

/-- Parts inside a part: function 1 has parts 2 and 3, and 2 has 4 and 5. When 5 fails, only 4 is cancelled. The answer of 2
says so, and 3 goes on. -/
def nests : Module := ⟨[], [(1, [.together 2 [(2, 0), (3, 0)] false, .done 3]), (2, [.together 2 [(4, 0), (5, 0)] false, .done 2]),
  (3, [.call 1 3 0 false, .done 1]), (4, [.call 1 4 0 false, .done 1]), (5, [.call 1 5 0 false, .fail])], [], [], [], [], []⟩
theorem parts_inside : seen nests [.event 1 1 0, .answer 9 none, .answer 7 (some 7)]
    = [.began 2 0, .began 3 0, .began 4 0, .began 5 0, .began 6 0, .start 7 3 (some 0), .start 8 4 (some 0),
      .start 9 5 (some 0), .ended 6 .failed none, .cancel 8, .ended 5 .stopped none, .ended 3 .done (some 0),
      .ended 4 .done (some 7), .ended 2 .done (some 0)] := by decide

/-- Function 1 closes an account in the middle. All parts there stop with the event, and what they asked for is cancelled. -/
def splitsIn : Module := ⟨[⟨0, 5, 0⟩, ⟨1, 6, 0⟩], [(1, [.enter 0 1 1, .done 0]), (2, [.exit 0 1, .done 0]),
  (3, [.together 2 [(4, 0), (5, 0)] true, .done 3]), (4, [.num 1 1, .write 1 5 1, .call 1 4 0 true]), (5, [.call 1 5 0 false])], [], [], [], [], []⟩
theorem parts_close : let steps := [.event 1 1 0, .event 3 3 0, .event 1 2 0, .answer 7 none]
    seen splitsIn steps = [.began 2 0, .opened 3, .ended 2 .done (some 0), .began 4 0, .began 5 0, .began 6 0,
      .start 7 4 (some 0), .start 8 5 (some 0), .began 9 0, .ended 4 .stopped none, .cancel 7, .ended 5 .stopped none,
      .cancel 8, .ended 6 .stopped none, .closed 3, .ended 9 .done (some 0), .dropped 7] ∧ state (after splitsIn steps) 1 5 = .num 1 := by decide

/-- After an update the parts, and then the one around them, go on in the old code. It goes with the last of them. -/
theorem parts_load : let old := splits false (part 6 false) (part 7 false)
    let steps := [.event 1 1 0, .load old false, .answer 6 (some 9), .answer 5 (some 8)]
    seen old steps = [.began 2 0, .began 3 0, .began 4 0, .start 5 6 (some 0), .start 6 7 (some 0), .loaded 7,
      .ended 4 .done (some 9), .ended 3 .done (some 8), .ended 2 .done (some 8)] ∧
      (after old steps).control.code.map (·.1) = [7] := by decide

/-! ## Sources with inputs

Source 7 with one input, such as `seats(bus)`. Each set of inputs has a scope of kind 2, whose key is the input. -/

def seats : Module := ⟨[⟨0, 5, 0⟩, ⟨2, 7, 0⟩], [(7, [.call 1 7 0 false, .done 1]),
  (1, [.peek 1 0 2 5 7, .peek 2 0 2 6 7, .write 0 5 1, .done 2])], [], [], [], [], []⟩

/-- Two buses are on the screen, and the answers come in the other order. Each goes to its own. -/
theorem inputs_apart : let steps := [.entry 1 2 5 true, .refresh 2 7, .entry 1 2 6 true, .refresh 5 7, .answer 7 (some 60), .answer 4 (some 50)]
    seen seats steps = [.opened 2, .began 3 0, .start 4 7 (some 5), .opened 5, .began 6 0, .start 7 7 (some 6),
      .ended 6 .done (some 60), .ended 3 .done (some 50)] ∧
    state (after seats steps) 2 7 = .num 50 ∧ state (after seats steps) 5 7 = .num 60 := by decide

/-- The simpler rule: one value for the source, and state 8 says which bus it's for. The second refresh joins the fetch for bus 5,
so bus 6 shows the seats of bus 5. -/
def seatsOnce : Module := ⟨[⟨0, 7, 0⟩, ⟨0, 8, 0⟩], [(1, [.write 0 8 0, .done 0]), (7, [.read 1 0 8, .call 1 7 1 false, .done 1])], [], [], [], [], []⟩
theorem input_shared : let steps := [.event 1 1 5, .refresh 1 7, .event 1 1 6, .refresh 1 7, .answer 4 (some 50)]
    seen seatsOnce steps = [.began 2 0, .ended 2 .done (some 5), .began 3 0, .start 4 7 (some 5), .began 5 0,
      .ended 5 .done (some 6), .joined 3, .ended 3 .done (some 50)] ∧
    state (after seatsOnce steps) 1 8 = .num 6 ∧ state (after seatsOnce steps) 1 7 = .num 50 := by decide

/-- Another simpler rule: as with other scopes, the next key closes the one before. Two rows of a list would cancel each other. -/
def seatsTurns : Module := ⟨[⟨2, 7, 0⟩], [(1, [.enter 0 2 5, .done 0]), (2, [.enter 0 2 6, .done 0]), (7, [.call 1 7 0 false, .done 1])], [], [], [], [], []⟩
theorem input_closes : seen seatsTurns [.event 1 1 0, .refresh 3 7, .event 1 2 0]
    = [.began 2 0, .opened 3, .ended 2 .done (some 0), .began 4 0, .start 5 7 (some 0), .began 6 0, .cancel 5,
      .ended 4 .stopped none, .closed 3, .opened 7, .ended 6 .done (some 0)] := by decide

/-- Bus 5 leaves the screen while it's fetched. Only its own fetch is cancelled. -/
theorem input_leaves : seen seats [.entry 1 2 5 true, .refresh 2 7, .entry 1 2 6 true, .refresh 5 7, .leave 2 7, .answer 7 (some 60)]
    = [.opened 2, .began 3 0, .start 4 7 (some 5), .opened 5, .began 6 0, .start 7 7 (some 6), .cancel 4,
      .ended 3 .stopped none, .ended 6 .done (some 60)] := by decide

/-- Bus 5 has its answer, leaves and comes back. If it's forgotten as soon as it leaves (0 kept), the page is empty again. -/
theorem input_kept : let away kept := after seats [.entry 1 2 5 true, .refresh 2 7, .answer 4 (some 50), .leave 2 7, .forget kept, .entry 1 2 5 true]
    state (away 1) 2 7 = .num 50 ∧ (away 1).control.scopes.map (·.num) = [1, 2] ∧
    state (away 0) 2 7 = .num 0 ∧ (away 0).control.scopes.map (·.num) = [1, 6] := by decide

/-- Of two that left, the one that left last is kept, not the one that came last. -/
theorem input_order : (after seats [.entry 1 2 5 true, .entry 1 2 6 true, .leave 3 7, .leave 2 7, .forget 1]).control.scopes.map (·.num)
    = [1, 2] := by decide

/-- An event asks for bus 5, and no screen shows it. It isn't forgotten while it's fetched, or the answer would be lost. -/
theorem input_busy : let steps := [.entry 1 2 5 false, .refresh 2 7, .forget 0, .answer 4 (some 50)]
    seen seats steps = [.opened 2, .began 3 0, .start 4 7 (some 5), .ended 3 .done (some 50)] ∧
    state (after seats steps) 2 7 = .num 50 ∧ (after seats (steps ++ [.forget 0])).control.scopes.map (·.num) = [1] := by decide

/-- Bus 5 is forgotten and shown again. The answer to the first fetch comes now, and it's for a number that is gone. -/
theorem input_late : let steps := [.entry 1 2 5 true, .refresh 2 7, .leave 2 7, .forget 0, .entry 1 2 5 true, .answer 4 (some 50)]
    seen seats steps = [.opened 2, .began 3 0, .start 4 7 (some 5), .cancel 4, .ended 3 .stopped none, .closed 2, .opened 6,
      .dropped 4] ∧ state (after seats steps) 6 7 = .num 0 := by decide

/-- An event reads `seats(5).value` and `seats(6).value`. Nobody ever asked for 6, so it holds nothing, and reading doesn't change that. -/
theorem input_read : let steps := [.entry 1 2 5 true, .refresh 2 7, .answer 4 (some 50), .event 1 1 0]
    state (after seats steps) 1 5 = .num 50 ∧ (after seats steps).control.scopes.map (·.num) = [1, 2] := by decide

/-- A `single fn` that calls itself waits for itself. Nothing but closing its scope ends that. -/
def itself : Module := ⟨[], [(2, [.single 1 2 0 0 false, .done 1]), (1, [.single 1 2 0 0 false, .done 1])], [], [], [], [], []⟩
theorem waits_for_itself : ((after itself [.event 1 1 0]).control.tasks.map fun t => (t.id, t.wait)) = [(2, .run 3), (3, .run 3)]
    := by decide

/-- An event in an account closes the account and goes on: it still sees the state, and nobody sees what it writes. When
it waits, it's stopped, and its call isn't made. -/
def leaves : Module := ⟨[⟨0, 5, 0⟩, ⟨1, 6, 0⟩],
  [(1, [.enter 0 1 1, .done 0]),
   (2, [.num 1 8, .write 0 6 1, .exit 1 1, .read 2 0 6, .write 1 5 2, .call 1 0 0 false, .write 1 5 0, .done 0])], [], [], [], [], []⟩
theorem close_own : let steps := [.event 1 1 0, .event 3 2 0]
    seen leaves steps = [.began 2 0, .opened 3, .ended 2 .done (some 0), .began 4 0, .closed 3, .ended 4 .stopped none] ∧
    state (after leaves steps) 1 5 = .num 8 ∧ (after leaves steps).control.scopes.map (·.num) = [1] := by decide

/-- A record of an account that is kept in state of the app outlives the account, and the next account can read it.
Code has to write that down itself, but nothing stops it. -/
def keeps : Module := ⟨[⟨0, 5, 2⟩, ⟨1, 6, 0⟩],
  [(1, [.enter 0 1 1, .done 0]), (2, [.enter 0 1 2, .done 0]),
   (3, [.make 1, .num 2 8, .set 1 0 2, .write 1 5 1, .done 0]),
   (4, [.read 1 1 5, .get 2 1 0, .write 0 6 2, .done 2])], [], [], [], [], []⟩
theorem record_outlives : state (after keeps [.event 1 1 0, .event 3 3 0, .event 1 2 0, .event 6 4 0]) 6 6 = .num 8 := by decide

/-! ## Undo that goes on, and quit -/

/-- `undo` takes back what was changed before it, also before a pause. What comes after it stays. -/
def undoes : Module := ⟨[⟨0, 5, 0⟩, ⟨0, 6, 0⟩],
  [(1, [.num 1 1, .write 0 5 1, .call 2 0 0 false, .write 0 5 1, .undo, .write 0 6 1, .done 0])], [], [], [], [], []⟩
theorem undo_and_on : let steps := [.event 1 1 0, .answer 3 (some 7)]
    let e := after undoes steps
    (state e 1 5, state e 1 6) = (.num 0, .num 1) ∧ seen undoes steps = [.began 2 0, .start 3 0 (some 0), .ended 2 .done (some 0)]
    := by decide

/-- `undo` in a part takes back what the one around it and the other part changed. The other part isn't stopped, and neither is this
one: `quit` does that. -/
theorem undo_from_part : let steps := [.event 1 1 0, .answer 6 none]
    let on := [.num 1 1, .write 0 7 1, .call 1 7 0 false, .undo]
    three (after (splits false (part 6 false) (on ++ [.num 1 3, .write 0 7 1, .done 0])) steps) = (.num 0, .num 0, .num 3) ∧
    three (after (splits false (part 6 false) (on ++ [.quit])) steps) = (.num 0, .num 0, .num 0) ∧
    (after (splits false (part 6 false) (on ++ [.quit])) steps).control.tasks = [] := by decide

/-- What comes after `undo` counts also when nothing but a page came: it opens, and the event wasn't undone but ended by `quit`. -/
theorem undo_tells : seen ⟨[], [(1, [.num 1 2, .tell .ask 1, .undo, .tell .go 1, .quit]), (2, [.undo, .quit])], [], [], [], [], []⟩
      [.event 1 1 0, .event 1 2 0]
    = [.began 2 0, .told .ask (some 2), .told .go (some 2), .ended 2 .stopped none, .began 3 0, .ended 3 .undone none] := by decide

/-- `quit` alone in a part ends the whole event, and what all of them changed stays. -/
theorem quit_stays : let steps := [.event 1 1 0, .answer 6 none]
    let quits := splits true (part 6 false) [.num 1 1, .write 0 7 1, .call 1 7 0 false, .quit]
    three (after quits steps) = (.num 1, .num 1, .num 1) ∧
    seen quits steps = [.began 2 0, .began 3 0, .began 4 0, .start 5 6 (some 0), .start 6 7 (some 0), .ended 4 .stopped none,
      .ended 2 .stopped none, .cancel 5, .ended 3 .stopped none] := by decide

/-! ## First values -/

/-- State 5 of the app starts with 3. An account has state 6, which starts with 7, and scopes of kind 3 have one whose first value has
a bug. -/
def begins : Module := ⟨[⟨0, 5, 0⟩, ⟨1, 6, 0⟩, ⟨3, 8, 0⟩],
  [(1, [.enter 0 1 1, .done 0]), (2, [.enter 0 3 1, .done 0]), (3, [.num 1 9, .write 0 6 1, .done 0]), (4, [.enter 0 1 2, .done 0])],
  [(0, 5, some 3), (1, 6, some 7), (3, 8, none)], [], [], [], []⟩

/-- Each account starts with the first value, whatever the one before it held. -/
theorem first_each : let steps := [.event 1 1 0, .event 3 3 0, .event 1 4 0]
    let e := after begins steps
    state e 1 5 = .num 3 ∧ state (after begins (steps.take 2)) 3 6 = .num 9 ∧ state e 6 6 = .num 7 := by decide

/-- When a first value has a bug, the scope doesn't open, and the event that wanted it ends with that bug. -/
theorem first_bug : let steps := [.event 1 2 0]
    seen begins steps = [.began 2 0, .ended 2 .bug none] ∧ (after begins steps).control.scopes.map (·.num) = [1] := by decide

/-- A new version brings state 9. It gets its first value, and state 5 keeps what it holds, though its first value is another one
now. -/
theorem first_load : let new : Module := { begins with slots := begins.slots ++ [⟨0, 9, 0⟩], firsts := [(0, 5, some 4), (0, 9, some 2)] }
    let e := after begins [.load new false]
    state e 1 5 = .num 3 ∧ state e 1 9 = .num 2 := by decide

/-- The new version gives state 5 another type, so it starts again, with its new first value. -/
theorem first_type : let new : Module := { begins with slots := [⟨0, 5, 1⟩], firsts := [(0, 5, some 4)] }
    state (after begins [.load new true]) 1 5 = .num 4 := by decide

/-! ## Starts with `after`

Function 9 copies state 5 to state 6. Function 1 sets 5 to 1, asks, and sets it to 2. -/

def watches (undo : Bool) : Module := ⟨[⟨0, 5, 0⟩, ⟨0, 6, 0⟩],
  [(1, [.num 1 1, .write 0 5 1, .call 2 0 0 undo, .num 1 2, .write 0 5 1, .done 0]), (2, [.num 1 1, .done 0]),
   (9, [.read 1 0 5, .write 0 6 1, .done 0])], [], [(0, 9)], [], [], []⟩

/-- It runs at the pause and at the end, and what it changes itself doesn't start it again. The answer comes after it. -/
theorem after_changes : let steps := [.event 1 1 0, .answer 3 (some 7)]
    seen (watches false) steps = [.began 2 0, .start 3 0 (some 0), .began 4 0, .ended 4 .done (some 0), .ended 2 .done (some 0),
      .began 5 0, .ended 5 .done (some 0)] ∧
    state (after (watches false) (steps.take 1)) 1 6 = .num 1 ∧ state (after (watches false) steps) 1 6 = .num 2 := by decide

/-- An event that changes nothing starts none. -/
theorem after_nothing : seen (watches false) [.event 1 2 0] = [.began 2 0, .ended 2 .done (some 0)] := by decide

/-- The change was seen, and then it's taken back. So it runs once more, or state 6 would keep a 1 that never was. -/
theorem after_undo : let steps := [.event 1 1 0, .answer 3 none]
    state (after (watches true) steps) 1 5 = .num 0 ∧ state (after (watches true) steps) 1 6 = .num 0 := by decide

/-- `else undo` in a part. All of the event goes back at once, before function 9 runs, so it sees a 0 and not what the task around the
part changed. -/
theorem after_undo_part : let app : Module := { splits false (part 6 false) (part 7 true) with
      slots := (splits false [] []).slots ++ [⟨0, 8, 0⟩]
      funs := (splits false (part 6 false) (part 7 true)).funs ++ [(9, [.read 1 0 5, .write 0 8 1, .done 1])], afters := [(0, 9)] }
    seen app [.event 1 1 0, .answer 8 none] = [.began 2 0, .began 3 0, .began 4 0, .began 5 0, .ended 5 .done (some 1),
      .start 6 6 (some 0), .began 7 0, .ended 7 .done (some 1), .start 8 7 (some 0), .began 9 0, .ended 9 .done (some 1),
      .ended 4 .undone none, .cancel 6, .ended 3 .stopped none, .began 10 0, .ended 10 .done (some 0), .ended 2 .undone none] := by decide

/-- Function 9 waits here, for as long as its request runs. Two more changes come. It never runs twice at once, and once it's over, it
runs one more time for both. -/
def slowly : Module := ⟨[⟨0, 5, 0⟩], [(1, [.write 0 5 0, .done 0]), (9, [.call 1 9 0 false, .done 0])], [], [(0, 9)], [], [], []⟩
theorem after_once : seen slowly [.event 1 1 1, .event 1 1 2, .event 1 1 3, .answer 4 (some 0), .answer 8 (some 0)]
    = [.began 2 0, .ended 2 .done (some 1), .began 3 0, .start 4 9 (some 0), .began 5 0, .ended 5 .done (some 2),
      .began 6 0, .ended 6 .done (some 3), .ended 3 .done (some 0), .began 7 0, .start 8 9 (some 0),
      .ended 7 .done (some 0)] := by decide

/-! ## What the engine does by itself, and `Forget` -/

/-- `forget seats(5)` closes the place for bus 5 with its fetch, and leaves bus 6 alone. -/
theorem forget_one : let app : Module := { seats with funs := seats.funs ++ [(2, [.forget 0 2 5, .done 0])] }
    seen app [.entry 1 2 5 true, .refresh 2 7, .entry 1 2 6 true, .refresh 5 7, .event 1 2 0, .answer 7 (some 60)]
    = [.opened 2, .began 3 0, .start 4 7 (some 5), .opened 5, .began 6 0, .start 7 7 (some 6), .began 8 0, .cancel 4,
      .ended 3 .stopped none, .closed 2, .ended 8 .done (some 0), .ended 6 .done (some 60)] := by decide

/-- An event forgets bus 5 and reads its seats right after that. They are gone, also in the same run. -/
theorem forget_read : let app : Module := { seats with funs := seats.funs ++ [(4, [.forget 0 2 5, .peek 1 0 2 5 7, .write 0 5 1, .done 1])] }
    let steps := [.entry 1 2 5 true, .refresh 2 7, .answer 4 (some 50), .event 1 4 9]
    seen app steps = [.opened 2, .began 3 0, .start 4 7 (some 5), .ended 3 .done (some 50), .began 5 0, .closed 2, .ended 5 .done (some 0)] ∧
    state (after app steps) 1 5 = .num 0 := by decide

/-- Function 9 is an `every` and waits for its next turn. That needs no old code, or a third version would have to wait for it. -/
theorem every_rests : let app : Module := ⟨[], [(9, [.call 1 9 0 false, .done 0])], [], [], [(0, 9)], [], []⟩
    let steps := [.on 1 9, .on 1 9, .load app false, .on 1 9, .load app false]
    seen app steps = [.began 2 0, .start 3 9 (some 0), .refused, .cancel 3, .ended 2 .stopped none, .loaded 4, .began 5 4,
      .start 6 9 (some 0), .cancel 6, .ended 5 .stopped none, .loaded 7] ∧ (after app steps).control.code.length = 1 := by decide

/-- The engine sets state 5 while an event waits that has set it too. When the event fails, only what it wrote goes back. -/
theorem set_stays : let steps := [.event 1 1 0, .put 1 5 8, .answer 3 none]
    state (after (watches true) (steps.take 2)) 1 5 = .num 8 ∧ state (after (watches true) steps) 1 5 = .num 8 := by decide

/-- Function 1 waits for source 7 with `get()`. So it's fetched to its end, although no screen shows it any more. -/
theorem get_waits : let app : Module := ⟨[⟨0, 7, 0⟩], [(1, [.single 1 7 0 0 false, .done 1]), (7, [.call 1 7 0 false, .done 1])], [], [], [],
      [⟨0, 7, 71, 72, 73, none, none⟩], []⟩
    seen app [.fetch 1 7 none, .event 1 1 0, .leave 1 7, .cancel 1 7, .answer 3 (some 9)]
    = [.began 2 0, .start 3 7 (some 0), .began 4 0, .joined 2, .ended 2 .done (some 9), .ended 4 .done (some 9)] := by decide

/-- An old task waits, and the new version has no source 7 any more. The task calls `get()`: its own code still fetches the source and sets it,
so the starts with `after` run too. If the newest version said what is a source, the task would read a 0. -/
theorem get_removed : let old : Module := ⟨[⟨0, 5, 0⟩, ⟨0, 7, 0⟩],
      [(1, [.call 1 0 0 false, .single 1 7 0 0 false, .read 2 0 7, .write 0 5 2, .done 2]), (7, [.call 1 7 0 false, .done 1])], [], [], [],
      [⟨0, 7, 71, 72, 73, none, none⟩], []⟩
    let new : Module := ⟨[⟨0, 5, 0⟩], [(9, [.done 0])], [], [(0, 9)], [], [], []⟩
    let steps := [.event 1 1 0, .load new false, .answer 3 (some 0), .answer 6 (some 8)]
    seen old steps = [.began 2 0, .start 3 0 (some 0), .loaded 4, .began 5 0, .start 6 7 (some 0), .ended 5 .done (some 8),
      .began 7 4, .ended 7 .done (some 0), .ended 2 .done (some 8), .began 8 4, .ended 8 .done (some 0)] ∧
    state (after old steps) 1 5 = .num 8 := by decide

end Drip.Live.Cases
