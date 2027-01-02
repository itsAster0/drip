import Drip.States
import Std.Data.HashSet

/-! The check. It looks at the types of all instructions, and then works out the states of the registers.

Two types are the same when their entries in `types` are equal, so a list of 3 isn't a list of 5, whatever 3 and 5 are.
What an instruction doesn't use can be anything. -/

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
  | .text | .list _ | .map _ _ | .record _ | .func _ => true
  | _ => false

/-- Nothing for the app, which is kind 0 -/
@[inline] def Module.kind? (m : Module) (kind : Nat) : Option Kind :=
  if kind = 0 then none else m.scopes[kind - 1]?

/-- A type only names ones before it, except through a record. -/
def Module.checkType (m : Module) (place : Nat) : Ty → Bool
  | .int | .num | .bool | .text => true
  | .list t => t.toNat < place
  | .map k v => k.toNat < place && v.toNat < place && (m.ty k).any Ty.isKey
  | .record r => r.toNat < m.records.size
  | .opt t => t.toNat < place && (m.ty t).any Ty.canBeNil
  | .scope kind => (m.kind? kind.toNat).isSome
  | .func of => of.toNat < m.values.size

/-- A list, a map or an `Opt` of one. -/
def Module.canLend (m : Module) : Option Ty → Bool
  | some (.list _) | some (.map _ _) => true
  | some (.opt t) => (m.ty t matches some (.list _)) || (m.ty t matches some (.map _ _))
  | _ => false

/-- The type of the items of a list. -/
@[inline] def Module.itemOf (m : Module) : Option Ty → Option Ty
  | some (.list t) => m.ty t
  | _ => none

/-- The types of the fields of a record -/
@[inline] def Module.fieldsOf (m : Module) (r : UInt16) : Option (Array UInt16) := m.records[r.toNat]?.map (·.fields)

/-- A record type, and the types of its fields. -/
@[inline] def Module.recordOf (m : Module) : Option Ty → Option (UInt16 × Array UInt16)
  | some (.record r) => (m.fieldsOf r).map (r, ·)
  | _ => none

/-- The types of what a function takes along when it's a value -/
def Module.along (m : Module) (case : FuncCase) : Option (Array UInt16) :=
  match case.takes with
  | none => some #[]
  | some r => m.fieldsOf r

/-- Case `k` of a type of functions, and the types of what it takes along -/
def Module.caseOf (m : Module) (t : Option Ty) (k : Nat) : Option (FuncCase × Array UInt16) :=
  match t with
  | some (.func of) => (m.values[of.toNat]?.bind (·.cases[k]?)).bind fun case => (m.along case).map (case, ·)
  | _ => none

/-- The type of field `k` of a record type. -/
def Module.fieldOf (m : Module) (t : Option Ty) (k : Nat) : Option Ty :=
  (m.recordOf t).bind fun (_, types) => types[k]?.bind m.ty

/-- The last instruction is one of these. -/
def Op.ends : Op → _root_.Bool
  | .Ret | .Stop | .Back | .Jump | .Quit => true
  | _ => false

/-- `r` has the type `t`, which is there. -/
def Module.is (m : Module) (f : Func) (r : Nat) (t : Option Ty) : Bool :=
  t.isSome && m.reg f r == t

/-- The registers from `b` on have the types `types`. -/
def Module.checkSpan (m : Module) (f : Func) (b : Nat) (types : Array UInt16) (count : Nat) : Bool :=
  Nat.all count fun j _ => (m.reg f (b + j)).isSome && m.reg f (b + j) == types[j]?.bind m.ty

/-! ## Rows, scopes and states -/

/-- The registers of an instruction that asks the engine, from its `a` on -/
structure Asked where
  results : Array (Option Ty)
  inputs : Array (Option Ty)

/-- How far the first input is after `a` -/
@[inline] def Asked.beforeInputs (row : Asked) : Nat := max row.results.size 1

/-- The scope that it's opened in, unless that is the app -/
def Kind.outside (kind : Kind) : Array (Option Ty) := if kind.parent == 0 then #[] else #[some (.scope kind.parent)]

def Func.gives (m : Module) (f : Func) : Array (Option Ty) := f.results.map m.ty

def Func.takes (m : Module) (f : Func) : Array (Option Ty) := (f.regs.extract 0 f.inputs.toNat).map m.ty

/-- The function of a start -/
def Module.startFunc (m : Module) (k : Nat) : Option Func := do m.funcs[(← m.starts[k]?).func.toNat]?

/-- The functions of a group -/
def Module.groupFuncs (m : Module) (k : Nat) : Option (List Func) := do
  (← m.groups[k]?).toList.mapM fun f => m.funcs[f.toNat]?

