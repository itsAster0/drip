import Drip.Live

/-! What the engine does by itself: it begins each `every` again, and looks after the sources, with the time. `docs/sources.md` says it
in words.

This is a layer around `Engine`. It changes the engine only by `Step`s, so everything that holds for every order of steps holds here
too. The model has no `on x.changed` and no phone that keeps something. -/

namespace Drip.Live

inductive Seen where
  /-- The screen that one can see shows it -/
  | now
  /-- Only a screen under another one. It keeps what it has, but no fetch begins for something that nobody sees -/
  | covered
  | not
  deriving DecidableEq, Repr

/-- What the engine knows of a source in one scope, next to what its states say -/
structure Place where
  scope : Nat
  name : Nat
  seen : Seen := .not
  /-- It was fetched since the app opened. -/
  fetched : Bool := false
  /-- `expire()` came while it was fetched, so the answer may be from before that. -/
  expired : Bool := false
  /-- How often in a row it didn't work out -/
  tries : Nat := 0
  /-- It isn't fetched before that by itself. -/
  again : Int := 0
  deriving DecidableEq, Repr

/-- A state of a source was set, so somebody has to look at it. `old` says that it was that one. -/
structure Touch where
  scope : Nat
  name : Nat
  old : Bool := false
  deriving DecidableEq, Repr

structure Timed where
  engine : Engine
  /-- Starts with `every` that begin when nothing else is left to do: the scope and the function -/
  queue : List (Nat × Nat) := []
  places : List Place := []
  touched : List Touch := []
  now : Int := 0
  /-- Nothing gets old before that. `none` is never. -/
  due : Option Int := some 0
  /-- There can be more places for inputs than are kept. -/
  crowded : Bool := false
  /-- Where the random waits come from. An app gives another first value. -/
  jitter : UInt64 := 0x517cc1b727220a95
  deriving Repr

/-- How many places for inputs stay when no screen shows them -/
def kept : Nat := 32

/-- How long it waits at most after so many failures, in milliseconds -/
def wait (tries : Nat) : Int := min (2000 * 2 ^ min (tries - 1) 20 : Nat) 300000

/-- A shorter `fresh for` or `keep for` would fetch without an end. -/
def shortest : Int := 1000

/-- The cells that this sets, or puts back -/
def Mem.touches (m : Mem) : Op → List Cell
  | .write _ _ c _ => [c]
  | .back task part => (m.notes.filter fun n => n.task = task && part ≤ n.part).map (·.cell)
  | _ => []

def Mem.touched (m : Mem) : List Op → List Cell
  | [] => []
  | op :: rest => m.touches op ++ (m.act op).touched rest

/-- The states whose change can mean something for the engine -/
def Source.watched (s : Source) : List Nat := s.updated :: s.old :: s.loading :: (s.fresh.toList ++ s.keep.toList)

def Control.kindOf (k : Control) (scope : Nat) : Option Nat := (k.scopes.find? fun s => s.num = scope && s.live).map (·.kind)

def Engine.num (e : Engine) (scope name : Nat) : Int := (look (.slot scope name) e.mem.cells).shown.getD 0

namespace Timed

variable (a : Timed)

def sources : List Source := a.engine.control.sources

/-- The source with this name, if it's in this scope and the scope is open -/
def source (scope name : Nat) : Option Source :=
  a.sources.find? fun s => s.name = name && a.engine.control.kindOf scope = some s.kind

def place (scope name : Nat) : Place := (a.places.find? fun p => p.scope = scope && p.name = name).getD { scope, name }

def keep (p : Place) : Timed := { a with places := p :: a.places.filter fun q => !(q.scope = p.scope && q.name = p.name) }

def touch (t : Touch) : Timed := if t ∈ a.touched then a else { a with touched := a.touched ++ [t] }

def touchAll (ts : List Touch) : Timed := ts.foldl touch a

/-- Something can be different everywhere, such as the time. -/
def touchSources : Timed :=
  a.touchAll ((a.engine.control.scopes.filter (·.live)).flatMap fun s =>
    (a.sources.filter (·.kind = s.kind)).map fun x => { scope := s.num, name := x.name })

def put (scope name : Nat) (n : Int) : Timed := { a with engine := (a.engine.step (.put scope name n)).1 }

/-- All `every`s of the newest version in this scope, but those that are there already -/
def begins (scope kind : Nat) : Timed :=
  let k := a.engine.control
  let new := ((k.code.head?.map (·.2.everys)).getD []).filter fun s =>
    s.1 = kind && !(k.all.any fun t => t.job = .on s.2 && t.scopes.head? = some scope) && !a.queue.contains (scope, s.2)
  { a with queue := a.queue ++ new.map fun s => (scope, s.2) }

