import Drip.Live.Memory

/-! The engine while requests are running and code changes: scopes, tasks, runs, versions. `docs/live.md` says it in words.

Small on purpose. A function is a list of steps without jumps, and a value is a number or a record. What is proved holds
for every module and every order of `Step`s, so the steps that a task takes could be any. -/

namespace Drip.Live

/-! ## Code -/

/-- What a function says about the screens. It counts when the task comes to a pause or its end: see `Drip/Live/Screens.lean`. -/
inductive Tells where
  /-- One more page on top. The number says which. -/
  | go
  /-- The only page from now on -/
  | open_
  /-- As `go`, and then the task waits for the answer with a `call` of `answers` -/
  | ask
  /-- Closes the page that this event came from, with an answer for whoever waits for it -/
  | back
  deriving DecidableEq, Repr

/-- The effect that waits until a page gives its answer. No phone hears of it. -/
def answers : Nat := 100

/-- One step of a function. `r` and `a` are registers. `up` counts outwards: 0 is the task's own scope, 1 the one around it. -/
inductive Ins where
  | num (r : Nat) (n : Int)
  | add (r a : Nat) (n : Int)
  /-- State of a scope -/
  | read (r up name : Nat)
  | write (up name a : Nat)
  /-- `+=`: adds the number in `a` to a state -/
  | more (up name a : Nat)
  | make (r : Nat)
  /-- State of the source with inputs of this kind and key right inside that scope. 0 when it isn't kept -/
  | peek (r up kind key name : Nat)
  | get (r a name : Nat)
  | set (a name r : Nat)
  /-- Asks the phone or a plugin, and waits. `undo` stands for `else undo`. Without it, a failure gives 0. -/
  | call (r effect a : Nat) (undo : Bool)
  /-- Calls the `single fn` of this name in that scope, and waits -/
  | single (r name up a : Nat) (undo : Bool)
  /-- Starts a function for each part, with the input in that register, and waits for all of them. Then r is 1 and the
  answers are in the registers after it. When one fails, r is 0. -/
  | together (r : Nat) (parts : List (Nat × Nat)) (undo : Bool)
  /-- Opens a scope inside that one, and closes the one of its kind that was open there -/
  | enter (up kind key : Nat)
  | exit (up kind : Nat)
  /-- Forgets what is saved for this key inside that scope. It closes when it's open. Many of a kind can be, for sources with inputs. -/
  | forget (up kind key : Nat)
  /-- Takes back all that the event changed, and goes on -/
  | undo
  /-- Ends the whole event from any depth. What it changed stays, so `else undo` is `undo` and then this. -/
  | quit
  | tell (what : Tells) (a : Nat)
  /-- The end, with an answer -/
  | done (a : Nat)
  | fail
  | bug
  deriving DecidableEq, Repr

/-- One `state` or `source` of a kind of scope. `ty` stands for the shape of its type. -/
structure Slot where
  kind : Nat
  name : Nat
  ty : Nat
  deriving DecidableEq, Repr

/-- What the engine sets by itself of a source: the names of its states. `name` is the value, and the function that fetches it. -/
structure Source where
  kind : Nat
  name : Nat
  /-- 0 when it was never fetched, less when a test gave the value by hand, and else the time -/
  updated : Nat
  old : Nat
  loading : Nat
  /-- `fresh for` and `keep for` -/
  fresh : Option Nat
  keep : Option Nat
  deriving DecidableEq, Repr

/-- What a page shows: sources of the app, and buttons, each with the function of the app that it starts -/
structure View where
  name : Nat
  shows : List Nat
  buttons : List Nat
  deriving DecidableEq, Repr

/-- Names are the same in each version: a source is fetched by the function with its name. -/
structure Module where
  slots : List Slot
  funs : List (Nat × List Ins)
  /-- The first value of a state, by its kind and name, or none when working it out has a bug. All others start as zero. -/
  firsts : List (Nat × Nat × Option Int)
  /-- Starts with `after`: the kind of the scope and the function -/
  afters : List (Nat × Nat)
  /-- The same for `every`, which begins again whenever it's over -/
  everys : List (Nat × Nat) := []
  /-- Those that the engine looks after -/
  sources : List Source := []
  views : List View := []
  deriving DecidableEq, Repr

/-- No state has one type in the first and another in the second. -/
def Module.fits (old new : Module) : Bool :=
  old.slots.all fun x => new.slots.all fun y => !(x.kind = y.kind && x.name = y.name) || x.ty = y.ty

/-! ## The engine -/

/-- How a task ended, for those that wait for it. -/
inductive Answer where
  | ok (v : Val)
  | failed
  /-- `else undo` in a part. The whole event goes back, whatever stands after `else` around it. -/
  | undone
  | bug
  deriving DecidableEq, Repr

inductive Wait where
  /-- Can go on -/
  | got (a : Answer)
  | call (n : Nat)
  /-- For the answer of that task, a run of a `single fn` -/
  | run (task : Nat)
  /-- Until that task is over. Then it asks again -/
  | turn (task : Nat)
  /-- For all of its parts -/
  | parts
  deriving DecidableEq, Repr

inductive Job where
  | event
  | source (name : Nat)
  | single (name : Nat) (input : Val)
  /-- An `on`, which never runs twice at once in a scope: one with `after` or `every` -/
  | on (name : Nat)
  /-- One of those that a `together` started, and which one -/
  | part (place : Nat)
  deriving DecidableEq, Repr

