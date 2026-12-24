/-! Finding, cutting and splitting text. Places count characters. -/

namespace Drip

/-- The first place where `part` starts in `text`. `at_` is the place of `text` itself. -/
def findText (part : List Char) (at_ : Nat) : List Char → Option Nat
  | [] => if part.isEmpty then some at_ else none
  | c :: rest => if part.isPrefixOf (c :: rest) then some at_ else findText part (at_ + 1) rest

/-- `skip` characters still belong to the last `part` that was found. `now` is the text since then, from its end. -/
def splitFrom (part : List Char) : (text : List Char) → (skip : Nat) → (now : List Char) → Array String → Array String
  | [], _, now, done => done.push (String.ofList now.reverse)
  | _ :: rest, skip + 1, now, done => splitFrom part rest skip now done
  | c :: rest, 0, now, done =>
    if part.isPrefixOf (c :: rest) then splitFrom part rest (part.length - 1) [] (done.push (String.ofList now.reverse))
    else splitFrom part rest 0 (c :: now) done

def splitText (text part : String) : Array String :=
  if part.isEmpty then (text.toList.map String.singleton).toArray else splitFrom part.toList text.toList 0 [] #[]

/-- The characters from place `x` up to, but not with, place `y`. -/
def cutText (text : String) (x y : Nat) : String := String.ofList ((text.toList.drop x).take (y - x))

/-- The character with this number. -/
def charText (n : Int64) : Option String :=
  if 0 ≤ n ∧ n.toNatClampNeg.isValidChar then some (String.singleton (Char.ofNat n.toNatClampNeg)) else none

/-- The number of each character. -/
def codesOf (text : String) : Array Int64 := (text.toList.map (Int64.ofNat ·.toNat)).toArray

end Drip
