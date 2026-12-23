/-! The types, instructions and modules of `crates/drip-code/src/lib.rs`, under the same names. -/

namespace Drip

/-- What a register, field, item or key holds. The numbers are places in `Module.types` and `Module.records`. -/
inductive Ty where
  | int
  | num
  | bool
  | text
  | list (item : UInt16)
  | map (key value : UInt16)
  | record (record : UInt16)
  | opt (value : UInt16)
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
  | NewL | LenL | GetL | TryL | GetLF | Each | SumF | SetL | Push | Insert | Append | RemoveL
  | NewM | LenM | TryM | SetM | RemoveM | KeyM
  | Join | JoinL | LenT | IntT | NumT | FindT | CutT | SplitT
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
  .NewL, .LenL, .GetL, .TryL, .GetLF, .Each, .SumF, .SetL, .Push, .Insert, .Append, .RemoveL,
  .NewM, .LenM, .TryM, .SetM, .RemoveM, .KeyM,
  .Join, .JoinL, .LenT, .IntT, .NumT, .FindT, .CutT, .SplitT]

structure Ins where
  op : Op
  a : UInt8 := 0
  b : UInt8 := 0
  c : UInt8 := 0
  k : Int32 := 0
  deriving Repr, Inhabited

/-- `k` as a place in a list. The check refuses one below zero. -/
@[inline] def Ins.at (i : Ins) : Nat := i.k.toNatClampNeg

structure Func where
  inputs : UInt8 := 0
  /-- One for each input: whether the function only reads it, so that a caller may lend it. -/
  lent : Array Bool := #[]
  results : Array UInt16 := #[]
  regs : Array UInt16 := #[]
  code : Array Ins := #[]
  deriving Inhabited

/-- How far the first input is after `a` of a `Call`. -/
@[inline] def Func.beforeInputs (f : Func) : Nat := max f.results.size 1

structure Module where
  types : Array Ty := #[]
  records : Array (Array UInt16) := #[]
  ints : Array Int64 := #[]
  nums : Array Float := #[]
  texts : Array String := #[]
  funcs : Array Func := #[]
  deriving Inhabited

/-- `Memory` is missing, because the model has no limit on it. -/
inductive Bug where
  | Overflow | DivZero | Range | NoRecord | Time | Depth
  | Stop (k : Int32)
  deriving DecidableEq, Repr

end Drip
