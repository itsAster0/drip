import Drip.Same
import Drip.Num
import Drip.Text
import Std.Data.HashMap

/-! The interpreter. It doesn't trust the check: whatever the check should have refused ends in `End.wrong`.

One run is one task, from its start or its last pause to the next one. What all tasks and versions have together is in `World`. -/

namespace Drip

inductive Key where
  | int (n : Int64)
  | bool (b : Bool)
  | text (t : String)
  deriving DecidableEq

/-- Lists and maps are plain values, so nothing here is shared or lent. A map is in the order of its keys. Record 0 is the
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
  /-- The number that the engine gave it. 0 is no scope, and 1 is the app, which is never a value. -/
  | scope (n : Nat)
  /-- Case `k` of its type, with what it took along. Nobody can change or look into that, so it's a plain value. -/
  | func (k : Nat) (along : Array Value)
  | noFunc
  /-- A register that holds nothing. Reading it is wrong. -/
  | unset
  deriving Inhabited

@[inline] def Value.isThere : Value → Bool
  | .unset => false
  | _ => true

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
  /-- The version that made it, because `record` is a place in its table -/
  mod : Module
  record : UInt16
  fields : Array Value
  /-- When it was made, as in `World.part`. Those from outside have 0. -/
  part : Nat := 0

/-- A scope that the engine opened -/
structure Scope where
  path : Path
  /-- The number of the one around it -/
  parent : Nat
  key : Array Value
  /-- Its states are gone. The number stays known. -/
  gone : Bool := false

/-- What something held before a change -/
inductive Note where
  /-- All values of a state, by its place in `World.known` -/
  | state (scope place : Nat) (old : Array Value)
  /-- Field `k` of `rows[row]` -/
  | field (row k : Nat) (old : Value)

