import Drip.Live.Cases
import Drip.Live.Screens

/-! `drip-live orders` runs every order of the steps in "Done when" of step 2 of the plan, of an event with two parts, of
a source with inputs, of a source with its times, and of a source that only one version has. It prints a trace for each and fails if one is wrong. The Rust engine has to print the same. `drip-live rules` looks for the shortest order that breaks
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
  | .told .. => "told"
  | .leave => "leave"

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

/-! ## A source that the engine looks after, and an `every`

The app has source 10, which is old after a minute, and an `every` that counts in state 12 how often its wait was over. -/

/-- Goes on until all wait. -/
partial def Drip.Live.Timed.settle (a : Timed) (outs : List Out) : Timed × List Out := match a.turn with
  | some (a, more) => a.settle (outs ++ more)
  | none => (a, outs)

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
    s!"{" ".intercalate state} | {e.mem.rows} rows, {(e.mem.notes.filter (!·.final)).length} notes"

def Drip.Live.Timed.text (a : Timed) (outs : List Out) : String :=
  s!"{orDash (outs.map (·.text)) ", "} | {a.engine.all} | next {(a.due.map toString).getD "never"}"

inductive Life where
  | show | hide | answer | expire | later | load | beat
  deriving DecidableEq

def Life.name : Life → String
  | .show => "show" | .hide => "hide" | .answer => "answer" | .expire => "expire" | .later => "later" | .load => "load" | .beat => "beat"

def lives : Module :=
  { slots := [⟨0, 10, 0⟩, ⟨0, 11, 0⟩, ⟨0, 12, 0⟩, ⟨0, 13, 0⟩, ⟨0, 14, 0⟩, ⟨0, 15, 0⟩]
    funs := [(5, [.call 1 9 0 false, .read 1 0 12, .add 1 1 1, .write 0 12 1, .done 0]), (6, [.num 1 1, .write 0 13 1, .done 0]),
      (10, [.call 1 7 0 true, .done 1])]
    firsts := [(0, 15, some 60000)]
    afters := []
    everys := [(0, 5)]
    sources := [⟨0, 10, 11, 13, 14, some 15, none⟩] }

/-- What a user can say of the source, worked out without tasks: is it shown, is a request on its way, what does it have -/
structure RightLife where
  shown : Bool := false
  asked : Bool := false
  /-- How many requests there were. Each one has another answer. -/
  count : Nat := 0
  value : Int := 0
  /-- When the value came. 0 is never. -/
  at_ : Int := 0
  old : Bool := false
  /-- `expire()` came after the request. -/
  stale : Bool := false
  tries : Nat := 0
  /-- Not before that, after a failure -/
  again : Int := 0
  now : Int := 1000000
  beats : Nat := 0

def RightLife.ask (r : RightLife) : RightLife :=
  if r.shown && !r.asked && (r.at_ = 0 || r.old) && r.again ≤ r.now then { r with asked := true, count := r.count + 1, stale := false } else r

def RightLife.pass (r : RightLife) (time : Int) : RightLife :=
  let now := r.now + time
  { r with now, old := r.old || r.at_ > 0 && r.at_ + 60000 ≤ now }.ask

/-- `fails` says that the first answer is a failure. -/
def RightLife.does (r : RightLife) (fails : Bool) : Life → RightLife
  | .show => { r with shown := true, tries := 0, again := 0 }.ask
  | .hide => { r with shown := false, asked := false, tries := 0, again := 0 }
  | .answer =>
    if !r.asked then r
    else if fails && r.count = 1 then { r with asked := false, tries := r.tries + 1, again := r.now + 2000 * 2 ^ r.tries }
    else
      let r := { r with asked := false, value := 100 + r.count, at_ := r.now, old := r.stale }
      -- One from before an `expire()` is fetched again right away, but not after something else went wrong.
      if !r.stale then { r with tries := 0, again := 0 }
      else { r with tries := r.tries + 1, again := if r.tries = 0 then 0 else r.now + 2000 * 2 ^ (r.tries - 1) }.ask
  | .expire => { r with old := r.at_ > 0, stale := r.asked }.ask
  | .later => r.pass 60000
  | .load => if r.asked then { r with count := r.count + 1, stale := false } else r
  | .beat => { r with beats := r.beats + 1 }

