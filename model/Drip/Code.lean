/-! The types, instructions and modules of `crates/drip-code/src/lib.rs`, under the same names. -/

namespace Drip

/-- What a register, field, item or key holds. The numbers are places in `Module.types` and `Module.records`, and the
number of a kind of scope. Of a function it's the place in `Module.values`. -/
inductive Ty where
  | int
  | num
  | bool
  | text
  | list (item : UInt16)
  | map (key value : UInt16)
  | record (record : UInt16)
  | opt (value : UInt16)
  | scope (kind : UInt16)
  | func (of : UInt16)
  deriving DecidableEq, Repr, Inhabited

inductive Op where
  | Int | IntK | Num | Bool | Text
  | Move | Take | Lend
  | AddI | SubI | MulI | DivI | RemI | AddIK | MulIK | RemIK
  | AddN | SubN | MulN | DivN | RemN | ToNum | Floor | ScaleN | MulAddN
  | EqI | LtI | LeI | EqN | LtN | LeN | EqT | LtT | EqR | Not
  | Jump | Back | JumpIf | JumpNot | JumpLtI | JumpLeI | JumpLtIK | Loop
  | Some | Nil | JumpNil
  | Call | Ret | Stop
  | New | NoRow | GetF | SetF
  | NewL | LenL | GetL | TryL | GetLF | Each | SumF | SetL | Push | Insert | Append | RemoveL | SortL
  | NewM | LenM | TryM | SetM | RemoveM | KeyM
  | Join | JoinL | LenT | IntT | NumT | FindT | CutT | SplitT | CharT | CodesT | ReadN
  | GetS | SetS | KeyS | Outer | Current | Open | Close
  | Ask | Single | Together | Undo | Quit | Forget
  | NewF | CallF
  | AddF | AddS
  | MoveW | TakeW | LendW
  | Tell
  | Now
  deriving DecidableEq, Repr, Inhabited

/-- Each operation at its number in the module file. -/
def Op.all : Array Op := #[
  .Int, .IntK, .Num, .Bool, .Text,
  .Move, .Take, .Lend,
  .AddI, .SubI, .MulI, .DivI, .RemI, .AddIK, .MulIK, .RemIK,
  .AddN, .SubN, .MulN, .DivN, .RemN, .ToNum, .Floor, .ScaleN, .MulAddN,
  .EqI, .LtI, .LeI, .EqN, .LtN, .LeN, .EqT, .LtT, .EqR, .Not,
  .Jump, .Back, .JumpIf, .JumpNot, .JumpLtI, .JumpLeI, .JumpLtIK, .Loop,
  .Some, .Nil, .JumpNil,
  .Call, .Ret, .Stop,
  .New, .NoRow, .GetF, .SetF,
  .NewL, .LenL, .GetL, .TryL, .GetLF, .Each, .SumF, .SetL, .Push, .Insert, .Append, .RemoveL, .SortL,
  .NewM, .LenM, .TryM, .SetM, .RemoveM, .KeyM,
  .Join, .JoinL, .LenT, .IntT, .NumT, .FindT, .CutT, .SplitT, .CharT, .CodesT, .ReadN,
  .GetS, .SetS, .KeyS, .Outer, .Current, .Open, .Close,
  .Ask, .Single, .Together, .Undo, .Quit, .Forget,
  .NewF, .CallF,
  .AddF, .AddS,
  .MoveW, .TakeW, .LendW,
  .Tell,
  .Now]

structure Ins where
  op : Op
  a : UInt8 := 0
  b : UInt8 := 0
  c : UInt8 := 0
  k : Int32 := 0
  deriving Repr, Inhabited

/-- `k` as a place in a list. The check refuses one below zero. -/
@[inline] def Ins.at (i : Ins) : Nat := i.k.toNatClampNeg

def registers : Nat := 4096

/-- Destination and source of a move. -/
@[inline] def Ins.moves (i : Ins) : Nat × Nat :=
  match i.op with
  | .MoveW | .TakeW | .LendW => (i.k.toUInt32.toNat / 65536, i.k.toUInt32.toNat % 65536)
  | _ => (i.a.toNat, i.b.toNat)

