import Drip.Show

/-! Modules made by hand, each with the line that `drip-model` must print for it.

`drip-tests bytes` writes them as a stream, and `drip-tests lines` writes the lines. -/

open Drip

/-! ## Writing a module -/

def number (size : Nat) (n : Nat) : ByteArray :=
  size.fold (fun j _ out => out.push (n >>> (8 * j)).toUInt8) .empty

def many (xs : Array α) (one : α → ByteArray) : ByteArray :=
  xs.foldl (fun out x => out ++ one x) (number 4 xs.size)

def flag (b : Bool) : ByteArray := number 1 b.toNat

def text (t : String) : ByteArray := many t.toUTF8.data (⟨#[·]⟩)

def Drip.Ty.bytes (t : Ty) : ByteArray :=
  let (case, x, y) : Nat × UInt16 × UInt16 := match t with
    | .int => (0, 0, 0)
    | .num => (1, 0, 0)
    | .bool => (2, 0, 0)
    | .text => (3, 0, 0)
    | .list t => (4, t, 0)
    | .map k v => (5, k, v)
    | .record r => (6, r, 0)
    | .opt t => (7, t, 0)
    | .scope kind => (8, kind, 0)
    | .func of => (9, of, 0)
  number 1 case ++ number 2 x.toNat ++ number 2 y.toNat

def Drip.Ins.bytes (i : Ins) : ByteArray :=
  ⟨#[(Op.all.idxOf i.op).toUInt8, i.a, i.b, i.c]⟩ ++ number 4 i.k.toUInt32.toNat

def Drip.Func.bytes (f : Func) : ByteArray :=
  number 1 f.inputs.toNat ++ flag f.pauses ++ flag f.sets ++ flag f.inside ++ many f.lent flag ++ many f.results (number 2 ·.toNat)
    ++ many f.regs (number 2 ·.toNat) ++ many f.code Ins.bytes

def given (x : Option α) (one : α → ByteArray) : ByteArray := flag x.isSome ++ (x.map one).getD .empty

def Drip.Is.bytes : Is → ByteArray
  | .plain name => number 1 0 ++ text name
  | .list item => number 1 1 ++ number 2 item.toNat
  | .map key value => number 1 2 ++ number 2 key.toNat ++ number 2 value.toNat
  | .maybe shape => number 1 3 ++ number 2 shape.toNat
  | .record name fields => number 1 4 ++ text name ++ many fields fun f =>
    text f.name ++ number 2 f.shape.toNat ++ given f.default (number 4 ·.toNat)
  | .enum name error cases => number 1 5 ++ text name ++ flag error ++ many cases fun c =>
    text c.name ++ many c.values fun part => number 2 part.shape.toNat ++ many part.slots (number 1 ·.toNat)

def Drip.Of.bytes : Of → ByteArray
  | .scope kind => number 1 0 ++ number 4 kind.toNat
  | .state k => number 1 1 ++ number 4 k.toNat

def Drip.Tell.bytes (t : Tell) : ByteArray :=
  (match t.to with
    | .effect k => number 1 0 ++ number 4 k.toNat
    | .start k => number 1 1 ++ number 4 k.toNat)
  ++ many t.inputs fun x => number 2 x.number.toNat ++ number 2 x.type.toNat ++ match x.given with
    | none => number 1 0
    | some .zero => number 1 1
    | some (.bool b) => number 1 (2 + b.toNat)
    | some (.int n) =>
      if n.toInt32.toInt64 = n then number 1 4 ++ number 4 n.toInt32.toUInt32.toNat else number 1 5 ++ number 8 n.toUInt64.toNat
    | some (.num x) => number 1 6 ++ number 8 x.toBits.toNat
    | some (.text k) => number 1 7 ++ number 4 k.toNat
    | some (.start k) => number 1 8 ++ number 4 k.toNat

/-- A section after a module. `more` is how many bytes it says to have besides those that it has. -/
def section_ (tag : Nat) (body : ByteArray) (more := 0) : ByteArray := number 1 tag ++ number 4 (body.size + more) ++ body

def Drip.Module.bytes (m : Module) : ByteArray :=
  let ids (xs : Array UInt16) := many xs (number 2 ·.toNat)
  "DRIP".toUTF8 ++ number 4 20 ++ many m.types Ty.bytes ++ many m.records (fun r => text r.name ++ ids r.fields)
    ++ many m.values (fun of => text of.name ++ ids of.inputs ++ many of.lent flag ++ ids of.results
      ++ many of.cases fun c => number 4 c.func.toNat ++ given c.takes (number 2 ·.toNat))
    ++ many m.scopes (fun s => text s.name ++ number 2 s.parent.toNat ++ ids s.key ++ flag s.many)
    ++ many m.states (fun s => number 2 s.scope.toNat ++ text s.name ++ text s.means
      ++ given s.saved (number 2 ·.toNat) ++ flag s.private ++ number 1 s.place.toNat
      ++ number 4 s.first.toNat)
    ++ many m.shapes (fun s => ids s.slots ++ s.is.bytes)
    ++ many m.effects (fun e => text e.name ++ flag e.tells ++ ids e.inputs ++ ids e.results)
    ++ many m.tells Tell.bytes
    ++ many m.starts (fun s => text s.name ++ number 4 s.func.toNat ++ flag s.after ++ flag s.every)
    ++ many m.sources (fun s => number 4 s.fetch.toNat ++ number 4 s.value.toNat ++ number 4 s.updated.toNat
      ++ number 4 s.old.toNat ++ number 4 s.loading.toNat ++ number 4 s.error.toNat
      ++ number 4 s.fresh.toNat ++ number 4 s.keep.toNat
      ++ number 4 s.seenUpdated.toNat ++ number 4 s.seenLoading.toNat
      ++ many s.changed (number 4 ·.toNat))
    ++ many m.groups (many · (number 4 ·.toNat))
    ++ many m.was (fun w => w.of.bytes ++ text w.name ++ given w.turn fun t => number 2 t.shape.toNat ++ number 4 t.func.toNat)
    ++ many m.ints (number 8 ·.toUInt64.toNat) ++ many m.nums (number 8 ·.toBits.toNat)
    ++ many m.texts text ++ many m.funcs Func.bytes ++ number 4 0 ++
    if m.exports.isEmpty then .empty else
      section_ 1 <| many m.exports fun e =>
        text e.name ++ number 4 e.start.toNat ++ many e.inputs (fun p => text p.1 ++ number 2 p.2.toNat) ++
        given e.result (number 2 ·.toNat) ++ given e.error (number 2 ·.toNat)

/-! ## The modules -/

/-- All tests share these types, records and constants. -/
def types : Array Ty := #[
  .int, .num, .bool, .text,
  .list 0,      -- 4
  .map 3 0,     -- 5
  .record 0,    -- 6: a number and a text
  .record 1,    -- 7: a number and the next one, which has no end
  .opt 3,       -- 8
  .opt 7,       -- 9
  .list 4,      -- 10
  .map 0 4,     -- 11
  .map 2 1,     -- 12
  .list 6,      -- 13
  .opt 4,       -- 14
  .list 3,      -- 15
  .record 2,    -- 16: a decimal
  .list 16,     -- 17
  .list 1]      -- 18

def base : Module := {
  types
  records := #[{ fields := #[0, 3] }, { fields := #[0, 7] }, { fields := #[1] }]
  ints := #[9223372036854775807, -9223372036854775808]
  nums := #[1.5, -2.5, 0.0, 1e300, 9223372036854775808.0, -0.0, -9223372036854775808.0,
    7.5, 0.1, 1125899906842624.25, 1e21, 5e-7, 123.456, 1e23, 4.35]
  texts := #["", "a", "é😀", "a,é😀,,b", ",", "aaa", "aa", "ab"] }

/-- Function 0 with these registers. Nothing is set before `code`. -/
def bare (results : Array UInt16) (regs : Array UInt16) (code : Array Ins) : ByteArray :=
  { base with funcs := #[{ results, regs, code }] }.bytes

def i (op : Op) (a : UInt8 := 0) (b : UInt8 := 0) (c : UInt8 := 0) (k : Int32 := 0) : Ins := { op, a, b, c, k }

def ret (a : UInt8 := 0) : Ins := i .Ret a

/-- Sets a register to what is zero for its type. -/
def zero (type r : Nat) : Ins :=
  let r := r.toUInt8
  match types.getD type .int with
  | .int => i .Int r
  | .num => i .Num r (k := 2)
  | .bool => i .Bool r
  | .text => i .Text r
  | .list _ => i .NewL r
  | .map _ _ => i .NewM r
  | .record _ => i .NoRow r
  | .opt _ => i .Nil r
  | .scope _ | .func _ => i .NoRow r

/-- Starts with a zero in each register that isn't an input. The jumps in `code` count from its own start. -/
def ready (f : Func) : Func :=
  let first := (f.regs.mapIdx fun r type => zero type.toNat r).extract f.inputs.toNat f.regs.size
  let moved (x : Ins) : Ins := match x.op with
    | .Jump | .Back | .JumpIf | .JumpNot | .JumpLtI | .JumpLeI | .JumpLtIK | .Loop | .JumpNil | .TryL | .TryM | .Each =>
      { x with k := x.k + first.size.toInt32 }
    | _ => x
  { f with code := first ++ f.code.map moved, sets := f.sets || f.code.any fun i => i.op == .SetF || i.op == .AddF }

/-- Function 0 with these registers, which start as zero. -/
def one (results : Array UInt16) (regs : Array UInt16) (code : Array Ins) : ByteArray :=
  { base with funcs := #[ready { results, regs, code }] }.bytes

def two (f g : Func) : ByteArray := { base with funcs := #[ready f, ready g] }.bytes

/-- `x op y` for two numbers. -/
def whole (op : Op) (x y : Int32) : ByteArray :=
  one #[0] #[0, 0, 0] #[i .Int 0 (k := x), i .Int 1 (k := y), i op 2 0 1, ret 2]

/-- `ints[k]`, then `code` on register 0 with 1 in register 1. -/
def large (k : Int32) (code : Ins) : ByteArray :=
  one #[0] #[0, 0] #[i .IntK 0 (k := k), i .Int 1 (k := 1), code, ret 0]

def floored (k : Int32) : ByteArray :=
  one #[0] #[0, 1] #[i .Num 1 (k := k), i .Floor 0 1, ret 0]

/-- `nums[x] % nums[y]` -/
def rest (x y : Int32) : ByteArray :=
  one #[1] #[1, 1] #[i .Num 0 (k := x), i .Num 1 (k := y), i .RemN 0 0 1, ret]

/-- `code` for the texts `x` and `y` in registers 1 and 2. Register 0 has the type `type`, and 3 and 4 are Int. -/
def about (type : UInt16) (x y : Int32) (code : Array Ins) : ByteArray :=
  one #[type] #[type, 3, 3, 0, 0] (#[i .Text 1 (k := x), i .Text 2 (k := y)] ++ code ++ #[ret])

/-- `"a"` doubled this often in register 1 and `"a"` in register 2, then `code`. -/
def long (doubled : Int32) (type : UInt16) (code : Array Ins) : ByteArray :=
  one #[0] #[0, 3, 3, 0, 0, type] (#[
    i .Int 4 (k := doubled), i .Text 1 (k := 1), i .Text 2 (k := 1), i .Join 1 1 1, i .Loop 3 4 (k := 3)] ++ code)

/-- `nums[k]` as text -/
def written (k : Int32) : ByteArray := one #[3] #[3, 1] #[i .Num 1 (k := k), i .NumT 0 1, ret]

def quoted (t : String) : String := putText "" t

/-- The number that a text is -/
def said (t : String) : ByteArray :=
  { base with texts := #["", t], funcs := #[ready { results := #[1], regs := #[1, 3], code := #[
    i .Text 1 (k := 1), i .ReadN 0 1, ret] }] }.bytes

