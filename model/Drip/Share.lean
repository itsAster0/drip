import Drip.Run

/-! Lists and maps as places in a memory, with the mark that says one is shared. An owned one without the mark is changed in
place.

[ShareGood](ShareGood.lean) proves that nobody can see that. This interpreter has all instructions that one task runs by
itself. At one for states, scopes, other tasks, what it tells or what comes from the phone it ends with `leftOut`, and nothing is said about what
comes after.
[Others](Others.lean) has the rule for those. -/

namespace Drip.Share

inductive Val where
  /-- What never changes: numbers, texts, `nil`, and the number of a record or scope -/
  | plain (x : Value)
  /-- The list or map at this place in memory -/
  | ref (p : Nat)
  /-- An optional value that is there. What is in it has the mark. -/
  | some (v : Val)
  /-- A function, and the place of what it took along. That is a list which always has the mark, as its items do, and nobody
  changes it. -/
  | func (k p : Nat)
  /-- What was never written -/
  | junk
  deriving Inhabited

def Val.sortKey : Val → SortKey
  | .plain x => x.sortKey
  | _ => .other

/-- Who owns a list or map in memory. -/
inductive Owner where
  /-- Owned by at most one register of the running task (never in a field, state, note, list, map, opt or func). -/
  | reg
  /-- Owned solely by field `k` of record `row` (and in no register, state, note, list, map, opt, func or other field). -/
  | field (row k : Nat)
  /-- Owned solely by state `(scope, slot)` (and in no register, field, note, list, map, opt, func or other state). -/
  | state (scope slot : Nat)
  /-- Shared: may be in any number of places; copied before any change. -/
  | shared
  deriving DecidableEq, Inhabited

instance : LawfulBEq Owner where
  eq_of_beq {a b} h := by cases a <;> cases b <;> simp_all [BEq.beq]
  rfl {a} := by cases a <;> simp [BEq.beq]

structure Cell where
  owner : Owner
  /-- Of a map, in the order of its values. A list has none. -/
  keys : Option (Array Key) := none
  items : Array Val

abbrev Cells := Array Cell

structure Waiting where
  func : Func
  pc : Nat
  regs : Array Val

structure State where
  func : Func
  pc : Nat := 0
  regs : Array Val
  stack : List Waiting := []
  depth : Nat := 1
  steps : Nat
  cells : Cells := #[]
  /-- The fields of the records, with the same numbers as in `Run`. A record isn't copied, so it needs no mark. What is in a
  field has one. -/
  rows : Array (Array Val) := #[]

inductive End where
  | done (results : Array Val) (cells : Cells) (rows : Array (Array Val))
  | bug (b : Bug)
  | wrong
  /-- An instruction that isn't in this file -/
  | leftOut
  deriving Inhabited

abbrev Run := Except End

/-- What `Run` does with numbers and texts, which is the same here -/
def lift : Drip.Run α → Run α
  | .ok a => .ok a
  | .error (.bug b) => .error (.bug b)
  | .error _ => .error .wrong

/-- What `AddF` puts in place of `old` -/
def sum (old more : Val) (less : Bool) : Run Val :=
  match old, more with
  | .plain x, .plain y => do .ok (.plain (← lift (Drip.sum x y less)))
  | _, _ => .error .wrong

/-- Sets the shared mark on a list or map. What is in an optional value has it already. -/
def share (cells : Cells) : Val → Cells
  | .ref p => cells.modify p fun c => { c with owner := .shared }
  | _ => cells

namespace State

/-- The bits of a register, whether it's set or not -/
def get (s : State) (r : Nat) : Run Val :=
  match s.regs[r]? with | some v => .ok v | none => .error .wrong

/-- The plain value in a register, as `f` reads it -/
def plain (s : State) (r : Nat) (f : Value → Option α) : Run α :=
  match s.regs[r]? with
  | some (.plain x) => match f x with | some a => .ok a | none => .error .wrong
  | _ => .error .wrong