/-- First register of a row for a call or a constructor. -/
@[inline] def Ins.row (i : Ins) : Nat :=
  match i.op with
  | .New | .NewF => i.b.toNat + 256 * i.c.toNat
  | _ => i.a.toNat + 256 * i.b.toNat

structure Func where
  inputs : UInt8 := 0
  /-- One for each input: whether the function only reads it, so that a caller may lend it. -/
  lent : Array Bool := #[]
  results : Array UInt16 := #[]
  regs : Array UInt16 := #[]
  code : Array Ins := #[]
  /-- It may wait for the engine. -/
  pauses : Bool := false
  /-- It may change states and fields, and open and close scopes. -/
  sets : Bool := false
  /-- It runs in the scope of its first input. -/
  inside : Bool := false
  deriving Inhabited

/-- It may do something that others notice. -/
@[inline] def Func.does (f : Func) : Bool := f.pauses || f.sets

/-- How far the first input is after `a` of a `Call`. -/
@[inline] def Func.beforeInputs (f : Func) : Nat := max f.results.size 1

structure Record where
  name : String := ""
  /-- The type of each field -/
  fields : Array UInt16 := #[]
  deriving Inhabited

/-- A function that is a value: its first inputs are what it takes along, the fields of the record `takes`. -/
structure FuncCase where
  func : UInt32 := 0
  takes : Option UInt16 := none
  deriving Inhabited

/-- The functions of one type that something makes a value of -/
structure Values where
  name : String := ""
  /-- The types of what a `CallF` gives. What a function takes along isn't here. -/
  inputs : Array UInt16 := #[]
  /-- One for each input: whether all of them only read it. -/
  lent : Array Bool := #[]
  results : Array UInt16 := #[]
  cases : Array FuncCase := #[]
  deriving Inhabited

/-- How far the function is after `a` of a `CallF`. Its inputs come right after it. -/
@[inline] def Values.beforeInputs (of : Values) : Nat := max of.results.size 1

/-- A kind of scope. Its number is its place in `Module.scopes` plus 1, and 0 is the app. -/
structure Kind where
  name : String := ""
  /-- The kind it's inside of -/
  parent : UInt16 := 0
  key : Array UInt16 := #[]
  /-- Many can be open at once, and `Open` of one closes no other. -/
  many : Bool := false
  deriving Inhabited

/-- A `state` or `saved` -/
structure ScopeState where
  /-- The kind of scope it belongs to -/
  scope : UInt16 := 0
  name : String := ""
  /-- The type as the language has it -/
  means : String := ""
  /-- For a `saved`, its shape -/
  saved : Option UInt16 := none
  /-- Something in it is private, so the phone seals what it keeps of it. -/
  «private» : Bool := false
  /-- Where the phone keeps it: 0 is with its files, 1 only on this device, 2 in the cache -/
  place : UInt8 := 0
  /-- The function that gives its first values, and so says which types it holds -/
  first : UInt32 := 0
  deriving Inhabited

structure Field where
  name : String := ""
  shape : UInt16 := 0
  /-- The function that gives its value when it's left out -/
  default : Option UInt32 := none
  deriving Inhabited

/-- One value of a case, and where it is in the slots of the enum -/
structure Part where
  shape : UInt16 := 0
  slots : Array UInt8 := #[]
  deriving Inhabited

structure Case where
  name : String := ""
  values : Array Part := #[]
  deriving Inhabited

/-- Other shapes are places in `Module.shapes`. -/
inductive Is where
  | plain (name : String)
  | list (item : UInt16)
  | map (key value : UInt16)
  | maybe (of : UInt16)
  | record (name : String) (fields : Array Field)
  | enum (name : String) (error : Bool) (cases : Array Case)
  deriving Inhabited

/-- A type as the language has it, for what is saved. The interpreter never looks at one. -/
structure Shape where
  /-- The types of the registers that hold a value of it -/
  slots : Array UInt16 := #[]
  is : Is := default
  deriving Inhabited

structure Effect where
  name : String := ""
  /-- It's told with `Tell`, and the run goes on. What it gets is in each `Tell`, so it has no inputs and results itself. -/
  tells : Bool := false
  inputs : Array UInt16 := #[]
  results : Array UInt16 := #[]
  deriving Inhabited