/-- What all tasks have together -/
structure World where
  rows : Array Row := #[]
  /-- Each time that a task runs from a pause to the next one has its own number. A record that was made in the same one needs
  no notes. -/
  part : Nat := 1
  /-- What each number of a state stands for: the first version that had it, and its place there. Two versions with the same
  state have one number for it. -/
  known : Array (Module × Nat) := #[]
  scopes : Std.HashMap Nat Scope := .insertMany ∅ [(1, { path := [], parent := 0, key := #[] })]
  /-- The values of each state, by the numbers of its scope and of the state. One that isn't there reads as zero. -/
  states : Std.HashMap (Nat × Nat) (Array Value) := ∅
  /-- What the engine says: the open scope of this kind right inside that one. It can be anything. -/
  current : Nat → Path → Option Nat := fun _ _ => none
  /-- Milliseconds since 1970. It stands still while a task runs. -/
  clock : Int64 := 0
  /-- The bits of a random number that is read with so many steps left. They can be anything. -/
  chance : Nat → UInt64 := fun _ => 0
  /-- Newest first -/
  notes : List Note := []

/-- Puts `new` in a state, with a note of the values that were there. -/
def World.setState (w : World) (scope place : Nat) (old new : Array Value) : World :=
  { w with notes := .state scope place old :: w.notes, states := w.states.insert (scope, place) new }

/-- Puts `new` in field `k` of `rows[n]`, with a note of what was there. A record made since the last pause needs none. -/
def World.setField (w : World) (n k : Nat) (old new : Value) : World :=
  { w with
    notes := if (w.rows[n]?.map (·.part)) = some w.part then w.notes else .field n k old :: w.notes
    rows := w.rows.modify n fun row => { row with fields := row.fields.setIfInBounds k new } }

/-- A function that waits for the one it called. -/
structure Frame where
  func : Func
  /-- The place of its `Call`. -/
  pc : Nat
  /-- Only those before `a` of the `Call`. The others belong to the called function. -/
  regs : Array Value

structure State where
  func : Func
  pc : Nat := 0
  regs : Array Value
  stack : List Frame := []
  /-- How many functions are inside each other, with this one. -/
  depth : Nat := 1
  steps : Nat
  world : World := {}
  /-- The number of each state of this version, as a place in `World.known` -/
  places : Array Nat := #[]
  /-- It gives something its first value, so it may do nothing that others notice. Of a `Call` the check knows that, but not
  of a `CallF`. -/
  quiet : Bool := false

/-- What a task asks of the engine -/
inductive Rest where
  /-- `Ask`, `Single`, `Together`, `Open` or `Forget`, with its `k` and inputs. It stands at that instruction until
  `State.answer`, which has no results for a `Forget`. -/
  | asks (op : Op) (k : Nat) (inputs : Array Value)
  /-- Stands after its instruction already, like `undo`. -/
  | close (scope : Nat)
  | undo

inductive End where
  | done (results : Array Value) (world : World)
  | bug (b : Bug)
  /-- `Quit`, or the states of a scope that it uses are gone. -/
  | stopped
  /-- It can go on once the engine has done this. -/
  | rest (what : Rest) (s : State)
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
  | .scope _ => .scope 0
  | .func _ => .noFunc

/-- The zero of the type at `t`. The check refuses a `t` that isn't there. -/
def Module.zero (m : Module) (t : UInt16) : Value := ((m.ty t).map Ty.zero).getD .nil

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

/-- The random number from `x` to before `y` that these bits give, or `x` when there is none -/
def between (x y : Int64) (bits : UInt64) : Int64 :=
  Int64.ofInt (x.toInt + bits.toNat * (y.toInt - x.toInt).toNat / 2 ^ 64)

/-- What `AddF` and `AddS` put in place of `old` -/
def sum (old more : Value) (less : Bool) : Run Value :=
  match old, more with
  | .int x, .int y => (whole (if less then x.toInt - y.toInt else x.toInt + y.toInt)).map .int
  | .num x, .num y => .ok (.num (if less then x - y else x + y))
  | _, _ => wrong

/-- Rounded down. -/
@[inline] def floor (x : Float) : Run Int64 :=
  let y := x.floor
  if -9223372036854775808.0 ≤ y ∧ y < 9223372036854775808.0 then .ok y.toInt64 else bug .Overflow

namespace State

@[inline] def get (s : State) (r : Nat) : Run Value :=
  match s.regs[r]? with | some v => if v.isThere then .ok v else wrong | none => wrong

@[inline] def int (s : State) (r : Nat) : Run Int64 :=
  match s.regs[r]? with | some (.int n) => .ok n | _ => wrong

@[inline] def num (s : State) (r : Nat) : Run Float :=
  match s.regs[r]? with | some (.num x) => .ok x | _ => wrong

@[inline] def bool (s : State) (r : Nat) : Run Bool :=
  match s.regs[r]? with | some (.bool b) => .ok b | _ => wrong

@[inline] def text (s : State) (r : Nat) : Run String :=
  match s.regs[r]? with | some (.text t) => .ok t | _ => wrong

@[inline] def record (s : State) (r : Nat) : Run Nat :=
  match s.regs[r]? with | some (.record row) => .ok row | _ => wrong

@[inline] def list (s : State) (r : Nat) : Run (Array Value) :=
  match s.regs[r]? with | some (.list xs) => .ok xs | _ => wrong

@[inline] def map (s : State) (r : Nat) : Run (Array (Key × Value)) :=
  match s.regs[r]? with | some (.map xs) => .ok xs | _ => wrong

@[inline] def scope (s : State) (r : Nat) : Run Nat :=
  match s.regs[r]? with | some (.scope n) => .ok n | _ => wrong

/-- A scope whose states are still there. Whatever uses another one ends the task. -/
@[inline] def use (s : State) (n : Nat) : Run Scope :=
  match s.world.scopes[n]? with
  | some x => if x.gone then .error .stopped else .ok x
  | none => if n = 0 then .error .stopped else wrong

/-- The scope in `r`, or the app when `kind` is 0, with its number -/
@[inline] def useIn (s : State) (kind : UInt16) (r : Nat) : Run (Nat × Scope) := do
  let n ← if kind = 0 then .ok 1 else s.scope r
  .ok (n, ← s.use n)

@[inline] def key (s : State) (r : Nat) : Run Key :=
  match s.regs[r]?.bind Value.key? with | some k => .ok k | none => wrong

/-- `b` and `c` as numbers that are equal when they are. Both are Int, Bool or Scope. -/
@[inline] def pair (s : State) (b c : Nat) : Run (Int64 × Int64) :=
  match s.regs[b]?, s.regs[c]? with
  | some (.int x), some (.int y) => .ok (x, y)
  | some (.bool x), some (.bool y) => .ok (x.toInt64, y.toInt64)
  | some (.scope x), some (.scope y) => .ok (0, if x = y then 0 else 1)
  | _, _ => wrong

/-- The values of `count` registers from `b` on. With no register, `b` can be anything. -/
@[inline] def span (s : State) (b count : Nat) : Run (Array Value) :=
  let values := s.regs.extract b (b + count)
  if values.size = count ∧ values.all Value.isThere then .ok values else wrong

/-- Goes to the next instruction. -/
@[inline] def next (s : State) : Run State := .ok { s with pc := s.pc + 1 }

@[inline] def jump (s : State) (i : Ins) : Run State := .ok { s with pc := i.at }

/-- Sets a register and goes to the next instruction. -/
@[inline] def put (s : State) (r : Nat) (v : Value) : Run State :=
  if r < s.regs.size then .ok { s with regs := s.regs.setIfInBounds r v, pc := s.pc + 1 } else wrong

/-- Sets registers from `a` on and goes to the next instruction. -/
@[inline] def putRow (s : State) (a : Nat) (values : Array Value) : Run State :=
  if a + values.size ≤ s.regs.size then
    .ok { s with pc := s.pc + 1, regs := s.regs.mapIdx fun j v => if a ≤ j then values.getD (j - a) v else v }
  else wrong

/-- Empties a register: one that is taken, or one that is about to be set, so that its list or map has one owner in Lean
and changes in place. -/
@[inline] def clear (s : State) (r : Nat) : State := { s with regs := s.regs.setIfInBounds r .unset }

/-- Nothing else happens before this, not even another bug. -/
@[inline] def useSteps (s : State) (count : Nat) : Run State :=
  if count ≤ s.steps then .ok { s with steps := s.steps - count } else bug .Time

end State

/-- These values, and then registers that hold nothing, up to `size`. -/
def fill (values : Array Value) (size : Nat) : Array Value := values ++ Array.replicate (size - values.size) .unset

/-- Begins function `g`. The one that calls it keeps its registers before `a`. -/
@[inline] def State.enter (s : State) (a : Nat) (g : Func) (inputs : Array Value) : State :=
  { s with
    func := g, pc := 0, depth := s.depth + 1
    regs := fill inputs g.regs.size
    stack := { func := s.func, pc := s.pc, regs := s.regs.extract 0 a } :: s.stack }

/-- Ends this function and gives the results to the one that called it. They come after what that one kept. -/
@[inline] def State.leave (s : State) (results : Array Value) : Run State :=
  match s.stack with
  | [] => .error (.done results s.world)
  | f :: rest => .ok { s with
      func := f.func, pc := f.pc + 1, stack := rest, depth := s.depth - 1
      regs := fill (f.regs ++ results) f.func.regs.size }

/-- The place of `n` in a list of `size`, if it's inside. -/
@[inline] def inside (n : Int64) (size : Nat) : Option Nat :=
  if 0 ≤ n ∧ n.toNatClampNeg < size then some n.toNatClampNeg else none

@[inline] def findKey (xs : Array (Key × Value)) (k : Key) : Option Nat := xs.findIdx? (·.1 = k)

/-- Field `k` of a record that a list or register holds. Those of the zero row are the zeros of `types`. -/
@[inline] def Module.field (m : Module) (s : State) (types : Array UInt16) (k : Nat) : Value → Run Value
  | .record 0 => do .ok (m.zero (← need types[k]?))
  | .record (n + 1) => need (s.world.rows[n]?.bind (·.fields[k]?))
  | _ => wrong

/-- The texts in a list -/
def textsIn (xs : Array Value) : Run (List String) :=
  xs.toList.mapM fun | .text t => .ok t | _ => wrong

/-- What `SortL` looks at. The check lets nothing else into the list. -/
inductive SortKey where
  | int (n : Int64)
  | num (x : Float)
  | text (t : String)
  | other

def Value.sortKey : Value → SortKey
  | .int n => .int n
  | .num x => .num x
  | .text t => .text t
  | _ => .other

/-- Whether `y` may stay after `x`. What isn't a number comes last. -/
def SortKey.upTo : SortKey → SortKey → Bool
  | .int x, .int y => x ≤ y
  | .num x, .num y => y.isNaN || x ≤ y
  | .text x, .text y => !(y < x)
  | _, _ => true

/-- The places of these in their order. `mergeSort` keeps those that are equal as they were. -/
def inOrder (keys : Array SortKey) : Array Nat :=
  ((keys.toList.zipIdx.mergeSort fun x y => x.1.upTo y.1).map (·.2)).toArray

def sortSteps (keys : Array SortKey) : Nat :=
  let turns := keys.size.log2
  let bytes := keys.foldl (fun sum x => match x with | .text t => sum + t.utf8ByteSize | _ => sum) 0
  keys.size * turns / 64 + bytes * turns / 512

/-- The values of a state. One that isn't there reads as zero. -/
def Module.held (m : Module) (w : World) (scope place : Nat) (types : Array UInt16) : Array Value :=
  w.states[(scope, place)]?.getD (types.map m.zero)

/-- At most this many functions inside each other, the first one too. -/
def maxDepth : Nat := 200

/-- What it asked for is there: the results come where a call would leave them, and it goes on. `none` when it asked for
nothing, or for another number of them. -/
def State.answer (m : Module) (s : State) (results : Array Value) : Option State := do
  let i ← s.func.code[s.pc]?
  let row ← m.row i
  if results.size = row.results.size then
    some { s with pc := s.pc + 1, regs := fill (s.regs.extract 0 i.row ++ results) s.regs.size }
  else none

/-- An input of a `Tell`, as whoever hears it gets it -/
inductive Heard where
  | value (v : Value)
  /-- The start with this name -/
  | start (name : String)

/-- What an input with the type at `t` is each time -/
def Module.give (m : Module) (t : UInt16) : Given → Option Heard
  | .zero => some (.value (m.zero t))
  | .int n => some (.value (.int n))
  | .num x => some (.value (.num x))
  | .bool b => some (.value (.bool b))
  | .text k => (m.texts[k.toNat]?).map fun t => .value (.text t)
  | .start k => (m.starts[k.toNat]?).map fun s => .start s.name

/-- Every input with what it is. Those that aren't given are `own`, one after the other. -/
def Module.hear (m : Module) : List Input → List Value → Option (List (Input × Heard))
  | [], [] => some []
  | [], _ :: _ => none
  | x :: xs, own => match x.given with
    | some given => do return (x, ← m.give x.type given) :: (← m.hear xs own)
    | none => match own with
      | [] => none
      | v :: own => do return (x, .value v) :: (← m.hear xs own)

/-- What a `Tell` tells here -/
def Module.told (m : Module) (s : State) (i : Ins) : Run (List (Input × Heard)) := do
  let tell ← need m.tells[i.at]?
  let row ← need (m.row i)
  let own ← s.span (i.row + row.beforeInputs) row.inputs.size
  need (m.hear tell.inputs.toList own.toList)

@[inline] def Module.step (m : Module) (s : State) : Run State :=
  match s.func.code[s.pc]? with
  | none => wrong
  | some i => match i.op with
    | .Int => s.put i.a.toNat (.int i.k.toInt64)
    | .IntK => do s.put i.a.toNat (.int (← need m.ints[i.at]?))
    | .Num => do s.put i.a.toNat (.num (← need m.nums[i.at]?))
    | .Bool => s.put i.a.toNat (.bool (i.k != 0))
    | .Text => do s.put i.a.toNat (.text (← need m.texts[i.at]?))
    | .Move | .MoveW | .Lend | .LendW => do s.put i.moves.1 (← s.get i.moves.2)
    | .Take | .TakeW => do
      let v ← s.get i.moves.2
      (s.clear i.moves.2).put i.moves.1 v

    | .AddI => do s.put i.a.toNat (.int (← whole ((← s.int i.b.toNat).toInt + (← s.int i.c.toNat).toInt)))
    | .SubI => do s.put i.a.toNat (.int (← whole ((← s.int i.b.toNat).toInt - (← s.int i.c.toNat).toInt)))
    | .MulI => do s.put i.a.toNat (.int (← whole ((← s.int i.b.toNat).toInt * (← s.int i.c.toNat).toInt)))
    | .DivI => do
      let x ← s.int i.b.toNat
      let y ← s.int i.c.toNat
      if y = 0 then bug .DivZero else s.put i.a.toNat (.int (← whole (x.toInt.fdiv y.toInt)))
    | .RemI => do
      let x ← s.int i.b.toNat
      let y ← s.int i.c.toNat
      if y = 0 then bug .DivZero else s.put i.a.toNat (.int (← whole (x.toInt.fmod y.toInt)))
    | .AddIK => do s.put i.a.toNat (.int (← whole ((← s.int i.b.toNat).toInt + i.k.toInt)))
    | .MulIK => do s.put i.a.toNat (.int (← whole ((← s.int i.b.toNat).toInt * i.k.toInt)))
    | .RemIK => do s.put i.a.toNat (.int (← whole ((← s.int i.b.toNat).toInt.fmod i.k.toInt)))

    | .AddN => do s.put i.a.toNat (.num ((← s.num i.b.toNat) + (← s.num i.c.toNat)))
    | .SubN => do s.put i.a.toNat (.num ((← s.num i.b.toNat) - (← s.num i.c.toNat)))
    | .MulN => do s.put i.a.toNat (.num ((← s.num i.b.toNat) * (← s.num i.c.toNat)))
    | .DivN => do s.put i.a.toNat (.num ((← s.num i.b.toNat) / (← s.num i.c.toNat)))
    | .RemN => do s.put i.a.toNat (.num (remNum (← s.num i.b.toNat) (← s.num i.c.toNat)))
    | .ToNum => do s.put i.a.toNat (.num (← s.int i.b.toNat).toFloat)
    | .Floor => do s.put i.a.toNat (.int (← floor (← s.num i.b.toNat)))
    | .ScaleN => do s.put i.a.toNat (.num ((← s.int i.b.toNat).toFloat * (← s.num i.c.toNat)))
    | .MulAddN => do
      let product := (← s.num i.a.toNat) * (← s.num i.b.toNat)
      s.put i.a.toNat (.num (product + (← s.num i.c.toNat)))

    | .EqI => do let (x, y) ← s.pair i.b.toNat i.c.toNat; s.put i.a.toNat (.bool (x == y))
    | .LtI => do s.put i.a.toNat (.bool ((← s.int i.b.toNat) < (← s.int i.c.toNat)))
    | .LeI => do s.put i.a.toNat (.bool ((← s.int i.b.toNat) ≤ (← s.int i.c.toNat)))
    | .EqN => do s.put i.a.toNat (.bool ((← s.num i.b.toNat) == (← s.num i.c.toNat)))
    | .LtN => do s.put i.a.toNat (.bool ((← s.num i.b.toNat) < (← s.num i.c.toNat)))
    | .LeN => do s.put i.a.toNat (.bool ((← s.num i.b.toNat) ≤ (← s.num i.c.toNat)))
    | .EqT => do s.put i.a.toNat (.bool ((← s.text i.b.toNat) == (← s.text i.c.toNat)))
    | .LtT => do
      let x ← s.text i.b.toNat
      let y ← s.text i.c.toNat
      let s ← s.useSteps (min x.utf8ByteSize y.utf8ByteSize / 512)
      s.put i.a.toNat (.bool (x < y))
    | .EqR => do s.put i.a.toNat (.bool ((← s.record i.b.toNat) == (← s.record i.c.toNat)))
    | .Not => do s.put i.a.toNat (.bool !(← s.bool i.b.toNat))

    | .Jump => s.jump i
    | .Back => do (← s.useSteps 1).jump i
    | .JumpIf => do if ← s.bool i.a.toNat then s.jump i else s.next
    | .JumpNot => do if ← s.bool i.a.toNat then s.next else s.jump i
    | .JumpLtI => do if (← s.int i.a.toNat) < (← s.int i.b.toNat) then s.jump i else s.next
    | .JumpLeI => do if (← s.int i.a.toNat) ≤ (← s.int i.b.toNat) then s.jump i else s.next
    | .JumpLtIK => do if (← s.int i.a.toNat).toInt < i.c.toNat then s.jump i else s.next
    | .Loop => do
      let s ← s.useSteps 1
      let n ← whole ((← s.int i.a.toNat).toInt + 1)
      let s ← s.put i.a.toNat (.int n)
      if n < (← s.int i.b.toNat) then s.jump i else .ok s

    | .Some => do s.put i.a.toNat (.some (← s.get i.b.toNat))
    | .Nil => s.put i.a.toNat .nil
    | .JumpNil => do
      (match ← s.get i.b.toNat with
      | .nil => s.jump i
      | .some v => s.put i.a.toNat v
      | _ => wrong)

    | .Call => do
      let s ← s.useSteps 1
      if maxDepth ≤ s.depth then bug .Depth
      else
        let g ← need m.funcs[i.at]?
        let inputs ← s.span (i.row + g.beforeInputs) g.inputs.toNat
        .ok (s.enter i.row g inputs)
    | .NewF => do
      let (_, types) ← need (m.caseOf (m.reg s.func i.a.toNat) i.at)
      s.put i.a.toNat (.func i.at (← s.span i.row types.size))
    | .CallF => do
      let of ← need m.values[i.at]?
      (match s.regs[i.row + of.beforeInputs]? with
      | some .noFunc => bug .NoRecord
      | some (.func k along) => do
        let g ← need (of.cases[k]?.bind (m.funcs[·.func.toNat]?))
        if s.quiet && g.does then bug .NoRecord
        else
          let s ← s.useSteps 1
          if maxDepth ≤ s.depth then bug .Depth
          else
            let inputs ← s.span (i.row + of.beforeInputs + 1) of.inputs.size
            .ok (s.enter i.row g (along ++ inputs))
      | _ => wrong)
    | .Ret => do s.leave (← s.span i.a.toNat s.func.results.size)
    | .Stop => bug (.Stop i.k)

    | .New => do
      let (r, types) ← need (m.recordOf (m.reg s.func i.a.toNat))
      let fields ← s.span i.row types.size
      let s := { s with world := { s.world with rows := s.world.rows.push { mod := m, record := r, fields, part := s.world.part } } }
      s.put i.a.toNat (.record s.world.rows.size)
    | .NoRow => match m.reg s.func i.a.toNat with
      | some (.scope _) => s.put i.a.toNat (.scope 0)
      | some (.func _) => s.put i.a.toNat .noFunc
      | _ => s.put i.a.toNat (.record 0)
    | .GetF => do
      let (_, types) ← need (m.recordOf (m.reg s.func i.b.toNat))
      s.put i.a.toNat (← m.field s types i.at (← s.get i.b.toNat))
    | .SetF => do
      let v ← s.get i.b.toNat
      (match ← s.record i.a.toNat with
      | 0 => bug .NoRecord
      | n + 1 =>
        match s.world.rows[n]?.bind (·.fields[i.at]?) with
        | none => wrong
        | some old => State.next { s with world := s.world.setField n i.at old v })
    | .AddF => do
      let v ← s.get i.b.toNat
      (match ← s.record i.a.toNat with
      | 0 => bug .NoRecord
      | n + 1 =>
        match s.world.rows[n]?.bind (·.fields[i.at]?) with
        | none => wrong
        | some old => do State.next { s with world := s.world.setField n i.at old (← sum old v (i.c == 1)) })

    | .NewL => s.put i.a.toNat (.list #[])
    | .LenL => do s.put i.a.toNat (.int (← whole (← s.list i.b.toNat).size))
    | .GetL => do
      let xs ← s.list i.b.toNat
      (match inside (← s.int i.c.toNat) xs.size with
      | some n => s.put i.a.toNat (xs.getD n .nil)
      | none => bug .Range)
    | .TryL => do
      let xs ← s.list i.b.toNat
      (match inside (← s.int i.c.toNat) xs.size with
      | some n => s.put i.a.toNat (xs.getD n .nil)
      | none => s.jump i)
    | .GetLF => do
      let (_, types) ← need (m.recordOf (m.itemOf (m.reg s.func i.b.toNat)))
      let xs ← s.list i.b.toNat
      (match inside (← s.int i.c.toNat) xs.size with
      | some n => do s.put i.a.toNat (← m.field s types i.at (xs.getD n .nil))
      | none => bug .Range)
    | .Each => do
      let s ← s.useSteps 1
      let xs ← s.list i.b.toNat
      let n ← whole ((← s.int i.c.toNat).toInt + 1)
      let s ← s.put i.c.toNat (.int n)
      (match inside n xs.size with
      | some n => do (← s.put i.a.toNat (xs.getD n .nil)).jump i
      | none => .ok s)
    | .SumF => do
      let (_, types) ← need (m.recordOf (m.itemOf (m.reg s.func i.b.toNat)))
      let xs ← s.list i.b.toNat
      let s ← s.useSteps (xs.size / 64)
      (match m.reg s.func i.a.toNat with
      | some .int => do
        let sum ← xs.toList.foldlM (fun sum x => do
          match ← m.field s types i.at x with
          | .int n => whole (sum.toInt + n.toInt)
          | _ => wrong) (0 : Int64)
        s.put i.a.toNat (.int sum)
      | some .num => do
        let sum ← xs.toList.foldlM (fun sum x => do
          match ← m.field s types i.at x with
          | .num n => .ok (sum + n)
          | _ => wrong) (0 : Float)
        s.put i.a.toNat (.num sum)
      | _ => wrong)
    | .SortL => do
      let keys := (← s.list i.b.toNat).map Value.sortKey
      let s ← s.useSteps (sortSteps keys)
      s.put i.a.toNat (.list ((inOrder keys).map fun n => .int (Int64.ofNat n)))
    | .SetL => do
      let n ← s.int i.b.toNat
      let v ← s.get i.c.toNat
      let xs ← s.list i.a.toNat
      let s := s.clear i.a.toNat
      (match inside n xs.size with
      | some n => s.put i.a.toNat (.list (xs.setIfInBounds n v))
      | none => bug .Range)
    | .Push => do
      let v ← s.get i.b.toNat
      let xs ← s.list i.a.toNat
      let s := s.clear i.a.toNat
      s.put i.a.toNat (.list (xs.push v))
    | .Insert => do
      let n ← s.int i.b.toNat
      let v ← s.get i.c.toNat
      let xs ← s.list i.a.toNat
      let s ← s.useSteps (xs.size / 64)
      let s := s.clear i.a.toNat
      (match inside n (xs.size + 1) with
      | some n => s.put i.a.toNat (.list (xs.insertIdxIfInBounds n v))
      | none => bug .Range)
    | .Append => do
      let ys ← s.list i.b.toNat
      let xs ← s.list i.a.toNat
      let s ← s.useSteps (ys.size / 64)
      let s := s.clear i.a.toNat
      s.put i.a.toNat (.list (xs ++ ys))
    | .RemoveL => do
      let n ← s.int i.b.toNat
      let xs ← s.list i.a.toNat
      let s ← s.useSteps (xs.size / 64)
      let s := s.clear i.a.toNat
      (match inside n xs.size with
      | some n => s.put i.a.toNat (.list (xs.eraseIdxIfInBounds n))
      | none => bug .Range)

    | .NewM => s.put i.a.toNat (.map #[])
    | .LenM => do s.put i.a.toNat (.int (← whole (← s.map i.b.toNat).size))
    | .TryM => do
      let k ← s.key i.c.toNat
      (match (← s.map i.b.toNat).find? (·.1 = k) with
      | some (_, v) => s.put i.a.toNat v
      | none => s.jump i)
    | .SetM => do
      let k ← s.key i.b.toNat
      let v ← s.get i.c.toNat
      let xs ← s.map i.a.toNat
      let s := s.clear i.a.toNat
      (match findKey xs k with
      | some n => s.put i.a.toNat (.map (xs.setIfInBounds n (k, v)))
      | none => s.put i.a.toNat (.map (xs.push (k, v))))
    | .RemoveM => do
      let k ← s.key i.b.toNat
      let xs ← s.map i.a.toNat
      let s ← s.useSteps (xs.size / 64)
      let s := s.clear i.a.toNat
      (match findKey xs k with
      | some n => s.put i.a.toNat (.map (xs.eraseIdxIfInBounds n))
      | none => s.put i.a.toNat (.map xs))
    | .KeyM => do
      let xs ← s.map i.b.toNat
      (match inside (← s.int i.c.toNat) xs.size with
      | some n => do s.put i.a.toNat (← need xs[n]?).1.value
      | none => bug .Range)

    | .Join => do s.put i.a.toNat (.text ((← s.text i.b.toNat) ++ (← s.text i.c.toNat)))
    | .JoinL => do
      let xs ← s.list i.b.toNat
      let between ← s.text i.c.toNat
      let s ← s.useSteps (xs.size / 64)
      s.put i.a.toNat (.text (between.intercalate (← textsIn xs)))
    | .LenT => do s.put i.a.toNat (.int (← whole (← s.text i.b.toNat).length))
    | .IntT => do s.put i.a.toNat (.text (toString (← s.int i.b.toNat).toInt))
    | .NumT => do s.put i.a.toNat (.text (numText (← s.num i.b.toNat)))
    | .FindT => do
      let text ← s.text i.b.toNat
      let part ← s.text i.c.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.put i.a.toNat (.int (← whole ((findText part.toList 0 text.toList).elim (-1) Int.ofNat)))
    | .CutT => do
      let text ← s.text i.b.toNat
      let x ← s.int i.c.toNat
      let y ← s.int (i.c.toNat + 1)
      let s ← s.useSteps (text.utf8ByteSize / 512)
      if 0 ≤ x ∧ x ≤ y ∧ y.toNatClampNeg ≤ text.length then
        s.put i.a.toNat (.text (cutText text x.toNatClampNeg y.toNatClampNeg))
      else bug .Range
    | .SplitT => do
      let text ← s.text i.b.toNat
      let part ← s.text i.c.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.put i.a.toNat (.list ((splitText text part).map .text))
    | .CharT => do
      (match charText (← s.int i.b.toNat) with
      | some text => s.put i.a.toNat (.text text)
      | none => bug .Range)
    | .CodesT => do
      let text ← s.text i.b.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.put i.a.toNat (.list ((codesOf text).map .int))
    | .ReadN => do
      let text ← s.text i.b.toNat
      let s ← s.useSteps (text.utf8ByteSize / 512)
      s.put i.a.toNat (.num (readNum text))

    | .GetS => do
      let (state, types) ← need (m.stateAt i.at)
      let (n, x) ← s.useIn state.scope i.b.toNat
      let place ← need s.places[i.at]?
      if m.path state.scope.toNat = some x.path then s.putRow i.a.toNat (m.held s.world n place types) else wrong
    | .SetS => do
      let (state, types) ← need (m.stateAt i.at)
      let (n, x) ← s.useIn state.scope i.b.toNat
      let place ← need s.places[i.at]?
      let new ← s.span i.a.toNat types.size
      if m.path state.scope.toNat = some x.path then
        State.next { s with world := s.world.setState n place (m.held s.world n place types) new }
      else wrong
    | .AddS => do
      let (state, types) ← need (m.stateAt i.at)
      let (n, x) ← s.useIn state.scope i.b.toNat
      let place ← need s.places[i.at]?
      let more ← s.get i.a.toNat
      if m.path state.scope.toNat = some x.path then
        match (m.held s.world n place types)[0]? with
        | none => wrong
        | some old => do
          State.next { s with world := s.world.setState n place (m.held s.world n place types) #[← sum old more (i.c == 1)] }
      else wrong
    | .KeyS => do
      let x ← s.use (← s.scope i.b.toNat)
      s.put i.a.toNat (← need x.key[i.at]?)
    | .Outer => do
      let x ← s.use (← s.scope i.b.toNat)
      s.put i.a.toNat (.scope x.parent)
    | .Current => do
      let kind ← need (m.kind? i.at)
      let path ← need (m.path i.at)
      let (n, _) ← s.useIn kind.parent i.b.toNat
      let found := (s.world.current n path).bind fun k => match s.world.scopes[k]? with
        | some x => if x.path = path then some k else none
        | none => none
      s.putRow i.a.toNat #[.bool found.isSome, .scope (found.getD 0)]
    | .Now => do
      let s ← s.useSteps 1
      (match i.at with
      | 0 => s.put i.a.toNat (.int s.world.clock)
      | 1 => do s.put i.a.toNat (.int (between (← s.int i.b.toNat) (← s.int i.c.toNat) (s.world.chance s.steps)))
      -- As many bits as a `num` has
      | _ => s.put i.a.toNat (.num (Float.ofNat ((s.world.chance s.steps).toNat / 2 ^ 11) / 9007199254740992.0)))
    | .Close => do
      let n ← s.scope i.a.toNat
      let _ ← s.use n
      .error (.rest (.close n) { s with pc := s.pc + 1 })
    | .Undo => .error (.rest .undo { s with pc := s.pc + 1 })
    | .Quit => .error .stopped
    | .Ask | .Together => do
      let s ← s.useSteps 1
      let row ← need (m.row i)
      let inputs ← s.span (i.row + row.beforeInputs) row.inputs.size
      .error (.rest (.asks i.op i.at inputs) s)
    | .Tell => do
      let s ← s.useSteps 1
      let _ ← m.told s i
      need (s.answer m #[])
    | .Single => do
      let s ← s.useSteps 1
      let row ← need (m.row i)
      let f ← need (m.startFunc i.at)
      let inputs ← s.span (i.row + row.beforeInputs) row.inputs.size
      if !f.inside then
        .error (.rest (.asks i.op i.at inputs) s)
      else match (inputs[0]? : Option Value) with
        | some (.scope n) => do
          let _ ← s.use n
          .error (.rest (.asks i.op i.at inputs) s)
        | _ => wrong
    | .Open | .Forget => do
      let s ← s.useSteps 1
      let row ← need (m.row i)
      let kind ← need (m.kind? i.at)
      let inputs ← s.span (i.row + row.beforeInputs) row.inputs.size
      if kind.parent = 0 then
        .error (.rest (.asks i.op i.at inputs) s)
      else match (inputs[0]? : Option Value) with
        | some (.scope n) => do
          let _ ← s.use n
          .error (.rest (.asks i.op i.at inputs) s)
        | _ => wrong

/-- Runs until the end or a pause. `none` would mean that it never ends, which the steps don't allow, but that isn't proved. -/
def Module.run (m : Module) (s : State) : Option End :=
  match m.step s with
  | .ok s => m.run s
  | .error e => some e
partial_fixpoint

/-- A function with its inputs, before its first instruction -/
def Func.begin (f : Func) (inputs : Array Value) (steps : Nat) (world : World) (places : Array Nat) : State :=
  { func := f, regs := fill inputs f.regs.size, steps, world, places }

/-- Gives each state of a version its number: the one that it has already, or a new one. -/
def World.load (w : World) (m : Module) : World × Array Nat :=
  let same := w.known.map fun (old, j) => (old, samePairs old m, j)
  (List.range m.states.size).foldl (init := (w, #[])) fun (w, places) k =>
    match same.findIdx? fun (old, pairs, j) => sameState old pairs j m k with
    | some place => (w, places.push place)
    | none => ({ w with known := w.known.push (m, k) }, places.push w.known.size)

/-- A function without inputs, alone in a new world -/
def Module.start (m : Module) (f : Func) (steps : Nat) : State :=
  let (world, places) := World.load {} m
  f.begin #[] steps world places

end Drip
