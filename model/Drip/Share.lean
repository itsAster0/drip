import Drip.Run

/-! Lists and maps as places in a memory, with the mark that says one is shared. An owned one without the mark is changed in
place.

[ShareGood](ShareGood.lean) proves that nobody can see that. This interpreter has all instructions that one task runs by
itself. At one for states, scopes, other tasks or what comes from the phone it ends with `leftOut`, and nothing is said about what comes after.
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

structure Cell where
  marked : Bool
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

/-- Sets the mark on a list or map. What is in an optional value has it already. -/
def share (cells : Cells) : Val → Cells
  | .ref p => cells.modify p fun c => { c with marked := true }
  | _ => cells

namespace State

/-- The bits of a register, whether it's set or not -/
def get (s : State) (r : UInt8) : Run Val :=
  match s.regs[r.toNat]? with | some v => .ok v | none => .error .wrong

/-- The plain value in a register, as `f` reads it -/
def plain (s : State) (r : UInt8) (f : Value → Option α) : Run α :=
  match s.regs[r.toNat]? with
  | some (.plain x) => match f x with | some a => .ok a | none => .error .wrong
  | _ => .error .wrong

def int (s : State) (r : UInt8) : Run Int64 := s.plain r fun | .int n => some n | _ => none
def num (s : State) (r : UInt8) : Run Float := s.plain r fun | .num x => some x | _ => none
def bool (s : State) (r : UInt8) : Run Bool := s.plain r fun | .bool b => some b | _ => none
def text (s : State) (r : UInt8) : Run String := s.plain r fun | .text t => some t | _ => none
def record (s : State) (r : UInt8) : Run Nat := s.plain r fun | .record n => some n | _ => none
def key (s : State) (r : UInt8) : Run Key := s.plain r Value.key?

def pair (s : State) (b c : UInt8) : Run (Int64 × Int64) :=
  match s.regs[b.toNat]?, s.regs[c.toNat]? with
  | some (.plain (.int x)), some (.plain (.int y)) => .ok (x, y)
  | some (.plain (.bool x)), some (.plain (.bool y)) => .ok (x.toInt64, y.toInt64)
  | some (.plain (.scope x)), some (.plain (.scope y)) => .ok (0, if x = y then 0 else 1)
  | _, _ => .error .wrong

/-- The place of a list and what is there -/
def list (s : State) (r : UInt8) : Run (Nat × Cell) :=
  match s.regs[r.toNat]? with
  | some (.ref p) => match s.cells[p]? with | some c => .ok (p, c) | none => .error .wrong
  | _ => .error .wrong

/-- The place of a map, what is there, and its keys -/
def map (s : State) (r : UInt8) : Run (Nat × Cell × Array Key) := do
  let (p, c) ← s.list r
  match c.keys with | some keys => .ok (p, c, keys) | none => .error .wrong

def span (s : State) (b count : Nat) : Run (Array Val) :=
  let values := s.regs.extract b (b + count)
  if values.size = count then .ok values else .error .wrong

def next (s : State) : Run State := .ok { s with pc := s.pc + 1 }

def jump (s : State) (i : Ins) : Run State := .ok { s with pc := i.at }

def put (s : State) (r : UInt8) (v : Val) : Run State :=
  if r.toNat < s.regs.size then .ok { s with regs := s.regs.setIfInBounds r.toNat v, pc := s.pc + 1 } else .error .wrong

/-- Sets a register to a number, a text or something else that never changes. -/
def set (s : State) (r : UInt8) (x : Value) : Run State := s.put r (.plain x)

def useSteps (s : State) (count : Nat) : Run State :=
  if count ≤ s.steps then .ok { s with steps := s.steps - count } else .error (.bug .Time)

/-- The list or map at `p`, which register `r` holds, gets these items: in place, or in a copy when it has the mark. -/
def change (s : State) (r : UInt8) (p : Nat) (items : Array Val) (keys : Option (Array Key) := none) : Run State :=
  match s.cells[p]? with
  | none => .error .wrong
  | some c =>
    if c.marked then
      { s with cells := (c.items.foldl share s.cells).push { marked := false, keys, items } }.put r (.ref s.cells.size)
    else { s with cells := s.cells.setIfInBounds p { c with keys, items } }.put r (.ref p)

