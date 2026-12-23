import Drip.Check

/-! The interpreter. It doesn't trust the check: whatever the check should have refused ends in `End.wrong`. -/

namespace Drip

inductive Key where
  | int (n : Int64)
  | bool (b : Bool)
  | text (t : String)
  deriving DecidableEq

/-- Lists and maps are plain values, so nothing here is shared. A map is in the order of its keys. Record 0 is the
zero row, and record `n + 1` is `rows[n]`. -/
inductive Value where
  | int (n : Int64)
  | num (x : Float)
  | bool (b : Bool)
  | text (t : String)
  | list (items : Array Value)
  | map (items : Array (Key × Value))
  | record (row : Nat)
  | nil
  | some (v : Value)
  deriving Inhabited

def Key.value : Key → Value
  | .int n => .int n
  | .bool b => .bool b
  | .text t => .text t

@[inline] def Value.key? : Value → Option Key
  | .int n => Option.some (.int n)
  | .bool b => Option.some (.bool b)
  | .text t => Option.some (.text t)
  | _ => none

structure Row where
  record : UInt16
  fields : Array Value

/-- A function that waits for the one it called. -/
structure Frame where
  func : Func
  /-- The place of its `Call`. -/
  pc : Nat
  /-- Where the result goes. -/
  a : UInt8
  regs : Array Value

structure State where
  func : Func
  pc : Nat := 0
  regs : Array Value
  stack : List Frame := []
  /-- How many functions are inside each other, with this one. -/
  depth : Nat := 1
  steps : Nat
  rows : Array Row := #[]

inductive End where
  | done (result : Option Value) (rows : Array Row)
  | bug (b : Bug)
  /-- A value of another type, or a register, constant or instruction that isn't there. -/
  | wrong

/-- The zero of a type. -/
def Ty.zero : Ty → Value
  | .int => .int 0
  | .num => .num 0
  | .bool => .bool false
  | .text => .text ""
  | .list _ => .list #[]
  | .map _ _ => .map #[]
  | .record _ => .record 0
  | .opt _ => .nil

/-- The zero of the type at `t`. The check refuses a `t` that isn't there. -/
def Module.zero (m : Module) (t : UInt16) : Value := ((m.ty t).map Ty.zero).getD .nil

/-- The record that a register holds, and the types of its fields. -/
@[inline] def Module.recordOf (m : Module) (f : Func) (r : UInt8) : Option (UInt16 × Array UInt16) :=
  match m.reg f r.toNat with
  | some (.record r) => m.records[r.toNat]?.map (r, ·)
  | _ => none

abbrev Run := Except End

@[inline] def bug (b : Bug) : Run α := .error (.bug b)
@[inline] def wrong : Run α := .error .wrong

/-- Something that the check made sure is there. -/
@[inline] def need : Option α → Run α
  | some x => .ok x
  | none => wrong

/-- A whole number that has to fit in 64 bits. -/
@[inline] def whole (n : Int) : Run Int64 :=
  let fits := Int64.ofInt n
  if fits.toInt = n then .ok fits else bug .Overflow

/-- Rounded down. -/
@[inline] def floor (x : Float) : Run Int64 :=
  let y := x.floor
  if -9223372036854775808.0 ≤ y ∧ y < 9223372036854775808.0 then .ok y.toInt64 else bug .Overflow

namespace State

@[inline] def get (s : State) (r : UInt8) : Run Value :=
  match s.regs[r.toNat]? with | some v => .ok v | none => wrong

@[inline] def int (s : State) (r : UInt8) : Run Int64 :=
  match s.regs[r.toNat]? with | some (.int n) => .ok n | _ => wrong

@[inline] def num (s : State) (r : UInt8) : Run Float :=
  match s.regs[r.toNat]? with | some (.num x) => .ok x | _ => wrong

@[inline] def bool (s : State) (r : UInt8) : Run Bool :=
  match s.regs[r.toNat]? with | some (.bool b) => .ok b | _ => wrong

@[inline] def text (s : State) (r : UInt8) : Run String :=
  match s.regs[r.toNat]? with | some (.text t) => .ok t | _ => wrong