def int (s : State) (r : Nat) : Run Int64 := s.plain r fun | .int n => some n | _ => none
def num (s : State) (r : Nat) : Run Float := s.plain r fun | .num x => some x | _ => none
def bool (s : State) (r : Nat) : Run Bool := s.plain r fun | .bool b => some b | _ => none
def text (s : State) (r : Nat) : Run String := s.plain r fun | .text t => some t | _ => none
def record (s : State) (r : Nat) : Run Nat := s.plain r fun | .record n => some n | _ => none
def key (s : State) (r : Nat) : Run Key := s.plain r Value.key?

def pair (s : State) (b c : Nat) : Run (Int64 × Int64) :=
  match s.regs[b]?, s.regs[c]? with
  | some (.plain (.int x)), some (.plain (.int y)) => .ok (x, y)
  | some (.plain (.bool x)), some (.plain (.bool y)) => .ok (x.toInt64, y.toInt64)
  | some (.plain (.scope x)), some (.plain (.scope y)) => .ok (0, if x = y then 0 else 1)
  | _, _ => .error .wrong

/-- The place of a list and what is there -/
def list (s : State) (r : Nat) : Run (Nat × Cell) :=
  match s.regs[r]? with
  | some (.ref p) => match s.cells[p]? with | some c => .ok (p, c) | none => .error .wrong
  | _ => .error .wrong

/-- The place of a map, what is there, and its keys -/
def map (s : State) (r : Nat) : Run (Nat × Cell × Array Key) := do
  let (p, c) ← s.list r
  match c.keys with | some keys => .ok (p, c, keys) | none => .error .wrong

def span (s : State) (b count : Nat) : Run (Array Val) :=
  let values := s.regs.extract b (b + count)
  if values.size = count then .ok values else .error .wrong

def next (s : State) : Run State := .ok { s with pc := s.pc + 1 }

def jump (s : State) (i : Ins) : Run State := .ok { s with pc := i.at }

def put (s : State) (r : Nat) (v : Val) : Run State :=
  if r < s.regs.size then .ok { s with regs := s.regs.setIfInBounds r v, pc := s.pc + 1 } else .error .wrong

/-- Sets a register to a number, a text or something else that never changes. -/
def set (s : State) (r : Nat) (x : Value) : Run State := s.put r (.plain x)

def useSteps (s : State) (count : Nat) : Run State :=
  if count ≤ s.steps then .ok { s with steps := s.steps - count } else .error (.bug .Time)

/-- The list or map at `p`, which register `r` holds, gets these items: in place when only a register owns it, or in a copy. -/
def change (s : State) (r : Nat) (p : Nat) (items : Array Val) (keys : Option (Array Key) := none) : Run State :=
  match s.cells[p]? with
  | none => .error .wrong
  | some c =>
    if c.owner == .reg then
      { s with cells := s.cells.setIfInBounds p { c with keys, items } }.put r (.ref p)
    else
      { s with cells := (c.items.foldl share s.cells).push { owner := .reg, keys, items } }.put r (.ref s.cells.size)

/-- Changes a list or map in field `k` of record `row` (0-indexed in `s.rows`), in place when only that field owns it and no
undo note keeps the old one (`kept = false`). Otherwise marks the old one shared and puts a fresh cell owned by this field in
its place. -/
def changeField (s : State) (row k : Nat) (kept : Bool) (items : Array Val) (keys : Option (Array Key) := none) : Run State :=
  match s.rows[row]?.bind (·[k]?) with
  | some (.ref p) =>
    match s.cells[p]? with
    | none => .error .wrong
    | some c =>
      if !kept && c.owner == .field row k then
        .ok { s with cells := s.cells.setIfInBounds p { c with keys, items } }
      else
        let cells := (c.items.foldl share (share s.cells (.ref p))).push { owner := .field row k, keys, items }
        .ok { s with cells, rows := s.rows.modify row (·.setIfInBounds k (.ref s.cells.size)) }
  | _ => .error .wrong