structure Task where
  id : Nat
  job : Job
  /-- The scope it began in, then those around it -/
  scopes : List Nat
  /-- The version it began in -/
  ver : Nat
  fn : Nat
  place : Nat := 0
  regs : List Val
  /-- Counts its pauses -/
  part : Nat := 0
  wait : Wait := .got (.ok (.num 0))
  /-- Where the answer goes, and what a failure does -/
  into : Nat := 0
  undo : Bool := false
  /-- For a part: the task that waits for it, then those around that one -/
  outers : List Nat := []
  deriving DecidableEq, Repr

/-- Who keeps a scope. A source with inputs has a scope of its own for each set of inputs, which is its key. Many of one
kind can be open. Nobody closes them, so they are forgotten at some time after no screen shows them. -/
inductive Stay where
  /-- A usual scope -/
  | always
  | shown
  /-- No screen shows it. The number grows with time -/
  | left (since : Nat)
  deriving DecidableEq, Repr

structure Scope where
  num : Nat
  kind : Nat
  key : Nat
  /-- Its own number, then those around it -/
  chain : List Nat
  /-- A closed scope stays until the running task pauses or ends. -/
  live : Bool := true
  stay : Stay := .always
  deriving DecidableEq, Repr

/-- Everything apart from memory. -/
structure Control where
  /-- The next number. Scopes, tasks, calls and versions all take theirs from here, so none is used twice. -/
  next : Nat
  /-- Newest first -/
  code : List (Nat × Module)
  scopes : List Scope
  /-- Those that wait, oldest first -/
  tasks : List Task
  running : Option Task
  /-- Starts with `after` that have to run before anything else does: the scope and the function -/
  due : List (Nat × Nat) := []
  /-- The running task has changed a scope, or taken back something that others may have seen. -/
  changed : Bool := false
  /-- Tasks that began because of an `after`. What these change starts none. -/
  quiet : List Nat := []
  deriving Repr

structure Engine where
  control : Control
  mem : Mem
  deriving Repr

inductive End where
  | done
  | failed
  | undone
  | bug
  | stopped
  deriving DecidableEq, Repr

/-- What the outside can see. A record is never shown, only that it is one. -/
inductive Out where
  | began (task ver : Nat)
  | start (call effect : Nat) (arg : Option Int)
  | cancel (call : Nat)
  | dropped (call : Nat)
  | ended (task : Nat) (how : End) (answer : Option Int)
  | opened (scope : Nat)
  | closed (scope : Nat)
  | loaded (ver : Nat)
  /-- The new version waits for the next start of the app -/
  | later
  /-- The run that is there already is the answer -/
  | joined (task : Nat)
  /-- Not now, or not there -/
  | refused
  /-- The code of a task isn't there. Proved never to happen -/
  | lost
  /-- For the screens. No phone hears of it -/
  | told (what : Tells) (n : Option Int)
  /-- `back` without a page to go back to -/
  | leave
  deriving DecidableEq, Repr

def Val.shown : Val → Option Int
  | .num n => some n
  | .row _ => none

/-- What a step does: to the control, to memory, and to the outside. -/
structure Plan where
  control : Control
  ops : List Op := []
  outs : List Out := []

namespace Control

/-- Every task, the running one first -/
def all (k : Control) : List Task := k.running.toList ++ k.tasks

def isLive (k : Control) (n : Nat) : Bool := k.scopes.any fun s => s.num = n && s.live

/-- The state that some loaded version knows, in the scopes that are there. -/
def declared (k : Control) (scope name : Nat) : Bool :=
  k.scopes.any fun s => s.num = scope && k.code.any fun c => c.2.slots.any fun x => x.kind = s.kind && x.name = name

/-- Between events: closed scopes go, old code that no task needs goes, and state that no loaded version knows goes. -/
def tidy (k : Control) : Control :=
  { k with
    scopes := k.scopes.filter (·.live)
    code := k.code.take 1 ++ (k.code.drop 1).filter fun c => k.tasks.any (·.ver = c.1) }

end Control

def Plan.tidy (p : Plan) : Plan :=
  if p.control.running.isSome then p
  else { p with control := p.control.tidy, ops := p.ops ++ [.keep p.control.tidy.declared] }

/-! ## Tasks -/

/-- A task that waits for one of `over` can go on, now that those are over. -/
def Task.free (over : List Nat) (a : Answer) (t : Task) : Task :=
  match t.wait with
  | .run n => if n ∈ over then { t with wait := .got a } else t
  | .turn n => if n ∈ over then { t with wait := .got (.ok (.num 0)) } else t
  | _ => t

/-- The task that began it all. All tasks with the same one are one event. -/
def Task.root (t : Task) : Nat := t.outers.getLast?.getD t.id

/-- A part of that task, or a part of a part -/
def Task.isIn (o : Nat) (t : Task) : Bool := t.outers.contains o

def Task.stopped (t : Task) : List Out :=
  match t.wait with
  | .call n => [.cancel n, .ended t.id .stopped none]
  | _ => [.ended t.id .stopped none]

/-- Some task of its event is picked. -/
def Control.whole (k : Control) (which : Task → Bool) (t : Task) : Bool := k.tasks.any fun x => which x && x.root = t.root

/-- Stops waiting tasks, always all of an event. What they changed before they paused stays. -/
def Control.stop (k : Control) (which : Task → Bool) : Plan :=
  let gone := k.tasks.filter (k.whole which)
  { control := { k with tasks := (k.tasks.filter (!k.whole which ·)).map (Task.free (gone.map (·.id)) .bug) }
    ops := gone.map (.settle ·.id)
    outs := gone.flatMap Task.stopped }

