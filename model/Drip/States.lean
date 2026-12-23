import Drip.Code

/-! What the check knows about each register at an instruction: "States of registers" in `crates/drip-code/src/lib.rs`. -/

namespace Drip

inductive RegState where
  /-- Nothing may read it. -/
  | unset
  /-- The same list or map as in register `s`. -/
  | lent (s : Nat)
  /-- The same list or map as an input that the caller may still hold. -/
  | lentInput
  | owned
  deriving DecidableEq, Repr, Inhabited

abbrev States := Array RegState

/-- The state of one register. One that isn't there is `unset`. -/
@[inline] def stateOf (st : States) (r : Nat) : RegState := st.getD r .unset

@[inline] def isSet (st : States) (r : Nat) : Bool := stateOf st r != .unset

@[inline] def isOwned (st : States) (r : Nat) : Bool := stateOf st r == .owned

/-- When `r` is set, changed or taken, what is lent from it is unset. -/
def setState (st : States) (r : Nat) (new : RegState) : States :=
  (st.map fun x => if x = .lent r then .unset else x).setIfInBounds r new

/-- What `Lend a, b` leaves in a. -/
def lendState (st : States) (b : Nat) : RegState :=
  match stateOf st b with
  | .owned => .lent b
  | other => other

/-- `count` registers from `a` on are set. -/
def rowState (st : States) (a count : Nat) : States :=
  st.mapIdx fun j x => if a ≤ j ∧ j < a + count then .owned else match x with
    | .lent s => if a ≤ s ∧ s < a + count then .unset else x
    | _ => x

/-- What a waiting function keeps in a register: `a` and all after it belong to the function that it called. -/
def keptState (a : Nat) : RegState → RegState
  | .lent s => if a ≤ s then .unset else .lent s
  | x => x

/-- The states after a `Call` with `count` results from `a` on. -/
def callState (st : States) (a count : Nat) : States :=
  st.mapIdx fun j x => if j < a then keptState a x else if j < a + count then .owned else .unset

/-- Whether an input that a call gives away may have the state `x`. `lends` is whether the function only reads it. -/
def mayGive (a : Nat) (lends : Bool) : RegState → Bool
  | .unset => false
  | .owned => true
  | .lent s => lends && s < a
  | .lentInput => lends

/-- The states before the first instruction. -/
def Func.entry (f : Func) : States :=
  f.regs.mapIdx fun j _ =>
    if j < f.inputs.toNat then (if f.lent.getD j false then .lentInput else .owned) else .unset

end Drip
