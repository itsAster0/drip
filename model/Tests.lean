import Drip.Code

/-! Modules made by hand, each with the line that `drip-model` must print for it.

`drip-tests bytes` writes them as a stream, and `drip-tests lines` writes the lines. -/

open Drip

/-! ## Writing a module -/

def number (size : Nat) (n : Nat) : ByteArray :=
  size.fold (fun j _ out => out.push (n >>> (8 * j)).toUInt8) .empty

def many (xs : Array α) (one : α → ByteArray) : ByteArray :=
  xs.foldl (fun out x => out ++ one x) (number 4 xs.size)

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
  number 1 case ++ number 2 x.toNat ++ number 2 y.toNat

def Drip.Ins.bytes (i : Ins) : ByteArray :=
  ⟨#[(Op.all.idxOf i.op).toUInt8, i.a, i.b, i.c]⟩ ++ number 4 i.k.toUInt32.toNat

def Drip.Func.bytes (f : Func) : ByteArray :=
  number 1 f.inputs.toNat ++ number 4 ((f.result.map UInt16.toNat).getD 0xFFFFFFFF)
    ++ many f.regs (number 2 ·.toNat) ++ many f.code Ins.bytes

def Drip.Module.bytes (m : Module) : ByteArray :=
  "DRIP".toUTF8 ++ number 4 1 ++ many m.types Ty.bytes ++ many m.records (many · (number 2 ·.toNat))
    ++ many m.ints (number 8 ·.toUInt64.toNat) ++ many m.nums (number 8 ·.toBits.toNat)
    ++ many m.texts (fun t => many t.toUTF8.data (⟨#[·]⟩)) ++ many m.funcs Func.bytes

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
  .opt 4]       -- 14

def base : Module := {
  types
  records := #[#[0, 3], #[0, 7]]
  ints := #[9223372036854775807, -9223372036854775808]
  nums := #[1.5, -2.5, 0.0, 1e300, 9223372036854775808.0, -0.0, -9223372036854775808.0]
  texts := #["", "a", "é😀"] }

/-- Function 0 with these registers, whose result has the type `result`. -/
def one (result : Option UInt16) (regs : Array UInt16) (code : Array Ins) : ByteArray :=
  { base with funcs := #[{ result, regs, code }] }.bytes

def two (f g : Func) : ByteArray := { base with funcs := #[f, g] }.bytes

def i (op : Op) (a : UInt8 := 0) (b : UInt8 := 0) (c : UInt8 := 0) (k : Int32 := 0) : Ins := { op, a, b, c, k }

def ret (a : UInt8) : Ins := i .Ret a

/-- `x op y` for two numbers. -/
def whole (op : Op) (x y : Int32) : ByteArray :=
  one (some 0) #[0, 0, 0] #[i .Int 0 (k := x), i .Int 1 (k := y), i op 2 0 1, ret 2]

/-- `ints[k]`, then `code` on register 0 with 1 in register 1. -/
def large (k : Int32) (code : Ins) : ByteArray :=
  one (some 0) #[0, 0] #[i .IntK 0 (k := k), i .Int 1 (k := 1), code, ret 0]

def floored (k : Int32) : ByteArray :=
  one (some 0) #[0, 1] #[i .Num 1 (k := k), i .Floor 0 1, ret 0]

/-- Function 0 calls function 1 with `n`, and that calls itself until its input is 0. -/
def deep (n : Int32) : ByteArray := two
  { result := some 0, regs := #[0], code := #[i .Int 0 (k := n), i .Call 0 0 (k := 1), ret 0] }
  { inputs := 1, result := some 0, regs := #[0, 0], code := #[
    i .JumpLtIK 0 0 1 (k := 3), i .AddIK 1 0 (k := -1), i .Call 0 1 (k := 1), ret 0] }

/-- A loop that uses `n` steps. -/
def loop (n : Int32) (more : Array Ins := #[]) : ByteArray :=
  one (some 0) #[0, 0] (#[i .Int 1 (k := n), i .Loop 0 1 (k := 1)] ++ more ++ #[ret 0])

/-- `[10 20 30]` in register 0 and `n` in register 1, then `code`. -/
def listed (result : UInt16) (n : Int32) (code : Array Ins) : ByteArray :=
  one (some result) #[4, 0, 0, 4, 10] (#[
    i .Int 1 (k := 10), i .Push 0 1, i .Int 1 (k := 20), i .Push 0 1, i .Int 1 (k := 30), i .Push 0 1,
    i .Int 1 (k := n)] ++ code)

/-- `{"61":1 "":2}` in register 0, `"a"` in register 1 and `n` in register 2, then `code`. -/
def mapped (result : UInt16) (n : Int32) (code : Array Ins) : ByteArray :=
  one (some result) #[5, 3, 0, 3, 5] (#[
    i .Text 1 (k := 1), i .Int 2 (k := 1), i .SetM 0 1 2, i .Int 2 (k := 2), i .SetM 0 3 2,
    i .Int 2 (k := n)] ++ code)

def good : Module := { base with funcs := #[{ code := #[i .RetNone] }] }

/-- `good` with other types or records. -/
def shaped (types : Array Ty) (records : Array (Array UInt16) := #[]) : ByteArray :=
  { good with types, records }.bytes

/-- A module whose one text has these bytes. -/
def written (text : Array UInt8) : ByteArray :=
  let bytes := { funcs := good.funcs, texts := #["".pushn 'x' text.size] : Module }.bytes
  text.size.fold (fun j _ bytes => bytes.set! (32 + j) text[j]!) bytes

def tests : Array (String × ByteArray) := #[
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
  ("bug Overflow", one (some 0) #[0, 0] #[i .IntK 0 (k := 1), i .Int 1 (k := -1), i .DivI 0 0 1, ret 0]),
  ("0", one (some 0) #[0, 0] #[i .IntK 0 (k := 1), i .Int 1 (k := -1), i .RemI 0 0 1, ret 0]),
  ("2", one (some 0) #[0] #[i .Int 0 (k := -7), i .RemIK 0 0 (k := 3), ret 0]),
  -- Decimals
  ("0x3ff8000000000000", one (some 1) #[1] #[i .Num 0 (k := 0), ret 0]),
  ("0x8000000000000000", one (some 1) #[1] #[i .Num 0 (k := 5), ret 0]),
  ("nan", one (some 1) #[1] #[i .DivN 0 0 0, ret 0]),
  ("0x7ff0000000000000", one (some 1) #[1, 1] #[i .Num 0 (k := 0), i .DivN 0 0 1, ret 0]),
  ("0xc00e000000000000", one (some 1) #[1, 1, 1] #[
    i .Num 0 (k := 0), i .Num 1 (k := 1), i .MulAddN 0 1 2, ret 0]),
  ("0xc014000000000000", one (some 1) #[1, 0, 1] #[
    i .Int 1 (k := 2), i .Num 2 (k := 1), i .ScaleN 0 1 2, ret 0]),
  ("0x43e0000000000000", one (some 1) #[1, 0] #[i .IntK 1 (k := 0), i .ToNum 0 1, ret 0]),
  ("-3", floored 1),
  ("0", floored 5),
  ("-9223372036854775808", floored 6),
  ("bug Overflow", floored 4),
  ("bug Overflow", floored 3),
  ("bug Overflow", one (some 0) #[0, 1] #[i .DivN 1 1 1, i .Floor 0 1, ret 0]),
  -- Comparing
  ("true", one (some 2) #[2, 1, 1] #[i .Num 1 (k := 5), i .EqN 0 1 2, ret 0]),
  ("false", one (some 2) #[2, 1] #[i .DivN 1 1 1, i .EqN 0 1 1, ret 0]),
  ("false", one (some 2) #[2, 1] #[i .DivN 1 1 1, i .LeN 0 1 1, ret 0]),
  ("false", one (some 2) #[2, 2] #[i .Bool 1 (k := 1), i .EqI 0 0 1, ret 0]),
  ("true", one (some 2) #[2, 0, 0] #[i .Int 1 (k := -1), i .LtI 0 1 2, ret 0]),
  ("true", one (some 2) #[2, 3, 3, 3] #[
    i .Text 1 (k := 1), i .Text 2 (k := 1), i .Join 1 1 3, i .EqT 0 1 2, ret 0]),
  ("true", one (some 2) #[2] #[i .Not 0 0, ret 0]),
  -- Jumps, steps and depth
  ("none", one none #[] #[i .RetNone]),
  ("bug Stop -3", one none #[] #[i .Stop (k := -3)]),
  ("5", one (some 0) #[0, 2] #[i .Int 0 (k := 5), i .JumpNot 1 (k := 3), i .Int 0 (k := 6), ret 0]),
  ("6", one (some 0) #[0, 2] #[i .Int 0 (k := 5), i .JumpIf 1 (k := 3), i .Int 0 (k := 6), ret 0]),
  ("10000", loop 10000),
  ("bug Time", loop 10001),
  ("bug Time", one none #[] #[i .Back]),
  -- `Loop` uses its step before it adds, and `Call` before it looks at the depth
  ("bug Overflow", one none #[0] #[i .IntK 0 (k := 0), i .Loop 0 0 (k := 1), i .RetNone]),
  ("bug Time", one none #[0, 0, 0] #[
    i .Int 1 (k := 10000), i .IntK 2 (k := 0), i .Loop 0 1 (k := 2), i .Loop 2 2 (k := 3), i .RetNone]),
  ("0", deep 198),
  ("bug Depth", deep 199),
  ("bug Time", two
    { regs := #[0, 0], code := #[i .Int 1 (k := 9801), i .Loop 0 1 (k := 1), i .Call (k := 1), i .RetNone] }
    { code := #[i .Call (k := 1), i .RetNone] }),
  ("bug Depth", two
    { regs := #[0, 0], code := #[i .Int 1 (k := 9800), i .Loop 0 1 (k := 1), i .Call (k := 1), i .RetNone] }
    { code := #[i .Call (k := 1), i .RetNone] }),
  -- What a function does to its input stays there
  ("[[] [0]]", two
    { result := some 10, regs := #[4, 4, 10], code := #[i .Call 1 0 (k := 1), i .Push 2 0, i .Push 2 1, ret 2] }
    { inputs := 1, result := some 4, regs := #[4, 4, 0], code := #[i .Move 1 0, i .Push 1 2, ret 1] }),
  -- Without inputs, `b` can be anything
  ("none", two { code := #[i .Call 0 255 (k := 1), i .RetNone] } { code := #[i .RetNone] }),
  -- nil
  ("nil", one (some 8) #[8] #[ret 0]),
  ("\"\"", one (some 8) #[8, 3] #[i .Some 0 1, ret 0]),
  ("(0 (0 (0 (0 (..)))))", one (some 9) #[9, 7] #[i .Some 0 1, ret 0]),
  ("\"61\"", one (some 3) #[8, 3, 3] #[
    i .Text 1 (k := 1), i .Some 0 1, i .JumpNil 2 0 (k := 4), ret 2, i .Stop]),
  ("bug Stop 0", one (some 3) #[8, 3, 3] #[i .Some 0 1, i .Nil 0, i .JumpNil 2 0 (k := 4), ret 2, i .Stop]),
  -- Records
  ("(7 \"c3a9f09f9880\")", one (some 6) #[6, 0, 3] #[i .Int 1 (k := 7), i .Text 2 (k := 2), i .New 0 1, ret 0]),
  ("(0 \"\")", one (some 6) #[6] #[ret 0]),
  ("\"\"", one (some 3) #[6, 3] #[i .GetF 1 0 (k := 1), ret 1]),
  ("bug NoRecord", one none #[6, 0] #[i .SetF 0 1 (k := 0), i .RetNone]),
  ("(5 \"\")", one (some 6) #[6, 0, 3, 6] #[
    i .New 0 1, i .Move 3 0, i .Int 1 (k := 5), i .SetF 3 1 (k := 0), ret 0]),
  ("false", one (some 2) #[6, 0, 3, 6, 2] #[i .New 0 1, i .New 3 1, i .EqR 4 0 3, ret 4]),
  ("true", one (some 2) #[6, 0, 3, 6, 2] #[i .New 0 1, i .Move 3 0, i .EqR 4 0 3, ret 4]),
  ("(1 (1 (1 (1 (..)))))", one (some 7) #[7, 0, 7] #[
    i .Int 1 (k := 1), i .New 0 1, i .SetF 0 0 (k := 1), ret 0]),
  ("[(0 \"\") (0 \"\")]", one (some 13) #[13, 6] #[i .Push 0 1, i .Push 0 1, ret 0]),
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
  ("{0:[]}", one (some 11) #[11, 0, 4] #[i .SetM 0 1 2, ret 0]),
  ("{false:0x0000000000000000}", one (some 12) #[12, 2, 1] #[i .SetM 0 1 2, ret 0]),
  -- Text
  ("\"61c3a9f09f9880\"", one (some 3) #[3, 3] #[i .Text 0 (k := 1), i .Text 1 (k := 2), i .Join 0 0 1, ret 0]),
  ("2", one (some 0) #[0, 3] #[i .Text 1 (k := 2), i .LenT 0 1, ret 0]),
  ("\"2d3132\"", one (some 3) #[3, 0] #[i .Int 1 (k := -12), i .IntT 0 1, ret 0]),

  -- Bytes that are refused
  ("none", good.bytes),
  ("refused", .empty),
  ("refused", good.bytes.push 0),
  ("refused", good.bytes.extract 0 (good.bytes.size - 1)),
  ("refused", "drip".toUTF8 ++ good.bytes.extract 4 good.bytes.size),
  ("refused", good.bytes.set! 4 2),
  -- A type with something in what its case doesn't use, and a length without its items
  ("refused", good.bytes.set! 13 1),
  ("refused", good.bytes.set! 11 255),
  -- Text that isn't UTF-8: half a character, half of a pair, and one that is longer than it has to be
  ("none", written #[0xC3, 0xA9]),
  ("refused", written #[0xC3, 0x20]),
  ("refused", written #[0xED, 0xA0, 0x80]),
  ("refused", written #[0xC0, 0x80]),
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
  ("refused", { base with funcs := #[{ inputs := 1, regs := #[0], code := #[i .RetNone] }] }.bytes),
  ("refused", { base with funcs := #[{ inputs := 1, code := #[i .RetNone] }] }.bytes),
  ("refused", one none #[] #[]),
  ("refused", one none #[0] #[i .Int 0]),
  ("refused", one none #[0, 0] #[i .RetNone, i .Loop 0 1]),
  ("refused", one none #[99] #[i .RetNone]),
  ("refused", one (some 99) #[] #[i .Stop]),
  ("none", one none (.replicate 256 0) #[i .Int 255, i .RetNone]),
  ("refused", one none (.replicate 257 0) #[i .RetNone]),
  ("refused", one (some 0) #[0] #[i .RetNone]),
  ("refused", one none #[0] #[ret 0]),
  ("refused", one (some 0) #[2] #[ret 0]),
  -- Instructions
  ("refused", one none #[1] #[i .Int 0, i .RetNone]),
  ("refused", one none #[0] #[i .Int 1, i .RetNone]),
  ("refused", one none #[2] #[i .Bool 0 (k := 2), i .RetNone]),
  ("refused", one none #[0] #[i .IntK 0 (k := 2), i .RetNone]),
  ("refused", one none #[0] #[i .IntK 0 (k := -1), i .RetNone]),
  ("refused", one none #[0] #[i .RemIK 0 0 (k := 0), i .RetNone]),
  ("refused", one none #[0, 1] #[i .Move 0 1, i .RetNone]),
  ("refused", one none #[2, 2, 2] #[i .LtI 0 1 2, i .RetNone]),
  -- Two entries that are equal are one type, but a list of the first isn't a list of the second
  ("0", { types := #[.int, .int], funcs := #[
    { result := some 0, regs := #[0, 1], code := #[i .Move 0 1, ret 0] }] : Module }.bytes),
  ("refused", { types := #[.int, .int, .list 0, .list 1], funcs := #[
    { regs := #[2, 3], code := #[i .Move 0 1, i .RetNone] }] : Module }.bytes),
  ("refused", one none #[2, 0, 2] #[i .EqI 0 1 2, i .RetNone]),
  ("refused", one none #[2, 6, 7] #[i .EqR 0 1 2, i .RetNone]),
  ("refused", one none #[] #[i .Jump (k := 0), i .RetNone]),
  ("refused", one none #[] #[i .Jump (k := 2), i .RetNone]),
  ("refused", one none #[] #[i .Back (k := 1), i .RetNone]),
  ("refused", one none #[] #[i .Back (k := -1)]),
  ("refused", one none #[] #[i .Call (k := 1), i .RetNone]),
  ("refused", one none #[0] #[i .Call 1 (k := 0), i .RetNone]),
  ("refused", two { regs := #[0], code := #[i .Call 0 0 (k := 1), i .RetNone] }
    { inputs := 2, regs := #[0, 0], code := #[i .RetNone] }),
  ("refused", one none #[6, 0, 0] #[i .New 0 1, i .RetNone]),
  ("refused", one none #[6, 0] #[i .GetF 1 0 (k := 2), i .RetNone]),
  -- A list in an input can't be given back or changed, but one in an Opt can be given back
  ("none", two { code := #[i .RetNone] } { inputs := 1, result := some 14, regs := #[14], code := #[ret 0] }),
  ("refused", two { code := #[i .RetNone] } { inputs := 1, result := some 4, regs := #[4], code := #[ret 0] }),
  ("refused", two { code := #[i .RetNone] } { inputs := 1, regs := #[4, 0], code := #[i .Push 0 1, i .RetNone] }),
  ("refused", two { code := #[i .RetNone] } { inputs := 1, regs := #[5, 3], code := #[i .RemoveM 0 1, i .RetNone] })]

def main (args : List String) : IO UInt32 := do
  match args with
  | ["bytes"] =>
    let output ← IO.getStdout
    for (_, bytes) in tests do output.write (number 4 bytes.size ++ bytes)
    return 0
  | ["lines"] =>
    for (line, _) in tests do IO.println line
    return 0
  | _ => IO.eprintln "drip-tests bytes, or drip-tests lines"; return 2
