import Drip.Live.Timed

/-! The open pages: `go`, `back`, and `ask`, which waits for an answer. `docs/views.md` says it in words.

A layer around `Timed`, as that one is around `Engine`. A task that asks waits for a call like any other, and this layer answers it. So the
engine knows nothing of pages. What a page looks like isn't here, nor its own state: only its buttons and the sources that it shows. -/

namespace Drip.Live

structure Page where
  /-- No other one ever has it. -/
  num : Nat
  /-- Which view it shows -/
  view : Nat
  /-- The call that waits for its answer -/
  call : Option Nat := none
  /-- The sources of the app that it showed when it was drawn last, with their types -/
  reads : List (Nat × Nat) := []
  deriving DecidableEq, Repr

structure Staged where
  timed : Timed
  /-- The last one is on top. -/
  pages : List Page := []
  /-- The number of the last page -/
  last : Nat := 0
  /-- What the running task said since its last pause -/
  told : List (Tells × Option Int) := []
  /-- All calls that ever waited for a page -/
  asks : List Nat := []
  /-- The answers to them. They stay here, because no number comes twice. -/
  replies : List (Nat × Option Int) := []
  /-- Tasks that began on a page, with its number -/
  homes : List (Nat × Nat) := []
  /-- The number of the page that was on top at the last drawing, and what it showed. Its buttons take taps until the next one. -/
  drawn : Option (Nat × View) := none
  /-- Buttons whose task still runs: the page, the function and the task -/
  busy : List (Nat × Nat × Nat) := []
  deriving Repr

def Control.asked (k : Control) (call : Nat) : Bool := k.tasks.any (·.wait = .call call)

def Control.views (k : Control) : List View := (k.code.head?.map (·.2.views)).getD []

/-- The type of this source of the app in the newest version -/
def Control.typeOf (k : Control) (name : Nat) : Option Nat := do
  let code ← k.code.head?
  let _ ← code.2.sources.find? fun s => s.kind = 0 && s.name = name
  let slot ← code.2.slots.find? fun s => s.kind = 0 && s.name = name
  return slot.ty

namespace Staged

variable (a : Staged)

def control : Control := a.timed.engine.control

/-- What the phone hears -/
def said (outs : List Out) : List Out := outs.filter fun o => match o with
  | .told .. => false
  | .start n .. | .cancel n => !a.asks.contains n
  | _ => true

/-! ## What a task said -/

/-- A page closes. Whoever waits for its answer gets it. -/
def close (p : Page) (answer : Option Int) : Staged :=
  { a with pages := a.pages.filter (·.num ≠ p.num), replies := a.replies ++ p.call.toList.map (·, answer) }

def opens (view : Nat) : Staged := { a with pages := a.pages ++ [{ num := a.last + 1, view }], last := a.last + 1 }

/-- `from` is the page that it came from, or 0 for the one on top. **When that one is gone already, nothing closes**: someone was quicker. -/
def back (from_ : Nat) (answer : Option Int) : Staged × List Out :=
  match if from_ = 0 then a.pages.getLast? else a.pages.find? (·.num = from_) with
  -- Whoever asked the last one may open another.
  | some p => if a.pages.length > 1 || p.call.isSome then (a.close p answer, []) else (a, [.leave])
  | none => (a, if from_ = 0 then [.leave] else [])

def hears (from_ : Nat) (told : Tells × Option Int) : Staged × List Out :=
  let view := (told.2.getD 0).toNat
  match told.1 with
  | .go => (a.opens view, [])
  | .open_ => ((a.pages.reverse.foldl (·.close · none) a).opens view, [])
  -- Nobody is there who could answer.
  | .ask => (if a.pages.isEmpty then a else a.opens view, [])
  | .back => a.back from_ told.2

def hearsAll (from_ : Nat) (told : List (Tells × Option Int)) : Staged × List Out :=
  told.foldl (fun (a, outs) t => let (b, more) := a.hears from_ t; (b, outs ++ more)) (a, [])

/-- A task waits with this call for the page that it just asked. Without one, it goes on without an answer. -/
def waits (call : Nat) : Staged :=
  let a := { a with asks := call :: a.asks }
  match a.pages.getLast? with
  | some p =>
    if p.call.isNone then
      { a with pages := a.pages.map fun q => if q.num = p.num && q.call.isNone then { q with call := some call } else q }
    else { a with replies := a.replies ++ [(call, none)] }
  | none => { a with replies := a.replies ++ [(call, none)] }

def home (task : Nat) : Nat := ((a.homes.find? (·.1 = task)).map (·.2)).getD 0

