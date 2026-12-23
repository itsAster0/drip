import Drip.Code

/-! The check. It reads each function once, from start to end.

Two types are the same when their entries in `types` are equal, so a list of 3 isn't a list of 5, whatever 3 and 5 are.
What an instruction doesn't use can be anything, except `a` of a `Call` without a result, which is 0. -/

namespace Drip

/-- The type at a place in `types`. -/
@[inline] def Module.ty (m : Module) (t : UInt16) : Option Ty := m.types[t.toNat]?

/-- The type of a register. -/
@[inline] def Module.reg (m : Module) (f : Func) (r : Nat) : Option Ty := f.regs[r]?.bind m.ty

def Ty.isKey : Ty → Bool
  | .int | .bool | .text => true
  | _ => false

/-- The types that can be `nil`. -/
def Ty.canBeNil : Ty → Bool
  | .text | .list _ | .map _ _ | .record _ => true
  | _ => false

/-- A type only names ones before it, except through a record. -/
def Module.checkType (m : Module) (place : Nat) : Ty → Bool
  | .int | .num | .bool | .text => true
  | .list t => t.toNat < place
  | .map k v => k.toNat < place && v.toNat < place && (m.ty k).any Ty.isKey
  | .record r => r.toNat < m.records.size
  | .opt t => t.toNat < place && (m.ty t).any Ty.canBeNil

/-- The last instruction is one of these. -/
def Op.ends : Op → _root_.Bool
  | .Ret | .RetNone | .Stop | .Back | .Jump => true
  | _ => false

/-- The registers from `b` on have the types `types`. -/
def Module.checkSpan (m : Module) (f : Func) (b : UInt8) (types : Array UInt16) (count : Nat) : Bool :=
  Nat.all count fun j _ => (m.reg f (b.toNat + j)).isSome && m.reg f (b.toNat + j) == types[j]?.bind m.ty

def Module.checkIns (m : Module) (f : Func) (pc : Nat) (i : Ins) : Bool :=
  let a := m.reg f i.a.toNat
  let b := m.reg f i.b.toNat
  let c := m.reg f i.c.toNat
  let forward := 0 ≤ i.k && pc < i.at && i.at < f.code.size
  let back := 0 ≤ i.k && i.at ≤ pc
  let own := f.inputs ≤ i.a
  (pc + 1 < f.code.size || i.op.ends) &&
  match i.op with
  | .Int => a == some .int
  | .IntK => a == some .int && 0 ≤ i.k && i.at < m.ints.size
  | .Num => a == some .num && 0 ≤ i.k && i.at < m.nums.size
  | .Bool => a == some .bool && (i.k == 0 || i.k == 1)
  | .Text => a == some .text && 0 ≤ i.k && i.at < m.texts.size
  | .Move => a.isSome && a == b
  | .AddI | .SubI | .MulI | .DivI | .RemI => a == some .int && b == some .int && c == some .int
  | .AddIK | .MulIK => a == some .int && b == some .int
  | .RemIK => a == some .int && b == some .int && 0 < i.k
  | .AddN | .SubN | .MulN | .DivN | .MulAddN => a == some .num && b == some .num && c == some .num
  | .ToNum => a == some .num && b == some .int
  | .Floor => a == some .int && b == some .num
  | .ScaleN => a == some .num && b == some .int && c == some .num
  | .EqI => a == some .bool && (b == some .int || b == some .bool) && b == c
  | .LtI | .LeI => a == some .bool && b == some .int && c == some .int
  | .EqN | .LtN | .LeN => a == some .bool && b == some .num && c == some .num
  | .EqT => a == some .bool && b == some .text && c == some .text
  | .EqR => a == some .bool && (b matches some (.record _)) && b == c
  | .Not => a == some .bool && b == some .bool
  | .Jump => forward
  | .Back => back
  | .JumpIf | .JumpNot => a == some .bool && forward
  | .JumpLtI | .JumpLeI => a == some .int && b == some .int && forward
  | .JumpLtIK => a == some .int && forward
  | .Loop => a == some .int && b == some .int && back
  | .Some => (match a with
    | some (.opt t) => b.isSome && b == m.ty t
    | _ => false)
  | .Nil => (a matches some (.opt _))
  | .JumpNil => (match b with
    | some (.opt t) => a.isSome && a == m.ty t && forward
    | _ => false)
  | .Call => 0 ≤ i.k && (match m.funcs[i.at]? with
    | some g => m.checkSpan f i.b g.regs g.inputs.toNat && (match g.result with
      | some t => a.isSome && a == m.ty t
      | none => i.a == 0)
    | none => false)
  | .Ret => (match f.result, a with
    | _, none => false
    | none, _ => false
    | some t, some x => m.ty t == some x && (own || !(x matches .list _ | .map _ _)))
  | .RetNone => f.result.isNone
  | .Stop => true
  | .New => (match a with
    | some (.record r) => m.records[r.toNat]?.any fun fields => m.checkSpan f i.b fields fields.size
    | _ => false)
  | .GetF => (match b with
    | some (.record r) => 0 ≤ i.k && a.isSome && a == (m.records[r.toNat]?.bind (·[i.at]?)).bind m.ty
    | _ => false)
  | .SetF => (match a with
    | some (.record r) => 0 ≤ i.k && b.isSome && b == (m.records[r.toNat]?.bind (·[i.at]?)).bind m.ty
    | _ => false)
  | .NewL => (a matches some (.list _))
  | .LenL => a == some .int && (b matches some (.list _))
  | .GetL => (match b with
    | some (.list t) => a.isSome && a == m.ty t && c == some .int
    | _ => false)
  | .TryL => (match b with
    | some (.list t) => a.isSome && a == m.ty t && c == some .int && forward
    | _ => false)
  | .SetL => (match a with
    | some (.list t) => own && b == some .int && c.isSome && c == m.ty t
    | _ => false)
  | .Push => (match a with
    | some (.list t) => own && b.isSome && b == m.ty t
    | _ => false)
  | .RemoveL => (a matches some (.list _)) && own && b == some .int
  | .NewM => (a matches some (.map _ _))
  | .LenM => a == some .int && (b matches some (.map _ _))
  | .TryM => (match b with
    | some (.map k v) => a.isSome && a == m.ty v && c.isSome && c == m.ty k && forward
    | _ => false)
  | .SetM => (match a with
    | some (.map k v) => own && b.isSome && b == m.ty k && c.isSome && c == m.ty v
    | _ => false)
  | .RemoveM => (match a with
    | some (.map k _) => own && b.isSome && b == m.ty k
    | _ => false)
  | .KeyM => (match b with
    | some (.map k _) => a.isSome && a == m.ty k && c == some .int
    | _ => false)
  | .Join => a == some .text && b == some .text && c == some .text
  | .LenT => a == some .int && b == some .text
  | .IntT => a == some .text && b == some .int

def Module.checkFunc (m : Module) (f : Func) : Bool :=
  f.regs.size ≤ 256 && f.inputs.toNat ≤ f.regs.size &&
  f.regs.all (fun t => (m.ty t).isSome) && f.result.all (fun t => (m.ty t).isSome) &&
  0 < f.code.size && Nat.all f.code.size fun pc _ => m.checkIns f pc f.code[pc]

def Module.check (m : Module) : Bool :=
  Nat.all m.types.size (fun place _ => m.checkType place m.types[place]) &&
  m.records.all (fun fields => fields.size ≤ 256 && fields.all fun t => (m.ty t).isSome) &&
  m.funcs.all m.checkFunc

end Drip
