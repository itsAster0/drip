import Drip.Read
import Drip.Run
import Drip.Saved
import Drip.Share

/-! One line for each module, as `docs/module.md` says under "Comparing". -/

namespace Drip

def hexDigit (n : UInt64) : Char := "0123456789abcdef".toList.getD n.toNat '0'

def putHex (out : String) (digits : Nat) (n : UInt64) : String :=
  digits.fold (fun j _ out => out.push (hexDigit ((n >>> (4 * (digits - 1 - j)).toUInt64) &&& 15))) out

def putText (out : String) (t : String) : String :=
  (t.toUTF8.foldl (fun out byte => putHex out 2 byte.toUInt64) (out.push '"')).push '"'

/-- `inside` is how many records this value is inside of. -/
partial def putValue (m : Module) (w : World) (inside : Nat) (t : Option Ty) (out : String) : Value → String
  | .int n => out ++ toString n.toInt
  | .num x => if x.isNaN then out ++ "nan" else putHex (out ++ "0x") 16 x.toBits
  | .bool b => out ++ toString b
  | .text x => putText out x
  | .nil => out ++ "nil"
  | .unset => out ++ "unset"
  | .scope n => out ++ toString n
  | .some v => match t with
    | some (.opt t) => putValue m w inside (m.ty t) out v
    | _ => out
  | .list xs => match t with
    | some (.list t) =>
      let each := fun (out, first) x =>
        (putValue m w inside (m.ty t) (if first then out else out.push ' ') x, false)
      (xs.foldl each (out.push '[', true)).1.push ']'
    | _ => out
  | .map xs => match t with
    | some (.map k v) =>
      let each := fun (out, first) x =>
        let out := putValue m w inside (m.ty k) (if first then out else out.push ' ') x.1.value
        (putValue m w inside (m.ty v) (out.push ':') x.2, false)
      (xs.foldl each (out.push '{', true)).1.push '}'
    | _ => out
  | .noFunc => out.push '#'
  | .func k along =>
    let types := ((m.caseOf t k).map (·.2)).getD #[]
    let out := out ++ "#" ++ toString k
    if types.isEmpty then out else fieldsIn types along out
  | .record row => match t with
    | some (.record r) =>
      let types := (m.fieldsOf r).getD #[]
      let fields := match row with
        | 0 => types.map m.zero
        | n + 1 => (w.rows[n]?.map Row.fields).getD #[]
      fieldsIn types fields out
    | _ => out
where
  fieldsIn (types : Array UInt16) (values : Array Value) (out : String) : String :=
    if inside = 4 then out ++ "(..)"
    else
      let each := fun (out, first) (t, x) =>
        (putValue m w (inside + 1) (m.ty t) (if first then out else out.push ' ') x, false)
      ((types.zip values).foldl each (out.push '(', true)).1.push ')'

def Bug.name : Bug → String
  | .Overflow => "Overflow"
  | .DivZero => "DivZero"
  | .Range => "Range"
  | .NoRecord => "NoRecord"
  | .Time => "Time"
  | .Depth => "Depth"
  | .Stop k => "Stop " ++ toString k.toInt

/-- What the results look like -/
def results (m : Module) (f : Func) (values : Array Value) (w : World) : String :=
  if values.isEmpty then "none"
  else " ".intercalate ((f.results.zip values).toList.map fun (t, v) => putValue m w 0 (m.ty t) "" v)

/-- Function 0 runs without inputs, so a module that has none, or one with inputs, is refused here. `run` says how it ended. -/
def lineOf (run : Module → Func → Nat → String) (bytes : ByteArray) : String :=
  match readModule bytes with
  | none => "refused"
  | some m =>
    if !m.check then "refused"
    -- Only an engine can run it. `drip-model apps` does that.
    else if m.funcs.any fun f => f.code.any fun i => i.op == .AddS || i.op == .Tell || Op.GetS.ctorIdx ≤ i.op.ctorIdx && i.op.ctorIdx ≤ Op.Forget.ctorIdx then "asks"
    else match m.funcs[0]? with
      | none => "refused"
      | some f =>
        if f.inputs ≠ 0 then "refused"
        else run m f 10000

