import Drip.Live.Cases

/-! `drip-live orders` runs every order of the steps in "Done when" of step 2 of the plan, of an event with two parts, and of
a source with inputs. It prints a trace for each and fails if one is wrong. The Rust engine has to print the same. `drip-live rules` looks for the shortest order that breaks
each of the simpler rules for undo. `drip-live run` runs apps from standard input. The form of a trace is in `docs/live.md`. -/

open Drip.Live

/-! ## The app

The app has state 12, a record. Account is a scope of kind 1 with source 10, a record too. Its field 20 says which
version made it, and field 21 is the answer from the network. -/

def fetch (ver : Int) : List Ins :=
  [.make 1, .num 2 ver, .set 1 20 2, .call 3 7 0 false, .set 1 21 3, .done 1]

def app (ver : Int) (ty : Nat) : Module :=
  { slots := [⟨0, 12, 0⟩, ⟨1, 10, ty⟩]
    funs := [(1, [.enter 0 1 1, .done 0]), (2, [.enter 0 1 2, .done 0]),
      -- One record that stays between two that don't
      (3, [.make 1, .make 2, .num 3 9, .set 2 20 3, .write 0 12 2, .make 1, .done 0]),
      (10, fetch ver)]
    firsts := []
    afters := [] }

/-! ## Cleanup -/

def rowsIn (v : Val) : List Nat := match v with | .row r => [r] | .num _ => []

def Drip.Live.Task.rows (t : Task) : List Nat :=
  t.regs.flatMap rowsIn ++ (match t.job with | .single _ v => rowsIn v | _ => [])
    ++ (match t.wait with | .got (.ok v) => rowsIn v | _ => [])

/-- The rows that something still needs. The notes count. -/
def Drip.Live.Engine.needed (e : Engine) : List Nat := Id.run do
  let k := e.control
  let mut found := (k.running.toList ++ k.tasks).flatMap Task.rows
  for n in e.mem.notes do
    found := found ++ rowsIn n.old ++ (match n.cell with | .field r _ => [r] | _ => [])
  for (c, v) in e.mem.cells do
    if let .slot .. := c then found := found ++ rowsIn v
  for _ in [0:e.mem.rows] do
    for (c, v) in e.mem.cells do
      if let .field r _ := c then if found.contains r then found := found ++ rowsIn v
  return found.eraseDups

/-- Puts the needed rows first, the last one at the start, and cuts off the rest. -/
def Drip.Live.Engine.cleanup (e : Engine) : List Step := Id.run do
  let mut e := e
  let mut steps := []
  let count := e.needed.length
  for place in [0:count] do
    let next := (e.needed.filter (place ≤ ·)).foldl max place
    steps := steps ++ [.move place next]
    e := (e.step (.move place next)).1
  return steps ++ [.cut count]

/-! ## The steps -/

inductive Do where
  | refresh | load | move | switch | reopen | answer
  deriving DecidableEq, Repr

def Do.name : Do → String
  | .refresh => "refresh" | .load => "load" | .move => "move" | .switch => "switch" | .reopen => "reopen" | .answer => "answer"

/-- What the new version is: the same shape, or another one while developing or in a released app -/
inductive Kind where
  | same | other | released
  deriving DecidableEq

def Kind.name : Kind → String
  | .same => "same" | .other => "other" | .released => "released"

structure World where
  engine : Engine
  /-- The first call of the refresh, and the account that made it -/
  call : Option (Nat × Nat) := none

def Drip.Live.Engine.account (e : Engine) : Option Scope := e.control.scopes.find? fun s => s.kind = 1 && s.live

/-- The steps for the engine -/
def World.steps (w : World) (kind : Kind) : Do → List Step
  | .refresh => w.engine.account.toList.map fun s => .refresh s.num 10
  | .load => [.load (app 2 (if kind = .same then 0 else 1)) (kind = .other)]
  | .move => w.engine.cleanup
  | .switch => [.event 1 2 0]
  | .reopen => [.event 1 1 0]
  | .answer => w.call.toList.map fun (call, key) => .answer call (some (100 + key))

/-! ## Text -/

def orDash (parts : List String) (between : String) : String := if parts.isEmpty then "-" else between.intercalate parts