@[inline] def record (s : State) (r : UInt8) : Run Nat :=
  match s.regs[r.toNat]? with | some (.record row) => .ok row | _ => wrong

@[inline] def list (s : State) (r : UInt8) : Run (Array Value) :=
  match s.regs[r.toNat]? with | some (.list xs) => .ok xs | _ => wrong

@[inline] def map (s : State) (r : UInt8) : Run (Array (Key × Value)) :=
  match s.regs[r.toNat]? with | some (.map xs) => .ok xs | _ => wrong

@[inline] def key (s : State) (r : UInt8) : Run Key :=
  match s.regs[r.toNat]?.bind Value.key? with | some k => .ok k | none => wrong

/-- `b` and `c` as numbers that are equal when they are. Both are Int or both are Bool. -/
@[inline] def pair (s : State) (b c : UInt8) : Run (Int64 × Int64) :=
  match s.regs[b.toNat]?, s.regs[c.toNat]? with
  | some (.int x), some (.int y) => .ok (x, y)
  | some (.bool x), some (.bool y) => .ok (x.toInt64, y.toInt64)
  | _, _ => wrong

/-- The values of `count` registers from `b` on. With no register, `b` can be anything. -/
@[inline] def span (s : State) (b : UInt8) (count : Nat) : Run (Array Value) :=
  let values := s.regs.extract b.toNat (b.toNat + count)
  if values.size = count then .ok values else wrong

/-- Goes to the next instruction. -/
@[inline] def next (s : State) : Run State := .ok { s with pc := s.pc + 1 }

@[inline] def jump (s : State) (i : Ins) : Run State := .ok { s with pc := i.at }

/-- Sets a register and goes to the next instruction. -/
@[inline] def put (s : State) (r : UInt8) (v : Value) : Run State :=
  if r.toNat < s.regs.size then .ok { s with regs := s.regs.setIfInBounds r.toNat v, pc := s.pc + 1 } else wrong

/-- Empties a register that is about to be set, so that its list or map has one owner and changes in place. -/
@[inline] def clear (s : State) (r : UInt8) : State := { s with regs := s.regs.setIfInBounds r.toNat .nil }

@[inline] def useStep (s : State) : Run State :=
  match s.steps with | 0 => bug .Time | n + 1 => .ok { s with steps := n }

/-- Ends this function and gives the result to the one that called it. -/
@[inline] def leave (s : State) (result : Option Value) : Run State :=
  match s.stack with
  | [] => .error (.done result s.rows)
  | f :: rest =>
    let s := { s with func := f.func, pc := f.pc, regs := f.regs, stack := rest, depth := s.depth - 1 }
    match result with | some v => s.put f.a v | none => s.next

end State

/-- The place of `n` in a list of `size`, if it's inside. -/
@[inline] def inside (n : Int64) (size : Nat) : Option Nat :=
  if 0 ≤ n ∧ n.toNatClampNeg < size then some n.toNatClampNeg else none

@[inline] def findKey (xs : Array (Key × Value)) (k : Key) : Option Nat := xs.findIdx? (·.1 = k)

/-- At most this many functions inside each other, the first one too. -/
def maxDepth : Nat := 200

