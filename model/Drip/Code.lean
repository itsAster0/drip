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
  | Int | IntK | Num | Bool | Text | Move
  | AddI | SubI | MulI | DivI | RemI | AddIK | MulIK | RemIK
  | AddN | SubN | MulN | DivN | ToNum | Floor | ScaleN | MulAddN
  | EqI | LtI | LeI | EqN | LtN | LeN | EqT | EqR | Not
  | Jump | Back | JumpIf | JumpNot | JumpLtI | JumpLeI | JumpLtIK | Loop
  | Some | Nil | JumpNil
  | Call | Ret | RetNone | Stop
  | New | GetF | SetF
  | NewL | LenL | GetL | TryL | SetL | Push | RemoveL
  | NewM | LenM | TryM | SetM | RemoveM | KeyM
  | Join | LenT | IntT
  deriving DecidableEq, Repr, Inhabited

/-- Each operation at its number in the module file. -/
def Op.all : Array Op := #[
  .Int, .IntK, .Num, .Bool, .Text, .Move,
  .AddI, .SubI, .MulI, .DivI, .RemI, .AddIK, .MulIK, .RemIK,
  .AddN, .SubN, .MulN, .DivN, .ToNum, .Floor, .ScaleN, .MulAddN,
  .EqI, .LtI, .LeI, .EqN, .LtN, .LeN, .EqT, .EqR, .Not,
  .Jump, .Back, .JumpIf, .JumpNot, .JumpLtI, .JumpLeI, .JumpLtIK, .Loop,
  .Some, .Nil, .JumpNil,
  .Call, .Ret, .RetNone, .Stop,
  .New, .GetF, .SetF,
  .NewL, .LenL, .GetL, .TryL, .SetL, .Push, .RemoveL,
  .NewM, .LenM, .TryM, .SetM, .RemoveM, .KeyM,
  .Join, .LenT, .IntT]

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
  result : Option UInt16 := none
  regs : Array UInt16 := #[]
  code : Array Ins := #[]
  deriving Inhabited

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