def number : Option Int → String
  | some n => toString n
  | none => "record"

def Drip.Live.Out.text : Out → String
  | .began t v => s!"began {t} {v}"
  | .start c e a => s!"start {c} {e} {number a}"
  | .cancel c => s!"cancel {c}"
  | .dropped c => s!"dropped {c}"
  | .ended t how a => s!"ended {t} " ++ match how with
    | .done => s!"done {number a}" | .failed => "failed" | .undone => "undone" | .bug => "bug" | .stopped => "stopped"
  | .opened s => s!"opened {s}"
  | .closed s => s!"closed {s}"
  | .loaded v => s!"loaded {v}"
  | .later => "later"
  | .joined t => s!"joined {t}"
  | .refused => "refused"
  | .lost => "lost"

def Drip.Live.Engine.value (e : Engine) : Val → String
  | .num n => toString n
  | .row r => s!"({number (look (.field r 20) e.mem.cells).shown} {number (look (.field r 21) e.mem.cells).shown})"

/-- Everything that stands between two events. Row numbers aren't in it. -/
def Drip.Live.Engine.text (e : Engine) : String :=
  let k := e.control
  let slot (s : Scope) := if s.kind = 0 then 12 else 10
  let state := k.scopes.map fun s => s!"{s.num}.{slot s}={e.value (look (.slot s.num (slot s)) e.mem.cells)}"
  s!"code {orDash (k.code.map (toString ·.1)) " "} | tasks {orDash (k.tasks.map fun t => s!"{t.id}@{t.ver}") " "} | {" ".intercalate state}"

/-- One line: what was done, what the outside saw, and what stands after it -/
def World.does (w : World) (name : String) (steps : List Step) : World × List Out × String :=
  let all := Cases.full w.engine steps
  let outs := w.engine.shown all
  let e := w.engine.run all
  ({ w with engine := e }, outs, s!"{name}: {orDash (outs.map (·.text)) ", "} | {e.text}")

/-! ## What has to be true -/

/-- What the user should see, worked out without the engine: which account is open, and which version fetched its courses.
`asked` is the version that has a request on its way for this account. -/
structure Right where
  key : Nat := 1
  ver : Int := 1
  asked : Option Int := none
  shown : Option Int := none

def Right.does (r : Right) (kind : Kind) : Do → Right
  | .refresh => { r with asked := some r.ver }
  | .load => match kind with
    | .same => { r with ver := 2 }
    | .other => { r with ver := 2, asked := none, shown := none }
    | .released => r
  | .move => r
  | .switch => if r.key = 2 then r else { key := 2, ver := r.ver }
  | .reopen => if r.key = 1 then r else { key := 1, ver := r.ver }
  | .answer => if r.asked.isSome then { r with asked := none, shown := r.asked } else r

/-- The engine shows that, and nothing else is open. -/
def Right.isIn (r : Right) (e : Engine) : Bool :=
  let field (v : Val) (name : Nat) := match v with | .row n => look (.field n name) e.mem.cells | _ => .num 0
  let kept := look (.slot 1 12) e.mem.cells
  e.control.scopes.length = 2 && field kept 20 = .num 9 && e.control.tasks.length = r.asked.toList.length &&
  e.control.scopes.any fun s => s.kind = 1 && s.key = r.key &&
    let courses := look (.slot s.num 10) e.mem.cells
    match r.shown with
    | some ver => field courses 20 = .num ver && field courses 21 = .num (100 + r.key)
    | none => courses = .num 0