def Answer.good : Answer → Bool
  | .ok _ => true
  | _ => false

/-- What other events hear of it -/
def Answer.outside : Answer → Answer
  | .undone => .failed
  | a => a

def Job.place : Job → Nat
  | .part place => place
  | _ => 0

/-- Task `o` hears from a part. It can go on when none is left, or when this one failed. -/
def Task.hears (o place : Nat) (left : Bool) (a : Answer) (t : Task) : Task :=
  if t.id = o then match a with
    | .ok v => { t with regs := t.regs.set (t.into + 1 + place) v, wait := if left then t.wait else .got (.ok (.num 1)) }
    | _ => { t with wait := .got a }
  else t

/-- The task that waits for this part, if it's still there -/
def Control.outer (k : Control) (t : Task) : Option Task := t.outers.head?.bind fun o => k.tasks.find? (·.id = o)

/-- The running task is over, after `ops`. **What a part changed belongs to the task around it from now on**, to the time
before that one goes on. When a part fails, the others are cancelled first, and what they changed goes the same way. -/
def Control.over (k : Control) (t : Task) (a : Answer) (ops : List Op) (out : Out) : Plan :=
  match k.outer t with
  | some o =>
    let gone := k.tasks.filter fun x => !a.good && x.isIn o.id
    { control := { k with
        running := none
        tasks := (k.tasks.filter fun x => a.good || !x.isIn o.id).map
          (Task.hears o.id t.job.place (k.tasks.any (·.isIn o.id)) a) }
      ops := ops ++ (t :: gone).map (.give ·.id o.id (o.part - 1))
      outs := out :: gone.flatMap Task.stopped }
  | none =>
    { control := { k with running := none, tasks := k.tasks.map (Task.free [t.id] a.outside) }
      ops := ops ++ [.settle t.id]
      outs := [out] }

/-- Its function fetches a source: **in the version that the task began in**, its scope has a state with the name of the function. What the
newest version knows doesn't matter, because the code of the task sets the value. -/
def Control.brings (k : Control) (t : Task) : Bool :=
  (k.code.find? (·.1 = t.ver)).any fun c => c.2.slots.any fun x => x.name = t.fn &&
    k.scopes.any fun s => t.scopes.head? = some s.num && s.kind = x.kind

def endDone (k : Control) (t : Task) (v : Val) : Plan :=
  k.over t (.ok v) (match t.scopes with
    | scope :: _ => if k.brings t then [.write t.id t.part (.slot scope t.fn) (.set v)] else []
    | [] => []) (.ended t.id .done v.shown)

def endFailed (k : Control) (t : Task) : Plan := k.over t .failed [] (.ended t.id .failed none)

/-- Takes back all that the event of `t` changed, from its start on. **All at once**: if each task around a part did it when it goes on,
an `after` could run in between and see half of it. -/
def Control.backs (k : Control) (t : Task) : List Op := (t :: k.tasks.filter (·.root = t.root)).map (.back ·.id 0)

/-- `else undo` -/
def endUndone (k : Control) (t : Task) : Plan := k.over t .undone (k.backs t) (.ended t.id .undone none)

/-- Only what it changed since its last pause goes back. Those that wait for it have the bug too. -/
def endBug (k : Control) (t : Task) : Plan := k.over t .bug [.back t.id t.part] (.ended t.id .bug none)

/-- Its scopes are open, and nobody stopped the event that it's a part of. -/
def Control.canWait (k : Control) (t : Task) : Bool :=
  t.scopes.all k.isLive && t.outers.all fun o => k.tasks.any (·.id = o)

/-- The running task can't wait, so it's stopped with the rest of its event. -/
def endStopped (k : Control) (t : Task) : Plan :=
  let p := ({ k with running := none } : Control).stop (·.root = t.root)
  { control := { p.control with tasks := p.control.tasks.map (Task.free [t.id] .bug) }
    ops := .settle t.id :: p.ops
    outs := .ended t.id .stopped none :: p.outs }

/-- The running task waits. In a scope that is closed, it is stopped instead. -/
def pause (k : Control) (t : Task) (outs : List Out) : Plan :=
  if k.canWait t then
    { control := { k with running := none, tasks := k.tasks ++ [{ t with part := t.part + 1 }] }, outs }
  else endStopped k t

/-- Goes on with an answer. -/
def resume (k : Control) (t : Task) : Answer → Plan
  | .ok v => { control := { k with running := some { t with regs := t.regs.set t.into v } } }
  | .failed =>
    if t.undo then endUndone k t
    else { control := { k with running := some { t with regs := t.regs.set t.into (.num 0) } } }
  | .undone => endUndone k t
  | .bug => endBug k t

def newRegs (input : Val) : List Val := input :: List.replicate 7 (.num 0)

/-! ## Scopes -/

/-- A scope closes with everything inside it. -/
def Control.closing (k : Control) (which : Scope → Bool) : Control :=
  let gone := (k.scopes.filter fun s => s.live && which s).map (·.num)
  { k with scopes := k.scopes.map fun (s : Scope) => if s.chain.any (· ∈ gone) then { s with live := false } else s }