/-- Nothing for an instruction that doesn't ask, or when `k` is outside its table -/
def Module.row (m : Module) (i : Ins) : Option Asked :=
  match i.op with
  | .Ask => (m.effects[i.at]?).map fun e => { results := e.results.map m.ty, inputs := e.inputs.map m.ty }
  | .Tell => (m.tells[i.at]?).map fun t => { results := #[], inputs := (t.inputs.filter (·.given.isNone)).map (m.ty ·.type) }
  | .Single => (m.startFunc i.at).map fun f => { results := f.gives m, inputs := f.takes m }
  | .Together => (m.groupFuncs i.at).map fun parts =>
    { results := (parts.map (·.gives m)).toArray.flatten, inputs := (parts.map (·.takes m)).toArray.flatten }
  | .Open => (m.kind? i.at).map fun kind =>
    { results := #[some (.scope i.at.toUInt16)]
      inputs := kind.outside ++ kind.key.map m.ty }
  | .Forget => (m.kind? i.at).map fun kind => { results := #[], inputs := kind.outside ++ kind.key.map m.ty }
  | _ => none

/-- The registers from `b` on have these types, which are there. -/
def Module.checkRow (m : Module) (f : Func) (b : Nat) (types : Array (Option Ty)) : Bool :=
  Nat.all types.size fun j _ => (m.reg f (b + j)).isSome && some (m.reg f (b + j)) == types[j]?

/-- The types of the values of a state -/
def Module.holds (m : Module) (state : ScopeState) : Option (Array UInt16) := (m.funcs[state.first.toNat]?).map (·.results)

/-- State `k`, and the types of its values -/
def Module.stateAt (m : Module) (k : Nat) : Option (ScopeState × Array UInt16) :=
  (m.states[k]?).bind fun state => (m.holds state).map (state, ·)

/-- `r` is a scope of this kind. For the app, `r` says nothing. -/
def Module.ofKind (m : Module) (f : Func) (r : Nat) (kind : UInt16) : Bool :=
  kind = 0 || m.reg f r == some (.scope kind)

/-- A function that may pause or set state is only called by one that may do so too. -/
def Func.mayAll (f g : Func) : Bool := (f.pauses || !g.pauses) && (f.sets || !g.sets)

/-- Types, constants and jumps -/
def Module.checkIns (m : Module) (f : Func) (pc : Nat) (i : Ins) : Bool :=
  let a := m.reg f i.a.toNat
  let b := m.reg f i.b.toNat
  let c := m.reg f i.c.toNat
  let forward := 0 ≤ i.k && pc < i.at && i.at < f.code.size
  let back := 0 ≤ i.k && i.at ≤ pc
  match i.op with
  | .Int => a == some .int
  | .IntK => a == some .int && 0 ≤ i.k && i.at < m.ints.size
  | .Num => a == some .num && 0 ≤ i.k && i.at < m.nums.size
  | .Bool => a == some .bool && (i.k == 0 || i.k == 1)
  | .Text => a == some .text && 0 ≤ i.k && i.at < m.texts.size
  | .Move | .MoveW | .Take | .TakeW => m.is f i.moves.1 (m.reg f i.moves.2)
  | .Lend | .LendW => m.is f i.moves.1 (m.reg f i.moves.2) && m.canLend (m.reg f i.moves.2)
  | .AddI | .SubI | .MulI | .DivI | .RemI => a == some .int && b == some .int && c == some .int
  | .AddIK | .MulIK => a == some .int && b == some .int
  | .RemIK => a == some .int && b == some .int && 0 < i.k
  | .AddN | .SubN | .MulN | .DivN | .RemN | .MulAddN => a == some .num && b == some .num && c == some .num
  | .ToNum => a == some .num && b == some .int
  | .Floor => a == some .int && b == some .num
  | .ScaleN => a == some .num && b == some .int && c == some .num
  | .EqI => a == some .bool && (b == some .int || b == some .bool || b matches some (.scope _)) && b == c
  | .LtI | .LeI => a == some .bool && b == some .int && c == some .int
  | .EqN | .LtN | .LeN => a == some .bool && b == some .num && c == some .num
  | .EqT | .LtT => a == some .bool && b == some .text && c == some .text
  | .EqR => a == some .bool && (b matches some (.record _)) && b == c
  | .Not => a == some .bool && b == some .bool
  | .Jump => forward
  | .Back => back
  | .JumpIf | .JumpNot => a == some .bool && forward
  | .JumpLtI | .JumpLeI => a == some .int && b == some .int && forward
  | .JumpLtIK => a == some .int && forward
  | .Loop => a == some .int && b == some .int && back
  | .Some => (match a with
    | some (.opt t) => m.is f i.b.toNat (m.ty t)
    | _ => false)
  | .Nil => (a matches some (.opt _))
  | .JumpNil => (match b with
    | some (.opt t) => m.is f i.a.toNat (m.ty t) && forward
    | _ => false)
  | .Call => 0 ≤ i.k && (match m.funcs[i.at]? with
    | some g => (m.reg f i.row).isSome && m.checkSpan f i.row g.results g.results.size &&
        m.checkSpan f (i.row + g.beforeInputs) g.regs g.inputs.toNat && f.mayAll g
    | none => false)
  | .Ret => m.checkSpan f i.a.toNat f.results f.results.size
  | .Stop => true
  | .New => (match m.recordOf a with
    | some (_, fields) => m.checkSpan f i.row fields fields.size
    | none => false)
  | .NoRow => (a matches some (.record _)) || (a matches some (.scope _)) || (a matches some (.func _))
  | .GetF => 0 ≤ i.k && m.is f i.a.toNat (m.fieldOf b i.at)
  | .SetF => 0 ≤ i.k && m.is f i.b.toNat (m.fieldOf a i.at) && f.sets
  | .AddF => 0 ≤ i.k && m.is f i.b.toNat (m.fieldOf a i.at) && (b == some .int || b == some .num) && i.c ≤ 1 && f.sets
  | .NewL => (a matches some (.list _))
  | .LenL => a == some .int && (b matches some (.list _))
  | .GetL => m.is f i.a.toNat (m.itemOf b) && c == some .int
  | .TryL => m.is f i.a.toNat (m.itemOf b) && c == some .int && forward
  | .GetLF => 0 ≤ i.k && m.is f i.a.toNat (m.fieldOf (m.itemOf b) i.at) && c == some .int
  | .Each => m.is f i.a.toNat (m.itemOf b) && c == some .int && back
  | .SortL => m.itemOf a == some .int && (match m.itemOf b with
    | some .int | some .num | some .text => true
    | _ => false)
  | .SumF => 0 ≤ i.k && m.is f i.a.toNat (m.fieldOf (m.itemOf b) i.at) && (a == some .int || a == some .num)
  | .SetL | .Insert => m.is f i.c.toNat (m.itemOf a) && b == some .int
  | .Push => m.is f i.b.toNat (m.itemOf a)
  | .Append => (a matches some (.list _)) && b == a
  | .RemoveL => (a matches some (.list _)) && b == some .int
  | .NewM => (a matches some (.map _ _))
  | .LenM => a == some .int && (b matches some (.map _ _))
  | .TryM => (match b with
    | some (.map k v) => m.is f i.a.toNat (m.ty v) && m.is f i.c.toNat (m.ty k) && forward
    | _ => false)
  | .SetM => (match a with
    | some (.map k v) => m.is f i.b.toNat (m.ty k) && m.is f i.c.toNat (m.ty v)
    | _ => false)
  | .RemoveM => (match a with
    | some (.map k _) => m.is f i.b.toNat (m.ty k)
    | _ => false)
  | .KeyM => (match b with
    | some (.map k _) => m.is f i.a.toNat (m.ty k) && c == some .int
    | _ => false)
  | .Join => a == some .text && b == some .text && c == some .text
  | .JoinL => a == some .text && m.itemOf b == some .text && c == some .text
  | .LenT => a == some .int && b == some .text
  | .IntT => a == some .text && b == some .int
  | .NumT => a == some .text && b == some .num
  | .FindT => a == some .int && b == some .text && c == some .text
  | .CutT => a == some .text && b == some .text && c == some .int && m.reg f (i.c.toNat + 1) == some .int
  | .SplitT => m.itemOf a == some .text && b == some .text && c == some .text
  | .CharT => a == some .text && b == some .int
  | .CodesT => m.itemOf a == some .int && b == some .text
  | .ReadN => a == some .num && b == some .text

  | .NewF => 0 ≤ i.k && (match m.caseOf a i.at with
    | some (_, types) => m.checkSpan f i.row types types.size
    | none => false)
  | .CallF => 0 ≤ i.k && (match m.values[i.at]? with
    | some of => m.checkSpan f i.row of.results of.results.size &&
        (match m.reg f (i.row + of.beforeInputs) with
          | some (.func at_) => at_.toNat == i.at
          | _ => false) &&
        m.checkSpan f (i.row + of.beforeInputs + 1) of.inputs of.inputs.size
    | none => false)

  | .GetS | .SetS => 0 ≤ i.k && (i.op != .SetS || f.sets) && (match m.stateAt i.at with
    | some (state, types) => m.ofKind f i.b.toNat state.scope && m.checkSpan f i.a.toNat types types.size
    | none => false)
  | .AddS => 0 ≤ i.k && f.sets && i.c ≤ 1 && (a == some .int || a == some .num) && (match m.stateAt i.at with
    | some (state, types) => types.size == 1 && m.ofKind f i.b.toNat state.scope && m.checkSpan f i.a.toNat types types.size
    | none => false)
  | .KeyS => 0 ≤ i.k && (match b with
    | some (.scope kind) => m.is f i.a.toNat (((m.kind? kind.toNat).bind (·.key[i.at]?)).bind m.ty)
    | _ => false)
  | .Outer => (match b with
    | some (.scope kind) => (m.kind? kind.toNat).any fun k => k.parent != 0 && a == some (.scope k.parent)
    | _ => false)
  | .Current => 0 ≤ i.k && i.at < 65536 && (match m.kind? i.at with
    | some kind => m.ofKind f i.b.toNat kind.parent && a == some .bool &&
      m.reg f (i.a.toNat + 1) == some (.scope i.at.toUInt16)
    | none => false)
  | .Now => 0 ≤ i.k && (match i.at with
    | 0 => a == some .int
    | 1 => a == some .int && b == some .int && c == some .int
    | 2 => a == some .num
    | _ => false)
  | .Close => (a matches some (.scope _)) && f.sets
  | .Undo | .Quit => f.sets
  | .Ask | .Tell | .Single | .Together | .Open | .Forget => 0 ≤ i.k && (m.reg f i.row).isSome && (match m.row i with
    | some row => m.checkRow f i.row row.results && m.checkRow f (i.row + row.beforeInputs) row.inputs
    | none => false) && (match i.op with
    | .Open => i.at < 65536 && (f.sets || (m.kind? i.at).any (·.many))
    | .Forget => i.at < 65536 && f.sets
    | .Single => f.pauses && (m.startFunc i.at).all f.mayAll
    | .Together => f.pauses && (m.groupFuncs i.at).all (·.all f.mayAll)
    | .Tell => true
    | _ => f.pauses && !(m.effects[i.at]?).any (·.tells))

/-! ## States -/

/-- Whether an instruction leaves register `r` as it is. Of one that sets several from `a` on, only when `r` is 0. -/
def Ins.keeps (i : Ins) : Bool :=
  match i.op with
  | .Jump | .Back | .JumpIf | .JumpNot | .JumpLtI | .JumpLeI | .JumpLtIK | .Loop | .MulAddN | .SetF | .Ret | .Stop
  | .SetS | .AddF | .AddS | .Close | .Undo | .Quit => true
  | .Take | .TakeW => i.moves.1 != 0 && i.moves.2 != 0
  | .Move | .MoveW | .Lend | .LendW => i.moves.1 != 0
  | .Call | .CallF | .Ask | .Tell | .Single | .Together | .Open | .Forget => i.row != 0
  | _ => i.a != 0


/-- `ways` without the rule for the scope that a function is inside of. -/
def Module.waysOn (m : Module) (f : Func) (pc : Nat) (i : Ins) (st : States) : Option (List (Nat × States)) :=
  let a := i.a.toNat
  let b := i.b.toNat
  let c := i.c.toNat
  let next := (pc + 1, st)
  let there := (i.at, st)
  let put := (pc + 1, setState st a .owned)
  match i.op with
  | .Int | .IntK | .Num | .Bool | .Text | .Nil | .NoRow | .NewL | .NewM => some [put]
  | .Move | .MoveW => if isSet st i.moves.2 then some [(pc + 1, setState st i.moves.1 .owned)] else none
  | .AddIK | .MulIK | .RemIK | .ToNum | .Floor | .Not | .Some | .GetF | .LenL | .SumF | .SortL | .LenM | .LenT | .IntT
  | .NumT | .CharT | .CodesT | .ReadN => if isSet st b then some [put] else none
  | .AddI | .SubI | .MulI | .DivI | .RemI | .AddN | .SubN | .MulN | .DivN | .RemN | .ScaleN
  | .EqI | .LtI | .LeI | .EqN | .LtN | .LeN | .EqT | .LtT | .EqR | .GetL | .GetLF | .KeyM | .Join | .JoinL | .FindT
  | .SplitT => if isSet st b && isSet st c then some [put] else none
  | .MulAddN => if isSet st a && isSet st b && isSet st c then some [put] else none
  | .CutT => if isSet st b && isSet st c && isSet st (c + 1) then some [put] else none
  | .Take | .TakeW => if i.moves.1 != i.moves.2 && isOwned st i.moves.2 then some [(pc + 1, setState (setState st i.moves.2 .unset) i.moves.1 .owned)] else none
  | .Lend | .LendW =>
    if isSet st i.moves.2 && lendState st i.moves.2 != .lent i.moves.1 then some [(pc + 1, setState st i.moves.1 (lendState st i.moves.2))] else none
  | .Jump | .Back => some [there]
  | .JumpIf | .JumpNot | .JumpLtIK => if isSet st a then some [next, there] else none
  | .JumpLtI | .JumpLeI => if isSet st a && isSet st b then some [next, there] else none
  | .Loop => if isSet st a && isSet st b then some [next, there] else none
  | .JumpNil => if isSet st b then some [put, there] else none
  | .TryL | .TryM => if isSet st b && isSet st c then some [put, there] else none
  | .Each => if isSet st b && isSet st c then some [next, (i.at, setState st a .owned)] else none
  | .Call => match m.funcs[i.at]? with
    | some g =>
      if Nat.all g.inputs.toNat fun j _ => mayGive i.row (g.lent.getD j false) (stateOf st (i.row + g.beforeInputs + j))
      then some [(pc + 1, callState st i.row g.results.size)] else none
    | none => none
  | .Ret => if Nat.all f.results.size fun j _ => isOwned st (a + j) then some [] else none
  | .Stop => some []
  | .New => match m.recordOf (m.reg f a) with
    | some (_, fields) => if Nat.all fields.size fun j _ => isSet st (i.row + j) then some [put] else none
    | none => none
  | .SetF | .AddF => if isSet st a && isSet st b then some [next] else none
  | .NewF => match m.caseOf (m.reg f a) i.at with
    | some (_, types) => if Nat.all types.size fun j _ => isSet st (i.row + j) then some [put] else none
    | none => none
  | .CallF => match m.values[i.at]? with
    | some of =>
      if isSet st (i.row + of.beforeInputs) && Nat.all of.inputs.size fun j _ =>
        mayGive i.row (of.lent.getD j false) (stateOf st (i.row + of.beforeInputs + 1 + j))
      then some [(pc + 1, callState st i.row of.results.size)] else none
    | none => none
  | .Push | .RemoveL | .RemoveM => if isSet st b && isOwned st a then some [put] else none
  | .SetL | .SetM | .Insert => if isSet st b && isSet st c && isOwned st a then some [put] else none
  | .Append => if isSet st b && a != b && stateOf st b != .lent a && isOwned st a then some [put] else none
  | .GetS => match m.stateAt i.at with
    | some (state, types) =>
      if state.scope = 0 || isSet st b then some [(pc + 1, rowState st a types.size)] else none
    | none => none
  | .SetS | .AddS => match m.stateAt i.at with
    | some (state, types) =>
      if (state.scope = 0 || isSet st b) && Nat.all types.size fun j _ => isSet st (a + j) then some [next] else none
    | none => none
  | .KeyS | .Outer => if isSet st b then some [put] else none
  | .Now => if i.at != 1 || isSet st b && isSet st c then some [put] else none
  | .Current => match m.kind? i.at with
    | some kind => if kind.parent = 0 || isSet st b then some [(pc + 1, rowState st a 2)] else none
    | none => none
  | .Close => if isSet st a then some [next] else none
  | .Undo => some [next]
  | .Quit => some []
  | .Ask | .Tell | .Single | .Together | .Open | .Forget => match m.row i with
    | some row =>
      if Nat.all row.inputs.size fun j _ => isSet st (i.row + row.beforeInputs + j)
      then some [(pc + 1, callState st i.row row.results.size)] else none
    | none => none

/-- The ways that lead on from an instruction, each with its place and the states there. `none` when a register that it needs
isn't set or owned. -/
def Module.ways (m : Module) (f : Func) (pc : Nat) (i : Ins) (st : States) : Option (List (Nat × States)) :=
  if !f.inside || i.keeps then m.waysOn f pc i st else none

/-- What is known at each instruction. `none` when no way leads there yet. -/
abbrev Known := Array (Option States)

/-- One more way leads to a place, with the states `new`. -/
def meet (new : States) : Option States → Option States
  | none => some new
  | some old => some (old.zipWith (fun x y => if x = y then x else .unset) new)

/-- Goes once over all instructions. -/
def Module.sweep (m : Module) (f : Func) (known : Known) : Known :=
  f.code.size.fold (init := known) fun pc _ known =>
    match known.getD pc none with
    | none => known
    | some st => ((m.ways f pc f.code[pc] st).getD []).foldl (fun known (k, new) => known.modify k (meet new)) known

/-- Goes on until nothing changes. -/
def Module.settle (m : Module) (f : Func) : Nat → Known → Known
  | 0, known => known
  | rounds + 1, known =>
    let new := m.sweep f known
    if new == known then known else m.settle f rounds new

/-- Each round but the last reaches a new place, or unsets a register at one, so there are never more rounds than this. -/
def Module.known (m : Module) (f : Func) : Known :=
  m.settle f (f.code.size * (f.regs.size + 1) + 1) ((Array.replicate f.code.size none).setIfInBounds 0 (some f.entry))

/-- What is known at `k` is also true with the states `st`. -/
def fits (known : Known) (k : Nat) (st : States) : Bool :=
  match known[k]? with
  | some (some old) => Nat.all old.size fun j _ => stateOf old j == .unset || stateOf old j == stateOf st j
  | _ => false

/-- What is known is true at the start, and stays true on each way. The proof only uses this, not how `known` came to be. -/
def Module.checkKnown (m : Module) (f : Func) (known : Known) : Bool :=
  known.size == f.code.size && fits known 0 f.entry && Nat.all f.code.size fun pc _ =>
    match known.getD pc none with
    | none => true
    | some st => match m.ways f pc f.code[pc] st with
      | some ways => ways.all fun (k, new) => fits known k new
      | none => false

/-! ## All of it -/

def Module.checkShape (m : Module) (f : Func) : Bool :=
  f.regs.size ≤ registers && f.regs.all (fun t => (m.ty t).isSome) &&
  f.results.size ≤ 8 && f.results.all (fun t => (m.ty t).isSome) &&
  f.inputs.toNat ≤ f.regs.size && f.lent.size == f.inputs.toNat &&
  Nat.all f.lent.size (fun j _ => !f.lent[j] || m.canLend (m.reg f j)) &&
  f.code.back?.any (·.op.ends) && (!f.inside || f.inputs != 0 && (m.reg f 0 matches some (.scope _)))

def Module.checkFunc (m : Module) (f : Func) : Bool :=
  m.checkShape f && Nat.all f.code.size (fun pc _ => m.checkIns f pc f.code[pc]) && m.checkKnown f (m.known f)

/-- No two are the same. -/
def apart [BEq α] [Hashable α] (xs : Array α) : Bool := (Std.HashSet.ofArray xs).size = xs.size

/-- The slots of a shape -/
def Module.slotsOf (m : Module) (shape : UInt16) : Option (Array UInt16) := m.shapes[shape.toNat]?.map (·.slots)

/-- Two rows of the same types -/
def Module.sameTypes (m : Module) (a b : Array UInt16) : Bool := a.map m.ty == b.map m.ty

/-- `CallF` calls whatever function is in the value, so each of them has to take and give what the type says. -/
def Module.checkValues (m : Module) (of : Values) : Bool :=
  of.inputs.all (fun t => (m.ty t).isSome) && of.results.all (fun t => (m.ty t).isSome) && of.results.size ≤ 8 &&
  of.lent.size == of.inputs.size && Nat.all of.lent.size (fun j _ => !of.lent[j] || m.canLend (of.inputs[j]?.bind m.ty)) &&
  of.cases.all fun case => (m.funcs[case.func.toNat]?).any fun f => (m.along case).any fun types =>
    (case.takes.isNone || types.size != 0) && f.inputs.toNat == types.size + of.inputs.size &&
    m.sameTypes (f.regs.extract 0 f.inputs.toNat) (types ++ of.inputs) && m.sameTypes f.results of.results &&
    Nat.all of.inputs.size fun j _ => !of.lent.getD j false || f.lent.getD (types.size + j) false

/-- The interpreter takes two types of functions with the same look for one, and calls the functions of one of them. So those
that have a function have their own names. -/
def Module.checkFunctions (m : Module) : Bool :=
  m.values.all m.checkValues && apart ((m.values.filter fun of => of.cases.size != 0).map (·.name))

/-- An item of the type `item` holds a value with these slots. Several are the fields of a record that nobody sees. -/
def Module.isItem (m : Module) (item : UInt16) (slots : Array UInt16) : Bool :=
  if slots.size = 1 then m.sameTypes #[item] slots
  else slots.size != 0 && match m.recordOf (m.ty item) with
    | some (_, fields) => m.sameTypes fields slots
    | none => false

/-- What gives a field its value takes nothing, and neither pauses nor sets state. -/
def Module.checkField (m : Module) (field : Field) : Bool :=
  (m.slotsOf field.shape).any fun slots => match field.default with
    | none => true
    | some k => (m.funcs[k.toNat]?).any fun f =>
      f.inputs == 0 && !f.pauses && !f.sets && m.sameTypes f.results slots

/-- Each value of a case has its own places in the slots of the enum, after the first `front` ones. -/
def Module.checkCase (m : Module) (slots : Array UInt16) (front : Nat) (case : Case) : Bool :=
  case.values.all (fun part => part.slots.all (fun at_ => front ≤ at_.toNat && at_.toNat < slots.size) &&
    (m.slotsOf part.shape).any (m.sameTypes (part.slots.map fun at_ => slots.getD at_.toNat 0))) &&
  apart (case.values.flatMap (·.slots))

/-- The slots of a shape are what its parts make of them. -/
def Module.checkSaved (m : Module) (shape : Shape) : Bool :=
  shape.slots.all (fun t => (m.ty t).isSome) &&
  let only : Option Ty := if shape.slots.size = 1 then shape.slots[0]?.bind m.ty else none
  match shape.is with
  | .plain _ => (match only with
    | some .int | some .num | some .bool | some .text => true
    | _ => false)
  | .list item => match only with
    | some (.list t) => (m.slotsOf item).any (m.isItem t)
    | _ => false
  | .map key value => match only with
    | some (.map k v) => (m.slotsOf key).any (m.sameTypes #[k]) && (m.slotsOf value).any (m.isItem v)
    | _ => false
  | .maybe inner => (m.slotsOf inner).any fun slots =>
    if slots.size = 1 && (slots[0]?.bind m.ty).any Ty.canBeNil then
      match only with
      | some (.opt t) => m.sameTypes #[t] slots
      | _ => false
    else (shape.slots[0]?.bind m.ty) == some .bool && m.sameTypes (shape.slots.extract 1 shape.slots.size) slots
  | .record _ fields => match m.recordOf only with
    | some (_, types) => fields.all m.checkField && apart (fields.map (·.name)) &&
      m.sameTypes types (fields.flatMap fun field => (m.slotsOf field.shape).getD #[])
    | none => false
  | .enum _ error cases =>
    let slots := match m.recordOf only with
      | some (_, types) => types
      | none => shape.slots
    let isText := match slots[1]?.bind m.ty with
      | some (.opt t) => m.ty t == some .text
      | _ => false
    (slots[0]?.bind m.ty) == some .int && (!error || isText) &&
      apart (cases.map (·.name)) && cases.all (m.checkCase slots (if error then 2 else 1))

/-- What a state starts with neither pauses nor sets state, and takes only its scope. -/
def Module.checkState (m : Module) (state : ScopeState) : Bool :=
  (state.scope = 0 || (m.kind? state.scope.toNat).isSome) && (m.funcs[state.first.toNat]?).any fun f =>
    !f.pauses && !f.sets && f.results.size != 0 &&
    ((if state.scope = 0 then f.inputs == 0 else f.inputs == 1 && m.reg f 0 == some (.scope state.scope)) &&
      state.saved.all fun shape => (m.slotsOf shape).any (m.sameTypes f.results))

/-- The engine sets the states of a source itself, so they have to hold what it puts there. -/
def Module.checkSource (m : Module) (s : Source) : Bool :=
  (m.states[s.value.toNat]?).any fun value =>
    let holds (k : Nat) (types : Array Ty) : Bool := (m.states[k]?).any fun state =>
      state.scope == value.scope && (m.funcs[state.first.toNat]?).any fun f => f.results.map m.ty == types.map some
    let time (k : UInt32) : Bool := k == 0 || holds (k.toNat - 1) #[.int]
    let seenUpdated (k : UInt32) : Bool := k == 0 || holds (k.toNat - 1) #[.bool, .int]
    let seenLoading (k : UInt32) : Bool := k == 0 || holds (k.toNat - 1) #[.bool]
    let start (k : UInt32) (ok : Func → Bool) : Bool := (m.starts[k.toNat]?).any fun s =>
      !s.after && (m.funcs[s.func.toNat]?).any ok
    holds s.updated.toNat #[.bool, .int] && holds s.old.toNat #[.bool] && holds s.loading.toNat #[.bool] &&
    (m.states[s.error.toNat]?).any (·.scope == value.scope) &&
    time s.fresh && time s.keep && seenUpdated s.seenUpdated && seenLoading s.seenLoading &&
    start s.fetch (fun f => (f.results[0]?.bind m.ty) == some .bool &&
      (if value.scope == 0 then f.inputs == 0
       else f.inside && f.inputs == 1 && m.reg f 0 == some (.scope value.scope))) &&
    s.changed.all fun k => start k fun f => f.inputs.toNat == f.inside.toNat && f.results.size == 0

/-- A name from before, as those in `checkNames`. `none` when it's of nothing that is saved. -/
def Module.before (m : Module) (was : Was) : Option (Bool × UInt16 × String) :=
  match was.of with
  | .scope kind => (m.kind? kind.toNat).map fun s => (true, s.parent, was.name)
  | .state k => (m.states[k.toNat]?.filter (·.saved.isSome)).map fun s => (false, s.scope, was.name)

/-- What makes the value of a state from one of another type only works that out. It takes the old one, and gives what the state holds. -/
def Module.checkTurn (m : Module) (was : Was) : Bool :=
  was.turn.all fun turn => match was.of with
    | .scope _ => false
    | .state k => (m.funcs[turn.func.toNat]?).any fun f =>
      !f.pauses && !f.sets && !f.inside && (m.slotsOf turn.shape).any (m.sameTypes (f.regs.extract 0 f.inputs.toNat)) &&
      (m.states[k.toNat]?.bind fun state => m.funcs[state.first.toNat]?).any fun first => m.sameTypes f.results first.results

/-- Right inside one scope, no two kinds of scopes have the same name, and no two states. A name from before counts too, so the
engine never finds the value of another one under it. -/
def Module.checkNames (m : Module) : Bool :=
  m.was.all (fun was => (m.before was).isSome && m.checkTurn was) &&
  apart (m.scopes.map (fun s => (true, s.parent, s.name)) ++ m.states.map (fun s => (false, s.scope, s.name)) ++
    m.was.filterMap m.before)

/-- The names of built-in values tell Rust how to read their slots. -/
def Module.checkPlain (m : Module) (shape : Shape) : Bool :=
  let slot := shape.slots[0]?.bind m.ty
  match shape.is with
  | .plain "int" | .plain "date" | .plain "time" | .plain "duration" => slot == some .int
  | .plain "num" => slot == some .num
  | .plain "bool" => slot == some .bool
  | .plain "text" => slot == some .text
  | _ => true

def Module.checkExport (m : Module) (e : Exported) : Bool := Id.run do
  let some start := m.starts[e.start.toNat]? | return false
  let some f := m.funcs[start.func.toNat]? | return false
  if e.name.isEmpty || start.after || start.every || f.inside || !f.results.isEmpty then return false
  if !apart (e.inputs.map Prod.fst) then return false
  let mut inputs := #[]
  for (name, shape) in e.inputs do
    let some slots := m.slotsOf shape | return false
    if name.isEmpty || inputs.size + slots.size > f.inputs.toNat then return false
    inputs := inputs ++ slots
  if inputs.map m.ty != f.takes m then return false
  let mut output := #[]
  if let some k := e.error then
    let some shape := m.shapes[k.toNat]? | return false
    let .enum _ true _ := shape.is | return false
    output := #[some Ty.bool] ++ shape.slots.map m.ty
  if let some k := e.result then
    let some slots := m.slotsOf k | return false
    output := output ++ slots.map m.ty
  let mut gave := false
  for i in f.code do
    if i.op != .Ask then continue
    let some effect := m.effects[i.k.toUInt32.toNat]? | return false
    if effect.name != "worker.gave" then continue
    if effect.tells || !effect.results.isEmpty || effect.inputs.map m.ty != output then return false
    gave := true
  return gave || !f.code.any (·.op == .Ret)

def Module.checkExports (m : Module) : Bool :=
  m.exports.isEmpty || (ordered (m.exports.map (·.name)) &&
    m.shapes.all m.checkPlain && m.exports.all m.checkExport)

/-- An input has a type, and what it is each time is one of that type. -/
def Module.checkInput (m : Module) (x : Input) : Bool :=
  (m.ty x.type).any fun type => match x.given with
    | none | some .zero => true
    | some (.int _) => type == .int
    | some (.num _) => type == .num
    | some (.bool _) => type == .bool
    | some (.text k) => type == .text && k.toNat < m.texts.size
    | some (.start k) => type == .int && k.toNat < m.starts.size

/-- Somebody listens to it. A start gets all that its function takes, but for the scope that it's inside of. -/
def Module.checkTell (m : Module) (t : Tell) : Bool :=
  ordered (t.inputs.map (·.number)) && t.inputs.all m.checkInput && match t.to with
  | .effect k => (m.effects[k.toNat]?).any (·.tells)
  | .start k => (m.starts[k.toNat]?).any (fun start => !start.after && !start.every) && (m.startFunc k.toNat).any fun f =>
    let own := t.inputs.filter (·.number != 0)
    t.inputs.all (fun x => x.number != 0 || m.ty x.type == some .int) &&
    Nat.all own.size (fun j _ => own[j].number.toNat == j + 1) &&
    own.map (m.ty ·.type) == (f.takes m).extract f.inside.toNat f.inputs.toNat

def Module.checkTables (m : Module) : Bool :=
  Nat.all m.scopes.size (fun place _ => m.scopes[place].parent.toNat ≤ place &&
    m.scopes[place].key.all fun t => (m.ty t).any Ty.isKey) &&
  m.states.all m.checkState &&
  m.checkNames &&
  (m.effects.all (fun e => e.inputs.all (fun t => (m.ty t).isSome) && e.results.all (fun t => (m.ty t).isSome) &&
    e.results.size ≤ 8 && (!e.tells || e.inputs.size == 0 && e.results.size == 0)) && m.tells.all m.checkTell) &&
  m.starts.all (fun s => (m.funcs[s.func.toNat]?).any fun f =>
    !(s.after && s.every) && (!(s.after || s.every) || f.inputs.toNat == f.inside.toNat && f.results.size == 0)) &&
  (apart (m.starts.map (·.name)) && m.sources.all m.checkSource && apart (m.sources.map (·.fetch)) &&
    m.shapes.all m.checkSaved) &&
  (m.checkExports && m.types.size ≤ 65535 && m.records.size ≤ 65535 && m.values.size ≤ 65535 &&
    m.scopes.size ≤ 65535 && m.shapes.size ≤ 65535 &&
    m.groups.all (fun parts => parts.size != 0 && parts.all fun k =>
      (m.funcs[k.toNat]?).any fun f => (f.results[0]?.bind m.ty) == some .bool))

def Module.check (m : Module) : Bool :=
  Nat.all m.types.size (fun place _ => m.checkType place m.types[place]) &&
  m.records.all (fun r => r.fields.size ≤ 256 && r.fields.all fun t => (m.ty t).isSome) &&
  m.checkTables && m.checkFunctions &&
  m.funcs.all m.checkFunc

end Drip
