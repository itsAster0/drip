import Drip.Code

/-! Reading a module from the bytes in `docs/module.md`. -/

namespace Drip

/-- Reads from the bytes and moves the place. `none` refuses them. -/
abbrev Read := ReaderT ByteArray (StateT Nat Option)

namespace Read

@[inline] def u8 : Read UInt8 := do
  let bytes ← read
  let at_ ← get
  if h : at_ < bytes.size then
    set (at_ + 1)
    return bytes[at_]
  else failure

@[inline] def u16 : Read UInt16 := do
  let low ← u8
  let high ← u8
  return low.toUInt16 ||| (high.toUInt16 <<< 8)

@[inline] def u32 : Read UInt32 := do
  let low ← u16
  let high ← u16
  return low.toUInt32 ||| (high.toUInt32 <<< 16)

@[inline] def u64 : Read UInt64 := do
  let low ← u32
  let high ← u32
  return low.toUInt64 ||| (high.toUInt64 <<< 32)

@[specialize] def items (item : Read α) : Nat → Array α → Read (Array α)
  | 0, done => return done
  | n + 1, done => do items item n (done.push (← item))

/-- A length that is too large soon runs out of bytes, since each item has at least one. -/
@[inline] def list (item : Read α) : Read (Array α) := do
  items item (← u32).toNat #[]

def ty : Read Ty := do
  let case ← u8
  let x ← u16
  let y ← u16
  match case, x, y with
  | 0, 0, 0 => return .int
  | 1, 0, 0 => return .num
  | 2, 0, 0 => return .bool
  | 3, 0, 0 => return .text
  | 4, _, 0 => return .list x
  | 5, _, _ => return .map x y
  | 6, _, 0 => return .record x
  | 7, _, 0 => return .opt x
  | 8, _, 0 => return .scope x
  | 9, _, 0 => return .func x
  | _, _, _ => failure

def text : Read String := do
  let size := (← u32).toNat
  let start ← get
  let bytes ← read
  if start + size ≤ bytes.size then
    set (start + size)
    match String.fromUTF8? (bytes.extract start (start + size)) with
    | some text => return text
    | none => failure
  else failure

def ins : Read Ins := do
  let some op := Op.all[(← u8).toNat]? | failure
  return { op, a := ← u8, b := ← u8, c := ← u8, k := (← u32).toInt32 }

def flag : Read Bool := do
  match ← u8 with
  | 0 => return false
  | 1 => return true
  | _ => failure

def place : Read UInt8 := do
  let place ← u8
  if place > 2 then failure
  return place

def maybe (item : Read α) : Read (Option α) := do
  if ← flag then return some (← item) else return none

def is : Read Is := do
  match ← u8 with
  | 0 => return .plain (← text)
  | 1 => return .list (← u16)
  | 2 => return .map (← u16) (← u16)
  | 3 => return .maybe (← u16)
  | 4 => return .record (← text) (← list (return { name := ← text, shape := ← u16, default := ← maybe u32 }))
  | 5 => return .enum (← text) (← flag) (← list (return {
      name := ← text, values := ← list (return { shape := ← u16, slots := ← list u8 }) }))
  | _ => failure

def of : Read Of := do
  match ← u8 with
  | 0 =>
    let kind ← u32
    if kind > 65535 then failure
    return .scope kind
  | 1 => return .state (← u32)
  | _ => failure

def func : Read Func :=
  return {
    inputs := ← u8, pauses := ← flag, sets := ← flag, inside := ← flag
    lent := ← list flag, results := ← list u16, regs := ← list u16, code := ← list ins }

def module : Read Module := do
  -- `DRIP`
  if (← u32) ≠ 0x50495244 then failure
  -- The version
  if (← u32) ≠ 11 then failure
  let m : Module := {
    types := ← list ty
    records := ← list (return { name := ← text, fields := ← list u16 })
    values := ← list (return {
      name := ← text, inputs := ← list u16, lent := ← list flag, results := ← list u16
      cases := ← list (return { func := ← u32, takes := ← maybe u16 }) })
    scopes := ← list (return { name := ← text, parent := ← u16, key := ← list u16, many := ← flag })
    states := ← list (return {
      scope := ← u16, name := ← text, means := ← text, saved := ← maybe u16, «private» := ← flag
      place := ← place, first := ← u32 })
    shapes := ← list (return { slots := ← list u16, is := ← is })
    effects := ← list (return { name := ← text, tells := ← flag, inputs := ← list u16, results := ← list u16 })
    starts := ← list (return { name := ← text, func := ← u32, after := ← flag, every := ← flag })
    sources := ← list (return {
      fetch := ← u32, value := ← u32, updated := ← u32, old := ← u32, loading := ← u32, error := ← u32
      fresh := ← u32, keep := ← u32, changed := ← list u32 })
    groups := ← list (list u32)
    was := ← list (return { of := ← of, name := ← text, turn := ← maybe (return { shape := ← u16, func := ← u32 }) })
    ints := ← list (return (← u64).toInt64)
    nums := ← list (return Float.ofBits (← u64))
    texts := ← list text
    funcs := ← list func }
  -- Limits are checked here. The comparison supplies its own fixed run budget.
  if ← flag then
    let mb := 1048576
    let bounded (lo hi : Nat) : Read Nat := do
      let x := (← u32).toNat
      if x < lo || x > hi then failure
      return x
    let memory ← bounded (32 * mb) (512 * mb)
    let _ ← bounded 1 99
    let _ ← bounded 0 1
    let saved ← bounded mb (min memory (256 * mb))
    let _ ← bounded 1024 (min saved (16 * mb))
    let _ ← bounded 1024 (saved - 1024)
    let _ ← bounded 0 4
    let _ ← bounded mb (min memory (256 * mb))
    let _ ← bounded 1 1024
    let _ ← bounded 10000000 500000000
    let _ ← bounded 0 1024
  if (← get) ≠ (← read).size then failure
  return m

end Read

def readModule (bytes : ByteArray) : Option Module :=
  (Read.module.run bytes).run' 0

end Drip