/-- Closes the scopes that `which` picks, and stops what waits there. -/
def Control.shut (k : Control) (which : Scope → Bool) : Plan :=
  let p := (k.closing which).stop fun t => !t.scopes.all (k.closing which).isLive
  { p with outs := p.outs ++ (k.scopes.filter fun s => s.live && !(k.closing which).isLive s.num).map (.closed ·.num) }

/-- The scope of this kind right inside `chain`. -/
def Scope.isIn (s : Scope) (chain : List Nat) (kind : Nat) : Bool := s.kind = kind && s.chain.drop 1 = chain

/-- What a state starts with. It's zero when nothing else is given, or when working it out has a bug. -/
def Module.start (m : Module) (kind name : Nat) : Int :=
  ((m.firsts.find? fun f => f.1 = kind && f.2.1 = name).bind (·.2.2)).getD 0

/-- The first values of the states of a kind that `which` picks, the zeros too: with two versions, the zero of the new one counts and
not what the old one starts with. -/
def Module.first (m : Module) (which : Nat → Nat → Bool) (scope kind : Nat) : List Op :=
  (m.slots.filter fun x => x.kind = kind && which kind x.name).map fun x => .first scope x.name (m.start kind x.name)

/-- Working out some first value of this kind has a bug. -/
def Control.badFirst (k : Control) (kind : Nat) : Bool := k.code.any fun c => c.2.firsts.any fun f => f.1 = kind && f.2.2.isNone

/-- Opening the scope that is open already changes nothing. A new one gets its first values, last those of the newest version,
so that these count. -/
def Control.openScope (k : Control) (chain : List Nat) (kind key : Nat) : Plan :=
  if !chain.all k.isLive || chain.isEmpty then { control := k }
  else if k.scopes.any fun s => s.live && s.isIn chain kind && s.key = key then { control := k }
  else
    let p := k.shut (·.isIn chain kind)
    { p with
      control := { p.control with
        next := k.next + 1
        scopes := p.control.scopes ++ [{ num := k.next, kind, key, chain := k.next :: chain }] }
      ops := p.ops ++ k.code.reverse.flatMap fun c => c.2.first (fun _ _ => true) k.next kind
      outs := p.outs ++ [.opened k.next] }

/-- The one with this key right inside `chain` -/
def Control.find (k : Control) (chain : List Nat) (kind key : Nat) : Option Scope :=
  k.scopes.find? fun s => s.live && s.isIn chain kind && s.key = key

/-! ## Sources with inputs -/

def Control.mark (k : Control) (scope : Nat) (stay : Stay) : Control :=
  { k with scopes := k.scopes.map fun s => if s.num = scope then { s with stay } else s }

/-- Finds the scope for these inputs, or adds it. **The others of its kind stay.** `shown` says that a screen shows it. -/
def Control.entry (k : Control) (scope kind key : Nat) (shown : Bool) : Plan :=
  match k.scopes.find? fun s => s.num = scope && s.live with
  | none => { control := k, outs := [.refused] }
  | some home => match k.find home.chain kind key with
    | some s => { control := if shown then k.mark s.num .shown else k }
    | none =>
      { control := { k with
          next := k.next + 1
          scopes := k.scopes ++ [{ num := k.next, kind, key, chain := k.next :: home.chain
                                   stay := if shown then .shown else .left k.next }] }
        outs := [.opened k.next] }

/-- What a fetch starts with: the inputs, if the source has some -/
def Control.keyOf (k : Control) (scope : Nat) : Int :=
  ((k.scopes.find? fun s => s.num = scope && s.stay ≠ .always).map (·.key)).getD 0

/-- Some task waits in this scope, or in one inside it. -/
def Control.isBusy (k : Control) (s : Scope) : Bool :=
  k.tasks.any fun t => t.scopes.any fun n => k.scopes.any fun c => c.num = n && c.chain.contains s.num

def Scope.since (s : Scope) : Nat := match s.stay with
  | .left n => n
  | _ => 0

/-- Nobody shows it, and no task needs it. -/
def Control.isIdle (k : Control) (s : Scope) : Bool :=
  s.live && (match s.stay with | .left _ => true | _ => false) && !k.isBusy s

/-- It may go: nobody needs it, and `held` doesn't name it. -/
def Control.isSpare (k : Control) (held : List Nat) (s : Scope) : Bool := k.isIdle s && !held.contains s.num

/-- Of the sources with inputs that may go, the `kept` that were left last stay. -/
def Control.goes (k : Control) (kept : Nat) (held : List Nat) (s : Scope) : Bool :=
  k.isSpare held s && kept ≤ (k.scopes.filter fun o => k.isSpare held o && s.since < o.since).length

def Control.forget (k : Control) (kept : Nat) (held : List Nat) : Plan := k.shut (k.goes kept held)

/-! ## Steps -/

/-- What a job has to be the only one of -/
def Job.key : Job → Option (Nat × Nat)
  | .event => none
  | .source name => some (0, name)
  | .single name _ => some (1, name)
  | .on name => some (2, name)
  | .part _ => none

/-- It's the run of this `single fn` or source in that scope. -/
def Task.runs (job : Job) (home : List Nat) (t : Task) : Bool := t.job.key = job.key && t.scopes = home

/-- The sources of the newest version -/
def Control.sources (k : Control) : List Source := (k.code.head?.map (·.2.sources)).getD []

/-- What a `Single` starts. `get()` of a source is a fetch like any other. -/
def Control.called (k : Control) (name : Nat) (home : List Nat) (input : Val) : Job × Val :=
  if k.sources.any (·.name = name) then (.source name, .num (k.keyOf (home.headD 0))) else (.single name input, input)