/-- One order. Gives its lines, and what is wrong with it. -/
def order (kind : Kind) (dos : List Do) : List String × List String := Id.run do
  let mut w : World := { engine := Cases.after (app 1 0) [.event 1 3 0, .event 1 1 0] }
  let mut right : Right := {}
  let mut lines := [s!"{kind.name}: {" ".intercalate (dos.map (·.name))}"]
  let mut wrong := []
  for d in dos do
    let before := w.engine.text
    let old := w.call.isSome && right.asked.isNone
    -- An answer to a request that nobody made yet is nothing.
    if d ≠ .answer || w.call.isSome then right := right.does kind d
    let (next, outs, line) := w.does d.name (w.steps kind d)
    w := next
    lines := lines ++ [line]
    if d = .refresh then
      for o in outs do if let .start call .. := o then w := { w with call := some (call, right.key) }
    if !right.isIn w.engine then wrong := wrong ++ [s!"{d.name} gives the wrong state"]
    if d = .answer && old && w.engine.text ≠ before then wrong := wrong ++ ["an old answer changed something"]
    if d = .move then
      if w.engine.text ≠ before then wrong := wrong ++ ["cleanup can be seen"]
      if w.engine.mem.rows ≠ w.engine.needed.length then wrong := wrong ++ ["cleanup left a row"]
    if outs.contains .lost then wrong := wrong ++ ["code is missing"]
    if w.engine.control.code.length > 2 then wrong := wrong ++ ["too many versions"]
  -- What still waits gets its answer, so that everything ends.
  let rest := w.engine.control.tasks.filterMap fun t => match t.wait with
    | .call c => some (Step.answer c (w.call.map fun c => (100 : Int) + c.2))
    | _ => none
  let (last, outs, line) := w.does "rest" rest
  lines := lines ++ [line]
  if outs.contains .lost then wrong := wrong ++ ["code is missing"]
  if !(right.does kind .answer).isIn last.engine then wrong := wrong ++ ["the end is wrong"]
  if last.engine.control.code.length ≠ 1 then wrong := wrong ++ ["old code is still there"]
  return (lines, wrong)

/-- Each order of a list -/
def orders [DecidableEq α] : Nat → List α → List (List α)
  | 0, _ => [[]]
  | n + 1, xs => if xs.isEmpty then [[]] else xs.flatMap fun x => (orders n (xs.erase x)).map (x :: ·)

/-! ## Several things at once

An event of the account sets state 12 of the app to 1 and has two parts, which set it to 2 and 3 and ask for something. After
them, it sets state 10 of the account to 4. -/

inductive Turn where
  | start | first | second | load | close | other
  deriving DecidableEq, Repr

def Turn.name : Turn → String
  | .start => "start" | .first => "first" | .second => "second" | .load => "load" | .close => "close" | .other => "other"

/-- What the second answer does: it's good, it fails and the event goes on, it fails with `else undo` around the parts, or with
`else undo` in the part -/
inductive Way where
  | good | fails | undone | inside
  deriving DecidableEq

def Way.name : Way → String
  | .good => "good" | .fails => "fails" | .undone => "undone" | .inside => "inside"

def splits (way : Way) : Module :=
  { slots := [⟨0, 12, 0⟩, ⟨1, 10, 0⟩]
    funs := [(1, [.enter 0 1 1, .done 0]), (2, [.exit 0 1, .done 0]), (3, [.num 1 9, .write 0 12 1, .done 0]),
      (4, [.num 1 1, .write 1 12 1, .together 2 [(5, 0), (6, 0)] (way = .undone), .num 1 4, .write 0 10 1, .done 2]),
      (5, [.num 1 2, .write 1 12 1, .call 1 5 0 false, .done 1]),
      (6, [.num 1 3, .write 1 12 1, .call 1 6 0 (way = .inside), if way = .good then .done 1 else .fail])]
    firsts := []
    afters := [] }

/-- What has to be there, worked out without tasks or notes. `without` is state 12 if the event had never been. -/
structure RightSplit where
  opened : Bool := true
  waits : Bool := false
  first : Bool := false
  second : Bool := false
  /-- The new version came while the event waited. -/
  old : Bool := false
  now : Int := 0
  without : Int := 0
  after : Int := 0

def RightSplit.does (r : RightSplit) (way : Way) : Turn → RightSplit
  | .start => if r.opened then { r with waits := true, now := 3 } else r
  | .first => if !r.waits then r else if r.second then { r with waits := false, after := 4 } else { r with first := true }
  | .second =>
    if !r.waits then r else match way with
      | .good => if r.first then { r with waits := false, after := 4 } else { r with second := true }
      | .fails => { r with waits := false, after := 4 }
      | _ => { r with waits := false, now := r.without }
  | .load => { r with old := r.waits }
  | .close => { r with opened := false, waits := false }
  | .other => { r with now := 9, without := 9 }