/-- The next random number, by SplitMix64 -/
def rolls : Timed := { a with jitter := a.jitter + 0x9e3779b97f4a7c15 }

def bits : UInt64 :=
  let x := a.jitter
  let x := (x ^^^ (x >>> 30)) * 0xbf58476d1ce4e5b9
  let x := (x ^^^ (x >>> 27)) * 0x94d049bb133111eb
  x ^^^ (x >>> 31)

/-- How long it waits after so many failures: something between half of `wait` and all of it, so phones don't all come back at once -/
def delay (tries : Nat) : Int :=
  let half := wait tries / 2
  half + (a.bits.toNat : Int) % (wait tries - half + 1)

/-- A fetch didn't work out. -/
def misses (scope : Nat) (s : Source) : Timed :=
  let p := a.place scope s.name
  let a := a.rolls
  a.keep { p with tries := p.tries + 1, again := a.now + a.delay (p.tries + 1) }

/-- A fetch brought a value. -/
def arrives (scope : Nat) (s : Source) : Timed :=
  let p := a.place scope s.name
  -- The first time it's fetched again right away. A fetch that always does this must not go on without an end.
  let a := if p.expired && 0 < p.tries then a.rolls else a
  let again := if !p.expired then 0 else if 0 < p.tries then a.now + a.delay p.tries else p.again
  let tries := if p.expired then p.tries + 1 else 0
  let a := a.keep { p with fetched := true, expired := false, tries, again }
  (a.put scope s.updated a.now).put scope s.old (if p.expired then 1 else 0)

/-- The version that a task began in has another type for the value than the newest one, or none. -/
def _root_.Drip.Live.Control.differs (k : Control) (t : Task) (s : Source) : Bool :=
  let ty (m : Module) := (m.slots.find? fun x => x.kind = s.kind && x.name = s.name).map (·.ty)
  !(k.code.find? (·.1 = t.ver)).any fun c => (ty c.2).isSome && ty c.2 = k.code.head?.bind fun c => ty c.2

/-- The fetch of a source is over. `k` is the engine before that. -/
def fetched (k : Control) (t : Task) (how : End) : Timed :=
  let scope := t.scopes.headD 0
  match k.sources.find? fun s => t.job = .source s.name with
  | none => a
  | some s =>
    if !a.engine.control.isLive scope then a
    else
      let a := (a.put scope s.loading 0).touch { scope, name := s.name }
      let a := { a with crowded := true }
      -- An old version can have another type for the value. Then this one has nothing yet.
      if how = .stopped || how = .done && k.differs t s then a
      else if how = .done then a.arrives scope s else a.misses scope s

/-- What it means for this layer that a task ended or a scope opened. `k` is the engine before the step. -/
def hear (k : Control) (a : Timed) : Out → Timed
  | .ended id how _ => match k.all.find? (·.id = id) with
    | some t =>
      let scope := t.scopes.headD 0
      -- One that never waited would go on for ever at once.
      let again := 0 < t.part && a.engine.control.isLive scope && k.repeats t
      let a := match t.job with
        | .on name => if again then { a with queue := a.queue ++ [(scope, name)] } else a
        | _ => a
      a.fetched k t how
    | none => a
  | .opened scope => match a.engine.control.kindOf scope with
    | some kind => (a.touchAll ((a.sources.filter (·.kind = kind)).map fun x => { scope, name := x.name })).begins scope kind
    | none => a
  | _ => a

/-- One step of the engine, and what this layer makes of it -/
def step (s : Step) : Timed × List Out :=
  let k := a.engine.control
  let (engine, outs) := a.engine.step s
  let cells := if s matches .move .. | .cut .. then [] else a.engine.mem.touched (plan k a.engine.mem s).ops
  let set := cells.flatMap fun c => match c with
    | .slot scope name => (a.sources.filter fun x => x.watched.contains name && k.kindOf scope = some x.kind).map fun x =>
      ({ scope, name := x.name, old := name = x.old } : Touch)
    | _ => []
  let b := { a with engine }.touchAll set
  -- Somebody else began a fetch: a `get()`. What expired before doesn't make its answer old.
  let new := (engine.control.tasks.filter fun t => k.next ≤ t.id).filterMap fun t => match t.job with
    | .source name => if (b.source (t.scopes.headD 0) name).isSome then some (t.scopes.headD 0, name) else none
    | _ => none
  let b := new.foldl (fun b (scope, name) =>
    ({ b with touched := b.touched.filter fun x => !(x.scope = scope && x.name = name) }.keep
      { b.place scope name with expired := false }).touch { scope, name }) b
  let b := outs.foldl (hear k) b
  ({ b with queue := b.queue.filter fun q => engine.control.isLive q.1 }, outs)