/-- A task for each function and its input. The first one gets the number `id`. -/
def Task.split (t : Task) (id place : Nat) : List (Nat × Val) → List Task
  | [] => []
  | (fn, input) :: rest =>
    { id, job := .part place, scopes := t.scopes, ver := t.ver, fn, regs := newRegs input, wait := .got (.ok input)
      outers := t.id :: t.outers } :: t.split (id + 1) (place + 1) rest

/-- What a task does next: its version is looked up each time, as it was when it began. -/
def Control.fetch (k : Control) (t : Task) : Option Ins := do
  let code ← k.code.find? (·.1 = t.ver)
  let fn ← code.2.funs.find? (·.1 = t.fn)
  return fn.2.getD t.place (.done 0)

/-- It only works something out: nobody else sees a difference. -/
def Ins.calm : Ins → Bool
  | .num .. | .add .. | .read .. | .make .. | .peek .. | .get .. => true
  | _ => false

/-- The task took back its event, and changed nothing since. -/
def Control.justUndid (k : Control) (t : Task) : Bool :=
  match (k.code.find? (·.1 = t.ver)).bind fun c => c.2.funs.find? (·.1 = t.fn) with
  | some f => ((f.2.take t.place).reverse.dropWhile Ins.calm).head? = some .undo
  | none => false

/-- One step of the running task. `k` is the control without it running. -/
def exec (k : Control) (m : Mem) (t : Task) (i : Ins) : Plan :=
  let reg (a : Nat) : Val := t.regs.getD a (.num 0)
  let next := { t with place := t.place + 1 }
  let go (t : Task) (ops : List Op := []) : Plan := { control := { k with running := some t }, ops }
  let put (r : Nat) (v : Val) : Task := { next with regs := t.regs.set r v }
  match i with
  | .num r n => go (put r (.num n))
  | .add r a n => match reg a with
    | .num x => go (put r (.num (x + n)))
    | .row _ => endBug k t
  | .read r up name => match t.scopes[up]? with
    | some scope => go (put r (look (.slot scope name) m.cells))
    | none => endBug k t
  | .write up name a => match t.scopes[up]? with
    | some scope => go next [.write t.id t.part (.slot scope name) (.set (reg a))]
    | none => endBug k t
  | .more up name a => match t.scopes[up]? with
    | some scope => match look (.slot scope name) m.cells, reg a with
      | .num _, .num d => go next [.write t.id t.part (.slot scope name) (.add d)]
      | _, _ => endBug k t
    | none => endBug k t
  | .make r => go (put r (.row m.rows)) [.make]
  | .peek r up kind key name => match k.find (t.scopes.drop up) kind key with
    | some s => go (put r (look (.slot s.num name) m.cells))
    | none => go (put r (.num 0))
  | .get r a name => match reg a with
    | .row x => go (put r (look (.field x name) m.cells))
    | .num _ => endBug k t
  | .set a name r => match reg a with
    | .row x => go next [.write t.id t.part (.field x name) (.set (reg r))]
    | .num _ => endBug k t
  | .call r effect a undo =>
    pause { k with next := k.next + 1 } { next with wait := .call k.next, into := r, undo }
      [.start k.next effect (reg a).shown]
  | .single r name up a undo =>
    let home := t.scopes.drop up
    let run := k.called name home (reg a)
    match (t :: k.tasks).find? (·.runs run.1 home) with
    | some o =>
      if o.job = run.1 && o.ver = t.ver then
        pause k { next with wait := .run o.id, into := r, undo } [.joined o.id]
      else -- It asks again later, so its registers stay as they are.
        pause k { t with wait := .turn o.id, into := t.regs.length, undo } []
    | none =>
      if home.isEmpty || !home.all k.isLive || !(k.code.any fun c => c.1 = t.ver && c.2.funs.any (·.1 = name)) then endBug k t
      else
        let new : Task :=
          { id := k.next, job := run.1, scopes := home, ver := t.ver, fn := name, regs := newRegs run.2, wait := .got (.ok run.2) }
        pause { k with next := k.next + 1, tasks := k.tasks ++ [new] } { next with wait := .run k.next, into := r, undo }
          [.began k.next t.ver]
  | .together r parts undo =>
    if parts.isEmpty || !(k.code.any fun c => c.1 = t.ver && parts.all fun x => c.2.funs.any (·.1 = x.1)) then endBug k t
    else if !k.canWait t then endStopped k t
    else
      let new := t.split k.next 0 (parts.map fun x => (x.1, reg x.2))
      pause { k with next := k.next + parts.length, tasks := k.tasks ++ new } { next with wait := .parts, into := r, undo }
        (new.map fun x => .began x.id t.ver)
  | .enter up kind key =>
    let around := t.scopes.drop up
    if !around.all k.isLive || around.isEmpty then endStopped k t
    -- The old one stays open when the new one can't start.
    else if k.badFirst kind && (k.find around kind key).isNone then endBug { k with next := k.next + 1 } t
    else
      let p := k.openScope around kind key
      { p with control := { p.control with running := some next } }
  | .exit up kind =>
    let p := k.shut (·.isIn (t.scopes.drop up) kind)
    { p with control := { p.control with running := some next } }
  | .forget up kind key =>
    let around := t.scopes.drop up
    if !around.all k.isLive || around.isEmpty then endStopped k t
    else
      let p := k.shut fun s => s.isIn around kind && s.key = key
      { p with control := { p.control with running := some next } }
  | .undo => go next (k.backs t)
  | .tell what a => { control := { k with running := some next }, outs := [.told what (reg a).shown] }
  | .quit => if k.justUndid t then endUndone k t else endStopped k t
  | .done a => endDone k t (reg a)
  | .fail => endFailed k t
  | .bug => endBug k t

