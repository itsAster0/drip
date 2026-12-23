import Drip.Tasks

/-! What goes wrong without two of the rules for versions, each in the smallest app. The last lines run them. -/

namespace Drip.Wrong

def i (op : Op) (a : UInt8 := 0) (b : UInt8 := 0) (k : Int32 := 0) : Ins := { op, a, b, c := 0, k }

/-- A version with the scope `Account`, whose key has the type `key`. The app keeps one in the state `last`, and function 1
gives the length of its key, which has to be a text for that. -/
def version (key : UInt16) (code : Array Ins) : Module := {
  types := #[.int, .text, .scope 1]
  scopes := #[{ name := "Account", parent := 0, key := #[key] }]
  states := #[{ scope := 0, name := "last", means := "", saved := false, first := 0 }]
  starts := #[{ name := "go", func := 1, after := false }]
  funcs := #[
    { results := #[2], regs := #[2], code := #[i .NoRow, i .Ret] },
    { results := #[0], regs := #[2, 1, 0], code }] }

/-- Its key is a number, and it does nothing. -/
def old : Module := version 0 #[i .Int 2, i .Ret 2]
/-- Its key is a text. -/
def new : Module := version 1 #[i .GetS 0, i .KeyS 1 0, i .LenT 2 1, i .Ret 2]

#guard old.check && new.check

/-- The old version put an account with the key 5 in its state. -/
def world : World :=
  let (w, places) := World.load {} old
  let place := places.getD 0 0
  { w with
    scopes := w.scopes.insert 2 { path := (old.path 1).getD [], parent := 1, key := #[.int 5] }
    states := w.states.insert (1, place) #[.scope 2] }

/-- How function 1 of the new version ends when its state has this number -/
def ends (w : World) (places : Array Nat) : Option End := do new.run ((← new.funcs[1]?).begin #[] 100 w places)

-- **The names of scopes aren't enough** to say that the types of two versions are the same. By their names alone `last` is one state in
-- both, and then the new version takes the number 5 for a text.
#guard (ends world #[0]) matches some .wrong

-- With the types of the key it's another state. That one is zero, so the task is stopped.
#guard (let (w, places) := world.load new; places == #[1] && (ends w places matches some .stopped))

/-- One start in two versions, which gives a number in one and a text in the other -/
def single (result : UInt16) (one : Ins) (more : Array Ins) : Module := {
  types := #[.int, .text]
  texts := #["a"]
  starts := #[{ name := "f", func := 0, after := false }]
  funcs := #[
    { results := #[result], regs := #[result], code := #[one, i .Ret] },
    { results := #[0], regs := #[result, 0], pauses := true, code := #[i .Single] ++ more }] }

def gives : Module := single 0 (i .Int 0 0 5) #[i .Ret 0]
def wants : Module := single 1 (i .Text) #[i .LenT 1 0, i .Ret 1]

#guard gives.check && wants.check

/-- What function 1 of `wants` ends with, when its `Single` gets the results of function 0 of `by_` -/
def passed (by_ : Module) : Option End := do
  let .done results _ ← by_.run (by_.start (← by_.funcs[0]?) 100) | none
  let .rest _ s ← wants.run (wants.start (← wants.funcs[1]?) 100) | none
  wants.run (← s.answer wants results)

-- **`pass` only works inside one version.** The names of the starts are the same here, and the results aren't.
#guard passed gives matches some .wrong
#guard passed wants matches some (.done #[.int 1] _)

end Drip.Wrong