/-- The running task takes one step. **What it says counts when it pauses or ends**, and never after a bug or an `undo`. -/
def goes (t : Task) : Staged × List Out :=
  let k := a.control
  let ins := k.fetch t
  let (timed, outs) := a.timed.step .go
  let new := (timed.engine.control.tasks.filter (k.next ≤ ·.id)).map fun x => (x.id, a.home t.id)
  let told := if ins = some .undo then [] else a.told ++ outs.filterMap fun o => match o with | .told what n => some (what, n) | _ => none
  let b := { a with timed, homes := new ++ a.homes }
  if timed.engine.control.running.isSome then ({ b with told }, b.said outs)
  else
    let never := outs.any fun o => match o with | .ended id how _ => id = t.id && (how = .bug || how = .undone) | _ => false
    let told := if never then [] else told
    let (b, first) := { b with told := [] }.hearsAll (a.home t.id) told
    let b := match ins with
      | some (.call _ effect ..) => if effect = answers then b.waits k.next else b
      | _ => b
    (b, first ++ b.said outs)

/-! ## What comes next -/

def reply (t : Task) : Option (Nat × Option Int) := match t.wait with
  | .call n => a.replies.find? (·.1 = n)
  | _ => none

/-- What comes next, or nothing when everything waits for the outside. Tasks go on in the order in which they began to wait, whether they
wait for a page or for something else. -/
def turn : Option (Staged × List Out) :=
  let k := a.control
  let other := a.timed.turn.map fun (timed, outs) => ({ a with timed }, a.said outs)
  match k.running with
  | some t => some (a.goes t)
  | none =>
    if k.nextAfter.isSome then other
    else match (k.tasks.find? fun t => t.ready || (a.reply t).isSome).bind a.reply with
      | some (n, answer) =>
        let (timed, outs) := a.timed.step (.answer n answer)
        some ({ a with timed }, a.said outs)
      | none => other

/-! ## What comes from outside -/

/-- Something that has nothing to do with pages -/
def does (f : Timed → Timed × List Out) : Staged × List Out :=
  let (timed, outs) := f a.timed
  ({ a with timed }, a.said outs)

/-- A tap on the button for this function, on the page that was drawn last. It takes no second one while its task runs. -/
def tap (fn : Nat) : Staged × List Out :=
  let k := a.control
  let page := (a.drawn.map (·.1)).getD 0
  if !(a.pages.any (·.num = page) && a.drawn.any (·.2.buttons.contains fn)) ||
    a.busy.any (fun b => b.1 = page && b.2.1 = fn && k.tasks.any (·.id = b.2.2)) then (a, [])
  else
    let (b, outs) := a.does (·.step (.event 1 fn 0))
    (if k.next = b.control.next then b else { b with homes := (k.next, page) :: a.homes, busy := (page, fn, k.next) :: a.busy }, outs)

/-! ## Drawing -/

/-- It can be drawn: the newest version has its view, and **somebody still waits for its answer** if it's a question. -/
def stays (p : Page) : Bool :=
  a.control.views.any (·.name = p.view) && p.call.all fun n => a.control.asked n && !a.replies.any (·.1 = n)

/-- Closes what can't be drawn. -/
def find : Staged × List Out :=
  let gone := a.pages.filter (!a.stays ·)
  let b := gone.foldl (·.close · none) a
  (b, if !a.pages.isEmpty && b.pages.isEmpty then [.leave] else [])

/-- Draws the page on top. The others lose their buttons until they are drawn again. -/
def paint : Staged := match a.pages.getLast? with
  | none => { a with drawn := none, busy := [] }
  | some p =>
    let k := a.control
    let view := (k.views.find? (·.name = p.view)).getD { name := p.view, shows := [], buttons := [] }
    let reads := view.shows.filterMap fun name => (k.typeOf name).map (name, ·)
    { a with
      pages := a.pages.map fun q => if q.num = p.num then { q with reads } else q
      drawn := some (p.num, view)
      busy := a.busy.filter fun b => b.1 = p.num && view.buttons.contains b.2.1 }

/-- How one can see this source of the app -/
def sees (name : Nat) : Seen :=
  let has (p : Page) := p.reads.any fun x => x.1 = name && a.control.typeOf name = some x.2
  if a.pages.getLast?.any has then .now else if a.pages.any has then .covered else .not

/-- Tells the sources of the app who shows them now. -/
def shows : Staged × List Out :=
  ((a.control.sources.filter (·.kind = 0)).map (·.name)).foldl (fun (a, outs) name =>
    if (a.timed.place 1 name).seen = a.sees name then (a, outs)
    else
      let (b, more) := a.does (·.show_ 1 name (a.sees name))
      (b, outs ++ more)) (a, [])

def begin (m : Module) : Staged := { timed := .begin m }

end Staged

end Drip.Live