def RightSplit.isIn (r : RightSplit) (e : Engine) : Bool :=
  let k := e.control
  look (.slot 1 12) e.mem.cells = .num r.now &&
  k.tasks.length = (if r.waits then 3 - r.first.toNat - r.second.toNat else 0) &&
  k.code.length = (if r.waits && r.old then 2 else 1) &&
  match e.account with
  | some s => r.opened && look (.slot s.num 10) e.mem.cells = .num r.after
  | none => !r.opened

def orderSplit (way : Way) (acts : List Turn) : List String × List String := Id.run do
  let mut w : World := { engine := Cases.after (splits way) [.event 1 1 0] }
  let mut right : RightSplit := {}
  let mut calls : List (Nat × Nat) := []
  let mut lines := [s!"{way.name}: {" ".intercalate (acts.map (·.name))}"]
  let mut wrong := []
  let answer (calls : List (Nat × Nat)) (effect : Nat) : List Step := calls.filterMap fun (call, asked) =>
    if asked ≠ effect then none else some (.answer call (if effect = 6 && way ≠ .good then none else some (100 + effect)))
  for a in acts do
    let steps := match a with
      | .start => [Step.event 3 4 0]
      | .first => answer calls 5
      | .second => answer calls 6
      | .load => [.load (splits way) false]
      | .close => [.event 1 2 0]
      | .other => [.event 1 3 0]
    -- An answer to a request that nobody made yet is nothing.
    if !steps.isEmpty then right := right.does way a
    let (next, outs, line) := w.does a.name steps
    w := next
    lines := lines ++ [line]
    for o in outs do if let .start call effect _ := o then calls := calls ++ [(call, effect)]
    if !right.isIn w.engine then wrong := wrong ++ [s!"{a.name} gives the wrong state"]
  -- All answers come, some of them again.
  let (last, _, line) := w.does "rest" (answer calls 5 ++ answer calls 6)
  lines := lines ++ [line]
  if !((right.does way .first).does way .second).isIn last.engine then wrong := wrong ++ ["the end is wrong"]
  if !last.engine.control.tasks.isEmpty then wrong := wrong ++ ["something still waits"]
  if !last.engine.mem.notes.isEmpty then wrong := wrong ++ ["a note is left"]
  return (lines, wrong)

/-! ## Sources with inputs

The account has a source with one input. A screen shows it for 5 and for 6, and `back` shows 5 once more. -/

inductive Show where
  | five | six | answers | leave5 | leave6 | ends | back
  deriving DecidableEq

def Show.name : Show → String
  | .five => "five" | .six => "six" | .answers => "answers" | .leave5 => "leave5" | .leave6 => "leave6" | .ends => "ends" | .back => "back"

/-- What `ends` does: forgets all that nobody shows, or all but one, or closes the account -/
inductive Ends where
  | none | one | close
  deriving DecidableEq

def Ends.name : Ends → String
  | .none => "none" | .one => "one" | .close => "close"

def seats : Module :=
  { slots := [⟨0, 12, 0⟩, ⟨1, 10, 0⟩, ⟨2, 10, 0⟩]
    funs := [(1, [.enter 0 1 1, .done 0]), (2, [.exit 0 1, .done 0]), (10, [.call 1 7 0 false, .done 1])]
    firsts := []
    afters := [] }

/-- One set of inputs, worked out without scopes or tasks -/
structure Seats where
  kept : Bool := false
  shown : Bool := false
  /-- Which request is on its way, counted from 1 -/
  asked : Option Nat := none
  count : Nat := 0
  value : Int := 0
  /-- When it left -/
  since : Nat := 0

def Seats.show (s : Seats) : Seats :=
  let s := if s.kept then s else { s with kept := true, value := 0 }
  match s.asked with
  | some _ => { s with shown := true }
  | none => { s with shown := true, count := s.count + 1, asked := some (s.count + 1) }

def Seats.answer (s : Seats) (key : Int) : Seats := match s.asked with
  | some n => { s with asked := none, value := key * 100 + n }
  | none => s

def Seats.leave (s : Seats) (now : Nat) : Seats := if s.shown then { s with shown := false, asked := none, since := now } else s