/-! ## Sources -/

def updated (scope : Nat) (s : Source) : Int := a.engine.num scope s.updated
def isOld (scope : Nat) (s : Source) : Bool := a.engine.num scope s.old ≠ 0
def isLoading (scope : Nat) (s : Source) : Bool := a.engine.num scope s.loading ≠ 0
def run (scope : Nat) (s : Source) : Option Task := a.engine.control.tasks.find? (·.fetches scope s.name)

/-- When what it has reaches this age -/
def after (scope : Nat) (s : Source) (time : Nat) : Int := a.updated scope s + max (a.engine.num scope time) shortest

/-- Lets go of what is older than `keep for`. -/
def letGo (scope : Nat) (s : Source) : Timed :=
  if 0 < a.updated scope s && s.keep.any (a.after scope s · ≤ a.now) then (a.put scope s.name 0).put scope s.updated 0 else a

/-- It has something that has to be fetched again. -/
def ages (scope : Nat) (s : Source) : Bool :=
  let late := match s.fresh with
    | some fresh => a.after scope s fresh ≤ a.now
    | none => !(a.place scope s.name).fetched
  0 < a.updated scope s && (a.isOld scope s || late || a.now < a.updated scope s)

/-- Says whether it's old. -/
def says (scope : Nat) (s : Source) : Timed :=
  if a.ages scope s = a.isOld scope s then a else a.put scope s.old (if a.ages scope s then 1 else 0)

/-- Somebody sees it, and it has nothing or something old. -/
def wants (scope : Nat) (s : Source) : Bool :=
  (a.place scope s.name).seen = .now && (a.updated scope s = 0 || a.isOld scope s)

def by_ (time : Int) : Timed := { a with due := some (a.due.elim time (min time)) }

/-- Remembers when something is different by itself. -/
def expects (scope : Nat) (s : Source) : Timed :=
  let p := a.place scope s.name
  let b := if (a.run scope s).isNone && !a.isLoading scope s && a.wants scope s && a.now < p.again then a.by_ p.again else a
  if a.updated scope s ≤ 0 then b
  else
    let times := (if a.isOld scope s then [] else s.fresh.toList) ++ s.keep.toList
    times.foldl (fun b time => b.by_ (a.after scope s time)) b

/-- A test gave it its value, and it stays what the test said. -/
def given (scope : Nat) (s : Source) : Timed × List Out :=
  let run := a.run scope s
  let stays := run.any a.engine.control.waited
  let (b, outs) := if run.isSome && !stays then a.step (.cancel scope s.name) else (a, [])
  (if a.isLoading scope s = stays then b else b.put scope s.loading (if stays then 1 else 0), outs)

/-- Fetches it if it has to be. With `loading` and no run, a new version stopped it. -/
def fetches (scope : Nat) (s : Source) : Timed × List Out :=
  let p := a.place scope s.name
  if (a.run scope s).isSome then (if a.isLoading scope s then a else a.put scope s.loading 1, [])
  else if a.isLoading scope s || a.wants scope s && p.again ≤ a.now then
    (a.keep { p with expired := false }).step (.fetch scope s.name (if a.isLoading scope s then none else some s.loading))
  else (a, [])

/-- Looks at a source that something happened to: this is the only place where a fetch begins that no script asked for. -/
def look (t : Touch) : Timed × List Out :=
  match a.source t.scope t.name with
  | none => (a, [])
  | some s =>
    -- What `says` says about nothing isn't what the script said.
    let said := t.old && a.isOld t.scope s
    let a := (a.letGo t.scope s).says t.scope s
    if a.updated t.scope s < 0 then a.given t.scope s
    else
      let a := if t.old && (a.run t.scope s).isSome then a.keep { a.place t.scope s.name with expired := said } else a
      (a.expects t.scope s).fetches t.scope s

/-- The places for inputs that a test gave a value. Nothing could bring that back. -/
def byHand : List Nat := ((a.engine.control.scopes.filter (·.live)).filter fun s =>
  a.sources.any fun x => x.kind = s.kind && a.engine.num s.num x.updated < 0).map (·.num)