def RightLife.isIn (r : RightLife) (e : Engine) : Bool :=
  let is (name : Nat) (n : Int) := look (.slot 1 name) e.mem.cells = .num n
  is 10 r.value && is 11 r.at_ && is 12 r.beats && is 13 (if r.old then 1 else 0) && is 14 (if r.asked then 1 else 0) &&
  e.control.tasks.length = 1 + r.asked.toNat && e.control.code.length = 1

def orderLife (fails : Bool) (acts : List Life) : List String × List String := Id.run do
  let how := if fails then "fails" else "good"
  let mut right : RightLife := {}
  let mut lines := [s!"{how}: {" ".intercalate (acts.map (·.name))}"]
  let mut wrong := []
  -- The last call of the source with the number of its request, and the one of the `every`
  let mut call := (0, 0)
  let mut wait := 0
  let mut a := (Timed.begin lives).tick right.now
  let answer (call : Nat × Nat) : List Step :=
    if call.2 = 0 then [] else [.answer call.1 (if fails && call.2 = 1 then none else some (100 + call.2))]
  for act in none :: acts.map some do
    let steps : List (Timed → Timed × List Out) := match act with
      | some .show => [(·.show_ 1 10 .now)]
      | some .hide => [(·.show_ 1 10 .not)]
      | some .answer => (answer call).map fun s => (·.step s)
      | some .expire => [(·.step (.event 1 6 0))]
      | some .later => let now := right.now + 60000; [fun a => (a.tick now, [])]
      | some .load => [(·.load lives false)]
      | some .beat => let wait := wait; [(·.step (.answer wait (some 0)))]
      | none => []
    if let some act := act then right := right.does fails act
    let mut said := []
    for step in steps do
      let (b, outs) := step a
      a := b
      said := said ++ outs
    let (b, outs) := a.settle said
    a := b
    let name := (act.map (·.name)).getD "begin"
    lines := lines ++ [s!"{name}: {a.text outs}"]
    for o in outs do if let .start number effect _ := o then
      if effect = 9 then wait := number else call := (number, call.2 + 1)
    if !right.isIn a.engine then wrong := wrong ++ [s!"{name} gives the wrong state"]
  -- After an hour what is shown has a value that isn't old, unless this answer is the failure or from before an `expire()`.
  let (b, outs) := (a.tick (right.now + 3600000)).settle []
  for o in outs do if let .start number .. := o then call := (number, call.2 + 1)
  let (b, more) := (answer call).foldl (fun (a, outs) s => let (b, more) := a.step s; (b, outs ++ more)) (b, outs)
  let (b, outs) := b.settle more
  lines := lines ++ [s!"rest: {b.text outs}"]
  right := (right.pass 3600000).does fails .answer
  if !right.isIn b.engine || right.shown && right.tries = 0 && (right.at_ = 0 || right.old) then wrong := wrong ++ ["the end is wrong"]
  if !b.engine.mem.notes.isEmpty then wrong := wrong ++ ["a note is left"]
  return (lines, wrong)

/-! ## A source that only one version has

An event asks for something, waits for source 10 with `get()`, and writes what it got into state 12. State 15 counts how often function 9
runs, which is a start with `after`. In a version without the source, function 10 is a `single fn` that gives its answer and sets nothing. -/

inductive Get where
  | start | again | first | second | load
  deriving DecidableEq

def Get.name : Get → String
  | .start => "start" | .again => "again" | .first => "first" | .second => "second" | .load => "load"

/-- Which versions have the source -/
inductive Has where
  | both | old | new
  deriving DecidableEq

def Has.name : Has → String
  | .both => "both" | .old => "old" | .new => "new"

def gets (has : Bool) : Module :=
  { slots := [⟨0, 12, 0⟩, ⟨0, 15, 0⟩] ++ if has then [⟨0, 10, 0⟩, ⟨0, 11, 0⟩, ⟨0, 13, 0⟩, ⟨0, 14, 0⟩] else []
    funs := [(1, [.call 1 5 0 false, .single 1 10 0 0 false, if has then .read 1 0 10 else .add 1 1 0, .write 0 12 1, .done 0]),
      (9, [.read 1 0 15, .add 1 1 1, .write 0 15 1, .done 0]), (10, [.call 1 7 0 false, .done 1])]
    firsts := []
    afters := [(0, 9)]
    sources := if has then [⟨0, 10, 11, 13, 14, none, none⟩] else [] }