def Seats.gone (s : Seats) : Seats := { s with kept := false, shown := false, asked := none }

structure RightSeats where
  opened : Bool := true
  five : Seats := {}
  six : Seats := {}

def RightSeats.does (r : RightSeats) (how : Ends) (now : Nat) : Show → RightSeats
  | .five | .back => if r.opened then { r with five := r.five.show } else r
  | .six => if r.opened then { r with six := r.six.show } else r
  | .answers => { r with five := r.five.answer 5, six := r.six.answer 6 }
  | .leave5 => { r with five := r.five.leave now }
  | .leave6 => { r with six := r.six.leave now }
  | .ends =>
    let away (s : Seats) := s.kept && !s.shown
    let both := away r.five && away r.six
    let goes (s other : Seats) := away s && (how = .none || both && s.since < other.since)
    if how = .close then { opened := false, five := r.five.gone, six := r.six.gone }
    else { r with
      five := if goes r.five r.six then r.five.gone else r.five
      six := if goes r.six r.five then r.six.gone else r.six }

def Drip.Live.Engine.seats (e : Engine) (key : Nat) : Option Scope :=
  e.control.scopes.find? fun s => s.live && s.kind = 2 && s.key = key

def RightSeats.isIn (r : RightSeats) (e : Engine) : Bool :=
  let one (s : Seats) (key : Nat) := match e.seats key with
    | some x => s.kept && look (.slot x.num 10) e.mem.cells = .num s.value
    | none => !s.kept
  one r.five 5 && one r.six 6 && e.account.isSome = r.opened &&
  e.control.scopes.length = 1 + r.opened.toNat + r.five.kept.toNat + r.six.kept.toNat &&
  e.control.tasks.length = r.five.asked.toList.length + r.six.asked.toList.length

def orderSeats (how : Ends) (shows : List Show) : List String × List String := Id.run do
  let mut w : World := { engine := Cases.after seats [.event 1 1 0] }
  let account := (w.engine.account.map (·.num)).getD 0
  let mut right : RightSeats := {}
  -- Each call with its answer: the input, and how many there were for it
  let mut calls : List (Nat × Int) := []
  let mut lines := [s!"{how.name}: {" ".intercalate (shows.map (·.name))}"]
  let mut wrong := []
  let mut now := 0
  let answers (calls : List (Nat × Int)) := calls.reverse.map fun (call, a) => Step.answer call (some a)
  for s in shows do
    let e := w.engine
    let show_ (key : Nat) := [Step.entry account 2 key true, .refresh (((e.seats key).map (·.num)).getD e.control.next) 10]
    let leave (key : Nat) := (e.seats key).toList.map fun x => Step.leave x.num 10
    let steps := match s with
      | .five | .back => show_ 5
      | .six => show_ 6
      | .answers => answers calls
      | .leave5 => leave 5
      | .leave6 => leave 6
      | .ends => match how with | .none => [.forget 0] | .one => [.forget 1] | .close => [.event 1 2 0]
    now := now + 1
    right := right.does how now s
    let (next, outs, line) := w.does s.name steps
    w := next
    lines := lines ++ [line]
    for o in outs do if let .start call _ (some key) := o then
      calls := calls ++ [(call, key * 100 + 1 + (calls.filter (·.2 / 100 = key)).length)]
    if !right.isIn w.engine then wrong := wrong ++ [s!"{s.name} gives the wrong state"]
  -- All answers come again.
  let (last, _, line) := w.does "rest" (answers calls)
  lines := lines ++ [line]
  if !(right.does how now .answers).isIn last.engine then wrong := wrong ++ ["the end is wrong"]
  if !last.engine.mem.notes.isEmpty then wrong := wrong ++ ["a note is left"]
  return (lines, wrong)

