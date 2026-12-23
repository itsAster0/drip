import Drip.Read
import Drip.Run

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
  | .record row => match t with
    | some (.record r) =>
      if inside = 4 then out ++ "(..)"
      else
        let types := (m.fieldsOf r).getD #[]
        let fields := match row with
          | 0 => types.map m.zero
          | n + 1 => (w.rows[n]?.map Row.fields).getD #[]
        let each := fun (out, first) (t, x) =>
          (putValue m w (inside + 1) (m.ty t) (if first then out else out.push ' ') x, false)
        ((types.zip fields).foldl each (out.push '(', true)).1.push ')'
    | _ => out

def Bug.name : Bug → String
  | .Overflow => "Overflow"
  | .DivZero => "DivZero"
  | .Range => "Range"
  | .NoRecord => "NoRecord"
  | .Time => "Time"
  | .Depth => "Depth"
  | .Stop k => "Stop " ++ toString k.toInt

/-- Function 0 runs without inputs, so a module that has none, or one with inputs, is refused here. -/
def line (bytes : ByteArray) : String :=
  match readModule bytes with
  | none => "refused"
  | some m =>
    if !m.check then "refused"
    -- Only an engine can run it. `drip-model apps` does that.
    else if m.funcs.any fun f => f.code.any fun i => i.op.ctorIdx ≥ Op.GetS.ctorIdx then "asks"
    else match m.funcs[0]? with
      | none => "refused"
      | some f =>
        if f.inputs ≠ 0 then "refused"
        else match m.run (m.start f 10000) with
          | some (.done #[] _) => "none"
          | some (.done results w) =>
            " ".intercalate ((f.results.zip results).toList.map fun (t, v) => putValue m w 0 (m.ty t) "" v)
          | some (.bug b) => "bug " ++ b.name
          | some .wrong => "wrong type"
          | some .stopped => "stopped"
          | some (.rest _ _) => "waits"
          | none => "no end"

end Drip