def line : ByteArray → String := lineOf fun m f steps =>
  match m.run (m.start f steps) with
  | some (.done values w) => results m f values w
  | some (.bug b) => "bug " ++ b.name
  | some .wrong => "wrong type"
  | some .stopped => "stopped"
  | some (.rest _ _) => "waits"
  | none => "no end"

namespace Share

/-- The plain value that somebody sees who reads this one -/
partial def seen (cells : Cells) : Val → Value
  | .plain x => x
  | .some v => .some (seen cells v)
  | .junk => .unset
  | .func k p => match cells[p]? with
    | none => .unset
    | some c => .func k (c.items.map (seen cells))
  | .ref p => match cells[p]? with
    | none => .unset
    | some c =>
      let items := c.items.map (seen cells)
      match c.keys with
      | none => .list items
      | some keys => .map (keys.zip items)

partial def run (m : Module) (s : State) : End :=
  match step m s with
  | .ok s => run m s
  | .error e => e

/-- The same line, from the interpreter that changes lists and maps in place. `unseen` says that it's always the same. -/
def line : ByteArray → String := lineOf fun m f steps =>
  match run m (start f steps) with
  | .done values cells rows =>
    results m f (values.map (seen cells))
      { rows := rows.map fun fields => { mod := m, record := 0, fields := fields.map (seen cells) } }
  | .bug b => "bug " ++ b.name
  | .wrong => "wrong type"
  | .leftOut => "left out"

end Share

/-! ## What a release reads of what another one saved -/

namespace Saved

/-- `rows` are the records with a number of their own. The others are the ones that nobody sees. -/
partial def putValue (w : World) (rows : List Nat) (out : String) : Value → String
  | .int n => out ++ toString n.toInt
  | .num x => putHex (out ++ "0x") 16 x.toBits
  | .bool b => out ++ toString b
  | .text x => putText out x
  | .nil | .record 0 => out ++ "nil"
  | .some v => putValue w rows out v
  | .list xs => all w rows out xs.toList "[" "]"
  | .map xs => all w rows out (xs.toList.flatMap fun x => [x.1.value, x.2]) "{" "}"
  | .record (n + 1) => match rows.findIdx? (· = n) with
    | some at_ => out ++ s!"#{at_}"
    | none => all w rows out ((w.rows[n]?.map (·.fields.toList)).getD []) "(" ")"
  | .unset | .scope _ | .func _ _ | .noFunc => out ++ "wrong"
where
  all (w : World) (rows : List Nat) (out : String) (values : List Value) (first last : String) : String :=
    (values.foldl (fun (out, one) v => (putValue w rows (if one then out else out ++ " ") v, false)) (out ++ first, true)).1 ++ last

/-- What the function of a missing field gives. The test in Rust has the same rule. -/
def given (m : Module) (k : Nat) : Option (Array Value) :=
  if k % 5 = 4 then none
  else m.funcs[k]?.map fun f => f.results.map fun t => match m.ty t with
    | some .int => .int (Int64.ofNat k)
    | some .num => .num 0.5
    | some .bool => .bool true
    | some .text => .text "new"
    | _ => m.zero t

/-- A module, the shape of its state, whether the names of types count, and the entries that the file has for it -/
def line (bytes : ByteArray) : String :=
  let input : Read (ByteArray × UInt16 × Bool × Array (Nat × Bytes)) :=
    return (⟨← Read.list Read.u8⟩, ← Read.u16, ← Read.flag, ← Read.list (return ((← Read.u32).toNat, (← Read.list Read.u8).toList)))
  match input.run bytes 0 with
  | none => "no case"
  | some ((module, root, names, entries), _) => match readModule module with
    | none => "refused"
    | some m =>
      if !m.check then "refused"
      else match read m names root entries.toList (given m) {} 100000 with
        | none => "no"
        | some (values, s) =>
          let rows := s.found.map (·.row)
          rows.foldl (fun out row => putValue.all s.world rows out ((s.world.rows[row]?.map (·.fields.toList)).getD []) " " " ")
            (putValue.all s.world rows "" values.toList "(" ")")

end Saved

end Drip