def printOrders : IO UInt32 := do
  let mut bad := 0
  let mut count := 0
  for how in [Ends.none, .one, .close] do
    for shows in orders 7 [Show.five, .six, .answers, .leave5, .leave6, .ends, .back] do
      let (lines, wrong) := orderSeats how shows
      count := count + 1
      for line in lines do IO.println line
      for w in wrong do
        IO.eprintln s!"{how.name}: {" ".intercalate (shows.map (·.name))}: {w}"
        bad := bad + 1
  for way in [Way.good, .fails, .undone, .inside] do
    for acts in orders 6 [Turn.start, .first, .second, .load, .close, .other] do
      let (lines, wrong) := orderSplit way acts
      count := count + 1
      for line in lines do IO.println line
      for w in wrong do
        IO.eprintln s!"{way.name}: {" ".intercalate (acts.map (·.name))}: {w}"
        bad := bad + 1
  for kind in [Kind.same, .other, .released] do
    for dos in orders 6 [Do.refresh, .load, .move, .switch, .reopen, .answer] do
      let (lines, wrong) := order kind dos
      count := count + 1
      for line in lines do IO.println line
      for w in wrong do
        IO.eprintln s!"{kind.name}: {" ".intercalate (dos.map (·.name))}: {w}"
        bad := bad + 1
  IO.eprintln s!"{count} orders, {bad} wrong"
  return if bad = 0 then 0 else 1

/-! ## The simpler rules -/

open Cases in
/-- All orders of this length in which each task ends at most once and does nothing after that -/
def acts : Nat → List (List Act)
  | 0 => [[]]
  | n + 1 => (acts n).flatMap fun before =>
    let over (t : Nat) := before.any fun a => a = .undo t || a = .done t
    let wrote (t : Nat) := before.any fun a => match a with | .write u _ => u = t | _ => false
    [1, 2].flatMap fun t => if over t then [] else
      ([1, 2].map fun v => before ++ [.write t v]) ++ if wrote t then [before ++ [.undo t], before ++ [.done t]] else []

open Cases in
def Drip.Live.Cases.Act.text : Act → String
  | .write t v => s!"{t} writes {v}"
  | .undo t => s!"{t} is undone"
  | .done t => s!"{t} ends"

open Cases in
def printRules : IO UInt32 := do
  for (r, name) in [(Rule.all, "all"), (.mine, "mine"), (.same, "same")] do
    let some broken := ((List.range 6).flatMap acts).find? fun a => r.result a ≠ ours a | return 1
    let value (v : Val) := number v.shown
    IO.println s!"{name}: {", ".intercalate (broken.map (·.text))} | {value (r.result broken)}, not {value (ours broken)}"
  return 0

/-! ## Apps and steps from outside

`drip-live run` reads one app with its steps from each line of the input: numbers only, as `write_module` and `run` in
`crates/drip-engine/examples/live/random.rs` write them. It prints a line for each step. -/

abbrev Read := StateM (List Int)

def next : Read Int := modifyGet fun | [] => (0, []) | n :: rest => (n, rest)
def nat : Read Nat := return (← next).toNat
def yes : Read Bool := return (← next) = 1
def many (one : Read α) : Read (List α) := do (List.range (← nat)).mapM fun _ => one

def readIns : Read Ins := do
  match ← nat with
  | 0 => return .num (← nat) (← next)
  | 1 => return .add (← nat) (← nat) (← next)
  | 2 => return .read (← nat) (← nat) (← nat)
  | 3 => return .write (← nat) (← nat) (← nat)
  | 4 => return .make (← nat)
  | 5 => return .get (← nat) (← nat) (← nat)
  | 6 => return .set (← nat) (← nat) (← nat)
  | 7 => return .call (← nat) (← nat) (← nat) (← yes)
  | 8 => return .single (← nat) (← nat) (← nat) (← nat) (← yes)
  | 9 => return .enter (← nat) (← nat) (← nat)
  | 10 => return .exit (← nat) (← nat)
  | 11 => return .done (← nat)
  | 12 => return .fail
  | 15 => return .peek (← nat) (← nat) (← nat) (← nat) (← nat)
  | 14 => return .together (← nat) (← many (return (← nat, ← nat))) (← yes)
  | 16 => return .undo
  | 17 => return .quit
  | _ => return .bug

def readFirst : Read (Option Int) := do if ← yes then return some (← next) else return none

def readModule : Read Module :=
  return { slots := ← many (return ⟨← nat, ← nat, ← nat⟩), funs := ← many (return (← nat, ← many readIns))
           firsts := ← many (return (← nat, ← nat, ← readFirst))
           afters := ← many (return (← nat, ← nat)) }

