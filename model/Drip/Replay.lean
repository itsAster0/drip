import Drip.Read
import Drip.Show
import Drip.Tasks

/-! Does the calls that an engine made to the Rust interpreter, and prints what each of them gives here. The format is in
`docs/module.md`. So the model needs no engine of its own, and no rule of one can hide a mistake.

A call that the engine may not make, or a value of the wrong type, ends the app with `wrong`. -/

namespace Drip

/-- A value outside of the interpreter, as in `border.rs` -/
inductive Outer where
  | nil
  | int (n : Int64)
  | num (x : Float)
  | bool (b : Bool)
  | text (t : String)
  | list (items : Array Outer)
  | map (items : Array (Outer × Outer))
  | record (fields : Array Outer)
  | scope (n : Nat)
  deriving Inhabited

namespace Read

def nat : Read Nat := return (← u32).toNat

partial def outer : Read Outer := do
  match ← u8 with
  | 0 => return .nil
  | 1 => return .int (← u64).toInt64
  | 2 => return .num (Float.ofBits (← u64))
  | 3 => return .bool (← flag)
  | 4 => return .text (← text)
  | 5 => return .list (← list outer)
  | 6 => return .map (← list (return (← outer, ← outer)))
  | 7 => return .record (← list outer)
  | 8 => return .scope (← nat)
  | _ => failure

end Read

/-- One change of one value -/
inductive Change where
  | state (scope place j : Nat) (old : Value)
  | field (row k : Nat) (old : Value)

structure Held where
  mod : Module
  func : Func
  status : Status
  /-- Its inputs, when `same` can compare them -/
  began : Option (Array Value)
  part : Nat
  places : Array Nat