/-- A function that has a list, a second one, one of lists, an Int, a Bool, an Opt of a list and another list. Nothing is
set. Function 1 reads two lists, function 2 reads one and changes another, and function 3 gives two. -/
def follow (code : Array Ins) : ByteArray :=
  { base with funcs := #[
    { regs := #[4, 4, 10, 0, 2, 14, 4], code := code ++ #[ret] },
    { inputs := 2, lent := #[true, true], regs := #[4, 4], code := #[ret] },
    { inputs := 2, lent := #[true, false], regs := #[4, 4], code := #[ret] },
    { results := #[4, 4], code := #[i .Stop] }] }.bytes

/-- Function 1 has these inputs, which it may be lent or owns. Function 0 does nothing. -/
def input (lent : Array Bool) (regs : Array UInt16) (code : Array Ins) (results : Array UInt16 := #[]) : ByteArray :=
  { base with funcs := #[{ code := #[ret] }, { inputs := lent.size.toUInt8, lent, results, regs, code }] }.bytes

/-- Function 0 calls function 1 with `n`, and that calls itself until its input is 0. -/
def deep (n : Int32) : ByteArray := two
  { results := #[0], regs := #[0, 0], code := #[i .Int 1 (k := n), i .Call 0 (k := 1), ret] }
  { inputs := 1, lent := #[false], results := #[0], regs := #[0, 0, 0], code := #[
    i .JumpLtIK 0 0 1 (k := 4), i .AddIK 2 0 (k := -1), i .Call 1 (k := 1), ret 1, ret] }

/-- A loop that uses `n` steps. -/
def loop (n : Int32) (more : Array Ins := #[]) : ByteArray :=
  one #[0] #[0, 0] (#[i .Int 1 (k := n), i .Loop 0 1 (k := 1)] ++ more ++ #[ret 0])

/-- `[10 20 30]` in register 0 and `n` in register 1, then `code`. -/
def listed (result : UInt16) (n : Int32) (code : Array Ins) : ByteArray :=
  one #[result] #[4, 0, 0, 4, 10] (#[
    i .Int 1 (k := 10), i .Push 0 1, i .Int 1 (k := 20), i .Push 0 1, i .Int 1 (k := 30), i .Push 0 1,
    i .Int 1 (k := n)] ++ code)

/-- `{"61":1 "":2}` in register 0, `"a"` in register 1 and `n` in register 2, then `code`. -/
def mapped (result : UInt16) (n : Int32) (code : Array Ins) : ByteArray :=
  one #[result] #[5, 3, 0, 3, 5] (#[
    i .Text 1 (k := 1), i .Int 2 (k := 1), i .SetM 0 1 2, i .Int 2 (k := 2), i .SetM 0 3 2,
    i .Int 2 (k := n)] ++ code)

/-- Function values take an Int and give one. Function 1 adds 1. Function 2 took a number and a list along, and adds the number and
the length of the list. Function 0 has a result, a function value, its input, and what function 2 wants. -/
def calls (code : Array Ins) (results : Array UInt16 := #[0]) (change : Module → Module := id) : ByteArray :=
  (change { base with
    types := types ++ #[.func 0, .list 19]
    records := base.records.push { fields := #[0, 4] }
    values := #[{ name := "add", inputs := #[0], lent := #[false], results := #[0], cases := #[{ func := 1 }, { func := 2, takes := some 3 }] }]
    funcs := #[
      { results, regs := #[0, 19, 0, 0, 4, 20], code },
      { inputs := 1, lent := #[false], results := #[0], regs := #[0], code := #[i .AddIK 0 0 (k := 1), ret] },
      { inputs := 3, lent := #[false, false, false], results := #[0], regs := #[0, 4, 0], code := #[
        i .AddI 0 0 2, i .LenL 2 1, i .AddI 0 0 2, ret] }] }).bytes

/-- The type of the functions is changed. -/
def otherType (change : Values → Values) : ByteArray :=
  calls #[i .Int 0, ret] (change := fun m => { m with values := m.values.map change })

/-- A function value that is lent a list, for a function that has this in its table. -/
def lending (lent : Array Bool) : ByteArray :=
  { base with
    types := types.push (.func 0)
    values := #[{ name := "count", inputs := #[4], lent := #[true], results := #[0], cases := #[{ func := 1 }] }]
    funcs := #[
      { results := #[0], regs := #[0, 19, 4, 0], code := #[i .NewF 1, i .NewL 2, i .Int 3, i .Push 2 3, i .CallF 0, ret] },
      { inputs := 1, lent, results := #[0], regs := #[4, 0], code := #[i .LenL 1 0, ret 1] }] }.bytes

def good : Module := { base with funcs := #[{ code := #[ret] }] }

/-- `good` with other types or records. -/
def shaped (types : Array Ty) (records : Array (Array UInt16) := #[]) : ByteArray :=
  { good with types, records := records.map fun fields => { fields } }.bytes

/-- A module whose one text has these bytes. -/
def encoded (text : Array UInt8) : ByteArray :=
  let bytes := { funcs := good.funcs, texts := #["".pushn 'x' text.size] : Module }.bytes
  text.size.fold (fun j _ bytes => bytes.set! (72 + j) text[j]!) bytes

def exported : Module := { base with
  shapes := #[{ slots := #[0], is := .plain "int" }]
  effects := #[{ name := "worker.gave", inputs := #[0] }]
  starts := #[{ name := "export:m.echo" }]
  funcs := #[{ inputs := 1, lent := #[false], regs := #[0, 0], pauses := true, code := #[i .Move 1 0, i .Ask 0, ret] }]
  exports := #[{ name := "m.echo", inputs := #[("x", 0)], result := some 0 }] }

def wide (op : Op) (dst src : Nat) : Ins :=
  i op (k := (dst * 65536 + src).toInt32)

def farCall : ByteArray :=
  { base with funcs := #[
    { results := #[0], regs := .replicate 303 0, code := #[
      i .Int 0 (k := 41), wide .MoveW 302 0, i .Call 45 1 (k := 1), wide .MoveW 0 301, ret] },
    { inputs := 1, lent := #[false], results := #[0], regs := #[0], code := #[i .AddIK 0 0 (k := 1), ret] }] }.bytes

def tests : Array (String × ByteArray) := #[
  ("asks", exported.bytes),
  ("refused", { exported with exports := exported.exports ++ exported.exports }.bytes),
  ("refused", { exported with exports := exported.exports.modify 0 ({ · with result := none }) }.bytes),
  ("refused", { exported with exports := exported.exports.modify 0 ({ · with start := 1 }) }.bytes),
  ("refused", { exported with shapes := #[{ slots := #[0], is := .plain "text" }] }.bytes),
  ("refused", { exported with effects := exported.effects.modify 0 ({ · with tells := true }) }.bytes),
  -- Sections: those from 128 on can be skipped, and no other one may be there twice or be unknown.
  ("none", good.bytes ++ section_ 1 (number 4 0)),
  ("none", good.bytes ++ section_ 128 (number 3 7) ++ section_ 255 .empty ++ section_ 1 (number 4 0) ++ section_ 128 .empty),
  ("asks", exported.bytes ++ section_ 200 exported.bytes),
  ("refused", exported.bytes ++ section_ 1 (number 4 0)),
  ("refused", good.bytes ++ section_ 0 .empty),
  ("refused", good.bytes ++ section_ 2 (number 4 0)),
  ("refused", good.bytes ++ section_ 127 .empty),
  ("refused", good.bytes ++ section_ 1 (number 5 0)),
  ("refused", good.bytes ++ section_ 1 (number 4 0) (more := 1)),
  ("refused", good.bytes ++ section_ 128 (number 3 7) (more := 1)),
  ("refused", good.bytes ++ number 1 128),
  -- Whole numbers
  ("7", whole .AddI 3 4),
  ("-1", whole .SubI 3 4),
  ("-12", whole .MulI 3 (-4)),
  ("-4", whole .DivI (-7) 2),
  ("-4", whole .DivI 7 (-2)),
  ("3", whole .DivI (-7) (-2)),
  ("1", whole .RemI (-7) 2),
  ("-1", whole .RemI 7 (-2)),
  ("0", whole .RemI 6 (-2)),
  ("bug DivZero", whole .DivI 1 0),
  ("bug DivZero", whole .RemI 1 0),
  ("9223372036854775806", large 0 (i .AddIK 0 0 (k := -1))),
  ("bug Overflow", large 0 (i .AddIK 0 0 (k := 1))),
  ("bug Overflow", large 0 (i .AddI 0 0 1)),
  ("bug Overflow", large 1 (i .SubI 0 0 1)),
  ("bug Overflow", large 1 (i .MulIK 0 0 (k := -1))),
  ("-9223372036854775808", large 1 (i .MulI 0 0 1)),
  ("bug Overflow", one #[0] #[0, 0] #[i .IntK 0 (k := 1), i .Int 1 (k := -1), i .DivI 0 0 1, ret 0]),
  ("0", one #[0] #[0, 0] #[i .IntK 0 (k := 1), i .Int 1 (k := -1), i .RemI 0 0 1, ret 0]),
  ("2", one #[0] #[0] #[i .Int 0 (k := -7), i .RemIK 0 0 (k := 3), ret 0]),
  -- Decimals
  ("0x3ff8000000000000", one #[1] #[1] #[i .Num 0 (k := 0), ret 0]),
  ("0x8000000000000000", one #[1] #[1] #[i .Num 0 (k := 5), ret 0]),
  ("nan", one #[1] #[1] #[i .DivN 0 0 0, ret 0]),
  ("0x7ff0000000000000", one #[1] #[1, 1] #[i .Num 0 (k := 0), i .DivN 0 0 1, ret 0]),
  ("0xc00e000000000000", one #[1] #[1, 1, 1] #[
    i .Num 0 (k := 0), i .Num 1 (k := 1), i .MulAddN 0 1 2, ret 0]),
  ("0xc014000000000000", one #[1] #[1, 0, 1] #[
    i .Int 1 (k := 2), i .Num 2 (k := 1), i .ScaleN 0 1 2, ret 0]),
  ("0x43e0000000000000", one #[1] #[1, 0] #[i .IntK 1 (k := 0), i .ToNum 0 1, ret 0]),
  ("-3", floored 1),
  ("0", floored 5),
  ("-9223372036854775808", floored 6),
  ("bug Overflow", floored 4),
  ("bug Overflow", floored 3),
  ("bug Overflow", one #[0] #[0, 1] #[i .DivN 1 1 1, i .Floor 0 1, ret 0]),
  ("0x0000000000000000", rest 7 0),
  ("0x3fb9999999999994", rest 0 8), -- 1.5 % 0.1 is a bit less than 0.1, because 0.1 is a bit too large
  ("0xbff0000000000000", rest 0 1), -- 1.5 has another sign than -2.5, so 1.5 - 2.5 = -1
  ("0x3fe0000000000000", rest 1 0),
  ("0x8000000000000000", rest 5 1),
  ("0x0000000000000000", rest 5 0),
  ("nan", rest 0 2),
  ("0x3ff8000000000000", rest 0 3),
  ("nan", one #[1] #[1, 1] #[i .Num 0 (k := 0), i .DivN 1 0 1, i .RemN 0 1 0, ret]),
  ("0xfff0000000000000", one #[1] #[1, 1, 1] #[i .Num 0 (k := 0), i .Num 1 (k := 1), i .DivN 1 1 2, i .RemN 0 0 1, ret]),
  -- Comparing
  ("true", one #[2] #[2, 1, 1] #[i .Num 1 (k := 5), i .EqN 0 1 2, ret 0]),
  ("false", one #[2] #[2, 1] #[i .DivN 1 1 1, i .EqN 0 1 1, ret 0]),
  ("false", one #[2] #[2, 1] #[i .DivN 1 1 1, i .LeN 0 1 1, ret 0]),
  ("false", one #[2] #[2, 2] #[i .Bool 1 (k := 1), i .EqI 0 0 1, ret 0]),
  ("true", one #[2] #[2, 0, 0] #[i .Int 1 (k := -1), i .LtI 0 1 2, ret 0]),
  ("true", one #[2] #[2, 3, 3, 3] #[
    i .Text 1 (k := 1), i .Text 2 (k := 1), i .Join 1 1 3, i .EqT 0 1 2, ret 0]),
  ("true", one #[2] #[2] #[i .Not 0 0, ret 0]),
  ("true", about 2 6 5 #[i .LtT 0 1 2]),
  ("false", about 2 5 6 #[i .LtT 0 1 2]),
  ("false", about 2 5 5 #[i .LtT 0 1 2]),
  ("true", about 2 7 2 #[i .LtT 0 1 2]),
  -- Jumps, steps and depth
  ("none", one #[] #[] #[ret]),
  ("bug Stop -3", one #[] #[] #[i .Stop (k := -3)]),
  ("5", one #[0] #[0, 2] #[i .Int 0 (k := 5), i .JumpNot 1 (k := 3), i .Int 0 (k := 6), ret 0]),
  ("6", one #[0] #[0, 2] #[i .Int 0 (k := 5), i .JumpIf 1 (k := 3), i .Int 0 (k := 6), ret 0]),
  ("10000", loop 10000),
  ("bug Time", loop 10001),
  ("bug Time", one #[] #[] #[i .Back]),
  -- `Loop` uses its step before it adds, and `Call` before it looks at the depth
  ("bug Overflow", one #[] #[0] #[i .IntK 0 (k := 0), i .Loop 0 0 (k := 1), ret]),
  ("bug Time", one #[] #[0, 0, 0] #[
    i .Int 1 (k := 10000), i .IntK 2 (k := 0), i .Loop 0 1 (k := 2), i .Loop 2 2 (k := 3), ret]),
  ("0", deep 198),
  ("bug Depth", deep 199),
  ("bug Time", two
    { regs := #[0, 0], code := #[i .Int 1 (k := 9801), i .Loop 0 1 (k := 1), i .Call (k := 1), ret] }
    { regs := #[0], code := #[i .Call (k := 1), ret] }),
  ("bug Depth", two
    { regs := #[0, 0], code := #[i .Int 1 (k := 9800), i .Loop 0 1 (k := 1), i .Call (k := 1), ret] }
    { regs := #[0], code := #[i .Call (k := 1), ret] }),
  -- What a function does to its input stays there, when the caller shares it
  ("[[] [0]]", two
    { results := #[10], regs := #[4, 4, 4, 10], code := #[
      i .Move 2 0, i .Call 1 (k := 1), i .NewL 3, i .Push 3 0, i .Push 3 1, ret 3] }
    { inputs := 1, lent := #[false], results := #[4], regs := #[4, 0], code := #[i .Push 0 1, ret] }),
  ("none", two { regs := #[0], code := #[i .Call 0 (k := 1), ret] } { code := #[ret 255] }),
  -- Inputs come after all results, and at least one after `a`
  ("9 \"61\" 9", two
    { results := #[0, 3, 0], regs := #[0, 3, 0, 0], code := #[i .Int 3 (k := 9), i .Call 0 (k := 1), ret] }
    { inputs := 1, lent := #[false], results := #[0, 3, 0], regs := #[0, 0, 3, 0], code := #[
      i .Move 1 0, i .Move 3 0, i .Text 2 (k := 1), ret 1] }),
  ("bug Stop 0", two { regs := #[0, 0], code := #[i .Int 1 (k := 1), i .Call (k := 1), ret] }
    { inputs := 1, lent := #[false], regs := #[0], code := #[i .JumpLtIK 0 0 1 (k := 2), i .Stop, ret] }),
  -- Taking and lending
  ("2 [0 0]", two
    { results := #[0, 4], regs := #[0, 4, 4, 0], code := #[
      i .Push 1 3, i .Push 1 3, i .Take 2 1, i .Lend 1 2, i .Move 1 2, i .LenL 0 1, ret] }
    { code := #[ret] }),
  ("2", two
    { results := #[0], regs := #[4, 0, 4], code := #[i .Push 0 1, i .Push 0 1, i .Lend 2 0, i .Call 1 (k := 1), ret 1] }
    { inputs := 1, lent := #[true], results := #[0], regs := #[4, 0], code := #[i .LenL 1 0, ret 1] }),
  -- nil
  ("nil", one #[8] #[8] #[ret 0]),
  ("\"\"", one #[8] #[8, 3] #[i .Some 0 1, ret 0]),
  ("(0 (0 (0 (0 (..)))))", one #[9] #[9, 7] #[i .Some 0 1, ret 0]),
  ("\"61\"", one #[3] #[8, 3, 3] #[
    i .Text 1 (k := 1), i .Some 0 1, i .JumpNil 2 0 (k := 4), ret 2, i .Stop]),
  ("bug Stop 0", one #[3] #[8, 3, 3] #[i .Some 0 1, i .Nil 0, i .JumpNil 2 0 (k := 4), ret 2, i .Stop]),
  -- Records
  ("(7 \"c3a9f09f9880\")", one #[6] #[6, 0, 3] #[i .Int 1 (k := 7), i .Text 2 (k := 2), i .New 0 1, ret 0]),
  ("(0 \"\")", one #[6] #[6] #[ret 0]),
  ("\"\"", one #[3] #[6, 3] #[i .GetF 1 0 (k := 1), ret 1]),
  ("bug NoRecord", one #[] #[6, 0] #[i .SetF 0 1 (k := 0), ret]),
  ("(5 \"\")", one #[6] #[6, 0, 3, 6] #[
    i .New 0 1, i .Move 3 0, i .Int 1 (k := 5), i .SetF 3 1 (k := 0), ret 0]),
  -- Adding to a field, and taking away
  ("(12 \"\")", one #[6] #[6, 0, 3] #[i .Int 1 (k := 7), i .New 0 1, i .Int 1 (k := 5), i .AddF 0 1, ret 0]),
  ("(2 \"\")", one #[6] #[6, 0, 3] #[i .Int 1 (k := 7), i .New 0 1, i .Int 1 (k := 5), i .AddF 0 1 1, ret 0]),
  ("bug Overflow", one #[6] #[6, 0, 3] #[i .Int 1 (k := -2147483648), i .MulI 1 1 1, i .AddI 1 1 1, i .New 0 1, i .AddF 0 1, ret 0]),
  ("bug NoRecord", one #[] #[6, 0] #[i .AddF 0 1, ret]),
  ("refused", one #[] #[6, 0] #[i .AddF 0 1 2, ret]),
  ("refused", one #[] #[6, 3] #[i .AddF 0 1 (k := 1), ret]),
  ("refused", one #[] #[6, 0] #[i .AddF 0 1 (k := 2), ret]),
  ("refused", one #[] #[6, 0] #[i .AddF 0 1 (k := -1), ret]),
  ("refused", one #[] #[6, 1] #[i .AddF 0 1, ret]),
  ("refused", one #[] #[6, 0, 0] #[i .Lend 1 2, i .Take 2 1, i .AddF 0 1, ret]),
  ("false", one #[2] #[6, 0, 3, 6, 2] #[i .New 0 1, i .New 3 1, i .EqR 4 0 3, ret 4]),
  ("true", one #[2] #[6, 0, 3, 6, 2] #[i .New 0 1, i .Move 3 0, i .EqR 4 0 3, ret 4]),
  ("(1 (1 (1 (1 (..)))))", one #[7] #[7, 0, 7] #[
    i .Int 1 (k := 1), i .New 0 1, i .SetF 0 0 (k := 1), ret 0]),
  ("[(0 \"\") (0 \"\")]", one #[13] #[13, 6] #[i .Push 0 1, i .Push 0 1, ret 0]),
  -- Lists
  ("[10 20 30]", listed 4 0 #[ret 0]),
  ("30", listed 0 2 #[i .GetL 2 0 1, ret 2]),
  ("bug Range", listed 0 3 #[i .GetL 2 0 1, ret 2]),
  ("bug Range", listed 0 (-1) #[i .GetL 2 0 1, ret 2]),
  ("20", listed 0 1 #[i .TryL 2 0 1 (k := 9), ret 2, i .Stop]),
  ("bug Stop 0", listed 0 (-1) #[i .TryL 2 0 1 (k := 9), ret 2, i .Stop]),
  ("[10 1 30]", listed 4 1 #[i .SetL 0 1 1, ret 0]),
  ("bug Range", listed 4 3 #[i .SetL 0 1 1, ret 0]),
  ("[20 30]", listed 4 0 #[i .RemoveL 0 1, ret 0]),
  ("bug Range", listed 4 3 #[i .RemoveL 0 1, ret 0]),
  ("3", listed 0 0 #[i .LenL 2 0, ret 2]),
  ("[]", listed 4 0 #[i .NewL 0, ret 0]),
  ("[[10 20 30] [10 20 30 5]]", listed 10 5 #[
    i .Move 3 0, i .Push 3 1, i .Push 4 0, i .Push 4 3, ret 4]),
  ("[10 20 1 30]", listed 4 2 #[i .Int 2 (k := 1), i .Insert 0 1 2, ret]),
  ("[10 20 30 3]", listed 4 3 #[i .Insert 0 1 1, ret]),
  ("bug Range", listed 4 4 #[i .Insert 0 1 1, ret]),
  ("bug Range", listed 4 (-1) #[i .Insert 0 1 1, ret]),
  ("[10 20 30 10 20 30]", listed 4 0 #[i .Append 3 0, i .Append 0 3, ret]),
  ("60 3", one #[0, 0] #[0, 0, 4, 0] #[
    i .Int 1 (k := 10), i .Push 2 1, i .Int 1 (k := 20), i .Push 2 1, i .Int 1 (k := 30), i .Push 2 1,
    i .Int 1 (k := -1), i .Jump (k := 9), i .AddI 0 0 3, i .Each 3 2 1 (k := 8), ret]),
  -- a is c
  ("30", one #[0] #[0, 4, 0] #[
    i .Int 2 (k := 30), i .Push 1 2, i .Int 0 (k := -1), i .Jump (k := 5), ret, i .Each 0 1 0 (k := 4), i .Stop]),
  ("bug Overflow", listed 0 0 #[i .IntK 1 (k := 0), i .Each 2 0 1 (k := 7), ret 2]),
  ("(0 \"\")", one #[6] #[6, 13, 0] #[i .Push 1 0, i .GetL 0 1 2, ret]),
  -- Records in lists
  ("8 0xbff0000000000000", one #[0, 1] #[0, 1, 13, 17, 6, 16, 0, 3, 1] #[
    i .Int 6 (k := 7), i .New 4 6, i .Push 2 4, i .Int 6 (k := 1), i .New 4 6, i .Push 2 4, i .NoRow 4, i .Push 2 4,
    i .Num 8 (k := 0), i .New 5 8, i .Push 3 5, i .Num 8 (k := 1), i .New 5 8, i .Push 3 5, i .NoRow 5, i .Push 3 5,
    i .SumF 0 2 (k := 0), i .SumF 1 3 (k := 0), ret]),
  ("0x0000000000000000", one #[1] #[1, 17, 16, 1] #[i .Num 3 (k := 5), i .New 2 3, i .Push 1 2, i .SumF 0 1, ret]),
  ("bug Overflow", one #[0] #[0, 13, 6, 0, 3] #[
    i .IntK 3 (k := 0), i .New 2 3, i .Push 1 2, i .Push 1 2, i .IntK 3 (k := 1), i .New 2 3, i .Push 1 2, i .SumF 0 1, ret]),
  -- 0 and -0 are equal, and what isn't a number comes last.
  ("[2 3 4 5 1 0]", one #[4] #[4, 18, 1, 1] #[
    i .DivN 2 2 2, i .Push 1 2, i .Num 2 (k := 3), i .Push 1 2, i .Num 2 (k := 1), i .Push 1 2, i .Num 2 (k := 2), i .Push 1 2,
    i .Num 2 (k := 5), i .Push 1 2, i .Num 2 (k := 0), i .Push 1 2, i .SortL 0 1, ret]),
  ("[1 2 0 3]", one #[4] #[4, 4, 0] #[
    i .IntK 2 (k := 0), i .Push 1 2, i .IntK 2 (k := 1), i .Push 1 2, i .Int 2 (k := -1), i .Push 1 2, i .IntK 2 (k := 0),
    i .Push 1 2, i .SortL 0 1, ret]),
  ("[1 0 3 2]", one #[4] #[4, 15, 3] #[
    i .Text 2 (k := 5), i .Push 1 2, i .Text 2, i .Push 1 2, i .Text 2 (k := 2), i .Push 1 2, i .Text 2 (k := 7), i .Push 1 2,
    i .SortL 0 1, ret]),
  ("[]", one #[4] #[4, 15] #[i .SortL 0 1, ret]),
  ("5", one #[0] #[0, 13, 6, 0, 3, 0] #[i .Int 3 (k := 5), i .New 2 3, i .Push 1 2, i .GetLF 0 1 5 (k := 0), ret]),
  ("\"\"", one #[3] #[3, 13, 6, 0] #[i .Push 1 2, i .GetLF 0 1 3 (k := 1), ret]),
  ("bug Range", one #[3] #[3, 13, 6, 0] #[i .GetLF 0 1 3 (k := 1), ret]),
  -- Maps
  ("{\"61\":1 \"\":2}", mapped 5 0 #[ret 0]),
  ("{\"61\":9 \"\":2}", mapped 5 9 #[i .SetM 0 1 2, ret 0]),
  ("{\"\":2 \"61\":9}", mapped 5 9 #[i .RemoveM 0 1, i .RemoveM 0 1, i .SetM 0 1 2, ret 0]),
  ("2", mapped 0 0 #[i .TryM 2 0 3 (k := 8), ret 2, i .Stop]),
  ("bug Stop 0", mapped 0 0 #[i .RemoveM 0 3, i .TryM 2 0 3 (k := 9), ret 2, i .Stop]),
  ("\"61\"", mapped 3 0 #[i .KeyM 3 0 2, ret 3]),
  ("bug Range", mapped 3 2 #[i .KeyM 3 0 2, ret 3]),
  ("2", mapped 0 0 #[i .LenM 2 0, ret 2]),
  ("{}", mapped 5 0 #[i .NewM 0, ret 0]),
  ("{0:[]}", one #[11] #[11, 0, 4] #[i .SetM 0 1 2, ret 0]),
  ("{false:0x0000000000000000}", one #[12] #[12, 2, 1] #[i .SetM 0 1 2, ret 0]),
  -- Text
  ("\"61c3a9f09f9880\"", one #[3] #[3, 3] #[i .Text 0 (k := 1), i .Text 1 (k := 2), i .Join 0 0 1, ret 0]),
  ("2", one #[0] #[0, 3] #[i .Text 1 (k := 2), i .LenT 0 1, ret 0]),
  ("\"2d3132\"", one #[3] #[3, 0] #[i .Int 1 (k := -12), i .IntT 0 1, ret 0]),
  (quoted "7.5", written 7),
  (quoted "0.1", written 8),
  (quoted "-2.5", written 1),
  (quoted "0", written 2),
  (quoted "-0", written 5),
  (quoted "1125899906842624.3", written 9), -- As close as .2, which has as few digits
  (quoted "1000000000000000000000", written 10),
  (quoted "0.0000005", written 11),
  (quoted "123.456", written 12),
  (quoted "100000000000000000000000", written 13),
  (quoted "4.35", written 14),
  (quoted "9223372036854776000", written 4),
  (quoted "NaN", one #[3] #[3, 1] #[i .DivN 1 1 1, i .NumT 0 1, ret]),
  (quoted "-inf", one #[3] #[3, 1, 1] #[i .Num 1 (k := 1), i .DivN 1 1 2, i .NumT 0 1, ret]),
  ("-1", about 0 5 7 #[i .FindT 0 1 2]),
  ("0", about 0 5 0 #[i .FindT 0 1 2]),
  ("0", about 0 0 0 #[i .FindT 0 1 2]),
  ("4", about 0 3 4 #[i .Int 3 (k := 2), i .LenT 4 1, i .CutT 1 1 3, i .FindT 0 1 2, i .AddIK 0 0 (k := 2)]),
  (quoted "é😀", about 3 3 0 #[i .Int 3 (k := 2), i .Int 4 (k := 4), i .CutT 0 1 3]),
  (quoted "", about 3 1 0 #[i .Int 3 (k := 1), i .Int 4 (k := 1), i .CutT 0 1 3]),
  ("bug Range", about 3 1 0 #[i .Int 3 (k := 1), i .CutT 0 1 3]),
  ("bug Range", about 3 1 0 #[i .Int 4 (k := 2), i .CutT 0 1 3]),
  ("bug Range", about 3 1 0 #[i .Int 3 (k := -1), i .CutT 0 1 3]),
  ("[\"61\" \"c3a9f09f9880\" \"\" \"62\"]", about 15 3 4 #[i .SplitT 0 1 2]),
  ("[\"\" \"61\"]", about 15 5 6 #[i .SplitT 0 1 2]),
  ("[\"\"]", about 15 0 1 #[i .SplitT 0 1 2]),
  ("[\"\" \"\"]", about 15 1 1 #[i .SplitT 0 1 2]),
  ("[\"c3a9\" \"f09f9880\"]", about 15 2 0 #[i .SplitT 0 1 2]),
  ("[]", about 15 0 0 #[i .SplitT 0 1 2]),
  (quoted "a", about 3 0 0 #[i .Int 3 (k := 97), i .CharT 0 3]),
  (quoted "न", about 3 0 0 #[i .Int 3 (k := 2344), i .CharT 0 3]),
  (quoted "😀", about 3 0 0 #[i .Int 3 (k := 128512), i .CharT 0 3]),
  ("\"00\"", about 3 0 0 #[i .CharT 0 3]),
  ("\"ed9fbf\"", about 3 0 0 #[i .Int 3 (k := 0xD7FF), i .CharT 0 3]),
  ("bug Range", about 3 0 0 #[i .Int 3 (k := 0xD800), i .CharT 0 3]),
  ("bug Range", about 3 0 0 #[i .Int 3 (k := 0xDFFF), i .CharT 0 3]),
  ("\"ee8080\"", about 3 0 0 #[i .Int 3 (k := 0xE000), i .CharT 0 3]),
  ("\"f48fbfbf\"", about 3 0 0 #[i .Int 3 (k := 0x10FFFF), i .CharT 0 3]),
  ("bug Range", about 3 0 0 #[i .Int 3 (k := 0x110000), i .CharT 0 3]),
  ("bug Range", about 3 0 0 #[i .Int 3 (k := -1), i .CharT 0 3]),
  ("bug Range", about 3 0 0 #[i .IntK 3 (k := 0), i .CharT 0 3]),
  ("[97 44 233 128512 44 44 98]", about 4 3 0 #[i .CodesT 0 1]),
  ("[]", about 4 0 0 #[i .CodesT 0 1]),
  ("0x0000000000000000", said "0"),
  ("0x8000000000000000", said "-0"),
  ("0x4029000000000000", said "12.50"),
  ("0x401c000000000000", said "+7"),
  ("0x3fe0000000000000", said ".5"),
  ("0x4014000000000000", said "5."),
  ("0xc092c00000000000", said "-12e2"),
  ("0x4072c00000000000", said "3E+2"),
  ("0x4004000000000000", said "25e-1"),
  ("0x3fb999999999999a", said "0.1"),
  ("0x4340000000000000", said "9007199254740993"), -- As close as the next one, which is odd
  ("0x4340000000000001", said "9007199254740993.0000000000000000000000001"),
  ("0x4340000000000002", said "9007199254740995"),
  ("0x7fefffffffffffff", said "1.7976931348623158e308"),
  ("0x7ff0000000000000", said "1.7976931348623159e308"),
  ("0xfff0000000000000", said "-1e999999999999999999999"),
  ("0x0000000000000000", said "1e-999999999999999999999"),
  ("0x0000000000000000", said "0e999999999999999999999"),
  ("0x0000000000000000", said "2.4703282292062327e-324"),
  ("0x0000000000000001", said "2.4703282292062328e-324"),
  ("0x000fffffffffffff", said "2.2250738585072011e-308"),
  ("0x0010000000000000", said "2.2250738585072012e-308")] ++
  #["", " ", "-", "+", ".", "e5", "1e", "1e+", "1 ", " 1", "1,5", "--1", "1.2.3", "1e2.5", "0x10", "१", "inf", "-INF",
    "Infinity", "nan", "NaN", "1_000", "1f"].map (("nan", said ·)) ++ #[
  (quoted "a,,", one #[3] #[3, 15, 3] #[
    i .Text 0 (k := 1), i .Push 1 0, i .Text 2 (k := 4), i .Push 1 2, i .JoinL 0 1 2, ret]),
  (quoted "", one #[3] #[3, 15, 3] #[i .Text 2 (k := 4), i .JoinL 0 1 2, ret]),
  -- Steps for long texts and lists: 9,983 steps after the loop that makes 131,072 bytes, which is 256 for each `FindT`
  ("bug Time", long 17 0 #[i .Text 2 (k := 4), i .FindT 0 1 2, i .Back (k := 6)]),
  ("256", long 17 0 #[i .Int 3, i .Int 4 (k := 9727), i .FindT 0 1 2, i .Loop 3 4 (k := 8), i .Int 0 (k := 256), ret]),
  ("bug Time", long 17 0 #[i .Int 3, i .Int 4 (k := 9728), i .Loop 3 4 (k := 7), i .FindT 0 1 2, ret]),
  ("0", long 17 0 #[i .Int 3, i .Int 4 (k := 9727), i .Loop 3 4 (k := 7), i .FindT 0 1 2, ret]),
  -- 64 items use a step, and the shorter text counts for `LtT`
  ("0", one #[0] #[0, 4, 0, 0] #[
    i .Int 3 (k := 63), i .Push 1 0, i .Loop 2 3 (k := 1), i .Int 2, i .Int 3 (k := 9937), i .Loop 2 3 (k := 5),
    i .RemoveL 1 0, ret]),
  ("bug Time", one #[0] #[0, 4, 0, 0] #[
    i .Int 3 (k := 64), i .Push 1 0, i .Loop 2 3 (k := 1), i .Int 2, i .Int 3 (k := 9936), i .Loop 2 3 (k := 5),
    i .RemoveL 1 0, ret]),
  ("0", long 17 2 #[i .Int 3, i .Int 4 (k := 9983), i .Loop 3 4 (k := 7), i .LtT 5 1 2, ret]),

  -- Bytes that are refused
  ("none", good.bytes),
  ("refused", .empty),
  ("refused", good.bytes.push 0),
  ("refused", good.bytes.extract 0 (good.bytes.size - 1)),
  ("refused", "drip".toUTF8 ++ good.bytes.extract 4 good.bytes.size),
  ("refused", good.bytes.set! 4 1),
  -- A type with something in what its case doesn't use, and a length without its items
  ("refused", good.bytes.set! 13 1),
  ("refused", good.bytes.set! 11 255),
  -- Text that isn't UTF-8: half a character, half of a pair, and one that is longer than it has to be
  ("none", encoded #[0xC3, 0xA9]),
  ("refused", encoded #[0xC3, 0x20]),
  ("refused", encoded #[0xED, 0xA0, 0x80]),
  ("refused", encoded #[0xC0, 0x80]),
  -- Shapes
  ("none", shaped #[]),
  ("refused", shaped #[.list 0]),
  ("refused", shaped #[.int, .map 0 1]),
  ("refused", shaped #[.num, .map 0 0]),
  ("refused", shaped #[.int, .opt 0]),
  ("refused", shaped #[.text, .opt 0, .opt 1]),
  ("refused", shaped #[.record 0]),
  ("none", shaped #[.record 0] #[#[0]]),
  ("refused", shaped #[.int] #[#[1]]),
  ("none", shaped #[] (.replicate 257 #[])),
  ("none", shaped #[.int] #[.replicate 256 0]),
  ("refused", shaped #[.int] #[.replicate 257 0]),
  -- Functions
  ("refused", base.bytes),
  ("refused", { base with funcs := #[{ inputs := 1, lent := #[false], regs := #[0], code := #[ret] }] }.bytes),
  ("refused", { base with funcs := #[{ inputs := 1, lent := #[false], code := #[ret] }] }.bytes),
  ("refused", one #[] #[] #[]),
  ("refused", one #[] #[0] #[i .Int 0]),
  ("refused", one #[] #[0, 0] #[ret, i .Loop 0 1]),
  ("refused", one #[] #[99] #[ret]),
  ("refused", one #[99] #[] #[i .Stop]),
  ("none", one #[] (.replicate 256 0) #[i .Int 255, ret]),
  ("none", bare #[] (.replicate 4096 0) #[i .Int 0, wide .MoveW 4095 0, ret]),
  ("refused", bare #[] (.replicate 4097 0) #[ret]),
  ("42", farCall),
  ("(7 \"61\")", bare #[6] (#[6, 0, 3] ++ .replicate 253 0 ++ #[0, 3]) #[
    i .Int 1 (k := 7), i .Text 2 (k := 1), wide .MoveW 256 1, wide .MoveW 257 2, i .New 0 0 1, ret]),
  ("refused", bare #[] (.replicate 257 0) #[i .Call 1 1, ret]),
  ("refused", bare #[] (.replicate 257 0) #[i .Int 0, wide .MoveW 257 0, ret]),
  ("refused", bare #[] (#[0] ++ .replicate 256 4) #[i .Int 0, wide .MoveW 256 0, ret]),
  ("refused", bare #[] (.replicate 257 4) #[i .NewL 0, wide .LendW 256 0, wide .TakeW 1 256, ret]),
  ("[] [7]", bare #[4, 4] (#[4, 4, 0] ++ .replicate 254 4) #[
    i .NewL 1, wide .TakeW 256 1, wide .LendW 1 256, wide .MoveW 0 1, wide .TakeW 1 256,
    i .Int 2 (k := 7), i .Push 1 2, ret]),
  (quoted "a", bare #[3] (#[3] ++ .replicate 256 0) #[
    i .Text 0 (k := 1), i .Int 255, i .Int 1 (k := 1), wide .MoveW 256 1, i .CutT 0 0 255, ret]),
  ("0", one #[0] #[0] #[ret]),
  ("none", one #[] #[0] #[ret 255]),
  ("refused", one #[0] #[2] #[ret 0]),
  -- Instructions
  ("refused", one #[] #[1] #[i .Int 0, ret]),
  ("refused", one #[] #[0] #[i .Int 1, ret]),
  ("refused", one #[] #[2] #[i .Bool 0 (k := 2), ret]),
  ("refused", one #[] #[0] #[i .IntK 0 (k := 2), ret]),
  ("refused", one #[] #[0] #[i .IntK 0 (k := -1), ret]),
  ("refused", one #[] #[0] #[i .RemIK 0 0 (k := 0), ret]),
  ("refused", one #[] #[0, 1] #[i .Move 0 1, ret]),
  ("refused", one #[] #[2, 2, 2] #[i .LtI 0 1 2, ret]),
  -- Two entries that are equal are one type, but a list of the first isn't a list of the second
  ("0", { types := #[.int, .int], funcs := #[
    { results := #[0], regs := #[0, 1], code := #[i .Int 1, i .Move 0 1, ret 0] }] : Module }.bytes),
  ("refused", { types := #[.int, .int, .list 0, .list 1], funcs := #[
    { regs := #[2, 3], code := #[i .NewL 1, i .Move 0 1, ret] }] : Module }.bytes),
  ("refused", one #[] #[2, 0, 2] #[i .EqI 0 1 2, ret]),
  ("refused", one #[] #[2, 6, 7] #[i .EqR 0 1 2, ret]),
  ("refused", one #[] #[] #[i .Jump (k := 0), ret]),
  ("refused", one #[] #[] #[i .Jump (k := 2), ret]),
  ("refused", one #[] #[] #[i .Back (k := 1), ret]),
  ("refused", one #[] #[] #[i .Back (k := -1)]),
  ("refused", one #[] #[] #[i .Call (k := 1), ret]),
  ("refused", one #[] #[0] #[i .Call 1 (k := 0), ret]),
  ("refused", two { regs := #[0], code := #[i .Call 0 0 (k := 1), ret] }
    { inputs := 2, lent := #[false, false], regs := #[0, 0], code := #[ret] }),
  ("refused", one #[] #[6, 0, 0] #[i .New 0 1, ret]),
  ("refused", one #[] #[6, 0] #[i .GetF 1 0 (k := 2), ret]),
  ("refused", one #[] #[6, 0] #[i .GetLF 1 0 1, ret]),
  ("refused", one #[] #[13, 3, 0] #[i .SumF 1 0 (k := 1), ret]),
  ("refused", one #[] #[4, 13] #[i .SortL 0 1, ret]),
  ("refused", one #[] #[18, 4] #[i .SortL 0 1, ret]),
  ("refused", one #[] #[0, 3, 0] #[i .CutT 1 1 2, ret]),
  ("refused", one #[] #[0, 3] #[i .CharT 0 1, ret]),
  ("refused", one #[] #[15, 3] #[i .CodesT 0 1, ret]),
  ("refused", one #[] #[0, 3] #[i .ReadN 0 1, ret]),
  ("refused", one #[] #[1, 0] #[i .ReadN 0 1, ret]),
  ("refused", one #[] #[4, 10] #[i .Append 0 1, ret]),
  -- The clock is at 0 here, and each random number is the least one.
  ("0", one #[0] #[0] #[i .Now 0, ret]),
  ("-3", one #[0] #[0, 0, 0] #[i .Int 1 (k := -3), i .Int 2 (k := 5), i .Now 0 1 2 (k := 1), ret]),
  ("5", one #[0] #[0, 0, 0] #[i .Int 1 (k := 5), i .Int 2 (k := -3), i .Now 0 1 2 (k := 1), ret]),
  ("0x0000000000000000", one #[1] #[1] #[i .Now 0 (k := 2), ret]),
  ("refused", one #[] #[1] #[i .Now 0, ret]),
  ("refused", one #[] #[0] #[i .Now 0 (k := 2), ret]),
  ("refused", one #[] #[0, 0, 1] #[i .Now 0 1 2 (k := 1), ret]),
  ("refused", one #[] #[0] #[i .Now 0 (k := 3), ret]),
  ("refused", one #[] #[0] #[i .Now 0 (k := -1), ret]),
  -- Shapes of functions
  ("none", input #[true] #[4] #[ret]),
  ("none", input #[true] #[14] #[ret]),
  ("refused", input #[true] #[8] #[ret]),
  ("refused", input #[true] #[0] #[ret]),
  ("refused", { good with funcs := good.funcs.push { inputs := 1, regs := #[0], code := #[ret] } }.bytes),
  ("refused", { good with funcs := good.funcs.push { lent := #[false], regs := #[0], code := #[ret] } }.bytes),
  ("0 0 0 0 0 0 0 0", one (.replicate 8 0) (.replicate 8 0) #[ret]),
  ("refused", one (.replicate 9 0) (.replicate 9 0) #[ret]),
  -- States: what isn't set can't be read
  ("none", follow #[i .NewL 0, i .Lend 1 0, i .LenL 3 1, i .LenL 3 0]),
  ("refused", follow #[i .LenL 3 0]),
  ("refused", follow #[i .NewL 0, i .Take 1 0, i .LenL 3 0]),
  ("refused", follow #[i .NewL 0, i .Take 0 0]),
  ("refused", bare #[0] #[0] #[ret]),
  -- What nothing leads to is only checked for its types
  ("none", bare #[] #[4, 0] #[ret, i .LenL 1 0, ret]),
  ("refused", bare #[] #[4, 0] #[ret, i .LenL 0 1, ret]),
  -- Only the owner changes, takes and gives away
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Int 3, i .Push 1 3]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Take 6 1]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Int 3, i .Push 0 3, i .LenL 3 1]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .NewL 0, i .LenL 3 1]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Take 6 0, i .LenL 3 1]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Lend 6 1, i .Int 3, i .Push 0 3, i .LenL 3 6]),
  ("refused", follow #[i .NewL 0, i .Lend 0 0]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Lend 0 1]),
  ("refused", follow #[i .Int 3, i .Lend 3 3]),
  ("refused", follow #[i .NewL 0, i .Append 0 0]),
  ("refused", follow #[i .NewL 0, i .Lend 1 0, i .Append 0 1]),
  ("none", follow #[i .NewL 0, i .NewL 1, i .Lend 6 1, i .Append 0 6]),
  -- A call and what is lent
  ("none", follow #[i .NewL 0, i .Lend 1 0, i .NewL 6, i .Lend 1 0, i .LenL 3 1]),
  ("refused", follow #[i .Call 0 (k := 1)]),
  ("none", { base with funcs := #[
    { regs := #[4, 0, 4, 4], code := #[i .NewL 0, i .Lend 2 0, i .Lend 3 0, i .Call 1 (k := 1), i .LenL 1 0, ret] },
    { inputs := 2, lent := #[true, true], regs := #[4, 4], code := #[ret] }] }.bytes),
  ("refused", { base with funcs := #[
    { regs := #[4, 0, 4, 4], code := #[i .NewL 0, i .Lend 2 0, i .Lend 3 0, i .Call 1 (k := 1), ret] },
    { inputs := 2, lent := #[true, false], regs := #[4, 4], code := #[ret] }] }.bytes),
  -- One input is lent from another one of the same call
  ("refused", { base with funcs := #[
    { regs := #[4, 0, 4, 4], code := #[i .NewL 3, i .Lend 2 3, i .Call 1 (k := 1), ret] },
    { inputs := 2, lent := #[true, true], regs := #[4, 4], code := #[ret] }] }.bytes),
  -- What was lent from a register of the call, and what is after the results
  ("refused", { base with funcs := #[
    { regs := #[4, 0, 4], code := #[i .NewL 2, i .Lend 0 2, i .Call 1 (k := 1), i .LenL 1 0, ret] },
    { inputs := 1, lent := #[false], regs := #[4], code := #[ret] }] }.bytes),
  ("refused", { base with funcs := #[
    { regs := #[0, 4], code := #[i .NewL 1, i .Call 0 (k := 1), i .LenL 0 1, ret] },
    { code := #[ret] }] }.bytes),
  -- Ways that meet, and loops
  ("refused", follow #[i .Bool 4, i .JumpIf 4 (k := 3), i .NewL 0, i .LenL 3 0]),
  ("none", follow #[i .Bool 4, i .NewL 0, i .JumpIf 4 (k := 4), i .NewL 0, i .LenL 3 0]),
  ("refused", follow #[i .Bool 4, i .NewL 0, i .NewL 1, i .JumpIf 4 (k := 5), i .Lend 1 0, i .LenL 3 1]),
  ("refused", follow #[i .Bool 4, i .NewL 0, i .JumpIf 4 (k := 5), i .Take 1 0, i .Back (k := 2)]),
  ("refused", follow #[i .NewL 0, i .NewL 2, i .Int 3, i .TryL 0 2 3 (k := 4), i .TryL 1 2 3 (k := 5), i .LenL 3 1]),
  ("none", follow #[i .NewL 2, i .Int 3, i .TryL 0 2 3 (k := 4), i .LenL 3 0]),
  ("refused", follow #[i .NewL 2, i .Int 3, i .Each 0 2 3 (k := 2), i .LenL 3 0]),
  -- An input can't be changed or given back when it is lent
  ("none", input #[false] #[4] (results := #[4]) #[ret]),
  ("refused", input #[true] #[4] (results := #[4]) #[ret]),
  ("refused", input #[true] #[14] (results := #[14]) #[ret]),
  ("none", input #[false] #[4, 0] #[i .Int 1, i .Push 0 1, ret]),
  ("refused", input #[true] #[4, 0] #[i .Int 1, i .Push 0 1, ret]),
  ("none", input #[true] #[4, 4] (results := #[4]) #[i .Move 1 0, ret 1]),
  ("refused", input #[true] #[4, 4] (results := #[4]) #[i .Lend 1 0, ret 1]),
  -- An owned and a lent input meet
  ("refused", input #[true, false] #[4, 2, 4, 0] #[
    i .JumpIf 1 (k := 3), i .Lend 2 0, i .Jump (k := 4), i .Move 2 0, i .LenL 3 2, ret]),
  ("refused", input #[true] #[5, 3] #[i .Text 1, i .RemoveM 0 1, ret]),
  -- Function values: with nothing taken along, with something, and one that is there but isn't a function
  ("42", calls #[i .NewF 1, i .Int 2 (k := 41), i .CallF 0, ret]),
  ("8", calls #[i .Int 3 (k := 5), i .NewL 4, i .Push 4 3, i .NewF 1 3 (k := 1), i .Int 2 (k := 2), i .CallF 0, ret]),
  ("bug NoRecord", calls #[i .NoRow 1, i .Int 2, i .CallF 0, ret]),
  -- It keeps the list as it was.
  ("#1(5 [5]) [5 5]", calls (results := #[19, 4]) (change := fun m =>
      { m with funcs := m.funcs.modify 0 ({ · with regs := #[19, 4, 0, 0, 4] }) }) #[
    i .Int 3 (k := 5), i .NewL 4, i .Push 4 3, i .NewF 0 3 (k := 1), i .Push 4 3, i .Move 1 4, ret]),
  -- In a list
  ("[# #0 #1(5 [])]", calls (results := #[20]) #[i .NewL 5, i .NoRow 1, i .Push 5 1, i .NewF 1, i .Push 5 1,
    i .Int 3 (k := 5), i .NewL 4, i .NewF 1 3 (k := 1), i .Push 5 1, ret 5]),
  -- What isn't set, or isn't such a function
  ("refused", calls #[i .NewF 1, i .CallF 0, ret]),
  ("refused", calls #[i .Int 2, i .CallF 0, ret]),
  ("refused", calls #[i .NewF 1 3 (k := 1), i .Int 2, i .CallF 0, ret]),
  ("refused", calls #[i .NewF 1 (k := 2), i .Int 2, i .CallF 0, ret]),
  ("refused", calls #[i .NewF 1 (k := -1), i .Int 2, i .CallF 0, ret]),
  ("refused", calls #[i .NewF 2, ret 2]),
  ("refused", calls #[i .NewF 1, i .Int 2, i .CallF 0 (k := 1), ret]),
  ("refused", calls #[i .NewF 1, i .Int 2, i .CallF 0 (k := -1), ret]),
  ("refused", calls #[i .NewF 1, i .Int 2, i .Int 3, i .CallF 1, ret 1]),
  -- Its input and all after it are gone.
  ("refused", calls #[i .NewF 1, i .Int 2, i .CallF 0, ret 2]),
  ("refused", calls #[i .NewF 1, i .Int 2, i .Int 3, i .CallF 0, ret 3]),
  -- Such a function that calls itself
  ("bug Depth", { base with
    types := types.push (.func 0)
    values := #[{ name := "again", inputs := #[19], lent := #[false], cases := #[{ func := 1 }] }]
    funcs := #[
      { regs := #[0, 19, 19], code := #[i .NewF 1, i .NewF 2, i .CallF 0, ret] },
      { inputs := 1, lent := #[false], regs := #[19, 0, 19, 19], code := #[i .Move 2 0, i .Move 3 0, i .CallF 1, ret] }] }.bytes),
  -- The table of a type of functions
  ("0", otherType id),
  ("0", otherType ({ · with cases := #[] })),
  ("refused", otherType ({ · with cases := #[{ func := 0 }] })),
  ("refused", otherType ({ · with cases := #[{ func := 2 }] })),
  ("refused", otherType ({ · with cases := #[{ func := 3 }] })),
  ("refused", otherType ({ · with cases := #[{ func := 1, takes := some 3 }] })),
  ("refused", otherType ({ · with cases := #[{ func := 2, takes := some 4 }] })),
  ("refused", otherType ({ · with cases := #[{ func := 2, takes := some 0 }] })),
  ("refused", otherType ({ · with inputs := #[4] })),
  ("refused", otherType ({ · with inputs := #[21] })),
  ("refused", otherType ({ · with results := #[3] })),
  ("refused", otherType ({ · with results := #[] })),
  ("refused", otherType ({ · with lent := #[true] })),
  ("refused", otherType ({ · with lent := #[] })),
  ("refused", calls #[i .Int 0, ret] (change := fun m => { m with types := m.types.push (.func 1) })),
  -- Two types with one name: the interpreter would take one for the other.
  ("refused", calls #[i .Int 0, ret] (change := fun m => { m with values := m.values ++ m.values })),
  ("0", calls #[i .Int 0, ret] (change := fun m => { m with values := m.values ++ m.values.map ({ · with name := "other" }) })),
  ("0", calls #[i .Int 0, ret] (change := fun m => { m with values := m.values ++ m.values.map ({ · with cases := #[] }) })),
  -- What a function value only reads, a function of its type may not change.
  ("1", lending #[true]),
  ("refused", lending #[false])]

/-! ## Tasks and states

`drip-model` doesn't run these: `asks` says that the check takes them. -/

/-- Registers: two numbers, two Bools, an account and a number, which is where `Open` wants its key -/
def app : Module := {
  types := #[.int, .bool, .scope 1, .list 0]
  scopes := #[{ name := "Account", parent := 0, key := #[0] }]
  states := #[{ scope := 0, name := "count", first := 1 }, { scope := 1, name := "likes", first := 2 }]
  effects := #[{ name := "get", inputs := #[0], results := #[0] }]
  starts := #[{ name := "page", func := 3 }]
  groups := #[#[4, 4]]
  funcs := #[
    { regs := #[0, 0, 1, 1, 2, 0], pauses := true, sets := true, code := #[i .Quit] },
    { results := #[0], regs := #[0], code := #[i .Int 0, ret] },
    { inputs := 1, lent := #[false], results := #[0], regs := #[2, 0], code := #[i .Int 1, ret 1] },
    { results := #[0], regs := #[0], pauses := true, code := #[i .Int 0, ret] },
    { results := #[1], regs := #[1], code := #[i .Bool 0, ret] }] }

/-- Function 0 does this, and then ends. -/
def does (code : Array Ins) (pauses := true) (sets := true) : ByteArray :=
  { app with funcs := app.funcs.modify 0 fun f => { f with pauses, sets, code := code.push ret } }.bytes

/-- The same in a function that may not pause and sets nothing, with an effect and a start that can be told this. Both take the number
in register 1 and then the list in register 2, and what a start of a card gets comes after its scope. -/
def telling (code : Array Ins) (tells : Array Tell) (change : Module → Module := id) : ByteArray :=
  let first := { app.funcs[0]! with pauses := false, sets := false, regs := #[0, 0, 3, 3, 0], code := code.push ret }
  let card : Func := { inputs := 3, lent := #[false, false, true], regs := #[2, 0, 3], inside := true, code := #[ret] }
  (change { app with
    effects := app.effects.push { name := "show", tells := true }
    starts := #[{ name := "page", func := 3 }, { name := "card", func := 5 }, { name := "each", func := 6, after := true }]
    funcs := app.funcs.setIfInBounds 0 first ++ #[card, { code := #[ret] }]
    texts := #["a"]
    types := app.types.push Ty.text
    tells := tells }).bytes

/-- An input that is a number, and one that is a list. Both lie in registers. -/
def told (first : UInt16 := 1) : Array Input := #[{ number := first, type := 0 }, { number := first + 1, type := 3 }]

/-- Sets the row for both. -/
def rowOf : Array Ins := #[i .Int 1, i .NewL 2]

/-- One input that is the same each time, of this type -/
def alike (type : UInt16) (what : Given) : ByteArray :=
  telling #[i .Tell 0] #[{ to := .effect 1, inputs := #[{ type := type, given := some what }] }]

/-- A source of the app: when, old and loading come after the states of `app`, and the start of its fetch is the last one. -/
def fetchingModule (change : Source → Source := id) (more : Module → Module := id) : ByteArray :=
  let bools (n : Nat) : Func := { results := .replicate n 1, regs := .replicate n 1, code := #[i .Stop] }
  let time : Func := { results := #[1, 0], regs := #[1, 0], code := #[i .Stop] }
  (more { app with
    funcs := app.funcs ++ #[time, bools 1, { inputs := 1, lent := #[false], regs := #[2], inside := true, code := #[ret] },
      { inputs := 1, lent := #[false], regs := #[2], code := #[ret] }]
    states := app.states.append #[{ name := "updated", first := 5 }, { name := "old", first := 6 }, { name := "loading", first := 6 }]
    starts := app.starts.append #[{ name := "fetch", func := 4 }, { name := "changed", func := 0 },
      { name := "inside", func := 7 }, { name := "takes", func := 8 }]
    sources := #[change { fetch := 1, value := 0, updated := 2, old := 3, loading := 4, fresh := 1, changed := #[2] }] }).bytes

def fetching (change : Source → Source := id) : ByteArray := fetchingModule change

/-- `Card { id: int, note: text?, stars: int?, mood: Mood }` with `enum Mood { calm, loud(why: text, at: int) }`, a list of
`int?` and an `error`. Function 1 gives the default of `stars`. -/
def saving (change : Module → Module := id) : ByteArray :=
  let m : Module := {
    types := #[.int, .text, .bool, .opt 1, .record 0, .record 1, .list 5]
    records := #[{ fields := #[0, 3, 2, 0, 0, 0, 1] }, { fields := #[2, 0] }]
    states := #[{ name := "card", saved := some 5, «private» := true, first := 0 }]
    shapes := #[
      { slots := #[0], is := .plain "int" }, { slots := #[1], is := .plain "text" },
      { slots := #[3], is := .maybe 1 }, { slots := #[2, 0], is := .maybe 0 },
      { slots := #[0, 0, 1], is := .enum "Mood" false #[
        { name := "calm" }, { name := "loud", values := #[{ shape := 1, slots := #[2] }, { shape := 0, slots := #[1] }] }] },
      { slots := #[4], is := .record "Card" #[
        { name := "id", shape := 0 }, { name := "note", shape := 2 }, { name := "stars", shape := 3, default := some 1 },
        { name := "mood", shape := 4 }] },
      { slots := #[6], is := .list 3 },
      { slots := #[0, 3, 0], is := .enum "Problem" true #[{ name := "late", values := #[{ shape := 0, slots := #[2] }] }] }]
    funcs := #[
      { results := #[4], regs := #[4], code := #[i .NoRow, i .GetS 0, ret] },
      { results := #[2, 0], regs := #[2, 0], code := #[i .Bool 0, i .Int 1, ret] }] }
  (change m).bytes

/-- The same with another shape at this place, and no state that needs the old one -/
def shapedAs (k : Nat) (shape : Shape) : ByteArray :=
  saving fun m => { m with states := #[{ name := "card", first := 0 }], shapes := m.shapes.setIfInBounds k shape }

/-- The same with a kind of scope, a state that isn't saved, and these names from before -/
def named (was : Array (Of × String)) : ByteArray :=
  saving fun m => { m with
    scopes := #[{ name := "Account" }], states := m.states.push { name := "count", first := 0 }
    was := was.map fun (of, name) => { of, name } }

/-- The same with a card that was an `int?`, and what makes one from it -/
def turned (change : Module → Module := id) (of : Of := .state 0) (turn : Turn := { shape := 3, func := 2 }) : ByteArray :=
  saving fun m => change { m with
    scopes := #[{ name := "Account" }]
    was := #[{ of, name := "a", turn := some turn }]
    funcs := m.funcs.push { inputs := 2, lent := #[false, false], results := #[4], regs := #[2, 0, 4], code := #[i .NoRow 2, i .Ret 2] } }

def asking : List (String × ByteArray) := [
  -- What is saved
  ("asks", saving),
  ("asks", saving fun m => { m with states := m.states.modify 0 ({ · with place := 2 }) }),
  ("refused", saving fun m => { m with states := m.states.modify 0 ({ · with place := 3 }) }),
  ("asks", saving fun m => { m with was := #[{ of := .state 0, name := "ticket" }] }),
  ("asks", named #[(.scope 1, "a"), (.scope 1, "b"), (.state 0, "a")]),
  ("refused", named #[(.state 0, "a"), (.state 0, "a")]),
  ("refused", named #[(.scope 1, "a"), (.scope 1, "a")]),
  ("refused", named #[(.scope 1, "Account")]),
  ("refused", named #[(.state 0, "card")]),
  ("refused", named #[(.state 0, "count")]),
  ("refused", named #[(.state 1, "a")]),
  ("refused", named #[(.state 2, "a")]),
  ("refused", named #[(.scope 0, "a")]),
  ("refused", named #[(.scope 2, "a")]),
  ("refused", named #[(.scope 65536, "a")]),
  -- A value of another type under the old name
  ("asks", turned),
  ("refused", turned (of := .scope 1)),
  ("refused", turned (turn := { shape := 9, func := 2 })),
  ("refused", turned (turn := { shape := 3, func := 3 })),
  ("refused", turned (turn := { shape := 1, func := 2 })),
  ("refused", turned (turn := { shape := 3, func := 1 })),
  ("refused", turned fun m => { m with funcs := m.funcs.modify 2 ({ · with sets := true }) }),
  ("refused", turned fun m => { m with funcs := m.funcs.modify 2 ({ · with pauses := true }) }),
  ("refused", turned fun m => { m with funcs := m.funcs.modify 2 ({ · with inputs := 1, lent := #[false] }) }),
  ("refused", saving fun m => { m with states := #[{ name := "card", saved := some 6, first := 0 }] }),
  ("refused", saving fun m => { m with states := #[{ name := "card", saved := some 8, first := 0 }] }),
  ("refused", saving fun m => { m with funcs := m.funcs.modify 1 ({ · with sets := true }) }),
  ("refused", saving fun m => { m with funcs := m.funcs.modify 1 ({ · with results := #[2] }) }),
  ("asks", shapedAs 0 { slots := #[0], is := .plain "date" }),
  ("refused", shapedAs 0 { slots := #[7], is := .plain "int" }),
  ("refused", shapedAs 0 { slots := #[3], is := .plain "int" }),
  ("refused", shapedAs 2 { slots := #[2, 1], is := .maybe 1 }),
  ("refused", shapedAs 3 { slots := #[2], is := .maybe 0 }),
  ("refused", shapedAs 6 { slots := #[6], is := .list 0 }),
  ("refused", shapedAs 6 { slots := #[6], is := .list 8 }),
  ("refused", shapedAs 7 { slots := #[0, 3, 0], is := .enum "Problem" true #[{ values := #[{ shape := 2, slots := #[1] }] }] }),
  ("refused", shapedAs 7 { slots := #[0, 0], is := .enum "Problem" true #[] }),
  ("refused", shapedAs 7 { slots := #[0, 0], is := .enum "Two" false #[
    { values := #[{ shape := 0, slots := #[1] }, { shape := 0, slots := #[1] }] }] }),
  ("refused", shapedAs 7 { slots := #[0], is := .enum "Two" false #[{ name := "a" }, { name := "a" }] }),
  -- A `T?` whose T has a type that isn't there, before the check comes to T
  ("refused", saving fun m => { m with states := #[], shapes := #[
    { slots := #[2, 0], is := .maybe 1 }, { slots := #[99], is := .plain "int" }], funcs := #[] }),
  -- Forgetting takes what `Open` takes, and gives nothing.
  ("asks", does #[i .Int 5, i .Forget 4 (k := 1)]),
  ("refused", does #[i .Forget 4 (k := 1)]),
  ("refused", does #[i .Int 5, i .Forget 4]),
  ("refused", does #[i .Int 5, i .Forget 4 (k := 1), i .KeyS 0 4]),
  ("refused", does #[i .Int 5, i .Forget 4 (k := 1)] (sets := false)),
  -- What runs by itself
  ("asks", { app with starts := #[{ name := "page", func := 0, every := true }] }.bytes),
  ("refused", { app with starts := #[{ name := "page", func := 3, every := true }] }.bytes),
  ("refused", { app with starts := #[{ name := "page", func := 0, after := true, every := true }] }.bytes),
  -- Sources
  ("asks", fetching),
  ("asks", fetching ({ · with seenUpdated := 3, seenLoading := 5 })),
  ("refused", fetching ({ · with seenUpdated := 4 })),
  ("refused", fetching ({ · with seenLoading := 2 })),
  ("refused", fetching ({ · with seenUpdated := 99 })),
  -- The right type and state, but in another kind of scope.
  ("refused", fetchingModule id fun m =>
    let f := m.funcs.size
    { m with
      funcs := m.funcs.push { inputs := 1, lent := #[false], results := #[1, 0], regs := #[2, 1, 0], inside := true, code := #[i .Stop] }
      states := m.states.push { name := "scoped", scope := 1, first := f.toUInt32 }
      sources := m.sources.map fun s => { s with seenUpdated := m.states.size.toUInt32 + 1 } }),
  ("refused", fetching ({ · with value := 9 })),
  ("refused", fetching ({ · with value := 1 })),
  ("refused", fetching ({ · with updated := 3 })),
  ("refused", fetching ({ · with loading := 2 })),
  ("refused", fetching ({ · with keep := 3 })),
  ("asks", fetching ({ · with error := 3 })),
  ("refused", fetching ({ · with error := 1 })),
  ("refused", fetching ({ · with error := 9 })),
  ("refused", fetching ({ · with fetch := 0 })),
  ("refused", fetching ({ · with changed := #[1] })),
  ("asks", fetching ({ · with changed := #[2, 3] })),
  ("refused", fetching ({ · with changed := #[4] })),
  ("refused", fetching ({ · with fetch := 3 })),
  -- Opening one of many changes nothing.
  ("asks", { app with
    scopes := #[{ name := "Account", parent := 0, key := #[0], many := true }]
    funcs := app.funcs.modify 0 fun f => { f with sets := false, code := #[i .Int 5, i .Open 4 (k := 1), ret] } }.bytes),
  ("asks", app.bytes),
  ("refused", "DRIP".toUTF8 ++ number 4 6 ++ app.bytes.extract 8 app.bytes.size),
  -- States: the register, its type, the scope, the table and the flag
  ("asks", does #[i .GetS 0, i .SetS 0]),
  ("asks", does #[i .GetS 0] (sets := false) (pauses := false)),
  ("refused", does #[i .SetS 0]),
  ("refused", does #[i .GetS 2]),
  ("refused", does #[i .GetS 0 (k := 2)]),
  ("refused", does #[i .GetS 0 4 (k := 1)]),
  ("asks", does #[i .NoRow 4, i .GetS 0 4 (k := 1)]),
  ("refused", does #[i .Int 1, i .GetS 0 1 (k := 1)]),
  ("refused", does #[i .GetS 0, i .SetS 0] (sets := false)),
  ("asks", does #[i .Int 0, i .AddS 0]),
  ("asks", does #[i .Int 0, i .AddS 0 0 1]),
  ("refused", does #[i .Int 0, i .AddS 0 0 2]),
  ("refused", does #[i .AddS 0]),
  ("refused", does #[i .Int 0, i .AddS 0 (k := 2)]),
  ("refused", does #[i .Int 0, i .AddS 0 (k := -1)]),
  ("refused", does #[i .Int 0, i .AddS 0 4 (k := 1)]),
  ("asks", does #[i .Int 0, i .NoRow 4, i .AddS 0 4 (k := 1)]),
  ("refused", does #[i .Bool 2, i .NoRow 4, i .AddS 2 4 (k := 1)]),
  ("refused", does #[i .Bool 2, i .AddS 2]),
  ("refused", does #[i .Int 0, i .AddS 0] (sets := false)),
  -- Asking takes its inputs, gives its results, and unsets what is after them
  ("asks", { app with funcs := app.funcs.modify 0 fun f => { f with
    regs := .replicate 258 0, code := #[i .Int 0, wide .MoveW 257 0, i .Ask 0 1, wide .MoveW 0 256, ret] } }.bytes),
  ("asks", does #[i .Int 1, i .Ask 0, i .Move 1 0]),
  ("refused", does #[i .Ask 0]),
  ("refused", does #[i .Int 1, i .Ask 0, i .Move 0 1]),
  ("refused", does #[i .Int 1, i .Ask 0 (k := 1)]),
  ("refused", does #[i .Int 1, i .Ask 0] (pauses := false)),
  -- Telling an effect: no pause, no results, and its row is unset after it.
  ("asks", telling (rowOf.push (i .Tell 0)) #[{ to := .effect 1, inputs := told }]),
  ("asks", telling (rowOf.push (i .Tell 0)) #[{ to := .effect 1, inputs := told 65534 }]),
  ("asks", telling #[i .Tell 0] #[{ to := .effect 1 }]),
  ("asks", telling #[i .Int 1, i .Tell 0 (k := 1)] #[{ to := .effect 1, inputs := told }, { to := .effect 1, inputs := #[
    { number := 3, type := 4, given := some (.text 0) }, { number := 7, type := 0 }, { number := 300, type := 3, given := some .zero }] }]),
  ("asks", telling #[i .NewL 2, i .Lend 1 2, i .Tell 0] #[{ to := .effect 1, inputs := #[{ type := 3 }] }]
    fun m => { m with funcs := m.funcs.modify 0 ({ · with regs := #[0, 3, 3] }) }),
  ("asks", telling #[i .Int 0, wide .MoveW 257 0, i .Tell 0 1, i .Move 1 0] #[{ to := .effect 1, inputs := #[{ type := 0 }] }]
    fun m => { m with funcs := m.funcs.modify 0 ({ · with regs := .replicate 258 0 }) }),
  ("refused", telling (rowOf ++ #[i .Tell 0, i .Move 0 1]) #[{ to := .effect 1, inputs := told }]),
  -- Too few inputs, or one of another type in the row
  ("refused", telling #[i .Tell 0] #[{ to := .effect 1, inputs := told }]),
  ("refused", telling #[i .Int 1, i .Tell 0] #[{ to := .effect 1, inputs := told }]),
  ("refused", telling (rowOf.push (i .Tell 0)) #[{ to := .effect 1, inputs := #[{ number := 1, type := 3 }, { number := 2, type := 0 }] }]),
  ("refused", telling #[i .Tell 0 1] #[{ to := .effect 1 }]),
  ("refused", telling #[i .Tell 0 (k := 1)] #[{ to := .effect 1 }]),
  ("refused", telling #[i .Tell 0 (k := -1)] #[{ to := .effect 1 }]),
  -- The table, also when nothing uses it: the order, the types, and who hears it
  ("refused", telling #[] #[{ to := .effect 1, inputs := #[{ number := 2, type := 0 }, { number := 1, type := 3 }] }]),
  ("refused", telling #[] #[{ to := .effect 1, inputs := #[{ number := 1, type := 0 }, { number := 1, type := 3 }] }]),
  ("refused", telling #[] #[{ to := .effect 1, inputs := #[{ type := 9 }] }]),
  ("refused", alike 9 .zero),
  ("refused", telling #[] #[{ to := .effect 0 }]),
  ("refused", telling #[] #[{ to := .effect 2 }]),
  ("refused", telling #[i .Int 1, i .Ask 0 (k := 1)] #[]),
  ("refused", telling #[i .Int 1, i .Ask 0 (k := 1)] #[] fun m => { m with funcs := m.funcs.modify 0 ({ · with pauses := true }) }),
  ("refused", telling #[] #[] fun m => { m with effects := m.effects.modify 1 ({ · with inputs := #[0] }) }),
  ("refused", telling #[] #[] fun m => { m with effects := m.effects.modify 1 ({ · with results := #[0] }) }),
  -- What is the same each time
  ("asks", alike 0 (.int (-3))),
  ("asks", alike 0 (.int 2147483648)),
  ("asks", alike 0 (.start 2)),
  ("asks", alike 1 (.bool true)),
  ("asks", alike 2 .zero),
  ("asks", alike 4 (.text 0)),
  ("refused", alike 1 (.int 0)),
  ("refused", alike 0 (.num 1.5)),
  ("refused", alike 0 (.bool false)),
  ("refused", alike 0 (.text 0)),
  ("refused", alike 1 (.start 0)),
  ("refused", alike 4 (.text 1)),
  ("refused", alike 0 (.start 3)),
  -- Telling a start: all inputs of its function after the scope, from 1 on, and maybe a number for the engine at 0
  ("asks", telling (rowOf.push (i .Tell 0)) #[{ to := .start 1, inputs := told }]),
  ("asks", telling #[i .NewL 1, i .Tell 0] #[{ to := .start 1, inputs := #[{ number := 0, type := 0, given := some (.int 5) },
    { number := 1, type := 0, given := some (.int 6) }, { number := 2, type := 3 }] }]
    fun m => { m with funcs := m.funcs.modify 0 ({ · with regs := #[0, 3] }) }),
  ("asks", telling #[i .Tell 0] #[{ to := .start 0 }]),
  ("refused", telling (rowOf.push (i .Tell 0)) #[{ to := .start 1, inputs := told 2 }]),
  ("refused", telling #[] #[{ to := .start 1, inputs := #[{ number := 1, type := 0 }, { number := 3, type := 3 }] }]),
  ("refused", telling #[] #[{ to := .start 1, inputs := #[{ number := 1, type := 3 }, { number := 2, type := 0 }] }]),
  ("refused", telling #[] #[{ to := .start 1, inputs := #[{ number := 1, type := 0 }] }]),
  ("refused", telling #[] #[{ to := .start 1, inputs := told.push { number := 3, type := 0 } }]),
  ("refused", telling #[] #[{ to := .start 1, inputs := #[{ number := 0, type := 3 }] ++ told }]),
  ("refused", telling #[] #[{ to := .start 1, inputs := #[{ number := 0, type := 2 }] ++ told }]),
  ("refused", telling #[] #[{ to := .start 2 }]),
  ("refused", telling #[] #[{ to := .start 2 }] fun m => { m with starts := m.starts.modify 2 ({ · with after := false, every := true }) }),
  ("refused", telling #[] #[{ to := .start 3 }]),
  ("asks", does #[i .Single 0]),
  ("refused", does #[i .Single 2]),
  ("refused", does #[i .Single 0] (pauses := false)),
  ("refused", does #[i .Call 0 (k := 3)] (pauses := false)),
  ("asks", does #[i .Together 2, i .JumpIf 3 (k := 2)]),
  ("refused", does #[i .Together 1]),
  -- Scopes
  ("asks", does #[i .Int 5, i .Open 4 (k := 1), i .KeyS 0 4]),
  ("refused", does #[i .Open 4 (k := 1)]),
  ("refused", does #[i .Int 5, i .Open 4 (k := 1), i .KeyS 2 4]),
  ("refused", does #[i .Int 5, i .Open 4 (k := 1), i .KeyS 0 4 (k := 1)]),
  ("refused", does #[i .Int 5, i .Open 4 (k := 1)] (sets := false)),
  ("asks", does #[i .Current 3 (k := 1), i .Close 4]),
  ("refused", does #[i .Current 2 (k := 1)]),
  ("refused", does #[i .Close 4]),
  ("refused", does #[i .NoRow 4, i .Outer 4 4]),
  -- What takes back or ends the event
  ("asks", does #[i .Undo]),
  ("refused", does #[i .Undo] (sets := false)),
  ("refused", does #[i .Quit] (sets := false)),
  -- The tables
  ("refused", { app with scopes := #[{ name := "Account", parent := 1, key := #[0] }] }.bytes),
  ("refused", { app with scopes := #[{ name := "Account", parent := 0, key := #[3] }] }.bytes),
  ("refused", { app with states := app.states.push { scope := 0, name := "count", first := 1 } }.bytes),
  ("asks", { app with states := app.states.push { scope := 1, name := "count", first := 2 } }.bytes),
  ("refused", { app with states := #[{ scope := 1, name := "likes", first := 1 }] }.bytes),
  ("refused", { app with states := #[{ scope := 0, name := "count", first := 3 }] }.bytes),
  ("refused", { app with starts := app.starts ++ app.starts }.bytes),
  ("refused", { app with starts := #[{ name := "page", func := 3, after := true }] }.bytes),
  ("asks", { app with starts := #[{ name := "page", func := 0, after := true }] }.bytes),
  ("refused", { app with groups := #[#[]] }.bytes),
  ("refused", { app with groups := #[#[1]] }.bytes),
  -- The scope that a function is inside of stays in its first register.
  ("refused", { app with funcs := app.funcs.modify 0 ({ · with inside := true }) }.bytes),
  ("asks", { app with funcs := app.funcs.modify 2 ({ · with inside := true }) }.bytes),
  ("refused", { app with funcs := app.funcs.modify 2 ({ · with inside := true, code := #[i .NoRow 0, i .Int 1, ret 1] }) }.bytes)]

def main (args : List String) : IO UInt32 := do
  match args with
  | ["bytes"] =>
    let output ← IO.getStdout
    for (_, bytes) in tests ++ asking do output.write (number 4 bytes.size ++ bytes)
    return 0
  | ["lines"] =>
    for (line, _) in tests ++ asking do IO.println line
    return 0
  | _ => IO.eprintln "drip-tests bytes, or drip-tests lines"; return 2