/-- A step with its name. Cleanup is many steps, which depend on what is there. -/
def readStep (modules : List Module) : Read (String × (Engine → List Step)) := do
  match ← nat with
  | 0 => let s := Step.event (← nat) (← nat) (← next); return ("event", fun _ => [s])
  | 1 => let s := Step.answer (← nat) (some (← next)); return ("answer", fun _ => [s])
  | 2 => let s := Step.answer (← nat) none; return ("answer", fun _ => [s])
  | 3 => let s := Step.refresh (← nat) (← nat); return ("refresh", fun _ => [s])
  | 4 => let s := Step.leave (← nat) (← nat); return ("leave", fun _ => [s])
  | 5 => let s := Step.load (modules.getD (← nat) ⟨[], [], [], []⟩) (← yes); return ("load", fun _ => [s])
  | 7 => let s := Step.entry (← nat) (← nat) (← nat) (← yes); return ("source", fun _ => [s])
  | 8 => let s := Step.forget (← nat); return ("forget", fun _ => [s])
  | _ => return ("move", Engine.cleanup)

/-- Goes on until every task waits, in the order of `Cases.settled`, but without its limit. -/
partial def Drip.Live.Engine.settle (e : Engine) (outs : List Out) : Engine × List Out :=
  let on (s : Step) := let (e, more) := e.step s; e.settle (outs ++ more)
  if e.control.running.isSome || e.control.nextAfter.isSome then on .go
  else match e.control.tasks.find? fun t => match t.wait with | .got _ => true | _ => false with
    | some t => on (.wake t.id)
    | none => (e, outs)

def Drip.Live.Engine.deep (e : Engine) : Nat → Val → String
  | n + 1, .row r => s!"({e.deep n (look (.field r 20) e.mem.cells)} {e.deep n (look (.field r 21) e.mem.cells)})"
  | _, v => number v.shown

/-- Like `Engine.text`, with all state that a loaded version knows -/
def Drip.Live.Engine.all (e : Engine) : String :=
  let k := e.control
  let state := k.scopes.flatMap fun s =>
    let names := (k.code.flatMap fun c => (c.2.slots.filter (·.kind = s.kind)).map (·.name)).eraseDups
    names.map fun n => s!"{s.num}.{n}={e.deep 3 (look (.slot s.num n) e.mem.cells)}"
  s!"code {orDash (k.code.map (toString ·.1)) " "} | tasks {orDash (k.tasks.map fun t => s!"{t.id}@{t.ver}") " "} | " ++
    s!"{" ".intercalate state} | {e.mem.rows} rows, {e.mem.notes.length} notes"

def runLine (line : String) : String := Id.run do
  let ((name, modules, steps), _) := (do
    let name ← next
    let modules ← many readModule
    return (name, modules, ← many (readStep modules)) : Read _).run ((line.splitOn " ").filterMap (·.toInt?))
  let mut e := Engine.begin (modules.getD 0 ⟨[], [], [], []⟩)
  let mut text := s!"run {name}\n"
  for (name, steps) in steps do
    let mut outs := []
    for s in steps e do
      let (after, more) := e.step s
      let (after, more) := after.settle (outs ++ more)
      e := after
      outs := more
    text := text ++ s!"{name}: {orDash (outs.map (·.text)) ", "} | {e.all}\n"
  return text

/-- 100 apps at a time on each thread -/
partial def runLines : IO UInt32 := do
  let input ← IO.getStdin
  let mut parts := #[]
  let mut ended := false
  while !ended do
    let mut part := #[]
    while part.size < 100 && !ended do
      let line ← input.getLine
      if line.isEmpty then ended := true else part := part.push (line.trimAscii.toString)
    let lines := part
    parts := parts.push (Task.spawn fun _ => lines.foldl (fun text line => text ++ runLine line) "")
  let output ← IO.getStdout
  for part in parts do output.putStr part.get
  output.flush
  return 0

def main : List String → IO UInt32
  | ["orders"] => printOrders
  | ["rules"] => printRules
  | ["run"] => runLines
  | _ => do IO.eprintln "drip-live orders, drip-live rules, or drip-live run"; return 2