def orderGet (has : Has) (acts : List Get) : List String × List String := Id.run do
  let mut a := (Timed.begin (gets (has ≠ .new))).tick 1000000
  let mut lines := [s!"{has.name}: {" ".intercalate (acts.map (·.name))}"]
  let mut wrong := []
  -- The calls of the event, and those of the source, each with its answer
  let mut calls := []
  let mut fetches := []
  -- At the end the first answer can begin a fetch, and one can have to wait for that of the other version. So all are answered three times.
  for (name, act) in acts.map (fun act => (act.name, some act)) ++ [("more", none), ("more", none), ("rest", none)] do
    let first := calls.map fun call => Step.answer call (some 0)
    let second := fetches.map fun (call, answer) => Step.answer call (some answer)
    let steps : List (Timed → Timed × List Out) := match act with
      | some .start | some .again => [(·.step (.event 1 1 0))]
      | some .first => first.map fun s => (·.step s)
      | some .second => second.map fun s => (·.step s)
      | some .load => [(·.load (gets (has ≠ .old)) false)]
      | none => (first ++ second).map fun s => (·.step s)
    let mut said := []
    for step in steps do
      let (b, outs) := step a
      let (b, outs) := b.settle outs
      a := b
      said := said ++ outs
    for o in said do if let .start number effect _ := o then
      if effect = 5 then calls := calls ++ [number] else fetches := fetches ++ [(number, 101 + (fetches.length : Int))]
    lines := lines ++ [s!"{name}: {a.text said}"]
  -- What the event read is what was fetched, whichever versions have the source.
  let e := a.engine
  if !(look (.slot 1 12) e.mem.cells).shown.any (100 < ·) then wrong := wrong ++ ["the event got nothing"]
  if !e.control.tasks.isEmpty || e.control.code.length ≠ 1 || !e.mem.notes.isEmpty then wrong := wrong ++ ["something is left"]
  return (lines, wrong)

/-! ## A page that is a question

The home page is always there. An event of the account asks page 2 and writes its answer, one more than it is, into state 12 of the app. The page has a
button that answers 7 at once, and one that asks for something first and then answers 8. -/

partial def Drip.Live.Staged.settle (a : Staged) (outs : List Out) : Staged × List Out := match a.turn with
  | some (a, more) => a.settle (outs ++ more)
  | none => (a, outs)

/-- Closes pages until no answer comes from that, or never. -/
def Drip.Live.Staged.closes (a : Staged) (outs : List Out) : Nat → Option (Staged × List Out)
  | 0 => none
  | left + 1 =>
    let (b, more) := a.find
    if b.replies.length = a.replies.length then some (b, outs ++ more)
    else let (b, outs) := b.settle (outs ++ more); b.closes outs left

/-- Draws until nothing more happens because of it. That never comes for an `after` that asks something again each time that its question closes. -/
def Drip.Live.Staged.draws (a : Staged) (outs : List Out) : Nat → Option (Staged × List Out)
  | 0 => none
  | left + 1 => do
    let (b, new) ← a.closes [] 100
    let (b, more) := b.paint.shows
    let (b, new) := b.settle (new ++ more)
    if new.isEmpty then return (b, outs) else b.draws (outs ++ new) left

/-- The same where it comes to an end. Otherwise nothing is drawn, which is wrong in every order. -/
def Drip.Live.Staged.draw (a : Staged) : Staged × List Out := (a.draws [] 100).getD (a, [])

/-- With the view of the page that the window shows -/
def Drip.Live.Staged.text (a : Staged) (outs : List Out) : String :=
  s!"{a.timed.text outs} | page {(a.drawn.map (toString ·.2.name)).getD "-"}"

inductive Asks where
  | ask | yes | slow | late | back | close | draw
  deriving DecidableEq

def Asks.name : Asks → String
  | .ask => "ask" | .yes => "yes" | .slow => "slow" | .late => "late" | .back => "back" | .close => "close" | .draw => "draw"

def asking : Module :=
  { slots := [⟨0, 12, 0⟩]
    funs := [(1, [.enter 0 1 1, .done 0]), (2, [.exit 0 1, .done 0]), (3, [.num 1 1, .tell .go 1, .done 0]),
      (4, [.num 1 2, .tell .ask 1, .call 1 answers 0 false, .add 1 1 1, .write 1 12 1, .done 0]),
      (5, [.num 1 7, .tell .back 1, .done 0]), (6, [.call 1 6 0 false, .num 1 8, .tell .back 1, .done 0])]
    firsts := []
    afters := []
    views := [⟨1, [], []⟩, ⟨2, [], [5, 6]⟩] }