inductive Step where
  /-- Something happened in this scope, for the function with this name -/
  | event (scope fn : Nat) (input : Int)
  /-- The running task takes one step -/
  | go
  /-- This task got what it waited for, and goes on -/
  | wake (task : Nat)
  /-- From the phone. `none` is a failure -/
  | answer (call : Nat) (a : Option Int)
  /-- A source is shown, or `refresh()` -/
  | refresh (scope name : Nat)
  /-- No screen shows the source any more -/
  | leave (scope name : Nat)
  /-- The engine cancels a fetch that nobody waits for -/
  | cancel (scope name : Nat)
  /-- The engine sets what it keeps of a source. Nobody can take that back -/
  | put (scope name : Nat) (n : Int)
  /-- The engine fetches a source. When `loading` names a state, it sets that first -/
  | fetch (scope name : Nat) (loading : Option Nat)
  /-- An `every` begins in this scope, for the first time or again -/
  | on (scope fn : Nat)
  /-- A source with inputs is shown, or asked for without a screen. Its number is for `refresh` and `leave` -/
  | entry (scope kind key : Nat) (shown : Bool)
  /-- Forgets sources with inputs that nobody needs, apart from so many and from these scopes -/
  | forget (kept : Nat) (held : List Nat := [])
  /-- A new version. `now` is for developing: it stops tasks that are in the way -/
  | load (new : Module) (now : Bool)
  /-- Cleanup: two rows change places -/
  | move (i j : Nat)
  /-- Cleanup: the rows from here on are free again -/
  | cut (n : Nat)
  deriving DecidableEq, Repr

/-- A new task in the newest version. -/
def Control.start (k : Control) (scope fn : Nat) (job : Job) (input : Val) : Plan :=
  match k.scopes.find? (fun s => s.num = scope && s.live), k.code with
  | some s, (ver, code) :: _ =>
    if code.funs.any (·.1 = fn) then
      { control := { k with
          next := k.next + 1
          running := some { id := k.next, job, scopes := s.chain, ver, fn, regs := newRegs input } }
        outs := [.began k.next ver] }
    else { control := k, outs := [.refused] }
  | _, _ => { control := k, outs := [.refused] }

def Task.fetches (scope name : Nat) (t : Task) : Bool := t.job = .source name && t.scopes.head? = some scope

/-- Runs `more` after `first`. -/
def Plan.andThen (first : Plan) (more : Control → Plan) : Plan :=
  let p := more first.control
  { p with ops := first.ops ++ p.ops, outs := first.outs ++ p.outs }

/-- Some `get()` waits for this task. -/
def Control.waited (k : Control) (t : Task) : Bool := k.tasks.any (·.wait = .run t.id)

/-- Its fetch is cancelled, unless somebody waits for it. -/
def Control.cancel (k : Control) (scope name : Nat) : Plan := k.stop fun t => t.fetches scope name && !k.waited t

/-- No screen shows it. What it holds stays. -/
def Control.leave (k : Control) (scope name : Nat) : Plan :=
  let p := k.cancel scope name
  if k.scopes.any fun s => s.num = scope && s.stay = .shown then
    { p with control := { p.control.mark scope (.left k.next) with next := k.next + 1 } }
  else p

/-! What these steps leave alone -/

theorem entry_tasks (k : Control) (scope kind key : Nat) (shown : Bool) :
    (k.entry scope kind key shown).control.tasks = k.tasks ∧ (k.entry scope kind key shown).control.running = k.running ∧
    (k.entry scope kind key shown).control.code = k.code ∧ k.next ≤ (k.entry scope kind key shown).control.next ∧
    (k.entry scope kind key shown).ops = [] := by
  unfold Control.entry
  split
  · exact ⟨rfl, rfl, rfl, Nat.le_refl _, rfl⟩
  · split
    · split <;> exact ⟨rfl, rfl, rfl, Nat.le_refl _, rfl⟩
    · exact ⟨rfl, rfl, rfl, Nat.le_succ _, rfl⟩

theorem leave_ops (k : Control) (scope name : Nat) :
    (k.leave scope name).ops = (k.cancel scope name).ops ∧
    (k.leave scope name).control.tasks = (k.cancel scope name).control.tasks ∧
    (k.leave scope name).control.running = k.running ∧ k.next ≤ (k.leave scope name).control.next := by
  unfold Control.leave
  simp only
  split
  · exact ⟨rfl, rfl, rfl, Nat.le_succ _⟩
  · exact ⟨rfl, rfl, rfl, Nat.le_refl _⟩

/-- This task begins again when it's over. -/
def Control.repeats (k : Control) (t : Task) : Bool := match t.job with
  | .on name => (k.code.find? (·.1 = t.ver)).any fun c => c.2.everys.any (·.2 = name)
  | _ => false

/-- An `every` that waits for its next turn -/
def Control.rests (k : Control) (t : Task) : Bool :=
  k.repeats t && t.part = 1 && match t.wait with | .call _ => true | _ => false