structure App where
  world : World := {}
  /-- The newest one is first. -/
  versions : List (Nat × Module × Array Nat) := []
  /-- The number of a kind of scope is its place here. -/
  kinds : Array Path := #[[]]
  /-- The states that got their first values, by scope and place -/
  there : Std.HashSet (Nat × Nat) := ∅
  tasks : Std.HashMap Nat Held := ∅
  changes : Array Change := #[]
  /-- What the last `Open` asked for -/
  opening : Path × Nat × Array Value := ([], 0, #[])
  parts : Nat := 1
  out : String := ""

namespace App

def steps : Nat := 10000
/-- What each run counts for its event, however short it is -/
def eachRun : Nat := 1000
/-- How many lists, maps and records can be inside each other in a value that goes outside -/
def deepest : Nat := 100
/-- How many items an `Ask` can copy -/
def mostCopies : Nat := 1000000

/-- `wrong` in the middle of an app -/
abbrev Do := StateT App (Except String)

def fail (why : String) : Do α := fun _ => .error why

def must (why : String) : Option α → Do α
  | some x => return x
  | none => fail why

def say (line : String) : Do Unit := modify fun a => { a with out := (a.out ++ line).push '\n' }

def isScope (w : World) (n : Nat) (p : Option Path) : Bool :=
  match w.scopes[n]?, p with
  | some x, some p => x.path == p
  | _, _ => false

def isOpen (w : World) (n : Nat) : Bool := (w.scopes[n]?).any (!·.gone)

/-- A value from outside, when it has this type. Its records are new, and need notes. -/
partial def inward (m : Module) (depth : Nat) (t : Option Ty) (v : Outer) (w : World) : Option (Value × World) :=
  if depth > deepest then none else
  let all (xs : Array (Option Ty × Outer)) (w : World) : Option (Array Value × World) :=
    xs.foldlM (init := (#[], w)) fun (done, w) (t, x) => do
      let (v, w) ← inward m (depth + 1) t x w
      return (done.push v, w)
  match t, v with
  | some .int, .int n => some (.int n, w)
  | some .num, .num x => some (.num x, w)
  | some .bool, .bool b => some (.bool b, w)
  | some .text, .text t => some (.text t, w)
  | some (.opt _), .nil => some (.nil, w)
  | some (.record _), .nil => some (.record 0, w)
  | some (.func _), .nil => some (.noFunc, w)
  | some (.opt t), v => (inward m depth (m.ty t) v w).map fun (v, w) => (.some v, w)
  | some (.list t), .list xs => (all (xs.map (m.ty t, ·)) w).map fun (xs, w) => (.list xs, w)
  | some (.map k t), .map xs => do
    let (keys, w) ← all (xs.map (m.ty k, ·.1)) w
    let (values, w) ← all (xs.map (m.ty t, ·.2)) w
    let keys ← keys.mapM Value.key?
    if keys.toList.Pairwise (· ≠ ·) then return (.map (keys.zip values), w) else none
  | some (.record r), .record xs => do
    let types ← m.fieldsOf r
    if types.size ≠ xs.size then none
    let (fields, w) ← all ((types.map m.ty).zip xs) w
    return (.record (w.rows.size + 1), { w with rows := w.rows.push { mod := m, record := r, fields } })
  | some (.scope k), .scope n => if n = 0 || isScope w n (m.path k.toNat) then some (.scope n, w) else none
  | _, _ => none

def inwards (m : Module) (types : Array (Option Ty)) (xs : Array Outer) (w : World) : Option (Array Value × World) :=
  if types.size ≠ xs.size then none
  else (types.zip xs).foldlM (init := (#[], w)) fun (done, w) (t, x) => do
    let (v, w) ← inward m 0 t x w
    return (done.push v, w)

/-- Whether a value can go outside. The state counts what may still be copied. -/
partial def measure (m : Module) (w : World) (depth : Nat) (t : Option Ty) (v : Value) : StateT Nat (Except Bug) Unit := do
  let take (n : Nat) : StateT Nat (Except Bug) Unit := fun left => if n ≤ left then .ok ((), left - n) else .error .Time
  if depth > deepest then throw .Depth
  match v, t with
  | .text t, _ => take (t.utf8ByteSize / 8)
  | .some v, some (.opt t) => measure m w depth (m.ty t) v
  | .list xs, some (.list t) => do
    take xs.size
    for x in xs do measure m w (depth + 1) (m.ty t) x
  | .map xs, some (.map k t) => do
    take xs.size
    for (key, x) in xs do
      measure m w (depth + 1) (m.ty k) key.value
      measure m w (depth + 1) (m.ty t) x
  | .record (n + 1), some (.record r) => do
    take 1
    for (t, x) in ((m.fieldsOf r).getD #[]).zip ((w.rows[n]?.map Row.fields).getD #[]) do
      measure m w (depth + 1) (m.ty t) x
  | _, _ => return ()

partial def outward (m : Module) (w : World) (t : Option Ty) (v : Value) : String :=
  let many (xs : Array String) := " ".intercalate xs.toList
  match v, t with
  | .some v, some (.opt t) => outward m w (m.ty t) v
  | .list xs, some (.list t) => "[" ++ many (xs.map (outward m w (m.ty t))) ++ "]"
  | .map xs, some (.map k t) =>
    "{" ++ many (xs.map fun (key, x) => outward m w (m.ty k) key.value ++ ":" ++ outward m w (m.ty t) x) ++ "}"
  | .record 0, _ | .noFunc, _ => "nil"
  -- Outside it only counts that there is one.
  | .func _ _, _ => "()"
  | .record (n + 1), some (.record r) =>
    "(" ++ many ((((m.fieldsOf r).getD #[]).zip ((w.rows[n]?.map Row.fields).getD #[])).map fun (t, x) =>
      outward m w (m.ty t) x) ++ ")"
  | v, t => putValue m w 0 t "" v

/-- What the state with this number is -/
def stateOf (w : World) (place : Nat) : Do (Module × ScopeState × Array UInt16) := do
  let (m, k) ← must "a state" w.known[place]?
  let (state, types) ← must "a state" (m.stateAt k)
  return (m, state, types)

/-- All states of all open scopes, as `Vm::show_states` writes them -/
def showStates : Do String := do
  let w := (← get).world
  let mut out := ""
  let scopes := w.scopes.toList.filter fun (_, x) => !x.gone
  for (n, x) in scopes.mergeSort (·.1 ≤ ·.1) do
    out := out ++ toString n ++ ":"
    for place in [0:w.known.size] do
      let (m, state, types) ← stateOf w place
      if m.path state.scope.toNat = some x.path then
        for (t, v) in types.zip (m.held w n place types) do
          out := putValue m w 0 (m.ty t) (out.push ' ') v
    out := out.push '\n'
  return out

instance : Inhabited World := ⟨{}⟩

/-- The world as it is after the last whole instruction. An `End` has it only when the task goes on. -/
partial def last (m : Module) (s : State) : World :=
  match m.step s with
  | .ok s => last m s
  | .error _ => s.world

/-- What the engine hears at this instruction. It can look at numbers and texts, and only keeps the rest. What is for a start it
keeps whole. -/
def heard (m : Module) (s : State) : Option String := do
  let i ← s.func.code[s.pc]?
  if i.op ≠ .Tell then none
  let tell ← m.tells[i.at]?
  let .ok told := m.told s i | none
  let (name, keeps) ← match tell.to with
    | .effect k => (m.effects[k.toNat]?).map (·.name, false)
    | .start k => (m.starts[k.toNat]?).map (·.name, true)
  let shown := told.map fun (x, what) =>
    let what := match what with
      | .start name => putText "start " name
      | .value v =>
        let looks := match m.ty x.type with
          | some .int | some .num | some .bool | some .text => true
          | some (.opt t) => m.ty t == some Ty.text
          | _ => false
        if looks && !keeps then outward m s.world (m.ty x.type) v else "held"
    s!" {x.number}={what}"
  return s!"tells {name}{String.join shown}"

instance : Inhabited End := ⟨.stopped⟩

/-- As `Module.run`, with what the engine heard -/
partial def listen (m : Module) (s : State) (lines : Array String) : End × Array String :=
  let line := heard m s
  match m.step s with
  | .ok s => listen m s (match line with | some line => lines.push line | none => lines)
  | .error e => (e, lines)

/-- Until the end or a pause, with the changes that it made -/
def go (m : Module) (part : Nat) (current : Nat → Path → Option Nat) (s : State) : Do End := do
  let w ← modifyGet fun a => (a.world, { a with world := {} })
  let s := { s with world := { w with part, current, notes := [] } }
  let (e, lines) := listen m s #[]
  for line in lines do say line
  let w := match e with
    | .done _ w => w
    | .rest _ s => s.world
    | _ => last m s
  let changes := w.notes.reverse.toArray.flatMap fun note => match note with
    | .state scope place old => old.mapIdx fun j v => Change.state scope place j v
    | .field row k old => #[Change.field row k old]
  modify fun a => { a with world := { w with notes := [] }, changes := a.changes ++ changes }
  return match e with
    | .done results _ => .done results {}
    | .rest what s => .rest what { s with world := {} }
    | e => e

def newPart : Do Nat := modifyGet fun a => (a.parts + 1, { a with parts := a.parts + 1 })

/-- As `first_values` in Rust: how many states had a bug -/
def firstValues (scope : Nat) (all : Bool) (current : Nat → Path → Option Nat) : Do Nat := do
  let mut bugs := 0
  for (_, m, places) in (← get).versions do
    for h : k in [0:m.states.size] do
      let state := m.states[k]
      let place ← must "a place" places[k]?
      let a ← get
      if !isScope a.world scope (m.path state.scope.toNat) || a.there.contains (scope, place) then continue
      set { a with there := a.there.insert (scope, place) }
      let f ← must "a function" m.funcs[state.first.toNat]?
      let inputs := if state.scope = 0 then #[] else #[.scope scope]
      match ← go m (← newPart) current { f.begin inputs steps {} places with quiet := true } with
      | .done results _ =>
        modify fun a => { a with world.states := a.world.states.insert (scope, place) results }
      -- It may open one of many, but nothing answers it.
      | .bug _ | .stopped | .rest (.asks .Open _ _) _ =>
        bugs := bugs + 1
        if !all then return bugs
      | _ => fail "a first value that waits"
  return bugs

def held (n : Nat) : Do Held := do must "a task" (← get).tasks[n]?

def hold (n : Nat) (t : Held) : Do Unit := modify fun a => { a with tasks := a.tasks.insert n t }

/-- `same` can compare values of these types. -/
def plain (types : Array (Option Ty)) (inputs : Array Value) : Option (Array Value) :=
  if types.all fun t => match t with
    | some .int | some .num | some .bool | some .text | some (.scope _) => true
    | _ => false
  then some inputs else none

def start (n : Nat) (m : Module) (f : Func) (places : Array Nat) (inputs : Array Value) : Do Unit := do
  hold n {
    mod := m, func := f, part := ← newPart, places, began := plain (f.takes m) inputs
    status := .runs (f.begin inputs steps {} places) }

/-- The row that a task waits at, with what it asked -/
def waiting (t : Held) (op : Op) : Do (Nat × Array Value × State) := do
  match t.status with
  | .waits (.asks o k inputs) s => if o = op then return (k, inputs, s) else fail "waits for something else"
  | _ => fail "doesn't wait"

def goesOn (n : Nat) (t : Held) (s : State) (results : Array Value) : Do Unit := do
  hold n { t with status := .runs (← must "results" (s.answer t.mod results)) }

def sameValues (xs ys : Array Value) : Bool :=
  xs.size = ys.size && (xs.zip ys).all fun
    | (.int x, .int y) => x = y
    | (.num x, .num y) => x.toBits = y.toBits
    | (.bool x, .bool y) => x = y
    | (.text x, .text y) => x = y
    | (.scope x, .scope y) => x = y
    | _ => false

/-- The scopes that its functions are inside of, from the last one on -/
def inside (s : State) : List Nat :=
  let all := (s.func, s.regs) :: s.stack.map fun f => (f.func, f.regs)
  (all.filterMap fun (f, regs) => if f.inside then
    (match (regs[0]? : Option Value) with | some (.scope n) => some n | _ => none) else none).eraseDups

/-- The world with a scope that isn't open any more -/
def close (n : Nat) : Do Unit := modify fun a =>
  let places := List.range a.world.known.size
  { a with
    world := { a.world with
      scopes := a.world.scopes.modify n ({ · with gone := true })
      states := places.foldl (fun states place => states.erase (n, place)) a.world.states }
    there := places.foldl (fun there place => there.erase (n, place)) a.there }

def putBack : Change → Do Unit
  | .state scope place j old => do
    let w := (← get).world
    if isOpen w scope then
      let (m, _, types) ← stateOf w place
      let values := (m.held w scope place types).setIfInBounds j old
      modify fun a => { a with world.states := a.world.states.insert (scope, place) values }
  | .field row k old => modify fun a =>
    { a with world.rows := a.world.rows.modify row fun r => { r with fields := r.fields.setIfInBounds k old } }

/-- `before` and `after` are how many steps its event has taken by the count of the engine. That one also counts what is copied,
which isn't known here. -/
def runTask (n before after : Nat) (current : Nat → Path → Option Nat) : Do Unit := do
  let t ← held n
  let .runs s := t.status | fail "it can't run"
  -- The task is only here now, so its lists change in place.
  modify fun a => { a with tasks := a.tasks.erase n }
  let s := { s with steps := min s.steps (steps - before) }
  let mut e ← go t.mod t.part current s
  if let .rest _ now := e then
    let least := before + (s.steps - now.steps) + eachRun
    if after < least || least + mostCopies / 64 < after then fail "another count of steps"
  if let .rest (.asks .Ask k inputs) _ := e then
    let effect ← must "an effect" t.mod.effects[k]?
    let w := (← get).world
    let all := (effect.inputs.zip inputs).forM fun (ty, v) => measure t.mod w 0 (t.mod.ty ty) v
    if let .error b := all.run mostCopies then e := .bug b
  let kindOf (p : Option Path) : Do Nat := do must "a kind" (p.bind (← get).kinds.idxOf?)
  let what ← match e with
    | .rest (.asks .Ask k _) _ => pure s!"ask {(t.mod.effects[k]?.map (·.name)).getD ""}"
    | .rest (.asks .Single k inputs) _ => do
      let f ← must "a start" (t.mod.startFunc k)
      let scope := if f.inside then match (inputs[0]? : Option Value) with | some (.scope n) => n | _ => 0 else 1
      pure s!"single {(t.mod.starts[k]?.map (·.name)).getD ""} {scope}"
    | .rest (.asks .Together k _) _ => pure s!"together {(t.mod.groups[k]?.map (·.size)).getD 0}"
    | .rest (.asks op k inputs) _ => do
      let kind ← must "a kind" (t.mod.kind? k)
      let path ← must "a kind" (t.mod.path k)
      let (parent, key) := if kind.parent = 0 then (1, inputs) else match (inputs[0]? : Option Value) with
        | some (.scope n) => (n, inputs.extract 1 inputs.size)
        | _ => (0, #[])
      if op = .Forget then
        let w := (← get).world
        let shown := (kind.key.zip key).toList.map fun (ty, v) => outward t.mod w (t.mod.ty ty) v
        pure s!"forget {parent} {← kindOf (some path)} {" ".intercalate shown}"
      else
        modify fun a => { a with opening := (path, parent, key) }
        pure s!"open {parent} {← kindOf (some path)}"
    | .rest (.close n) _ => pure s!"close {n}"
    | .rest .undo _ => pure "undo"
    | .done .. => pure "done"
    | .stopped => pure "stopped"
    | .bug b => pure ("bug " ++ b.name)
    | .wrong => fail "wrong type"
  let (status, part) ← match e with
    | .rest (.asks op k inputs) s =>
      if op = .Forget then pure (Status.runs (← must "results" (s.answer t.mod #[])), t.part)
      else if op = .Open then pure (Status.waits (.asks op k inputs) s, t.part)
      else pure (Status.waits (.asks op k inputs) { s with steps }, ← newPart)
    | .rest _ s => pure (Status.runs s, t.part)
    | .done results _ => pure (Status.over results, t.part)
    | _ => pure (Status.stopped, t.part)
  hold n { t with status, part }
  say s!"{n} {what}, {(← get).changes.size} changes\n{← showStates}"

open Read in
/-- What `current` answered in this call -/
def currents : Read (Array (Nat × Nat × Nat)) := list (return (← nat, ← nat, ← nat))

def currentOf (a : App) (all : Array (Nat × Nat × Nat)) (parent : Nat) (p : Path) : Option Nat :=
  (all.find? fun (around, kind, _) => around = parent && a.kinds[kind]? == some p).bind fun (_, _, n) =>
    if n = 0 then none else some n

open Read in
/-- One call: reads it, and does it -/
def call : Read (Do Unit) := do
  match ← u8 with
  | 0 =>
    let version ← nat
    let size ← nat
    let start ← get
    let some m := readModule ((← read).extract start (start + size)) | failure
    set (start + size)
    return do
      if !m.check then fail "refused"
      let a ← get
      let (world, places) := a.world.load m
      let kinds := (List.range m.scopes.size).foldl (init := a.kinds) fun kinds k => match m.path (k + 1) with
        | some p => if kinds.contains p then kinds else kinds.push p
        | none => kinds
      set { a with world, kinds, versions := (version, m, places) :: a.versions }
  | 1 =>
    let version ← nat
    return modify fun a => { a with versions := a.versions.filter (·.1 ≠ version) }
  | 2 =>
    let n ← nat
    let all ← currents
    return do
      if n ≠ 1 then
        let (path, parent, key) := (← get).opening
        if (← get).world.scopes.contains n then fail "a scope again"
        modify fun a => { a with world.scopes := a.world.scopes.insert n { path, parent, key } }
      let bugs ← firstValues n false (currentOf (← get) all)
      say s!"open {bugs == 0}"
  | 3 =>
    let all ← currents
    return do
      let a ← get
      let scopes := (a.world.scopes.toList.filter fun (_, x) => !x.gone).map (·.1)
      let mut bugs := 0
      for n in scopes.mergeSort do bugs := bugs + (← firstValues n true (currentOf a all))
      say s!"fill {bugs}"
  | 4 =>
    let n ← nat
    return close n
  | 5 =>
    let change ← nat
    return do putBack (← must "a change" (← get).changes[change]?)
  | 6 =>
    let scope ← nat
    let first ← nat
    return do
      let w := (← get).world
      let mut before := 0
      for place in [0:w.known.size] do
        if before = first then
          modify fun a => { a with
            world.states := a.world.states.erase (scope, place)
            there := a.there.erase (scope, place) }
          return
        before := before + (← stateOf w place).2.2.size
      fail "a state"
  | 7 =>
    let n ← nat
    let version ← nat
    let k ← nat
    let scope ← nat
    let xs ← list outer
    return do
      let (_, m, places) ← must "a version" ((← get).versions.find? (·.1 = version))
      let f ← must "a start" (m.startFunc k)
      let types := f.takes m
      let w := (← get).world
      let first : Option (Array Value) := if !f.inside then some #[] else match (types[0]? : Option (Option Ty)) with
        | some (some (.scope kind)) =>
          if isOpen w scope && isScope w scope (m.path kind.toNat) then some #[.scope scope] else none
        | _ => none
      let good := do
        let first ← first
        let (xs, w) ← inwards m (types.extract first.size types.size) xs w
        return (first ++ xs, w)
      match good with
      | some (inputs, world) =>
        modify ({ · with world })
        start n m f places inputs
        say "begin true"
      | none => say "begin false"
  | 8 =>
    let n ← nat
    let caller ← nat
    return do
      let c ← held caller
      let (k, inputs, _) ← waiting c .Single
      start n c.mod (← must "a start" (c.mod.startFunc k)) c.places inputs
  | 9 =>
    let n ← nat
    let caller ← nat
    let part ← nat
    return do
      let c ← held caller
      let (k, inputs, _) ← waiting c .Together
      let fs ← must "a group" (c.mod.groupFuncs k)
      let f ← must "a part" fs[part]?
      let first := ((fs.take part).map fun f => (f.takes c.mod).size).sum
      start n c.mod f c.places (inputs.extract first (first + (f.takes c.mod).size))
  | 10 =>
    let n ← nat
    let before ← nat
    let all ← currents
    let after ← nat
    return do runTask n before after (currentOf (← get) all)
  | 11 =>
    let n ← nat
    return modify fun a => { a with tasks := a.tasks.erase n }
  | 12 =>
    let n ← nat
    let xs ← list outer
    return do
      let t ← held n
      let (k, inputs, s) ← waiting t .Ask
      let effect ← must "an effect" t.mod.effects[k]?
      let w := (← get).world
      let asked := (effect.inputs.zip inputs).toList.map fun (ty, v) => outward t.mod w (t.mod.ty ty) v
      let good ← match inwards t.mod (effect.results.map t.mod.ty) xs w with
        | some (results, world) => do
          modify ({ · with world })
          goesOn n t s results
          pure true
        | none => pure false
      say s!"{inside s} asked {" ".intercalate asked}, answer {good}"
  | 13 =>
    let n ← nat
    let scope ← nat
    return do
      let t ← held n
      let (k, inputs, s) ← waiting t .Open
      let kind ← must "a kind" (t.mod.kind? k)
      let x ← must "a scope" (← get).world.scopes[scope]?
      let around := if kind.parent = 0 then #[] else #[Value.scope x.parent]
      let right := !x.gone && some x.path == t.mod.path k && sameValues inputs (around ++ x.key)
      goesOn n t s #[.scope scope]
      say (if right then "opened, the key is right" else "opened, the key is wrong")
  | 14 =>
    let run ← nat
    let caller ← nat
    return do
      let r ← held run
      let c ← held caller
      let (_, inputs, s) ← waiting c .Single
      let .over results := r.status | fail "a run that isn't done"
      goesOn caller c s results
      say s!"pass, same {r.began.any (sameValues inputs)}"
  | 15 =>
    let caller ← nat
    let parts ← list nat
    return do
      let c ← held caller
      let (k, _, s) ← waiting c .Together
      let fs ← must "a group" (c.mod.groupFuncs k)
      let mut all := #[]
      let mut failed := []
      for (part, f) in parts.toList.zip fs do
        if part = 0 then all := all ++ f.results.map c.mod.zero
        else
          let .over results := (← held part).status | fail "a part that isn't done"
          all := all ++ results
          failed := failed ++ [match (results[0]? : Option Value) with | some (.bool b) => b | _ => false]
      goesOn caller c s all
      say s!"join {failed}"
  | _ => failure

/-- All calls of one app -/
partial def calls (bytes : ByteArray) (at_ : Nat) (a : App) : String :=
  if at_ ≥ bytes.size then a.out
  else match (call.run bytes).run at_ with
    | none => a.out ++ "a call that can't be read\n"
    | some (act, next) => match act.run { a with out := "" } with
      | .ok (_, new) => a.out ++ calls bytes next new
      | .error why => a.out ++ s!"wrong: {why}\n"

end App

def appLines (bytes : ByteArray) : String := "app\n" ++ App.calls bytes 0 {}

end Drip