/-- What a user can say of it, without tasks or calls -/
structure RightAsk where
  opened : Bool := true
  /-- The page is open. -/
  question : Bool := false
  /-- Somebody waits for its answer. -/
  waits : Bool := false
  /-- The window shows it, or did when it was drawn last. -/
  seen : Bool := false
  slow : Bool := false
  value : Int := 0
  /-- The app was left. -/
  left : Bool := false

def RightAsk.answer (r : RightAsk) (n : Int) : RightAsk :=
  { r with question := false, waits := false, value := if r.waits then n + 1 else r.value }

/-- A question that nobody waits for closes when it would be drawn. -/
def RightAsk.draw (r : RightAsk) : RightAsk := let question := r.question && r.waits; { r with question, seen := question }

def RightAsk.does (r : RightAsk) : Asks → RightAsk
  | .ask => if r.opened then { r with question := true, waits := true } else r
  | .yes => if r.seen && r.question then r.answer 7 else r
  | .slow => if r.seen && r.question then { r with slow := true } else r
  -- When the question is closed already, the home page stays.
  | .late => let on := r.slow && r.question; let r := { r with slow := false }; if on then r.answer 8 else r
  | .back => if r.question then r.answer 0 else { r with left := true }
  | .close => { r with opened := false, waits := false }
  | .draw => r.draw

def RightAsk.isIn (r : RightAsk) (a : Staged) : Bool :=
  look (.slot 1 12) a.timed.engine.mem.cells = .num r.value && a.control.tasks.length = r.waits.toNat + r.slow.toNat &&
  a.pages.length = 1 + r.question.toNat && a.drawn.any (·.2.name = if r.seen then 2 else 1)

/-- `each` says that every step is drawn. Otherwise only `draw` does it. -/
def orderAsk (each : Bool) (acts : List Asks) : List String × List String := Id.run do
  let mut a := (Staged.begin asking)
  for fn in [1, 3] do a := (((a.does (·.step (.event 1 fn 0))).1).settle []).1
  a := a.draw.1
  let account := (a.timed.engine.account.map (·.num)).getD 0
  let mut right : RightAsk := {}
  let mut call := 0
  let mut lines := [s!"{if each then "each" else "rare"}: {" ".intercalate (acts.map (·.name))}"]
  let mut wrong := []
  for act in acts do
    let (b, outs) := match act with
      | .ask => a.does (·.step (.event account 4 0))
      | .yes => a.tap 5
      | .slow => a.tap 6
      | .late => if call = 0 then (a, []) else a.does (·.step (.answer call (some 0)))
      | .back => a.back 0 none
      | .close => a.does (·.step (.event 1 2 0))
      | .draw => a.draw
    let (b, outs) := b.settle outs
    let (b, more) := if each then b.draw else (b, [])
    a := b
    let outs := outs ++ more
    right := { right with left := false }.does act
    if each then right := right.draw
    lines := lines ++ [s!"{act.name}: {a.text outs}"]
    for o in outs do if let .start number .. := o then call := number
    if !right.isIn a || outs.contains .leave ≠ right.left then wrong := wrong ++ [s!"{act.name} gives the wrong state"]
  let (b, outs) := if call = 0 then (a, []) else a.does (·.step (.answer call (some 0)))
  let (b, outs) := b.settle outs
  let (b, more) := b.draw
  lines := lines ++ [s!"rest: {b.text (outs ++ more)}"]
  if !((right.does .late).draw).isIn b then wrong := wrong ++ ["the end is wrong"]
  if !b.timed.engine.mem.notes.isEmpty then wrong := wrong ++ ["a note is left"]
  return (lines, wrong)