/-- Two versions are there, and tasks need both. An `every` that waits for its next turn needs none: it begins again in the new
one, maybe with another time. -/
def Control.full (k : Control) : Bool :=
  k.code.length ≥ 2 && k.code.all fun c => k.tasks.any fun t => t.ver = c.1 && !k.rests t

/-- This task can't stay when the new version comes. -/
def Control.inWay (k : Control) (new : Module) (t : Task) : Bool :=
  !k.code.all (·.2.fits new) || (k.full && t.ver = (k.code.getLast?.map (·.1)).getD 0) || k.rests t

/-- A new version comes between events. At most two stay: the newest, and one that tasks still need. -/
def Control.load (k : Control) (new : Module) (now : Bool) : Plan :=
  if (!k.code.all (·.2.fits new) || k.full) && !now then { control := k, outs := [.later] }
  else
    let p := k.stop (k.inWay new)
    -- State whose type changed starts again.
    let same (scope name : Nat) : Bool := k.scopes.all fun s => s.num ≠ scope || k.code.all fun c =>
      c.2.slots.all fun x => new.slots.all fun y =>
        !(x.kind = s.kind && x.name = name && y.kind = s.kind && y.name = name) || x.ty = y.ty
    { control := { p.control with next := k.next + 1, code := (k.next, new) :: k.code }
      ops := p.ops ++ .keep same :: k.scopes.flatMap fun s =>
        new.first (fun kind name => k.code.all fun c => !c.2.slots.any fun x => x.kind = kind && x.name = name &&
          new.slots.any fun y => y.kind = kind && y.name = name && y.ty = x.ty) s.num s.kind
      outs := p.outs ++ [.loaded k.next] }

/-- The same `on` doesn't run in that scope already. -/
def Control.canStart (k : Control) (start : Nat × Nat) : Bool :=
  !k.tasks.any fun t => t.job = .on start.2 && t.scopes.head? = some start.1

/-- What comes from outside, while nothing runs. -/
def Control.outside (k : Control) : Step → Plan
  | .event scope fn input => k.start scope fn .event (.num input)
  | .wake id => match k.tasks.find? (·.id = id) with
    | some t => match t.wait with
      | .got a => (resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a).tidy
      | _ => { control := k, outs := [.refused] }
    | none => { control := k, outs := [.refused] }
  | .answer call a => match k.tasks.find? (·.wait = .call call) with
    | some t => (resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t
        (match a with | some n => .ok (.num n) | none => .failed)).tidy
    | none => { control := k, outs := [.dropped call] }
  | .refresh scope name => match k.tasks.find? (·.fetches scope name) with
    | some t =>
      if k.code.head?.map (·.1) = some t.ver then { control := k, outs := [.joined t.id] }
      else ((k.stop (·.fetches scope name)).andThen fun k => k.start scope name (.source name) (.num (k.keyOf scope))).tidy
    | none => k.start scope name (.source name) (.num (k.keyOf scope))
  | .leave scope name => (k.leave scope name).tidy
  | .entry scope kind key shown => k.entry scope kind key shown
  | .on scope fn =>
    if k.canStart (scope, fn) then k.start scope fn (.on fn) (.num 0) else { control := k, outs := [.refused] }
  | .forget kept held => (k.forget kept held).tidy
  | .load new now => (k.load new now).tidy
  | _ => { control := k }

/-- The first `after` that has to run and can -/
def Control.nextAfter (k : Control) : Option (Nat × Nat) := k.due.find? k.canStart

/-- Sets a state that is there. What notes remember of it goes, so that nobody can take this back. -/
def Control.put (k : Control) (scope name : Nat) (n : Int) : List Op :=
  if k.isLive scope && k.declared scope name then [.keep fun s x => !(s = scope && x = name), .first scope name n] else []

/-- What the engine does by itself between two runs. -/
def Control.own (k : Control) : Step → Option Plan
  | .cancel scope name => some (k.cancel scope name).tidy
  | .put scope name n => some { control := k, ops := k.put scope name n }
  | .fetch scope name loading => some (
      if k.tasks.any (·.fetches scope name) then { control := k, outs := [.refused] }
      else
        let p := k.start scope name (.source name) (.num (k.keyOf scope))
        { p with ops := (loading.elim [] fun x => k.put scope x 1) ++ p.ops })
  | _ => none

/-- Every step apart from cleanup. While a task runs, or an `after` has to, only `go` and what the engine does by itself do something. -/
def act (k : Control) (m : Mem) (s : Step) : Plan :=
  match k.running with
  | some t =>
    if s = .go then match k.fetch t with
      | some i => (exec { k with running := none } m t i).tidy
      | none => { control := k, outs := [.lost] }
    else { control := k, outs := [.refused] }
  | none => match k.own s with
    | some p => p
    | none => match k.nextAfter with
      | some (scope, fn) =>
        if s = .go then { k with due := k.due.erase (scope, fn) }.start scope fn (.on fn) (.num 0)
        else { control := k, outs := [.refused] }
      | none => k.outside s

def Task.ready (t : Task) : Bool := match t.wait with
  | .got _ => true
  | _ => false

/-- The task that goes on in a step, if one does -/
def Control.acts (k : Control) (s : Step) : Option Task :=
  match k.running with
  | some t => if s = .go then some t else none
  | none => if k.nextAfter.isSome then none else match s with
    | .wake id => (k.tasks.find? (·.id = id)).filter (·.ready)
    | .answer call _ => k.tasks.find? (·.wait = .call call)
    | _ => none