/-- Who hears a `Tell`, by its place in `Module.effects` or `Module.starts` -/
inductive To where
  | effect (k : UInt32)
  | start (k : UInt32)
  deriving Inhabited

/-- What an input is each time. A text and a start are places in their tables. -/
inductive Given where
  /-- The zero of its type -/
  | zero
  | int (n : Int64)
  | num (x : Float)
  | bool (b : Bool)
  | text (k : UInt32)
  /-- Where an `int` is. Whoever hears it gets the name. -/
  | start (k : UInt32)
  deriving Inhabited

structure Input where
  /-- By which it's known, whoever hears it -/
  number : UInt16 := 0
  type : UInt16 := 0
  /-- Without it, it's in the next register. -/
  given : Option Given := none
  deriving Inhabited

/-- One way to tell something -/
structure Tell where
  to : To := default
  /-- By rising numbers. Those of a start are the inputs of its function from 1 on, and maybe an `int` for the engine at 0. -/
  inputs : Array Input := #[]
  deriving Inhabited

/-- A function that the engine can start as a task -/
structure Start where
  name : String := ""
  func : UInt32 := 0
  after : Bool := false
  every : Bool := false
  deriving Inhabited

/-- Which starts and states are a source, by their places in the tables -/
structure Source where
  fetch : UInt32 := 0
  value : UInt32 := 0
  updated : UInt32 := 0
  old : UInt32 := 0
  loading : UInt32 := 0
  error : UInt32 := 0
  /-- 0 is none, and n is place n - 1. So are `keep`, `seenUpdated` and `seenLoading`. -/
  fresh : UInt32 := 0
  keep : UInt32 := 0
  /-- A quiet copy of `updated` for `source.state`, or 0 when none. -/
  seenUpdated : UInt32 := 0
  /-- A quiet copy of `loading` for `source.state`, or 0 when none. -/
  seenLoading : UInt32 := 0
  changed : Array UInt32 := #[]
  deriving Inhabited

/-- What a name from before is of: a kind of scope, or a state by its place in the table -/
inductive Of where
  | scope (kind : UInt32)
  | state (k : UInt32)
  deriving Inhabited

/-- What makes the value of a state from one that had another type under its old name -/
structure Turn where
  /-- The old type -/
  shape : UInt16 := 0
  func : UInt32 := 0
  deriving Inhabited

/-- A name that a `saved`, or a scope, had in an older release -/
structure Was where
  of : Of := default
  name : String := ""
  turn : Option Turn := none
  deriving Inhabited

/-- Names and IDs in tagged sections are in strictly increasing order. -/
def ordered [LT α] [DecidableLT α] (xs : Array α) : Bool :=
  Nat.all (xs.size - 1) fun i _ => decide (xs[i]'(by omega) < xs[i + 1]'(by omega))

/-- A start called from Rust, and the shapes on either side of the call. -/
structure Exported where
  name : String := ""
  start : UInt32 := 0
  inputs : Array (String × UInt16) := #[]
  result : Option UInt16 := none
  error : Option UInt16 := none
  deriving Inhabited

structure Module where
  exports : Array Exported := #[]
  types : Array Ty := #[]
  records : Array Record := #[]
  /-- The types of functions that are values -/
  values : Array Values := #[]
  scopes : Array Kind := #[]
  states : Array ScopeState := #[]
  shapes : Array Shape := #[]
  effects : Array Effect := #[]
  tells : Array Tell := #[]
  starts : Array Start := #[]
  sources : Array Source := #[]
  /-- The functions of each `Together` -/
  groups : Array (Array UInt32) := #[]
  /-- The names from before of what is saved. The interpreter never looks at them. -/
  was : Array Was := #[]
  ints : Array Int64 := #[]
  nums : Array Float := #[]
  texts : Array String := #[]
  funcs : Array Func := #[]
  deriving Inhabited

/-- `Memory` and `Copies` are missing, because the model has no limit on them. -/
inductive Bug where
  | Overflow | DivZero | Range | NoRecord | Time | Depth
  | Stop (k : Int32)
  deriving DecidableEq, Repr

end Drip