def printOrders : IO UInt32 := do
  let mut bad := 0
  let mut count := 0
  for each in [true, false] do
    for acts in orders 7 [Asks.ask, .yes, .slow, .late, .back, .close, .draw] do
      let (lines, wrong) := orderAsk each acts
      count := count + 1
      for line in lines do IO.println line
      for w in wrong do
        IO.eprintln s!"{lines.headD ""}: {w}"
        bad := bad + 1
  for fails in [false, true] do
    for acts in orders 7 [Life.show, .hide, .answer, .expire, .later, .load, .beat] do
      let (lines, wrong) := orderLife fails acts
      count := count + 1
      for line in lines do IO.println line
      for w in wrong do
        IO.eprintln s!"{lines.headD ""}: {w}"
        bad := bad + 1
  for has in [Has.both, .old, .new] do
    for acts in orders 5 [Get.start, .again, .first, .second, .load] do
      let (lines, wrong) := orderGet has acts
      count := count + 1
      for line in lines do IO.println line
      for w in wrong do
        IO.eprintln s!"{lines.headD ""}: {w}"
        bad := bad + 1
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
  | 18 => return .forget (← nat) (← nat) (← nat)
  | 20 => return .more (← nat) (← nat) (← nat)
  | 19 => return .tell ([Tells.go, .open_, .ask].getD (← nat) .back) (← nat)
  | _ => return .bug

def readFirst : Read (Option Int) := do if ← yes then return some (← next) else return none

def readMaybe : Read (Option Nat) := do if ← yes then return some (← nat) else return none

def readModule : Read Module :=
  return { slots := ← many (return ⟨← nat, ← nat, ← nat⟩), funs := ← many (return (← nat, ← many readIns))
           firsts := ← many (return (← nat, ← nat, ← readFirst))
           afters := ← many (return (← nat, ← nat))
           everys := ← many (return (← nat, ← nat))
           sources := ← many (return ⟨← nat, ← nat, ← nat, ← nat, ← nat, ← readMaybe, ← readMaybe⟩)
           views := ← many (return ⟨← nat, ← many nat, ← many nat⟩) }

def nothing : Module := { slots := [], funs := [], firsts := [], afters := [] }

/-- A step with its name. A 1 before it says that everything is drawn after it, and it gives nothing when that has no end. -/
def readStep (modules : List Module) : Read (String × (Staged → Option (Staged × List Out))) := do
  let draws ← yes
  let one (name : String) (f : Staged → Staged × List Out) : String × (Staged → Option (Staged × List Out)) := (name, fun a =>
    let (a, outs) := f a
    let (a, outs) := a.settle outs
    if draws then a.draws outs 100 else some (a, outs))
  let step (name : String) (s : Step) := one name (·.does (·.step s))
  match ← nat with
  | 0 => return step "event" (.event (← nat) (← nat) (← next))
  | 1 => return step "answer" (.answer (← nat) (some (← next)))
  | 2 => return step "answer" (.answer (← nat) none)
  | 3 => return step "refresh" (.refresh (← nat) (← nat))
  | 4 => return step "leave" (.leave (← nat) (← nat))
  | 5 => let (new, now) := (modules.getD (← nat) nothing, ← yes); return one "load" (·.does (·.load new now))
  | 7 => return step "source" (.entry (← nat) (← nat) (← nat) (← yes))
  | 8 => let kept ← nat; return one "forget" (·.does fun a => a.step (.forget kept a.byHand))
  | 9 =>
    let (scope, name, seen) := (← nat, ← nat, ← yes)
    return one "look" (·.does (·.show_ scope name (if seen then .now else .not)))
  | 10 => let now ← next; return one "tick" (·.does fun a => (a.tick now, []))
  | 11 => return one "online" (·.does fun a => (a.online, []))
  | 12 => let fn ← nat; return one "tap" (·.tap fn)
  | 13 => return one "back" (·.back 0 none)
  | 14 => return one "draw" fun a => (a, [])
  | _ => return one "move" (·.does fun a => (a.engine.cleanup.foldl (fun a s => (a.step s).1) a, []))

def runLine (line : String) : String := Id.run do
  let ((name, modules, steps), _) := (do
    let name ← next
    let modules ← many readModule
    return (name, modules, ← many (readStep modules)) : Read _).run ((line.splitOn " ").filterMap (·.toInt?))
  let (begun, outs) := (Staged.begin (modules.getD 0 nothing)).settle []
  let mut a := begun
  let mut text := s!"run {name}\nbegin: {a.text outs}\n"
  for (name, step) in steps do
    let some (after, outs) := step a | return text ++ s!"{name}: draws on\n"
    a := after
    text := text ++ s!"{name}: {a.text outs}\n"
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