/-- All starts with `after` of the newest version, in the scopes that are open -/
def Control.afters (k : Control) : List (Nat × Nat) :=
  (k.scopes.filter (·.live)).flatMap fun s =>
    (((k.code.head?.map (·.2.afters)).getD []).filter (·.1 = s.kind)).map fun a => (s.num, a.2)

def Op.takesBack : Op → Bool
  | .back .. => true
  | _ => false

/-- What this takes back was there before the last pause of `t`, so others may have seen it. -/
def Op.tookOld (t : Task) (m : Mem) : Op → Bool
  | .back task part => m.notes.any fun n => n.task = task && part ≤ n.part && !(n.task = t.id && n.part = t.part)
  | _ => false

/-- Task `t` changed something in this step that others can see: a scope, or by taking back. -/
def Plan.changes (p : Plan) (t : Task) (m : Mem) : Bool :=
  p.ops.any (·.tookOld t m) || p.outs.any fun o => match o with | .opened _ | .closed _ => true | _ => false

/-- What `t` changed since its last pause stays. -/
def Plan.keeps (p : Plan) (t : Task) (m : Mem) : Bool :=
  !p.ops.any Op.takesBack && (m.notes.any (fun n => n.task = t.id && n.part = t.part) ||
    p.ops.any fun o => match o with | .write .. => true | _ => false)

/-- The engine changed a state. -/
def Step.sets : Step → Bool
  | .put .. | .fetch _ _ (some _) => true
  | _ => false

/-- Remembers what a step means for the starts with `after`. **When a task comes to a pause or an end and something changed,
all of them are due**, unless an `after` began it. -/
def Plan.notice (p : Plan) (k : Control) (m : Mem) (s : Step) : Plan :=
  let rests := p.control.running.isNone
  let changed := match k.acts s with
    | some t => !k.quiet.contains t.id && (k.changed || p.changes t m || rests && p.keeps t m)
    | none => k.changed || (k.running.isNone && s.sets)
  -- One that waits for its turn keeps its place, and runs once.
  let waits := p.control.due.filter p.control.afters.contains
  let quiet : Bool := match k.acts s with
    | some t => k.quiet.contains t.id
    | none => k.running.isNone && k.nextAfter.isSome && s = .go
  { p with control := { p.control with
      changed := changed && !rests
      due := waits ++ if changed && rests then p.control.afters.filter (!waits.contains ·) else []
      quiet := if quiet then p.control.quiet ++ (List.range (p.control.next - k.next)).map (k.next + ·) else p.control.quiet } }

def plan (k : Control) (m : Mem) (s : Step) : Plan := (act k m s).notice k m s

/-! ## Cleanup -/

def Answer.move (p : Nat → Nat) : Answer → Answer
  | .ok v => .ok (v.move p)
  | .failed => .failed
  | .undone => .undone
  | .bug => .bug

def Wait.move (p : Nat → Nat) : Wait → Wait
  | .got a => .got (a.move p)
  | .call n => .call n
  | .run n => .run n
  | .turn n => .turn n
  | .parts => .parts

def Job.move (p : Nat → Nat) : Job → Job
  | .event => .event
  | .source name => .source name
  | .single name input => .single name (input.move p)
  | .on name => .on name
  | .part place => .part place

def Task.move (p : Nat → Nat) (t : Task) : Task :=
  { t with job := t.job.move p, regs := t.regs.map (·.move p), wait := t.wait.move p }

def Control.move (p : Nat → Nat) (k : Control) : Control :=
  { k with tasks := k.tasks.map (·.move p), running := k.running.map (·.move p) }

def Answer.below (n : Nat) : Answer → Bool
  | .ok v => v.below n
  | _ => true

def Wait.below (n : Nat) : Wait → Bool
  | .got a => a.below n
  | _ => true

def Job.below (n : Nat) : Job → Bool
  | .single _ input => input.below n
  | _ => true

def Task.below (n : Nat) (t : Task) : Bool := t.job.below n && t.regs.all (·.below n) && t.wait.below n

def Control.below (n : Nat) (k : Control) : Bool := k.tasks.all (·.below n) && k.running.all (·.below n)

/-- One step of the engine, and what the outside sees of it. -/
def Engine.step (e : Engine) : Step → Engine × List Out
  | .move i j =>
    if i < e.mem.rows && j < e.mem.rows then (⟨e.control.move (places i j), e.mem.move (places i j)⟩, []) else (e, [])
  | .cut n => if e.control.below n && e.mem.canCut n then (⟨e.control, e.mem.cut n⟩, []) else (e, [])
  | s =>
    let p := plan e.control e.mem s
    (⟨p.control, p.ops.foldl Mem.act e.mem⟩, p.outs)

/-- An app that just started: the scope of the whole app, and nothing in it. -/
def Engine.begin (m : Module) : Engine :=
  { control :=
      { next := 2, code := [(0, m)], scopes := [{ num := 1, kind := 0, key := 0, chain := [1] }], tasks := []
        running := none }
    mem := (m.first (fun _ _ => true) 1 0).foldl Mem.act {} }

/-- Many steps, one after the other. -/
def Engine.run (e : Engine) (steps : List Step) : Engine := steps.foldl (fun e s => (e.step s).1) e

/-- All that the outside sees. -/
def Engine.shown (e : Engine) : List Step → List Out
  | [] => []
  | s :: rest => (e.step s).2 ++ (e.step s).1.shown rest

end Drip.Live