@[inline] def Module.step (m : Module) (s : State) : Run State :=
  match s.func.code[s.pc]? with
  | none => wrong
  | some i => match i.op with
    | .Int => s.put i.a (.int i.k.toInt64)
    | .IntK => do s.put i.a (.int (← need m.ints[i.at]?))
    | .Num => do s.put i.a (.num (← need m.nums[i.at]?))
    | .Bool => s.put i.a (.bool (i.k != 0))
    | .Text => do s.put i.a (.text (← need m.texts[i.at]?))
    | .Move => do s.put i.a (← s.get i.b)

    | .AddI => do s.put i.a (.int (← whole ((← s.int i.b).toInt + (← s.int i.c).toInt)))
    | .SubI => do s.put i.a (.int (← whole ((← s.int i.b).toInt - (← s.int i.c).toInt)))
    | .MulI => do s.put i.a (.int (← whole ((← s.int i.b).toInt * (← s.int i.c).toInt)))
    | .DivI => do
      let x ← s.int i.b
      let y ← s.int i.c
      if y = 0 then bug .DivZero else s.put i.a (.int (← whole (x.toInt.fdiv y.toInt)))
    | .RemI => do
      let x ← s.int i.b
      let y ← s.int i.c
      if y = 0 then bug .DivZero else s.put i.a (.int (← whole (x.toInt.fmod y.toInt)))
    | .AddIK => do s.put i.a (.int (← whole ((← s.int i.b).toInt + i.k.toInt)))
    | .MulIK => do s.put i.a (.int (← whole ((← s.int i.b).toInt * i.k.toInt)))
    | .RemIK => do s.put i.a (.int (← whole ((← s.int i.b).toInt.fmod i.k.toInt)))

    | .AddN => do s.put i.a (.num ((← s.num i.b) + (← s.num i.c)))
    | .SubN => do s.put i.a (.num ((← s.num i.b) - (← s.num i.c)))
    | .MulN => do s.put i.a (.num ((← s.num i.b) * (← s.num i.c)))
    | .DivN => do s.put i.a (.num ((← s.num i.b) / (← s.num i.c)))
    | .ToNum => do s.put i.a (.num (← s.int i.b).toFloat)
    | .Floor => do s.put i.a (.int (← floor (← s.num i.b)))
    | .ScaleN => do s.put i.a (.num ((← s.int i.b).toFloat * (← s.num i.c)))
    | .MulAddN => do
      let product := (← s.num i.a) * (← s.num i.b)
      s.put i.a (.num (product + (← s.num i.c)))

    | .EqI => do let (x, y) ← s.pair i.b i.c; s.put i.a (.bool (x == y))
    | .LtI => do s.put i.a (.bool ((← s.int i.b) < (← s.int i.c)))
    | .LeI => do s.put i.a (.bool ((← s.int i.b) ≤ (← s.int i.c)))
    | .EqN => do s.put i.a (.bool ((← s.num i.b) == (← s.num i.c)))
    | .LtN => do s.put i.a (.bool ((← s.num i.b) < (← s.num i.c)))
    | .LeN => do s.put i.a (.bool ((← s.num i.b) ≤ (← s.num i.c)))
    | .EqT => do s.put i.a (.bool ((← s.text i.b) == (← s.text i.c)))
    | .EqR => do s.put i.a (.bool ((← s.record i.b) == (← s.record i.c)))
    | .Not => do s.put i.a (.bool !(← s.bool i.b))

    | .Jump => s.jump i
    | .Back => do (← s.useStep).jump i
    | .JumpIf => do if ← s.bool i.a then s.jump i else s.next
    | .JumpNot => do if ← s.bool i.a then s.next else s.jump i
    | .JumpLtI => do if (← s.int i.a) < (← s.int i.b) then s.jump i else s.next
    | .JumpLeI => do if (← s.int i.a) ≤ (← s.int i.b) then s.jump i else s.next
    | .JumpLtIK => do if (← s.int i.a).toInt < i.c.toNat then s.jump i else s.next
    | .Loop => do
      let s ← s.useStep
      let n ← whole ((← s.int i.a).toInt + 1)
      let s ← s.put i.a (.int n)
      if n < (← s.int i.b) then s.jump i else .ok s

    | .Some => do s.put i.a (.some (← s.get i.b))
    | .Nil => s.put i.a .nil
    | .JumpNil => do
      (match ← s.get i.b with
      | .nil => s.jump i
      | .some v => s.put i.a v
      | _ => wrong)

    | .Call => do
      let s ← s.useStep
      if maxDepth ≤ s.depth then bug .Depth
      else
        let g ← need m.funcs[i.at]?
        let inputs ← s.span i.b g.inputs.toNat
        .ok { s with
          func := g, pc := 0, depth := s.depth + 1
          regs := g.regs.mapIdx fun j t => if j < inputs.size then inputs.getD j .nil else m.zero t
          stack := { func := s.func, pc := s.pc, a := i.a, regs := s.regs } :: s.stack }
    | .Ret => do s.leave (some (← s.get i.a))
    | .RetNone => s.leave none
    | .Stop => bug (.Stop i.k)

    | .New => do
      let (r, types) ← need (m.recordOf s.func i.a)
      let fields ← s.span i.b types.size
      let s := { s with rows := s.rows.push { record := r, fields } }
      s.put i.a (.record s.rows.size)
    | .GetF => do
      (match ← s.record i.b with
      | 0 => do
        let (_, types) ← need (m.recordOf s.func i.b)
        s.put i.a (m.zero (← need types[i.at]?))
      | n + 1 => do s.put i.a (← need (s.rows[n]?.bind (·.fields[i.at]?))))
    | .SetF => do
      let v ← s.get i.b
      (match ← s.record i.a with
      | 0 => bug .NoRecord
      | n + 1 =>
        if n < s.rows.size then
          { s with rows := s.rows.modify n fun row =>
            { row with fields := row.fields.setIfInBounds i.at v } }.next
        else wrong)

    | .NewL => s.put i.a (.list #[])
    | .LenL => do s.put i.a (.int (← whole (← s.list i.b).size))
    | .GetL => do
      let xs ← s.list i.b
      (match inside (← s.int i.c) xs.size with
      | some n => s.put i.a (xs.getD n .nil)
      | none => bug .Range)
    | .TryL => do
      let xs ← s.list i.b
      (match inside (← s.int i.c) xs.size with
      | some n => s.put i.a (xs.getD n .nil)
      | none => s.jump i)
    | .SetL => do
      let n ← s.int i.b
      let v ← s.get i.c
      let xs ← s.list i.a
      let s := s.clear i.a
      (match inside n xs.size with
      | some n => s.put i.a (.list (xs.setIfInBounds n v))
      | none => bug .Range)
    | .Push => do
      let v ← s.get i.b
      let xs ← s.list i.a
      let s := s.clear i.a
      s.put i.a (.list (xs.push v))
    | .RemoveL => do
      let n ← s.int i.b
      let xs ← s.list i.a
      let s := s.clear i.a
      (match inside n xs.size with
      | some n => s.put i.a (.list (xs.eraseIdxIfInBounds n))
      | none => bug .Range)

    | .NewM => s.put i.a (.map #[])
    | .LenM => do s.put i.a (.int (← whole (← s.map i.b).size))
    | .TryM => do
      let k ← s.key i.c
      (match (← s.map i.b).find? (·.1 = k) with
      | some (_, v) => s.put i.a v
      | none => s.jump i)
    | .SetM => do
      let k ← s.key i.b
      let v ← s.get i.c
      let xs ← s.map i.a
      let s := s.clear i.a
      (match findKey xs k with
      | some n => s.put i.a (.map (xs.setIfInBounds n (k, v)))
      | none => s.put i.a (.map (xs.push (k, v))))
    | .RemoveM => do
      let k ← s.key i.b
      let xs ← s.map i.a
      let s := s.clear i.a
      (match findKey xs k with
      | some n => s.put i.a (.map (xs.eraseIdxIfInBounds n))
      | none => s.put i.a (.map xs))
    | .KeyM => do
      let xs ← s.map i.b
      (match inside (← s.int i.c) xs.size with
      | some n => do s.put i.a (← need xs[n]?).1.value
      | none => bug .Range)

    | .Join => do s.put i.a (.text ((← s.text i.b) ++ (← s.text i.c)))
    | .LenT => do s.put i.a (.int (← whole (← s.text i.b).length))
    | .IntT => do s.put i.a (.text (toString (← s.int i.b).toInt))

/-- Runs until the end. `none` would mean that it never ends, which the steps don't allow, but that isn't proved. -/
def Module.run (m : Module) (s : State) : Option End :=
  match m.step s with
  | .ok s => m.run s
  | .error e => some e
partial_fixpoint

/-- A function without inputs, before its first instruction. -/
def Module.start (m : Module) (f : Func) (steps : Nat) : State :=
  { func := f, regs := f.regs.map m.zero, steps }

end Drip