/-- The zero of a type. An empty list or map is one that everybody has, so it is shared. -/
def zero (s : State) : Value → State × Val
  | .list _ => ({ s with cells := s.cells.push { owner := .shared, items := #[] } }, .ref s.cells.size)
  | .map _ => ({ s with cells := s.cells.push { owner := .shared, keys := some #[], items := #[] } }, .ref s.cells.size)
  | x => (s, .plain x)

end State

/-- Changes a list or map in state `(scope, slot)` holding `old`, in place when only that state owns it and no undo note keeps
`old` (`kept = false`). Otherwise marks `old` shared and puts a fresh cell owned by that state in its place. -/
def changeState (cells : Cells) (scope slot : Nat) (old : Val) (kept : Bool) (items : Array Val)
    (keys : Option (Array Key) := none) : Option (Cells × Val) :=
  match old with
  | .ref p =>
    match cells[p]? with
    | none => none
    | some c =>
      if !kept && c.owner == .state scope slot then
        some (cells.setIfInBounds p { c with keys, items }, .ref p)
      else
        let cells' := (c.items.foldl share (share cells (.ref p))).push { owner := .state scope slot, keys, items }
        some (cells', .ref cells.size)
  | _ => none

/-- One of the seven list or map mutations that can run atomically on a record field or state. -/
inductive CellOp where
  | setL (idx val : Nat)
  | push (val : Nat)
  | insert (idx val : Nat)
  | append (other : Nat)
  | removeL (idx : Nat)
  | setM (key val : Nat)
  | removeM (key : Nat)

/-- The list at field `k` of record `row` (0-indexed in `s.rows`). -/
def State.fieldList (s : State) (row k : Nat) : Run (Nat × Cell) :=
  match s.rows[row]?.bind (·[k]?) with
  | some (.ref p) => match s.cells[p]? with | some c => .ok (p, c) | none => .error .wrong
  | _ => .error .wrong

/-- The map at field `k` of record `row` (0-indexed in `s.rows`). -/
def State.fieldMap (s : State) (row k : Nat) : Run (Nat × Cell × Array Key) := do
  let (p, c) ← s.fieldList row k
  match c.keys with | some keys => .ok (p, c, keys) | none => .error .wrong

/-- Runs a list or map mutation atomically on field `k` of record `rec`, without touching any register. -/
def State.mutField (s : State) (rec k : Nat) (kept : Bool) (op : CellOp) : Run State := do
  match ← s.record rec with
  | 0 => .error (.bug .NoRecord)
  | row + 1 =>
    match op with
    | .setL idx val =>
      let n ← s.int idx
      let v ← s.get val
      let (_, c) ← s.fieldList row k
      match inside n c.items.size with
      | some n => ({ s with cells := share s.cells v } : State).changeField row k kept (c.items.setIfInBounds n v)
      | none => .error (.bug .Range)
    | .push val =>
      let v ← s.get val
      let (_, c) ← s.fieldList row k
      ({ s with cells := share s.cells v } : State).changeField row k kept (c.items.push v)
    | .insert idx val =>
      let n ← s.int idx
      let v ← s.get val
      let (_, c) ← s.fieldList row k
      let s ← s.useSteps (c.items.size / 64)
      match inside n (c.items.size + 1) with
      | some n => ({ s with cells := share s.cells v } : State).changeField row k kept (c.items.insertIdxIfInBounds n v)
      | none => .error (.bug .Range)
    | .append other =>
      let (_, d) ← s.list other
      let (p, c) ← s.fieldList row k
      let s ← s.useSteps (d.items.size / 64)
      if d.items.isEmpty then
        .ok (if kept then { s with cells := share s.cells (.ref p) } else s)
      else
        s.changeField row k kept (c.items ++ d.items)
    | .removeL idx =>
      let n ← s.int idx
      let (_, c) ← s.fieldList row k
      let s ← s.useSteps (c.items.size / 64)
      match inside n c.items.size with
      | some n => s.changeField row k kept (c.items.eraseIdxIfInBounds n)
      | none => .error (.bug .Range)
    | .setM key val =>
      let key ← s.key key
      let v ← s.get val
      let (_, c, keys) ← s.fieldMap row k
      let s := { s with cells := share s.cells v }
      match keys.findIdx? (· = key) with
      | some n => s.changeField row k kept (c.items.setIfInBounds n v) keys
      | none => s.changeField row k kept (c.items.push v) (keys.push key)
    | .removeM key =>
      let key ← s.key key
      let (p, c, keys) ← s.fieldMap row k
      let s ← s.useSteps (c.items.size / 64)
      match keys.findIdx? (· = key) with
      | some n => s.changeField row k kept (c.items.eraseIdxIfInBounds n) (keys.eraseIdxIfInBounds n)
      | none => .ok (if kept then { s with cells := share s.cells (.ref p) } else s)

def fill (values : Array Val) (size : Nat) : Array Val := values ++ Array.replicate (size - values.size) .junk

def State.enter (s : State) (a : Nat) (g : Func) (inputs : Array Val) : State :=
  { s with
    func := g, pc := 0, depth := s.depth + 1
    regs := fill inputs g.regs.size
    stack := { func := s.func, pc := s.pc, regs := s.regs.extract 0 a } :: s.stack }

def State.leave (s : State) (results : Array Val) : Run State :=
  match s.stack with
  | [] => .error (.done results s.cells s.rows)
  | f :: rest => .ok { s with
      func := f.func, pc := f.pc + 1, stack := rest, depth := s.depth - 1
      regs := fill (f.regs ++ results) f.func.regs.size }

/-- Field `k` of a record. Reading it into a register marks it shared if that field owned it alone. -/
def State.field (s : State) (m : Module) (types : Array UInt16) (k : Nat) : Val → Run (State × Val)
  | .plain (.record 0) => do .ok (s.zero (m.zero (← lift (need types[k]?))))
  | .plain (.record (n + 1)) => do
    let v ← lift (need (s.rows[n]?.bind (·[k]?)))
    .ok ({ s with cells := share s.cells v }, v)
  | _ => .error .wrong

def textsIn (items : Array Val) : Run (List String) :=
  items.toList.mapM fun | .plain (.text t) => .ok t | _ => .error .wrong

def step (m : Module) (s : State) : Run State :=
  match s.func.code[s.pc]? with
  | none => .error .wrong
  | some i => match i.op with
    | .Int => s.set i.a.toNat (.int i.k.toInt64)
    | .IntK => do s.set i.a.toNat (.int (← lift (need m.ints[i.at]?)))
    | .Num => do s.set i.a.toNat (.num (← lift (need m.nums[i.at]?)))
    | .Bool => s.set i.a.toNat (.bool (i.k != 0))
    | .Text => do s.set i.a.toNat (.text (← lift (need m.texts[i.at]?)))
    | .Move | .MoveW => do
      let v ← s.get i.moves.2
      { s with cells := share s.cells v }.put i.moves.1 v
    -- `Take` doesn't empty b: the check has to make sure that nobody reads it.
    | .Take | .TakeW | .Lend | .LendW => do s.put i.moves.1 (← s.get i.moves.2)

    | .AddI => do s.set i.a.toNat (.int (← lift (whole ((← s.int i.b.toNat).toInt + (← s.int i.c.toNat).toInt))))
    | .SubI => do s.set i.a.toNat (.int (← lift (whole ((← s.int i.b.toNat).toInt - (← s.int i.c.toNat).toInt))))
    | .MulI => do s.set i.a.toNat (.int (← lift (whole ((← s.int i.b.toNat).toInt * (← s.int i.c.toNat).toInt))))
    | .DivI => do
      let x ← s.int i.b.toNat
      let y ← s.int i.c.toNat
      if y = 0 then .error (.bug .DivZero) else s.set i.a.toNat (.int (← lift (whole (x.toInt.fdiv y.toInt))))
    | .RemI => do
      let x ← s.int i.b.toNat
      let y ← s.int i.c.toNat
      if y = 0 then .error (.bug .DivZero) else s.set i.a.toNat (.int (← lift (whole (x.toInt.fmod y.toInt))))
    | .AddIK => do s.set i.a.toNat (.int (← lift (whole ((← s.int i.b.toNat).toInt + i.k.toInt))))
    | .MulIK => do s.set i.a.toNat (.int (← lift (whole ((← s.int i.b.toNat).toInt * i.k.toInt))))
    | .RemIK => do s.set i.a.toNat (.int (← lift (whole ((← s.int i.b.toNat).toInt.fmod i.k.toInt))))
    | .AddN => do s.set i.a.toNat (.num ((← s.num i.b.toNat) + (← s.num i.c.toNat)))
    | .SubN => do s.set i.a.toNat (.num ((← s.num i.b.toNat) - (← s.num i.c.toNat)))
    | .MulN => do s.set i.a.toNat (.num ((← s.num i.b.toNat) * (← s.num i.c.toNat)))
    | .DivN => do s.set i.a.toNat (.num ((← s.num i.b.toNat) / (← s.num i.c.toNat)))
    | .RemN => do s.set i.a.toNat (.num (remNum (← s.num i.b.toNat) (← s.num i.c.toNat)))
    | .ToNum => do s.set i.a.toNat (.num (← s.int i.b.toNat).toFloat)
    | .Floor => do s.set i.a.toNat (.int (← lift (floor (← s.num i.b.toNat))))
    | .ScaleN => do s.set i.a.toNat (.num ((← s.int i.b.toNat).toFloat * (← s.num i.c.toNat)))
    | .MulAddN => do
      let product := (← s.num i.a.toNat) * (← s.num i.b.toNat)
      s.set i.a.toNat (.num (product + (← s.num i.c.toNat)))
    | .EqI => do let (x, y) ← s.pair i.b.toNat i.c.toNat; s.set i.a.toNat (.bool (x == y))
    | .LtI => do s.set i.a.toNat (.bool ((← s.int i.b.toNat) < (← s.int i.c.toNat)))
    | .LeI => do s.set i.a.toNat (.bool ((← s.int i.b.toNat) ≤ (← s.int i.c.toNat)))
    | .EqN => do s.set i.a.toNat (.bool ((← s.num i.b.toNat) == (← s.num i.c.toNat)))
    | .LtN => do s.set i.a.toNat (.bool ((← s.num i.b.toNat) < (← s.num i.c.toNat)))
    | .LeN => do s.set i.a.toNat (.bool ((← s.num i.b.toNat) ≤ (← s.num i.c.toNat)))
    | .EqT => do s.set i.a.toNat (.bool ((← s.text i.b.toNat) == (← s.text i.c.toNat)))
    | .LtT => do
      let x ← s.text i.b.toNat
      let y ← s.text i.c.toNat
      let s ← s.useSteps (min x.utf8ByteSize y.utf8ByteSize / 512)
      s.set i.a.toNat (.bool (x < y))
    | .EqR => do s.set i.a.toNat (.bool ((← s.record i.b.toNat) == (← s.record i.c.toNat)))
    | .Not => do s.set i.a.toNat (.bool !(← s.bool i.b.toNat))

    | .Jump => s.jump i
    | .Back => do (← s.useSteps 1).jump i
    | .JumpIf => do if ← s.bool i.a.toNat then s.jump i else s.next
    | .JumpNot => do if ← s.bool i.a.toNat then s.next else s.jump i
    | .JumpLtI => do if (← s.int i.a.toNat) < (← s.int i.b.toNat) then s.jump i else s.next
    | .JumpLeI => do if (← s.int i.a.toNat) ≤ (← s.int i.b.toNat) then s.jump i else s.next
    | .JumpLtIK => do if (← s.int i.a.toNat).toInt < i.c.toNat then s.jump i else s.next
    | .Loop => do
      let s ← s.useSteps 1
      let n ← lift (whole ((← s.int i.a.toNat).toInt + 1))
      let s ← s.set i.a.toNat (.int n)
      if n < (← s.int i.b.toNat) then s.jump i else .ok s

    | .Some => do
      let v ← s.get i.b.toNat
      { s with cells := share s.cells v }.put i.a.toNat (.some v)
    | .Nil => s.set i.a.toNat .nil
    | .JumpNil => do
      (match ← s.get i.b.toNat with
      | .plain .nil => s.jump i
      | .some v => s.put i.a.toNat v
      | _ => .error .wrong)

    | .Call => do
      let s ← s.useSteps 1
      if maxDepth ≤ s.depth then .error (.bug .Depth)
      else match m.funcs[i.at]? with
        | none => .error .wrong
        | some g => do
          let inputs ← s.span (i.row + g.beforeInputs) g.inputs.toNat
          .ok (s.enter i.row g inputs)
    | .NewF => do
      let (_, types) ← lift (need (m.caseOf (m.reg s.func i.a.toNat) i.at))
      let along ← s.span i.row types.size
      { s with cells := (along.foldl share s.cells).push { owner := .shared, items := along } }.put i.a.toNat (.func i.at s.cells.size)
    | .CallF => do
      let of ← lift (need m.values[i.at]?)
      (match s.regs[i.row + of.beforeInputs]? with
      | some (.plain .noFunc) => .error (.bug .NoRecord)
      | some (.func k p) => do
        let g ← lift (need (of.cases[k]?.bind (m.funcs[·.func.toNat]?)))
        let c ← lift (need s.cells[p]?)
        let s ← s.useSteps 1
        if maxDepth ≤ s.depth then .error (.bug .Depth)
        else
          let inputs ← s.span (i.row + of.beforeInputs + 1) of.inputs.size
          .ok (s.enter i.row g (c.items ++ inputs))
      | _ => .error .wrong)
    | .Ret => do s.leave (← s.span i.a.toNat s.func.results.size)
    | .Stop => .error (.bug (.Stop i.k))

    | .New => do
      let (_, types) ← lift (need (m.recordOf (m.reg s.func i.a.toNat)))
      let fields ← s.span i.row types.size
      let s := { s with cells := fields.foldl share s.cells, rows := s.rows.push fields }
      s.set i.a.toNat (.record s.rows.size)
    | .NoRow => match m.reg s.func i.a.toNat with
      | some (.scope _) => s.set i.a.toNat (.scope 0)
      | some (.func _) => s.set i.a.toNat .noFunc
      | _ => s.set i.a.toNat (.record 0)
    | .GetF => do
      let (_, types) ← lift (need (m.recordOf (m.reg s.func i.b.toNat)))
      let (s, v) ← s.field m types i.at (← s.get i.b.toNat)
      s.put i.a.toNat v
    | .SetF => do
      let v ← s.get i.b.toNat
      (match ← s.record i.a.toNat with
      | 0 => .error (.bug .NoRecord)
      | n + 1 =>
        match s.rows[n]?.bind (·[i.at]?) with
        | none => .error .wrong
        | some old => State.next
          { s with cells := share (share s.cells old) v, rows := s.rows.modify n (·.setIfInBounds i.at v) })
    | .AddF => do
      let v ← s.get i.b.toNat
      (match ← s.record i.a.toNat with
      | 0 => .error (.bug .NoRecord)
      | n + 1 =>
        match s.rows[n]?.bind (·[i.at]?) with
        | none => .error .wrong
        | some old => do
          let new ← sum old v (i.c == 1)
          State.next { s with rows := s.rows.modify n (·.setIfInBounds i.at new) })

    | .NewL => { s with cells := s.cells.push { owner := .reg, items := #[] } }.put i.a.toNat (.ref s.cells.size)
    | .GetL => do
      let (_, c) ← s.list i.b.toNat
      (match inside (← s.int i.c.toNat) c.items.size with
      | some n => { s with cells := share s.cells (c.items.getD n .junk) }.put i.a.toNat (c.items.getD n .junk)
      | none => .error (.bug .Range))
    | .LenL => do s.set i.a.toNat (.int (← lift (whole (← s.list i.b.toNat).2.items.size)))
    | .TryL => do
      let (_, c) ← s.list i.b.toNat
      (match inside (← s.int i.c.toNat) c.items.size with
      | some n => s.put i.a.toNat (c.items.getD n .junk)
      | none => s.jump i)
    | .GetLF => do
      let (_, types) ← lift (need (m.recordOf (m.itemOf (m.reg s.func i.b.toNat))))
      let (_, c) ← s.list i.b.toNat
      (match inside (← s.int i.c.toNat) c.items.size with
      | some n => do
        let (s, v) ← s.field m types i.at (c.items.getD n .junk)
        s.put i.a.toNat v
      | none => .error (.bug .Range))
    | .Each => do
      let s ← s.useSteps 1
      let (_, c) ← s.list i.b.toNat
      let n ← lift (whole ((← s.int i.c.toNat).toInt + 1))
      let s ← s.set i.c.toNat (.int n)
      (match inside n c.items.size with
      | some n => do (← s.put i.a.toNat (c.items.getD n .junk)).jump i
      | none => .ok s)
    | .SumF => do
      let (_, types) ← lift (need (m.recordOf (m.itemOf (m.reg s.func i.b.toNat))))
      let (_, c) ← s.list i.b.toNat
      let s ← s.useSteps (c.items.size / 64)
      (match m.reg s.func i.a.toNat with
      | some .int => do
        let sum ← c.items.toList.foldlM (fun sum v => do
          match ← s.field m types i.at v with
          | (_, .plain (.int n)) => lift (whole (sum.toInt + n.toInt))
          | _ => .error .wrong) (0 : Int64)
        s.set i.a.toNat (.int sum)
      | some .num => do
        let sum ← c.items.toList.foldlM (fun sum v => do
          match ← s.field m types i.at v with
          | (_, .plain (.num n)) => .ok (sum + n)
          | _ => .error .wrong) (0 : Float)
        s.set i.a.toNat (.num sum)
      | _ => .error .wrong)
    | .SortL => do
      let keys := (← s.list i.b.toNat).2.items.map Val.sortKey
      let s ← s.useSteps (sortSteps keys)
      { s with cells := s.cells.push { owner := .reg, items := (inOrder keys).map fun n => .plain (.int (Int64.ofNat n)) } }.put
        i.a.toNat (.ref s.cells.size)
    | .SetL => do
      let n ← s.int i.b.toNat
      let v ← s.get i.c.toNat
      let (p, c) ← s.list i.a.toNat
      (match inside n c.items.size with
      | some n => { s with cells := share s.cells v }.change i.a.toNat p (c.items.setIfInBounds n v)
      | none => .error (.bug .Range))
    | .Push => do
      let v ← s.get i.b.toNat
      let (p, c) ← s.list i.a.toNat
      { s with cells := share s.cells v }.change i.a.toNat p (c.items.push v)
    | .Insert => do
      let n ← s.int i.b.toNat
      let v ← s.get i.c.toNat
      let (p, c) ← s.list i.a.toNat
      let s ← s.useSteps (c.items.size / 64)
      (match inside n (c.items.size + 1) with
      | some n => { s with cells := share s.cells v }.change i.a.toNat p (c.items.insertIdxIfInBounds n v)
      | none => .error (.bug .Range))
    -- The items of the other list have the mark already.
    | .Append => do
      let (_, d) ← s.list i.b.toNat
      let (p, c) ← s.list i.a.toNat
      let s ← s.useSteps (d.items.size / 64)
      s.change i.a.toNat p (c.items ++ d.items)
    | .RemoveL => do
      let n ← s.int i.b.toNat
      let (p, c) ← s.list i.a.toNat
      let s ← s.useSteps (c.items.size / 64)
      (match inside n c.items.size with
      | some n => s.change i.a.toNat p (c.items.eraseIdxIfInBounds n)
      | none => .error (.bug .Range))

    | .NewM => { s with cells := s.cells.push { owner := .reg, keys := some #[], items := #[] } }.put i.a.toNat (.ref s.cells.size)
    | .LenM => do s.set i.a.toNat (.int (← lift (whole (← s.map i.b.toNat).2.1.items.size)))
    | .TryM => do
      let k ← s.key i.c.toNat
      let (_, c, keys) ← s.map i.b.toNat
      (match keys.findIdx? (· = k) with
      | some n => s.put i.a.toNat (c.items.getD n .junk)
      | none => s.jump i)
    | .SetM => do
      let k ← s.key i.b.toNat
      let v ← s.get i.c.toNat
      let (p, c, keys) ← s.map i.a.toNat
      let s := { s with cells := share s.cells v }
      (match keys.findIdx? (· = k) with
      | some n => s.change i.a.toNat p (c.items.setIfInBounds n v) keys
      | none => s.change i.a.toNat p (c.items.push v) (keys.push k))
    | .RemoveM => do
      let k ← s.key i.b.toNat
      let (p, c, keys) ← s.map i.a.toNat
      let s ← s.useSteps (c.items.size / 64)
      (match keys.findIdx? (· = k) with
      | some n => s.change i.a.toNat p (c.items.eraseIdxIfInBounds n) (keys.eraseIdxIfInBounds n)
      | none => s.put i.a.toNat (.ref p))
    | .KeyM => do
      let (_, c, keys) ← s.map i.b.toNat
      (match inside (← s.int i.c.toNat) c.items.size with
      | some n => do s.set i.a.toNat (← lift (need keys[n]?)).value
      | none => .error (.bug .Range))

    | .Join => do s.set i.a.toNat (.text ((← s.text i.b.toNat) ++ (← s.text i.c.toNat)))
    | .JoinL => do
      let (_, c) ← s.list i.b.toNat
      let between ← s.text i.c.toNat
      let s ← s.useSteps (c.items.size / 64)
      s.set i.a.toNat (.text (between.intercalate (← textsIn c.items)))
    | .LenT => do s.set i.a.toNat (.int (← lift (whole (← s.text i.b.toNat).length)))
    | .IntT => do s.set i.a.toNat (.text (toString (← s.int i.b.toNat).toInt))
    | .NumT => do s.set i.a.toNat (.text (numText (← s.num i.b.toNat)))
    | .FindT => do
      let text ← s.text i.b.toNat
      let part ← s.text i.c.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.set i.a.toNat (.int (← lift (whole ((findText part.toList 0 text.toList).elim (-1) Int.ofNat))))
    | .CutT => do
      let text ← s.text i.b.toNat
      let x ← s.int i.c.toNat
      let y ← s.int (i.c.toNat + 1)
      let s ← s.useSteps (text.utf8ByteSize / 512)
      if 0 ≤ x ∧ x ≤ y ∧ y.toNatClampNeg ≤ text.length then
        s.set i.a.toNat (.text (cutText text x.toNatClampNeg y.toNatClampNeg))
      else .error (.bug .Range)
    | .SplitT => do
      let text ← s.text i.b.toNat
      let part ← s.text i.c.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      { s with cells := s.cells.push { owner := .reg, items := (splitText text part).map (.plain ∘ .text) } }.put i.a.toNat
        (.ref s.cells.size)
    | .CharT => do
      (match charText (← s.int i.b.toNat) with
      | some text => s.set i.a.toNat (.text text)
      | none => .error (.bug .Range))
    | .CodesT => do
      let text ← s.text i.b.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      { s with cells := s.cells.push { owner := .reg, items := (codesOf text).map (.plain ∘ .int) } }.put i.a.toNat
        (.ref s.cells.size)
    | .ReadN => do
      let text ← s.text i.b.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.set i.a.toNat (.num (readNum text))
    | _ => .error .leftOut

def start (f : Func) (steps : Nat) : State := { func := f, regs := fill #[] f.regs.size, steps }

/-- The state after `n` steps, if it hasn't ended. -/
def after (m : Module) (s : State) : Nat → Run State
  | 0 => .ok s
  | n + 1 => step m s >>= (after m · n)

end Drip.Share