/-- Priority for looking after a touched source: shown or waited on by `get()` first, then covered, then background. -/
def touchPriority (t : Touch) : Nat :=
  let seen := (a.place t.scope t.name).seen
  if seen = .now || (a.engine.control.tasks.any fun task => task.fetches t.scope t.name && a.engine.control.waited task) then 0
  else if seen = .covered then 1
  else 2

def nextTouch : Option (Touch × List Touch) :=
  match a.touched.find? (fun t => a.touchPriority t = 0) with
  | some t => some (t, a.touched.erase t)
  | none => match a.touched.find? (fun t => a.touchPriority t = 1) with
    | some t => some (t, a.touched.erase t)
    | none => match a.touched with
      | t :: rest => some (t, rest)
      | [] => none

/-! ## What the engine does until all wait -/

/-- What comes next, or nothing when everything waits for the outside -/
def turn : Option (Timed × List Out) :=
  let k := a.engine.control
  if k.running.isSome || k.nextAfter.isSome then some (a.step .go)
  else match k.tasks.find? (·.ready) with
    | some t => some (a.step (.wake t.id))
    | none => match a.queue.find? k.canStart with
      | some q => some ({ a with queue := a.queue.erase q }.step (.on q.1 q.2))
      | none => match a.nextTouch with
        | some (t, rest) => some ({ a with touched := rest }.look t)
        | none =>
          if a.crowded then
            let (b, outs) := { a with crowded := false }.step (.forget kept a.byHand)
            some ({ b with places := b.places.filter fun p => b.engine.control.isLive p.scope }, outs)
          else none

/-! ## What comes from outside -/

/-- The time. The app says it before everything else that comes from outside. -/
def tick (now : Int) : Timed :=
  let back := now < a.now
  -- Nothing waits longer than from now on.
  let places := if back then a.places.map fun p => { p with again := min p.again (now + wait p.tries) } else a.places
  let a := { a with now, places }
  if back || a.due.any (· ≤ now) then { a with due := none }.touchSources else a

/-- The network is back, so nothing waits after a failure any more. -/
def online : Timed :=
  let places := a.places.map fun (p : Place) => { p with tries := 0, again := 0 }
  { a with places }.touchSources

/-- One with inputs stays as long as a screen shows it. -/
def holds (scope : Nat) (seen : Seen) : Timed :=
  match a.engine.control.scopes.find? fun s => s.num = scope && s.stay ≠ .always with
  | some s => if seen = .not then a else (a.step (.entry ((s.chain.drop 1).headD 0) s.kind s.key true)).1
  | none => a

/-- Which screens show a source -/
def show_ (scope name : Nat) (seen : Seen) : Timed × List Out :=
  if (a.source scope name).isNone then (a, [.refused])
  else
    let a := (a.keep { a.place scope name with seen }).holds scope seen
    if seen = .covered then (a, [])
    else
      let a := (a.keep { a.place scope name with tries := 0, again := 0 }).touch { scope, name }
      if seen = .now then (a, []) else { a with crowded := true }.step (.leave scope name)

/-- A new version. What the engine looks after goes on in it. -/
def load (new : Module) (now : Bool) : Timed × List Out :=
  let k := a.engine.control
  let old := k.code.head?.map (·.2)
  let (a, outs) := a.step (.load new now)
  if outs.contains .later then (a, outs)
  else
    let same (fn : Nat) : Bool := old.any fun old =>
      old.funs.any (·.1 = fn) && new.funs.any (·.1 = fn) && old.everys.find? (·.2 = fn) = new.everys.find? (·.2 = fn)
    let a := { a with
      queue := a.queue.filter (same ·.2), touched := [], places := a.places.filter fun p => new.sources.any (·.name = p.name) }
    let a := (a.engine.control.scopes.filter (·.live)).foldl (fun a s => a.begins s.num s.kind) a
    -- A fetch of the old code begins again in the new one, unless somebody waits for it.
    let runs := a.engine.control.tasks.filterMap fun t => match t.job with
      | .source name =>
        if a.engine.control.waited t then none else (a.source (t.scopes.headD 0) name).map fun s => (t.scopes.headD 0, s)
      | _ => none
    let (a, outs) := runs.foldl (fun (a, outs) (scope, s) =>
      let (b, more) := a.step (.cancel scope s.name)
      (b.put scope s.loading 1, outs ++ more)) (a, outs)
    (a.touchSources, outs)

def begin (m : Module) : Timed := ({ engine := .begin m } : Timed).begins 1 0

end Timed

end Drip.Live