/-- The zero of a type. An empty list or map is one that everybody has, so it has the mark. -/
def zero (s : State) : Value → State × Val
  | .list _ => ({ s with cells := s.cells.push { marked := true, items := #[] } }, .ref s.cells.size)
  | .map _ => ({ s with cells := s.cells.push { marked := true, keys := some #[], items := #[] } }, .ref s.cells.size)
  | x => (s, .plain x)

end State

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

/-- Field `k` of a record. Its value has the mark already. -/
def State.field (s : State) (m : Module) (types : Array UInt16) (k : Nat) : Val → Run (State × Val)
  | .plain (.record 0) => do .ok (s.zero (m.zero (← lift (need types[k]?))))
  | .plain (.record (n + 1)) => do .ok (s, ← lift (need (s.rows[n]?.bind (·[k]?))))
  | _ => .error .wrong

def textsIn (items : Array Val) : Run (List String) :=
  items.toList.mapM fun | .plain (.text t) => .ok t | _ => .error .wrong

def step (m : Module) (s : State) : Run State :=
  match s.func.code[s.pc]? with
  | none => .error .wrong
  | some i => match i.op with
    | .Int => s.set i.a (.int i.k.toInt64)
    | .IntK => do s.set i.a (.int (← lift (need m.ints[i.at]?)))
    | .Num => do s.set i.a (.num (← lift (need m.nums[i.at]?)))
    | .Bool => s.set i.a (.bool (i.k != 0))
    | .Text => do s.set i.a (.text (← lift (need m.texts[i.at]?)))
    | .Move => do
      let v ← s.get i.b
      { s with cells := share s.cells v }.put i.a v
    -- `Take` doesn't empty b: the check has to make sure that nobody reads it.
    | .Take | .Lend => do s.put i.a (← s.get i.b)

    | .AddI => do s.set i.a (.int (← lift (whole ((← s.int i.b).toInt + (← s.int i.c).toInt))))
    | .SubI => do s.set i.a (.int (← lift (whole ((← s.int i.b).toInt - (← s.int i.c).toInt))))
    | .MulI => do s.set i.a (.int (← lift (whole ((← s.int i.b).toInt * (← s.int i.c).toInt))))
    | .DivI => do
      let x ← s.int i.b
      let y ← s.int i.c
      if y = 0 then .error (.bug .DivZero) else s.set i.a (.int (← lift (whole (x.toInt.fdiv y.toInt))))
    | .RemI => do
      let x ← s.int i.b
      let y ← s.int i.c
      if y = 0 then .error (.bug .DivZero) else s.set i.a (.int (← lift (whole (x.toInt.fmod y.toInt))))
    | .AddIK => do s.set i.a (.int (← lift (whole ((← s.int i.b).toInt + i.k.toInt))))
    | .MulIK => do s.set i.a (.int (← lift (whole ((← s.int i.b).toInt * i.k.toInt))))
    | .RemIK => do s.set i.a (.int (← lift (whole ((← s.int i.b).toInt.fmod i.k.toInt))))
    | .AddN => do s.set i.a (.num ((← s.num i.b) + (← s.num i.c)))
    | .SubN => do s.set i.a (.num ((← s.num i.b) - (← s.num i.c)))
    | .MulN => do s.set i.a (.num ((← s.num i.b) * (← s.num i.c)))
    | .DivN => do s.set i.a (.num ((← s.num i.b) / (← s.num i.c)))
    | .RemN => do s.set i.a (.num (remNum (← s.num i.b) (← s.num i.c)))
    | .ToNum => do s.set i.a (.num (← s.int i.b).toFloat)
    | .Floor => do s.set i.a (.int (← lift (floor (← s.num i.b))))
    | .ScaleN => do s.set i.a (.num ((← s.int i.b).toFloat * (← s.num i.c)))
    | .MulAddN => do
      let product := (← s.num i.a) * (← s.num i.b)
      s.set i.a (.num (product + (← s.num i.c)))
    | .EqI => do let (x, y) ← s.pair i.b i.c; s.set i.a (.bool (x == y))
    | .LtI => do s.set i.a (.bool ((← s.int i.b) < (← s.int i.c)))
    | .LeI => do s.set i.a (.bool ((← s.int i.b) ≤ (← s.int i.c)))
    | .EqN => do s.set i.a (.bool ((← s.num i.b) == (← s.num i.c)))
    | .LtN => do s.set i.a (.bool ((← s.num i.b) < (← s.num i.c)))
    | .LeN => do s.set i.a (.bool ((← s.num i.b) ≤ (← s.num i.c)))
    | .EqT => do s.set i.a (.bool ((← s.text i.b) == (← s.text i.c)))
    | .LtT => do
      let x ← s.text i.b
      let y ← s.text i.c
      let s ← s.useSteps (min x.utf8ByteSize y.utf8ByteSize / 512)
      s.set i.a (.bool (x < y))
    | .EqR => do s.set i.a (.bool ((← s.record i.b) == (← s.record i.c)))
    | .Not => do s.set i.a (.bool !(← s.bool i.b))

    | .Jump => s.jump i
    | .Back => do (← s.useSteps 1).jump i
    | .JumpIf => do if ← s.bool i.a then s.jump i else s.next
    | .JumpNot => do if ← s.bool i.a then s.next else s.jump i
    | .JumpLtI => do if (← s.int i.a) < (← s.int i.b) then s.jump i else s.next
    | .JumpLeI => do if (← s.int i.a) ≤ (← s.int i.b) then s.jump i else s.next
    | .JumpLtIK => do if (← s.int i.a).toInt < i.c.toNat then s.jump i else s.next
    | .Loop => do
      let s ← s.useSteps 1
      let n ← lift (whole ((← s.int i.a).toInt + 1))
      let s ← s.set i.a (.int n)
      if n < (← s.int i.b) then s.jump i else .ok s

    | .Some => do
      let v ← s.get i.b
      { s with cells := share s.cells v }.put i.a (.some v)
    | .Nil => s.set i.a .nil
    | .JumpNil => do
      (match ← s.get i.b with
      | .plain .nil => s.jump i
      | .some v => s.put i.a v
      | _ => .error .wrong)

    | .Call => do
      let s ← s.useSteps 1
      if maxDepth ≤ s.depth then .error (.bug .Depth)
      else match m.funcs[i.at]? with
        | none => .error .wrong
        | some g => do
          let inputs ← s.span (i.a.toNat + g.beforeInputs) g.inputs.toNat
          .ok (s.enter i.a.toNat g inputs)
    | .NewF => do
      let (_, types) ← lift (need (m.caseOf (m.reg s.func i.a.toNat) i.at))
      let along ← s.span i.b.toNat types.size
      { s with cells := (along.foldl share s.cells).push { marked := true, items := along } }.put i.a (.func i.at s.cells.size)
    | .CallF => do
      let of ← lift (need m.values[i.at]?)
      (match s.regs[i.a.toNat + of.beforeInputs]? with
      | some (.plain .noFunc) => .error (.bug .NoRecord)
      | some (.func k p) => do
        let g ← lift (need (of.cases[k]?.bind (m.funcs[·.func.toNat]?)))
        let c ← lift (need s.cells[p]?)
        let s ← s.useSteps 1
        if maxDepth ≤ s.depth then .error (.bug .Depth)
        else
          let inputs ← s.span (i.a.toNat + of.beforeInputs + 1) of.inputs.size
          .ok (s.enter i.a.toNat g (c.items ++ inputs))
      | _ => .error .wrong)
    | .Ret => do s.leave (← s.span i.a.toNat s.func.results.size)
    | .Stop => .error (.bug (.Stop i.k))

    | .New => do
      let (_, types) ← lift (need (m.recordOf (m.reg s.func i.a.toNat)))
      let fields ← s.span i.b.toNat types.size
      let s := { s with cells := fields.foldl share s.cells, rows := s.rows.push fields }
      s.set i.a (.record s.rows.size)
    | .NoRow => match m.reg s.func i.a.toNat with
      | some (.scope _) => s.set i.a (.scope 0)
      | some (.func _) => s.set i.a .noFunc
      | _ => s.set i.a (.record 0)
    | .GetF => do
      let (_, types) ← lift (need (m.recordOf (m.reg s.func i.b.toNat)))
      let (s, v) ← s.field m types i.at (← s.get i.b)
      s.put i.a v
    | .SetF => do
      let v ← s.get i.b
      (match ← s.record i.a with
      | 0 => .error (.bug .NoRecord)
      | n + 1 =>
        match s.rows[n]?.bind (·[i.at]?) with
        | none => .error .wrong
        | some _ => State.next
          { s with cells := share s.cells v, rows := s.rows.modify n (·.setIfInBounds i.at v) })
    | .AddF => do
      let v ← s.get i.b
      (match ← s.record i.a with
      | 0 => .error (.bug .NoRecord)
      | n + 1 =>
        match s.rows[n]?.bind (·[i.at]?) with
        | none => .error .wrong
        | some old => do
          let new ← sum old v (i.c == 1)
          State.next { s with rows := s.rows.modify n (·.setIfInBounds i.at new) })

    | .NewL => { s with cells := s.cells.push { marked := false, items := #[] } }.put i.a (.ref s.cells.size)
    | .GetL => do
      let (_, c) ← s.list i.b
      (match inside (← s.int i.c) c.items.size with
      | some n => { s with cells := share s.cells (c.items.getD n .junk) }.put i.a (c.items.getD n .junk)
      | none => .error (.bug .Range))
    | .LenL => do s.set i.a (.int (← lift (whole (← s.list i.b).2.items.size)))
    | .TryL => do
      let (_, c) ← s.list i.b
      (match inside (← s.int i.c) c.items.size with
      | some n => s.put i.a (c.items.getD n .junk)
      | none => s.jump i)
    | .GetLF => do
      let (_, types) ← lift (need (m.recordOf (m.itemOf (m.reg s.func i.b.toNat))))
      let (_, c) ← s.list i.b
      (match inside (← s.int i.c) c.items.size with
      | some n => do
        let (s, v) ← s.field m types i.at (c.items.getD n .junk)
        s.put i.a v
      | none => .error (.bug .Range))
    | .Each => do
      let s ← s.useSteps 1
      let (_, c) ← s.list i.b
      let n ← lift (whole ((← s.int i.c).toInt + 1))
      let s ← s.set i.c (.int n)
      (match inside n c.items.size with
      | some n => do (← s.put i.a (c.items.getD n .junk)).jump i
      | none => .ok s)
    | .SumF => do
      let (_, types) ← lift (need (m.recordOf (m.itemOf (m.reg s.func i.b.toNat))))
      let (_, c) ← s.list i.b
      let s ← s.useSteps (c.items.size / 64)
      (match m.reg s.func i.a.toNat with
      | some .int => do
        let sum ← c.items.toList.foldlM (fun sum v => do
          match ← s.field m types i.at v with
          | (_, .plain (.int n)) => lift (whole (sum.toInt + n.toInt))
          | _ => .error .wrong) (0 : Int64)
        s.set i.a (.int sum)
      | some .num => do
        let sum ← c.items.toList.foldlM (fun sum v => do
          match ← s.field m types i.at v with
          | (_, .plain (.num n)) => .ok (sum + n)
          | _ => .error .wrong) (0 : Float)
        s.set i.a (.num sum)
      | _ => .error .wrong)
    | .SortL => do
      let keys := (← s.list i.b).2.items.map Val.sortKey
      let s ← s.useSteps (sortSteps keys)
      { s with cells := s.cells.push { marked := false, items := (inOrder keys).map fun n => .plain (.int (Int64.ofNat n)) } }.put
        i.a (.ref s.cells.size)
    | .SetL => do
      let n ← s.int i.b
      let v ← s.get i.c
      let (p, c) ← s.list i.a
      (match inside n c.items.size with
      | some n => { s with cells := share s.cells v }.change i.a p (c.items.setIfInBounds n v)
      | none => .error (.bug .Range))
    | .Push => do
      let v ← s.get i.b
      let (p, c) ← s.list i.a
      { s with cells := share s.cells v }.change i.a p (c.items.push v)
    | .Insert => do
      let n ← s.int i.b
      let v ← s.get i.c
      let (p, c) ← s.list i.a
      let s ← s.useSteps (c.items.size / 64)
      (match inside n (c.items.size + 1) with
      | some n => { s with cells := share s.cells v }.change i.a p (c.items.insertIdxIfInBounds n v)
      | none => .error (.bug .Range))
    -- The items of the other list have the mark already.
    | .Append => do
      let (_, d) ← s.list i.b
      let (p, c) ← s.list i.a
      let s ← s.useSteps (d.items.size / 64)
      s.change i.a p (c.items ++ d.items)
    | .RemoveL => do
      let n ← s.int i.b
      let (p, c) ← s.list i.a
      let s ← s.useSteps (c.items.size / 64)
      (match inside n c.items.size with
      | some n => s.change i.a p (c.items.eraseIdxIfInBounds n)
      | none => .error (.bug .Range))

    | .NewM => { s with cells := s.cells.push { marked := false, keys := some #[], items := #[] } }.put i.a (.ref s.cells.size)
    | .LenM => do s.set i.a (.int (← lift (whole (← s.map i.b).2.1.items.size)))
    | .TryM => do
      let k ← s.key i.c
      let (_, c, keys) ← s.map i.b
      (match keys.findIdx? (· = k) with
      | some n => s.put i.a (c.items.getD n .junk)
      | none => s.jump i)
    | .SetM => do
      let k ← s.key i.b
      let v ← s.get i.c
      let (p, c, keys) ← s.map i.a
      let s := { s with cells := share s.cells v }
      (match keys.findIdx? (· = k) with
      | some n => s.change i.a p (c.items.setIfInBounds n v) keys
      | none => s.change i.a p (c.items.push v) (keys.push k))
    | .RemoveM => do
      let k ← s.key i.b
      let (p, c, keys) ← s.map i.a
      let s ← s.useSteps (c.items.size / 64)
      (match keys.findIdx? (· = k) with
      | some n => s.change i.a p (c.items.eraseIdxIfInBounds n) (keys.eraseIdxIfInBounds n)
      | none => s.put i.a (.ref p))
    | .KeyM => do
      let (_, c, keys) ← s.map i.b
      (match inside (← s.int i.c) c.items.size with
      | some n => do s.set i.a (← lift (need keys[n]?)).value
      | none => .error (.bug .Range))

    | .Join => do s.set i.a (.text ((← s.text i.b) ++ (← s.text i.c)))
    | .JoinL => do
      let (_, c) ← s.list i.b
      let between ← s.text i.c
      let s ← s.useSteps (c.items.size / 64)
      s.set i.a (.text (between.intercalate (← textsIn c.items)))
    | .LenT => do s.set i.a (.int (← lift (whole (← s.text i.b).length)))
    | .IntT => do s.set i.a (.text (toString (← s.int i.b).toInt))
    | .NumT => do s.set i.a (.text (numText (← s.num i.b)))
    | .FindT => do
      let text ← s.text i.b
      let part ← s.text i.c
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.set i.a (.int (← lift (whole ((findText part.toList 0 text.toList).elim (-1) Int.ofNat))))
    | .CutT => do
      let text ← s.text i.b
      let x ← s.int i.c
      let y ← s.int (i.c + 1)
      let s ← s.useSteps (text.utf8ByteSize / 512)
      if 0 ≤ x ∧ x ≤ y ∧ y.toNatClampNeg ≤ text.length then
        s.set i.a (.text (cutText text x.toNatClampNeg y.toNatClampNeg))
      else .error (.bug .Range)
    | .SplitT => do
      let text ← s.text i.b
      let part ← s.text i.c
      let s ← s.useSteps (text.utf8ByteSize / 512)
      { s with cells := s.cells.push { marked := false, items := (splitText text part).map (.plain ∘ .text) } }.put i.a
        (.ref s.cells.size)
    | .CharT => do
      (match charText (← s.int i.b) with
      | some text => s.set i.a (.text text)
      | none => .error (.bug .Range))
    | .CodesT => do
      let text ← s.text i.b
      let s ← s.useSteps (text.utf8ByteSize / 512)
      { s with cells := s.cells.push { marked := false, items := (codesOf text).map (.plain ∘ .int) } }.put i.a
        (.ref s.cells.size)
    | .ReadN => do
      let text ← s.text i.b
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.set i.a (.num (readNum text))
    | _ => .error .leftOut

def start (f : Func) (steps : Nat) : State := { func := f, regs := fill #[] f.regs.size, steps }

/-- The state after `n` steps, if it hasn't ended. -/
def after (m : Module) (s : State) : Nat → Run State
  | 0 => .ok s
  | n + 1 => step m s >>= (after m · n)

end Drip.Share
